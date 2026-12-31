// SPDX-License-Identifier: MIT
// Copyright (c) 2025-2026 SenWeaver
// Licensed under the MIT License.

use serde::{Deserialize, Serialize};
use std::fmt::Write as _;
use std::path::Path;

use super::values::{render_values, unresolved_tokens, FixedValue};

pub const SKILL_PLAN_FILE: &str = "skill-plan.json";
pub const BUILT_SKILL_FILE: &str = "built-skill.json";

#[derive(Debug, Clone, Serialize, Deserialize)]
#[serde(rename_all = "camelCase")]
pub struct PlanStep {
    #[serde(default)]
    pub title: String,
    #[serde(default)]
    pub text: String,
    #[serde(default = "default_kind")]
    pub kind: String,
    #[serde(default)]
    pub tool: String,
}

fn default_kind() -> String {
    "action".to_string()
}

#[derive(Debug, Clone, Serialize, Deserialize)]
#[serde(rename_all = "camelCase")]
pub struct SkillPlan {
    pub architecture: String,
    pub name: String,
    pub title: String,
    pub description: String,
    #[serde(default)]
    pub summary: String,
    #[serde(default)]
    pub generalization: String,
    #[serde(default)]
    pub values: Vec<FixedValue>,
    #[serde(default)]
    pub steps: Vec<PlanStep>,
    #[serde(default)]
    pub allowed_tools: Vec<String>,
}

#[derive(Debug, Clone, Serialize, Deserialize)]
#[serde(rename_all = "camelCase")]
pub struct BuiltSkill {
    pub version: u32,
    pub session_id: String,
    pub architecture: String,
    pub name: String,
    pub description: String,
    #[serde(default)]
    pub allowed_tools: Vec<String>,
    pub body: String,
    #[serde(default)]
    pub values: Vec<FixedValue>,
    pub created_at: i64,
    #[serde(default, skip_serializing_if = "Option::is_none")]
    pub exported_path: Option<String>,
}

pub fn slugify_skill_name(raw: &str) -> String {
    let slug: String = raw
        .to_lowercase()
        .chars()
        .map(|c| if c.is_ascii_alphanumeric() { c } else { '-' })
        .collect();
    let collapsed = slug
        .split('-')
        .filter(|s| !s.is_empty())
        .collect::<Vec<_>>()
        .join("-");
    let trimmed: String = collapsed.chars().take(60).collect();
    let trimmed = trimmed.trim_matches('-').to_string();
    if trimmed.is_empty() {
        "recorded-skill".to_string()
    } else {
        trimmed
    }
}

pub fn built_skill(session_id: &str, plan: &SkillPlan, body: String) -> BuiltSkill {
    let unknown = unresolved_tokens(&body, &plan.values);
    if !unknown.is_empty() {
        tracing::warn!(
            "skill body references unknown value tokens: {}",
            unknown
                .iter()
                .map(|t| format!("{{{{{t}}}}}"))
                .collect::<Vec<_>>()
                .join(", ")
        );
    }
    BuiltSkill {
        version: 2,
        session_id: session_id.to_string(),
        architecture: plan.architecture.clone(),
        name: slugify_skill_name(&plan.name),
        description: plan.description.clone(),
        allowed_tools: plan.allowed_tools.clone(),
        body,
        values: plan.values.clone(),
        created_at: chrono::Utc::now().timestamp_millis(),
        exported_path: None,
    }
}

pub fn render_skill_markdown(skill: &BuiltSkill) -> String {
    let mut out = String::new();
    out.push_str("---\n");
    let _ = writeln!(out, "name: {}", slugify_skill_name(&skill.name));
    let description = skill.description.trim().replace('\\', "\\\\").replace('"', "\\\"");
    let _ = writeln!(out, "description: \"{description}\"");
    let tools: Vec<&String> = skill
        .allowed_tools
        .iter()
        .filter(|t| !t.trim().is_empty())
        .collect();
    if !tools.is_empty() {
        out.push_str("allowed-tools:\n");
        for tool in tools {
            let _ = writeln!(out, "  - {}", tool.trim());
        }
    }
    out.push_str("---\n\n");
    out.push_str(render_values(&skill.body, &skill.values).trim());
    out.push('\n');
    out
}

pub fn save_plan(dir: &Path, plan: &SkillPlan) {
    if let Ok(bytes) = serde_json::to_vec_pretty(plan) {
        let _ = std::fs::write(dir.join(SKILL_PLAN_FILE), bytes);
    }
}

pub fn load_plan(dir: &Path) -> Option<SkillPlan> {
    let content = std::fs::read_to_string(dir.join(SKILL_PLAN_FILE)).ok()?;
    serde_json::from_str(&content).ok()
}

pub fn persist_built(dir: &Path, skill: &BuiltSkill) {
    if let Ok(bytes) = serde_json::to_vec_pretty(skill) {
        let _ = std::fs::write(dir.join(BUILT_SKILL_FILE), bytes);
    }
}
