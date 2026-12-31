// SPDX-License-Identifier: MIT
// Copyright (c) 2025-2026 SenWeaver
// Licensed under the MIT License.

use std::time::Duration;

use anyhow::{anyhow, Result};
use tokio_tungstenite::tungstenite::Message;

use super::streaming::{ProtocolEvent, StreamingProtocol};
use super::{SessionOptions, VoiceError, VOICE_SAMPLE_RATE};
use crate::config::TranscriptionConfig;

const SERVICE_KEY: &str = "transcription.assemblyai";
const MIN_TURN_SILENCE_MS: u32 = 160;
const MAX_TURN_SILENCE_FLOOR_MS: u32 = 1280;

#[derive(Debug, Clone)]
pub struct Params {
    pub api_key: String,
    pub base_url: String,
    pub language: Option<String>,
    pub turn_silence_ms: u32,
}

impl Params {
    pub fn from_config(transcription: &TranscriptionConfig, options: &SessionOptions) -> Result<Self> {
        let assemblyai = transcription.assemblyai.clone().unwrap_or_default();
        let api_key = assemblyai
            .api_key
            .as_deref()
            .map(str::trim)
            .filter(|k| !k.is_empty())
            .map(ToOwned::to_owned)
            .ok_or_else(|| {
                anyhow!(VoiceError::new(
                    "NotConfigured",
                    "AssemblyAI API key is not configured; set it in the voice settings",
                ))
            })?;
        Ok(Self {
            api_key,
            base_url: crate::config::schema::ASSEMBLYAI_STT_DEFAULT_REALTIME_URL.to_string(),
            language: options.language.clone(),
            turn_silence_ms: options.sentence_silence_ms,
        })
    }
}

pub struct Protocol {
    params: Params,
    last_turn: Option<(u64, String)>,
}

impl Protocol {
    pub fn new(params: Params) -> Self {
        Self {
            params,
            last_turn: None,
        }
    }

    fn take_pending_final(&mut self) -> Option<ProtocolEvent> {
        self.last_turn.take().map(|(_, text)| ProtocolEvent::Final {
            text,
            begin_ms: None,
            end_ms: None,
        })
    }
}

impl StreamingProtocol for Protocol {
    fn display_name(&self) -> &'static str {
        "AssemblyAI"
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
            let silence = self.params.turn_silence_ms.max(MIN_TURN_SILENCE_MS);
            let max_turn_silence = silence.saturating_mul(2).max(MAX_TURN_SILENCE_FLOOR_MS);
            let mut query = url.query_pairs_mut();
            query.append_pair("sample_rate", &VOICE_SAMPLE_RATE.to_string());
            query.append_pair("encoding", "pcm_s16le");
            query.append_pair("format_turns", "true");
            query.append_pair("min_end_of_turn_silence_when_confident", &silence.to_string());
            query.append_pair("max_turn_silence", &max_turn_silence.to_string());
            let english_only = self
                .params
                .language
                .as_deref()
                .is_some_and(|language| language.eq_ignore_ascii_case("en"));
            if !english_only {
                query.append_pair("speech_model", "universal-streaming-multilingual");
            }
        }
        url.to_string()
    }

    fn headers(&self) -> Vec<(String, String)> {
        vec![
            ("Authorization".to_string(), self.params.api_key.clone()),
            ("user-agent".to_string(), "SenWeaverCoding".to_string()),
        ]
    }

    fn ready_on_connect(&self) -> bool {
        false
    }

    fn start_frames(&mut self) -> Vec<Message> {
        Vec::new()
    }

    fn audio_frame(&mut self, pcm: &[u8]) -> Option<Message> {
        Some(Message::Binary(pcm.to_vec().into()))
    }

    fn finish_frames(&mut self) -> Vec<Message> {
        vec![Message::Text(
            serde_json::json!({ "type": "Terminate" }).to_string().into(),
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
            "Begin" => vec![ProtocolEvent::Ready],
            "Turn" => {
                let transcript = value["transcript"].as_str().unwrap_or("").trim().to_string();
                let end_of_turn = value["end_of_turn"].as_bool().unwrap_or(false);
                let formatted = value["turn_is_formatted"].as_bool().unwrap_or(false);
                let turn_order = value["turn_order"].as_u64().unwrap_or(0);
                let mut events = Vec::new();
                if self
                    .last_turn
                    .as_ref()
                    .is_some_and(|(pending_order, _)| *pending_order != turn_order)
                {
                    events.extend(self.take_pending_final());
                }
                if transcript.is_empty() {
                    return events;
                }
                if end_of_turn && formatted {
                    self.last_turn = None;
                    events.push(ProtocolEvent::Final {
                        text: transcript,
                        begin_ms: None,
                        end_ms: None,
                    });
                    return events;
                }
                if end_of_turn {
                    self.last_turn = Some((turn_order, transcript.clone()));
                }
                events.push(ProtocolEvent::Partial {
                    text: transcript,
                    begin_ms: None,
                });
                events
            }
            "Termination" => {
                let mut events = Vec::new();
                events.extend(self.take_pending_final());
                events.push(ProtocolEvent::Finished);
                events
            }
            "Error" => {
                let message = value["error"]
                    .as_str()
                    .or_else(|| value["message"].as_str())
                    .unwrap_or("AssemblyAI reported an error")
                    .to_string();
                let lowered = message.to_ascii_lowercase();
                let code = if lowered.contains("unauthorized") || lowered.contains("api key") {
                    "InvalidApiKey"
                } else if lowered.contains("rate limit") || lowered.contains("too many") {
                    "Throttling"
                } else {
                    "SessionFailed"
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
