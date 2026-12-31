// SPDX-License-Identifier: MIT
// Copyright (c) 2025-2026 SenWeaver
// Licensed under the MIT License.

use axum::{
    body::Bytes,
    extract::{Query, State},
    http::{HeaderMap, StatusCode},
    response::{IntoResponse, Json, Response},
};
use reqwest::Url;
use serde::Deserialize;
use serde_json::{json, Value};
use sha2::{Digest, Sha256};
use super::super::api::require_auth;
use super::super::AppState;
use super::api_error;
use crate::services::governance::credential_vault::{init_credential_vault, try_get_credential_vault, CredentialKind};

const TOKEN_NAME: &str = "plugin_market_bearer";
const MAX_MARKET_BODY: usize = 2 * 1024 * 1024;
const MAX_PLUGIN_ARCHIVE: usize = 512 * 1024 * 1024;

#[derive(Debug, Deserialize, Default)]
#[serde(rename_all = "camelCase", default)]
pub struct MarketConfigBody {
    pub base_url: Option<String>,
    pub bearer_token: Option<String>,
}

#[derive(Debug, Deserialize, Default)]
#[serde(rename_all = "camelCase", default)]
pub struct MarketListQuery {
    pub q: Option<String>,
    pub category: Option<String>,
    pub page: Option<u32>,
    pub page_size: Option<u16>,
}

#[derive(Debug, Deserialize, Default)]
#[serde(rename_all = "camelCase", default)]
pub struct MarketItemQuery {
    pub id: Option<String>,
    pub version: Option<String>,
}

fn vault(state: &AppState) -> Result<std::sync::Arc<crate::services::governance::credential_vault::CredentialVault>, Response> {
    if let Some(vault) = try_get_credential_vault() {
        return Ok(vault);
    }
    let config = state.config.lock().clone();
    let anchor = if config.workspace_dir.as_os_str().is_empty() { std::env::current_dir().unwrap_or_else(|_| std::path::PathBuf::from(".")) } else { config.workspace_dir };
    init_credential_vault(&anchor).map_err(|error| api_error(StatusCode::INTERNAL_SERVER_ERROR, format!("凭据库不可用: {error}")))
}

fn config_path() -> std::path::PathBuf {
    crate::config::schema::resolved_sen_dir_sync().join("plugin-market.json")
}

fn read_config() -> Result<Value, Response> {
    let path = config_path();
    if !path.exists() { return Ok(json!({"baseUrl":""})); }
    let metadata = std::fs::symlink_metadata(&path).map_err(|error| api_error(StatusCode::INTERNAL_SERVER_ERROR, error.to_string()))?;
    if !metadata.is_file() || metadata.len() > 16 * 1024 { return Err(api_error(StatusCode::BAD_REQUEST, "插件市场设置文件无效")); }
    let value = serde_json::from_slice(&std::fs::read(path).map_err(|error| api_error(StatusCode::INTERNAL_SERVER_ERROR, error.to_string()))?).map_err(|error| api_error(StatusCode::BAD_REQUEST, error.to_string()))?;
    Ok(value)
}

fn validate_base(raw: &str) -> Result<Url, Response> {
    let url = Url::parse(raw.trim()).map_err(|_| api_error(StatusCode::BAD_REQUEST, "市场地址无效"))?;
    if url.scheme() != "https" || url.host_str().is_none() || !url.username().is_empty() || url.password().is_some() || url.query().is_some() || url.fragment().is_some() {
        return Err(api_error(StatusCode::BAD_REQUEST, "市场地址必须是无凭据的 HTTPS 基址"));
    }
    Ok(url)
}

pub async fn handle_config_get(State(state): State<AppState>, headers: HeaderMap) -> Response {
    if let Err(error) = require_auth(&state, &headers) { return error.into_response(); }
    let config = match read_config() { Ok(value) => value, Err(error) => return error };
    let configured = try_get_credential_vault().and_then(|vault| vault.get(TOKEN_NAME)).is_some();
    let mut output = config;
    output["tokenConfigured"] = json!(configured);
    Json(output).into_response()
}

pub async fn handle_config_put(State(state): State<AppState>, headers: HeaderMap, Json(body): Json<MarketConfigBody>) -> Response {
    if let Err(error) = require_auth(&state, &headers) { return error.into_response(); }
    let base = body.base_url.unwrap_or_default().trim().to_string();
    if !base.is_empty() { if let Err(error) = validate_base(&base) { return error; } }
    if body.bearer_token.as_ref().is_some_and(|token| token.len() > 8192 || token.chars().any(char::is_control)) { return api_error(StatusCode::BAD_REQUEST, "Bearer Token 格式无效或过长"); }
    let vault = match vault(&state) { Ok(vault) => vault, Err(error) => return error };
    if let Some(token) = body.bearer_token {
        if token.trim().is_empty() { let _ = vault.delete(TOKEN_NAME); }
        else if let Err(error) = vault.put(TOKEN_NAME, CredentialKind::Token, token.trim()) { return api_error(StatusCode::BAD_REQUEST, error.to_string()); }
    }
    let path = config_path();
    if let Some(parent) = path.parent() { if let Err(error) = std::fs::create_dir_all(parent) { return api_error(StatusCode::INTERNAL_SERVER_ERROR, error.to_string()); } }
    let bytes = match serde_json::to_vec_pretty(&json!({"baseUrl":base})) { Ok(bytes) => bytes, Err(error) => return api_error(StatusCode::INTERNAL_SERVER_ERROR, error.to_string()) };
    if let Err(error) = crate::util::atomic_write(&path, &bytes) { return api_error(StatusCode::INTERNAL_SERVER_ERROR, error.to_string()); }
    Json(json!({"baseUrl":base,"tokenConfigured":vault.get(TOKEN_NAME).is_some()})).into_response()
}

fn market_client() -> reqwest::Client {
    crate::services::proxy::runtime::ProxyRuntime::global().build_client_with_timeouts("plugins.market", 45, 15)
}

async fn base_and_token(state: &AppState) -> Result<(Url, String), Response> {
    let config = read_config()?;
    let base = config.get("baseUrl").and_then(Value::as_str).unwrap_or_default();
    let base = validate_base(base)?;
    let vault = vault(state)?;
    let token = vault.get(TOKEN_NAME).filter(|value| !value.trim().is_empty()).ok_or_else(|| api_error(StatusCode::UNAUTHORIZED, "请先配置插件市场 Bearer Token"))?;
    Ok((base, token))
}

async fn get_json(state: &AppState, path: &str) -> Result<Value, Response> {
    let (base, token) = base_and_token(state).await?;
    let url = base.join(path).map_err(|error| api_error(StatusCode::BAD_REQUEST, error.to_string()))?;
    let response = market_client().get(url).bearer_auth(token).header(reqwest::header::ACCEPT, "application/json").send().await.map_err(|error| api_error(StatusCode::BAD_GATEWAY, format!("插件市场连接失败: {error}")))?;
    let status = response.status();
    let bytes = response.bytes().await.map_err(|error| api_error(StatusCode::BAD_GATEWAY, error.to_string()))?;
    if bytes.len() > MAX_MARKET_BODY { return Err(api_error(StatusCode::PAYLOAD_TOO_LARGE, "插件市场响应超限")); }
    if !status.is_success() { return Err(api_error(StatusCode::BAD_GATEWAY, format!("插件市场返回 HTTP {status}"))); }
    serde_json::from_slice(&bytes).map_err(|error| api_error(StatusCode::BAD_GATEWAY, format!("插件市场 JSON 无效: {error}")))
}

pub async fn handle_list(State(state): State<AppState>, headers: HeaderMap, Query(query): Query<MarketListQuery>) -> Response {
    if let Err(error) = require_auth(&state, &headers) { return error.into_response(); }
    let page = query.page.unwrap_or(1).clamp(1, 1_000_000);
    let page_size = query.page_size.unwrap_or(24).clamp(1, 50);
    let mut url = format!("v1/plugins?page={page}&pageSize={page_size}");
    if let Some(value) = query.q.filter(|value| !value.trim().is_empty()) { url.push_str("&q="); url.push_str(&urlencoding::encode(value.trim())); }
    if let Some(value) = query.category.filter(|value| !value.trim().is_empty()) { url.push_str("&category="); url.push_str(&urlencoding::encode(value.trim())); }
    match get_json(&state, &url).await { Ok(mut value) => { if !value.is_object() { return api_error(StatusCode::BAD_GATEWAY, "插件市场列表结构无效"); } value["page"] = json!(page); value["pageSize"] = json!(page_size); value["source"] = json!("configured"); Json(value).into_response() }, Err(error) => error }
}

pub async fn handle_detail(State(state): State<AppState>, headers: HeaderMap, Query(query): Query<MarketItemQuery>) -> Response {
    if let Err(error) = require_auth(&state, &headers) { return error.into_response(); }
    let Some(id) = query.id.filter(|id| !id.trim().is_empty() && id.len() <= 256 && id.bytes().all(|byte| byte.is_ascii_alphanumeric() || b"-_.@".contains(&byte))) else { return api_error(StatusCode::BAD_REQUEST, "插件 ID 无效"); };
    match get_json(&state, &format!("v1/plugins/{}", urlencoding::encode(&id))).await { Ok(value) => Json(value).into_response(), Err(error) => error }
}

pub async fn handle_versions(State(state): State<AppState>, headers: HeaderMap, Query(query): Query<MarketItemQuery>) -> Response {
    if let Err(error) = require_auth(&state, &headers) { return error.into_response(); }
    let Some(id) = query.id.filter(|id| !id.trim().is_empty() && id.len() <= 256 && id.bytes().all(|byte| byte.is_ascii_alphanumeric() || b"-_.@".contains(&byte))) else { return api_error(StatusCode::BAD_REQUEST, "插件 ID 无效"); };
    match get_json(&state, &format!("v1/plugins/{}/versions", urlencoding::encode(&id))).await { Ok(value) => Json(value).into_response(), Err(error) => error }
}

pub async fn handle_download(State(state): State<AppState>, headers: HeaderMap, Query(query): Query<MarketItemQuery>) -> Response {
    if let Err(error) = require_auth(&state, &headers) { return error.into_response(); }
    let Some(id) = query.id.filter(|id| !id.trim().is_empty() && id.len() <= 256 && id.bytes().all(|byte| byte.is_ascii_alphanumeric() || b"-_.@".contains(&byte))) else { return api_error(StatusCode::BAD_REQUEST, "插件 ID 无效"); };
    let Some(version) = query.version.filter(|version| !version.trim().is_empty() && version.len() <= 128 && version.bytes().all(|byte| byte.is_ascii_alphanumeric() || b".+-_".contains(&byte))) else { return api_error(StatusCode::BAD_REQUEST, "插件版本无效"); };
    let metadata = match get_json(&state, &format!("v1/plugins/{}/versions/{}", urlencoding::encode(&id), urlencoding::encode(&version))).await { Ok(value) => value, Err(error) => return error };
    let Some(raw_url) = metadata.get("downloadUrl").and_then(Value::as_str) else { return api_error(StatusCode::BAD_GATEWAY, "市场版本缺少 downloadUrl"); };
    let Some(expected) = metadata.get("sha256").and_then(Value::as_str).filter(|value| value.len() == 64 && value.bytes().all(|byte| byte.is_ascii_hexdigit())) else { return api_error(StatusCode::BAD_GATEWAY, "市场版本 SHA-256 无效"); };
    let (base, token) = match base_and_token(&state).await { Ok(value) => value, Err(error) => return error };
    let download_url = match Url::parse(raw_url) { Ok(url) if url.scheme() == "https" && url.host_str() == base.host_str() && url.port_or_known_default() == base.port_or_known_default() => url, _ => return api_error(StatusCode::FORBIDDEN, "插件下载地址必须使用配置的 HTTPS 市场域名") };
    let response = match market_client().get(download_url).bearer_auth(token).send().await { Ok(response) if response.status().is_success() => response, Ok(response) => return api_error(StatusCode::BAD_GATEWAY, format!("插件归档下载失败: HTTP {}", response.status())), Err(error) => return api_error(StatusCode::BAD_GATEWAY, error.to_string()) };
    if response.content_length().is_some_and(|length| length > MAX_PLUGIN_ARCHIVE as u64) { return api_error(StatusCode::PAYLOAD_TOO_LARGE, "插件归档超过 512 MiB"); }
    let bytes = match response.bytes().await { Ok(bytes) if bytes.len() <= MAX_PLUGIN_ARCHIVE => bytes, Ok(_) => return api_error(StatusCode::PAYLOAD_TOO_LARGE, "插件归档超过 512 MiB"), Err(error) => return api_error(StatusCode::BAD_GATEWAY, error.to_string()) };
    let actual = format!("{:x}", Sha256::digest(&bytes));
    if !actual.eq_ignore_ascii_case(expected) { return api_error(StatusCode::BAD_GATEWAY, "插件归档 SHA-256 校验失败"); }
    let mut response = ([(axum::http::header::CONTENT_TYPE, "application/gzip"), (axum::http::header::CACHE_CONTROL, "no-store")], Bytes::from(bytes)).into_response();
    if let Ok(value) = axum::http::HeaderValue::from_str(expected) {
        response.headers_mut().insert("x-content-sha256", value);
    }
    response
}
