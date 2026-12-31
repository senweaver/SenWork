// SPDX-License-Identifier: MIT
// Copyright (c) 2025-2026 SenWeaver
// Licensed under the MIT License.

use std::time::Duration;

use anyhow::{anyhow, Result};
use tokio_tungstenite::tungstenite::Message;

use super::streaming::{ProtocolEvent, StreamingProtocol};
use super::{SessionOptions, VoiceError, VOICE_SAMPLE_RATE};
use crate::config::TranscriptionConfig;

const SERVICE_KEY: &str = "transcription.aliyun";

#[derive(Debug, Clone)]
pub struct Params {
    pub api_key: String,
    pub api_url: String,
    pub workspace_id: Option<String>,
    pub model: String,
    pub sample_rate: u32,
    pub language_hints: Vec<String>,
    pub vocabulary_id: Option<String>,
    pub max_sentence_silence_ms: u32,
    pub disfluency_removal: bool,
    pub heartbeat: bool,
}

impl Params {
    pub fn from_config(transcription: &TranscriptionConfig, options: &SessionOptions) -> Result<Self> {
        let api_key =
            crate::channels::pipeline::transcription::resolve_aliyun_api_key(transcription)
                .ok_or_else(|| {
                    anyhow!(VoiceError::new(
                        "NotConfigured",
                        "Aliyun DashScope API key is not configured; set it in the voice settings or DASHSCOPE_API_KEY",
                    ))
                })?;
        let aliyun = transcription.aliyun.clone().unwrap_or_default();
        let hints = if options.language_hints.is_empty() {
            aliyun.normalized_language_hints()
        } else {
            options.language_hints.clone()
        };
        Ok(Self {
            api_key,
            api_url: aliyun.api_url.trim().to_string(),
            workspace_id: aliyun
                .workspace_id
                .as_deref()
                .map(str::trim)
                .filter(|v| !v.is_empty())
                .map(ToOwned::to_owned),
            model: aliyun.realtime_model.trim().to_string(),
            sample_rate: VOICE_SAMPLE_RATE,
            language_hints: hints,
            vocabulary_id: aliyun
                .vocabulary_id
                .as_deref()
                .map(str::trim)
                .filter(|v| !v.is_empty())
                .map(ToOwned::to_owned),
            max_sentence_silence_ms: options.sentence_silence_ms,
            disfluency_removal: aliyun.disfluency_removal,
            heartbeat: options.continuous,
        })
    }
}

pub struct Protocol {
    params: Params,
    task_id: String,
}

impl Protocol {
    pub fn new(params: Params) -> Self {
        Self {
            params,
            task_id: uuid::Uuid::new_v4().to_string(),
        }
    }

    fn run_task_frame(&self) -> String {
        let params = &self.params;
        let mut parameters = serde_json::json!({
            "format": "pcm",
            "sample_rate": params.sample_rate,
            "disfluency_removal_enabled": params.disfluency_removal,
            "semantic_punctuation_enabled": false,
            "max_sentence_silence": params.max_sentence_silence_ms,
            "punctuation_prediction_enabled": true,
            "inverse_text_normalization_enabled": true,
            "heartbeat": params.heartbeat,
        });
        if !params.language_hints.is_empty() {
            parameters["language_hints"] = serde_json::json!(params.language_hints);
        }
        if let Some(vocab) = params.vocabulary_id.as_deref() {
            parameters["vocabulary_id"] = serde_json::Value::String(vocab.to_string());
        }
        serde_json::json!({
            "header": { "action": "run-task", "task_id": self.task_id, "streaming": "duplex" },
            "payload": {
                "task_group": "audio",
                "task": "asr",
                "function": "recognition",
                "model": params.model,
                "parameters": parameters,
                "input": {}
            }
        })
        .to_string()
    }

    fn finish_task_frame(&self) -> String {
        serde_json::json!({
            "header": { "action": "finish-task", "task_id": self.task_id, "streaming": "duplex" },
            "payload": { "input": {} }
        })
        .to_string()
    }
}

impl StreamingProtocol for Protocol {
    fn display_name(&self) -> &'static str {
        "Aliyun DashScope"
    }

    fn service_key(&self) -> &'static str {
        SERVICE_KEY
    }

    fn url(&self) -> String {
        self.params.api_url.clone()
    }

    fn headers(&self) -> Vec<(String, String)> {
        let mut headers = vec![
            (
                "Authorization".to_string(),
                format!("bearer {}", self.params.api_key),
            ),
            ("user-agent".to_string(), "SenWeaverCoding".to_string()),
        ];
        if let Some(ws) = self.params.workspace_id.as_deref() {
            headers.push(("X-DashScope-WorkSpace".to_string(), ws.to_string()));
        }
        headers
    }

    fn ready_on_connect(&self) -> bool {
        false
    }

    fn start_frames(&mut self) -> Vec<Message> {
        vec![Message::Text(self.run_task_frame().into())]
    }

    fn audio_frame(&mut self, pcm: &[u8]) -> Option<Message> {
        Some(Message::Binary(pcm.to_vec().into()))
    }

    fn finish_frames(&mut self) -> Vec<Message> {
        vec![Message::Text(self.finish_task_frame().into())]
    }

    fn keepalive(&self) -> Option<(Duration, Message)> {
        None
    }

    fn parse(&mut self, text: &str) -> Vec<ProtocolEvent> {
        let Ok(value) = serde_json::from_str::<serde_json::Value>(text) else {
            return Vec::new();
        };
        match value["header"]["event"].as_str().unwrap_or("") {
            "task-started" => vec![ProtocolEvent::Ready],
            "task-finished" => vec![ProtocolEvent::Finished],
            "task-failed" => {
                let raw_code = value["header"]["error_code"]
                    .as_str()
                    .unwrap_or("TaskFailed");
                let code = match raw_code {
                    "InvalidApiKey" | "InvalidParameter.ApiKey" | "Unauthorized" => "InvalidApiKey",
                    "Throttling" | "Throttling.RateQuota" | "Throttling.AllocationQuota" => {
                        "Throttling"
                    }
                    other => other,
                };
                vec![ProtocolEvent::Failed {
                    code: code.to_string(),
                    message: value["header"]["error_message"]
                        .as_str()
                        .unwrap_or("speech recognition task failed")
                        .to_string(),
                }]
            }
            "result-generated" => {
                let sentence = &value["payload"]["output"]["sentence"];
                if sentence["heartbeat"].as_bool().unwrap_or(false) {
                    return Vec::new();
                }
                let text = sentence["text"].as_str().unwrap_or("").to_string();
                let is_final = sentence["sentence_end"].as_bool().unwrap_or(false);
                if text.trim().is_empty() && !is_final {
                    return Vec::new();
                }
                let begin_ms = sentence["begin_time"].as_u64();
                if is_final {
                    vec![ProtocolEvent::Final {
                        text,
                        begin_ms,
                        end_ms: sentence["end_time"].as_u64(),
                    }]
                } else {
                    vec![ProtocolEvent::Partial { text, begin_ms }]
                }
            }
            _ => Vec::new(),
        }
    }
}
