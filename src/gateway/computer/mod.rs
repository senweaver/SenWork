// SPDX-License-Identifier: MIT
// Copyright (c) 2025-2026 SenWeaver
// Licensed under the MIT License.

use super::AppState;
use axum::{
    extract::{
        ws::{Message, WebSocket},
        Path, State, WebSocketUpgrade,
    },
    http::HeaderMap,
    response::{IntoResponse, Json},
};
use futures_util::{SinkExt, StreamExt};
use std::collections::BTreeMap;
use tokio::sync::mpsc::{self, UnboundedSender};

pub mod analyze;
pub mod build_ws;
pub mod decision;
pub mod misc;
pub mod record;
pub mod voice;

use crate::computer::recorder::{ReplayMode, ReplayRepeat, ReplayRequest};
use crate::computer::run::{run_loop, ComputerEvent, RunParams, UserMessage};
use crate::computer::session::run_registry;
use crate::computer::task::{parse_attachments, parse_task};
use crate::config::Config;

const DEFAULT_MAX_STEPS: u32 = 40;
const MAX_ALLOWED_STEPS: u32 = 200;
const DEFAULT_STEP_DELAY_MS: u64 = 600;
const MAX_STEP_DELAY_MS: u64 = 10_000;
const MAX_VALUES: usize = 64;
const MAX_VALUE_CHARS: usize = 10_000;

pub async fn handle_stop(
    State(state): State<AppState>,
    headers: HeaderMap,
    Json(body): Json<serde_json::Value>,
) -> impl IntoResponse {
    if let Err(e) = super::api::require_auth(&state, &headers) {
        return e.into_response();
    }
    let run_id = body
        .get("runId")
        .and_then(|v| v.as_str())
        .map(str::trim)
        .unwrap_or("");
    if run_id.is_empty() {
        return (
            axum::http::StatusCode::BAD_REQUEST,
            Json(serde_json::json!({ "error": "runId is required" })),
        )
            .into_response();
    }
    let cancelled = run_registry().cancel(run_id);
    Json(serde_json::json!({ "ok": true, "cancelled": cancelled })).into_response()
}

pub(crate) fn parse_values(value: Option<&serde_json::Value>) -> BTreeMap<String, String> {
    let mut out = BTreeMap::new();
    let Some(map) = value.and_then(|v| v.as_object()) else {
        return out;
    };
    for (key, raw) in map.iter().take(MAX_VALUES) {
        let key = key.trim();
        if key.is_empty() {
            continue;
        }
        let text = match raw {
            serde_json::Value::String(s) => s.clone(),
            serde_json::Value::Number(n) => n.to_string(),
            serde_json::Value::Bool(b) => b.to_string(),
            _ => continue,
        };
        out.insert(
            key.to_string(),
            text.chars().take(MAX_VALUE_CHARS).collect::<String>(),
        );
    }
    out
}

pub async fn handle_task_parse(
    State(state): State<AppState>,
    headers: HeaderMap,
    Json(body): Json<serde_json::Value>,
) -> impl IntoResponse {
    if let Err(e) = super::api::require_auth(&state, &headers) {
        return e.into_response();
    }
    let config: Config = state.live_config.load_ref().as_ref().clone();
    let attachments = match parse_attachments(body.get("attachments"), &config) {
        Ok(attachments) => attachments,
        Err((code, message)) => {
            return (
                axum::http::StatusCode::BAD_REQUEST,
                Json(serde_json::json!({ "error": message, "code": code })),
            )
                .into_response();
        }
    };
    let mut task = body
        .get("task")
        .and_then(|v| v.as_str())
        .unwrap_or("")
        .trim()
        .to_string();
    let documents = attachments.step_text();
    if !documents.is_empty() {
        if !task.is_empty() {
            task.push('\n');
        }
        task.push_str(&documents);
    }
    let values = parse_values(body.get("values"));
    let plan = parse_task(&task, &values);
    Json(serde_json::json!({
        "goal": plan.goal,
        "steps": plan.steps,
        "referenceImages": attachments.image_data_uris.len(),
    }))
    .into_response()
}

pub async fn handle_ws_computer(
    State(state): State<AppState>,
    Path(run_id): Path<String>,
    headers: HeaderMap,
    ws: WebSocketUpgrade,
) -> impl IntoResponse {
    if let Some(reject) =
        crate::gateway::cors::reject_ws_disallowed_origin(&headers, "/ws/computer")
    {
        return reject;
    }
    if state.exposed || state.pairing.require_pairing() {
        let tokens = super::ws::websocket_tokens(&headers, None);
        let authed = tokens.iter().any(|token| {
            if state.exposed {
                state.pairing.is_authenticated_strict(token)
            } else {
                state.pairing.is_authenticated(token)
            }
        });
        if !authed {
            return (
                axum::http::StatusCode::UNAUTHORIZED,
                "Unauthorized  - provide Authorization header or pairing token",
            )
                .into_response();
        }
    }

    let ws = super::ws::with_websocket_auth_protocol(ws, &headers);
    ws.on_upgrade(move |socket| handle_socket(socket, state, run_id))
        .into_response()
}

struct ActiveRun {
    handle: tokio::task::JoinHandle<()>,
    user_tx: UnboundedSender<UserMessage>,
}

impl ActiveRun {
    fn is_alive(&self) -> bool {
        !self.handle.is_finished()
    }
}

fn parse_repeat(value: &serde_json::Value) -> Option<ReplayRepeat> {
    let repeat = value.get("repeat")?;
    let count = repeat
        .get("count")
        .and_then(serde_json::Value::as_u64)
        .unwrap_or(1) as u32;
    let interval_ms = repeat
        .get("intervalMs")
        .and_then(serde_json::Value::as_u64)
        .unwrap_or(0);
    Some(
        ReplayRepeat {
            count,
            interval_ms,
        }
        .clamped(),
    )
}

fn parse_user_message(
    parsed: &serde_json::Value,
    config: &Config,
) -> Result<Option<UserMessage>, (&'static str, String)> {
    let attachments = parse_attachments(parsed.get("attachments"), config)?;
    let mut text = parsed
        .get("text")
        .and_then(|v| v.as_str())
        .unwrap_or("")
        .trim()
        .to_string();
    let documents = attachments.step_text();
    if !documents.is_empty() {
        if !text.is_empty() {
            text.push('\n');
        }
        text.push_str(&documents);
    }
    if text.is_empty() && attachments.image_data_uris.is_empty() {
        return Ok(None);
    }
    let spoken = parsed
        .get("source")
        .and_then(|v| v.as_str())
        .is_some_and(|s| s.eq_ignore_ascii_case("voice"));
    Ok(Some(UserMessage {
        text,
        image_data_uris: attachments.image_data_uris,
        spoken,
    }))
}

async fn start_replay(
    parsed: &serde_json::Value,
    config: Config,
    run_id: &str,
    event_tx: &UnboundedSender<ComputerEvent>,
) -> Option<ActiveRun> {
    let Some(name) = parsed
        .get("recording")
        .and_then(|v| v.as_str())
        .map(str::trim)
        .filter(|s| !s.is_empty())
    else {
        let _ = event_tx.send(ComputerEvent::error_code(
            "replay_missing_recording",
            "replay start message missing recording name",
        ));
        return None;
    };
    let manifest = match crate::computer::recorder::load_recording(&config.workspace_dir, name).await {
        Ok(manifest) => manifest,
        Err(e) => {
            let _ = event_tx.send(ComputerEvent::error_code(
                "replay_load_failed",
                format!("failed to load recording: {e}"),
            ));
            return None;
        }
    };
    let repeat = parse_repeat(parsed)
        .or_else(|| {
            manifest.run_config.map(|rc| {
                ReplayRepeat {
                    count: rc.loop_count.max(1),
                    interval_ms: rc.interval_ms,
                }
                .clamped()
            })
        })
        .unwrap_or_default();
    let smart = parsed
        .get("smart")
        .and_then(serde_json::Value::as_bool)
        .unwrap_or(false);
    let request = ReplayRequest {
        manifest,
        recording_dir: config.workspace_dir.join("skills").join(name),
        mode: if smart {
            ReplayMode::Smart
        } else {
            ReplayMode::Exact
        },
        values: parse_values(parsed.get("values")),
        repeat,
    };
    let (user_tx, user_rx) = mpsc::unbounded_channel::<UserMessage>();
    let cancel = run_registry().register(run_id);
    let handle = tokio::spawn(crate::computer::recorder::replay_recording(
        request,
        config,
        cancel,
        event_tx.clone(),
        Some(user_rx),
    ));
    Some(ActiveRun { handle, user_tx })
}

fn start_agent(
    parsed: &serde_json::Value,
    config: Config,
    run_id: &str,
    event_tx: &UnboundedSender<ComputerEvent>,
) -> Option<ActiveRun> {
    let attachments = match parse_attachments(parsed.get("attachments"), &config) {
        Ok(attachments) => attachments,
        Err((code, message)) => {
            let _ = event_tx.send(ComputerEvent::error_code(code, message));
            let _ = event_tx.send(ComputerEvent::status_code(
                crate::computer::run::RunStatus::Error,
                code,
                "run aborted due to invalid attachments",
            ));
            return None;
        }
    };
    let mut task = parsed
        .get("task")
        .and_then(|v| v.as_str())
        .map(str::trim)
        .unwrap_or("")
        .to_string();
    let documents = attachments.step_text();
    if !documents.is_empty() {
        if !task.is_empty() {
            task.push('\n');
        }
        task.push_str(&documents);
    }
    if task.trim().is_empty() {
        let _ = event_tx.send(ComputerEvent::error_code(
            "start_missing_params",
            "start message missing task",
        ));
        return None;
    }
    let max_steps = parsed
        .get("maxSteps")
        .and_then(serde_json::Value::as_u64)
        .map(|n| (n as u32).clamp(1, MAX_ALLOWED_STEPS))
        .unwrap_or(DEFAULT_MAX_STEPS);
    let step_delay_ms = parsed
        .get("stepDelayMs")
        .and_then(serde_json::Value::as_u64)
        .map(|n| n.min(MAX_STEP_DELAY_MS))
        .unwrap_or(DEFAULT_STEP_DELAY_MS);
    let params = RunParams {
        run_id: run_id.to_string(),
        task,
        values: parse_values(parsed.get("values")),
        max_steps,
        step_delay_ms,
        reference_images: attachments.image_data_uris,
    };
    let (user_tx, user_rx) = mpsc::unbounded_channel::<UserMessage>();
    let cancel = run_registry().register(run_id);
    let handle = tokio::spawn(run_loop(params, config, cancel, event_tx.clone(), user_rx));
    Some(ActiveRun { handle, user_tx })
}

async fn handle_socket(socket: WebSocket, state: AppState, run_id: String) {
    let (mut sink, mut receiver) = socket.split();

    let (event_tx, mut event_rx) = mpsc::unbounded_channel::<ComputerEvent>();

    let writer = tokio::spawn(async move {
        while let Some(event) = event_rx.recv().await {
            let payload = match serde_json::to_string(&event) {
                Ok(text) => text,
                Err(_) => continue,
            };
            if sink.send(Message::Text(payload.into())).await.is_err() {
                break;
            }
        }
    });

    let registry = run_registry();
    let mut active: Option<ActiveRun> = None;

    while let Some(Ok(message)) = receiver.next().await {
        match message {
            Message::Text(text) => {
                let parsed: serde_json::Value = match serde_json::from_str(text.as_str()) {
                    Ok(value) => value,
                    Err(_) => continue,
                };
                let msg_type = parsed.get("type").and_then(|v| v.as_str()).unwrap_or("");
                match msg_type {
                    "start" => {
                        if active.as_ref().is_some_and(ActiveRun::is_alive) {
                            continue;
                        }
                        let config: Config = state.live_config.load_ref().as_ref().clone();
                        let mode = parsed.get("mode").and_then(|v| v.as_str()).unwrap_or("agent");
                        active = if mode == "replay" {
                            start_replay(&parsed, config, &run_id, &event_tx).await
                        } else {
                            start_agent(&parsed, config, &run_id, &event_tx)
                        };
                    }
                    "stop" => {
                        registry.cancel(&run_id);
                    }
                    "user_reply" | "steer" => {
                        let config: Config = state.live_config.load_ref().as_ref().clone();
                        let msg = match parse_user_message(&parsed, &config) {
                            Ok(Some(msg)) => msg,
                            Ok(None) => continue,
                            Err((code, message)) => {
                                let _ = event_tx.send(ComputerEvent::error_code(code, message));
                                continue;
                            }
                        };
                        if let Some(run) = active.as_ref().filter(|r| r.is_alive()) {
                            let _ = run.user_tx.send(msg);
                        }
                    }
                    _ => {}
                }
            }
            Message::Close(_) => break,
            _ => {}
        }
    }

    registry.cancel(&run_id);
    registry.unregister(&run_id);
    if let Some(run) = active.take() {
        let _ = run.handle.await;
    }
    drop(event_tx);
    let _ = writer.await;
}
