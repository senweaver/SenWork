// SPDX-License-Identifier: MIT
// Copyright (c) 2025-2026 SenWeaver
// Licensed under the MIT License.

pub mod assemblyai;
pub mod chunked;
pub mod dashscope;
pub mod deepgram;
pub mod openai_realtime;
pub mod streaming;

use anyhow::{anyhow, Result};
use serde::Serialize;
use tokio::sync::mpsc;

use crate::config::{Config, TranscriptionConfig};

pub const VOICE_SAMPLE_RATE: u32 = 16_000;

pub const STREAMING_PROVIDERS: &[&str] = &["aliyun", "openai", "deepgram", "assemblyai"];

#[derive(Debug, Clone, Serialize)]
#[serde(tag = "type", rename_all = "snake_case")]
pub enum VoiceEvent {
    Ready,
    Partial {
        text: String,
        #[serde(rename = "beginMs", skip_serializing_if = "Option::is_none")]
        begin_ms: Option<u64>,
    },
    Final {
        text: String,
        #[serde(rename = "beginMs", skip_serializing_if = "Option::is_none")]
        begin_ms: Option<u64>,
        #[serde(rename = "endMs", skip_serializing_if = "Option::is_none")]
        end_ms: Option<u64>,
    },
    Segment {
        #[serde(rename = "durationMs")]
        duration_ms: u64,
    },
    Warning {
        code: String,
        message: String,
    },
    Error {
        code: String,
        message: String,
    },
    Closed,
}

#[derive(Debug)]
pub enum SessionCommand {
    Audio(Vec<u8>),
    Finish,
    Cancel,
}

pub struct RealtimeAsrSession {
    pub commands: mpsc::Sender<SessionCommand>,
    pub events: mpsc::Receiver<VoiceEvent>,
}

#[derive(Debug, Clone)]
pub struct VoiceError {
    pub code: String,
    pub message: String,
}

impl VoiceError {
    pub fn new(code: &str, message: impl Into<String>) -> Self {
        Self {
            code: code.to_string(),
            message: message.into(),
        }
    }
}

impl std::fmt::Display for VoiceError {
    fn fmt(&self, f: &mut std::fmt::Formatter<'_>) -> std::fmt::Result {
        write!(f, "{}", self.message)
    }
}

impl std::error::Error for VoiceError {}

pub fn error_code(err: &anyhow::Error) -> &str {
    err.downcast_ref::<VoiceError>()
        .map(|e| e.code.as_str())
        .unwrap_or("ConnectionFailed")
}

#[derive(Debug, Clone, Copy, PartialEq, Eq, Serialize)]
#[serde(rename_all = "snake_case")]
pub enum VoiceEngineKind {
    Streaming,
    Chunked,
}

#[derive(Debug, Clone)]
pub struct SessionOptions {
    pub language_hints: Vec<String>,
    pub language: Option<String>,
    pub prompt: Option<String>,
    pub sentence_silence_ms: u32,
    pub continuous: bool,
}

#[derive(Debug, Clone)]
pub enum EngineParams {
    Dashscope(dashscope::Params),
    OpenAiRealtime(openai_realtime::Params),
    Deepgram(deepgram::Params),
    AssemblyAi(assemblyai::Params),
    Chunked(chunked::Params),
}

#[derive(Debug, Clone)]
pub struct RealtimeAsrParams {
    pub provider: &'static str,
    pub engine: EngineParams,
}

impl RealtimeAsrParams {
    pub fn kind(&self) -> VoiceEngineKind {
        match self.engine {
            EngineParams::Chunked(_) => VoiceEngineKind::Chunked,
            _ => VoiceEngineKind::Streaming,
        }
    }
}

pub fn resolve_provider(config: &Config) -> Option<&'static str> {
    crate::config::schema::normalize_transcription_provider(
        &config.transcription.default_provider,
    )
}

pub fn engine_kind(config: &Config) -> VoiceEngineKind {
    match resolve_provider(config) {
        Some("aliyun") | Some("openai") | Some("deepgram") | Some("assemblyai") => {
            VoiceEngineKind::Streaming
        }
        Some("local_whisper")
            if config
                .transcription
                .local_whisper
                .as_ref()
                .is_some_and(|l| l.effective_realtime_url().is_some()) =>
        {
            VoiceEngineKind::Streaming
        }
        _ => VoiceEngineKind::Chunked,
    }
}

fn voice_provider_configured(transcription: &TranscriptionConfig, provider: &str) -> bool {
    if provider == "local_whisper" {
        return transcription.local_whisper.as_ref().is_some_and(|local| {
            !local.url.trim().is_empty() || local.effective_realtime_url().is_some()
        });
    }
    crate::channels::pipeline::transcription::provider_configured(transcription, provider)
}

pub fn realtime_asr_available(config: &Config) -> bool {
    resolve_provider(config)
        .is_some_and(|provider| voice_provider_configured(&config.transcription, provider))
}

pub fn streaming_asr_available(config: &Config) -> bool {
    realtime_asr_available(config) && engine_kind(config) == VoiceEngineKind::Streaming
}

fn non_empty(value: Option<&str>) -> Option<String> {
    value
        .map(str::trim)
        .filter(|v| !v.is_empty())
        .map(ToOwned::to_owned)
}

fn session_options(config: &Config, provider: &str, continuous: bool) -> SessionOptions {
    let transcription = &config.transcription;
    let hints = if provider == "aliyun" {
        transcription
            .aliyun
            .as_ref()
            .map(|a| a.normalized_language_hints())
            .unwrap_or_default()
    } else {
        Vec::new()
    };
    let language = match hints.as_slice() {
        [only] => Some(only.clone()),
        _ => non_empty(transcription.language.as_deref()),
    };
    SessionOptions {
        language,
        language_hints: hints,
        prompt: non_empty(transcription.initial_prompt.as_deref()),
        sentence_silence_ms: config.voice_control.clamped_sentence_silence_ms(),
        continuous,
    }
}

pub fn build_realtime_params(config: &Config, continuous: bool) -> Result<RealtimeAsrParams> {
    let provider = resolve_provider(config).ok_or_else(|| {
        VoiceError::new(
            "NotConfigured",
            format!(
                "transcription.default_provider must be one of: {}",
                crate::config::schema::TRANSCRIPTION_PROVIDER_LIST
            ),
        )
    })?;
    let transcription = &config.transcription;
    if !voice_provider_configured(transcription, provider) {
        return Err(anyhow!(VoiceError::new(
            "NotConfigured",
            format!(
                "speech recognition provider '{provider}' is missing its API key or endpoint; configure it in the voice settings"
            ),
        )));
    }
    let options = session_options(config, provider, continuous);
    let engine = match provider {
        "aliyun" => EngineParams::Dashscope(dashscope::Params::from_config(transcription, &options)?),
        "openai" => {
            EngineParams::OpenAiRealtime(openai_realtime::Params::from_openai(transcription, &options)?)
        }
        "deepgram" => EngineParams::Deepgram(deepgram::Params::from_config(transcription, &options)?),
        "assemblyai" => {
            EngineParams::AssemblyAi(assemblyai::Params::from_config(transcription, &options)?)
        }
        "local_whisper"
            if transcription
                .local_whisper
                .as_ref()
                .is_some_and(|l| l.effective_realtime_url().is_some()) =>
        {
            EngineParams::OpenAiRealtime(openai_realtime::Params::from_local_whisper(
                transcription,
                &options,
            )?)
        }
        _ => EngineParams::Chunked(chunked::Params::from_config(transcription, &options)),
    };
    Ok(RealtimeAsrParams { provider, engine })
}

pub async fn open_realtime_session(params: RealtimeAsrParams) -> Result<RealtimeAsrSession> {
    match params.engine {
        EngineParams::Dashscope(p) => streaming::open_session(dashscope::Protocol::new(p)).await,
        EngineParams::OpenAiRealtime(p) => {
            streaming::open_session(openai_realtime::Protocol::new(p)).await
        }
        EngineParams::Deepgram(p) => streaming::open_session(deepgram::Protocol::new(p)).await,
        EngineParams::AssemblyAi(p) => streaming::open_session(assemblyai::Protocol::new(p)).await,
        EngineParams::Chunked(p) => Ok(chunked::open_session(p)),
    }
}

pub async fn probe_realtime(params: RealtimeAsrParams) -> Result<u64> {
    match params.engine {
        EngineParams::Dashscope(p) => streaming::probe(dashscope::Protocol::new(p)).await,
        EngineParams::OpenAiRealtime(p) => streaming::probe(openai_realtime::Protocol::new(p)).await,
        EngineParams::Deepgram(p) => streaming::probe(deepgram::Protocol::new(p)).await,
        EngineParams::AssemblyAi(p) => streaming::probe(assemblyai::Protocol::new(p)).await,
        EngineParams::Chunked(p) => chunked::probe(p).await,
    }
}
