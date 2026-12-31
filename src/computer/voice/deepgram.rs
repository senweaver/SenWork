// SPDX-License-Identifier: MIT
// Copyright (c) 2025-2026 SenWeaver
// Licensed under the MIT License.

use std::time::Duration;

use anyhow::{anyhow, Result};
use tokio_tungstenite::tungstenite::Message;

use super::streaming::{ProtocolEvent, StreamingProtocol};
use super::{SessionOptions, VoiceError, VOICE_SAMPLE_RATE};
use crate::config::TranscriptionConfig;

const SERVICE_KEY: &str = "transcription.deepgram";
const KEEPALIVE_PERIOD: Duration = Duration::from_secs(5);
const MIN_UTTERANCE_END_MS: u32 = 1000;

#[derive(Debug, Clone)]
pub struct Params {
    pub api_key: String,
    pub base_url: String,
    pub model: String,
    pub language: Option<String>,
    pub endpointing_ms: u32,
}

impl Params {
    pub fn from_config(transcription: &TranscriptionConfig, options: &SessionOptions) -> Result<Self> {
        let deepgram = transcription.deepgram.clone().unwrap_or_default();
        let api_key = deepgram
            .api_key
            .as_deref()
            .map(str::trim)
            .filter(|k| !k.is_empty())
            .map(ToOwned::to_owned)
            .ok_or_else(|| {
                anyhow!(VoiceError::new(
                    "NotConfigured",
                    "Deepgram API key is not configured; set it in the voice settings",
                ))
            })?;
        let model = deepgram.model.trim().to_string();
        let language = deepgram
            .effective_language()
            .map(ToOwned::to_owned)
            .or_else(|| options.language.clone())
            .or_else(|| {
                if model.starts_with("nova-3") {
                    Some("multi".to_string())
                } else {
                    None
                }
            });
        Ok(Self {
            api_key,
            base_url: deepgram.effective_realtime_url(),
            model,
            language,
            endpointing_ms: options.sentence_silence_ms,
        })
    }
}

pub struct Protocol {
    params: Params,
    finalized: Vec<String>,
    finishing: bool,
}

impl Protocol {
    pub fn new(params: Params) -> Self {
        Self {
            params,
            finalized: Vec::new(),
            finishing: false,
        }
    }

    fn joined(&self, tail: &str) -> String {
        let mut parts: Vec<&str> = self.finalized.iter().map(String::as_str).collect();
        let tail = tail.trim();
        if !tail.is_empty() {
            parts.push(tail);
        }
        parts.join(" ").trim().to_string()
    }

    fn control_frame(kind: &str) -> Message {
        Message::Text(serde_json::json!({ "type": kind }).to_string().into())
    }
}

impl StreamingProtocol for Protocol {
    fn display_name(&self) -> &'static str {
        "Deepgram"
    }

    fn service_key(&self) -> &'static str {
        SERVICE_KEY
    }

    fn url(&self) -> String {
        let mut url = match reqwest::Url::parse(&self.params.base_url) {
            Ok(url) => url,
            Err(_) => return self.params.base_url.clone(),
        };
        {
            let utterance_end = self
                .params
                .endpointing_ms
                .saturating_add(200)
                .max(MIN_UTTERANCE_END_MS);
            let mut query = url.query_pairs_mut();
            query.append_pair("model", &self.params.model);
            query.append_pair("encoding", "linear16");
            query.append_pair("sample_rate", &VOICE_SAMPLE_RATE.to_string());
            query.append_pair("channels", "1");
            query.append_pair("interim_results", "true");
            query.append_pair("smart_format", "true");
            query.append_pair("punctuate", "true");
            query.append_pair("vad_events", "true");
            query.append_pair("endpointing", &self.params.endpointing_ms.to_string());
            query.append_pair("utterance_end_ms", &utterance_end.to_string());
            if let Some(language) = self.params.language.as_deref() {
                query.append_pair("language", language);
            }
        }
        url.to_string()
    }

    fn headers(&self) -> Vec<(String, String)> {
        vec![
            (
                "Authorization".to_string(),
                format!("Token {}", self.params.api_key),
            ),
            ("user-agent".to_string(), "SenWeaverCoding".to_string()),
        ]
    }

    fn ready_on_connect(&self) -> bool {
        true
    }

    fn start_frames(&mut self) -> Vec<Message> {
        Vec::new()
    }

    fn audio_frame(&mut self, pcm: &[u8]) -> Option<Message> {
        Some(Message::Binary(pcm.to_vec().into()))
    }

    fn finish_frames(&mut self) -> Vec<Message> {
        self.finishing = true;
        vec![Self::control_frame("CloseStream")]
    }

    fn keepalive(&self) -> Option<(Duration, Message)> {
        Some((KEEPALIVE_PERIOD, Self::control_frame("KeepAlive")))
    }

    fn parse(&mut self, text: &str) -> Vec<ProtocolEvent> {
        let Ok(value) = serde_json::from_str::<serde_json::Value>(text) else {
            return Vec::new();
        };
        match value["type"].as_str().unwrap_or("") {
            "Results" => {
                let transcript = value["channel"]["alternatives"][0]["transcript"]
                    .as_str()
                    .unwrap_or("")
                    .trim()
                    .to_string();
                let is_final = value["is_final"].as_bool().unwrap_or(false);
                let speech_final = value["speech_final"].as_bool().unwrap_or(false);
                let start_ms = value["start"].as_f64().map(|s| (s * 1000.0).round() as u64);
                let duration_ms = value["duration"]
                    .as_f64()
                    .map(|d| (d * 1000.0).round() as u64);
                let end_ms = match (start_ms, duration_ms) {
                    (Some(start), Some(duration)) => Some(start + duration),
                    _ => None,
                };
                if is_final {
                    if !transcript.is_empty() {
                        self.finalized.push(transcript);
                    }
                    if speech_final || (self.finishing && !self.finalized.is_empty()) {
                        let sentence = self.joined("");
                        self.finalized.clear();
                        if sentence.is_empty() {
                            return Vec::new();
                        }
                        return vec![ProtocolEvent::Final {
                            text: sentence,
                            begin_ms: None,
                            end_ms,
                        }];
                    }
                    let partial = self.joined("");
                    if partial.is_empty() {
                        return Vec::new();
                    }
                    return vec![ProtocolEvent::Partial {
                        text: partial,
                        begin_ms: start_ms,
                    }];
                }
                let partial = self.joined(&transcript);
                if partial.is_empty() {
                    return Vec::new();
                }
                vec![ProtocolEvent::Partial {
                    text: partial,
                    begin_ms: start_ms,
                }]
            }
            "UtteranceEnd" => {
                if self.finalized.is_empty() {
                    return Vec::new();
                }
                let sentence = self.joined("");
                self.finalized.clear();
                vec![ProtocolEvent::Final {
                    text: sentence,
                    begin_ms: None,
                    end_ms: value["last_word_end"]
                        .as_f64()
                        .map(|s| (s * 1000.0).round() as u64),
                }]
            }
            "Metadata" => {
                if self.finishing {
                    let mut events = Vec::new();
                    if !self.finalized.is_empty() {
                        let sentence = self.joined("");
                        self.finalized.clear();
                        events.push(ProtocolEvent::Final {
                            text: sentence,
                            begin_ms: None,
                            end_ms: None,
                        });
                    }
                    events.push(ProtocolEvent::Finished);
                    return events;
                }
                Vec::new()
            }
            "Error" => {
                let message = value["description"]
                    .as_str()
                    .or_else(|| value["message"].as_str())
                    .unwrap_or("Deepgram reported an error")
                    .to_string();
                let code = match value["code"].as_str().unwrap_or("") {
                    "INVALID_AUTH" | "UNAUTHORIZED" => "InvalidApiKey",
                    "TOO_MANY_REQUESTS" | "RATE_LIMITED" => "Throttling",
                    other if !other.is_empty() => other,
                    _ => "SessionFailed",
                };
                vec![ProtocolEvent::Failed {
                    code: code.to_string(),
                    message,
                }]
            }
            _ => Vec::new(),
        }
    }
}
