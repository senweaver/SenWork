// SPDX-License-Identifier: MIT
// Copyright (c) 2025-2026 SenWeaver
// Licensed under the MIT License.

use crate::config::Config;

const MAX_DOCUMENT_CHARS: usize = 8_000;
const MAX_DOCUMENTS: usize = 8;
const SUPPORTED_IMAGE_MIMES: [&str; 4] = ["image/png", "image/jpeg", "image/webp", "image/gif"];

#[derive(Debug, Clone, Default)]
pub struct NormalizedAttachments {
    pub image_data_uris: Vec<String>,
    pub documents: Vec<String>,
}

impl NormalizedAttachments {
    pub fn is_empty(&self) -> bool {
        self.image_data_uris.is_empty() && self.documents.is_empty()
    }

    pub fn step_text(&self) -> String {
        self.documents
            .iter()
            .map(|d| d.trim())
            .filter(|d| !d.is_empty())
            .collect::<Vec<_>>()
            .join("\n")
    }
}

pub fn parse_attachments(
    value: Option<&serde_json::Value>,
    config: &Config,
) -> Result<NormalizedAttachments, (&'static str, String)> {
    let mut out = NormalizedAttachments::default();
    let Some(items) = value.and_then(|v| v.as_array()) else {
        return Ok(out);
    };
    let (max_images, max_image_size_mb) = config.multimodal.effective_limits();
    let max_image_bytes = max_image_size_mb.saturating_mul(1024 * 1024);

    for item in items {
        let name = item
            .get("name")
            .and_then(|v| v.as_str())
            .map(str::trim)
            .filter(|s| !s.is_empty())
            .unwrap_or("attachment")
            .to_string();
        let mime = item
            .get("mime")
            .and_then(|v| v.as_str())
            .map(str::trim)
            .map(str::to_ascii_lowercase)
            .unwrap_or_default();

        if SUPPORTED_IMAGE_MIMES.contains(&mime.as_str()) {
            let Some(data) = item
                .get("data_base64")
                .and_then(|v| v.as_str())
                .map(str::trim)
                .filter(|s| !s.is_empty())
            else {
                return Err((
                    "attachment_unsupported",
                    format!("image attachment '{name}' is missing data"),
                ));
            };
            let estimated_bytes = data.len().saturating_mul(3) / 4;
            if estimated_bytes > max_image_bytes {
                return Err((
                    "attachment_too_large",
                    format!("image attachment '{name}' exceeds the {max_image_size_mb}MB limit"),
                ));
            }
            if out.image_data_uris.len() >= max_images {
                return Err((
                    "attachment_too_large",
                    format!("too many image attachments (limit {max_images})"),
                ));
            }
            out.image_data_uris.push(format!("data:{mime};base64,{data}"));
            continue;
        }

        let text = item
            .get("text")
            .and_then(|v| v.as_str())
            .map(str::trim)
            .filter(|s| !s.is_empty());
        if let Some(text) = text {
            if out.documents.len() >= MAX_DOCUMENTS {
                return Err((
                    "attachment_too_large",
                    format!("too many document attachments (limit {MAX_DOCUMENTS})"),
                ));
            }
            out.documents
                .push(text.chars().take(MAX_DOCUMENT_CHARS).collect::<String>());
            continue;
        }

        return Err((
            "attachment_unsupported",
            format!("attachment '{name}' has unsupported type '{mime}'"),
        ));
    }

    Ok(out)
}
