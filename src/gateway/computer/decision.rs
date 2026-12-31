// SPDX-License-Identifier: MIT
// Copyright (c) 2025-2026 SenWeaver
// Licensed under the MIT License.

use super::super::AppState;
use axum::{
    extract::State,
    http::HeaderMap,
    response::{IntoResponse, Json},
};

use crate::computer::decision::questions;
use crate::computer::decision::{
    load_settings, save_settings, ChoiceOption, DecisionClient, DecisionError, DecisionRequest,
    Question,
};
use crate::config::Config;

const TEST_RUNS: usize = 3;
const SAMPLE_EXPECTED: &str = "e3";
const SAMPLE_PRESENT: &str = "form_visible";

fn error_json(err: &DecisionError) -> serde_json::Value {
    serde_json::json!({ "code": err.code(), "message": err.to_string() })
}

async fn status_payload(config: &Config) -> serde_json::Value {
    let settings = load_settings(&config.workspace_dir);
    let client = DecisionClient::from_config(config);
    let (health, error) = match client.health().await {
        Ok(health) => (Some(health), None),
        Err(err) => (None, Some(error_json(&err))),
    };
    serde_json::json!({
        "settings": settings.public_view(),
        "available": health.is_some(),
        "health": health,
        "error": error,
        "usesImages": client.wants_images(),
    })
}

pub async fn handle_get_decision(
    State(state): State<AppState>,
    headers: HeaderMap,
) -> impl IntoResponse {
    if let Err(e) = super::super::api::require_auth(&state, &headers) {
        return e.into_response();
    }
    let config: Config = state.live_config.load_ref().as_ref().clone();
    Json(status_payload(&config).await).into_response()
}

pub async fn handle_put_decision(
    State(state): State<AppState>,
    headers: HeaderMap,
    Json(body): Json<serde_json::Value>,
) -> impl IntoResponse {
    if let Err(e) = super::super::api::require_auth(&state, &headers) {
        return e.into_response();
    }
    let config: Config = state.live_config.load_ref().as_ref().clone();
    let current = load_settings(&config.workspace_dir);
    let next = match current.apply_update(&body, &config.workspace_dir, config.secrets.encrypt) {
        Ok(next) => next,
        Err(e) => {
            return (
                axum::http::StatusCode::BAD_REQUEST,
                Json(serde_json::json!({ "error": e.to_string() })),
            )
                .into_response();
        }
    };
    if let Err(e) = save_settings(&config.workspace_dir, &next) {
        return (
            axum::http::StatusCode::INTERNAL_SERVER_ERROR,
            Json(serde_json::json!({ "error": format!("failed to save settings: {e}") })),
        )
            .into_response();
    }
    Json(status_payload(&config).await).into_response()
}

fn sample_request() -> (DecisionRequest, Question) {
    let target = questions::target_question(
        questions::TARGET,
        "click the Sign in button",
        "click the Sign in button",
        vec![
            ChoiceOption::new("e1", "edit \"Username\" · center"),
            ChoiceOption::new("e2", "edit \"Password\" · center"),
            ChoiceOption::new("e3", "button \"Sign in\" · center"),
            ChoiceOption::new("e4", "link \"Forgot password?\" · bottom"),
        ],
    );
    let present = Question::yes_no(
        SAMPLE_PRESENT,
        "Is a sign-in form visible on the screen right now?",
    );
    let request = DecisionRequest {
        state: serde_json::json!({
            "task": "sign in to the account",
            "current_step": "click the Sign in button",
            "active_window": "Account - Sign in",
            "visible_elements": [
                "text \"Welcome back\"",
                "edit \"Username\"",
                "edit \"Password\"",
                "button \"Sign in\"",
                "link \"Forgot password?\""
            ],
        }),
        questions: vec![target.clone(), present],
        images: Vec::new(),
    };
    (request, target)
}

pub async fn handle_test_decision(
    State(state): State<AppState>,
    headers: HeaderMap,
) -> impl IntoResponse {
    if let Err(e) = super::super::api::require_auth(&state, &headers) {
        return e.into_response();
    }
    let config: Config = state.live_config.load_ref().as_ref().clone();
    let client = DecisionClient::from_config(&config);
    let health = match client.health().await {
        Ok(health) => health,
        Err(err) => {
            return Json(serde_json::json!({
                "ok": false,
                "error": error_json(&err),
            }))
            .into_response();
        }
    };
    let (request, target) = sample_request();
    let mut runs: Vec<serde_json::Value> = Vec::with_capacity(TEST_RUNS);
    let mut latencies: Vec<u64> = Vec::with_capacity(TEST_RUNS);
    let mut model = health.model.clone();
    for _ in 0..TEST_RUNS {
        match client.decide(&request).await {
            Ok(outcome) => {
                latencies.push(outcome.latency_ms);
                if model.is_none() {
                    model = outcome.model.clone();
                }
                let answer = outcome.choice(questions::TARGET);
                runs.push(serde_json::json!({
                    "latencyMs": outcome.latency_ms,
                    "choice": answer.and_then(|a| a.choice.clone()),
                    "choiceLabel": answer
                        .and_then(|a| a.choice.as_deref())
                        .and_then(|c| target.option_description(c))
                        .map(str::to_string),
                    "confidence": answer.map(|a| a.confidence),
                    "noneProbability": answer.and_then(|a| a.none_probability),
                    "correct": answer.and_then(|a| a.choice.as_deref()) == Some(SAMPLE_EXPECTED),
                    "present": outcome.yes(SAMPLE_PRESENT),
                }));
            }
            Err(err) => {
                return Json(serde_json::json!({
                    "ok": false,
                    "health": health,
                    "runs": runs,
                    "error": error_json(&err),
                }))
                .into_response();
            }
        }
    }
    latencies.sort_unstable();
    let median = latencies.get(latencies.len() / 2).copied().unwrap_or(0);
    let correct = runs
        .iter()
        .filter(|r| r.get("correct").and_then(|v| v.as_bool()) == Some(true))
        .count();
    Json(serde_json::json!({
        "ok": true,
        "health": health,
        "model": model,
        "runs": runs,
        "medianLatencyMs": median,
        "correct": correct,
        "total": runs.len(),
    }))
    .into_response()
}
