// SPDX-License-Identifier: MIT
// Copyright (c) 2025-2026 SenWeaver
// Licensed under the MIT License.

use std::time::Duration;

use anyhow::anyhow;
use serde_json::{json, Value};

use super::super::MediaJob;
use crate::tools::media::tasks::{download_bytes, first_string, poll_until};

pub fn image_size(aspect: &str) -> (u32, u32) {
    match aspect {
        "16:9" => (1344, 768),
        "9:16" => (768, 1344),
        "4:3" => (1152, 864),
        "3:4" => (864, 1152),
        _ => (1024, 1024),
    }
}

fn video_size(aspect: &str) -> &'static str {
    match aspect {
        "9:16" => "1080x1920",
        "1:1" => "1024x1024",
        "4:3" => "1440x1080",
        "3:4" => "1080x1440",
        _ => "1920x1080",
    }
}

fn base(job: &MediaJob) -> String {
    job.provider.base_url.trim_end_matches('/').to_string()
}

pub async fn image(job: &MediaJob) -> anyhow::Result<Vec<u8>> {
    if job.source_image.is_some() {
        return Err(anyhow!(
            "CogView models cannot edit an existing image; choose an editing model such as doubao-seededit-3-0-i2i-250628 or gpt-image-1"
        ));
    }
    let key = job.require_key()?;
    let (w, h) = image_size(&job.aspect);
    let request = job
        .client
        .post(format!("{}/images/generations", base(job)))
        .header("Authorization", format!("Bearer {key}"))
        .header("Content-Type", "application/json")
        .json(&json!({ "model": job.model, "prompt": job.prompt, "size": format!("{w}x{h}") }));
    let value = super::send_json(request, "Zhipu image").await?;
    let url = first_string(&value, &["/data/0/url"])
        .ok_or_else(|| anyhow!("Zhipu returned no image url: {value}"))?;
    download_bytes(&job.client, url).await
}

pub async fn video(job: &MediaJob) -> anyhow::Result<Vec<u8>> {
    let key = job.require_key()?;
    let mut body = json!({
        "model": job.model,
        "prompt": job.prompt,
        "with_audio": false,
    });
    if !job.model.contains("flash") {
        body["size"] = json!(video_size(&job.aspect));
        body["duration"] = json!(super::clamp_seconds(job.seconds, &[5, 10]));
        body["fps"] = json!(30);
        body["quality"] = json!("quality");
    }
    if let Some(source) = job.source_image.as_deref() {
        body["image_url"] = json!(super::data_uri(source).await?);
    }
    let request = job
        .client
        .post(format!("{}/videos/generations", base(job)))
        .header("Authorization", format!("Bearer {key}"))
        .header("Content-Type", "application/json")
        .json(&body);
    let submitted = super::send_json(request, "Zhipu video submit").await?;
    let task_id = first_string(&submitted, &["/id"])
        .ok_or_else(|| anyhow!("Zhipu did not return a task id: {submitted}"))?
        .to_string();
    let result = poll_until(
        &job.client,
        &format!("{}/async-result/{task_id}", base(job)),
        Some(("Authorization", format!("Bearer {key}"))),
        Duration::from_secs(5),
        Duration::from_secs(900),
        |body| match body.get("task_status").and_then(Value::as_str) {
            Some("SUCCESS") => Some(Ok(body.clone())),
            Some("FAIL") => Some(Err(anyhow!("Zhipu video task failed: {body}"))),
            _ => None,
        },
    )
    .await?;
    let url = first_string(&result, &["/video_result/0/url"])
        .ok_or_else(|| anyhow!("Zhipu returned no video url: {result}"))?;
    download_bytes(&job.client, url).await
}
