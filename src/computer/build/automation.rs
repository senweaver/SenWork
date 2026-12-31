// SPDX-License-Identifier: MIT
// Copyright (c) 2025-2026 SenWeaver
// Licensed under the MIT License.

use anyhow::{anyhow, Result};
use serde::{Deserialize, Serialize};
use std::collections::BTreeMap;
use std::path::Path;

use super::skill::slugify_skill_name;
use super::values::FixedValue;

pub const AUTOMATION_PLAN_FILE: &str = "automation-plan.json";
pub const BUILT_AUTOMATION_FILE: &str = "built-automation.json";

#[derive(Debug, Clone, Serialize, Deserialize)]
#[serde(rename_all = "camelCase")]
pub struct TimeOfDay {
    pub hour: u32,
    pub minute: u32,
}

#[derive(Debug, Clone, Serialize, Deserialize)]
#[serde(tag = "kind", rename_all = "lowercase")]
pub enum AutomationSchedule {
    #[serde(rename_all = "camelCase")]
    Single {
        #[serde(default)]
        natural_language: String,
        #[serde(default)]
        days: Vec<u32>,
        time: TimeOfDay,
    },
    #[serde(rename_all = "camelCase")]
    Interval {
        #[serde(default)]
        natural_language: String,
        #[serde(default)]
        days: Vec<u32>,
        #[serde(default = "default_interval_minutes")]
        interval_minutes: u32,
        anchor: TimeOfDay,
    },
    #[serde(rename_all = "camelCase")]
    Multi {
        #[serde(default)]
        natural_language: String,
        #[serde(default)]
        days: Vec<u32>,
        times: Vec<TimeOfDay>,
    },
}

fn default_interval_minutes() -> u32 {
    60
}

fn day_field(days: &[u32]) -> String {
    if days.is_empty() {
        return "*".to_string();
    }
    let mut unique: Vec<u32> = days.iter().map(|d| d % 7).collect();
    unique.sort_unstable();
    unique.dedup();
    unique
        .iter()
        .map(|d| d.to_string())
        .collect::<Vec<_>>()
        .join(",")
}

impl AutomationSchedule {
    pub fn daily_at(hour: u32, minute: u32, natural_language: String) -> Self {
        AutomationSchedule::Single {
            natural_language,
            days: Vec::new(),
            time: TimeOfDay {
                hour: hour.min(23),
                minute: minute.min(59),
            },
        }
    }

    pub fn cron_exprs(&self) -> Vec<String> {
        match self {
            AutomationSchedule::Single { days, time, .. } => vec![format!(
                "{} {} * * {}",
                time.minute.min(59),
                time.hour.min(23),
                day_field(days)
            )],
            AutomationSchedule::Interval {
                days,
                interval_minutes,
                anchor,
                ..
            } => {
                let n = (*interval_minutes).clamp(1, 1440);
                let dow = day_field(days);
                if n < 60 && 60 % n == 0 {
                    vec![format!("{}/{} * * * {dow}", anchor.minute.min(59) % n, n)]
                } else if n % 60 == 0 && 24 % (n / 60) == 0 {
                    let hours = n / 60;
                    vec![format!(
                        "{} {}/{} * * {dow}",
                        anchor.minute.min(59),
                        anchor.hour.min(23) % hours,
                        hours
                    )]
                } else {
                    vec![format!(
                        "{} {} * * {dow}",
                        anchor.minute.min(59),
                        anchor.hour.min(23)
                    )]
                }
            }
            AutomationSchedule::Multi { days, times, .. } => {
                let dow = day_field(days);
                let mut by_minute: BTreeMap<u32, Vec<u32>> = BTreeMap::new();
                for time in times {
                    by_minute
                        .entry(time.minute.min(59))
                        .or_default()
                        .push(time.hour.min(23));
                }
                if by_minute.is_empty() {
                    by_minute.insert(0, vec![9]);
                }
                by_minute
                    .into_iter()
                    .map(|(minute, mut hours)| {
                        hours.sort_unstable();
                        hours.dedup();
                        let hours = hours
                            .iter()
                            .map(|h| h.to_string())
                            .collect::<Vec<_>>()
                            .join(",");
                        format!("{minute} {hours} * * {dow}")
                    })
                    .collect()
            }
        }
    }
}

#[derive(Debug, Clone, Serialize, Deserialize)]
#[serde(rename_all = "camelCase")]
pub struct AutomationStep {
    #[serde(default)]
    pub label: String,
    #[serde(default, alias = "prompt")]
    pub detail: String,
}

fn default_smart() -> bool {
    true
}

fn default_loop_count() -> u32 {
    1
}

#[derive(Debug, Clone, Serialize, Deserialize)]
#[serde(rename_all = "camelCase")]
pub struct AutomationPlan {
    pub architecture: String,
    pub name: String,
    pub title: String,
    pub description: String,
    #[serde(default)]
    pub summary: String,
    pub schedule: AutomationSchedule,
    #[serde(default)]
    pub values: Vec<FixedValue>,
    #[serde(default)]
    pub steps: Vec<AutomationStep>,
    #[serde(default)]
    pub recording: String,
    #[serde(default = "default_smart")]
    pub smart: bool,
    #[serde(default = "default_loop_count")]
    pub loop_count: u32,
}

#[derive(Debug, Clone, Serialize, Deserialize)]
#[serde(rename_all = "camelCase")]
pub struct BuiltAutomation {
    pub version: u32,
    pub session_id: String,
    pub architecture: String,
    pub name: String,
    pub description: String,
    pub schedule: AutomationSchedule,
    #[serde(default)]
    pub steps: Vec<AutomationStep>,
    #[serde(default)]
    pub values: Vec<FixedValue>,
    #[serde(default)]
    pub recording: String,
    #[serde(default = "default_smart")]
    pub smart: bool,
    #[serde(default = "default_loop_count")]
    pub loop_count: u32,
    pub created_at: i64,
    #[serde(default, skip_serializing_if = "Option::is_none")]
    pub exported_path: Option<String>,
}

impl BuiltAutomation {
    pub fn value_map(&self) -> BTreeMap<String, String> {
        self.values
            .iter()
            .map(|v| (v.id.clone(), v.value.clone()))
            .collect()
    }

    pub fn job_spec(&self) -> crate::cron::ComputerJobSpec {
        crate::cron::ComputerJobSpec {
            mode: crate::cron::ComputerJobMode::Replay,
            recording: Some(self.recording.clone()),
            task: None,
            smart: self.smart,
            values: self.value_map(),
            loop_count: Some(self.loop_count.max(1)),
            interval_ms: None,
            max_steps: None,
            step_delay_ms: None,
        }
    }
}

pub fn built_from_plan(session_id: &str, plan: &AutomationPlan) -> Result<BuiltAutomation> {
    if plan.recording.trim().is_empty() {
        return Err(anyhow!("an automation needs the recording it replays"));
    }
    Ok(BuiltAutomation {
        version: 2,
        session_id: session_id.to_string(),
        architecture: plan.architecture.clone(),
        name: slugify_skill_name(&plan.name),
        description: plan.description.clone(),
        schedule: plan.schedule.clone(),
        steps: plan.steps.clone(),
        values: plan.values.clone(),
        recording: plan.recording.trim().to_string(),
        smart: plan.smart,
        loop_count: plan.loop_count.max(1),
        created_at: chrono::Utc::now().timestamp_millis(),
        exported_path: None,
    })
}

pub fn render_automation_json(built: &BuiltAutomation) -> String {
    let obj = serde_json::json!({
        "name": slugify_skill_name(&built.name),
        "description": built.description,
        "schedule": built.schedule,
        "cron": built.schedule.cron_exprs(),
        "computer": built.job_spec(),
        "steps": built.steps,
    });
    serde_json::to_string_pretty(&obj).unwrap_or_default() + "\n"
}

pub fn save_plan(dir: &Path, plan: &AutomationPlan) {
    if let Ok(bytes) = serde_json::to_vec_pretty(plan) {
        let _ = std::fs::write(dir.join(AUTOMATION_PLAN_FILE), bytes);
    }
}

pub fn load_plan(dir: &Path) -> Option<AutomationPlan> {
    let content = std::fs::read_to_string(dir.join(AUTOMATION_PLAN_FILE)).ok()?;
    serde_json::from_str(&content).ok()
}

pub fn persist_built(dir: &Path, built: &BuiltAutomation) {
    if let Ok(bytes) = serde_json::to_vec_pretty(built) {
        let _ = std::fs::write(dir.join(BUILT_AUTOMATION_FILE), bytes);
    }
}
