// SPDX-License-Identifier: MIT
// Copyright (c) 2025-2026 SenWeaver
// Licensed under the MIT License.
use crate::config::MultimodalConfig;
use crate::providers::ChatMessage;
use base64::{Engine as _, engine::general_purpose::STANDARD};
use reqwest::Client;
use std::path::Path;

const IMAGE_MARKER_PREFIX: &str = "[IMAGE:";
const ALLOWED_IMAGE_MIME_TYPES: &[&str] = &[
    "image/png",
    "image/jpeg",
    "image/webp",
    "image/gif",
    "image/bmp",
];

#[derive(Debug, Clone)]
pub struct PreparedMessages {
    pub messages: Vec<ChatMessage>,
    pub contains_images: bool,
}

#[derive(Debug, thiserror::Error)]
pub enum MultimodalError {
    #[error("multimodal image limit exceeded: max_images={max_images}, found={found}")]
    TooManyImages { max_images: usize, found: usize },

    #[error(
        "multimodal image size limit exceeded for '{input}': {size_bytes} bytes > {max_bytes} bytes"
    )]
    ImageTooLarge {
        input: String,
        size_bytes: usize,
        max_bytes: usize,
    },

    #[error("multimodal image MIME type is not allowed for '{input}': {mime}")]
    UnsupportedMime { input: String, mime: String },

    #[error("multimodal remote image fetch is disabled for '{input}'")]
    RemoteFetchDisabled { input: String },

    #[error("multimodal image source not found or unreadable: '{input}'")]
    ImageSourceNotFound { input: String },

    #[error("invalid multimodal image marker '{input}': {reason}")]
    InvalidMarker { input: String, reason: String },

    #[error("failed to download remote image '{input}': {reason}")]
    RemoteFetchFailed { input: String, reason: String },

    #[error("failed to read local image '{input}': {reason}")]
    LocalReadFailed { input: String, reason: String },
}

pub fn parse_image_markers(content: &str) -> (String, Vec<String>) {
    let mut refs = Vec::new();
    let mut cleaned = String::with_capacity(content.len());
    let mut cursor = 0usize;

    while let Some(rel_start) = content[cursor..].find(IMAGE_MARKER_PREFIX) {
        let start = cursor + rel_start;
        cleaned.push_str(&content[cursor..start]);

        let marker_start = start + IMAGE_MARKER_PREFIX.len();
        let Some(rel_end) = content[marker_start..].find(']') else {
            cleaned.push_str(&content[start..]);
            cursor = content.len();
            break;
        };

        let end = marker_start + rel_end;
        let candidate = content[marker_start..end].trim();

        if candidate.is_empty() {
            cleaned.push_str(&content[start..=end]);
        } else {
            refs.push(candidate.to_string());
        }

        cursor = end + 1;
    }

    if cursor < content.len() {
        cleaned.push_str(&content[cursor..]);
    }

    (cleaned.trim().to_string(), refs)
}

pub const TOOL_IMAGES_ENVELOPE_KEY: &str = "images";
pub const TOOL_IMAGES_METADATA_KEY: &str = "tool_images";
pub const UNTRUSTED_MARKERS_METADATA_KEY: &str = "untrusted_image_markers";
const TOOL_IMAGE_COMPANION_KEY: &str = "tool_image_companion";
const NEUTRALIZED_MARKER_PREFIX: &str = "[IMAGE\u{200b}:";

fn has_untrusted_markers(message: &ChatMessage) -> bool {
    message
        .metadata
        .get(UNTRUSTED_MARKERS_METADATA_KEY)
        .and_then(serde_json::Value::as_bool)
        .unwrap_or(false)
}

fn string_items(value: Option<&serde_json::Value>) -> Vec<String> {
    value
        .and_then(serde_json::Value::as_array)
        .map(|items| {
            items
                .iter()
                .filter_map(serde_json::Value::as_str)
                .filter(|item| !item.trim().is_empty())
                .map(str::to_string)
                .collect()
        })
        .unwrap_or_default()
}

fn envelope_tool_images(content: &str) -> Vec<String> {
    if !content.contains(TOOL_IMAGES_ENVELOPE_KEY) {
        return Vec::new();
    }
    match serde_json::from_str::<serde_json::Value>(content) {
        Ok(serde_json::Value::Object(envelope))
            if envelope.get("tool_call_id").is_some_and(serde_json::Value::is_string) =>
        {
            string_items(envelope.get(TOOL_IMAGES_ENVELOPE_KEY))
        }
        _ => Vec::new(),
    }
}

pub fn tool_images_of(message: &ChatMessage) -> Vec<String> {
    match message.role.as_str() {
        "tool" => envelope_tool_images(&message.content),
        "user" => string_items(message.metadata.get(TOOL_IMAGES_METADATA_KEY)),
        _ => Vec::new(),
    }
}

fn user_marker_count(messages: &[ChatMessage]) -> usize {
    messages
        .iter()
        .filter(|m| m.role == "user" && !has_untrusted_markers(m))
        .map(|m| parse_image_markers(&m.content).1.len())
        .sum()
}

fn tool_image_count(messages: &[ChatMessage]) -> usize {
    messages.iter().map(|m| tool_images_of(m).len()).sum()
}

pub fn count_image_markers(messages: &[ChatMessage]) -> usize {
    user_marker_count(messages) + tool_image_count(messages)
}

pub fn contains_image_markers(messages: &[ChatMessage]) -> bool {
    count_image_markers(messages) > 0
}

pub fn degrade_images_to_text(messages: &mut [ChatMessage], model: &str) {
    for msg in messages.iter_mut() {
        let tool_images = tool_images_of(msg);
        match msg.role.as_str() {
            "user" => {
                let mut omitted = 0usize;
                if !has_untrusted_markers(msg) {
                    let (cleaned, refs) = parse_image_markers(&msg.content);
                    if !refs.is_empty() {
                        omitted += refs.len();
                        msg.content = cleaned;
                    }
                }
                if !tool_images.is_empty() {
                    omitted += tool_images.len();
                    msg.metadata.remove(TOOL_IMAGES_METADATA_KEY);
                }
                if omitted > 0 {
                    let note = format!(
                        "[{omitted} image(s) omitted: model '{model}' has no usable vision support]"
                    );
                    msg.content = if msg.content.is_empty() {
                        note
                    } else {
                        format!("{}\n\n{note}", msg.content)
                    };
                }
            }
            "tool" if !tool_images.is_empty() => {
                let note = format!(
                    "[{} image(s) omitted: model '{model}' has no usable vision support]",
                    tool_images.len()
                );
                if let Some(rewritten) = rewrite_tool_envelope(&msg.content, Some(&note)) {
                    msg.content = rewritten;
                }
            }
            _ => {}
        }
    }
}

fn rewrite_tool_envelope(content: &str, note: Option<&str>) -> Option<String> {
    let serde_json::Value::Object(mut envelope) =
        serde_json::from_str::<serde_json::Value>(content).ok()?
    else {
        return None;
    };
    envelope.remove(TOOL_IMAGES_ENVELOPE_KEY);
    if let Some(note) = note {
        let body = match envelope.get("content") {
            Some(serde_json::Value::String(text)) => text.clone(),
            Some(serde_json::Value::Null) | None => String::new(),
            Some(other) => other.to_string(),
        };
        let merged = if body.trim().is_empty() {
            note.to_string()
        } else {
            format!("{body}\n\n{note}")
        };
        envelope.insert("content".to_string(), serde_json::Value::String(merged));
    }
    Some(serde_json::Value::Object(envelope).to_string())
}

fn tool_image_companion(paths: Vec<String>) -> ChatMessage {
    let mut companion = ChatMessage::user("[Images returned by the tool calls above]");
    companion.metadata.insert(
        TOOL_IMAGE_COMPANION_KEY.to_string(),
        serde_json::Value::Array(paths.into_iter().map(serde_json::Value::String).collect()),
    );
    companion
}

fn expand_tool_images(messages: Vec<ChatMessage>, skip: usize) -> Vec<ChatMessage> {
    const DROPPED_NOTE: &str =
        "[image no longer attached to save context; call view_image again to re-inspect it]";
    let mut out: Vec<ChatMessage> = Vec::with_capacity(messages.len() + 2);
    let mut pending: Vec<String> = Vec::new();
    let mut seen = 0usize;
    for mut msg in messages {
        if msg.role != "tool" && !pending.is_empty() {
            out.push(tool_image_companion(std::mem::take(&mut pending)));
        }
        let images = tool_images_of(&msg);
        let mut kept: Vec<String> = Vec::new();
        let mut dropped = 0usize;
        for path in images {
            if seen < skip {
                dropped += 1;
            } else {
                kept.push(path);
            }
            seen += 1;
        }
        match msg.role.as_str() {
            "tool" => {
                if !kept.is_empty() || dropped > 0 {
                    let note = (dropped > 0).then_some(DROPPED_NOTE);
                    if let Some(rewritten) = rewrite_tool_envelope(&msg.content, note) {
                        msg.content = rewritten;
                    }
                }
                out.push(msg);
                pending.extend(kept);
            }
            "user" => {
                if has_untrusted_markers(&msg) {
                    if msg.content.contains(IMAGE_MARKER_PREFIX) {
                        msg.content = msg
                            .content
                            .replace(IMAGE_MARKER_PREFIX, NEUTRALIZED_MARKER_PREFIX);
                    }
                    msg.metadata.remove(UNTRUSTED_MARKERS_METADATA_KEY);
                }
                if msg.metadata.remove(TOOL_IMAGES_METADATA_KEY).is_some() && dropped > 0 {
                    msg.content.push_str("\n\n");
                    msg.content.push_str(DROPPED_NOTE);
                }
                out.push(msg);
                if !kept.is_empty() {
                    out.push(tool_image_companion(kept));
                }
            }
            _ => out.push(msg),
        }
    }
    if !pending.is_empty() {
        out.push(tool_image_companion(pending));
    }
    out
}

pub fn extract_ollama_image_payload(image_ref: &str) -> Option<String> {
    if image_ref.starts_with("data:") {
        let comma_idx = image_ref.find(',')?;
        let (_, payload) = image_ref.split_at(comma_idx + 1);
        let payload = payload.trim();
        if payload.is_empty() {
            None
        } else {
            Some(payload.to_string())
        }
    } else {
        Some(image_ref.trim().to_string()).filter(|value| !value.is_empty())
    }
}

pub async fn prepare_messages_for_provider(
    messages: &[ChatMessage],
    config: &MultimodalConfig,
) -> anyhow::Result<PreparedMessages> {
    let mut composed: Vec<ChatMessage> = Vec::with_capacity(messages.len());
    for msg in messages {
        let mut base = msg.composed_for_send();
        let companion = base
            .metadata
            .remove(crate::providers::traits::TURN_COMPANION_KEY)
            .and_then(|v| v.as_str().map(str::to_string));
        composed.push(base);
        if let Some(text) = companion {
            composed.push(ChatMessage::user(text));
        }
    }
    let (max_images, max_image_size_mb) = config.effective_limits();
    let max_bytes = max_image_size_mb.saturating_mul(1024 * 1024);

    let user_markers = user_marker_count(&composed);
    if user_markers > max_images {
        return Err(MultimodalError::TooManyImages {
            max_images,
            found: user_markers,
        }
        .into());
    }

    let tool_images = tool_image_count(&composed);
    let has_untrusted_text = composed
        .iter()
        .any(|m| has_untrusted_markers(m) && m.content.contains(IMAGE_MARKER_PREFIX));
    if user_markers == 0 && tool_images == 0 && !has_untrusted_text {
        return Ok(PreparedMessages {
            messages: composed,
            contains_images: false,
        });
    }

    let messages = expand_tool_images(composed, tool_images.saturating_sub(max_images));

    let remote_client = if user_markers > 0 {
        Some(
            crate::services::try_get_services()
                .ok_or_else(|| {
                    anyhow::anyhow!(
                        "multimodal image preparation requires initialized services; call init_services() before submitting messages with image markers"
                    )
                })?
                .proxy_runtime()
                .build_client_with_timeouts("provider.ollama", 30, 10),
        )
    } else {
        None
    };

    let mut contains_images = false;
    let mut normalized_messages = Vec::with_capacity(messages.len());
    for mut message in messages {
        if message.role != "user" {
            normalized_messages.push(message);
            continue;
        }

        if let Some(paths) = message.metadata.remove(TOOL_IMAGE_COMPANION_KEY) {
            let mut data_uris: Vec<String> = Vec::new();
            let mut notes: Vec<String> = Vec::new();
            for path in string_items(Some(&paths)) {
                match normalize_local_image(&path, max_bytes).await {
                    Ok(data_uri) => data_uris.push(data_uri),
                    Err(error) => notes.push(format!("[image unavailable: {path} ({error})]")),
                }
            }
            let mut text = message.content.clone();
            for note in notes {
                text.push('\n');
                text.push_str(&note);
            }
            contains_images |= !data_uris.is_empty();
            normalized_messages.push(ChatMessage {
                role: message.role,
                content: compose_multimodal_message(&text, &data_uris),
                metadata: Default::default(),
            });
            continue;
        }

        let (cleaned_text, refs) = parse_image_markers(&message.content);
        if refs.is_empty() {
            normalized_messages.push(message);
            continue;
        }
        let Some(remote_client) = remote_client.as_ref() else {
            normalized_messages.push(message);
            continue;
        };

        let mut normalized_refs = Vec::with_capacity(refs.len());
        for reference in refs {
            let data_uri =
                normalize_image_reference(&reference, config, max_bytes, remote_client).await?;
            normalized_refs.push(data_uri);
        }

        contains_images = true;
        let content = compose_multimodal_message(&cleaned_text, &normalized_refs);
        normalized_messages.push(ChatMessage {
            role: message.role,
            content,
            metadata: Default::default(),
        });
    }

    Ok(PreparedMessages {
        messages: normalized_messages,
        contains_images,
    })
}

fn compose_multimodal_message(text: &str, data_uris: &[String]) -> String {
    let mut content = String::new();
    let trimmed = text.trim();

    if !trimmed.is_empty() {
        content.push_str(trimmed);
        content.push_str("\n\n");
    }

    for (index, data_uri) in data_uris.iter().enumerate() {
        if index > 0 {
            content.push('\n');
        }
        content.push_str(IMAGE_MARKER_PREFIX);
        content.push_str(data_uri);
        content.push(']');
    }

    content
}

async fn normalize_image_reference(
    source: &str,
    config: &MultimodalConfig,
    max_bytes: usize,
    remote_client: &Client,
) -> anyhow::Result<String> {
    if source.starts_with("data:") {
        return normalize_data_uri(source, max_bytes);
    }

    if source.starts_with("http://") || source.starts_with("https://") {
        if !config.allow_remote_fetch {
            return Err(MultimodalError::RemoteFetchDisabled {
                input: source.to_string(),
            }
            .into());
        }

        return normalize_remote_image(source, max_bytes, remote_client).await;
    }

    normalize_local_image(source, max_bytes).await
}

fn normalize_data_uri(source: &str, max_bytes: usize) -> anyhow::Result<String> {
    let Some(comma_idx) = source.find(',') else {
        return Err(MultimodalError::InvalidMarker {
            input: source.to_string(),
            reason: "expected data URI payload".to_string(),
        }
        .into());
    };

    let header = &source[..comma_idx];
    let payload = source[comma_idx + 1..].trim();

    if !header.contains(";base64") {
        return Err(MultimodalError::InvalidMarker {
            input: source.to_string(),
            reason: "only base64 data URIs are supported".to_string(),
        }
        .into());
    }

    let mime = header
        .trim_start_matches("data:")
        .split(';')
        .next()
        .unwrap_or_default()
        .trim()
        .to_ascii_lowercase();

    validate_mime(source, &mime)?;

    let decoded = STANDARD
        .decode(payload)
        .map_err(|error| MultimodalError::InvalidMarker {
            input: source.to_string(),
            reason: format!("invalid base64 payload: {error}"),
        })?;

    validate_size(source, decoded.len(), max_bytes)?;

    Ok(format!("data:{mime};base64,{}", STANDARD.encode(decoded)))
}

async fn normalize_remote_image(
    source: &str,
    max_bytes: usize,
    remote_client: &Client,
) -> anyhow::Result<String> {
    let response = remote_client.get(source).send().await.map_err(|error| {
        MultimodalError::RemoteFetchFailed {
            input: source.to_string(),
            reason: error.to_string(),
        }
    })?;

    let status = response.status();
    if !status.is_success() {
        return Err(MultimodalError::RemoteFetchFailed {
            input: source.to_string(),
            reason: format!("HTTP {status}"),
        }
        .into());
    }

    if let Some(content_length) = response.content_length() {
        let content_length = usize::try_from(content_length).unwrap_or(usize::MAX);
        validate_size(source, content_length, max_bytes)?;
    }

    let content_type = response
        .headers()
        .get(reqwest::header::CONTENT_TYPE)
        .and_then(|value| value.to_str().ok())
        .map(ToString::to_string);

    let mut response = response;
    let mut bytes: Vec<u8> = Vec::new();
    loop {
        let chunk = response
            .chunk()
            .await
            .map_err(|error| MultimodalError::RemoteFetchFailed {
                input: source.to_string(),
                reason: error.to_string(),
            })?;
        let Some(chunk) = chunk else {
            break;
        };
        if bytes.len().saturating_add(chunk.len()) > max_bytes {
            validate_size(source, bytes.len().saturating_add(chunk.len()), max_bytes)?;
        }
        bytes.extend_from_slice(&chunk);
    }

    validate_size(source, bytes.len(), max_bytes)?;

    let mime = detect_mime(None, bytes.as_ref(), content_type.as_deref()).ok_or_else(|| {
        MultimodalError::UnsupportedMime {
            input: source.to_string(),
            mime: "unknown".to_string(),
        }
    })?;

    validate_mime(source, &mime)?;

    Ok(format!("data:{mime};base64,{}", STANDARD.encode(bytes)))
}

async fn normalize_local_image(source: &str, max_bytes: usize) -> anyhow::Result<String> {
    let path = Path::new(source);
    if !path.exists() || !path.is_file() {
        return Err(MultimodalError::ImageSourceNotFound {
            input: source.to_string(),
        }
        .into());
    }

    let metadata =
        tokio::fs::metadata(path)
            .await
            .map_err(|error| MultimodalError::LocalReadFailed {
                input: source.to_string(),
                reason: error.to_string(),
            })?;

    validate_size(
        source,
        usize::try_from(metadata.len()).unwrap_or(usize::MAX),
        max_bytes,
    )?;

    let bytes = tokio::fs::read(path)
        .await
        .map_err(|error| MultimodalError::LocalReadFailed {
            input: source.to_string(),
            reason: error.to_string(),
        })?;

    validate_size(source, bytes.len(), max_bytes)?;

    let mime =
        detect_mime(Some(path), &bytes, None).ok_or_else(|| MultimodalError::UnsupportedMime {
            input: source.to_string(),
            mime: "unknown".to_string(),
        })?;

    validate_mime(source, &mime)?;

    Ok(format!("data:{mime};base64,{}", STANDARD.encode(bytes)))
}

fn validate_size(source: &str, size_bytes: usize, max_bytes: usize) -> anyhow::Result<()> {
    if size_bytes > max_bytes {
        return Err(MultimodalError::ImageTooLarge {
            input: source.to_string(),
            size_bytes,
            max_bytes,
        }
        .into());
    }

    Ok(())
}

fn validate_mime(source: &str, mime: &str) -> anyhow::Result<()> {
    if ALLOWED_IMAGE_MIME_TYPES.contains(&mime) {
        return Ok(());
    }

    Err(MultimodalError::UnsupportedMime {
        input: source.to_string(),
        mime: mime.to_string(),
    }
    .into())
}

fn detect_mime(
    path: Option<&Path>,
    bytes: &[u8],
    header_content_type: Option<&str>,
) -> Option<String> {
    if let Some(header_mime) = header_content_type.and_then(normalize_content_type) {
        return Some(header_mime);
    }

    if let Some(path) = path {
        if let Some(ext) = path.extension().and_then(|value| value.to_str()) {
            if let Some(mime) = mime_from_extension(ext) {
                return Some(mime.to_string());
            }
        }
    }

    mime_from_magic(bytes).map(ToString::to_string)
}

fn normalize_content_type(content_type: &str) -> Option<String> {
    let mime = content_type.split(';').next()?.trim().to_ascii_lowercase();
    if mime.is_empty() { None } else { Some(mime) }
}

fn mime_from_extension(ext: &str) -> Option<&'static str> {
    match ext.to_ascii_lowercase().as_str() {
        "png" => Some("image/png"),
        "jpg" | "jpeg" => Some("image/jpeg"),
        "webp" => Some("image/webp"),
        "gif" => Some("image/gif"),
        "bmp" => Some("image/bmp"),
        _ => None,
    }
}

pub fn attachable_image_mime(path: &Path, head: &[u8]) -> Option<&'static str> {
    mime_from_magic(head).or_else(|| {
        path.extension()
            .and_then(|value| value.to_str())
            .and_then(mime_from_extension)
    })
}

pub fn tool_image_size_limit_bytes() -> u64 {
    let config = crate::services::try_get_services()
        .map(|svc| svc.config().multimodal.clone())
        .unwrap_or_default();
    let (_, max_image_size_mb) = config.effective_limits();
    (max_image_size_mb as u64).saturating_mul(1024 * 1024)
}

fn be_u16(bytes: &[u8], at: usize) -> Option<u32> {
    Some(u32::from(u16::from_be_bytes([*bytes.get(at)?, *bytes.get(at + 1)?])))
}

fn le_u16(bytes: &[u8], at: usize) -> Option<u32> {
    Some(u32::from(u16::from_le_bytes([*bytes.get(at)?, *bytes.get(at + 1)?])))
}

fn le_u24(bytes: &[u8], at: usize) -> Option<u32> {
    Some(
        u32::from(*bytes.get(at)?)
            | (u32::from(*bytes.get(at + 1)?) << 8)
            | (u32::from(*bytes.get(at + 2)?) << 16),
    )
}

fn jpeg_dimensions(bytes: &[u8]) -> Option<(u32, u32)> {
    let mut at = 2usize;
    while at + 9 < bytes.len() {
        if bytes[at] != 0xff {
            at += 1;
            continue;
        }
        let marker = bytes[at + 1];
        if marker == 0xff {
            at += 1;
            continue;
        }
        if marker == 0xd8 || marker == 0x01 || (0xd0..=0xd7).contains(&marker) {
            at += 2;
            continue;
        }
        let segment_len = be_u16(bytes, at + 2)? as usize;
        let is_frame_header = matches!(marker, 0xc0..=0xcf) && !matches!(marker, 0xc4 | 0xc8 | 0xcc);
        if is_frame_header {
            let height = be_u16(bytes, at + 5)?;
            let width = be_u16(bytes, at + 7)?;
            return Some((width, height));
        }
        if segment_len < 2 {
            return None;
        }
        at += 2 + segment_len;
    }
    None
}

fn webp_dimensions(bytes: &[u8]) -> Option<(u32, u32)> {
    match bytes.get(12..16)? {
        b"VP8X" => Some((le_u24(bytes, 24)? + 1, le_u24(bytes, 27)? + 1)),
        b"VP8L" => {
            let b0 = u32::from(*bytes.get(21)?);
            let b1 = u32::from(*bytes.get(22)?);
            let b2 = u32::from(*bytes.get(23)?);
            let b3 = u32::from(*bytes.get(24)?);
            let width = 1 + (((b1 & 0x3f) << 8) | b0);
            let height = 1 + (((b3 & 0x0f) << 10) | (b2 << 2) | ((b1 & 0xc0) >> 6));
            Some((width, height))
        }
        b"VP8 " => Some((le_u16(bytes, 26)? & 0x3fff, le_u16(bytes, 28)? & 0x3fff)),
        _ => None,
    }
}

pub fn image_dimensions(bytes: &[u8]) -> Option<(u32, u32)> {
    match mime_from_magic(bytes)? {
        "image/png" => {
            let width = u32::from_be_bytes(bytes.get(16..20)?.try_into().ok()?);
            let height = u32::from_be_bytes(bytes.get(20..24)?.try_into().ok()?);
            Some((width, height))
        }
        "image/gif" => Some((le_u16(bytes, 6)?, le_u16(bytes, 8)?)),
        "image/bmp" => {
            let width = i32::from_le_bytes(bytes.get(18..22)?.try_into().ok()?);
            let height = i32::from_le_bytes(bytes.get(22..26)?.try_into().ok()?);
            Some((width.unsigned_abs(), height.unsigned_abs()))
        }
        "image/jpeg" => jpeg_dimensions(bytes),
        "image/webp" => webp_dimensions(bytes),
        _ => None,
    }
}

fn human_size(bytes: u64) -> String {
    if bytes >= 1024 * 1024 {
        format!("{:.1} MB", bytes as f64 / (1024.0 * 1024.0))
    } else if bytes >= 1024 {
        format!("{:.1} KB", bytes as f64 / 1024.0)
    } else {
        format!("{bytes} B")
    }
}

pub fn tool_image_caption(
    display_path: &str,
    mime: &str,
    dimensions: Option<(u32, u32)>,
    bytes: u64,
) -> String {
    let size = human_size(bytes);
    match dimensions {
        Some((width, height)) => {
            format!("[Image: {display_path} ({mime}, {width}x{height}, {size})]")
        }
        None => format!("[Image: {display_path} ({mime}, {size})]"),
    }
}

pub fn attach_tool_image(
    absolute_path: &Path,
    mime: &str,
    dimensions: Option<(u32, u32)>,
    bytes: u64,
) -> bool {
    crate::agent::tool_handler::run_meta::record_tool_image(
        crate::agent::tool_handler::run_meta::ToolImage {
            path: crate::util::strip_verbatim_prefix(absolute_path.to_path_buf())
                .to_string_lossy()
                .into_owned(),
            mime: Some(mime.to_string()),
            width: dimensions.map(|(width, _)| width),
            height: dimensions.map(|(_, height)| height),
            bytes: Some(bytes),
        },
    )
}

pub struct ToolImageReport {
    pub caption: String,
    pub attached: bool,
    pub note: String,
}

pub async fn report_tool_image(
    absolute_path: &Path,
    display_path: &str,
    attach: bool,
) -> anyhow::Result<ToolImageReport> {
    let metadata = tokio::fs::metadata(absolute_path).await?;
    let size = metadata.len();
    let limit = tool_image_size_limit_bytes();
    let head = {
        use tokio::io::AsyncReadExt;
        let mut file = tokio::fs::File::open(absolute_path).await?;
        let mut buffer = vec![0u8; 64 * 1024];
        let mut filled = 0usize;
        while filled < buffer.len() {
            let read = file.read(&mut buffer[filled..]).await?;
            if read == 0 {
                break;
            }
            filled += read;
        }
        buffer.truncate(filled);
        buffer
    };
    let Some(mime) = attachable_image_mime(absolute_path, &head) else {
        anyhow::bail!("not a supported raster image (png, jpeg, gif, webp, bmp)");
    };
    let dimensions = image_dimensions(&head);
    let caption = tool_image_caption(display_path, mime, dimensions, size);
    if !attach {
        return Ok(ToolImageReport {
            caption,
            attached: false,
            note: "Metadata only; the image itself was not attached.".to_string(),
        });
    }
    if size > limit {
        return Ok(ToolImageReport {
            caption,
            attached: false,
            note: format!(
                "The image is larger than the {} attachment limit, so it was not attached; only its metadata is available.",
                human_size(limit)
            ),
        });
    }
    let attached = attach_tool_image(absolute_path, mime, dimensions, size);
    let note = if attached {
        "The image is attached to this result so you can inspect it visually (if the active model has no vision support it is replaced by a placeholder).".to_string()
    } else {
        "The image could not be attached to this result; only its metadata is available.".to_string()
    };
    Ok(ToolImageReport {
        caption,
        attached,
        note,
    })
}

fn mime_from_magic(bytes: &[u8]) -> Option<&'static str> {
    if bytes.len() >= 8 && bytes.starts_with(&[0x89, b'P', b'N', b'G', b'\r', b'\n', 0x1a, b'\n']) {
        return Some("image/png");
    }

    if bytes.len() >= 3 && bytes.starts_with(&[0xff, 0xd8, 0xff]) {
        return Some("image/jpeg");
    }

    if bytes.len() >= 6 && (bytes.starts_with(b"GIF87a") || bytes.starts_with(b"GIF89a")) {
        return Some("image/gif");
    }

    if bytes.len() >= 12 && bytes.starts_with(b"RIFF") && &bytes[8..12] == b"WEBP" {
        return Some("image/webp");
    }

    if bytes.len() >= 2 && bytes.starts_with(b"BM") {
        return Some("image/bmp");
    }

    None
}
