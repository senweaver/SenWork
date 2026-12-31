// SPDX-License-Identifier: MIT
// Copyright (c) 2025-2026 SenWeaver
// Licensed under the MIT License.

use std::fmt::Write as _;

use super::automation::{AutomationPlan, AutomationSchedule, AutomationStep};
use super::catalogue::Architecture;
use super::skill::{slugify_skill_name, PlanStep, SkillPlan};
use super::values::FixedValue;
use crate::computer::describe::Analysis;
use crate::computer::perception::element::clip;
use crate::computer::recorder::skillgen::step_line;
use crate::computer::recorder::types::RecordingManifest;

const FALLBACK_SLUG: &str = "recorded-skill";

fn has_cjk(text: &str) -> bool {
    text.chars()
        .any(|c| matches!(c as u32, 0x3400..=0x4DBF | 0x4E00..=0x9FFF | 0xF900..=0xFAFF))
}

fn prefers_chinese(analysis: &Analysis, manifest: &RecordingManifest) -> bool {
    has_cjk(&analysis.title)
        || has_cjk(&analysis.intent)
        || has_cjk(&manifest.task)
        || analysis.steps.iter().any(|s| has_cjk(&s.title))
}

fn plan_name(analysis: &Analysis, manifest: &RecordingManifest, recording: &str) -> String {
    for candidate in [analysis.title.as_str(), manifest.task.as_str(), recording] {
        let slug = slugify_skill_name(candidate);
        if slug != FALLBACK_SLUG {
            return slug;
        }
    }
    format!("{FALLBACK_SLUG}-{}", chrono::Utc::now().format("%Y%m%d%H%M"))
}

fn plan_values(manifest: &RecordingManifest) -> Vec<FixedValue> {
    manifest
        .parameters
        .iter()
        .map(|p| FixedValue {
            id: p.id.clone(),
            name: p.label.clone(),
            value: p.default_value.clone(),
        })
        .collect()
}

fn plan_steps(analysis: &Analysis, manifest: &RecordingManifest, chinese: bool) -> Vec<(String, String)> {
    if !analysis.steps.is_empty() {
        return analysis
            .steps
            .iter()
            .map(|s| (s.title.clone(), s.detail.clone()))
            .collect();
    }
    manifest
        .steps
        .iter()
        .map(|s| (step_line(s, chinese, &manifest.parameters), String::new()))
        .collect()
}

pub fn propose_skill_plan(
    architecture: Architecture,
    analysis: &Analysis,
    manifest: &RecordingManifest,
    recording: &str,
) -> SkillPlan {
    let chinese = prefers_chinese(analysis, manifest);
    let values = plan_values(manifest);
    let generalization = if values.is_empty() {
        String::new()
    } else if chinese {
        "运行前替换输入参数，即可把同一流程复用到新的数据上".to_string()
    } else {
        "Replace the inputs before each run to reuse the same procedure with new data".to_string()
    };
    SkillPlan {
        architecture: architecture.id().to_string(),
        name: plan_name(analysis, manifest, recording),
        title: if analysis.title.trim().is_empty() {
            recording.to_string()
        } else {
            analysis.title.clone()
        },
        description: analysis.intent.clone(),
        summary: analysis.intent_rationale.clone(),
        generalization,
        values,
        steps: plan_steps(analysis, manifest, chinese)
            .into_iter()
            .map(|(title, text)| PlanStep {
                title,
                text,
                kind: "action".to_string(),
                tool: String::new(),
            })
            .collect(),
        allowed_tools: Vec::new(),
    }
}

pub fn skill_body(plan: &SkillPlan, recording: &str) -> String {
    let architecture = Architecture::parse(&plan.architecture).unwrap_or(Architecture::SenAgent);
    let chinese = has_cjk(&plan.title)
        || has_cjk(&plan.description)
        || plan.steps.iter().any(|s| has_cjk(&s.title) || has_cjk(&s.text));
    let mut out = String::new();
    let _ = writeln!(out, "# {}\n", clip(&plan.title, 80));
    if !plan.description.trim().is_empty() {
        let _ = writeln!(out, "{}\n", plan.description.trim());
    }
    out.push_str(if chinese { "## 适用场景\n\n" } else { "## When to use\n\n" });
    let _ = writeln!(
        out,
        "- {}",
        if plan.description.trim().is_empty() {
            plan.title.trim()
        } else {
            plan.description.trim()
        }
    );
    if !plan.generalization.trim().is_empty() {
        let _ = writeln!(out, "- {}", plan.generalization.trim());
    }
    out.push_str(if chinese { "\n## 输入参数\n\n" } else { "\n## Inputs\n\n" });
    if plan.values.is_empty() {
        out.push_str(if chinese { "- 无\n" } else { "- None\n" });
    } else {
        for value in &plan.values {
            let name = if value.name.trim().is_empty() {
                value.id.as_str()
            } else {
                value.name.trim()
            };
            let _ = writeln!(out, "- {name}: {{{{{}}}}}", value.id);
        }
    }
    out.push_str(if chinese { "\n## 步骤\n\n" } else { "\n## Steps\n\n" });
    for (index, step) in plan.steps.iter().enumerate() {
        let title = step.title.trim();
        let text = step.text.trim();
        if text.is_empty() || text == title {
            let _ = writeln!(out, "{}. {title}", index + 1);
        } else {
            let _ = writeln!(out, "{}. **{title}** — {text}", index + 1);
        }
    }
    out.push_str(if chinese { "\n## 运行方式\n\n" } else { "\n## How to run\n\n" });
    let line = match (architecture, chinese) {
        (Architecture::SenAgent, true) => format!(
            "- 在 Sen 的控制电脑模式中打开技能库，选择录制「{recording}」并使用智能回放；每一步都会先由本地决策模型在当前屏幕上确认，确认后才执行。"
        ),
        (Architecture::SenAgent, false) => format!(
            "- Open the skill library in Sen's computer mode, pick the recording \"{recording}\" and start a smart replay; every step is confirmed on the current screen by the local decision model before it runs."
        ),
        (Architecture::Generic, true) => {
            "- 按上述顺序在桌面上执行每一步，执行前确认目标元素可见，执行后确认画面发生了预期变化。".to_string()
        }
        (Architecture::Generic, false) => {
            "- Perform the steps above in order on the desktop; before each step confirm the target is visible, and afterwards confirm the screen changed as expected.".to_string()
        }
    };
    out.push_str(&line);
    out.push('\n');
    out
}

pub fn propose_automation_plan(
    architecture: Architecture,
    analysis: &Analysis,
    manifest: &RecordingManifest,
    recording: &str,
) -> AutomationPlan {
    let chinese = prefers_chinese(analysis, manifest);
    AutomationPlan {
        architecture: architecture.id().to_string(),
        name: plan_name(analysis, manifest, recording),
        title: if analysis.title.trim().is_empty() {
            recording.to_string()
        } else {
            analysis.title.clone()
        },
        description: analysis.intent.clone(),
        summary: analysis.intent_rationale.clone(),
        schedule: AutomationSchedule::daily_at(
            9,
            0,
            if chinese {
                "每天 09:00".to_string()
            } else {
                "Every day at 09:00".to_string()
            },
        ),
        values: plan_values(manifest),
        steps: plan_steps(analysis, manifest, chinese)
            .into_iter()
            .map(|(label, detail)| AutomationStep { label, detail })
            .collect(),
        recording: recording.to_string(),
        smart: true,
        loop_count: manifest.run_config.map(|c| c.loop_count.max(1)).unwrap_or(1),
    }
}
