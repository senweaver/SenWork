// SPDX-License-Identifier: MIT
// Copyright (c) 2025-2026 SenWeaver
// Licensed under the MIT License.

use std::time::Duration;

use anyhow::anyhow;
use base64::Engine as _;
use serde_json::{json, Value};

use super::super::MediaJob;
use crate::tools::media::tasks::{download_bytes, first_string, poll_until};

fn base(job: &MediaJob) -> String {
    job.provider.base_url.trim_end_matches('/').to_string()
}

fn checked(value: Value, label: &str) -> anyhow::Result<Value> {
    match value.pointer("/base_resp/status_code").and_then(Value::as_i64) {
        Some(0) | None => Ok(value),
        Some(code) => Err(anyhow!(
            "{label} rejected (code {code}): {}",
            first_string(&value, &["/base_resp/status_msg"]).unwrap_or("unknown error")
        )),
    }
}

pub async fn image(job: &MediaJob) -> anyhow::Result<Vec<u8>> {
    let key = job.require_key()?;
    let mut body = json!({
        "model": job.model,
        "prompt": job.prompt,
        "aspect_ratio": job.aspect,
        "response_format": "base64",
        "n": 1,
        "prompt_optimizer": true,
    });
    if let Some(source) = job.source_image.as_deref() {
        body["subject_reference"] = json!([{
            "type": "character",
            "image_file": super::data_uri(source).await?,
        }]);
    }
    let request = job
        .client
        .post(format!("{}/image_generation", base(job)))
        .header("Authorization", format!("Bearer {key}"))
        .header("Content-Type", "application/json")
        .json(&body);
    let value = checked(super::send_json(request, "MiniMax image").await?, "MiniMax image")?;
    if let Some(b64) = first_string(&value, &["/data/image_base64/0"]) {
        return base64::engine::general_purpose::STANDARD
            .decode(b64)
            .map_err(|e| anyhow!("cannot decode MiniMax image: {e}"));
    }
    let url = first_string(&value, &["/data/image_urls/0"])
        .ok_or_else(|| anyhow!("MiniMax returned no image: {value}"))?;
    download_bytes(&job.client, url).await
}

pub async fn video(job: &MediaJob) -> anyhow::Result<Vec<u8>> {
    let key = job.require_key()?;
    let image_mode = job.source_image.is_some();
    let mut model = job.model.clone();
    if image_mode && model.starts_with("T2V-01") {
        model = model.replacen("T2V", "I2V", 1);
    }
    if !image_mode && model.starts_with("I2V-01") {
        return Err(anyhow!(
            "model `{}` animates an image; pass `source_image` or choose MiniMax-Hailuo-02",
            job.model
        ));
    }
    let mut body = json!({ "model": model, "prompt": job.prompt, "prompt_optimizer": true });
    if model.contains("Hailuo-02") {
        let duration = super::clamp_seconds(job.seconds, &[6, 10]);
        body["duration"] = json!(duration);
        body["resolution"] = json!(if duration == 10 { "768P" } else { "1080P" });
    }
    if let Some(source) = job.source_image.as_deref() {
        body["first_frame_image"] = json!(super::data_uri(source).await?);
    }
    let request = job
        .client
        .post(format!("{}/video_generation", base(job)))
        .header("Authorization", format!("Bearer {key}"))
        .header("Content-Type", "application/json")
        .json(&body);
    let submitted = checked(
        super::send_json(request, "MiniMax video submit").await?,
        "MiniMax video submit",
    )?;
    let task_id = first_string(&submitted, &["/task_id"])
        .ok_or_else(|| anyhow!("MiniMax did not return a task id: {submitted}"))?
        .to_string();
    let result = poll_until(
        &job.client,
        &format!("{}/query/video_generation?task_id={task_id}", base(job)),
        Some(("Authorization", format!("Bearer {key}"))),
        Duration::from_secs(6),
        Duration::from_secs(900),
        |body| match body.get("status").and_then(Value::as_str) {
            Some("Success") => Some(Ok(body.clone())),
            Some("Fail") => Some(Err(anyhow!(
                "MiniMax video task failed: {}",
                first_string(body, &["/base_resp/status_msg"]).unwrap_or("unknown error")
            ))),
            _ => None,
        },
    )
    .await?;
    let file_id = result
        .get("file_id")
        .map(|v| match v {
            Value::String(s) => s.clone(),
            other => other.to_string(),
        })
        .filter(|id| !id.is_empty() && id != "null")
        .ok_or_else(|| anyhow!("MiniMax returned no file id: {result}"))?;
    let request = job
        .client
        .get(format!("{}/files/retrieve?file_id={file_id}", base(job)))
        .header("Authorization", format!("Bearer {key}"));
    let file = checked(super::send_json(request, "MiniMax file").await?, "MiniMax file")?;
    let url = first_string(&file, &["/file/download_url"])
        .ok_or_else(|| anyhow!("MiniMax returned no download url: {file}"))?;
    download_bytes(&job.client, url).await
}

pub async fn speech(job: &MediaJob) -> anyhow::Result<Vec<u8>> {
    let key = job.require_key()?;
    let voice = job
        .voice
        .clone()
        .filter(|v| !v.trim().is_empty())
        .unwrap_or_else(|| "female-shaonv".to_string());
    let body = json!({
        "model": job.model,
        "text": job.prompt,
        "stream": false,
        "voice_setting": { "voice_id": voice, "speed": 1.0, "vol": 1.0, "pitch": 0 },
        "audio_setting": { "sample_rate": 32000, "bitrate": 128_000, "format": "mp3", "channel": 1 },
    });
    let request = job
        .client
        .post(format!("{}/t2a_v2", base(job)))
        .header("Authorization", format!("Bearer {key}"))
        .header("Content-Type", "application/json")
        .json(&body);
    let value = checked(super::send_json(request, "MiniMax speech").await?, "MiniMax speech")?;
    let audio_hex = first_string(&value, &["/data/audio"])
        .ok_or_else(|| anyhow!("MiniMax returned no audio: {value}"))?;
    hex::decode(audio_hex).map_err(|e| anyhow!("cannot decode MiniMax audio: {e}"))
}
