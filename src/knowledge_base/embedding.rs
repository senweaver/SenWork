// SPDX-License-Identifier: MIT
// Copyright (c) 2025-2026 SenWeaver
// Licensed under the MIT License.

use std::path::Path;

use serde::{Deserialize, Serialize};

use crate::config::schema::{classify_model_type, sanitize_model_types, Config, ModelProviderConfig};
use crate::memory::embeddings::{CohereEmbedding, EmbeddingProvider, OpenAiEmbedding};

pub const PREFERENCE_FILE: &str = "embedding.json";

#[derive(Debug, Clone, Default, Serialize, Deserialize, PartialEq, Eq)]
#[serde(rename_all = "camelCase", default)]
pub struct EmbeddingPreference {
    pub provider_id: Option<String>,
    pub model: Option<String>,
    pub dimensions: Option<usize>,
}

impl EmbeddingPreference {
    pub fn normalized(mut self) -> Self {
        self.provider_id = self
            .provider_id
            .map(|value| value.trim().to_string())
            .filter(|value| !value.is_empty());
        self.model = self
            .model
            .map(|value| value.trim().to_string())
            .filter(|value| !value.is_empty());
        self.dimensions = self.dimensions.filter(|value| *value > 0);
        self
    }

    pub fn is_auto(&self) -> bool {
        self.provider_id.is_none() && self.model.is_none()
    }
}

#[derive(Debug, Clone, Serialize)]
#[serde(rename_all = "camelCase")]
pub struct EmbeddingOption {
    pub provider_id: String,
    pub provider_name: String,
    pub model: String,
    pub dimensions: usize,
}

#[derive(Debug, Clone)]
pub struct ResolvedEmbedding {
    pub provider_id: Option<String>,
    pub provider_name: String,
    pub model: String,
    pub base_url: String,
    pub api_key: Option<String>,
    pub expected_dimensions: usize,
    pub request_dimensions: usize,
    pub source: &'static str,
    pub identity: String,
    pub cohere: bool,
}

pub fn read_preference(root: &Path) -> EmbeddingPreference {
    std::fs::read_to_string(root.join(PREFERENCE_FILE))
        .ok()
        .and_then(|raw| serde_json::from_str::<EmbeddingPreference>(&raw).ok())
        .map(EmbeddingPreference::normalized)
        .unwrap_or_default()
}

pub fn write_preference(root: &Path, preference: &EmbeddingPreference) -> anyhow::Result<()> {
    std::fs::create_dir_all(root)?;
    let bytes = serde_json::to_vec_pretty(&preference.clone().normalized())?;
    crate::util::atomic_write(&root.join(PREFERENCE_FILE), &bytes)?;
    Ok(())
}

pub fn known_dimensions(model: &str) -> usize {
    let lower = model.trim().to_ascii_lowercase();
    let exact = match lower.as_str() {
        "text-embedding-3-small" => Some(1536),
        "text-embedding-3-large" => Some(3072),
        "text-embedding-ada-002" => Some(1536),
        "text-embedding-v1" => Some(1536),
        "text-embedding-v2" => Some(1536),
        "text-embedding-v3" => Some(1024),
        "text-embedding-v4" => Some(1024),
        "embed-english-v3.0" | "embed-multilingual-v3.0" => Some(1024),
        "embed-english-v2.0" | "embed-multilingual-v2.0" => Some(1536),
        "bge-m3" => Some(1024),
        "bge-large-zh-v1.5" | "bge-large-en-v1.5" => Some(1024),
        "bge-small-zh-v1.5" | "bge-small-en-v1.5" => Some(512),
        "bge-base-en-v1.5" | "bge-base-zh-v1.5" => Some(768),
        "nomic-embed-text" | "nomic-embed-text:v1.5" => Some(768),
        "mxbai-embed-large" => Some(1024),
        "all-minilm" | "all-minilm:l6-v2" => Some(384),
        "gemini-embedding-001" => Some(3072),
        "text-embedding-004" => Some(768),
        "qwen3-embedding-0.6b" => Some(1024),
        "qwen3-embedding-4b" => Some(2560),
        "qwen3-embedding-8b" => Some(4096),
        _ => None,
    };
    if let Some(value) = exact {
        return value;
    }
    if lower.contains("bge-m3") || lower.contains("bge-large") {
        return 1024;
    }
    if lower.contains("bge-small") {
        return 512;
    }
    if lower.contains("bge-base") {
        return 768;
    }
    if lower.contains("embedding-3-large") {
        return 3072;
    }
    if lower.contains("embedding-3-small") || lower.contains("ada-002") {
        return 1536;
    }
    if lower.contains("nomic-embed") || lower.contains("text-embedding-004") {
        return 768;
    }
    0
}

pub fn is_embedding_model(profile: &ModelProviderConfig, model: &str) -> bool {
    let needle = model.trim();
    if needle.is_empty() {
        return false;
    }
    if let Some(types) = profile.model_types.get(needle) {
        let sanitized = sanitize_model_types(types.iter().map(String::as_str));
        if !sanitized.is_empty() {
            return sanitized.iter().any(|value| value == "embedding");
        }
    }
    classify_model_type(needle)
        .iter()
        .any(|value| value == "embedding")
}

pub fn provider_display_name(id: &str, profile: &ModelProviderConfig) -> String {
    profile
        .name
        .as_deref()
        .map(str::trim)
        .filter(|value| !value.is_empty())
        .unwrap_or(id)
        .to_string()
}

fn provider_supports_embeddings(profile: &ModelProviderConfig) -> bool {
    let wire = crate::config::wire_api_to_api_format(profile.wire_api.as_deref());
    if wire == "anthropic" {
        return false;
    }
    let preset = profile
        .preset_id
        .as_deref()
        .unwrap_or("")
        .trim()
        .to_ascii_lowercase();
    preset != "anthropic"
}

fn default_base_url(id: &str, preset: Option<&str>) -> Option<String> {
    let key = preset
        .map(str::trim)
        .filter(|value| !value.is_empty())
        .unwrap_or(id)
        .to_ascii_lowercase();
    let url = match key.as_str() {
        "openai" => "https://api.openai.com/v1",
        "openai-codex" => "https://api.openai.com/v1",
        "openrouter" => "https://openrouter.ai/api/v1",
        "cohere" => "https://api.cohere.com",
        "ollama" => "http://localhost:11434/v1",
        "gemini" | "google" | "google-ai" => "https://generativelanguage.googleapis.com/v1beta/openai",
        "dashscope" | "aliyun" | "qwen" => "https://dashscope.aliyuncs.com/compatible-mode/v1",
        "zhipu" | "glm" => "https://open.bigmodel.cn/api/paas/v4",
        "siliconflow" => "https://api.siliconflow.cn/v1",
        "moonshot" => "https://api.moonshot.cn/v1",
        "minimax-cn" | "minimax" => "https://api.minimaxi.com/v1",
        "mistral" => "https://api.mistral.ai/v1",
        "groq" => "https://api.groq.com/openai/v1",
        "together" => "https://api.together.xyz/v1",
        _ => return None,
    };
    Some(url.to_string())
}

fn resolve_base_url(id: &str, profile: &ModelProviderConfig) -> Option<String> {
    profile
        .base_url
        .as_deref()
        .map(str::trim)
        .filter(|value| !value.is_empty())
        .map(str::to_string)
        .or_else(|| default_base_url(id, profile.preset_id.as_deref()))
}

fn env_keys_for(id: &str, preset: Option<&str>) -> &'static [&'static str] {
    let key = preset
        .map(str::trim)
        .filter(|value| !value.is_empty())
        .unwrap_or(id)
        .to_ascii_lowercase();
    match key.as_str() {
        "openai" | "openai-codex" => &["OPENAI_API_KEY"],
        "openrouter" => &["OPENROUTER_API_KEY"],
        "cohere" => &["COHERE_API_KEY"],
        "gemini" | "google" | "google-ai" => &["GEMINI_API_KEY", "GOOGLE_API_KEY"],
        "dashscope" | "aliyun" | "qwen" => &["DASHSCOPE_API_KEY"],
        "zhipu" | "glm" => &["ZHIPU_API_KEY"],
        "siliconflow" => &["SILICONFLOW_API_KEY"],
        "moonshot" => &["MOONSHOT_API_KEY"],
        "minimax-cn" | "minimax" => &["MINIMAX_API_KEY"],
        "mistral" => &["MISTRAL_API_KEY"],
        "groq" => &["GROQ_API_KEY"],
        "together" => &["TOGETHER_API_KEY"],
        "deepseek" => &["DEEPSEEK_API_KEY"],
        _ => &[],
    }
}

fn resolve_api_key(id: &str, profile: &ModelProviderConfig, config: &Config) -> Option<String> {
    if let Some(key) = profile
        .api_key
        .as_deref()
        .map(str::trim)
        .filter(|value| !value.is_empty())
    {
        return Some(key.to_string());
    }
    for name in env_keys_for(id, profile.preset_id.as_deref()) {
        if let Ok(value) = std::env::var(name) {
            let trimmed = value.trim();
            if !trimmed.is_empty() {
                return Some(trimmed.to_string());
            }
        }
    }
    if profile.requires_openai_auth {
        if let Ok(value) = std::env::var("OPENAI_API_KEY") {
            let trimmed = value.trim();
            if !trimmed.is_empty() {
                return Some(trimmed.to_string());
            }
        }
    }
    if config.default_provider.as_deref() == Some(id) {
        if let Some(key) = config
            .api_key
            .as_deref()
            .map(str::trim)
            .filter(|value| !value.is_empty())
        {
            return Some(key.to_string());
        }
    }
    None
}

fn is_local_base_url(base_url: &str) -> bool {
    let Ok(url) = reqwest::Url::parse(base_url) else {
        return false;
    };
    let Some(host) = url.host_str() else {
        return false;
    };
    let host = host.trim_matches(['[', ']']).to_ascii_lowercase();
    crate::tools::web::fetch::is_private_or_local_host(&host)
}

fn is_cohere_provider(id: &str, profile: &ModelProviderConfig, base_url: &str) -> bool {
    let preset = profile
        .preset_id
        .as_deref()
        .unwrap_or(id)
        .trim()
        .to_ascii_lowercase();
    preset == "cohere" || base_url.to_ascii_lowercase().contains("cohere.com")
}

fn ordered_providers(config: &Config) -> Vec<(String, &ModelProviderConfig)> {
    let mut out: Vec<(String, &ModelProviderConfig)> = Vec::new();
    if let Some(active) = config.default_provider.as_deref() {
        if let Some(profile) = config.model_providers.get(active) {
            out.push((active.to_string(), profile));
        }
    }
    let mut rest: Vec<(&String, &ModelProviderConfig)> = config
        .model_providers
        .iter()
        .filter(|(id, _)| Some(id.as_str()) != config.default_provider.as_deref())
        .collect();
    rest.sort_by(|a, b| a.0.cmp(b.0));
    out.extend(rest.into_iter().map(|(id, profile)| (id.clone(), profile)));
    out
}

fn embedding_models_for(profile: &ModelProviderConfig) -> Vec<String> {
    profile
        .effective_model_names()
        .into_iter()
        .filter(|model| is_embedding_model(profile, model))
        .collect()
}

pub fn collect_options(config: &Config) -> Vec<EmbeddingOption> {
    let mut options = Vec::new();
    for (id, profile) in ordered_providers(config) {
        if !provider_supports_embeddings(profile) {
            continue;
        }
        for model in embedding_models_for(profile) {
            options.push(EmbeddingOption {
                provider_id: id.clone(),
                provider_name: provider_display_name(&id, profile),
                dimensions: known_dimensions(&model),
                model,
            });
        }
    }
    options
}

fn build_candidate(
    config: &Config,
    id: &str,
    profile: &ModelProviderConfig,
    model: &str,
    pref_dimensions: Option<usize>,
    source: &'static str,
) -> Result<ResolvedEmbedding, String> {
    if !provider_supports_embeddings(profile) {
        return Err(format!(
            "provider `{id}` uses an API format that does not support embeddings"
        ));
    }
    let base_url = resolve_base_url(id, profile)
        .ok_or_else(|| format!("provider `{id}` has no base URL configured"))?;
    let api_key = resolve_api_key(id, profile, config);
    let local = is_local_base_url(&base_url)
        || profile
            .preset_id
            .as_deref()
            .is_some_and(|preset| preset.eq_ignore_ascii_case("ollama"));
    if api_key.is_none() && !local {
        return Err(format!("provider `{id}` is missing an API key"));
    }
    let expected_dimensions = pref_dimensions.unwrap_or_else(|| known_dimensions(model));
    let request_dimensions = pref_dimensions.unwrap_or(0);
    let cohere = is_cohere_provider(id, profile, &base_url);
    Ok(ResolvedEmbedding {
        provider_id: Some(id.to_string()),
        provider_name: provider_display_name(id, profile),
        model: model.to_string(),
        base_url,
        api_key,
        expected_dimensions,
        request_dimensions,
        source,
        identity: format!("provider:{id}"),
        cohere,
    })
}

fn legacy_resolution(config: &Config) -> Result<Option<ResolvedEmbedding>, String> {
    let configured = config.memory.embedding_provider.trim();
    if configured.is_empty() || configured == "none" {
        return Ok(None);
    }
    let resolved = crate::memory::resolve_embedding_for(config);
    let provider = resolved.provider.trim();
    if provider.is_empty() || provider == "none" || resolved.dimensions == 0 {
        return Ok(None);
    }
    let legacy_key_available = resolved.api_key.is_some()
        && (provider == "ollama"
            || provider.starts_with("custom:")
            || config.default_provider.as_deref() == Some(provider)
            || env_keys_for(provider, Some(provider))
                .iter()
                .any(|name| std::env::var(name).ok().is_some_and(|value| !value.trim().is_empty())));
    if !legacy_key_available && provider != "ollama" {
        return Ok(None);
    }
    let (base_url, cohere) = match provider {
        "openai" => ("https://api.openai.com".to_string(), false),
        "openrouter" => ("https://openrouter.ai/api/v1".to_string(), false),
        "cohere" => ("https://api.cohere.com".to_string(), true),
        "ollama" => {
            let base = std::env::var("OLLAMA_HOST")
                .or_else(|_| std::env::var("SEN_OLLAMA_HOST"))
                .ok()
                .map(|host| host.trim().trim_end_matches('/').to_string())
                .filter(|host| !host.is_empty())
                .map(|host| {
                    if host.contains("://") {
                        format!("{host}/v1")
                    } else {
                        format!("http://{host}/v1")
                    }
                })
                .unwrap_or_else(|| "http://localhost:11434/v1".to_string());
            (base, false)
        }
        other => {
            let Some(url) = other.strip_prefix("custom:") else {
                return Err(format!("unsupported legacy embedding provider `{other}`"));
            };
            let url = url.trim().trim_end_matches('/');
            if url.is_empty() {
                return Err("custom embedding provider has no endpoint URL".to_string());
            }
            let cohere = url.to_ascii_lowercase().contains("cohere.com");
            (url.to_string(), cohere)
        }
    };
    let model = resolved.model.trim().to_string();
    if model.is_empty() {
        return Ok(None);
    }
    Ok(Some(ResolvedEmbedding {
        provider_id: None,
        provider_name: provider.to_string(),
        model,
        base_url,
        api_key: resolved.api_key,
        expected_dimensions: resolved.dimensions,
        request_dimensions: resolved.dimensions,
        source: "legacy",
        identity: provider.to_string(),
        cohere,
    }))
}

fn resolve_auto(
    config: &Config,
    pref_dimensions: Option<usize>,
) -> Result<Option<ResolvedEmbedding>, String> {
    let preferred_model = config.memory.embedding_model.trim();
    let mut first_unusable: Option<String> = None;
    for (id, profile) in ordered_providers(config) {
        if !provider_supports_embeddings(profile) {
            continue;
        }
        let models = embedding_models_for(profile);
        if models.is_empty() {
            continue;
        }
        let model = models
            .iter()
            .find(|candidate| candidate.as_str() == preferred_model)
            .cloned()
            .unwrap_or_else(|| models[0].clone());
        match build_candidate(config, &id, profile, &model, pref_dimensions, "auto") {
            Ok(resolved) => return Ok(Some(resolved)),
            Err(error) => {
                if first_unusable.is_none() {
                    first_unusable = Some(error);
                }
            }
        }
    }
    if let Some(error) = first_unusable {
        return Err(error);
    }
    legacy_resolution(config)
}

pub fn resolve(
    config: &Config,
    preference: &EmbeddingPreference,
) -> Result<Option<ResolvedEmbedding>, String> {
    let preference = preference.clone().normalized();
    if preference.provider_id.is_none() && preference.model.is_none() {
        return resolve_auto(config, preference.dimensions);
    }
    if let Some(provider_id) = preference.provider_id.as_deref() {
        let profile = config
            .model_providers
            .get(provider_id)
            .ok_or_else(|| format!("provider `{provider_id}` is not configured in Settings"))?;
        let model = match preference.model.as_deref() {
            Some(model) => model.to_string(),
            None => embedding_models_for(profile)
                .into_iter()
                .next()
                .ok_or_else(|| format!("provider `{provider_id}` has no embedding model configured"))?,
        };
        if !profile.effective_model_names().iter().any(|name| name == &model) {
            return Err(format!(
                "model `{model}` is not configured under provider `{provider_id}`"
            ));
        }
        if !is_embedding_model(profile, &model) {
            return Err(format!(
                "model `{model}` is not marked as an embedding model in Settings"
            ));
        }
        return build_candidate(
            config,
            provider_id,
            profile,
            &model,
            preference.dimensions,
            "provider",
        )
        .map(Some);
    }
    let model = preference.model.as_deref().unwrap_or_default();
    for (id, profile) in ordered_providers(config) {
        if !provider_supports_embeddings(profile) {
            continue;
        }
        if !profile.effective_model_names().iter().any(|name| name == model) {
            continue;
        }
        if !is_embedding_model(profile, model) {
            return Err(format!(
                "model `{model}` is not marked as an embedding model in Settings"
            ));
        }
        return build_candidate(config, &id, profile, model, preference.dimensions, "provider")
            .map(Some);
    }
    Err(format!(
        "embedding model `{model}` is not configured under any provider in Settings"
    ))
}

pub fn build_provider(resolved: &ResolvedEmbedding) -> Box<dyn EmbeddingProvider> {
    let key = resolved.api_key.as_deref().unwrap_or("");
    if resolved.cohere {
        Box::new(CohereEmbedding::with_identity(
            &resolved.identity,
            &resolved.base_url,
            key,
            &resolved.model,
            resolved.request_dimensions,
        ))
    } else {
        Box::new(OpenAiEmbedding::with_identity(
            &resolved.identity,
            &resolved.base_url,
            key,
            &resolved.model,
            resolved.request_dimensions,
        ))
    }
}

pub fn extract_source_label(resolved: &ResolvedEmbedding, auto: bool) -> &'static str {
    if resolved.source == "legacy" {
        "legacy"
    } else if auto {
        "auto"
    } else {
        "provider"
    }
}

pub fn validate_web_preference_model(config: &Config, preference: &EmbeddingPreference) -> anyhow::Result<()> {
    let preference = preference.clone().normalized();
    if let Some(dims) = preference.dimensions {
        if dims == 0 || dims > 8192 {
            anyhow::bail!("dimensions must be between 1 and 8192");
        }
    }
    if let Some(provider_id) = preference.provider_id.as_deref() {
        let profile = config
            .model_providers
            .get(provider_id)
            .ok_or_else(|| anyhow::anyhow!("provider `{provider_id}` is not configured in Settings"))?;
        if !provider_supports_embeddings(profile) {
            anyhow::bail!("provider `{provider_id}` API format does not support embeddings");
        }
        let Some(model) = preference.model.as_deref() else {
            anyhow::bail!("an embedding model must be selected");
        };
        if !profile.effective_model_names().iter().any(|name| name == model) {
            anyhow::bail!("model `{model}` is not configured under provider `{provider_id}`");
        }
        if !is_embedding_model(profile, model) {
            anyhow::bail!("model `{model}` is not marked as an embedding model in Settings");
        }
    } else if preference.model.is_some() {
        anyhow::bail!("select a provider that owns the embedding model");
    }
    Ok(())
}
