// SPDX-License-Identifier: MIT
// Copyright (c) 2025-2026 SenWeaver
// Licensed under the MIT License.

use crate::config::schema::{Config, ModelProviderConfig};

#[derive(Debug, Clone)]
pub struct ResolvedProvider {
    pub provider_id: String,
    pub family: String,
    pub base_url: String,
    pub api_key: Option<String>,
    pub key_hint: String,
}

#[derive(Debug, Clone, PartialEq, Eq)]
pub struct ConfiguredModel {
    pub provider_id: String,
    pub model: String,
}

const IMPLICIT_DEFAULT_PROVIDER: &str = "openrouter";
const FALLBACK_BASE_URL: &str = "https://api.openai.com/v1";

pub(crate) fn provider_family(provider_id: &str) -> String {
    let lower = provider_id.trim().to_ascii_lowercase();
    if crate::providers::is_qwen_intl_alias(&lower) || crate::providers::is_qwen_us_alias(&lower) {
        return "dashscope-intl".to_string();
    }
    if crate::providers::is_qwen_alias(&lower)
        || crate::providers::is_bailian_alias(&lower)
        || matches!(lower.as_str(), "alibaba" | "tongyi" | "wanx")
    {
        return "dashscope".to_string();
    }
    if crate::providers::is_zai_alias(&lower) || matches!(lower.as_str(), "glm-global" | "zhipu-global") {
        return "zai".to_string();
    }
    if crate::providers::is_glm_alias(&lower) || matches!(lower.as_str(), "zhipuai" | "cogview") {
        return "zhipu".to_string();
    }
    if crate::providers::is_minimax_cn_alias(&lower) {
        return "minimax".to_string();
    }
    if crate::providers::is_minimax_intl_alias(&lower) {
        return if lower == "minimax" {
            "minimax".to_string()
        } else {
            "minimax-intl".to_string()
        };
    }
    if crate::providers::is_doubao_alias(&lower) {
        return "volcengine".to_string();
    }
    match lower.as_str() {
        "openai" | "openai-codex" | "openai-responses" => "openai".to_string(),
        "gemini" | "google" => "gemini".to_string(),
        "xai" | "grok" => "xai".to_string(),
        "kling" | "klingai" | "kling-ai" => "kling".to_string(),
        _ => lower,
    }
}

pub(crate) fn family_group(family: &str) -> &str {
    match family {
        "dashscope" | "dashscope-intl" => "dashscope",
        "minimax" | "minimax-intl" => "minimax",
        "zhipu" | "zai" => "zhipu",
        other => other,
    }
}

fn family_base_url(family: &str) -> Option<&'static str> {
    Some(match family {
        "openai" => "https://api.openai.com/v1",
        "openrouter" => "https://openrouter.ai/api/v1",
        "deepseek" => "https://api.deepseek.com/v1",
        "gemini" => "https://generativelanguage.googleapis.com/v1beta",
        "groq" => "https://api.groq.com/openai/v1",
        "mistral" => "https://api.mistral.ai/v1",
        "xai" => "https://api.x.ai/v1",
        "elevenlabs" => "https://api.elevenlabs.io",
        "fal" => "https://fal.run",
        "volcengine" => "https://ark.cn-beijing.volces.com/api/v3",
        "minimax" => "https://api.minimaxi.com/v1",
        "minimax-intl" => "https://api.minimax.io/v1",
        "dashscope" => "https://dashscope.aliyuncs.com/api/v1",
        "dashscope-intl" => "https://dashscope-intl.aliyuncs.com/api/v1",
        "zhipu" => "https://open.bigmodel.cn/api/paas/v4",
        "zai" => "https://api.z.ai/api/paas/v4",
        "kling" => "https://api-beijing.klingai.com",
        _ => return None,
    })
}

fn custom_endpoint_url(provider_id: &str) -> Option<String> {
    let trimmed = provider_id.trim();
    let url = trimmed
        .strip_prefix("custom:")
        .or_else(|| trimmed.strip_prefix("anthropic-custom:"))?
        .trim()
        .trim_end_matches('/');
    if url.starts_with("http://") || url.starts_with("https://") {
        Some(url.to_string())
    } else {
        None
    }
}

pub(crate) fn env_keys_for(provider_id: &str) -> &'static [&'static str] {
    match provider_family(provider_id).as_str() {
        "openai" => &["OPENAI_API_KEY"],
        "anthropic" => &["ANTHROPIC_API_KEY"],
        "openrouter" => &["OPENROUTER_API_KEY"],
        "deepseek" => &["DEEPSEEK_API_KEY"],
        "gemini" => &["GEMINI_API_KEY", "GOOGLE_API_KEY"],
        "groq" => &["GROQ_API_KEY"],
        "mistral" => &["MISTRAL_API_KEY"],
        "xai" => &["XAI_API_KEY"],
        "elevenlabs" => &["ELEVENLABS_API_KEY"],
        "fal" => &["FAL_API_KEY", "FAL_KEY"],
        "volcengine" => &["ARK_API_KEY", "VOLCENGINE_API_KEY", "DOUBAO_API_KEY"],
        "minimax" | "minimax-intl" => &["MINIMAX_API_KEY"],
        "dashscope" | "dashscope-intl" => &["DASHSCOPE_API_KEY", "BAILIAN_API_KEY"],
        "zhipu" | "zai" => &["ZHIPUAI_API_KEY", "ZHIPU_API_KEY", "ZAI_API_KEY"],
        "kling" => &["KLING_API_KEY"],
        _ => &[],
    }
}

fn non_empty(value: Option<&str>) -> Option<&str> {
    value.map(str::trim).filter(|s| !s.is_empty())
}

pub fn default_provider_id(config: &Config) -> String {
    non_empty(config.default_provider.as_deref())
        .unwrap_or(IMPLICIT_DEFAULT_PROVIDER)
        .to_string()
}

pub fn is_default_provider(config: &Config, provider_id: &str) -> bool {
    let wanted = provider_family(provider_id);
    !wanted.is_empty() && wanted == provider_family(&default_provider_id(config))
}

fn profile_key(profile: &ModelProviderConfig) -> Option<&str> {
    non_empty(profile.api_key.as_deref())
}

fn preset_family(profile: &ModelProviderConfig) -> Option<String> {
    non_empty(profile.preset_id.as_deref()).map(provider_family)
}

fn own_profile<'a>(
    config: &'a Config,
    provider_id: &str,
) -> Option<(&'a String, &'a ModelProviderConfig)> {
    let wanted = provider_id.trim();
    if wanted.is_empty() {
        return None;
    }
    if let Some(entry) = config.model_providers.get_key_value(wanted) {
        return Some(entry);
    }
    let mut same_name: Vec<(&String, &ModelProviderConfig)> = config
        .model_providers
        .iter()
        .filter(|(id, _)| id.trim().eq_ignore_ascii_case(wanted))
        .collect();
    same_name.sort_by(|a, b| a.0.cmp(b.0));
    same_name.into_iter().next()
}

fn related_profiles<'a>(
    config: &'a Config,
    family: &str,
) -> Vec<(&'a String, &'a ModelProviderConfig)> {
    let mut related: Vec<(&String, &ModelProviderConfig)> = config
        .model_providers
        .iter()
        .filter(|(id, profile)| {
            family_group(&provider_family(id)) == family_group(family)
                || preset_family(profile)
                    .as_deref()
                    .is_some_and(|preset| family_group(preset) == family_group(family))
        })
        .collect();
    related.sort_by(|a, b| {
        is_default_provider(config, b.0)
            .cmp(&is_default_provider(config, a.0))
            .then_with(|| profile_key(b.1).is_some().cmp(&profile_key(a.1).is_some()))
            .then_with(|| a.0.cmp(b.0))
    });
    related
}

pub(crate) fn wire_family(config: &Config, provider_id: &str) -> String {
    let family = provider_family(provider_id);
    if family_base_url(&family).is_some() {
        return family;
    }
    own_profile(config, provider_id)
        .and_then(|(_, profile)| preset_family(profile))
        .filter(|preset| family_base_url(preset).is_some())
        .unwrap_or(family)
}

fn env_key_value(family: &str) -> Option<String> {
    let read = |var: &str| {
        std::env::var(var)
            .ok()
            .map(|value| value.trim().to_string())
            .filter(|value| !value.is_empty())
    };
    if family == "kling" {
        if let (Some(access), Some(secret)) = (read("KLING_ACCESS_KEY"), read("KLING_SECRET_KEY")) {
            return Some(format!("{access}:{secret}"));
        }
    }
    env_keys_for(family).iter().find_map(|var| read(var))
}

fn global_key_for(config: &Config, provider_id: &str) -> Option<String> {
    if !is_default_provider(config, provider_id) {
        return None;
    }
    non_empty(config.api_key.as_deref()).map(str::to_string)
}

fn profile_base_url(profile: &ModelProviderConfig, family: &str) -> String {
    non_empty(profile.base_url.as_deref())
        .map(|url| url.trim_end_matches('/').to_string())
        .unwrap_or_else(|| family_base_url(family).unwrap_or(FALLBACK_BASE_URL).to_string())
}

fn endpoint_for(config: &Config, provider_id: &str) -> (String, Option<String>) {
    let family = wire_family(config, provider_id);
    if let Some((id, profile)) = own_profile(config, provider_id) {
        let key = profile_key(profile)
            .map(str::to_string)
            .or_else(|| global_key_for(config, id))
            .or_else(|| env_key_value(&family));
        return (profile_base_url(profile, &family), key);
    }
    for (id, profile) in related_profiles(config, &family) {
        let key = profile_key(profile)
            .map(str::to_string)
            .or_else(|| global_key_for(config, id));
        if key.is_some() {
            return (profile_base_url(profile, &wire_family(config, id)), key);
        }
    }
    let known_url =
        custom_endpoint_url(provider_id).or_else(|| family_base_url(&family).map(str::to_string));
    match known_url {
        Some(url) => {
            let key = global_key_for(config, provider_id).or_else(|| env_key_value(&family));
            (url, key)
        }
        None => (FALLBACK_BASE_URL.to_string(), env_key_value(&family)),
    }
}

pub fn usable_key(config: &Config, provider_id: &str) -> Option<String> {
    endpoint_for(config, provider_id).1
}

pub fn provider_has_key(config: &Config, provider_id: &str) -> bool {
    usable_key(config, provider_id).is_some()
}

pub fn key_setup_hint(config: &Config, provider_id: &str) -> String {
    let id = provider_id.trim();
    let mut hint = format!(
        "set `model_providers.{id}.api_key` in the config (desktop: Settings → Providers → add or open `{id}` and fill in its API key)"
    );
    let env_vars = env_keys_for(&wire_family(config, id));
    if !env_vars.is_empty() {
        hint.push_str(&format!(
            ", or export the {} environment variable",
            env_vars.join(" / ")
        ));
    }
    if is_default_provider(config, id) {
        hint.push_str("; as the default provider it also accepts the top-level `api_key`");
    }
    hint
}

fn profile_lists_model(profile: &ModelProviderConfig, needle: &str, exact: bool) -> bool {
    let matches = |candidate: &str| {
        let candidate = candidate.trim();
        if exact {
            candidate == needle
        } else {
            candidate.eq_ignore_ascii_case(needle)
        }
    };
    profile.model_names.iter().any(|m| matches(m)) || profile.models.values().any(|m| matches(m))
}

fn sorted_provider_ids(config: &Config) -> Vec<&String> {
    let rank = |id: &String| {
        (
            !is_default_provider(config, id),
            !provider_has_key(config, id),
        )
    };
    let mut ids: Vec<&String> = config.model_providers.keys().collect();
    ids.sort_by(|a, b| rank(a).cmp(&rank(b)).then_with(|| a.cmp(b)));
    ids
}

pub fn provider_for_model(config: &Config, model: &str) -> Option<String> {
    let needle = model.trim();
    if needle.is_empty() {
        return None;
    }
    let ids = sorted_provider_ids(config);
    for exact in [true, false] {
        for id in &ids {
            let Some(profile) = config.model_providers.get(*id) else {
                continue;
            };
            if profile_lists_model(profile, needle, exact) {
                return Some((*id).clone());
            }
        }
    }
    None
}

pub fn configured_models_of_type(config: &Config, model_type: &str) -> Vec<ConfiguredModel> {
    let mut out: Vec<ConfiguredModel> = Vec::new();
    for id in sorted_provider_ids(config) {
        let Some(profile) = config.model_providers.get(id) else {
            continue;
        };
        for model in profile.effective_model_names() {
            if model_supports_media_type(profile, &model, model_type) {
                out.push(ConfiguredModel {
                    provider_id: id.clone(),
                    model,
                });
            }
        }
    }
    out
}

fn model_supports_media_type(
    profile: &ModelProviderConfig,
    model: &str,
    model_type: &str,
) -> bool {
    let trimmed = model.trim();
    if profile.model_types.contains_key(trimmed) {
        return profile.model_supports_type(trimmed, model_type);
    }
    crate::config::classify_model_type(trimmed)
        .iter()
        .any(|kind| kind == model_type)
}

pub fn model_ready(config: &Config, model_type: &str, model: &str) -> bool {
    configured_models_of_type(config, model_type)
        .iter()
        .any(|entry| {
            entry.model.eq_ignore_ascii_case(model) && provider_has_key(config, &entry.provider_id)
        })
}

pub fn resolve(config: &Config, provider_hint: Option<&str>, model: &str) -> ResolvedProvider {
    let requested = non_empty(provider_hint)
        .map(str::to_string)
        .or_else(|| provider_for_model(config, model))
        .or_else(|| non_empty(config.default_provider.as_deref()).map(str::to_string))
        .unwrap_or_else(|| "openai".to_string());
    let provider_id = own_profile(config, &requested)
        .map(|(id, _)| id.clone())
        .unwrap_or(requested);
    let family = wire_family(config, &provider_id);
    let (base_url, api_key) = endpoint_for(config, &provider_id);
    let key_hint = key_setup_hint(config, &provider_id);

    ResolvedProvider {
        provider_id,
        family,
        base_url,
        api_key,
        key_hint,
    }
}
