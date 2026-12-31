// SPDX-License-Identifier: MIT
// Copyright (c) 2025-2026 SenWeaver
// Licensed under the MIT License.

use std::time::Duration;

use anyhow::anyhow;
use base64::Engine as _;
use hmac::{Hmac, Mac};
use serde_json::{json, Value};
use sha2::Sha256;

use super::super::MediaJob;
use crate::tools::media::tasks::{download_bytes, first_string, poll_until};

const TOKEN_LIFETIME_SECS: i64 = 3600;

fn b64url(bytes: &[u8]) -> String {
    base64::engine::general_purpose::URL_SAFE_NO_PAD.encode(bytes)
}

pub fn signed_token(access_key: &str, secret_key: &str) -> anyhow::Result<String> {
    let now = chrono::Utc::now().timestamp();
    let header = b64url(br#"{"alg":"HS256","typ":"JWT"}"#);
    let payload = b64url(
        json!({
            "iss": access_key.trim(),
            "exp": now + TOKEN_LIFETIME_SECS,
            "nbf": now - 5,
        })
        .to_string()
        .as_bytes(),
    );
    let signing_input = format!("{header}.{payload}");
    let mut mac = Hmac::<Sha256>::new_from_slice(secret_key.trim().as_bytes())
        .map_err(|e| anyhow!("invalid Kling secret key: {e}"))?;
    mac.update(signing_input.as_bytes());
    let signature = b64url(&mac.finalize().into_bytes());
    Ok(format!("{signing_input}.{signature}"))
}

fn bearer(job: &MediaJob) -> anyhow::Result<String> {
    let key = job.require_key()?;
    match key.split_once(':') {
        Some((access, secret)) if !access.trim().is_empty() && !secret.trim().is_empty() => {
            signed_token(access, secret)
        }
        _ => Ok(key.trim().to_string()),
    }
}

fn checked(value: Value, label: &str) -> anyhow::Result<Value> {
    match value.get("code").and_then(Value::as_i64) {
        Some(0) | None => Ok(value),
        Some(code) => Err(anyhow!(
            "{label} rejected (code {code}): {}",
            first_string(&value, &["/message"]).unwrap_or("unknown error")
        )),
    }
}

async fn run_task(
    job: &MediaJob,
    submit_path: &str,
    body: Value,
    result_pointer: &str,
) -> anyhow::Result<Vec<u8>> {
    let token = bearer(job)?;
    let root = super::api_root(&job.provider.base_url);
    let request = job
        .client
        .post(format!("{root}{submit_path}"))
        .header("Authorization", format!("Bearer {token}"))
        .header("Content-Type", "application/json")
        .json(&body);
    let submitted = checked(super::send_json(request, "Kling submit").await?, "Kling submit")?;
    let task_id = first_string(&submitted, &["/data/task_id"])
        .ok_or_else(|| anyhow!("Kling did not return a task id: {submitted}"))?
        .to_string();
    let result = poll_until(
        &job.client,
        &format!("{root}{submit_path}/{task_id}"),
        Some(("Authorization", format!("Bearer {token}"))),
        Duration::from_secs(5),
        Duration::from_secs(900),
        |body| {
            if let Some(code) = body.get("code").and_then(Value::as_i64).filter(|c| *c != 0) {
                return Some(Err(anyhow!(
                    "Kling task query failed (code {code}): {}",
                    first_string(body, &["/message"]).unwrap_or("unknown error")
                )));
            }
            match body.pointer("/data/task_status").and_then(Value::as_str) {
                Some("succeed") => Some(Ok(body.clone())),
                Some("failed") => Some(Err(anyhow!(
                    "Kling task failed: {}",
                    first_string(body, &["/data/task_status_msg"]).unwrap_or("unknown error")
                ))),
                _ => None,
            }
        },
    )
    .await?;
    let url = first_string(&result, &[result_pointer])
        .ok_or_else(|| anyhow!("Kling returned no media url: {result}"))?;
    download_bytes(&job.client, url).await
}

pub async fn image(job: &MediaJob) -> anyhow::Result<Vec<u8>> {
    let mut body = json!({
        "model_name": job.model,
        "prompt": job.prompt,
        "aspect_ratio": job.aspect,
        "n": 1,
    });
    if let Some(source) = job.source_image.as_deref() {
        body["image"] = json!(super::raw_base64(source).await?);
    }
    run_task(job, "/v1/images/generations", body, "/data/task_result/images/0/url").await
}

pub async fn video(job: &MediaJob) -> anyhow::Result<Vec<u8>> {
    let duration = super::clamp_seconds(job.seconds, &[5, 10]).to_string();
    let mode = if job.model.contains("master") { "pro" } else { "std" };
    match job.source_image.as_deref() {
        Some(source) => {
            let body = json!({
                "model_name": job.model,
                "prompt": job.prompt,
                "image": super::raw_base64(source).await?,
                "duration": duration,
                "mode": mode,
            });
            run_task(job, "/v1/videos/image2video", body, "/data/task_result/videos/0/url").await
        }
        None => {
            let body = json!({
                "model_name": job.model,
                "prompt": job.prompt,
                "aspect_ratio": job.aspect,
                "duration": duration,
                "mode": mode,
            });
            run_task(job, "/v1/videos/text2video", body, "/data/task_result/videos/0/url").await
        }
    }
}
