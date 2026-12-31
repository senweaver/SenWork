// SPDX-License-Identifier: MIT
// Copyright (c) 2025-2026 SenWeaver
// Licensed under the MIT License.

use anyhow::{anyhow, Result};
use serde::{Deserialize, Serialize};
use std::path::Path;

use crate::security::SecretStore;

const SETTINGS_FILE: &str = "computer_decision.json";
const DEFAULT_ENDPOINT: &str = "http://127.0.0.1:8090";
const DEFAULT_PATH: &str = "/v1/decisions";
const MIN_TIMEOUT_MS: u64 = 1_000;
const MAX_TIMEOUT_MS: u64 = 120_000;
const MIN_CANDIDATES: usize = 2;
const MAX_CANDIDATES: usize = 25;
const MAX_QUESTIONS: usize = 16;
const MAX_THINK_BUDGET: u32 = 16_384;

#[derive(Debug, Clone, Copy, PartialEq, Eq, Serialize, Deserialize, Default)]
#[serde(rename_all = "snake_case")]
pub enum ScreenshotMode {
    #[default]
    Off,
    Auto,
    Always,
}

#[derive(Debug, Clone, Serialize, Deserialize)]
#[serde(rename_all = "camelCase")]
pub struct DecisionSettings {
    #[serde(default = "default_endpoint")]
    pub endpoint: String,
    #[serde(default = "default_path")]
    pub path: String,
    #[serde(default, skip_serializing_if = "Option::is_none")]
    pub api_key: Option<String>,
    #[serde(default = "default_timeout_ms")]
    pub timeout_ms: u64,
    #[serde(default)]
    pub screenshot: ScreenshotMode,
    #[serde(default = "default_max_candidates")]
    pub max_candidates: usize,
    #[serde(default = "default_max_questions")]
    pub max_questions_per_request: usize,
    #[serde(default = "default_min_confidence")]
    pub min_confidence: f64,
    #[serde(default = "default_none_threshold")]
    pub none_threshold: f64,
    #[serde(default = "default_effect_threshold")]
    pub effect_threshold: f64,
    #[serde(default, skip_serializing_if = "Option::is_none")]
    pub think_mode: Option<String>,
    #[serde(default, skip_serializing_if = "Option::is_none")]
    pub gate: Option<f64>,
    #[serde(default, skip_serializing_if = "Option::is_none")]
    pub think_budget: Option<u32>,
}

fn default_endpoint() -> String {
    DEFAULT_ENDPOINT.to_string()
}

fn default_path() -> String {
    DEFAULT_PATH.to_string()
}

fn default_timeout_ms() -> u64 {
    10_000
}

fn default_max_candidates() -> usize {
    24
}

fn default_max_questions() -> usize {
    MAX_QUESTIONS
}

fn default_min_confidence() -> f64 {
    0.35
}

fn default_none_threshold() -> f64 {
    0.2
}

fn default_effect_threshold() -> f64 {
    0.5
}

impl Default for DecisionSettings {
    fn default() -> Self {
        Self {
            endpoint: default_endpoint(),
            path: default_path(),
            api_key: None,
            timeout_ms: default_timeout_ms(),
            screenshot: ScreenshotMode::Off,
            max_candidates: default_max_candidates(),
            max_questions_per_request: default_max_questions(),
            min_confidence: default_min_confidence(),
            none_threshold: default_none_threshold(),
            effect_threshold: default_effect_threshold(),
            think_mode: None,
            gate: None,
            think_budget: None,
        }
    }
}

fn clamp_unit(value: f64, fallback: f64) -> f64 {
    if value.is_finite() {
        value.clamp(0.0, 1.0)
    } else {
        fallback
    }
}

fn normalize_think_mode(raw: Option<&str>) -> Option<String> {
    let value = raw?.trim().to_ascii_lowercase();
    match value.as_str() {
        "never" | "auto" | "always" => Some(value),
        _ => None,
    }
}

impl DecisionSettings {
    pub fn sanitized(mut self) -> Self {
        let endpoint = self.endpoint.trim().trim_end_matches('/').to_string();
        self.endpoint = if endpoint.is_empty() {
            default_endpoint()
        } else {
            endpoint
        };
        let path = self.path.trim().to_string();
        self.path = if path.is_empty() {
            default_path()
        } else if path.starts_with('/') {
            path
        } else {
            format!("/{path}")
        };
        self.api_key = self.api_key.filter(|k| !k.trim().is_empty());
        self.timeout_ms = self.timeout_ms.clamp(MIN_TIMEOUT_MS, MAX_TIMEOUT_MS);
        self.max_candidates = self.max_candidates.clamp(MIN_CANDIDATES, MAX_CANDIDATES);
        self.max_questions_per_request = self.max_questions_per_request.clamp(1, MAX_QUESTIONS);
        self.min_confidence = clamp_unit(self.min_confidence, default_min_confidence());
        self.none_threshold = clamp_unit(self.none_threshold, default_none_threshold());
        self.effect_threshold = clamp_unit(self.effect_threshold, default_effect_threshold());
        self.think_mode = normalize_think_mode(self.think_mode.as_deref());
        self.gate = self.gate.filter(|g| g.is_finite()).map(|g| g.clamp(0.0, 1.0));
        self.think_budget = self.think_budget.map(|b| b.clamp(1, MAX_THINK_BUDGET));
        self
    }

    pub fn request_url(&self) -> String {
        format!("{}{}", self.endpoint, self.path)
    }

    pub fn health_url(&self) -> String {
        format!("{}/health", self.endpoint)
    }

    pub fn has_api_key(&self) -> bool {
        self.api_key.is_some()
    }

    pub fn resolve_api_key(&self, workspace_dir: &Path, encrypt: bool) -> Option<String> {
        let stored = self.api_key.as_deref()?;
        let store = SecretStore::new(workspace_dir, encrypt);
        match store.decrypt(stored) {
            Ok(plain) if !plain.trim().is_empty() => Some(plain),
            Ok(_) => None,
            Err(e) => {
                tracing::warn!("failed to decrypt the decision service API key: {e}");
                None
            }
        }
    }

    pub fn public_view(&self) -> serde_json::Value {
        serde_json::json!({
            "endpoint": self.endpoint,
            "path": self.path,
            "hasApiKey": self.has_api_key(),
            "timeoutMs": self.timeout_ms,
            "screenshot": self.screenshot,
            "maxCandidates": self.max_candidates,
            "maxQuestionsPerRequest": self.max_questions_per_request,
            "minConfidence": self.min_confidence,
            "noneThreshold": self.none_threshold,
            "effectThreshold": self.effect_threshold,
            "thinkMode": self.think_mode,
            "gate": self.gate,
            "thinkBudget": self.think_budget,
        })
    }

    pub fn apply_update(
        &self,
        patch: &serde_json::Value,
        workspace_dir: &Path,
        encrypt: bool,
    ) -> Result<Self> {
        let mut next = self.clone();
        if let Some(endpoint) = patch.get("endpoint").and_then(|v| v.as_str()) {
            let trimmed = endpoint.trim();
            if !trimmed.is_empty() {
                let parsed = reqwest::Url::parse(trimmed)
                    .map_err(|e| anyhow!("invalid decision service address: {e}"))?;
                if !matches!(parsed.scheme(), "http" | "https") {
                    return Err(anyhow!("the decision service address must use http or https"));
                }
            }
            next.endpoint = trimmed.to_string();
        }
        if let Some(path) = patch.get("path").and_then(|v| v.as_str()) {
            next.path = path.to_string();
        }
        if patch.get("clearApiKey").and_then(|v| v.as_bool()) == Some(true) {
            next.api_key = None;
        }
        if let Some(key) = patch.get("apiKey").and_then(|v| v.as_str()) {
            let trimmed = key.trim();
            if !trimmed.is_empty() {
                let store = SecretStore::new(workspace_dir, encrypt);
                next.api_key = Some(
                    store
                        .encrypt(trimmed)
                        .map_err(|e| anyhow!("failed to protect the API key: {e}"))?,
                );
            }
        }
        if let Some(v) = patch.get("timeoutMs").and_then(|v| v.as_u64()) {
            next.timeout_ms = v;
        }
        if let Some(v) = patch.get("screenshot") {
            if let Ok(mode) = serde_json::from_value::<ScreenshotMode>(v.clone()) {
                next.screenshot = mode;
            }
        }
        if let Some(v) = patch.get("maxCandidates").and_then(|v| v.as_u64()) {
            next.max_candidates = v as usize;
        }
        if let Some(v) = patch.get("maxQuestionsPerRequest").and_then(|v| v.as_u64()) {
            next.max_questions_per_request = v as usize;
        }
        if let Some(v) = patch.get("minConfidence").and_then(|v| v.as_f64()) {
            next.min_confidence = v;
        }
        if let Some(v) = patch.get("noneThreshold").and_then(|v| v.as_f64()) {
            next.none_threshold = v;
        }
        if let Some(v) = patch.get("effectThreshold").and_then(|v| v.as_f64()) {
            next.effect_threshold = v;
        }
        if let Some(v) = patch.get("thinkMode") {
            next.think_mode = v.as_str().map(str::to_string);
        }
        if let Some(v) = patch.get("gate") {
            next.gate = v.as_f64();
        }
        if let Some(v) = patch.get("thinkBudget") {
            next.think_budget = v.as_u64().map(|b| b.min(u64::from(u32::MAX)) as u32);
        }
        Ok(next.sanitized())
    }
}

pub fn load_settings(workspace_dir: &Path) -> DecisionSettings {
    std::fs::read_to_string(workspace_dir.join(SETTINGS_FILE))
        .ok()
        .and_then(|content| serde_json::from_str::<DecisionSettings>(&content).ok())
        .unwrap_or_default()
        .sanitized()
}

pub fn save_settings(workspace_dir: &Path, settings: &DecisionSettings) -> Result<()> {
    std::fs::create_dir_all(workspace_dir)?;
    let bytes = serde_json::to_vec_pretty(&settings.clone().sanitized())?;
    let target = workspace_dir.join(SETTINGS_FILE);
    let staging = workspace_dir.join(format!("{SETTINGS_FILE}.tmp"));
    std::fs::write(&staging, bytes)?;
    std::fs::rename(&staging, &target)?;
    Ok(())
}
