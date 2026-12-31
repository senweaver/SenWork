// SPDX-License-Identifier: MIT
// Copyright (c) 2025-2026 SenWeaver
// Licensed under the MIT License.

use std::path::{Path as FsPath, PathBuf};

use axum::{
    body::Bytes,
    extract::{Path, Query, State},
    http::{HeaderMap, StatusCode},
    response::{IntoResponse, Json, Response},
};
use serde::Deserialize;
use serde_json::json;

use super::super::api::require_auth;
use super::super::artifact_preview;
use super::super::AppState;
use super::api_error;
use crate::library::preview::Preview;
use crate::library::{ImportOptions, ItemPatch, LibraryItem, LibraryStore, ListQuery};

#[derive(Debug, Default, Deserialize)]
#[serde(rename_all = "camelCase", default)]
pub struct DeleteQuery {
    pub remove_file: bool,
}

#[derive(Debug, Default, Deserialize)]
#[serde(rename_all = "camelCase", default)]
pub struct OpenBody {
    pub reveal: bool,
}

#[derive(Debug, Default, Deserialize)]
#[serde(rename_all = "camelCase", default)]
pub struct ImportBody {
    pub paths: Vec<String>,
    pub collection_id: Option<String>,
    pub project_id: Option<String>,
    pub tags: Vec<String>,
}

#[derive(Debug, Default, Deserialize)]
#[serde(rename_all = "camelCase", default)]
pub struct UploadQuery {
    pub name: String,
    pub collection_id: Option<String>,
    pub project_id: Option<String>,
}

#[derive(Debug, Default, Deserialize)]
#[serde(rename_all = "camelCase", default)]
pub struct CollectionBody {
    pub name: Option<String>,
    pub description: Option<String>,
}

#[derive(Debug, Default, Deserialize)]
#[serde(rename_all = "camelCase", default)]
pub struct CollectionItemsBody {
    pub item_ids: Vec<String>,
    pub remove: bool,
}

fn unavailable() -> Response {
    api_error(StatusCode::SERVICE_UNAVAILABLE, "the library is unavailable")
}

fn failure(error: anyhow::Error) -> Response {
    let message = format!("{error:#}");
    let status = if message.contains("not found") {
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
        .map_err(|error| anyhow::anyhow!("library task failed: {error}"))?
}

fn file_url(path: &FsPath) -> Option<String> {
    let parent = path.parent()?;
    let name = path.file_name()?.to_str()?;
    let base = artifact_preview::grant_directory(parent)?;
    Some(format!("{base}{}", urlencoding::encode(name)))
}

fn item_or_404(store: &LibraryStore, id: &str) -> anyhow::Result<LibraryItem> {
    store
        .get(id)
        .ok_or_else(|| anyhow::anyhow!("library item `{id}` not found"))
}

pub async fn handle_library_items(
    State(state): State<AppState>,
    headers: HeaderMap,
    Query(query): Query<ListQuery>,
) -> Response {
    if let Err(e) = require_auth(&state, &headers) {
        return e.into_response();
    }
    let Some(store) = crate::library::global() else {
        return unavailable();
    };
    match blocking(move || Ok(store.list(&query))).await {
        Ok((items, total)) => Json(json!({ "items": items, "total": total })).into_response(),
        Err(error) => failure(error),
    }
}

pub async fn handle_library_overview(State(state): State<AppState>, headers: HeaderMap) -> Response {
    if let Err(e) = require_auth(&state, &headers) {
        return e.into_response();
    }
    let Some(store) = crate::library::global() else {
        return unavailable();
    };
    match blocking(move || Ok((store.kind_counts(), store.tags(), store.collections()))).await {
        Ok((kinds, tags, collections)) => {
            let kinds: Vec<_> = kinds
                .into_iter()
                .map(|(kind, count)| json!({ "kind": kind, "count": count }))
                .collect();
            let tags: Vec<_> = tags
                .into_iter()
                .map(|(tag, count)| json!({ "tag": tag, "count": count }))
                .collect();
            Json(json!({ "kinds": kinds, "tags": tags, "collections": collections })).into_response()
        }
        Err(error) => failure(error),
    }
}

pub async fn handle_library_item_get(
    State(state): State<AppState>,
    headers: HeaderMap,
    Path(id): Path<String>,
) -> Response {
    if let Err(e) = require_auth(&state, &headers) {
        return e.into_response();
    }
    let Some(store) = crate::library::global() else {
        return unavailable();
    };
    match blocking(move || item_or_404(&store, &id)).await {
        Ok(item) => Json(json!({ "item": item })).into_response(),
        Err(error) => failure(error),
    }
}

pub async fn handle_library_item_patch(
    State(state): State<AppState>,
    headers: HeaderMap,
    Path(id): Path<String>,
    Json(patch): Json<ItemPatch>,
) -> Response {
    if let Err(e) = require_auth(&state, &headers) {
        return e.into_response();
    }
    let Some(store) = crate::library::global() else {
        return unavailable();
    };
    match blocking(move || store.update(&id, patch)).await {
        Ok(item) => Json(json!({ "item": item })).into_response(),
        Err(error) => failure(error),
    }
}

pub async fn handle_library_item_delete(
    State(state): State<AppState>,
    headers: HeaderMap,
    Path(id): Path<String>,
    Query(query): Query<DeleteQuery>,
) -> Response {
    if let Err(e) = require_auth(&state, &headers) {
        return e.into_response();
    }
    let Some(store) = crate::library::global() else {
        return unavailable();
    };
    match blocking(move || store.delete(&id, query.remove_file)).await {
        Ok(()) => Json(json!({ "ok": true })).into_response(),
        Err(error) => failure(error),
    }
}

pub async fn handle_library_item_preview(
    State(state): State<AppState>,
    headers: HeaderMap,
    Path(id): Path<String>,
) -> Response {
    if let Err(e) = require_auth(&state, &headers) {
        return e.into_response();
    }
    let Some(store) = crate::library::global() else {
        return unavailable();
    };
    let computed = blocking(move || {
        let item = item_or_404(&store, &id)?;
        let path = PathBuf::from(&item.path);
        let url = item.exists.then(|| file_url(&path)).flatten();
        let mut preview = crate::library::preview::preview_item(&item);
        let asset_base = match &preview {
            Preview::Deck { .. } => item
                .deck_dir
                .as_deref()
                .and_then(|dir| artifact_preview::grant_directory(FsPath::new(dir))),
            _ => None,
        };
        if let Preview::Web { url: web_url, html } = &mut preview {
            if url.is_some() {
                *web_url = url.clone();
                *html = None;
            }
        }
        Ok((item, preview, url, asset_base))
    })
    .await;
    match computed {
        Ok((item, preview, url, asset_base)) => Json(json!({
            "item": item,
            "preview": preview,
            "url": url,
            "assetBase": asset_base,
        }))
        .into_response(),
        Err(error) => failure(error),
    }
}

pub async fn handle_library_item_url(
    State(state): State<AppState>,
    headers: HeaderMap,
    Path(id): Path<String>,
) -> Response {
    if let Err(e) = require_auth(&state, &headers) {
        return e.into_response();
    }
    let Some(store) = crate::library::global() else {
        return unavailable();
    };
    match blocking(move || {
        let item = item_or_404(&store, &id)?;
        file_url(FsPath::new(&item.path))
            .ok_or_else(|| anyhow::anyhow!("the file for `{id}` is not available (not found)"))
    })
    .await
    {
        Ok(url) => Json(json!({ "url": url })).into_response(),
        Err(error) => failure(error),
    }
}

fn launch(path: &FsPath, reveal: bool) -> anyhow::Result<()> {
    let target = if reveal && cfg!(target_os = "linux") {
        path.parent().unwrap_or(path).to_path_buf()
    } else {
        path.to_path_buf()
    };
    let mut command = if cfg!(windows) {
        let mut cmd = crate::util::hidden_sync_command("explorer.exe");
        if reveal {
            cmd.arg(format!("/select,{}", target.display()));
        } else {
            cmd.arg(&target);
        }
        cmd
    } else if cfg!(target_os = "macos") {
        let mut cmd = crate::util::hidden_sync_command("open");
        if reveal {
            cmd.arg("-R");
        }
        cmd.arg(&target);
        cmd
    } else {
        let mut cmd = crate::util::hidden_sync_command("xdg-open");
        cmd.arg(&target);
        cmd
    };
    command
        .spawn()
        .map(|_| ())
        .map_err(|error| anyhow::anyhow!("cannot open {}: {error}", target.display()))
}

pub async fn handle_library_item_open(
    State(state): State<AppState>,
    headers: HeaderMap,
    Path(id): Path<String>,
    Json(body): Json<OpenBody>,
) -> Response {
    if let Err(e) = require_auth(&state, &headers) {
        return e.into_response();
    }
    let Some(store) = crate::library::global() else {
        return unavailable();
    };
    match blocking(move || {
        let item = item_or_404(&store, &id)?;
        if !item.exists {
            anyhow::bail!("the file for `{id}` was moved or deleted (not found)");
        }
        launch(FsPath::new(&item.path), body.reveal)
    })
    .await
    {
        Ok(()) => Json(json!({ "ok": true })).into_response(),
        Err(error) => failure(error),
    }
}

pub async fn handle_library_import(
    State(state): State<AppState>,
    headers: HeaderMap,
    Json(body): Json<ImportBody>,
) -> Response {
    if let Err(e) = require_auth(&state, &headers) {
        return e.into_response();
    }
    if body.paths.is_empty() {
        return api_error(StatusCode::BAD_REQUEST, "no files to import");
    }
    let Some(store) = crate::library::global() else {
        return unavailable();
    };
    let imported = blocking(move || {
        let mut items: Vec<LibraryItem> = Vec::new();
        let mut errors: Vec<serde_json::Value> = Vec::new();
        for raw in &body.paths {
            let path = PathBuf::from(raw.trim());
            let options = ImportOptions {
                tags: body.tags.clone(),
                collection_id: body.collection_id.clone(),
                project_id: body.project_id.clone(),
                ..ImportOptions::default()
            };
            match store.import_file(&path, options) {
                Ok(item) => items.push(item),
                Err(error) => errors.push(json!({ "path": raw, "error": format!("{error:#}") })),
            }
        }
        Ok((items, errors))
    })
    .await;
    match imported {
        Ok((items, errors)) => Json(json!({ "items": items, "errors": errors })).into_response(),
        Err(error) => failure(error),
    }
}

pub async fn handle_library_upload(
    State(state): State<AppState>,
    headers: HeaderMap,
    Query(query): Query<UploadQuery>,
    body: Bytes,
) -> Response {
    if let Err(e) = require_auth(&state, &headers) {
        return e.into_response();
    }
    if query.name.trim().is_empty() {
        return api_error(StatusCode::BAD_REQUEST, "file name is required");
    }
    if body.is_empty() {
        return api_error(StatusCode::BAD_REQUEST, "the uploaded file is empty");
    }
    let Some(store) = crate::library::global() else {
        return unavailable();
    };
    match blocking(move || {
        store.import_bytes(
            &query.name,
            &body,
            ImportOptions {
                collection_id: query.collection_id,
                project_id: query.project_id,
                ..ImportOptions::default()
            },
        )
    })
    .await
    {
        Ok(item) => Json(json!({ "item": item })).into_response(),
        Err(error) => failure(error),
    }
}

pub async fn handle_library_collections(State(state): State<AppState>, headers: HeaderMap) -> Response {
    if let Err(e) = require_auth(&state, &headers) {
        return e.into_response();
    }
    let Some(store) = crate::library::global() else {
        return unavailable();
    };
    match blocking(move || Ok(store.collections())).await {
        Ok(collections) => Json(json!({ "collections": collections })).into_response(),
        Err(error) => failure(error),
    }
}

pub async fn handle_library_collection_create(
    State(state): State<AppState>,
    headers: HeaderMap,
    Json(body): Json<CollectionBody>,
) -> Response {
    if let Err(e) = require_auth(&state, &headers) {
        return e.into_response();
    }
    let Some(store) = crate::library::global() else {
        return unavailable();
    };
    match blocking(move || {
        store.create_collection(
            body.name.as_deref().unwrap_or_default(),
            body.description.as_deref().unwrap_or_default(),
        )
    })
    .await
    {
        Ok(collection) => Json(json!({ "collection": collection })).into_response(),
        Err(error) => failure(error),
    }
}

pub async fn handle_library_collection_update(
    State(state): State<AppState>,
    headers: HeaderMap,
    Path(id): Path<String>,
    Json(body): Json<CollectionBody>,
) -> Response {
    if let Err(e) = require_auth(&state, &headers) {
        return e.into_response();
    }
    let Some(store) = crate::library::global() else {
        return unavailable();
    };
    match blocking(move || {
        store.update_collection(&id, body.name.as_deref(), body.description.as_deref())
    })
    .await
    {
        Ok(collection) => Json(json!({ "collection": collection })).into_response(),
        Err(error) => failure(error),
    }
}

pub async fn handle_library_collection_delete(
    State(state): State<AppState>,
    headers: HeaderMap,
    Path(id): Path<String>,
) -> Response {
    if let Err(e) = require_auth(&state, &headers) {
        return e.into_response();
    }
    let Some(store) = crate::library::global() else {
        return unavailable();
    };
    match blocking(move || store.delete_collection(&id)).await {
        Ok(()) => Json(json!({ "ok": true })).into_response(),
        Err(error) => failure(error),
    }
}

pub async fn handle_library_collection_items(
    State(state): State<AppState>,
    headers: HeaderMap,
    Path(id): Path<String>,
    Json(body): Json<CollectionItemsBody>,
) -> Response {
    if let Err(e) = require_auth(&state, &headers) {
        return e.into_response();
    }
    let Some(store) = crate::library::global() else {
        return unavailable();
    };
    match blocking(move || {
        if body.remove {
            store.remove_from_collection(&id, &body.item_ids)
        } else {
            store.add_to_collection(&id, &body.item_ids)
        }
    })
    .await
    {
        Ok(()) => Json(json!({ "ok": true })).into_response(),
        Err(error) => failure(error),
    }
}
