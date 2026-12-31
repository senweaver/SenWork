// SPDX-License-Identifier: MIT
// Copyright (c) 2025-2026 SenWeaver
// Licensed under the MIT License.

pub mod dashscope;
pub mod kling;
pub mod minimax;
pub mod volcengine;
pub mod zhipu;

use anyhow::{anyhow, Context};
use base64::Engine as _;
use serde_json::Value;

pub fn api_root(base_url: &str) -> String {
    match reqwest::Url::parse(base_url.trim()) {
        Ok(url) => {
            let mut root = format!("{}://{}", url.scheme(), url.host_str().unwrap_or_default());
            if let Some(port) = url.port() {
                root.push_str(&format!(":{port}"));
            }
            root
        }
        Err(_) => base_url.trim().trim_end_matches('/').to_string(),
    }
}

pub fn image_mime(bytes: &[u8]) -> &'static str {
    if bytes.starts_with(&[0xFF, 0xD8, 0xFF]) {
        "image/jpeg"
    } else if bytes.len() >= 12 && &bytes[8..12] == b"WEBP" {
        "image/webp"
    } else if bytes.starts_with(b"GIF8") {
        "image/gif"
    } else {
        "image/png"
    }
}

pub async fn read_image(path: &std::path::Path) -> anyhow::Result<Vec<u8>> {
    tokio::fs::read(path)
        .await
        .with_context(|| format!("cannot read reference image `{}`", path.display()))
}

pub async fn data_uri(path: &std::path::Path) -> anyhow::Result<String> {
    let bytes = read_image(path).await?;
    Ok(format!(
        "data:{};base64,{}",
        image_mime(&bytes),
        base64::engine::general_purpose::STANDARD.encode(&bytes)
    ))
}

pub async fn raw_base64(path: &std::path::Path) -> anyhow::Result<String> {
    let bytes = read_image(path).await?;
    Ok(base64::engine::general_purpose::STANDARD.encode(&bytes))
}

pub async fn send_json(
    request: reqwest::RequestBuilder,
    label: &str,
) -> anyhow::Result<Value> {
    let resp = request
        .send()
        .await
        .with_context(|| format!("{label} request failed"))?;
    let status = resp.status();
    let text = resp.text().await.unwrap_or_default();
    let value: Value = serde_json::from_str(&text).unwrap_or(Value::String(text.clone()));
    if !status.is_success() {
        return Err(anyhow!("{label} error ({status}): {value}"));
    }
    Ok(value)
}

pub fn clamp_seconds(requested: u32, allowed: &[u32]) -> u32 {
    let requested = requested.max(1);
    allowed
        .iter()
        .copied()
        .min_by_key(|candidate| candidate.abs_diff(requested))
        .unwrap_or(requested)
}
