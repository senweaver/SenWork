// SPDX-License-Identifier: MIT
// Copyright (c) 2025-2026 SenWeaver
// Licensed under the MIT License.

use super::super::api::require_auth;
use super::super::AppState;
use axum::{
    extract::State,
    http::{HeaderMap, StatusCode},
    response::{IntoResponse, Json},
};

use crate::config::schema::{
    AssemblyAiSttConfig, DeepgramSttConfig, GoogleSttConfig, LocalWhisperConfig, OpenAiSttConfig,
    DEEPGRAM_STT_DEFAULT_API_URL, OPENAI_STT_DEFAULT_API_URL, OPENAI_STT_DEFAULT_REALTIME_URL,
};
use crate::config::{AliyunSttConfig, AliyunTtsConfig, Config};

const TRANSCRIPTION_PROVIDERS: &[&str] = &[
    "aliyun",
    "openai",
    "deepgram",
    "assemblyai",
    "groq",
    "google",
    "local_whisper",
];

const TTS_PROVIDERS: &[&str] = &["aliyun", "openai", "elevenlabs", "google", "edge", "piper"];

const TTS_TEST_PHRASE: &str = "语音播报已就绪。Voice playback is ready.";

fn key_hint(key: Option<&str>) -> Option<String> {
    let key = key.map(str::trim).filter(|k| !k.is_empty())?;
    let tail: String = key
        .chars()
        .rev()
        .take(4)
        .collect::<Vec<_>>()
        .into_iter()
        .rev()
        .collect();
    Some(format!("…{tail}"))
}

fn key_set(key: Option<&str>) -> bool {
    key.map(str::trim).is_some_and(|k| !k.is_empty())
}

fn env_present(name: &str) -> bool {
    std::env::var(name).is_ok_and(|v| !v.trim().is_empty())
}

fn secret_summary(key: Option<&str>, env_name: Option<&str>) -> serde_json::Value {
    let set = key_set(key);
    serde_json::json!({
        "apiKeySet": set,
        "apiKeyHint": key_hint(key),
        "apiKeyFromEnv": !set && env_name.is_some_and(env_present),
    })
}

fn merge(mut base: serde_json::Value, extra: serde_json::Value) -> serde_json::Value {
    if let (Some(base_map), Some(extra_map)) = (base.as_object_mut(), extra.as_object()) {
        for (k, v) in extra_map {
            base_map.insert(k.clone(), v.clone());
        }
    }
    base
}

fn build_payload(config: &Config) -> serde_json::Value {
    let transcription = &config.transcription;
    let aliyun = transcription.aliyun.clone().unwrap_or_default();
    let openai = transcription.openai.clone().unwrap_or_default();
    let deepgram = transcription.deepgram.clone().unwrap_or_default();
    let assemblyai = transcription.assemblyai.clone().unwrap_or_default();
    let google = transcription.google.clone().unwrap_or_default();
    let local = transcription.local_whisper.clone().unwrap_or_default();
    let tts = &config.tts;
    let tts_aliyun = tts.aliyun.clone().unwrap_or_default();
    let control = &config.voice_control;
    let realtime_ready = crate::computer::voice::realtime_asr_available(config);
    let streaming = crate::computer::voice::streaming_asr_available(config);
    let engine = crate::computer::voice::engine_kind(config);
    let batch_ready = crate::computer::narration::transcribe::transcription_configured(config);
    let tts_ready = crate::gateway::computer::voice::tts_ready(config);

    serde_json::json!({
        "transcription": {
            "enabled": transcription.enabled,
            "provider": crate::config::schema::normalize_transcription_provider(&transcription.default_provider)
                .unwrap_or(transcription.default_provider.trim()),
            "providers": TRANSCRIPTION_PROVIDERS,
            "language": transcription.language,
            "aliyun": merge(
                secret_summary(
                    aliyun.api_key.as_deref(),
                    Some(crate::channels::pipeline::transcription::ALIYUN_API_KEY_ENV),
                ),
                serde_json::json!({
                    "apiUrl": aliyun.api_url,
                    "batchApiUrl": aliyun.batch_api_url,
                    "workspaceId": aliyun.workspace_id,
                    "realtimeModel": aliyun.realtime_model,
                    "batchModel": aliyun.batch_model,
                    "languageHints": aliyun.normalized_language_hints(),
                    "vocabularyId": aliyun.vocabulary_id,
                    "disfluencyRemoval": aliyun.disfluency_removal,
                }),
            ),
            "groq": merge(
                secret_summary(
                    transcription.api_key.as_deref(),
                    Some(crate::channels::pipeline::transcription::GROQ_API_KEY_ENV),
                ),
                serde_json::json!({
                    "apiUrl": transcription.api_url,
                    "model": transcription.model,
                }),
            ),
            "openai": merge(
                secret_summary(openai.api_key.as_deref(), None),
                serde_json::json!({
                    "model": openai.model,
                    "realtimeModel": openai.realtime_model,
                    "apiUrl": openai.effective_api_url(),
                    "realtimeUrl": openai.effective_realtime_url(),
                }),
            ),
            "deepgram": merge(
                secret_summary(deepgram.api_key.as_deref(), None),
                serde_json::json!({
                    "model": deepgram.model,
                    "language": deepgram.language,
                    "apiUrl": deepgram.effective_api_url(),
                }),
            ),
            "assemblyai": secret_summary(assemblyai.api_key.as_deref(), None),
            "google": merge(
                secret_summary(google.api_key.as_deref(), None),
                serde_json::json!({ "languageCode": google.language_code }),
            ),
            "localWhisper": {
                "url": local.url,
                "bearerTokenSet": key_set(local.bearer_token.as_deref()),
                "bearerTokenHint": key_hint(local.bearer_token.as_deref()),
                "realtimeUrl": local.realtime_url,
                "model": local.model,
            },
        },
        "tts": {
            "enabled": tts.enabled,
            "provider": crate::config::schema::normalize_tts_provider(&tts.default_provider)
                .unwrap_or(tts.default_provider.trim()),
            "providers": TTS_PROVIDERS,
            "aliyun": merge(
                secret_summary(
                    tts_aliyun.api_key.as_deref(),
                    Some(crate::channels::pipeline::transcription::ALIYUN_API_KEY_ENV),
                ),
                serde_json::json!({
                    "apiUrl": tts_aliyun.api_url,
                    "workspaceId": tts_aliyun.workspace_id,
                    "model": tts_aliyun.model,
                    "voice": tts_aliyun.voice,
                    "format": tts_aliyun.format,
                    "sampleRate": tts_aliyun.sample_rate,
                    "voices": crate::channels::pipeline::tts::ALIYUN_TTS_VOICES,
                }),
            ),
        },
        "control": {
            "enabled": control.enabled,
            "interactionMode": crate::config::schema::normalize_voice_interaction_mode(&control.interaction_mode)
                .unwrap_or("push_to_talk"),
            "autoSend": control.auto_send,
            "confirmDelayMs": control.confirm_delay_ms,
            "idleTimeoutSecs": control.idle_timeout_secs,
            "sentenceSilenceMs": control.sentence_silence_ms,
            "soundCues": control.sound_cues,
            "announceCallUser": control.announce_call_user,
            "announceFinished": control.announce_finished,
            "announceError": control.announce_error,
            "inputDeviceId": control.input_device_id,
        },
        "capabilities": {
            "realtimeReady": realtime_ready,
            "streaming": streaming,
            "engine": engine,
            "batchReady": batch_ready,
            "ttsReady": tts_ready,
            "streamingProviders": crate::computer::voice::STREAMING_PROVIDERS,
            "languageHints": crate::config::schema::ALIYUN_STT_LANGUAGE_HINTS,
            "hotkey": "Ctrl+Shift+Space",
        },
    })
}

fn opt_string(value: Option<&serde_json::Value>) -> Option<Option<String>> {
    match value {
        None => None,
        Some(serde_json::Value::Null) => Some(None),
        Some(serde_json::Value::String(s)) => {
            let trimmed = s.trim();
            if trimmed.is_empty() {
                Some(None)
            } else {
                Some(Some(trimmed.to_string()))
            }
        }
        Some(_) => None,
    }
}

fn apply_string(target: &mut String, value: Option<&serde_json::Value>) {
    if let Some(Some(v)) = opt_string(value) {
        *target = v;
    }
}

fn apply_string_or_default(target: &mut String, value: Option<&serde_json::Value>, default: &str) {
    match opt_string(value) {
        Some(Some(v)) => *target = v,
        Some(None) => *target = default.to_string(),
        None => {}
    }
}

fn apply_optional(target: &mut Option<String>, value: Option<&serde_json::Value>) {
    if let Some(update) = opt_string(value) {
        *target = update;
    }
}

fn apply_optional_with_default(
    target: &mut Option<String>,
    value: Option<&serde_json::Value>,
    default: &str,
) {
    if let Some(update) = opt_string(value) {
        *target = update.filter(|v| v != default);
    }
}

fn apply_bool(target: &mut bool, value: Option<&serde_json::Value>) {
    if let Some(v) = value.and_then(|v| v.as_bool()) {
        *target = v;
    }
}

fn apply_u32(target: &mut u32, value: Option<&serde_json::Value>) {
    if let Some(v) = value.and_then(|v| v.as_u64()) {
        *target = v.min(u32::MAX as u64) as u32;
    }
}

fn apply_aliyun_stt(target: &mut AliyunSttConfig, body: &serde_json::Value) {
    apply_optional(&mut target.api_key, body.get("apiKey"));
    apply_string(&mut target.api_url, body.get("apiUrl"));
    apply_string(&mut target.batch_api_url, body.get("batchApiUrl"));
    apply_optional(&mut target.workspace_id, body.get("workspaceId"));
    apply_string(&mut target.realtime_model, body.get("realtimeModel"));
    apply_string(&mut target.batch_model, body.get("batchModel"));
    if let Some(arr) = body.get("languageHints").and_then(|v| v.as_array()) {
        target.language_hints = arr
            .iter()
            .filter_map(|v| v.as_str())
            .map(|s| s.trim().to_ascii_lowercase())
            .filter(|s| !s.is_empty())
            .collect();
    }
    apply_optional(&mut target.vocabulary_id, body.get("vocabularyId"));
    apply_bool(&mut target.disfluency_removal, body.get("disfluencyRemoval"));
}

fn apply_groq(cfg: &mut Config, body: &serde_json::Value) {
    apply_optional(&mut cfg.transcription.api_key, body.get("apiKey"));
    apply_string_or_default(
        &mut cfg.transcription.api_url,
        body.get("apiUrl"),
        &crate::config::TranscriptionConfig::default().api_url,
    );
    apply_string_or_default(
        &mut cfg.transcription.model,
        body.get("model"),
        &crate::config::TranscriptionConfig::default().model,
    );
}

fn apply_openai_stt(target: &mut OpenAiSttConfig, body: &serde_json::Value) {
    apply_optional(&mut target.api_key, body.get("apiKey"));
    apply_string_or_default(
        &mut target.model,
        body.get("model"),
        &OpenAiSttConfig::default().model,
    );
    apply_string_or_default(
        &mut target.realtime_model,
        body.get("realtimeModel"),
        &OpenAiSttConfig::default().realtime_model,
    );
    apply_optional_with_default(&mut target.api_url, body.get("apiUrl"), OPENAI_STT_DEFAULT_API_URL);
    apply_optional_with_default(
        &mut target.realtime_url,
        body.get("realtimeUrl"),
        OPENAI_STT_DEFAULT_REALTIME_URL,
    );
}

fn apply_deepgram_stt(target: &mut DeepgramSttConfig, body: &serde_json::Value) {
    apply_optional(&mut target.api_key, body.get("apiKey"));
    apply_string_or_default(
        &mut target.model,
        body.get("model"),
        &DeepgramSttConfig::default().model,
    );
    apply_optional(&mut target.language, body.get("language"));
    apply_optional_with_default(
        &mut target.api_url,
        body.get("apiUrl"),
        DEEPGRAM_STT_DEFAULT_API_URL,
    );
}

fn apply_assemblyai_stt(target: &mut AssemblyAiSttConfig, body: &serde_json::Value) {
    apply_optional(&mut target.api_key, body.get("apiKey"));
}

fn apply_google_stt(target: &mut GoogleSttConfig, body: &serde_json::Value) {
    apply_optional(&mut target.api_key, body.get("apiKey"));
    apply_string_or_default(
        &mut target.language_code,
        body.get("languageCode"),
        &GoogleSttConfig::default().language_code,
    );
}

fn apply_local_whisper(target: &mut LocalWhisperConfig, body: &serde_json::Value) {
    match opt_string(body.get("url")) {
        Some(Some(url)) => target.url = url,
        Some(None) => target.url.clear(),
        None => {}
    }
    apply_optional(&mut target.bearer_token, body.get("bearerToken"));
    apply_optional(&mut target.realtime_url, body.get("realtimeUrl"));
    apply_optional(&mut target.model, body.get("model"));
}

fn apply_tts(target: &mut AliyunTtsConfig, body: &serde_json::Value) {
    apply_optional(&mut target.api_key, body.get("apiKey"));
    apply_string(&mut target.api_url, body.get("apiUrl"));
    apply_optional(&mut target.workspace_id, body.get("workspaceId"));
    apply_string(&mut target.model, body.get("model"));
    apply_string(&mut target.voice, body.get("voice"));
    apply_string(&mut target.format, body.get("format"));
    apply_u32(&mut target.sample_rate, body.get("sampleRate"));
}

fn apply_transcription(cfg: &mut Config, t: &serde_json::Value) -> Result<(), String> {
    apply_bool(&mut cfg.transcription.enabled, t.get("enabled"));
    if let Some(provider) = t.get("provider").and_then(|v| v.as_str()) {
        let normalized = crate::config::schema::normalize_transcription_provider(provider)
            .ok_or_else(|| format!("unsupported transcription provider: {provider}"))?;
        cfg.transcription.default_provider = normalized.to_string();
    }
    apply_optional(&mut cfg.transcription.language, t.get("language"));
    if let Some(body) = t.get("aliyun") {
        let mut sub = cfg.transcription.aliyun.clone().unwrap_or_default();
        apply_aliyun_stt(&mut sub, body);
        cfg.transcription.aliyun = Some(sub);
    }
    if let Some(body) = t.get("groq") {
        apply_groq(cfg, body);
    }
    if let Some(body) = t.get("openai") {
        let mut sub = cfg.transcription.openai.clone().unwrap_or_default();
        apply_openai_stt(&mut sub, body);
        cfg.transcription.openai = Some(sub);
    }
    if let Some(body) = t.get("deepgram") {
        let mut sub = cfg.transcription.deepgram.clone().unwrap_or_default();
        apply_deepgram_stt(&mut sub, body);
        cfg.transcription.deepgram = Some(sub);
    }
    if let Some(body) = t.get("assemblyai") {
        let mut sub = cfg.transcription.assemblyai.clone().unwrap_or_default();
        apply_assemblyai_stt(&mut sub, body);
        cfg.transcription.assemblyai = Some(sub);
    }
    if let Some(body) = t.get("google") {
        let mut sub = cfg.transcription.google.clone().unwrap_or_default();
        apply_google_stt(&mut sub, body);
        cfg.transcription.google = Some(sub);
    }
    if let Some(body) = t.get("localWhisper") {
        let mut sub = cfg.transcription.local_whisper.clone().unwrap_or_default();
        apply_local_whisper(&mut sub, body);
        cfg.transcription.local_whisper = Some(sub);
    }
    let transcription = &mut cfg.transcription;
    match transcription.default_provider.as_str() {
        "aliyun" if transcription.aliyun.is_none() => {
            transcription.aliyun = Some(AliyunSttConfig::default());
        }
        "openai" if transcription.openai.is_none() => {
            transcription.openai = Some(OpenAiSttConfig::default());
        }
        "deepgram" if transcription.deepgram.is_none() => {
            transcription.deepgram = Some(DeepgramSttConfig::default());
        }
        "assemblyai" if transcription.assemblyai.is_none() => {
            transcription.assemblyai = Some(AssemblyAiSttConfig::default());
        }
        "google" if transcription.google.is_none() => {
            transcription.google = Some(GoogleSttConfig::default());
        }
        "local_whisper" if transcription.local_whisper.is_none() => {
            transcription.local_whisper = Some(LocalWhisperConfig::default());
        }
        _ => {}
    }
    Ok(())
}

fn apply_body(cfg: &mut Config, body: &serde_json::Value) -> Result<(), String> {
    if let Some(t) = body.get("transcription") {
        apply_transcription(cfg, t)?;
    }

    if let Some(t) = body.get("tts") {
        apply_bool(&mut cfg.tts.enabled, t.get("enabled"));
        if let Some(provider) = t.get("provider").and_then(|v| v.as_str()) {
            let normalized = crate::config::schema::normalize_tts_provider(provider)
                .ok_or_else(|| format!("unsupported tts provider: {provider}"))?;
            cfg.tts.default_provider = normalized.to_string();
        }
        if let Some(aliyun_body) = t.get("aliyun") {
            let mut aliyun = cfg.tts.aliyun.clone().unwrap_or_default();
            apply_tts(&mut aliyun, aliyun_body);
            if aliyun_body
                .get("shareTranscriptionKey")
                .and_then(|v| v.as_bool())
                .unwrap_or(false)
            {
                if let Some(key) = cfg
                    .transcription
                    .aliyun
                    .as_ref()
                    .and_then(|s| s.api_key.clone())
                    .filter(|k| !k.trim().is_empty())
                {
                    aliyun.api_key = Some(key);
                }
            }
            cfg.tts.aliyun = Some(aliyun);
        }
        if cfg.tts.default_provider == "aliyun" && cfg.tts.aliyun.is_none() {
            cfg.tts.aliyun = Some(AliyunTtsConfig::default());
        }
    }

    if let Some(c) = body.get("control") {
        apply_bool(&mut cfg.voice_control.enabled, c.get("enabled"));
        if let Some(mode) = c.get("interactionMode").and_then(|v| v.as_str()) {
            let normalized = crate::config::schema::normalize_voice_interaction_mode(mode)
                .ok_or_else(|| format!("unsupported interaction mode: {mode}"))?;
            cfg.voice_control.interaction_mode = normalized.to_string();
        }
        apply_bool(&mut cfg.voice_control.auto_send, c.get("autoSend"));
        apply_u32(&mut cfg.voice_control.confirm_delay_ms, c.get("confirmDelayMs"));
        apply_u32(&mut cfg.voice_control.idle_timeout_secs, c.get("idleTimeoutSecs"));
        apply_u32(&mut cfg.voice_control.sentence_silence_ms, c.get("sentenceSilenceMs"));
        apply_bool(&mut cfg.voice_control.sound_cues, c.get("soundCues"));
        apply_bool(&mut cfg.voice_control.announce_call_user, c.get("announceCallUser"));
        apply_bool(&mut cfg.voice_control.announce_finished, c.get("announceFinished"));
        apply_bool(&mut cfg.voice_control.announce_error, c.get("announceError"));
        apply_optional(&mut cfg.voice_control.input_device_id, c.get("inputDeviceId"));
    }

    let mut errors = Vec::new();
    let transcription = &cfg.transcription;
    if let Some(aliyun) = transcription.aliyun.as_ref() {
        errors.extend(aliyun.validate());
    }
    if let Some(openai) = transcription.openai.as_ref() {
        errors.extend(openai.validate());
    }
    if let Some(deepgram) = transcription.deepgram.as_ref() {
        errors.extend(deepgram.validate());
    }
    if transcription.default_provider == "local_whisper" {
        if let Some(local) = transcription.local_whisper.as_ref() {
            errors.extend(local.validate());
        }
    }
    errors.extend(transcription.validate());
    if let Some(aliyun) = cfg.tts.aliyun.as_ref() {
        errors.extend(aliyun.validate());
    }
    errors.extend(cfg.tts.validate());
    errors.extend(cfg.voice_control.validate());
    errors.sort();
    errors.dedup();
    if let Some(first) = errors.first() {
        return Err(first.clone());
    }
    Ok(())
}

pub async fn handle_voice_settings_get(
    State(state): State<AppState>,
    headers: HeaderMap,
) -> impl IntoResponse {
    if let Err(e) = require_auth(&state, &headers) {
        return e.into_response();
    }
    let config = state.live_config.load_ref();
    Json(build_payload(&config)).into_response()
}

pub async fn handle_voice_settings_put(
    State(state): State<AppState>,
    headers: HeaderMap,
    Json(body): Json<serde_json::Value>,
) -> impl IntoResponse {
    if let Err(e) = require_auth(&state, &headers) {
        return e.into_response();
    }
    let snapshot = {
        let mut cfg = state.config.lock();
        let mut draft = cfg.clone();
        if let Err(err) = apply_body(&mut draft, &body) {
            return (
                StatusCode::BAD_REQUEST,
                Json(serde_json::json!({ "error": err })),
            )
                .into_response();
        }
        *cfg = draft.clone();
        draft
    };

    if let Err(e) = crate::gateway::persist_config(&snapshot).await {
        tracing::error!("Failed to save config (voice-settings): {e}");
        return (
            StatusCode::INTERNAL_SERVER_ERROR,
            Json(serde_json::json!({ "error": "Failed to save configuration" })),
        )
            .into_response();
    }
    *state.config.lock() = snapshot.clone();
    state.push_live_config(snapshot.clone());
    Json(build_payload(&snapshot)).into_response()
}

pub async fn handle_voice_settings_test(
    State(state): State<AppState>,
    headers: HeaderMap,
    Json(body): Json<serde_json::Value>,
) -> impl IntoResponse {
    if let Err(e) = require_auth(&state, &headers) {
        return e.into_response();
    }
    let mut config: Config = state.live_config.load_ref().as_ref().clone();
    if let Err(err) = apply_body(&mut config, &body) {
        return (
            StatusCode::BAD_REQUEST,
            Json(serde_json::json!({ "ok": false, "error": err })),
        )
            .into_response();
    }
    let target = body
        .get("target")
        .and_then(|v| v.as_str())
        .unwrap_or("asr");
    let started = std::time::Instant::now();
    match target {
        "tts" => {
            if !crate::gateway::computer::voice::tts_ready(&config) {
                return (
                    StatusCode::PRECONDITION_FAILED,
                    Json(serde_json::json!({ "ok": false, "error": "speech synthesis is not configured" })),
                )
                    .into_response();
            }
            let provider = crate::config::schema::normalize_tts_provider(&config.tts.default_provider)
                .unwrap_or("openai")
                .to_string();
            let voice = if provider == "aliyun" {
                config
                    .tts
                    .aliyun
                    .as_ref()
                    .map(|a| a.voice.clone())
                    .unwrap_or_else(|| config.tts.default_voice.clone())
            } else {
                config.tts.default_voice.clone()
            };
            let manager = match crate::channels::pipeline::tts::TtsManager::new(&config.tts) {
                Ok(m) => m,
                Err(e) => {
                    return (
                        StatusCode::PRECONDITION_FAILED,
                        Json(serde_json::json!({ "ok": false, "error": e.to_string() })),
                    )
                        .into_response();
                }
            };
            match manager
                .synthesize_with_provider(TTS_TEST_PHRASE, &provider, &voice)
                .await
            {
                Ok(audio) => Json(serde_json::json!({
                    "ok": true,
                    "target": "tts",
                    "latencyMs": started.elapsed().as_millis() as u64,
                    "bytes": audio.len(),
                }))
                .into_response(),
                Err(e) => (
                    StatusCode::BAD_GATEWAY,
                    Json(serde_json::json!({ "ok": false, "error": e.to_string() })),
                )
                    .into_response(),
            }
        }
        _ => {
            let params = match crate::computer::voice::build_realtime_params(&config, false) {
                Ok(p) => p,
                Err(e) => {
                    return (
                        StatusCode::PRECONDITION_FAILED,
                        Json(serde_json::json!({ "ok": false, "error": e.to_string() })),
                    )
                        .into_response();
                }
            };
            let engine = params.kind();
            let provider = params.provider;
            match crate::computer::voice::probe_realtime(params).await {
                Ok(latency) => Json(serde_json::json!({
                    "ok": true,
                    "target": "asr",
                    "provider": provider,
                    "engine": engine,
                    "latencyMs": latency,
                }))
                .into_response(),
                Err(e) => (
                    StatusCode::BAD_GATEWAY,
                    Json(serde_json::json!({ "ok": false, "error": e.to_string() })),
                )
                    .into_response(),
            }
        }
    }
}
