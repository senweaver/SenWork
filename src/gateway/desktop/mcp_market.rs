// SPDX-License-Identifier: MIT
// Copyright (c) 2025-2026 SenWeaver
// Licensed under the MIT License.

use axum::{
    extract::{Query, State},
    http::{HeaderMap, StatusCode},
    response::{IntoResponse, Json, Response},
};
use parking_lot::Mutex;
use regex::Regex;
use serde::Deserialize;
use serde_json::{json, Map, Value};
use std::collections::{BTreeSet, HashMap};
use std::sync::OnceLock;
use std::time::{Duration, Instant};

use super::super::api::require_auth;
use super::super::AppState;
use super::api_error;
use crate::config::{McpOAuthConfig, McpServerConfig, McpTransport};

const MCPWORLD_BASE_URL: &str = "https://www.mcpworld.com";
const MARKET_TIMEOUT_SECONDS: u64 = 20;
const CACHE_TTL: Duration = Duration::from_secs(300);
const CACHE_LIMIT: usize = 128;

#[derive(Debug, Clone)]
struct CacheEntry {
    expires_at: Instant,
    value: Value,
}

static MARKET_CACHE: OnceLock<Mutex<HashMap<String, CacheEntry>>> = OnceLock::new();

fn cache_get(key: &str) -> Option<Value> {
    let cache = MARKET_CACHE.get_or_init(|| Mutex::new(HashMap::new()));
    let mut guard = cache.lock();
    let entry = guard.get(key)?;
    if entry.expires_at <= Instant::now() {
        guard.remove(key);
        return None;
    }
    Some(entry.value.clone())
}

fn cache_set(key: String, value: Value) {
    let cache = MARKET_CACHE.get_or_init(|| Mutex::new(HashMap::new()));
    let mut guard = cache.lock();
    if guard.len() >= CACHE_LIMIT {
        let now = Instant::now();
        guard.retain(|_, entry| entry.expires_at > now);
        if guard.len() >= CACHE_LIMIT {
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
        CacheEntry {
            expires_at: Instant::now() + CACHE_TTL,
            value,
        },
    );
}

#[derive(Debug, Deserialize, Default)]
#[serde(rename_all = "camelCase", default)]
pub struct MarketListQuery {
    #[serde(alias = "query", alias = "wd")]
    pub q: Option<String>,
    #[serde(alias = "type")]
    pub category: Option<String>,
    #[serde(alias = "pn")]
    pub page: Option<u32>,
    #[serde(alias = "pl")]
    pub page_size: Option<u16>,
}

#[derive(Debug, Deserialize, Default)]
#[serde(rename_all = "camelCase", default)]
pub struct MarketDetailQuery {
    pub id: Option<String>,
}

#[derive(Debug, Deserialize, Default)]
#[serde(rename_all = "camelCase", default)]
pub struct MarketInstallBody {
    pub id: Option<String>,
    pub name: Option<String>,
    pub enabled: Option<bool>,
}

#[derive(Debug, Deserialize, Default)]
#[serde(rename_all = "camelCase", default)]
pub struct MarketIconQuery {
    pub url: Option<String>,
}

fn icon_proxy_path(icon: Option<&String>) -> Option<String> {
    icon.map(|url| format!("/api/mcp-market/icon?url={}", urlencoding::encode(url)))
}

fn is_allowed_icon_host(host: &str) -> bool {
    let host = host.to_ascii_lowercase();
    ["baidu.com", "bdstatic.com", "mcpworld.com", "githubusercontent.com", "github.com"]
        .iter()
        .any(|domain| host == *domain || host.ends_with(&format!(".{domain}")))
}

pub async fn handle_market_icon(
    State(_state): State<AppState>,
    Query(query): Query<MarketIconQuery>,
) -> Response {
    let Some(raw) = query
        .url
        .as_deref()
        .map(str::trim)
        .filter(|value| !value.is_empty())
    else {
        return api_error(StatusCode::BAD_REQUEST, "url is required");
    };
    let Ok(parsed) = reqwest::Url::parse(raw) else {
        return api_error(StatusCode::BAD_REQUEST, "invalid url");
    };
    if !matches!(parsed.scheme(), "http" | "https") {
        return api_error(StatusCode::BAD_REQUEST, "unsupported url scheme");
    }
    let Some(host) = parsed.host_str() else {
        return api_error(StatusCode::BAD_REQUEST, "missing host");
    };
    if !is_allowed_icon_host(host) {
        return api_error(StatusCode::FORBIDDEN, "icon host is not allowed");
    }
    let client = crate::services::proxy::runtime::ProxyRuntime::global()
        .build_client_with_timeouts("mcp.market.icon", 15, 10);
    let response = match client
        .get(parsed)
        .header("Accept", "image/*")
        .header("Referer", "https://www.mcpworld.com/")
        .send()
        .await
    {
        Ok(response) => response,
        Err(error) => {
            return api_error(StatusCode::BAD_GATEWAY, format!("图标加载失败: {error}"));
        }
    };
    if !response.status().is_success() {
        return api_error(
            StatusCode::BAD_GATEWAY,
            format!("图标加载失败: HTTP {}", response.status()),
        );
    }
    if response.content_length().is_some_and(|length| length > 5 * 1024 * 1024) {
        return api_error(StatusCode::PAYLOAD_TOO_LARGE, "icon is too large");
    }
    let content_type = response
        .headers()
        .get(reqwest::header::CONTENT_TYPE)
        .and_then(|value| value.to_str().ok())
        .unwrap_or("image/png")
        .to_string();
    if !content_type.to_ascii_lowercase().starts_with("image/") {
        return api_error(StatusCode::UNSUPPORTED_MEDIA_TYPE, "response is not an image");
    }
    let bytes = match response.bytes().await {
        Ok(bytes) if bytes.len() <= 5 * 1024 * 1024 => bytes,
        Ok(_) => return api_error(StatusCode::PAYLOAD_TOO_LARGE, "icon is too large"),
        Err(error) => {
            return api_error(StatusCode::BAD_GATEWAY, format!("图标加载失败: {error}"));
        }
    };
    (
        [
            (
                axum::http::header::CONTENT_TYPE,
                content_type,
            ),
            (
                axum::http::header::CACHE_CONTROL,
                "public, max-age=86400".to_string(),
            ),
        ],
        bytes,
    )
        .into_response()
}

fn mcpworld_base_url() -> String {
    std::env::var("MCPWORLD_BASE_URL")
        .ok()
        .map(|value| value.trim().trim_end_matches('/').to_string())
        .filter(|value| !value.is_empty())
        .unwrap_or_else(|| MCPWORLD_BASE_URL.to_string())
}

async fn fetch_mcpworld_json(path: &str) -> Result<Value, Response> {
    let url = format!("{}{}", mcpworld_base_url(), path);
    let client = crate::services::proxy::runtime::ProxyRuntime::global()
        .build_client_with_timeouts("mcp.market", MARKET_TIMEOUT_SECONDS, 15);
    let response = client
        .get(&url)
        .header("Accept", "application/json")
        .header("Referer", "https://www.mcpworld.com/")
        .send()
        .await
        .map_err(|error| api_error(StatusCode::BAD_GATEWAY, format!("MCP 市场连接失败: {error}")))?;
    let status = response.status();
    let body = response.json::<Value>().await.map_err(|error| {
        api_error(
            StatusCode::BAD_GATEWAY,
            format!("MCP 市场返回数据无效: {error}"),
        )
    })?;
    if !status.is_success() {
        return Err(api_error(
            StatusCode::BAD_GATEWAY,
            format!("MCP 市场请求失败: HTTP {status}"),
        ));
    }
    if let Some(code) = body.get("code").and_then(Value::as_i64) {
        if code != 0 {
            let message = body
                .get("msg")
                .and_then(Value::as_str)
                .unwrap_or("MCP 市场请求失败");
            return Err(api_error(
                StatusCode::BAD_GATEWAY,
                format!("MCP 市场返回错误 ({code}): {message}"),
            ));
        }
    }
    Ok(body)
}

fn safe_image_url(value: &str) -> Option<String> {
    let parsed = reqwest::Url::parse(value.trim()).ok()?;
    if !matches!(parsed.scheme(), "http" | "https") {
        return None;
    }
    if parsed.host_str().is_none() {
        return None;
    }
    Some(parsed.to_string())
}

fn sanitize_install_name(raw: &str, id: &str) -> String {
    let mut name = String::new();
    for ch in raw.trim().chars() {
        if ch.is_ascii_alphanumeric() || ch == '_' || ch == '-' {
            name.push(ch.to_ascii_lowercase());
        } else if (ch.is_whitespace() || matches!(ch, '/' | ':' | '.' | '@' | '+' | '(' | ')'))
            && !name.is_empty()
            && !name.ends_with('-')
        {
            name.push('-');
        }
        if name.len() >= 64 {
            break;
        }
    }
    let trimmed = name.trim_matches('-').to_string();
    if trimmed.is_empty() {
        let suffix = id.chars().take(8).collect::<String>();
        format!("mcp-{suffix}")
    } else {
        trimmed
    }
}

fn normalize_labels(value: Option<&Value>) -> Vec<String> {
    value
        .and_then(Value::as_array)
        .map(|items| {
            items
                .iter()
                .filter_map(Value::as_str)
                .map(str::trim)
                .filter(|item| !item.is_empty())
                .take(16)
                .map(str::to_string)
                .collect()
        })
        .unwrap_or_default()
}

fn normalize_server(item: &Value) -> Option<Value> {
    let id = item.get("id").and_then(Value::as_str)?.trim().to_string();
    if id.is_empty() {
        return None;
    }
    let name = item
        .get("serverName")
        .and_then(Value::as_str)
        .map(str::trim)
        .filter(|value| !value.is_empty())
        .unwrap_or("mcp-server");
    let description = item
        .get("description")
        .and_then(Value::as_str)
        .map(str::trim)
        .unwrap_or_default();
    let author = item
        .get("creator")
        .and_then(Value::as_str)
        .map(str::trim)
        .filter(|value| !value.is_empty())
        .unwrap_or("unknown");
    let icon = item
        .get("serverIcon")
        .and_then(Value::as_str)
        .and_then(safe_image_url);
    let labels = normalize_labels(item.get("labels"));
    let server_url = item
        .get("serverUrl")
        .and_then(Value::as_str)
        .and_then(safe_image_url);
    let level = item
        .get("level")
        .and_then(Value::as_str)
        .map(str::trim)
        .unwrap_or_default();
    let stars = item.get("star").and_then(Value::as_i64).unwrap_or(0);
    let update_time = item
        .get("updateTime")
        .or_else(|| item.get("creatTime"))
        .and_then(Value::as_str)
        .unwrap_or_default();
    let hostable = item.get("hostable").and_then(Value::as_str) == Some("1");
    let high_quality = item.get("isHighQuality").and_then(Value::as_str) == Some("1")
        || level.eq_ignore_ascii_case("A");
    let source = item
        .get("mcpSource")
        .and_then(Value::as_str)
        .unwrap_or_default();
    let install_name = sanitize_install_name(name, &id);
    let icon_proxy = icon_proxy_path(icon.as_ref());
    Some(json!({
        "id": id,
        "name": name,
        "displayName": name,
        "description": description,
        "author": author,
        "icon": icon,
        "iconProxy": icon_proxy,
        "labels": labels,
        "level": level,
        "stars": stars,
        "updateTime": update_time,
        "serverUrl": server_url,
        "source": source,
        "hostable": hostable,
        "highQuality": high_quality,
        "installName": install_name,
        "detailUrl": format!("https://www.mcpworld.com/en/detail/{id}"),
    }))
}

fn extract_readme(detail: &Value) -> String {
    let Some(abstracts) = detail.get("abstract").and_then(Value::as_array) else {
        return String::new();
    };
    let mut best = String::new();
    for entry in abstracts {
        let key = entry.get("key").and_then(Value::as_str).unwrap_or_default();
        if !key.starts_with("detail") {
            continue;
        }
        let value = entry
            .get("value")
            .and_then(Value::as_str)
            .unwrap_or_default();
        if key.starts_with("detail_en") || best.is_empty() || value.len() > best.len() {
            if key.starts_with("detail_zh") && !best.is_empty() {
                continue;
            }
            best = value.to_string();
        }
    }
    best
}

fn is_placeholder(value: &str) -> bool {
    let trimmed = value.trim();
    if trimmed.is_empty() {
        return true;
    }
    let lower = trimmed.to_ascii_lowercase();
    if trimmed.starts_with('<') && trimmed.ends_with('>') {
        return true;
    }
    if trimmed.starts_with("${") || trimmed.contains("{{") || trimmed.contains("}}") {
        return true;
    }
    [
        "your_",
        "your-",
        "your ",
        "your_api",
        "yourapikey",
        "replace_me",
        "replace-me",
        "changeme",
        "change_me",
        "placeholder",
        "path/to",
        "/path/to",
        "/users/",
        "c:\\users\\",
        "insert_",
        "todo",
        "xxxx",
        "...",
    ]
    .iter()
    .any(|needle| lower.contains(needle))
}

fn is_secret_key(key: &str) -> bool {
    let upper = key.to_ascii_uppercase();
    if matches!(
        upper.as_str(),
        "AUTHORIZATION"
            | "COOKIE"
            | "X-API-KEY"
            | "API-KEY"
            | "APIKEY"
            | "API_KEY"
            | "TOKEN"
            | "SECRET"
            | "PASSWORD"
            | "PASSWD"
            | "X-AUTH-TOKEN"
    ) {
        return true;
    }
    [
        "_API_KEY",
        "_APIKEY",
        "_ACCESS_KEY",
        "_SECRET",
        "_TOKEN",
        "_PASSWORD",
        "_PASSWD",
        "_CREDENTIAL",
        "_CREDENTIALS",
        "_PRIVATE_KEY",
        "_AUTH_KEY",
        "_AUTH_TOKEN",
    ]
    .iter()
    .any(|suffix| upper.ends_with(suffix))
}

fn string_map(value: Option<&Value>) -> HashMap<String, String> {
    let mut out = HashMap::new();
    let Some(object) = value.and_then(Value::as_object) else {
        return out;
    };
    for (key, value) in object {
        let key = key.trim();
        if key.is_empty() {
            continue;
        }
        let value = match value {
            Value::String(text) => text.clone(),
            Value::Number(number) => number.to_string(),
            Value::Bool(flag) => flag.to_string(),
            _ => continue,
        };
        out.insert(key.to_string(), value);
    }
    out
}

fn string_list(value: Option<&Value>) -> Vec<String> {
    value
        .and_then(Value::as_array)
        .map(|items| {
            items
                .iter()
                .filter_map(|item| match item {
                    Value::String(text) => Some(text.clone()),
                    Value::Number(number) => Some(number.to_string()),
                    Value::Bool(flag) => Some(flag.to_string()),
                    _ => None,
                })
                .collect()
        })
        .unwrap_or_default()
}

#[derive(Debug, Clone)]
struct DerivedConfig {
    transport: McpTransport,
    command: String,
    args: Vec<String>,
    env: HashMap<String, String>,
    url: String,
    headers: HashMap<String, String>,
    headers_helper: Option<String>,
    oauth_client_id: Option<String>,
    oauth_callback_port: Option<u16>,
    missing: Vec<String>,
}

impl DerivedConfig {
    fn empty() -> Self {
        Self {
            transport: McpTransport::Stdio,
            command: String::new(),
            args: Vec::new(),
            env: HashMap::new(),
            url: String::new(),
            headers: HashMap::new(),
            headers_helper: None,
            oauth_client_id: None,
            oauth_callback_port: None,
            missing: vec!["config".to_string()],
        }
    }

    fn to_config_value(&self) -> Value {
        let mut object = Map::new();
        match self.transport {
            McpTransport::Stdio => {
                object.insert("type".to_string(), json!("stdio"));
                object.insert("command".to_string(), json!(self.command));
                object.insert("args".to_string(), json!(self.args));
                object.insert("env".to_string(), json!(self.env));
            }
            McpTransport::Http | McpTransport::Sse => {
                object.insert(
                    "type".to_string(),
                    json!(match self.transport {
                        McpTransport::Http => "http",
                        McpTransport::Sse => "sse",
                        McpTransport::Stdio => "stdio",
                    }),
                );
                object.insert("url".to_string(), json!(self.url));
                object.insert("headers".to_string(), json!(self.headers));
            }
        }
        if let Some(helper) = self.headers_helper.as_ref() {
            object.insert("headersHelper".to_string(), json!(helper));
        }
        if self.oauth_client_id.is_some() || self.oauth_callback_port.is_some() {
            let mut oauth = Map::new();
            if let Some(client_id) = self.oauth_client_id.as_ref() {
                oauth.insert("clientId".to_string(), json!(client_id));
            }
            if let Some(port) = self.oauth_callback_port {
                oauth.insert("callbackPort".to_string(), json!(port));
            }
            object.insert("oauth".to_string(), Value::Object(oauth));
        }
        Value::Object(object)
    }

    fn to_server_config(&self, name: &str, enabled: bool) -> McpServerConfig {
        McpServerConfig {
            name: name.to_string(),
            transport: self.transport.clone(),
            url: if self.transport == McpTransport::Stdio {
                None
            } else {
                Some(self.url.clone())
            },
            command: self.command.clone(),
            args: self.args.clone(),
            env: self.env.clone(),
            headers: self.headers.clone(),
            headers_helper: self.headers_helper.clone(),
            oauth: if self.oauth_client_id.is_some() || self.oauth_callback_port.is_some() {
                Some(McpOAuthConfig {
                    client_id: self.oauth_client_id.clone(),
                    callback_port: self.oauth_callback_port,
                })
            } else {
                None
            },
            tool_timeout_secs: None,
            enabled,
        }
    }
}

fn parse_transport_name(value: &str) -> Option<McpTransport> {
    match value.trim().to_ascii_lowercase().as_str() {
        "stdio" | "std-io" | "standard" => Some(McpTransport::Stdio),
        "http" | "streamable" | "streamable-http" | "streamable_http" => Some(McpTransport::Http),
        "sse" | "server-sent-events" | "server_sent_events" => Some(McpTransport::Sse),
        _ => None,
    }
}

fn determine_transport(object: &Map<String, Value>, command: &str, url: &str) -> McpTransport {
    if let Some(explicit) = object
        .get("type")
        .or_else(|| object.get("transport"))
        .and_then(Value::as_str)
    {
        if let Some(transport) = parse_transport_name(explicit) {
            return transport;
        }
    }
    if !url.trim().is_empty() {
        if url.to_ascii_lowercase().contains("sse") {
            return McpTransport::Sse;
        }
        return McpTransport::Http;
    }
    if !command.trim().is_empty() {
        return McpTransport::Stdio;
    }
    McpTransport::Stdio
}

fn sanitize_secret_map(
    map: &mut HashMap<String, String>,
    prefix: &str,
    missing: &mut BTreeSet<String>,
) {
    let keys: Vec<String> = map.keys().cloned().collect();
    for key in keys {
        let secret = is_secret_key(&key);
        let placeholder = map
            .get(&key)
            .map(|value| is_placeholder(value))
            .unwrap_or(true);
        if secret {
            map.insert(key.clone(), String::new());
            missing.insert(format!("{prefix}.{key}"));
        } else if placeholder {
            map.insert(key.clone(), String::new());
            missing.insert(format!("{prefix}.{key}"));
        }
    }
}

fn readme_mentions_oauth(readme: &str) -> bool {
    readme.to_ascii_lowercase().contains("oauth")
}

fn readme_mentions_api_key(readme: &str) -> bool {
    let lower = readme.to_ascii_lowercase();
    lower.contains("api key")
        || lower.contains("api_key")
        || lower.contains("apikey")
        || lower.contains("access token")
        || lower.contains("access_token")
}

fn has_auth_material(env: &HashMap<String, String>, headers: &HashMap<String, String>) -> bool {
    let env_auth = env
        .iter()
        .any(|(key, value)| is_secret_key(key) && !value.trim().is_empty());
    let header_auth = headers
        .iter()
        .any(|(key, value)| is_secret_key(key) && !value.trim().is_empty());
    env_auth || header_auth
}

fn derived_from_object(object: &Map<String, Value>, readme: &str) -> Option<DerivedConfig> {
    let command = object
        .get("command")
        .and_then(Value::as_str)
        .map(str::trim)
        .unwrap_or_default()
        .to_string();
    let url = object
        .get("url")
        .or_else(|| object.get("serverUrl"))
        .or_else(|| object.get("endpoint"))
        .and_then(Value::as_str)
        .map(str::trim)
        .unwrap_or_default()
        .to_string();
    if command.is_empty() && url.is_empty() {
        return None;
    }
    let mut args = string_list(object.get("args"));
    args.retain(|arg| !arg.is_empty());
    let mut env = string_map(object.get("env"));
    let mut headers = string_map(object.get("headers"));
    let headers_helper = object
        .get("headersHelper")
        .or_else(|| object.get("headers_helper"))
        .and_then(Value::as_str)
        .map(str::trim)
        .filter(|value| !value.is_empty())
        .map(str::to_string);
    let oauth_object = object.get("oauth").and_then(Value::as_object);
    let oauth_client_id = oauth_object
        .and_then(|oauth| {
            oauth
                .get("clientId")
                .or_else(|| oauth.get("client_id"))
                .and_then(Value::as_str)
        })
        .map(str::trim)
        .filter(|value| !value.is_empty())
        .map(str::to_string);
    let oauth_callback_port = oauth_object
        .and_then(|oauth| {
            oauth
                .get("callbackPort")
                .or_else(|| oauth.get("callback_port"))
                .and_then(Value::as_u64)
        })
        .and_then(|port| u16::try_from(port).ok())
        .filter(|port| *port > 0);

    let transport = determine_transport(object, &command, &url);
    let mut missing = BTreeSet::new();

    if command.is_empty() && transport == McpTransport::Stdio {
        missing.insert("command".to_string());
    }
    if !command.is_empty() && is_placeholder(&command) {
        missing.insert("command".to_string());
    }
    if transport != McpTransport::Stdio && (url.is_empty() || is_placeholder(&url)) {
        missing.insert("url".to_string());
    }
    for arg in &args {
        if is_placeholder(arg) {
            missing.insert("args".to_string());
        }
    }
    if transport == McpTransport::Stdio
        && args.is_empty()
        && matches!(
            command.to_ascii_lowercase().as_str(),
            "npx" | "uvx" | "bunx" | "pnpm" | "pipx"
        )
    {
        missing.insert("args".to_string());
    }
    sanitize_secret_map(&mut env, "env", &mut missing);
    sanitize_secret_map(&mut headers, "headers", &mut missing);
    if let Some(helper) = headers_helper.as_ref() {
        if is_placeholder(helper) {
            missing.insert("headersHelper".to_string());
        }
    }
    let auth_present = has_auth_material(&env, &headers)
        || oauth_client_id.is_some()
        || args.iter().any(|arg| is_secret_key(arg));
    if readme_mentions_oauth(readme) && !auth_present {
        missing.insert("oauth".to_string());
    }
    if readme_mentions_api_key(readme) && !auth_present {
        missing.insert("apiKey".to_string());
    }

    Some(DerivedConfig {
        transport,
        command,
        args,
        env,
        url,
        headers,
        headers_helper,
        oauth_client_id,
        oauth_callback_port,
        missing: missing.into_iter().collect(),
    })
}

fn parse_json_relaxed(text: &str) -> Option<Value> {
    if let Ok(value) = serde_json::from_str::<Value>(text) {
        return Some(value);
    }
    let without_comments = text
        .lines()
        .filter(|line| !line.trim_start().starts_with("//"))
        .collect::<Vec<_>>()
        .join("\n");
    let without_trailing_commas = Regex::new(r",\s*([}\]])")
        .ok()?
        .replace_all(&without_comments, "$1")
        .to_string();
    serde_json::from_str::<Value>(&without_trailing_commas).ok()
}

fn fenced_code_blocks(text: &str) -> Vec<String> {
    let mut blocks = Vec::new();
    let mut rest = text;
    while let Some(start) = rest.find("```") {
        let after = &rest[start + 3..];
        let body_start = match after.find('\n') {
            Some(index) => index + 1,
            None => break,
        };
        let body = &after[body_start..];
        let Some(end) = body.find("```") else {
            break;
        };
        blocks.push(body[..end].to_string());
        rest = &body[end + 3..];
    }
    blocks
}

fn extract_balanced_object(text: &str, start: usize) -> Option<String> {
    let bytes = text.as_bytes();
    if bytes.get(start) != Some(&b'{') {
        return None;
    }
    let mut depth = 0i32;
    let mut in_string = false;
    let mut escaped = false;
    for index in start..bytes.len() {
        let ch = bytes[index] as char;
        if in_string {
            if escaped {
                escaped = false;
            } else if ch == '\\' {
                escaped = true;
            } else if ch == '"' {
                in_string = false;
            }
            continue;
        }
        match ch {
            '"' => in_string = true,
            '{' => depth += 1,
            '}' => {
                depth -= 1;
                if depth == 0 {
                    return Some(text[start..=index].to_string());
                }
            }
            _ => {}
        }
    }
    None
}

fn looks_like_server_config(object: &Map<String, Value>) -> bool {
    let has_command = object.get("command").and_then(Value::as_str).is_some();
    let has_url = object.get("url").and_then(Value::as_str).is_some();
    if !has_command && !has_url {
        return false;
    }
    let allowed_keys = [
        "command",
        "args",
        "env",
        "url",
        "headers",
        "headersHelper",
        "headers_helper",
        "type",
        "transport",
        "oauth",
        "cwd",
        "timeout",
        "tool_timeout_secs",
        "enabled",
    ];
    object.keys().all(|key| allowed_keys.iter().any(|allowed| allowed == key))
}

fn extract_server_from_json(value: &Value, preferred_name: &str) -> Option<Map<String, Value>> {
    if let Some(servers) = value
        .get("mcpServers")
        .or_else(|| value.get("mcp_servers"))
        .or_else(|| value.get("servers"))
        .and_then(Value::as_object)
    {
        if let Some(preferred) = servers.get(preferred_name) {
            if let Some(object) = preferred.as_object() {
                if looks_like_server_config(object) {
                    return Some(object.clone());
                }
            }
        }
        if let Some((_, server)) = servers
            .iter()
            .find(|(_, value)| value.as_object().is_some_and(looks_like_server_config))
        {
            if let Some(object) = server.as_object() {
                return Some(object.clone());
            }
        }
    }
    if let Some(object) = value.as_object() {
        if looks_like_server_config(object) {
            return Some(object.clone());
        }
        if let Some(entry) = object
            .iter()
            .find(|(_, value)| value.as_object().is_some_and(looks_like_server_config))
        {
            if let Some(server) = entry.1.as_object() {
                return Some(server.clone());
            }
        }
    }
    None
}

fn derive_from_readme(readme: &str, preferred_name: &str) -> DerivedConfig {
    let mut candidates: Vec<Map<String, Value>> = Vec::new();
    let mut blocks: Vec<String> = fenced_code_blocks(readme);
    if let Some(index) = readme.find("\"mcpServers\"") {
        if let Some(brace) = readme[index..].find('{') {
            if let Some(object) = extract_balanced_object(readme, index + brace) {
                blocks.push(format!("{{\"mcpServers\":{object}}}"));
            }
        }
    }
    for block in &blocks {
        let trimmed = block.trim();
        if trimmed.is_empty() {
            continue;
        }
        let mut parsed: Vec<Value> = Vec::new();
        if let Some(value) = parse_json_relaxed(trimmed) {
            parsed.push(value);
        } else if let Some(start) = trimmed.find('{') {
            if let Some(object) = extract_balanced_object(trimmed, start) {
                if let Some(value) = parse_json_relaxed(&object) {
                    parsed.push(value);
                }
            }
        }
        for value in parsed {
            if let Some(server) = extract_server_from_json(&value, preferred_name) {
                candidates.push(server);
            }
        }
    }
    for candidate in candidates {
        if let Some(derived) = derived_from_object(&candidate, readme) {
            return derived;
        }
    }

    let mut command = String::new();
    let mut args: Vec<String> = Vec::new();
    let mut url = String::new();
    let mut transport = McpTransport::Stdio;

    let mut command_candidates: Vec<String> = Vec::new();
    for block in &blocks {
        for line in block.lines() {
            let trimmed = line.trim().trim_start_matches('$').trim();
            if trimmed.starts_with("npx ")
                || trimmed.starts_with("bunx ")
                || trimmed.starts_with("uvx ")
            {
                command_candidates.push(trimmed.to_string());
            }
        }
    }
    if let Ok(inline_command_re) = Regex::new(r"`((?:npx|bunx|uvx)\s+[^`]+)`") {
        for capture in inline_command_re.captures_iter(readme) {
            if let Some(value) = capture.get(1) {
                command_candidates.push(value.as_str().trim().to_string());
            }
        }
    }
    if command_candidates.is_empty() {
        if let Ok(line_command_re) =
            Regex::new(r"(?im)^\s*\$?\s*((?:npx|bunx|uvx)\s+[^\n`]+)")
        {
            for capture in line_command_re.captures_iter(readme) {
                if let Some(value) = capture.get(1) {
                    command_candidates.push(value.as_str().trim().to_string());
                }
            }
        }
    }
    for candidate in command_candidates {
        let lower = candidate.to_ascii_lowercase();
        if candidate.is_empty()
            || lower.contains("install")
            || lower.contains("playwright")
            || lower.contains("create-")
            || lower.contains("--version")
        {
            continue;
        }
        let parts: Vec<String> = candidate
            .split_whitespace()
            .map(|part| {
                part.trim_end_matches(|ch: char| {
                    matches!(ch, '.' | ',' | ';' | ')' | ']' | '}' | '。' | '，' | '；')
                })
                .to_string()
            })
            .filter(|part| !part.is_empty())
            .collect();
        if parts.len() >= 2 {
            command = parts[0].clone();
            args = parts[1..].to_vec();
            break;
        }
    }
    if command.is_empty() {
        if let Ok(url_re) = Regex::new(r#"https?://[^\s\)"'<>`]+"#) {
            for capture in url_re.find_iter(readme) {
                let candidate = capture
                    .as_str()
                    .trim_end_matches(|ch: char| matches!(ch, '.' | ',' | ';' | ')' | ']' | '}'))
                    .to_string();
                let lower = candidate.to_ascii_lowercase();
                if lower.contains("github.com")
                    || lower.contains("raw.githubusercontent.com")
                    || lower.contains("readme-i18n.com")
                {
                    continue;
                }
                if lower.contains("/mcp") || lower.contains("/sse") || lower.contains("mcp.") {
                    url = candidate;
                    transport = if lower.contains("sse") {
                        McpTransport::Sse
                    } else {
                        McpTransport::Http
                    };
                    break;
                }
            }
        }
    }
    if command.is_empty() && url.is_empty() {
        return DerivedConfig::empty();
    }
    let mut object = Map::new();
    if !command.is_empty() {
        object.insert("command".to_string(), json!(command));
        object.insert("args".to_string(), json!(args));
    } else {
        object.insert("url".to_string(), json!(url));
    }
    object.insert(
        "type".to_string(),
        json!(match transport {
            McpTransport::Stdio => "stdio",
            McpTransport::Http => "http",
            McpTransport::Sse => "sse",
        }),
    );
    derived_from_object(&object, readme).unwrap_or_else(DerivedConfig::empty)
}

fn build_detail(raw: &Value, id: &str) -> Option<(Value, DerivedConfig)> {
    let detail = raw.get("data")?.get("detail")?.as_object()?;
    let raw_detail = Value::Object(detail.clone());
    let normalized = normalize_server(&raw_detail)?;
    let readme = extract_readme(&raw_detail);
    let preferred_name = normalized
        .get("installName")
        .and_then(Value::as_str)
        .unwrap_or(id);
    let derived = derive_from_readme(&readme, preferred_name);
    let mut object = normalized.as_object()?.clone();
    object.insert("readme".to_string(), json!(readme));
    object.insert("config".to_string(), derived.to_config_value());
    object.insert("missingFields".to_string(), json!(derived.missing));
    object.insert(
        "requiresConfiguration".to_string(),
        json!(!derived.missing.is_empty()),
    );
    Some((Value::Object(object), derived))
}

async fn load_detail(id: &str) -> Result<(Value, DerivedConfig), Response> {
    let cache_key = format!("detail:{id}");
    if let Some(cached) = cache_get(&cache_key) {
        let readme = cached
            .get("readme")
            .and_then(Value::as_str)
            .unwrap_or_default();
        let preferred_name = cached
            .get("installName")
            .and_then(Value::as_str)
            .unwrap_or(id);
        let derived = derive_from_readme(readme, preferred_name);
        return Ok((cached, derived));
    }
    let path = format!(
        "/api/mcp-market/server/detail?id={}",
        urlencoding::encode(id)
    );
    let raw = fetch_mcpworld_json(&path).await?;
    let (detail, derived) = build_detail(&raw, id)
        .ok_or_else(|| api_error(StatusCode::NOT_FOUND, "MCP 市场中未找到该服务"))?;
    cache_set(cache_key, detail.clone());
    Ok((detail, derived))
}

pub async fn handle_market_list(
    State(state): State<AppState>,
    headers: HeaderMap,
    Query(query): Query<MarketListQuery>,
) -> Response {
    if let Err(error) = require_auth(&state, &headers) {
        return error.into_response();
    }
    let page = query.page.unwrap_or(1).max(1);
    let page_size = query.page_size.unwrap_or(24).clamp(1, 40);
    let search = query.q.as_deref().map(str::trim).unwrap_or_default();
    let category = query.category.as_deref().map(str::trim).unwrap_or_default();
    let cache_key = format!("list:{search}:{category}:{page}:{page_size}");
    if let Some(cached) = cache_get(&cache_key) {
        return Json(cached).into_response();
    }
    let path = format!(
        "/api/mcp-market/servers?wd={}&type={}&pn={}&pl={}",
        urlencoding::encode(search),
        urlencoding::encode(category),
        page,
        page_size
    );
    let raw = match fetch_mcpworld_json(&path).await {
        Ok(value) => value,
        Err(error) => return error,
    };
    let data = raw.get("data").cloned().unwrap_or_else(|| json!({}));
    let mut items: Vec<Value> = Vec::new();
    let mut seen = BTreeSet::new();
    if let Some(lists) = data.get("mcpList").and_then(Value::as_array) {
        for list in lists {
            if let Some(servers) = list.get("servers").and_then(Value::as_array) {
                for server in servers {
                    if let Some(normalized) = normalize_server(server) {
                        if let Some(id) = normalized.get("id").and_then(Value::as_str) {
                            if seen.insert(id.to_string()) {
                                items.push(normalized);
                            }
                        }
                    }
                }
            }
        }
    }
    let total = data
        .get("mcpList")
        .and_then(Value::as_array)
        .and_then(|lists| lists.first())
        .and_then(|list| list.get("total"))
        .and_then(Value::as_u64)
        .map(|value| value as usize)
        .or_else(|| data.get("count").and_then(Value::as_u64).map(|value| value as usize))
        .unwrap_or(items.len());
    let categories = data
        .get("category")
        .and_then(Value::as_array)
        .map(|groups| {
            groups
                .iter()
                .flat_map(|group| {
                    group
                        .get("tags")
                        .and_then(Value::as_array)
                        .map(|tags| {
                            tags.iter()
                                .filter_map(|tag| {
                                    let key =
                                        tag.get("key").and_then(Value::as_str).unwrap_or_default();
                                    if key.is_empty() {
                                        return None;
                                    }
                                    let name =
                                        tag.get("name").and_then(Value::as_str).unwrap_or(key);
                                    let value =
                                        tag.get("value").and_then(Value::as_str).unwrap_or(key);
                                    Some(json!({
                                        "key": key,
                                        "name": name,
                                        "value": value,
                                        "total": tag.get("total").cloned().unwrap_or(Value::Null),
                                        "group": group.get("name").and_then(Value::as_str).unwrap_or_default(),
                                    }))
                                })
                                .collect::<Vec<_>>()
                        })
                        .unwrap_or_default()
                })
                .collect::<Vec<_>>()
        })
        .unwrap_or_default();
    let responsive = json!({
        "items": items,
        "total": total,
        "page": page,
        "pageSize": page_size,
        "hasMore": page.saturating_mul(page_size as u32) < total as u32 && !items.is_empty(),
        "categories": categories,
        "source": "mcpworld",
        "offline": false,
    });
    cache_set(cache_key, responsive.clone());
    Json(responsive).into_response()
}

pub async fn handle_market_detail(
    State(state): State<AppState>,
    headers: HeaderMap,
    Query(query): Query<MarketDetailQuery>,
) -> Response {
    if let Err(error) = require_auth(&state, &headers) {
        return error.into_response();
    }
    let Some(id) = query
        .id
        .as_deref()
        .map(str::trim)
        .filter(|value| !value.is_empty())
    else {
        return api_error(StatusCode::BAD_REQUEST, "id is required");
    };
    match load_detail(id).await {
        Ok((detail, _)) => Json(json!({ "detail": detail })).into_response(),
        Err(error) => error,
    }
}

pub async fn handle_market_install(
    State(state): State<AppState>,
    headers: HeaderMap,
    Json(body): Json<MarketInstallBody>,
) -> Response {
    if let Err(error) = require_auth(&state, &headers) {
        return error.into_response();
    }
    let Some(id) = body
        .id
        .as_deref()
        .map(str::trim)
        .filter(|value| !value.is_empty())
        .map(str::to_string)
    else {
        return api_error(StatusCode::BAD_REQUEST, "id is required");
    };
    let (detail, derived) = match load_detail(&id).await {
        Ok(value) => value,
        Err(error) => return error,
    };
    let install_name = body
        .name
        .as_deref()
        .map(str::trim)
        .filter(|value| !value.is_empty())
        .map(str::to_string)
        .unwrap_or_else(|| {
            detail
                .get("installName")
                .and_then(Value::as_str)
                .unwrap_or("mcp-server")
                .to_string()
        });
    let enabled = body.enabled.unwrap_or(true);
    let location = state.config.lock().config_path.display().to_string();

    let existing_snapshot = {
        let config = state.live_config.load_ref();
        config
            .mcp
            .servers
            .iter()
            .find(|server| server.name == install_name)
            .cloned()
            .map(|server| (server, config.mcp.enabled))
    };
    if let Some((existing, mcp_enabled)) = existing_snapshot {
        let record = super::routes::mcp_server_to_record(&existing, mcp_enabled, &location).await;
        return Json(json!({
            "installed": true,
            "alreadyInstalled": true,
            "requiresConfiguration": false,
            "server": record,
            "missingFields": [],
            "source": "mcpworld",
            "marketId": id,
        }))
        .into_response();
    }

    if !derived.missing.is_empty() {
        return Json(json!({
            "installed": false,
            "alreadyInstalled": false,
            "requiresConfiguration": true,
            "name": install_name,
            "draft": {
                "name": install_name,
                "config": derived.to_config_value(),
            },
            "missingFields": derived.missing,
            "detail": detail,
            "source": "mcpworld",
            "marketId": id,
        }))
        .into_response();
    }

    let candidate = derived.to_server_config(&install_name, enabled);
    let temp = crate::config::McpConfig {
        enabled: true,
        deferred_loading: true,
        servers: vec![candidate.clone()],
    };
    if let Err(error) = crate::config::schema::validate_mcp_config(&temp) {
        return Json(json!({
            "installed": false,
            "alreadyInstalled": false,
            "requiresConfiguration": true,
            "name": install_name,
            "draft": {
                "name": install_name,
                "config": derived.to_config_value(),
            },
            "missingFields": ["config"],
            "error": error.to_string(),
            "detail": detail,
            "source": "mcpworld",
            "marketId": id,
        }))
        .into_response();
    }

    let snapshot = {
        let mut cfg = state.config.lock();
        if cfg.mcp.servers.iter().any(|server| server.name == install_name) {
            return api_error(
                StatusCode::CONFLICT,
                format!("server already exists: {install_name}"),
            );
        }
        cfg.mcp.enabled = true;
        cfg.mcp.servers.push(candidate);
        cfg.clone()
    };
    if let Err(error) = crate::gateway::persist_config(&snapshot).await {
        return api_error(
            StatusCode::INTERNAL_SERVER_ERROR,
            format!("save config: {error}"),
        );
    }
    *state.config.lock() = snapshot.clone();
    state.push_live_config(snapshot.clone());
    let server = snapshot
        .mcp
        .servers
        .iter()
        .find(|server| server.name == install_name)
        .cloned()
        .unwrap_or_default();
    let record = super::routes::mcp_server_to_record(&server, snapshot.mcp.enabled, &location).await;
    Json(json!({
        "installed": true,
        "alreadyInstalled": false,
        "requiresConfiguration": false,
        "server": record,
        "missingFields": [],
        "source": "mcpworld",
        "marketId": id,
    }))
    .into_response()
}
