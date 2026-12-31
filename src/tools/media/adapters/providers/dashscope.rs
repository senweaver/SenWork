// SPDX-License-Identifier: MIT
// Copyright (c) 2025-2026 SenWeaver
// Licensed under the MIT License.

use std::time::Duration;

use anyhow::anyhow;
use serde_json::{json, Value};

use super::super::MediaJob;
use crate::tools::media::registry;
use crate::tools::media::tasks::{download_bytes, first_string, poll_until};

fn native_root(base_url: &str) -> String {
    format!("{}/api/v1", super::api_root(base_url))
}

pub fn image_size(model: &str, aspect: &str) -> (u32, u32) {
    if model.to_ascii_lowercase().starts_with("qwen-image") {
        return match aspect {
            "16:9" => (1664, 928),
            "9:16" => (928, 1664),
            "4:3" => (1472, 1140),
            "3:4" => (1140, 1472),
            _ => (1328, 1328),
        };
    }
    registry::standard_image_pixels(aspect)
}

fn video_size(model: &str, aspect: &str) -> &'static str {
    let lower = model.to_ascii_lowercase();
    if lower.contains("turbo") || lower.starts_with("wanx2.1") {
        return match aspect {
            "9:16" => "720*1280",
            "1:1" => "960*960",
            "4:3" => "1088*832",
            "3:4" => "832*1088",
            _ => "1280*720",
        };
    }
    match aspect {
        "9:16" => "1080*1920",
        "1:1" => "1440*1440",
        "4:3" => "1632*1248",
        "3:4" => "1248*1632",
        _ => "1920*1080",
    }
}

async fn submit(job: &MediaJob, url: &str, key: &str, body: Value) -> anyhow::Result<String> {
    let request = job
        .client
        .post(url)
        .header("Authorization", format!("Bearer {key}"))
        .header("X-DashScope-Async", "enable")
        .header("Content-Type", "application/json")
        .json(&body);
    let value = super::send_json(request, "DashScope submit").await?;
    first_string(&value, &["/output/task_id"])
        .map(str::to_string)
        .ok_or_else(|| anyhow!("DashScope did not return a task id: {value}"))
}

async fn wait_task(job: &MediaJob, root: &str, key: &str, task_id: &str) -> anyhow::Result<Value> {
    poll_until(
        &job.client,
        &format!("{root}/tasks/{task_id}"),
        Some(("Authorization", format!("Bearer {key}"))),
        Duration::from_secs(5),
        Duration::from_secs(900),
        |body| match body.pointer("/output/task_status").and_then(Value::as_str) {
            Some("SUCCEEDED") => Some(Ok(body.clone())),
            Some("FAILED") | Some("CANCELED") | Some("UNKNOWN") => {
                let message = first_string(body, &["/output/message", "/output/code", "/message"])
                    .unwrap_or("unknown error");
                Some(Err(anyhow!("DashScope task failed: {message}")))
            }
            _ => None,
        },
    )
    .await
}

pub async fn image(job: &MediaJob) -> anyhow::Result<Vec<u8>> {
    if job.source_image.is_some() {
        return Err(anyhow!(
            "DashScope text-to-image models cannot edit an existing image; choose an editing model such as doubao-seededit-3-0-i2i-250628, gpt-image-1 or kling-v2"
        ));
    }
    let key = job.require_key()?;
    let root = native_root(&job.provider.base_url);
    let (w, h) = image_size(&job.model, &job.aspect);
    let body = json!({
        "model": job.model,
        "input": { "prompt": job.prompt },
        "parameters": {
            "size": format!("{w}*{h}"),
            "n": 1,
            "prompt_extend": true,
            "watermark": false,
        }
    });
    let task_id = submit(
        job,
        &format!("{root}/services/aigc/text2image/image-synthesis"),
        key,
        body,
    )
    .await?;
    let result = wait_task(job, &root, key, &task_id).await?;
    let url = first_string(&result, &["/output/results/0/url"])
        .ok_or_else(|| anyhow!("DashScope returned no image url: {result}"))?;
    download_bytes(&job.client, url).await
}

pub async fn video(job: &MediaJob) -> anyhow::Result<Vec<u8>> {
    let key = job.require_key()?;
    let root = native_root(&job.provider.base_url);
    let image_mode = job.source_image.is_some();
    let mut model = job.model.clone();
    if image_mode && model.contains("t2v") {
        model = model.replace("t2v", "i2v");
    }
    if !image_mode && model.contains("i2v") {
        return Err(anyhow!(
            "model `{}` animates an image; pass `source_image` or choose a text-to-video model such as wan2.2-t2v-plus",
            job.model
        ));
    }
    let mut input = json!({ "prompt": job.prompt });
    let turbo = model.contains("turbo") || model.starts_with("wanx2.1");
    let duration = super::clamp_seconds(job.seconds, &[5]);
    let parameters = if let Some(source) = job.source_image.as_deref() {
        input["img_url"] = json!(super::data_uri(source).await?);
        json!({
            "resolution": if turbo { "720P" } else { "1080P" },
            "duration": duration,
            "prompt_extend": true,
        })
    } else {
        json!({
            "size": video_size(&model, &job.aspect),
            "duration": duration,
            "prompt_extend": true,
        })
    };
    let body = json!({ "model": model, "input": input, "parameters": parameters });
    let task_id = submit(
        job,
        &format!("{root}/services/aigc/video-generation/video-synthesis"),
        key,
        body,
    )
    .await?;
    let result = wait_task(job, &root, key, &task_id).await?;
    let url = first_string(&result, &["/output/video_url", "/output/results/0/url"])
        .ok_or_else(|| anyhow!("DashScope returned no video url: {result}"))?;
    download_bytes(&job.client, url).await
}
