// SPDX-License-Identifier: MIT
// Copyright (c) 2025-2026 SenWeaver
// Licensed under the MIT License.
use std::sync::OnceLock;

use super::registry::{CommandContext, CommandRegistry};

#[derive(Debug, Clone)]
pub enum SlashOutcome {
    NotCommand,
    Quit,
    Clear,
    Handled { success: bool, message: String },
    Followup {
        message: Option<String>,
        prompt: String,
    },
}

pub fn global_registry() -> &'static CommandRegistry {
    static REGISTRY: OnceLock<CommandRegistry> = OnceLock::new();
    REGISTRY.get_or_init(CommandRegistry::from_inventory)
}

pub async fn dispatch_slash_input(raw: &str) -> SlashOutcome {
    let (session_id, cwd, is_interactive, is_remote) = match crate::bootstrap::try_get_state() {
        Some(bs) => bs.read(|state| {
            (
                state.session_id.0.clone(),
                state.cwd.clone(),
                state.is_interactive,
                state.is_remote_mode,
            )
        }),
        None => (
            uuid::Uuid::new_v4().to_string(),
            std::env::current_dir().unwrap_or_default(),
            true,
            false,
        ),
    };
    dispatch_slash_input_scoped(raw, session_id, cwd, is_interactive, is_remote).await
}

pub async fn dispatch_slash_input_scoped(
    raw: &str,
    session_id: String,
    cwd: std::path::PathBuf,
    is_interactive: bool,
    is_remote: bool,
) -> SlashOutcome {
    let trimmed = raw.trim();
    if !trimmed.starts_with('/') {
        return SlashOutcome::NotCommand;
    }

    let registry = global_registry();
    match crate::agent::repl_command::parse_repl_input(trimmed, registry) {
        crate::agent::repl_command::ReplCommand::Quit => SlashOutcome::Quit,
        crate::agent::repl_command::ReplCommand::Clear => SlashOutcome::Clear,
        crate::agent::repl_command::ReplCommand::Slash { name, args } => {
            let ctx = CommandContext {
                session_id,
                cwd,
                args,
                raw_input: trimmed.to_string(),
                is_interactive,
                is_remote,
            };
            let result = registry.execute(&name, ctx).await;
            match result.followup_prompt {
                Some(prompt) => SlashOutcome::Followup {
                    message: result.message,
                    prompt,
                },
                None => SlashOutcome::Handled {
                    success: result.success,
                    message: result.message.unwrap_or_default(),
                },
            }
        }
        _ => {
            if let Some(prompt) = activate_skill_slash_input(trimmed, &cwd) {
                return SlashOutcome::Followup {
                    message: None,
                    prompt,
                };
            }
            let cmd_token = trimmed
                .split_whitespace()
                .next()
                .unwrap_or(trimmed)
                .to_string();
            SlashOutcome::Handled {
                success: false,
                message: format!("Unknown command: {cmd_token}. Type /help to list available commands."),
            }
        }
    }
}

fn normalize_skill_match_name(name: &str) -> String {
    name.trim()
        .trim_start_matches('/')
        .to_ascii_lowercase()
        .replace('_', "-")
}

pub fn activate_skill_slash_input(raw: &str, cwd: &std::path::Path) -> Option<String> {
    let cfg = crate::services::try_get_services()
        .map(|svc| svc.config())
        .unwrap_or_else(|| std::sync::Arc::new(crate::config::Config::default()));
    let skills = crate::skills::load_skills_with_config(cwd, &cfg);
    if skills.is_empty() {
        return None;
    }
    let mut selected: Vec<String> = Vec::new();
    let mut request = String::new();
    let mut consuming = true;
    for line in raw.lines() {
        let trimmed_line = line.trim();
        if consuming {
            if trimmed_line.is_empty() {
                continue;
            }
            if let Some(after) = trimmed_line.strip_prefix('/') {
                let mut parts = after.splitn(2, char::is_whitespace);
                let token = parts.next().unwrap_or("");
                let target = normalize_skill_match_name(token);
                if let Some(skill) = skills
                    .iter()
                    .find(|skill| normalize_skill_match_name(&skill.name) == target)
                {
                    if !selected.iter().any(|name| name == &skill.name) {
                        selected.push(skill.name.clone());
                    }
                    let remainder = parts.next().unwrap_or("").trim();
                    if !remainder.is_empty() {
                        request.push_str(remainder);
                        request.push('\n');
                    }
                    continue;
                }
            }
            consuming = false;
        }
        request.push_str(line);
        request.push('\n');
    }
    if selected.is_empty() {
        return None;
    }
    let list = selected
        .iter()
        .map(|name| format!("`{name}`"))
        .collect::<Vec<_>>()
        .join(", ");
    let directive = format!(
        "[Activated skills]\nThe user selected these skills for this turn: {list}. \
         Before acting, load each selected skill with `read_skill(name=\"<skill name>\")` \
         when its full instructions are not already present in your context, then follow \
         the skill's workflow strictly."
    );
    let request = request.trim();
    Some(if request.is_empty() {
        directive
    } else {
        format!("{directive}\n\n{request}")
    })
}
