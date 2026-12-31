// SPDX-License-Identifier: MIT
// Copyright (c) 2025-2026 SenWeaver
// Licensed under the MIT License.

use super::super::AppState;
use axum::{
    extract::{
        ws::{Message, WebSocket},
        Path, State, WebSocketUpgrade,
    },
    http::{header, HeaderMap, StatusCode},
    response::{IntoResponse, Json},
};
use futures_util::{SinkExt, StreamExt};
use std::time::Duration;

use crate::computer::voice::{SessionCommand, VoiceEvent, VOICE_SAMPLE_RATE};
use crate::config::Config;

const START_MESSAGE_TIMEOUT: Duration = Duration::from_secs(10);
const MAX_AUDIO_FRAME_BYTES: usize = 64 * 1024;
const MAX_SESSION_AUDIO_BYTES: usize = 32_000 * 20 * 60;
const MAX_TTS_CHARS: usize = 600;

fn voice_error_json(code: &str, message: &str) -> String {
    serde_json::json!({ "type": "error", "code": code, "message": message }).to_string()
}

fn config_snapshot(state: &AppState) -> Config {
    state.live_config.load_ref().as_ref().clone()
}

pub async fn handle_ws_computer_voice(
    State(state): State<AppState>,
    Path(session_id): Path<String>,
    headers: HeaderMap,
    ws: WebSocketUpgrade,
) -> impl IntoResponse {
    if let Some(reject) =
        crate::gateway::cors::reject_ws_disallowed_origin(&headers, "/ws/computer-voice")
    {
        return reject;
    }
    if state.exposed || state.pairing.require_pairing() {
        let tokens = super::super::ws::websocket_tokens(&headers, None);
        let authed = tokens.iter().any(|token| {
            if state.exposed {
                state.pairing.is_authenticated_strict(token)
            } else {
                state.pairing.is_authenticated(token)
            }
        });
        if !authed {
            return (
                StatusCode::UNAUTHORIZED,
                "Unauthorized  - provide Authorization header or pairing token",
            )
                .into_response();
        }
    }
    let ws = super::super::ws::with_websocket_auth_protocol(ws, &headers);
    ws.on_upgrade(move |socket| handle_voice_socket(socket, state, session_id))
        .into_response()
}

struct StartRequest {
    continuous: bool,
}

fn parse_start(value: &serde_json::Value) -> Result<StartRequest, String> {
    if value.get("type").and_then(|v| v.as_str()) != Some("start") {
        return Err("first message must be a start request".to_string());
    }
    if let Some(rate) = value.get("sampleRate").and_then(|v| v.as_u64()) {
        if rate != VOICE_SAMPLE_RATE as u64 {
            return Err(format!("sampleRate must be {VOICE_SAMPLE_RATE}"));
        }
    }
    let continuous = value
        .get("continuous")
        .and_then(|v| v.as_bool())
        .unwrap_or(false);
    Ok(StartRequest { continuous })
}

async fn handle_voice_socket(socket: WebSocket, state: AppState, session_id: String) {
    let (mut sink, mut stream) = socket.split();

    let start = tokio::time::timeout(START_MESSAGE_TIMEOUT, async {
        while let Some(Ok(frame)) = stream.next().await {
            match frame {
                Message::Text(text) => {
                    let value: serde_json::Value = match serde_json::from_str(text.as_str()) {
                        Ok(v) => v,
                        Err(_) => return Err("invalid start message".to_string()),
                    };
                    return parse_start(&value);
                }
                Message::Close(_) => return Err("closed".to_string()),
                _ => {}
            }
        }
        Err("closed".to_string())
    })
    .await;

    let start = match start {
        Ok(Ok(start)) => start,
        Ok(Err(message)) => {
            if message != "closed" {
                let _ = sink
                    .send(Message::Text(voice_error_json("BadRequest", &message).into()))
                    .await;
            }
            let _ = sink.close().await;
            return;
        }
        Err(_) => {
            let _ = sink
                .send(Message::Text(
                    voice_error_json("BadRequest", "start request timed out").into(),
                ))
                .await;
            let _ = sink.close().await;
            return;
        }
    };

    let config = config_snapshot(&state);
    let params = match crate::computer::voice::build_realtime_params(&config, start.continuous) {
        Ok(params) => params,
        Err(e) => {
            let code = crate::computer::voice::error_code(&e);
            let code = if code == "ConnectionFailed" { "NotConfigured" } else { code };
            let _ = sink
                .send(Message::Text(voice_error_json(code, &e.to_string()).into()))
                .await;
            let _ = sink.close().await;
            return;
        }
    };
    let provider = params.provider;
    let engine = params.kind();

    let mut session = match crate::computer::voice::open_realtime_session(params).await {
        Ok(session) => session,
        Err(e) => {
            let code = crate::computer::voice::error_code(&e);
            let _ = sink
                .send(Message::Text(voice_error_json(code, &e.to_string()).into()))
                .await;
            let _ = sink.close().await;
            return;
        }
    };

    tracing::debug!(
        session = %session_id,
        provider,
        engine = ?engine,
        "computer voice session opened"
    );
    let mut audio_bytes = 0usize;

    loop {
        tokio::select! {
            event = session.events.recv() => {
                let Some(event) = event else {
                    break;
                };
                let terminal = matches!(event, VoiceEvent::Closed | VoiceEvent::Error { .. });
                let payload = match serde_json::to_string(&event) {
                    Ok(p) => p,
                    Err(_) => continue,
                };
                if sink.send(Message::Text(payload.into())).await.is_err() {
                    let _ = session.commands.send(SessionCommand::Cancel).await;
                    break;
                }
                if terminal {
                    break;
                }
            }
            frame = stream.next() => {
                match frame {
                    Some(Ok(Message::Binary(chunk))) => {
                        if chunk.len() > MAX_AUDIO_FRAME_BYTES {
                            let _ = sink.send(Message::Text(
                                voice_error_json("FrameTooLarge", "audio frame exceeds the size limit").into(),
                            )).await;
                            let _ = session.commands.send(SessionCommand::Cancel).await;
                            break;
                        }
                        audio_bytes += chunk.len();
                        if audio_bytes > MAX_SESSION_AUDIO_BYTES {
                            let _ = sink.send(Message::Text(
                                voice_error_json("SessionTooLong", "voice session audio limit reached").into(),
                            )).await;
                            let _ = session.commands.send(SessionCommand::Cancel).await;
                            break;
                        }
                        if session.commands.send(SessionCommand::Audio(chunk.to_vec())).await.is_err() {
                            break;
                        }
                    }
                    Some(Ok(Message::Text(text))) => {
                        let kind = serde_json::from_str::<serde_json::Value>(text.as_str())
                            .ok()
                            .and_then(|v| v.get("type").and_then(|t| t.as_str()).map(str::to_string))
                            .unwrap_or_default();
                        match kind.as_str() {
                            "finish" => {
                                let _ = session.commands.send(SessionCommand::Finish).await;
                            }
                            "cancel" => {
                                let _ = session.commands.send(SessionCommand::Cancel).await;
                                break;
                            }
                            _ => {}
                        }
                    }
                    Some(Ok(Message::Close(_))) | None | Some(Err(_)) => {
                        let _ = session.commands.send(SessionCommand::Cancel).await;
                        break;
                    }
                    Some(Ok(_)) => {}
                }
            }
        }
    }
    let _ = sink.close().await;
    tracing::debug!(session = %session_id, "computer voice session closed");
}

fn tts_content_type(format: &str) -> &'static str {
    match format.trim().to_ascii_lowercase().as_str() {
        "wav" => "audio/wav",
        "pcm" => "audio/L16",
        "opus" => "audio/ogg",
        "aac" => "audio/aac",
        "flac" => "audio/flac",
        _ => "audio/mpeg",
    }
}

pub fn tts_ready(config: &Config) -> bool {
    if !config.tts.enabled {
        return false;
    }
    let Some(provider) = crate::config::schema::normalize_tts_provider(&config.tts.default_provider)
    else {
        return false;
    };
    match provider {
        "openai" => config.tts.openai.is_some(),
        "elevenlabs" => config.tts.elevenlabs.is_some(),
        "google" => config.tts.google.is_some(),
        "edge" => config.tts.edge.is_some(),
        "piper" => config.tts.piper.is_some(),
        "aliyun" => config
            .tts
            .aliyun
            .as_ref()
            .is_some_and(|a| crate::channels::pipeline::tts::resolve_aliyun_tts_api_key(a).is_some()),
        _ => false,
    }
}

fn resolve_tts_voice(config: &Config, provider: &str, requested: Option<&str>) -> String {
    if let Some(voice) = requested.map(str::trim).filter(|v| !v.is_empty()) {
        return voice.to_string();
    }
    if provider == "aliyun" {
        if let Some(aliyun) = config.tts.aliyun.as_ref() {
            return aliyun.voice.clone();
        }
    }
    config.tts.default_voice.clone()
}

fn resolve_tts_format(config: &Config, provider: &str) -> String {
    if provider == "aliyun" {
        if let Some(aliyun) = config.tts.aliyun.as_ref() {
            return aliyun.format.clone();
        }
    }
    config.tts.default_format.clone()
}

pub async fn handle_voice_tts(
    State(state): State<AppState>,
    headers: HeaderMap,
    Json(body): Json<serde_json::Value>,
) -> impl IntoResponse {
    if let Err(e) = super::super::api::require_auth(&state, &headers) {
        return e.into_response();
    }
    let text = body
        .get("text")
        .and_then(|v| v.as_str())
        .map(str::trim)
        .unwrap_or("");
    if text.is_empty() {
        return (
            StatusCode::BAD_REQUEST,
            Json(serde_json::json!({ "error": "text is required" })),
        )
            .into_response();
    }
    let text: String = text.chars().take(MAX_TTS_CHARS).collect();
    let config = config_snapshot(&state);
    if !tts_ready(&config) {
        return (
            StatusCode::PRECONDITION_FAILED,
            Json(serde_json::json!({ "error": "speech synthesis is not configured" })),
        )
            .into_response();
    }
    let provider = crate::config::schema::normalize_tts_provider(&config.tts.default_provider)
        .unwrap_or("openai")
        .to_string();
    let voice = resolve_tts_voice(
        &config,
        &provider,
        body.get("voice").and_then(|v| v.as_str()),
    );
    let format = resolve_tts_format(&config, &provider);
    let manager = match crate::channels::pipeline::tts::TtsManager::new(&config.tts) {
        Ok(manager) => manager,
        Err(e) => {
            return (
                StatusCode::PRECONDITION_FAILED,
                Json(serde_json::json!({ "error": e.to_string() })),
            )
                .into_response();
        }
    };
    match manager
        .synthesize_with_provider(&text, &provider, &voice)
        .await
    {
        Ok(audio) => (
            StatusCode::OK,
            [
                (header::CONTENT_TYPE, tts_content_type(&format)),
                (header::CACHE_CONTROL, "no-store"),
            ],
            audio,
        )
            .into_response(),
        Err(e) => (
            StatusCode::BAD_GATEWAY,
            Json(serde_json::json!({ "error": e.to_string() })),
        )
            .into_response(),
    }
}
