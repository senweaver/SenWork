use axum::{
    extract::{Query, State},
    http::{HeaderMap, StatusCode},
    response::{IntoResponse, Json, Response},
};
use futures_util::StreamExt;
use parking_lot::Mutex;
use reqwest::Url;
use serde::Deserialize;
use serde_json::{json, Value};
use std::collections::{HashMap, HashSet};
use std::sync::OnceLock;
use std::time::{Duration, Instant};

use super::super::api::require_auth;
use super::super::AppState;
use super::api_error;
use crate::skills::archive::MAX_ARCHIVE_BYTES;

const CLAWHUB_BASE_URL: &str = "https://clawhub.ai/api/v1";
const MARKET_TIMEOUT_SECONDS: u64 = 20;
const MARKET_ICON_BATCH_LIMIT: usize = 40;
const MARKET_ICON_FETCH_CONCURRENCY: usize = 8;
const MARKET_ICON_CACHE_TTL: Duration = Duration::from_secs(600);
const MARKET_ICON_CACHE_LIMIT: usize = 512;
const MAX_SKILL_ICON_BYTES: u64 = 3 * 1024 * 1024;

#[derive(Debug, Deserialize, Default)]
#[serde(rename_all = "camelCase", default)]
pub struct MarketQuery {
    pub q: Option<String>,
    pub category: Option<String>,
    pub cursor: Option<String>,
    pub sort: Option<String>,
    pub limit: Option<u16>,
}

#[derive(Debug, Deserialize, Default)]
#[serde(rename_all = "camelCase", default)]
pub struct MarketSkillBody {
    pub slug: String,
    pub version: Option<String>,
    pub tag: Option<String>,
    pub owner_handle: Option<String>,
}

#[derive(Debug, Deserialize, Default)]
#[serde(rename_all = "camelCase", default)]
pub struct MarketIconsBody {
    pub items: Vec<MarketSkillBody>,
}

#[derive(Debug, Deserialize, Default)]
#[serde(rename_all = "camelCase", default)]
pub struct MarketIconQuery {
    pub url: Option<String>,
}

#[derive(Debug, Clone)]
struct IconCacheEntry {
    expires_at: Instant,
    value: Value,
}

static MARKET_ICON_CACHE: OnceLock<Mutex<HashMap<String, IconCacheEntry>>> = OnceLock::new();

fn icon_cache_get(key: &str) -> Option<Value> {
    let cache = MARKET_ICON_CACHE.get_or_init(|| Mutex::new(HashMap::new()));
    let mut guard = cache.lock();
    let entry = guard.get(key)?;
    if entry.expires_at <= Instant::now() {
        guard.remove(key);
        return None;
    }
    Some(entry.value.clone())
}

fn icon_cache_set(key: String, value: Value) {
    let cache = MARKET_ICON_CACHE.get_or_init(|| Mutex::new(HashMap::new()));
    let mut guard = cache.lock();
    if guard.len() >= MARKET_ICON_CACHE_LIMIT {
        let now = Instant::now();
        guard.retain(|_, entry| entry.expires_at > now);
        if guard.len() >= MARKET_ICON_CACHE_LIMIT {
            if let Some(oldest) = guard
                .iter()
                .min_by_key(|(_, entry)| entry.expires_at)
                .map(|(key, _)| key.clone())
            {
                guard.remove(&oldest);
            }
        }
    }
    guard.insert(
        key,
        IconCacheEntry {
            expires_at: Instant::now() + MARKET_ICON_CACHE_TTL,
            value,
        },
    );
}

fn endpoint(path: &str) -> String {
    let base = std::env::var("CLAWHUB_BASE_URL").unwrap_or_else(|_| CLAWHUB_BASE_URL.to_string());
    format!("{}{}", base.trim_end_matches('/'), path)
}

fn market_client() -> reqwest::Client {
    crate::services::proxy::runtime::ProxyRuntime::global()
        .build_client_with_timeouts("skills.market", MARKET_TIMEOUT_SECONDS, 15)
}

fn icon_proxy_path(full_url: &str) -> String {
    format!(
        "/api/skills/market/icon?url={}",
        urlencoding::encode(full_url)
    )
}

fn clawhub_icon_url(icon: &str) -> Option<String> {
    let parsed = Url::parse(icon)
        .or_else(|_| {
            Url::parse(&format!(
                "https://clawhub.ai{}{}",
                if icon.starts_with('/') { "" } else { "/" },
                icon
            ))
        })
        .ok()?;
    if parsed.scheme() != "https" || parsed.host_str() != Some("clawhub.ai") {
        return None;
    }
    let segments = parsed.path_segments()?.collect::<Vec<_>>();
    let valid_path = matches!(segments.as_slice(), ["api", "v1", "skill-icons", hash] if hash.len() == 64 && hash.bytes().all(|byte| byte.is_ascii_hexdigit()));
    valid_path.then(|| parsed.to_string())
}

fn normalize_icon(raw: Option<&str>) -> (Option<String>, Option<String>, Option<String>) {
    let Some(trimmed) = raw.map(str::trim).filter(|value| !value.is_empty()) else {
        return (None, None, None);
    };
    if let Some(url) = clawhub_icon_url(trimmed) {
        let proxy = icon_proxy_path(&url);
        return (Some(url), Some(proxy), None);
    }
    if let Some(rest) = trimmed.strip_prefix("lucide:") {
        let name = rest.trim();
        if !name.is_empty()
            && name
                .chars()
                .all(|ch| ch.is_ascii_alphanumeric() || matches!(ch, '-' | '_' | ' '))
        {
            return (None, None, Some(format!("lucide:{name}")));
        }
    }
    if trimmed.chars().count() <= 8 && !trimmed.contains("://") && !trimmed.contains('<') && !trimmed.contains('>') {
        return (None, None, Some(trimmed.to_string()));
    }
    (None, None, None)
}

fn allowed_skill_icon_url(raw: &str) -> Option<Url> {
    let parsed = Url::parse(raw).ok()?;
    if parsed.scheme() != "https" {
        return None;
    }
    let host = parsed.host_str()?.to_ascii_lowercase();
    if host == "clawhub.ai" {
        let segments: Vec<&str> = parsed.path_segments()?.collect();
        let valid = matches!(segments.as_slice(), ["api", "v1", "skill-icons", hash] if hash.len() == 64 && hash.bytes().all(|byte| byte.is_ascii_hexdigit()));
        return valid.then_some(parsed);
    }
    let allowed_host = host == "avatars.githubusercontent.com"
        || host == "github.com"
        || host == "gravatar.com"
        || host == "www.gravatar.com"
        || host.ends_with(".githubusercontent.com");
    allowed_host.then_some(parsed)
}

fn normalize_owner_image(raw: Option<&str>) -> (Option<String>, Option<String>) {
    let Some(trimmed) = raw.map(str::trim).filter(|value| !value.is_empty()) else {
        return (None, None);
    };
    let Some(parsed) = allowed_skill_icon_url(trimmed) else {
        return (None, None);
    };
    let full = parsed.to_string();
    let proxy = icon_proxy_path(&full);
    (Some(full), Some(proxy))
}

fn first_str<'a>(candidates: &[Option<&'a str>]) -> Option<&'a str> {
    candidates
        .iter()
        .flatten()
        .map(|value| value.trim())
        .find(|value| !value.is_empty())
}

fn normalize_item(item: &Value) -> Value {
    let skill = item.get("skill").filter(|value| value.is_object()).unwrap_or(item);
    let owner_object = item
        .get("owner")
        .and_then(Value::as_object)
        .or_else(|| item.get("publisher").and_then(Value::as_object))
        .or_else(|| skill.get("owner").and_then(Value::as_object));

    let slug = first_str(&[
        skill.get("slug").and_then(Value::as_str),
        item.get("slug").and_then(Value::as_str),
    ])
    .unwrap_or_default();
    let display_name = first_str(&[
        skill.get("displayName").and_then(Value::as_str),
        skill.get("name").and_then(Value::as_str),
        item.get("displayName").and_then(Value::as_str),
        item.get("name").and_then(Value::as_str),
    ])
    .unwrap_or(slug);
    let summary = first_str(&[
        skill.get("summary").and_then(Value::as_str),
        item.get("summary").and_then(Value::as_str),
        skill.get("description").and_then(Value::as_str),
        item.get("description").and_then(Value::as_str),
    ])
    .unwrap_or_default();
    let owner_handle = first_str(&[
        item.get("ownerHandle").and_then(Value::as_str),
        item.get("owner_handle").and_then(Value::as_str),
        skill.get("ownerHandle").and_then(Value::as_str),
        item.get("author").and_then(Value::as_str),
        owner_object.and_then(|owner| owner.get("handle")).and_then(Value::as_str),
        item.get("owner").and_then(Value::as_str),
    ])
    .unwrap_or("unknown");
    let icon_raw = first_str(&[
        skill.get("icon").and_then(Value::as_str),
        item.get("icon").and_then(Value::as_str),
    ]);
    let (icon, icon_proxy, icon_name) = normalize_icon(icon_raw);
    let owner_image_raw = first_str(&[
        item.get("ownerImage").and_then(Value::as_str),
        owner_object.and_then(|owner| owner.get("image")).and_then(Value::as_str),
    ]);
    let (owner_image, owner_image_proxy) = normalize_owner_image(owner_image_raw);
    let version = item
        .get("version")
        .or_else(|| skill.get("version"))
        .or_else(|| item.get("latestVersion").and_then(|value| value.get("version")))
        .or_else(|| skill.get("latestVersion").and_then(|value| value.get("version")))
        .cloned()
        .unwrap_or(Value::Null);
    let downloads = item
        .get("downloads")
        .or_else(|| item.get("installs"))
        .or_else(|| item.get("stats").and_then(|stats| stats.get("downloads")))
        .or_else(|| skill.get("stats").and_then(|stats| stats.get("downloads")))
        .cloned()
        .unwrap_or(Value::Null);
    let stars = item
        .get("stars")
        .or_else(|| item.get("stats").and_then(|stats| stats.get("stars")))
        .or_else(|| skill.get("stats").and_then(|stats| stats.get("stars")))
        .cloned()
        .unwrap_or(Value::Null);
    let updated_at = item
        .get("updatedAt")
        .or_else(|| item.get("updated_at"))
        .or_else(|| skill.get("updatedAt"))
        .cloned()
        .unwrap_or(Value::Null);
    let categories = skill
        .get("categories")
        .or_else(|| item.get("categories"))
        .cloned()
        .unwrap_or_else(|| json!([]));
    json!({
        "slug": slug,
        "displayName": display_name,
        "summary": summary,
        "version": version,
        "owner": owner_handle,
        "ownerHandle": owner_handle,
        "icon": icon,
        "iconProxy": icon_proxy,
        "iconName": icon_name,
        "ownerImage": owner_image,
        "ownerImageProxy": owner_image_proxy,
        "score": item.get("score").cloned().unwrap_or(Value::Null),
        "downloads": downloads,
        "stars": stars,
        "updatedAt": updated_at,
        "categories": categories,
        "url": format!("https://clawhub.ai/skills/{slug}"),
    })
}

async fn fetch_json(url: String) -> Result<Value, Response> {
    let response = market_client()
        .get(&url)
        .header("Accept", "application/json")
        .send()
        .await
        .map_err(|error| api_error(StatusCode::BAD_GATEWAY, format!("技能市场连接失败: {error}")))?;
    let status = response.status();
    let body = response.json::<Value>().await.map_err(|error| {
        api_error(StatusCode::BAD_GATEWAY, format!("技能市场返回数据无效: {error}"))
    })?;
    if !status.is_success() {
        let message = body
            .get("error")
            .and_then(Value::as_str)
            .unwrap_or("技能市场请求失败");
        return Err(api_error(status, message));
    }
    Ok(body)
}

pub async fn handle_market_list(
    State(state): State<AppState>,
    headers: HeaderMap,
    Query(query): Query<MarketQuery>,
) -> Response {
    if let Err(error) = require_auth(&state, &headers) {
        return error.into_response();
    }
    let limit = query.limit.unwrap_or(24).clamp(1, 50);
    let mut params = vec![
        ("limit", limit.to_string()),
        ("nonSuspiciousOnly", "true".to_string()),
    ];
    if let Some(cursor) = query.cursor.as_deref().filter(|value| !value.trim().is_empty()) {
        params.push(("cursor", cursor.to_string()));
    }
    if let Some(category) = query.category.as_deref().filter(|value| !value.trim().is_empty()) {
        params.push(("category", category.to_string()));
    }
    if let Some(sort) = query.sort.as_deref().filter(|value| !value.trim().is_empty()) {
        params.push(("sort", sort.to_string()));
    }
    let query_string = query_string(&params);
    let path = if let Some(q) = query.q.as_deref().map(str::trim).filter(|value| !value.is_empty()) {
        format!("/search?q={}&{}", urlencoding::encode(q), query_string)
    } else {
        format!("/skills?{query_string}")
    };
    let body = match fetch_json(endpoint(&path)).await {
        Ok(body) => body,
        Err(error) => return error,
    };
    let raw_items = body
        .get("results")
        .or_else(|| body.get("items"))
        .and_then(Value::as_array)
        .cloned()
        .unwrap_or_default();
    let items: Vec<Value> = raw_items.iter().map(normalize_item).collect();
    Json(json!({
        "items": items,
        "nextCursor": body.get("nextCursor").cloned().unwrap_or(Value::Null),
        "source": "clawhub",
        "offline": false,
    }))
    .into_response()
}

pub async fn handle_market_categories(
    State(state): State<AppState>,
    headers: HeaderMap,
) -> Response {
    if let Err(error) = require_auth(&state, &headers) {
        return error.into_response();
    }
    let body = match fetch_json(endpoint("/skills/-/categories")).await {
        Ok(body) => body,
        Err(error) => return error,
    };
    Json(json!({ "categories": body.get("categories").cloned().unwrap_or_else(|| json!([])) }))
        .into_response()
}

pub async fn handle_market_detail(
    State(state): State<AppState>,
    headers: HeaderMap,
    Query(query): Query<MarketSkillBody>,
) -> Response {
    if let Err(error) = require_auth(&state, &headers) {
        return error.into_response();
    }
    let slug = query.slug.trim();
    if slug.is_empty() || slug.contains('/') || slug.contains('\\') || slug.contains("..") {
        return api_error(StatusCode::BAD_REQUEST, "技能 slug 无效");
    }
    let mut detail_query = vec![("slug", slug.to_string())];
    if let Some(owner) = query.owner_handle.as_deref().filter(|value| !value.trim().is_empty()) {
        detail_query.push(("ownerHandle", owner.trim().to_string()));
    }
    let detail_url = format!("{}?{}", endpoint(&format!("/skills/{}", urlencoding::encode(slug))), query_string(&detail_query));
    let body = match fetch_json(detail_url).await {
        Ok(body) => body,
        Err(error) => return error,
    };
    let item = normalize_item(&body);
    let mut detail = body.clone();
    if let Some(detail_object) = detail.as_object_mut() {
        if let Some(skill) = body.get("skill") {
            for (target, source) in [
                ("summary", skill.get("summary").cloned()),
                ("description", skill.get("description").cloned()),
                ("readme", skill.get("description").cloned()),
            ] {
                if !detail_object.contains_key(target) {
                    if let Some(value) = source {
                        detail_object.insert(target.to_string(), value);
                    }
                }
            }
        }
    }
    Json(json!({ "item": item, "detail": detail })).into_response()
}

pub async fn handle_market_icons(
    State(state): State<AppState>,
    headers: HeaderMap,
    Json(body): Json<MarketIconsBody>,
) -> Response {
    if let Err(error) = require_auth(&state, &headers) {
        return error.into_response();
    }
    let mut keys: Vec<(String, String, String)> = Vec::new();
    let mut seen: HashSet<String> = HashSet::new();
    for entry in body.items.into_iter().take(MARKET_ICON_BATCH_LIMIT) {
        let slug = entry.slug.trim().to_string();
        if slug.is_empty() || slug.contains('/') || slug.contains('\\') || slug.contains("..") {
            continue;
        }
        let owner = entry.owner_handle.unwrap_or_default().trim().to_string();
        let key = format!("{owner}:{slug}");
        if !seen.insert(key.clone()) {
            continue;
        }
        keys.push((key, slug, owner));
    }
    let mut icons = serde_json::Map::new();
    let mut pending: Vec<(String, String, String)> = Vec::new();
    for (key, slug, owner) in keys {
        if let Some(cached) = icon_cache_get(&key) {
            icons.insert(key, cached);
        } else {
            pending.push((key, slug, owner));
        }
    }
    if !pending.is_empty() {
        let results = futures_util::stream::iter(pending.into_iter().map(|(key, slug, owner)| async move {
            let mut params = vec![("slug", slug.clone())];
            if !owner.is_empty() {
                params.push(("ownerHandle", owner.clone()));
            }
            let url = format!(
                "{}?{}",
                endpoint(&format!("/skills/{}", urlencoding::encode(&slug))),
                query_string(&params)
            );
            let fetched = tokio::time::timeout(Duration::from_secs(12), fetch_json(url)).await;
            match fetched {
                Ok(Ok(body)) => {
                    let item = normalize_item(&body);
                    let entry = json!({
                        "slug": slug,
                        "ownerHandle": owner,
                        "icon": item.get("icon").cloned().unwrap_or(Value::Null),
                        "iconProxy": item.get("iconProxy").cloned().unwrap_or(Value::Null),
                        "iconName": item.get("iconName").cloned().unwrap_or(Value::Null),
                        "ownerImage": item.get("ownerImage").cloned().unwrap_or(Value::Null),
                        "ownerImageProxy": item.get("ownerImageProxy").cloned().unwrap_or(Value::Null),
                    });
                    Some((key, entry))
                }
                _ => None,
            }
        }))
        .buffer_unordered(MARKET_ICON_FETCH_CONCURRENCY)
        .collect::<Vec<_>>()
        .await;
        for (key, entry) in results.into_iter().flatten() {
            icons.insert(key.clone(), entry.clone());
            icon_cache_set(key, entry);
        }
    }
    Json(json!({ "icons": icons })).into_response()
}

pub async fn handle_market_icon(
    State(state): State<AppState>,
    headers: HeaderMap,
    Query(query): Query<MarketIconQuery>,
) -> Response {
    if let Err(error) = require_auth(&state, &headers) {
        return error.into_response();
    }
    let Some(raw) = query.url.as_deref().map(str::trim).filter(|value| !value.is_empty()) else {
        return api_error(StatusCode::BAD_REQUEST, "url is required");
    };
    let Some(parsed) = allowed_skill_icon_url(raw) else {
        return api_error(StatusCode::FORBIDDEN, "unsupported icon url");
    };
    let response = match market_client()
        .get(parsed)
        .header("Accept", "image/*")
        .header("Referer", "https://clawhub.ai/")
        .send()
        .await
    {
        Ok(response) => response,
        Err(error) => {
            return api_error(
                StatusCode::BAD_GATEWAY,
                format!("技能图标加载失败: {error}"),
            );
        }
    };
    if !response.status().is_success() {
        return api_error(
            StatusCode::BAD_GATEWAY,
            format!("技能图标加载失败: HTTP {}", response.status()),
        );
    }
    let content_type = response
        .headers()
        .get(reqwest::header::CONTENT_TYPE)
        .and_then(|value| value.to_str().ok())
        .unwrap_or("image/png")
        .to_string();
    if !content_type.to_ascii_lowercase().starts_with("image/") {
        return api_error(StatusCode::UNSUPPORTED_MEDIA_TYPE, "icon response is not an image");
    }
    if response
        .content_length()
        .is_some_and(|length| length > MAX_SKILL_ICON_BYTES)
    {
        return api_error(StatusCode::PAYLOAD_TOO_LARGE, "icon is too large");
    }
    let bytes = match response.bytes().await {
        Ok(bytes) if bytes.len() as u64 <= MAX_SKILL_ICON_BYTES => bytes,
        Ok(_) => return api_error(StatusCode::PAYLOAD_TOO_LARGE, "icon is too large"),
        Err(error) => {
            return api_error(
                StatusCode::BAD_GATEWAY,
                format!("技能图标加载失败: {error}"),
            );
        }
    };
    (
        [
            (axum::http::header::CONTENT_TYPE, content_type),
            (
                axum::http::header::CACHE_CONTROL,
                "public, max-age=86400".to_string(),
            ),
        ],
        bytes,
    )
        .into_response()
}

pub async fn handle_market_stage(
    State(state): State<AppState>,
    headers: HeaderMap,
    Json(body): Json<MarketSkillBody>,
) -> Response {
    if let Err(error) = require_auth(&state, &headers) {
        return error.into_response();
    }
    let slug = body.slug.trim();
    if slug.is_empty() || slug.contains('/') || slug.contains('\\') || slug.contains("..") {
        return api_error(StatusCode::BAD_REQUEST, "技能 slug 无效");
    }
    let mut params = vec![("slug", slug.to_string())];
    if let Some(version) = body.version.as_deref().filter(|value| !value.trim().is_empty()) {
        params.push(("version", version.to_string()));
    }
    if let Some(tag) = body.tag.as_deref().filter(|value| !value.trim().is_empty()) {
        params.push(("tag", tag.to_string()));
    }
    if let Some(owner) = body.owner_handle.as_deref().filter(|value| !value.trim().is_empty()) {
        params.push(("ownerHandle", owner.trim().to_string()));
    }
    let url = format!("{}?{}", endpoint("/download"), query_string(&params));
    let response = match market_client()
        .get(&url)
        .header("Accept", "application/zip, application/json")
        .send()
        .await
    {
        Ok(response) => response,
        Err(error) => return api_error(StatusCode::BAD_GATEWAY, format!("技能下载失败: {error}")),
    };
    let status = response.status();
    if !status.is_success() {
        return api_error(status, format!("技能下载失败: HTTP {status}"));
    }
    let content_type = response
        .headers()
        .get(reqwest::header::CONTENT_TYPE)
        .and_then(|value| value.to_str().ok())
        .unwrap_or_default()
        .to_string();
    if response.content_length().is_some_and(|length| length > MAX_ARCHIVE_BYTES) {
        return api_error(StatusCode::PAYLOAD_TOO_LARGE, "技能压缩包超过 50 MB 限制");
    }
    let mut bytes = Vec::new();
    let mut stream = response.bytes_stream();
    while let Some(chunk) = stream.next().await {
        let chunk = match chunk {
            Ok(chunk) => chunk,
            Err(error) => return api_error(StatusCode::BAD_GATEWAY, format!("技能下载不完整: {error}")),
        };
        if bytes.len().saturating_add(chunk.len()) as u64 > MAX_ARCHIVE_BYTES {
            return api_error(StatusCode::PAYLOAD_TOO_LARGE, "技能压缩包超过 50 MB 限制");
        }
        bytes.extend_from_slice(&chunk);
    }
    if content_type.contains("application/json") || bytes.starts_with(b"{") {
        return api_error(
            StatusCode::BAD_GATEWAY,
            "该技能由 GitHub 托管，市场没有可暂存的 ZIP 下载文件；请在 ClawHub 查看其来源并使用上传技能安装。",
        );
    }
    match super::skills_center::stage_archive_bytes(&bytes) {
        Ok(payload) => Json(payload).into_response(),
        Err(error) => api_error(StatusCode::BAD_REQUEST, format!("技能暂存失败: {error:#}")),
    }
}

fn query_string(params: &[(impl AsRef<str>, String)]) -> String {
    params
        .iter()
        .map(|(key, value)| format!("{}={}", key.as_ref(), urlencoding::encode(value)))
        .collect::<Vec<_>>()
        .join("&")
}
