// SPDX-License-Identifier: MIT
// Copyright (c) 2025-2026 SenWeaver
// Licensed under the MIT License.

use once_cell::sync::Lazy;
use parking_lot::Mutex;
use serde::Serialize;
use std::collections::HashMap;
use std::time::{Duration, Instant};

use super::protocol::{
    decode_answers, encode_body, Answer, ChoiceAnswer, DecisionRequest, Question, WireControls,
};
use super::settings::{load_settings, DecisionSettings, ScreenshotMode};
use crate::config::Config;

const HEALTH_TTL: Duration = Duration::from_secs(30);
const HEALTH_TIMEOUT_MS: u64 = 4_000;
const CONNECT_TIMEOUT_SECS: u64 = 3;
const RETRY_BACKOFF_MS: [u64; 2] = [150, 400];
const ERROR_TEXT_LIMIT: usize = 300;

static HEALTH_CACHE: Lazy<Mutex<HashMap<String, (Instant, ServiceHealth)>>> =
    Lazy::new(|| Mutex::new(HashMap::new()));

#[derive(Debug, Clone)]
pub enum DecisionError {
    Unreachable(String),
    Timeout(u64),
    Unauthorized(String),
    Rejected(String),
    Busy(String),
    Engine(String),
    Malformed(String),
}

impl DecisionError {
    pub fn code(&self) -> &'static str {
        match self {
            DecisionError::Unreachable(_)
            | DecisionError::Timeout(_)
            | DecisionError::Busy(_)
            | DecisionError::Engine(_) => "decision_unavailable",
            DecisionError::Unauthorized(_) => "decision_unauthorized",
            DecisionError::Rejected(_) => "decision_rejected",
            DecisionError::Malformed(_) => "decision_malformed",
        }
    }
}

impl std::fmt::Display for DecisionError {
    fn fmt(&self, f: &mut std::fmt::Formatter<'_>) -> std::fmt::Result {
        match self {
            DecisionError::Unreachable(msg) => {
                write!(f, "the decision service is unreachable: {msg}")
            }
            DecisionError::Timeout(ms) => {
                write!(f, "the decision service did not answer within {ms}ms")
            }
            DecisionError::Unauthorized(msg) => {
                write!(f, "the decision service rejected the API key: {msg}")
            }
            DecisionError::Rejected(msg) => {
                write!(f, "the decision service rejected the request: {msg}")
            }
            DecisionError::Busy(msg) => write!(f, "the decision service is busy: {msg}"),
            DecisionError::Engine(msg) => write!(f, "the decision engine failed: {msg}"),
            DecisionError::Malformed(msg) => {
                write!(f, "the decision service returned an unusable answer: {msg}")
            }
        }
    }
}

impl std::error::Error for DecisionError {}

#[derive(Debug, Clone, Serialize)]
#[serde(rename_all = "camelCase")]
pub struct ServiceHealth {
    pub reachable: bool,
    pub model: Option<String>,
    pub kind: Option<String>,
    pub images: Option<bool>,
    pub engine: Option<String>,
    pub latency_ms: u64,
}

#[derive(Debug, Clone, Default)]
pub struct DecisionOutcome {
    pub answers: HashMap<String, Answer>,
    pub model: Option<String>,
    pub latency_ms: u64,
}

impl DecisionOutcome {
    pub fn choice(&self, id: &str) -> Option<&ChoiceAnswer> {
        match self.answers.get(id) {
            Some(Answer::Choice(answer)) => Some(answer),
            _ => None,
        }
    }

    pub fn yes(&self, id: &str) -> Option<f64> {
        match self.answers.get(id) {
            Some(Answer::YesNo(p)) => Some(*p),
            _ => None,
        }
    }
}

pub struct DecisionClient {
    http: reqwest::Client,
    settings: DecisionSettings,
    api_key: Option<String>,
}

fn is_loopback(endpoint: &str) -> bool {
    let Ok(url) = reqwest::Url::parse(endpoint) else {
        return false;
    };
    let Some(host) = url.host_str() else {
        return false;
    };
    let host = host.trim_start_matches('[').trim_end_matches(']');
    if host.eq_ignore_ascii_case("localhost") {
        return true;
    }
    host.parse::<std::net::IpAddr>()
        .map(|ip| ip.is_loopback())
        .unwrap_or(false)
}

fn build_http(settings: &DecisionSettings) -> reqwest::Client {
    let request_timeout = Duration::from_millis(settings.timeout_ms + 1_000);
    if is_loopback(&settings.endpoint) {
        reqwest::Client::builder()
            .no_proxy()
            .connect_timeout(Duration::from_secs(CONNECT_TIMEOUT_SECS))
            .timeout(request_timeout)
            .pool_idle_timeout(Duration::from_secs(90))
            .tcp_nodelay(true)
            .build()
            .unwrap_or_default()
    } else {
        crate::services::proxy::runtime::ProxyRuntime::global().build_client_with_timeouts(
            "computer.decision",
            request_timeout.as_secs().max(2),
            CONNECT_TIMEOUT_SECS,
        )
    }
}

fn error_text(body: &str) -> String {
    let parsed = serde_json::from_str::<serde_json::Value>(body).ok();
    let message = parsed.as_ref().and_then(|v| {
        v.get("error")
            .and_then(|e| e.as_str().map(str::to_string).or_else(|| e.get("message").and_then(|m| m.as_str()).map(str::to_string)))
            .or_else(|| v.get("detail").map(|d| match d {
                serde_json::Value::String(s) => s.clone(),
                other => other.to_string(),
            }))
            .or_else(|| v.get("message").and_then(|m| m.as_str()).map(str::to_string))
    });
    let text = message.unwrap_or_else(|| body.trim().to_string());
    if text.chars().count() > ERROR_TEXT_LIMIT {
        let cut: String = text.chars().take(ERROR_TEXT_LIMIT).collect();
        format!("{cut}…")
    } else if text.is_empty() {
        "no details".to_string()
    } else {
        text
    }
}

fn health_string(value: &serde_json::Value, keys: &[&str]) -> Option<String> {
    for key in keys {
        let mut cursor = value;
        let mut found = true;
        for part in key.split('.') {
            match cursor.get(part) {
                Some(next) => cursor = next,
                None => {
                    found = false;
                    break;
                }
            }
        }
        if !found {
            continue;
        }
        if let Some(s) = cursor.as_str() {
            let trimmed = s.trim();
            if !trimmed.is_empty() {
                return Some(trimmed.to_string());
            }
        }
    }
    None
}

fn health_bool(value: &serde_json::Value, keys: &[&str]) -> Option<bool> {
    for key in keys {
        let mut cursor = value;
        let mut found = true;
        for part in key.split('.') {
            match cursor.get(part) {
                Some(next) => cursor = next,
                None => {
                    found = false;
                    break;
                }
            }
        }
        if found {
            if let Some(b) = cursor.as_bool() {
                return Some(b);
            }
        }
    }
    None
}

fn parse_health(body: &str, latency_ms: u64) -> ServiceHealth {
    let value = serde_json::from_str::<serde_json::Value>(body).unwrap_or(serde_json::Value::Null);
    ServiceHealth {
        reachable: true,
        model: health_string(&value, &["model", "model_name", "name", "model.name"]),
        kind: health_string(&value, &["kind", "model_kind", "model.kind"]),
        images: health_bool(
            &value,
            &["images", "engine.images", "supports_images", "vision", "capabilities.images"],
        ),
        engine: health_string(&value, &["engine.name", "engine.type", "engine", "backend"]),
        latency_ms,
    }
}

impl DecisionClient {
    pub fn new(settings: DecisionSettings, api_key: Option<String>) -> Self {
        let settings = settings.sanitized();
        Self {
            http: build_http(&settings),
            settings,
            api_key,
        }
    }

    pub fn from_config(config: &Config) -> Self {
        let settings = load_settings(&config.workspace_dir);
        let api_key = settings.resolve_api_key(&config.workspace_dir, config.secrets.encrypt);
        Self::new(settings, api_key)
    }

    pub fn settings(&self) -> &DecisionSettings {
        &self.settings
    }

    fn controls(&self) -> WireControls {
        WireControls {
            think_mode: self.settings.think_mode.clone(),
            gate: self.settings.gate,
            think_budget: self.settings.think_budget,
        }
    }

    pub fn cached_health(&self) -> Option<ServiceHealth> {
        let cache = HEALTH_CACHE.lock();
        cache
            .get(&self.settings.endpoint)
            .filter(|(at, _)| at.elapsed() < HEALTH_TTL)
            .map(|(_, health)| health.clone())
    }

    pub async fn health(&self) -> Result<ServiceHealth, DecisionError> {
        let started = Instant::now();
        let mut request = self.http.get(self.settings.health_url());
        if let Some(key) = &self.api_key {
            request = request.bearer_auth(key);
        }
        let outcome = tokio::time::timeout(Duration::from_millis(HEALTH_TIMEOUT_MS), async {
            let response = request.send().await?;
            let status = response.status();
            let text = response.text().await.unwrap_or_default();
            Ok::<(reqwest::StatusCode, String), reqwest::Error>((status, text))
        })
        .await;
        let result = match outcome {
            Err(_) => Err(DecisionError::Timeout(HEALTH_TIMEOUT_MS)),
            Ok(Err(e)) => Err(DecisionError::Unreachable(e.to_string())),
            Ok(Ok((status, text))) => {
                let latency_ms = started.elapsed().as_millis() as u64;
                if status.is_success() {
                    Ok(parse_health(&text, latency_ms))
                } else if status == reqwest::StatusCode::UNAUTHORIZED
                    || status == reqwest::StatusCode::FORBIDDEN
                {
                    Err(DecisionError::Unauthorized(error_text(&text)))
                } else if status.is_server_error() {
                    Err(DecisionError::Engine(format!("{status}: {}", error_text(&text))))
                } else {
                    Ok(ServiceHealth {
                        reachable: true,
                        model: None,
                        kind: None,
                        images: None,
                        engine: None,
                        latency_ms,
                    })
                }
            }
        };
        let mut cache = HEALTH_CACHE.lock();
        match &result {
            Ok(health) => {
                cache.insert(self.settings.endpoint.clone(), (Instant::now(), health.clone()));
            }
            Err(_) => {
                cache.remove(&self.settings.endpoint);
            }
        }
        result
    }

    pub async fn ensure_available(&self) -> Result<ServiceHealth, DecisionError> {
        if let Some(health) = self.cached_health() {
            return Ok(health);
        }
        self.health().await
    }

    pub fn forget_health(&self) {
        HEALTH_CACHE.lock().remove(&self.settings.endpoint);
    }

    pub fn wants_images(&self) -> bool {
        match self.settings.screenshot {
            ScreenshotMode::Off => false,
            ScreenshotMode::Always => true,
            ScreenshotMode::Auto => self
                .cached_health()
                .and_then(|h| h.images)
                .unwrap_or(false),
        }
    }

    pub async fn decide(&self, request: &DecisionRequest) -> Result<DecisionOutcome, DecisionError> {
        if request.questions.is_empty() {
            return Ok(DecisionOutcome::default());
        }
        let chunk = self.settings.max_questions_per_request.max(1);
        if request.questions.len() <= chunk {
            return self
                .decide_once(&request.state, &request.questions, &request.images)
                .await;
        }
        let started = Instant::now();
        let calls = request
            .questions
            .chunks(chunk)
            .map(|questions| self.decide_once(&request.state, questions, &request.images));
        let results = futures_util::future::join_all(calls).await;
        let mut merged = DecisionOutcome::default();
        for result in results {
            let outcome = result?;
            if merged.model.is_none() {
                merged.model = outcome.model;
            }
            merged.answers.extend(outcome.answers);
        }
        merged.latency_ms = started.elapsed().as_millis() as u64;
        Ok(merged)
    }

    async fn decide_once(
        &self,
        state: &serde_json::Value,
        questions: &[Question],
        images: &[String],
    ) -> Result<DecisionOutcome, DecisionError> {
        let body = encode_body(state, questions, images, &self.controls())
            .map_err(DecisionError::Malformed)?;
        let budget = Duration::from_millis(self.settings.timeout_ms);
        let started = Instant::now();
        let mut attempt = 0usize;
        loop {
            let remaining = budget.saturating_sub(started.elapsed());
            if remaining.is_zero() {
                return Err(DecisionError::Timeout(self.settings.timeout_ms));
            }
            let mut request = self
                .http
                .post(self.settings.request_url())
                .header(reqwest::header::CONTENT_TYPE, "application/json")
                .body(body.clone());
            if let Some(key) = &self.api_key {
                request = request.bearer_auth(key);
            }
            let outcome = tokio::time::timeout(remaining, async {
                let response = request.send().await?;
                let status = response.status();
                let text = response.text().await?;
                Ok::<(reqwest::StatusCode, String), reqwest::Error>((status, text))
            })
            .await;
            let (status, text) = match outcome {
                Err(_) => return Err(DecisionError::Timeout(self.settings.timeout_ms)),
                Ok(Err(e)) => {
                    self.forget_health();
                    if e.is_timeout() {
                        return Err(DecisionError::Timeout(self.settings.timeout_ms));
                    }
                    return Err(DecisionError::Unreachable(e.to_string()));
                }
                Ok(Ok(pair)) => pair,
            };
            let code = status.as_u16();
            if status.is_success() {
                let value: serde_json::Value = serde_json::from_str(&text)
                    .map_err(|e| DecisionError::Malformed(format!("invalid JSON: {e}")))?;
                let answers = decode_answers(&value, questions).map_err(DecisionError::Malformed)?;
                let model = value
                    .get("model")
                    .and_then(|m| m.as_str())
                    .map(str::to_string);
                return Ok(DecisionOutcome {
                    answers,
                    model,
                    latency_ms: started.elapsed().as_millis() as u64,
                });
            }
            if matches!(code, 429 | 502 | 503 | 504) && attempt < RETRY_BACKOFF_MS.len() {
                let wait = Duration::from_millis(RETRY_BACKOFF_MS[attempt]);
                attempt += 1;
                if budget.saturating_sub(started.elapsed()) > wait {
                    tokio::time::sleep(wait).await;
                    continue;
                }
            }
            let detail = error_text(&text);
            return Err(match code {
                401 | 403 => DecisionError::Unauthorized(detail),
                429 => DecisionError::Busy(detail),
                400..=499 => DecisionError::Rejected(format!("{status}: {detail}")),
                _ => {
                    self.forget_health();
                    DecisionError::Engine(format!("{status}: {detail}"))
                }
            });
        }
    }
}
