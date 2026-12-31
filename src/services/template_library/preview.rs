// SPDX-License-Identifier: MIT
// Copyright (c) 2025-2026 SenWeaver
// Licensed under the MIT License.

use super::prompt;
use std::path::PathBuf;
use std::time::Duration;

const MAX_PREVIEW_BYTES: usize = 12 * 1024 * 1024;
const FETCH_TIMEOUT_SECS: u64 = 20;
const FETCH_CONNECT_TIMEOUT_SECS: u64 = 8;
const FETCH_SERVICE_KEY: &str = "template.preview";
const CACHE_DIR: &str = "preview-cache";
const IMAGE_EXTS: &[&str] = &["png", "jpg", "jpeg", "webp", "gif"];

#[derive(Debug, Clone)]
pub struct PreviewAsset {
    pub bytes: Vec<u8>,
    pub mime: &'static str,
}

pub fn is_valid_variant(variant: &str) -> bool {
    matches!(variant, "image" | "video")
}

fn valid_id(id: &str) -> bool {
    let trimmed = id.trim();
    !trimmed.is_empty()
        && trimmed.len() <= 120
        && trimmed
            .chars()
            .all(|c| c.is_ascii_alphanumeric() || c == '-' || c == '_')
}

fn url_field_key(variant: &str) -> &'static str {
    if variant == "video" {
        "previewVideoUrl"
    } else {
        "previewImageUrl"
    }
}

fn remote_field(raw: &str, key: &str) -> Option<String> {
    let value: serde_json::Value = serde_json::from_str(raw).ok()?;
    value
        .get(key)
        .and_then(|item| item.as_str())
        .map(str::trim)
        .filter(|url| url.starts_with("https://") || url.starts_with("http://"))
        .map(str::to_string)
}

fn configured_remote_url(surface: &str, id: &str, variant: &str) -> Option<String> {
    let key = url_field_key(variant);
    let path = format!("prompt-templates/{surface}/{id}.json");
    if let Some(store) = library_store() {
        if let Some(raw) = store.read(&path) {
            if let Some(url) = remote_field(&raw, key) {
                return Some(url);
            }
        }
    }
    prompt::read_raw(surface, id).and_then(|raw| remote_field(raw, key))
}

fn library_store() -> Option<&'static super::TemplateLibraryStore> {
    crate::services::try_get_services().map(|services| &services.template_library)
}

fn local_preview_name(id: &str, variant: &str, ext: &str) -> String {
    if variant == "video" {
        format!("{id}.preview-video.{ext}")
    } else {
        format!("{id}.preview.{ext}")
    }
}

fn local_builtin_preview(surface: &str, id: &str, variant: &str) -> Option<&'static [u8]> {
    for ext in IMAGE_EXTS {
        let name = local_preview_name(id, variant, ext);
        if let Some(bytes) = prompt::builtin_asset(&format!("{surface}/{name}")) {
            if !bytes.is_empty() && bytes.len() <= MAX_PREVIEW_BYTES {
                return Some(bytes);
            }
        }
    }
    None
}

fn local_user_preview_path(surface: &str, id: &str, variant: &str) -> Option<PathBuf> {
    let root = library_store()?.root();
    let dir = root.join("prompt-templates").join(surface);
    for ext in IMAGE_EXTS {
        let candidate = dir.join(local_preview_name(id, variant, ext));
        if candidate.is_file() {
            return Some(candidate);
        }
    }
    None
}

fn sniff_extension(bytes: &[u8]) -> Option<&'static str> {
    let starts = |sig: &[u8]| bytes.starts_with(sig);
    let at = |offset: usize, sig: &[u8]| bytes.get(offset..offset + sig.len()) == Some(sig);
    if starts(&[0x89, b'P', b'N', b'G', 0x0D, 0x0A, 0x1A, 0x0A]) {
        return Some("png");
    }
    if starts(&[0xFF, 0xD8, 0xFF]) {
        return Some("jpg");
    }
    if starts(b"GIF87a") || starts(b"GIF89a") {
        return Some("gif");
    }
    if starts(b"RIFF") && at(8, b"WEBP") {
        return Some("webp");
    }
    if at(4, b"ftyp") {
        return Some("mp4");
    }
    if starts(&[0x1A, 0x45, 0xDF, 0xA3]) {
        return Some("webm");
    }
    None
}

fn mime_for_extension(ext: &str) -> &'static str {
    match ext {
        "png" => "image/png",
        "jpg" | "jpeg" => "image/jpeg",
        "webp" => "image/webp",
        "gif" => "image/gif",
        "mp4" => "video/mp4",
        "webm" => "video/webm",
        _ => "application/octet-stream",
    }
}

fn extension_from_url(url: &str) -> Option<&'static str> {
    let parsed = reqwest::Url::parse(url).ok()?;
    let segment = parsed.path_segments()?.next_back()?;
    let ext = segment.rsplit_once('.')?.1.to_ascii_lowercase();
    let known: &[&str] = &["png", "jpg", "jpeg", "webp", "gif", "mp4", "webm"];
    known
        .iter()
        .copied()
        .find(|candidate| candidate.eq_ignore_ascii_case(&ext))
}

fn extension_from_content_type(content_type: &str) -> Option<&'static str> {
    match content_type
        .split(';')
        .next()
        .unwrap_or("")
        .trim()
        .to_ascii_lowercase()
        .as_str()
    {
        "image/png" => Some("png"),
        "image/jpeg" => Some("jpg"),
        "image/webp" => Some("webp"),
        "image/gif" => Some("gif"),
        "video/mp4" => Some("mp4"),
        "video/webm" => Some("webm"),
        _ => None,
    }
}

fn asset_from_bytes(bytes: Vec<u8>, fallback_ext: Option<&str>) -> Option<PreviewAsset> {
    if bytes.is_empty() || bytes.len() > MAX_PREVIEW_BYTES {
        return None;
    }
    let ext = sniff_extension(&bytes).or(fallback_ext)?;
    Some(PreviewAsset {
        bytes,
        mime: mime_for_extension(ext),
    })
}

pub fn preview_exists(surface: &str, id: &str, variant: &str) -> bool {
    if !prompt::is_valid_surface(surface) || !valid_id(id) || !is_valid_variant(variant) {
        return false;
    }
    let id = id.trim();
    configured_remote_url(surface, id, variant).is_some()
        || local_builtin_preview(surface, id, variant).is_some()
        || local_user_preview_path(surface, id, variant).is_some()
}

pub fn catalog_url(surface: &str, id: &str, variant: &str) -> Option<String> {
    if !preview_exists(surface, id, variant) {
        return None;
    }
    Some(format!(
        "/api/template-library/preview?surface={}&id={}&variant={}",
        urlencoding::encode(surface),
        urlencoding::encode(id.trim()),
        urlencoding::encode(variant)
    ))
}

fn cache_path_for(surface: &str, id: &str, variant: &str, ext: &str, url: &str) -> Option<PathBuf> {
    let root = library_store()?.root();
    let digest = super::content_hash(url.as_bytes());
    let short = digest.get(..16).unwrap_or(&digest);
    Some(
        root.join(CACHE_DIR)
            .join(surface)
            .join(variant)
            .join(format!("{id}-{short}.{ext}")),
    )
}

fn cached_remote(surface: &str, id: &str, variant: &str, url: &str) -> Option<PreviewAsset> {
    let ext = extension_from_url(url).unwrap_or("png");
    let path = cache_path_for(surface, id, variant, ext, url)?;
    let bytes = std::fs::read(path).ok()?;
    asset_from_bytes(bytes, Some(ext))
}

fn store_cached_remote(surface: &str, id: &str, variant: &str, ext: &str, url: &str, bytes: &[u8]) {
    let Some(path) = cache_path_for(surface, id, variant, ext, url) else {
        return;
    };
    if let Some(parent) = path.parent() {
        if std::fs::create_dir_all(parent).is_err() {
            return;
        }
    }
    let _ = crate::util::atomic_write(&path, bytes);
}

fn url_is_public(url: &str) -> bool {
    let Ok(parsed) = reqwest::Url::parse(url) else {
        return false;
    };
    if !matches!(parsed.scheme(), "http" | "https") {
        return false;
    }
    let Some(host) = parsed.host_str() else {
        return false;
    };
    !crate::tools::web::fetch::is_private_or_local_host(host)
}

async fn resolve_public(url: &str) -> bool {
    if !url_is_public(url) {
        return false;
    }
    let Ok(parsed) = reqwest::Url::parse(url) else {
        return false;
    };
    let Some(host) = parsed.host_str() else {
        return false;
    };
    if host.parse::<std::net::IpAddr>().is_ok() {
        return true;
    }
    let port = parsed.port_or_known_default().unwrap_or(443);
    let lookup = tokio::time::timeout(
        Duration::from_secs(5),
        tokio::net::lookup_host((host, port)),
    )
    .await;
    let Ok(Ok(addrs)) = lookup else {
        return false;
    };
    let ips: Vec<std::net::IpAddr> = addrs.map(|addr| addr.ip()).collect();
    if ips.is_empty() {
        return false;
    }
    ips.iter()
        .all(|ip| !crate::tools::web::fetch::is_private_or_local_host(&ip.to_string()))
}

async fn fetch_remote(surface: &str, id: &str, variant: &str, url: &str) -> Option<PreviewAsset> {
    if let Some(cached) = cached_remote(surface, id, variant, url) {
        return Some(cached);
    }
    if !resolve_public(url).await {
        return None;
    }
    let client = crate::services::proxy::runtime::ProxyRuntime::global().build_client_with_timeouts(
        FETCH_SERVICE_KEY,
        FETCH_TIMEOUT_SECS,
        FETCH_CONNECT_TIMEOUT_SECS,
    );
    let response = client
        .get(url)
        .header(reqwest::header::ACCEPT, "image/*,video/*;q=0.9,*/*;q=0.5")
        .send()
        .await
        .ok()?;
    if !response.status().is_success() {
        return None;
    }
    if response
        .content_length()
        .is_some_and(|length| length as usize > MAX_PREVIEW_BYTES)
    {
        return None;
    }
    let content_type = response
        .headers()
        .get(reqwest::header::CONTENT_TYPE)
        .and_then(|value| value.to_str().ok())
        .unwrap_or("")
        .to_string();
    let lowered = content_type.to_ascii_lowercase();
    if !(lowered.starts_with("image/") || lowered.starts_with("video/")) {
        return None;
    }
    let bytes = response.bytes().await.ok()?.to_vec();
    let fallback_ext = extension_from_content_type(&content_type)
        .or_else(|| extension_from_url(url))
        .unwrap_or("png");
    let asset = asset_from_bytes(bytes.clone(), Some(fallback_ext))?;
    let ext = sniff_extension(&bytes).unwrap_or(fallback_ext);
    store_cached_remote(surface, id, variant, ext, url, &bytes);
    Some(asset)
}

pub async fn load(surface: &str, id: &str, variant: &str) -> Option<PreviewAsset> {
    if !prompt::is_valid_surface(surface) || !valid_id(id) || !is_valid_variant(variant) {
        return None;
    }
    let id = id.trim();
    if let Some(url) = configured_remote_url(surface, id, variant) {
        if let Some(asset) = fetch_remote(surface, id, variant, &url).await {
            return Some(asset);
        }
    }
    if let Some(bytes) = local_builtin_preview(surface, id, variant) {
        if let Some(asset) = asset_from_bytes(bytes.to_vec(), None) {
            return Some(asset);
        }
    }
    if let Some(path) = local_user_preview_path(surface, id, variant) {
        let bytes = std::fs::read(&path).ok()?;
        let ext = path
            .extension()
            .and_then(|value| value.to_str())
            .map(str::to_ascii_lowercase);
        if let Some(asset) = asset_from_bytes(bytes, ext.as_deref()) {
            return Some(asset);
        }
    }
    None
}
