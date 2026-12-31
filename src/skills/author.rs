// SPDX-License-Identifier: MIT
// Copyright (c) 2025-2026 SenWeaver
// Licensed under the MIT License.

use std::time::Duration;

use anyhow::{bail, Context};
use serde::Serialize;

use crate::config::Config;
use crate::providers::{ChatMessage, Provider};

const MAX_MESSAGE_CHARS: usize = 2_400;
const MAX_TRANSCRIPT_CHARS: usize = 48_000;
const MAX_TOOL_LINES: usize = 60;
const DRAFT_TIMEOUT: Duration = Duration::from_secs(180);

#[derive(Debug, Clone, Serialize)]
#[serde(rename_all = "camelCase")]
pub struct SkillDraft {
    pub name: String,
    pub description: String,
    pub content: String,
}

fn clip(text: &str, max: usize) -> String {
    let trimmed = text.trim();
    if trimmed.chars().count() <= max {
        return trimmed.to_string();
    }
    let mut out: String = trimmed.chars().take(max).collect();
    out.push_str(" …");
    out
}

fn transcript(messages: &[ChatMessage]) -> String {
    let mut parts: Vec<String> = Vec::new();
    for message in messages {
        if message.role != "user" && message.role != "assistant" {
            continue;
        }
        let content = message.content.trim();
        if content.is_empty() || (content.starts_with('{') && content.contains("\"tool_calls\"")) {
            continue;
        }
        parts.push(format!(
            "[{}]\n{}",
            message.role,
            clip(content, MAX_MESSAGE_CHARS)
        ));
    }
    let mut out = String::new();
    for part in parts.iter().rev() {
        if out.chars().count() + part.chars().count() > MAX_TRANSCRIPT_CHARS {
            break;
        }
        out = if out.is_empty() {
            part.clone()
        } else {
            format!("{part}\n\n{out}")
        };
    }
    out
}

fn tool_summary(messages: &[ChatMessage]) -> String {
    let calls = super::creator::extract_tool_calls_from_history(messages);
    calls
        .iter()
        .take(MAX_TOOL_LINES)
        .map(|call| format!("- {}: {}", call.name, clip(&call.args.to_string(), 160)))
        .collect::<Vec<_>>()
        .join("\n")
}

fn frontmatter_value(content: &str, key: &str) -> Option<String> {
    let rest = content.strip_prefix("---\n")?;
    let end = rest.find("\n---")?;
    rest[..end].lines().find_map(|line| {
        let (name, value) = line.split_once(':')?;
        (name.trim() == key)
            .then(|| value.trim().trim_matches(|c| c == '"' || c == '\'').to_string())
            .filter(|value| !value.is_empty())
    })
}

fn strip_fence(raw: &str) -> String {
    let trimmed = raw.trim();
    let without_open = trimmed
        .strip_prefix("```markdown")
        .or_else(|| trimmed.strip_prefix("```md"))
        .or_else(|| trimmed.strip_prefix("```"))
        .unwrap_or(trimmed);
    let without_close = without_open.trim_end().strip_suffix("```").unwrap_or(without_open);
    without_close.trim().replace("\r\n", "\n")
}

async fn build_provider(config: &Config) -> anyhow::Result<(Box<dyn Provider>, String)> {
    let model = crate::providers::resolve_default_model(config)?;
    let provider_raw = config
        .default_provider
        .clone()
        .unwrap_or_else(|| "openrouter".to_string());
    let provider_name = crate::providers::resolve_runtime_provider_name(&provider_raw, config);
    let options = crate::providers::ProviderRuntimeOptions {
        auth_profile_override: None,
        provider_api_url: config.api_url.clone(),
        sen_dir: config.config_path.parent().map(std::path::PathBuf::from),
        secrets_encrypt: config.secrets.encrypt,
        reasoning_enabled: config.runtime.reasoning_enabled,
        reasoning_effort: config.runtime.reasoning_effort.clone(),
        provider_timeout_secs: Some(config.provider_timeout_secs),
        extra_headers: crate::providers::merged_extra_headers_for_config(config),
        api_path: config.api_path.clone(),
        provider_max_tokens: config.provider_max_tokens,
        model_context_windows: config.model_context_windows.clone(),
        model_providers: config.model_providers.clone(),
    };
    let provider = crate::providers::create_resilient_runtime_provider_async(
        provider_name,
        config.api_key.clone(),
        config.api_url.clone(),
        options,
    )
    .await
    .context("cannot create the model provider")?;
    Ok((provider, model))
}

pub async fn draft_from_conversation(
    config: &Config,
    messages: &[ChatMessage],
    focus: Option<&str>,
) -> anyhow::Result<SkillDraft> {
    let conversation = transcript(messages);
    if conversation.trim().is_empty() {
        bail!("the conversation has no messages to learn from");
    }
    let tools = tool_summary(messages);
    let focus = focus
        .map(str::trim)
        .filter(|f| !f.is_empty())
        .map(|f| format!("\nThe user wants the skill to focus on: {f}\n"))
        .unwrap_or_default();
    let system = "You turn successful conversations into reusable agent skills. A skill is a \
                  Markdown playbook (SKILL.md) that another AI agent loads to repeat the same kind \
                  of task reliably for new inputs.";
    let prompt = format!(
        "Write a SKILL.md that captures the reusable workflow demonstrated in the conversation \
         below.{focus}\n\
         Requirements:\n\
         - Start with YAML frontmatter containing exactly `name` (lowercase kebab-case, at most 48 \
         characters) and `description` (one sentence saying what the skill does and when to use it).\n\
         - Then sections: `# <Title>`, `## When to use`, `## Inputs to collect`, `## Procedure` \
         (numbered, concrete steps naming the tools to call and their key arguments), \
         `## Quality checks`, `## Pitfalls`.\n\
         - Generalize: replace one-off names, paths, numbers and secrets with placeholders such as \
         <project-folder>; never include API keys, tokens or personal data.\n\
         - Keep what actually worked; drop dead ends.\n\
         - Write in the same language the user used in the conversation.\n\
         - Output ONLY the SKILL.md content, no commentary.\n\n\
         ## Tools used in the conversation\n{}\n\n## Conversation\n{conversation}",
        if tools.is_empty() { "(none recorded)".to_string() } else { tools }
    );
    let (provider, model) = build_provider(config).await?;
    let reply = tokio::time::timeout(
        DRAFT_TIMEOUT,
        provider.chat_with_system(Some(system), &prompt, &model, 0.3),
    )
    .await
    .map_err(|_| anyhow::anyhow!("the model did not answer in time"))??;
    let content = strip_fence(&reply);
    if !content.starts_with("---\n") {
        bail!("the model did not return a SKILL.md with frontmatter");
    }
    let name = frontmatter_value(&content, "name")
        .and_then(|name| super::archive::sanitize_skill_name(&name))
        .unwrap_or_else(|| "conversation-skill".to_string());
    let description = frontmatter_value(&content, "description").unwrap_or_default();
    Ok(SkillDraft {
        name,
        description,
        content,
    })
}
