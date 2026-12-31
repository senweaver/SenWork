// SPDX-License-Identifier: MIT
// Copyright (c) 2025-2026 SenWeaver
// Licensed under the MIT License.

use std::time::Duration;

use anyhow::anyhow;
use base64::Engine as _;
use serde_json::{json, Value};

use super::super::MediaJob;
use crate::tools::media::registry;
use crate::tools::media::tasks::{download_bytes, first_string, poll_until};

const EDIT_MODEL: &str = "doubao-seededit-3-0-i2i-250628";

pub fn image_size(model: &str, aspect: &str, resolution: Option<&str>) -> (u32, u32) {
    let lower = model.to_ascii_lowercase();
    if lower.contains("seedream-4") {
        if resolution == Some("4k") {
            return match aspect {
                "16:9" => (4096, 2304),
                "9:16" => (2304, 4096),
                "4:3" => (4096, 3072),
                "3:4" => (3072, 4096),
                _ => (4096, 4096),
            };
        }
        return match aspect {
            "16:9" => (2560, 1440),
            "9:16" => (1440, 2560),
            "4:3" => (2304, 1728),
            "3:4" => (1728, 2304),
            _ => (2048, 2048),
        };
    }
    registry::standard_image_pixels(aspect)
}

fn base(job: &MediaJob) -> String {
    job.provider.base_url.trim_end_matches('/').to_string()
}

pub async fn image(job: &MediaJob) -> anyhow::Result<Vec<u8>> {
    let key = job.require_key()?;
    let editing = job.source_image.is_some();
    let model = if editing && job.model.contains("seedream-3") {
        EDIT_MODEL.to_string()
    } else {
        job.model.clone()
    };
    let size = if model.contains("seededit") {
        "adaptive".to_string()
    } else {
        let (w, h) = image_size(&model, &job.aspect, job.resolution.as_deref());
        format!("{w}x{h}")
    };
    let mut body = json!({
        "model": model,
        "prompt": job.prompt,
        "size": size,
        "response_format": "url",
        "watermark": false,
    });
    if let Some(source) = job.source_image.as_deref() {
        body["image"] = json!(super::data_uri(source).await?);
    }
    let request = job
        .client
        .post(format!("{}/images/generations", base(job)))
        .header("Authorization", format!("Bearer {key}"))
        .header("Content-Type", "application/json")
        .json(&body);
    let value = super::send_json(request, "Volcengine Ark image").await?;
    if let Some(b64) = first_string(&value, &["/data/0/b64_json"]) {
        return base64::engine::general_purpose::STANDARD
            .decode(b64)
            .map_err(|e| anyhow!("cannot decode Ark image: {e}"));
    }
    let url = first_string(&value, &["/data/0/url"])
        .ok_or_else(|| anyhow!("Ark returned no image: {value}"))?;
    download_bytes(&job.client, url).await
}

pub async fn video(job: &MediaJob) -> anyhow::Result<Vec<u8>> {
    let key = job.require_key()?;
    let image_mode = job.source_image.is_some();
    let mut model = job.model.clone();
    if image_mode && model.contains("lite-t2v") {
        model = model.replace("lite-t2v", "lite-i2v");
    }
    if !image_mode && model.contains("i2v") {
        return Err(anyhow!(
            "model `{}` animates an image; pass `source_image` or choose doubao-seedance-1-0-pro-250528",
            job.model
        ));
    }
    let duration = super::clamp_seconds(job.seconds, &[5, 10]);
    let resolution = if model.contains("lite") { "720p" } else { "1080p" };
    let ratio = if image_mode { "adaptive" } else { job.aspect.as_str() };
    let mut content = vec![json!({
        "type": "text",
        "text": format!(
            "{} --ratio {ratio} --duration {duration} --resolution {resolution} --watermark false",
            job.prompt.trim()
        ),
    })];
    if let Some(source) = job.source_image.as_deref() {
        content.push(json!({
            "type": "image_url",
            "image_url": { "url": super::data_uri(source).await? },
        }));
    }
    let request = job
        .client
        .post(format!("{}/contents/generations/tasks", base(job)))
        .header("Authorization", format!("Bearer {key}"))
        .header("Content-Type", "application/json")
        .json(&json!({ "model": model, "content": content }));
    let submitted = super::send_json(request, "Volcengine Ark video submit").await?;
    let task_id = first_string(&submitted, &["/id"])
        .ok_or_else(|| anyhow!("Ark did not return a task id: {submitted}"))?
        .to_string();
    let result = poll_until(
        &job.client,
        &format!("{}/contents/generations/tasks/{task_id}", base(job)),
        Some(("Authorization", format!("Bearer {key}"))),
        Duration::from_secs(5),
        Duration::from_secs(900),
        |body| match body.get("status").and_then(Value::as_str) {
            Some("succeeded") => Some(Ok(body.clone())),
            Some("failed") | Some("cancelled") | Some("expired") => {
                let message = first_string(body, &["/error/message", "/error/code"])
                    .unwrap_or("unknown error");
                Some(Err(anyhow!("Ark video task failed: {message}")))
            }
            _ => None,
        },
    )
    .await?;
    let url = first_string(&result, &["/content/video_url"])
        .ok_or_else(|| anyhow!("Ark returned no video url: {result}"))?;
    download_bytes(&job.client, url).await
}
