// SPDX-License-Identifier: MIT
// Copyright (c) 2025-2026 SenWeaver
// Licensed under the MIT License.

use std::time::Duration;

use anyhow::{anyhow, Result};
use base64::Engine as _;
use tokio_tungstenite::tungstenite::Message;

use super::streaming::{ProtocolEvent, StreamingProtocol};
use super::{SessionOptions, VoiceError, VOICE_SAMPLE_RATE};
use crate::config::TranscriptionConfig;

const TARGET_SAMPLE_RATE: u32 = 24_000;
const VAD_THRESHOLD: f64 = 0.5;
const VAD_PREFIX_PADDING_MS: u32 = 300;

#[derive(Debug, Clone)]
pub struct Params {
    pub api_key: Option<String>,
    pub url: String,
    pub model: String,
    pub language: Option<String>,
    pub prompt: Option<String>,
    pub silence_ms: u32,
    pub service_key: &'static str,
    pub display_name: &'static str,
}

impl Params {
    pub fn from_openai(transcription: &TranscriptionConfig, options: &SessionOptions) -> Result<Self> {
        let openai = transcription.openai.clone().unwrap_or_default();
        let api_key = openai
            .api_key
            .as_deref()
            .map(str::trim)
            .filter(|k| !k.is_empty())
            .map(ToOwned::to_owned)
            .ok_or_else(|| {
                anyhow!(VoiceError::new(
                    "NotConfigured",
                    "OpenAI API key is not configured; set it in the voice settings",
                ))
            })?;
        Ok(Self {
            api_key: Some(api_key),
            url: openai.effective_realtime_url(),
            model: openai.realtime_model.trim().to_string(),
            language: options.language.clone(),
            prompt: options.prompt.clone(),
            silence_ms: options.sentence_silence_ms,
            service_key: "transcription.openai",
            display_name: "OpenAI Realtime",
        })
    }

    pub fn from_local_whisper(
        transcription: &TranscriptionConfig,
        options: &SessionOptions,
    ) -> Result<Self> {
        let local = transcription.local_whisper.clone().unwrap_or_default();
        let url = local
            .effective_realtime_url()
            .map(ToOwned::to_owned)
            .ok_or_else(|| {
                anyhow!(VoiceError::new(
                    "NotConfigured",
                    "local_whisper.realtime_url is not configured",
                ))
            })?;
        Ok(Self {
            api_key: local.effective_bearer_token().map(ToOwned::to_owned),
            url,
            model: local
                .model
                .as_deref()
                .map(str::trim)
                .filter(|m| !m.is_empty())
                .unwrap_or("whisper-1")
                .to_string(),
            language: options.language.clone(),
            prompt: options.prompt.clone(),
            silence_ms: options.sentence_silence_ms,
            service_key: "transcription.local_whisper",
            display_name: "local realtime transcription",
        })
    }
}

struct Upsampler {
    prev: Option<i16>,
    pos: f64,
    step: f64,
}

impl Upsampler {
    fn new(from_rate: u32, to_rate: u32) -> Self {
        Self {
            prev: None,
            pos: 0.0,
            step: f64::from(from_rate) / f64::from(to_rate),
        }
    }

    fn process(&mut self, pcm: &[u8]) -> Vec<u8> {
        let mut samples: Vec<i16> = Vec::with_capacity(pcm.len() / 2 + 1);
        let mut chunks = pcm.chunks_exact(2);
        let first = chunks
            .next()
            .map(|c| i16::from_le_bytes([c[0], c[1]]));
        let Some(first) = first else {
            return Vec::new();
        };
        samples.push(self.prev.unwrap_or(first));
        samples.push(first);
        for c in chunks {
            samples.push(i16::from_le_bytes([c[0], c[1]]));
        }
        let last_index = samples.len() - 1;
        let mut out = Vec::with_capacity(samples.len() * 3 / 2 * 2 + 4);
        let mut pos = self.pos;
        while pos < last_index as f64 {
            let index = pos.floor() as usize;
            let frac = pos - index as f64;
            let a = f64::from(samples[index]);
            let b = f64::from(samples[(index + 1).min(last_index)]);
            let value = (a + (b - a) * frac).round().clamp(-32768.0, 32767.0) as i16;
            out.extend_from_slice(&value.to_le_bytes());
            pos += self.step;
        }
        self.pos = pos - last_index as f64;
        self.prev = Some(samples[last_index]);
        out
    }
}

pub struct Protocol {
    params: Params,
    upsampler: Upsampler,
    ready: bool,
    finishing: bool,
    legacy_fallback_sent: bool,
    first_error: Option<(String, String)>,
    pending_items: usize,
    current_text: String,
}

impl Protocol {
    pub fn new(params: Params) -> Self {
        Self {
            params,
            upsampler: Upsampler::new(VOICE_SAMPLE_RATE, TARGET_SAMPLE_RATE),
            ready: false,
            finishing: false,
            legacy_fallback_sent: false,
            first_error: None,
            pending_items: 0,
            current_text: String::new(),
        }
    }

    fn transcription_config(&self) -> serde_json::Value {
        let mut transcription = serde_json::json!({ "model": self.params.model });
        if let Some(language) = self.params.language.as_deref() {
            transcription["language"] = serde_json::Value::String(language.to_string());
        }
        if let Some(prompt) = self.params.prompt.as_deref() {
            transcription["prompt"] = serde_json::Value::String(prompt.to_string());
        }
        transcription
    }

    fn turn_detection(&self) -> serde_json::Value {
        serde_json::json!({
            "type": "server_vad",
            "threshold": VAD_THRESHOLD,
            "prefix_padding_ms": VAD_PREFIX_PADDING_MS,
            "silence_duration_ms": self.params.silence_ms,
        })
    }

    fn session_update_frame(&self) -> Message {
        Message::Text(
            serde_json::json!({
                "type": "session.update",
                "session": {
                    "type": "transcription",
                    "audio": {
                        "input": {
                            "format": { "type": "audio/pcm", "rate": TARGET_SAMPLE_RATE },
                            "noise_reduction": { "type": "near_field" },
                            "transcription": self.transcription_config(),
                            "turn_detection": self.turn_detection(),
                        }
                    }
                }
            })
            .to_string()
            .into(),
        )
    }

    fn legacy_session_update_frame(&self) -> Message {
        Message::Text(
            serde_json::json!({
                "type": "transcription_session.update",
                "session": {
                    "input_audio_format": "pcm16",
                    "input_audio_transcription": self.transcription_config(),
                    "turn_detection": self.turn_detection(),
                    "input_audio_noise_reduction": { "type": "near_field" },
                }
            })
            .to_string()
            .into(),
        )
    }

    fn map_error_code(code: &str) -> String {
        match code {
            "invalid_api_key" | "invalid_authentication" | "authentication_error" => {
                "InvalidApiKey".to_string()
            }
            "rate_limit_exceeded" | "insufficient_quota" => "Throttling".to_string(),
            other if !other.is_empty() => other.to_string(),
            _ => "SessionFailed".to_string(),
        }
    }

    fn become_ready(&mut self) -> Vec<ProtocolEvent> {
        if self.ready {
            return Vec::new();
        }
        self.ready = true;
        vec![ProtocolEvent::Ready]
    }
}

impl StreamingProtocol for Protocol {
    fn display_name(&self) -> &'static str {
        self.params.display_name
    }

    fn service_key(&self) -> &'static str {
        self.params.service_key
    }

    fn url(&self) -> String {
        self.params.url.clone()
    }

    fn headers(&self) -> Vec<(String, String)> {
        let mut headers = vec![("user-agent".to_string(), "SenWeaverCoding".to_string())];
        if let Some(key) = self.params.api_key.as_deref() {
            headers.push(("Authorization".to_string(), format!("Bearer {key}")));
        }
        headers
    }

    fn ready_on_connect(&self) -> bool {
        false
    }

    fn start_frames(&mut self) -> Vec<Message> {
        vec![self.session_update_frame()]
    }

    fn audio_frame(&mut self, pcm: &[u8]) -> Option<Message> {
        let resampled = self.upsampler.process(pcm);
        if resampled.is_empty() {
            return None;
        }
        let audio = base64::engine::general_purpose::STANDARD.encode(resampled);
        Some(Message::Text(
            serde_json::json!({ "type": "input_audio_buffer.append", "audio": audio })
                .to_string()
                .into(),
        ))
    }

    fn finish_frames(&mut self) -> Vec<Message> {
        self.finishing = true;
        vec![Message::Text(
            serde_json::json!({ "type": "input_audio_buffer.commit" })
                .to_string()
                .into(),
        )]
    }

    fn keepalive(&self) -> Option<(Duration, Message)> {
        None
    }

    fn parse(&mut self, text: &str) -> Vec<ProtocolEvent> {
        let Ok(value) = serde_json::from_str::<serde_json::Value>(text) else {
            return Vec::new();
        };
        match value["type"].as_str().unwrap_or("") {
            "session.created" | "transcription_session.created" => Vec::new(),
            "session.updated" | "transcription_session.updated" => self.become_ready(),
            "input_audio_buffer.speech_started" => {
                self.current_text.clear();
                Vec::new()
            }
            "input_audio_buffer.committed" => {
                self.pending_items += 1;
                Vec::new()
            }
            "conversation.item.input_audio_transcription.delta" => {
                let delta = value["delta"].as_str().unwrap_or("");
                if delta.is_empty() {
                    return Vec::new();
                }
                self.current_text.push_str(delta);
                vec![ProtocolEvent::Partial {
                    text: self.current_text.clone(),
                    begin_ms: None,
                }]
            }
            "conversation.item.input_audio_transcription.completed" => {
                self.pending_items = self.pending_items.saturating_sub(1);
                let transcript = value["transcript"]
                    .as_str()
                    .map(str::trim)
                    .unwrap_or("")
                    .to_string();
                self.current_text.clear();
                let mut events = Vec::new();
                if !transcript.is_empty() {
                    events.push(ProtocolEvent::Final {
                        text: transcript,
                        begin_ms: None,
                        end_ms: None,
                    });
                }
                if self.finishing && self.pending_items == 0 {
                    events.push(ProtocolEvent::Finished);
                }
                events
            }
            "conversation.item.input_audio_transcription.failed" => {
                self.pending_items = self.pending_items.saturating_sub(1);
                self.current_text.clear();
                let message = value["error"]["message"]
                    .as_str()
                    .unwrap_or("transcription of the last utterance failed")
                    .to_string();
                let mut events = vec![ProtocolEvent::Warning {
                    code: "TranscribeFailed".to_string(),
                    message,
                }];
                if self.finishing && self.pending_items == 0 {
                    events.push(ProtocolEvent::Finished);
                }
                events
            }
            "error" => {
                let code = value["error"]["code"].as_str().unwrap_or("");
                let message = value["error"]["message"]
                    .as_str()
                    .unwrap_or("realtime transcription error")
                    .to_string();
                if !self.ready {
                    if !self.legacy_fallback_sent {
                        self.legacy_fallback_sent = true;
                        self.first_error = Some((Self::map_error_code(code), message));
                        return vec![ProtocolEvent::Send(self.legacy_session_update_frame())];
                    }
                    let (first_code, first_message) = self
                        .first_error
                        .take()
                        .unwrap_or_else(|| (Self::map_error_code(code), message));
                    return vec![ProtocolEvent::Failed {
                        code: first_code,
                        message: first_message,
                    }];
                }
                if self.finishing
                    && (code == "input_audio_buffer_commit_empty"
                        || message.to_ascii_lowercase().contains("buffer too small")
                        || message.to_ascii_lowercase().contains("buffer is empty"))
                {
                    if self.pending_items == 0 {
                        return vec![ProtocolEvent::Finished];
                    }
                    return Vec::new();
                }
                vec![ProtocolEvent::Failed {
                    code: Self::map_error_code(code),
                    message,
                }]
            }
            _ => Vec::new(),
        }
    }
}
