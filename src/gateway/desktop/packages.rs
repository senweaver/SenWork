// SPDX-License-Identifier: MIT
// Copyright (c) 2025-2026 SenWeaver
// Licensed under the MIT License.

use std::path::PathBuf;

use axum::{
    body::{Body, Bytes},
    extract::{Path, State},
    http::{header, HeaderMap, HeaderValue, StatusCode},
    response::{IntoResponse, Json, Response},
};
use serde::Deserialize;
use serde_json::json;

use super::super::api::require_auth;
use super::super::AppState;
use super::api_error;
use crate::packages::{ConflictMode, PackageKind};

#[derive(Deserialize)]
#[serde(deny_unknown_fields)]
pub struct PublishBody {
    kind: PackageKind,
    id: String,
}

#[derive(Deserialize)]
#[serde(rename_all = "camelCase", deny_unknown_fields)]
pub struct ReceiveBody {
    staging_id: String,
}

pub async fn handle_shares(State(state): State<AppState>, headers: HeaderMap) -> Response {
    if let Err(e) = require_auth(&state, &headers) {
        return e.into_response();
    }
    match blocking(crate::packages::shares::list).await {
        Ok(shares) => Json(json!({ "shares": shares })).into_response(),
        Err(error) => failure(error),
    }
}

pub async fn handle_share_publish(
    State(state): State<AppState>,
    headers: HeaderMap,
    Json(body): Json<PublishBody>,
) -> Response {
    if let Err(e) = require_auth(&state, &headers) {
        return e.into_response();
    }
    match blocking(move || crate::packages::shares::publish(body.kind, &body.id)).await {
        Ok(share) => Json(share).into_response(),
        Err(error) => failure(error),
    }
}

pub async fn handle_share_receive(
    State(state): State<AppState>,
    headers: HeaderMap,
    Json(body): Json<ReceiveBody>,
) -> Response {
    if let Err(e) = require_auth(&state, &headers) {
        return e.into_response();
    }
    match blocking(move || crate::packages::shares::receive(&body.staging_id)).await {
        Ok(share) => Json(share).into_response(),
        Err(error) => failure(error),
    }
}

pub async fn handle_share_inspect(
    State(state): State<AppState>,
    headers: HeaderMap,
    Path(id): Path<String>,
) -> Response {
    if let Err(e) = require_auth(&state, &headers) {
        return e.into_response();
    }
    match blocking(move || crate::packages::shares::inspect(&id)).await {
        Ok(report) => Json(json!({ "report": report })).into_response(),
        Err(error) => failure(error),
    }
}

pub async fn handle_share_download(
    State(state): State<AppState>,
    headers: HeaderMap,
    Path(id): Path<String>,
) -> Response {
    if let Err(e) = require_auth(&state, &headers) {
        return e.into_response();
    }
    match blocking(move || crate::packages::shares::download(&id)).await {
        Ok(bytes) => {
            let mut response = download("snapshot.senpkg", bytes);
            response.headers_mut().insert(header::CACHE_CONTROL, HeaderValue::from_static("no-store"));
            response
        }
        Err(error) => failure(error),
    }
}

pub async fn handle_share_delete(
    State(state): State<AppState>,
    headers: HeaderMap,
    Path(id): Path<String>,
) -> Response {
    if let Err(e) = require_auth(&state, &headers) {
        return e.into_response();
    }
    match blocking(move || crate::packages::shares::delete(&id)).await {
        Ok(()) => Json(json!({ "ok": true })).into_response(),
        Err(error) => failure(error),
    }
}

#[derive(Debug, Default, Deserialize)]
#[serde(rename_all = "camelCase", default)]
pub struct ExportBody {
    pub kind: String,
    pub id: String,
    pub path: Option<String>,
}

#[derive(Debug, Default, Deserialize)]
#[serde(rename_all = "camelCase", default)]
pub struct InspectFileBody {
    pub path: String,
}

#[derive(Debug, Default, Deserialize)]
#[serde(rename_all = "camelCase", default)]
pub struct InstallBody {
    pub staging_id: String,
    pub conflict: ConflictMode,
}

enum Exported {
    Saved {
        file_name: String,
        path: String,
        size: usize,
    },
    Download {
        file_name: String,
        bytes: Vec<u8>,
    },
}

fn failure(error: anyhow::Error) -> Response {
    let message = format!("{error:#}");
    let status = if message.contains("not found") || message.contains("expired") {
        StatusCode::NOT_FOUND
    } else {
        StatusCode::BAD_REQUEST
    };
    api_error(status, message)
}

async fn blocking<T: Send + 'static>(
    job: impl FnOnce() -> anyhow::Result<T> + Send + 'static,
) -> anyhow::Result<T> {
    tokio::task::spawn_blocking(job)
        .await
        .map_err(|error| anyhow::anyhow!("package task failed: {error}"))?
}

pub async fn handle_package_export(
    State(state): State<AppState>,
    headers: HeaderMap,
    Json(body): Json<ExportBody>,
) -> Response {
    if let Err(e) = require_auth(&state, &headers) {
        return e.into_response();
    }
    let Some(kind) = PackageKind::parse(&body.kind) else {
        return api_error(StatusCode::BAD_REQUEST, format!("unknown package kind `{}`", body.kind));
    };
    let target = body
        .path
        .as_deref()
        .map(str::trim)
        .filter(|path| !path.is_empty())
        .map(PathBuf::from);
    let id = body.id.clone();
    let exported = blocking(move || {
        let (file_name, bytes) = crate::packages::export(kind, &id)?;
        let Some(target) = target else {
            return Ok(Exported::Download { file_name, bytes });
        };
        let destination = if target.is_dir() {
            target.join(&file_name)
        } else {
            target
        };
        if let Some(parent) = destination.parent() {
            std::fs::create_dir_all(parent)?;
        }
        std::fs::write(&destination, &bytes)?;
        Ok(Exported::Saved {
            file_name,
            path: destination.to_string_lossy().into_owned(),
            size: bytes.len(),
        })
    })
    .await;
    match exported {
        Ok(Exported::Saved {
            file_name,
            path,
            size,
        }) => Json(json!({ "ok": true, "fileName": file_name, "path": path, "size": size }))
            .into_response(),
        Ok(Exported::Download { file_name, bytes }) => download(&file_name, bytes),
        Err(error) => failure(error),
    }
}

fn download(file_name: &str, bytes: Vec<u8>) -> Response {
    let mut response = Response::new(Body::from(bytes));
    let out = response.headers_mut();
    out.insert(header::CONTENT_TYPE, HeaderValue::from_static("application/zip"));
    let disposition = format!(
        "attachment; filename=\"package.senpkg\"; filename*=UTF-8''{}",
        urlencoding::encode(file_name)
    );
    if let Ok(value) = HeaderValue::from_str(&disposition) {
        out.insert(header::CONTENT_DISPOSITION, value);
    }
    response
}

pub async fn handle_package_inspect(
    State(state): State<AppState>,
    headers: HeaderMap,
    body: Bytes,
) -> Response {
    if let Err(e) = require_auth(&state, &headers) {
        return e.into_response();
    }
    if body.is_empty() {
        return api_error(StatusCode::BAD_REQUEST, "the package file is empty");
    }
    match blocking(move || crate::packages::inspect(&body)).await {
        Ok(report) => Json(json!({ "report": report })).into_response(),
        Err(error) => failure(error),
    }
}

pub async fn handle_package_inspect_file(
    State(state): State<AppState>,
    headers: HeaderMap,
    Json(body): Json<InspectFileBody>,
) -> Response {
    if let Err(e) = require_auth(&state, &headers) {
        return e.into_response();
    }
    let path = PathBuf::from(body.path.trim());
    match blocking(move || {
        let size = std::fs::metadata(&path)
            .map_err(|error| anyhow::anyhow!("cannot read {}: {error}", path.display()))?
            .len();
        if size > crate::packages::format::MAX_PACKAGE_BYTES {
            anyhow::bail!("package is too large");
        }
        use std::io::Read;
        let mut bytes = Vec::new();
        std::fs::File::open(&path)?
            .take(crate::packages::format::MAX_PACKAGE_BYTES + 1)
            .read_to_end(&mut bytes)?;
        crate::packages::inspect(&bytes)
    })
    .await
    {
        Ok(report) => Json(json!({ "report": report })).into_response(),
        Err(error) => failure(error),
    }
}

pub async fn handle_package_install(
    State(state): State<AppState>,
    headers: HeaderMap,
    Json(body): Json<InstallBody>,
) -> Response {
    if let Err(e) = require_auth(&state, &headers) {
        return e.into_response();
    }
    match blocking(move || crate::packages::install(&body.staging_id, body.conflict)).await {
        Ok(outcome) => Json(json!({ "outcome": outcome })).into_response(),
        Err(error) => failure(error),
    }
}

pub async fn handle_package_discard(
    State(state): State<AppState>,
    headers: HeaderMap,
    Path(staging_id): Path<String>,
) -> Response {
    if let Err(e) = require_auth(&state, &headers) {
        return e.into_response();
    }
    crate::packages::discard_staging(&staging_id);
    Json(json!({ "ok": true })).into_response()
}
