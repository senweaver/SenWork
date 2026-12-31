// SPDX-License-Identifier: MIT
// Copyright (c) 2025-2026 SenWeaver
// Licensed under the MIT License.

use std::path::PathBuf;

use axum::{
    body::Bytes,
    extract::{Path, Query, State},
    http::{HeaderMap, StatusCode},
    response::{IntoResponse, Json, Response},
};
use serde::Deserialize;
use serde_json::json;

use super::super::api::require_auth;
use super::super::AppState;
use super::api_error;
use crate::knowledge_base::KnowledgeBasePatch;

#[derive(Debug, Default, Deserialize)]
#[serde(rename_all = "camelCase", default)]
pub struct CreateBody {
    pub name: String,
    pub description: String,
}

#[derive(Debug, Default, Deserialize)]
#[serde(rename_all = "camelCase", default)]
pub struct AddPathsBody {
    pub paths: Vec<String>,
}

#[derive(Debug, Default, Deserialize)]
#[serde(rename_all = "camelCase", default)]
pub struct AddLinksBody {
    pub urls: Vec<String>,
}

#[derive(Debug, Default, Deserialize)]
#[serde(rename_all = "camelCase", default)]
pub struct UploadQuery {
    pub name: String,
}

#[derive(Debug, Default, Deserialize)]
#[serde(rename_all = "camelCase", default)]
pub struct SearchBody {
    pub query: String,
    pub ids: Vec<String>,
    pub limit: Option<usize>,
}

#[derive(Debug, Default, Deserialize)]
#[serde(rename_all = "camelCase", default)]
pub struct ChunksQuery {
    pub limit: Option<usize>,
}

#[derive(Debug, Default, Deserialize)]
#[serde(rename_all = "camelCase", default)]
pub struct EmbeddingSettingsBody {
    pub provider_id: Option<String>,
    pub model: Option<String>,
    pub dimensions: Option<usize>,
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
        .map_err(|error| anyhow::anyhow!("knowledge base task failed: {error}"))?
}

fn detail(id: &str) -> anyhow::Result<serde_json::Value> {
    let manager = crate::knowledge_base::global();
    let summary = manager
        .summary(id)
        .ok_or_else(|| anyhow::anyhow!("knowledge base `{id}` not found"))?;
    let documents = manager.documents(id)?;
    Ok(json!({ "knowledgeBase": summary, "documents": documents }))
}

fn embedding_settings_payload(state: &AppState) -> serde_json::Value {
    let manager = crate::knowledge_base::global();
    let status = manager.embedding_status();
    let preference = manager.embedding_preference();
    let config = state.live_config.load_ref();
    let options = crate::knowledge_base::embedding::collect_options(&config);
    let provider_id = status.provider_id.clone();
    let provider = status.provider.clone();
    let model = status.model.clone();
    let dimensions = status.dimensions;
    let source = status.source.clone();
    let auto = preference.is_auto();
    json!({
        "providerId": provider_id,
        "provider": provider,
        "model": model,
        "dimensions": dimensions,
        "auto": auto,
        "source": source,
        "preference": {
            "providerId": preference.provider_id,
            "model": preference.model,
            "dimensions": preference.dimensions,
        },
        "status": status,
        "options": options,
    })
}

pub async fn handle_kb_embedding_get(State(state): State<AppState>, headers: HeaderMap) -> Response {
    if let Err(e) = require_auth(&state, &headers) {
        return e.into_response();
    }
    Json(embedding_settings_payload(&state)).into_response()
}

pub async fn handle_kb_embedding_put(
    State(state): State<AppState>,
    headers: HeaderMap,
    Json(body): Json<EmbeddingSettingsBody>,
) -> Response {
    if let Err(e) = require_auth(&state, &headers) {
        return e.into_response();
    }
    let provider_id = body
        .provider_id
        .map(|value| value.trim().to_string())
        .filter(|value| !value.is_empty() && !value.eq_ignore_ascii_case("auto"));
    let model = body
        .model
        .map(|value| value.trim().to_string())
        .filter(|value| !value.is_empty());
    let dimensions = body.dimensions.filter(|value| *value > 0);
    if let Some(dims) = dimensions {
        if dims > 8192 {
            return api_error(StatusCode::BAD_REQUEST, "dimensions must be between 1 and 8192");
        }
    }
    if provider_id.is_none() && model.is_some() {
        return api_error(
            StatusCode::BAD_REQUEST,
            "select the provider that owns the embedding model",
        );
    }
    let preference = crate::knowledge_base::EmbeddingPreference {
        provider_id,
        model,
        dimensions,
    };
    let config = state.live_config.load_ref();
    if let Err(error) =
        crate::knowledge_base::embedding::validate_web_preference_model(&config, &preference)
    {
        return api_error(StatusCode::BAD_REQUEST, format!("{error:#}"));
    }
    match blocking(move || {
        crate::knowledge_base::global().set_embedding_preference(preference)?;
        Ok(())
    })
    .await
    {
        Ok(()) => Json(embedding_settings_payload(&state)).into_response(),
        Err(error) => failure(error),
    }
}

pub async fn handle_kb_embedding_test(
    State(state): State<AppState>,
    headers: HeaderMap,
    Json(body): Json<EmbeddingSettingsBody>,
) -> Response {
    if let Err(e) = require_auth(&state, &headers) {
        return e.into_response();
    }
    let provider_id = body
        .provider_id
        .map(|value| value.trim().to_string())
        .filter(|value| !value.is_empty() && !value.eq_ignore_ascii_case("auto"));
    let model = body
        .model
        .map(|value| value.trim().to_string())
        .filter(|value| !value.is_empty());
    let dimensions = body.dimensions.filter(|value| *value > 0);
    if let Some(dims) = dimensions {
        if dims > 8192 {
            return api_error(StatusCode::BAD_REQUEST, "dimensions must be between 1 and 8192");
        }
    }
    if provider_id.is_none() && model.is_some() {
        return api_error(
            StatusCode::BAD_REQUEST,
            "select the provider that owns the embedding model",
        );
    }
    let preference = crate::knowledge_base::EmbeddingPreference {
        provider_id,
        model,
        dimensions,
    };
    let config = state.live_config.load_ref();
    if let Err(error) =
        crate::knowledge_base::embedding::validate_web_preference_model(&config, &preference)
    {
        return api_error(StatusCode::BAD_REQUEST, format!("{error:#}"));
    }
    let manager = crate::knowledge_base::global();
    match manager.test_embedding(Some(preference)).await {
        Ok(result) => Json(json!({
            "ok": true,
            "provider": result.provider,
            "model": result.model,
            "dimensions": result.dimensions,
            "latencyMs": result.latency_ms,
            "status": manager.embedding_status(),
        }))
        .into_response(),
        Err(error) => Json(json!({
            "ok": false,
            "error": format!("{error:#}"),
            "status": manager.embedding_status(),
        }))
        .into_response(),
    }
}

pub async fn handle_kb_list(State(state): State<AppState>, headers: HeaderMap) -> Response {
    if let Err(e) = require_auth(&state, &headers) {
        return e.into_response();
    }
    match blocking(|| {
        let manager = crate::knowledge_base::global();
        Ok((manager.list(), manager.embedding_status()))
    })
    .await
    {
        Ok((bases, embedding)) => {
            Json(json!({ "knowledgeBases": bases, "embedding": embedding })).into_response()
        }
        Err(error) => failure(error),
    }
}

pub async fn handle_kb_create(
    State(state): State<AppState>,
    headers: HeaderMap,
    Json(body): Json<CreateBody>,
) -> Response {
    if let Err(e) = require_auth(&state, &headers) {
        return e.into_response();
    }
    match blocking(move || {
        let meta = crate::knowledge_base::global().create(&body.name, &body.description)?;
        detail(&meta.id)
    })
    .await
    {
        Ok(payload) => Json(payload).into_response(),
        Err(error) => failure(error),
    }
}

pub async fn handle_kb_get(
    State(state): State<AppState>,
    headers: HeaderMap,
    Path(id): Path<String>,
) -> Response {
    if let Err(e) = require_auth(&state, &headers) {
        return e.into_response();
    }
    match blocking(move || detail(&id)).await {
        Ok(payload) => Json(payload).into_response(),
        Err(error) => failure(error),
    }
}

pub async fn handle_kb_update(
    State(state): State<AppState>,
    headers: HeaderMap,
    Path(id): Path<String>,
    Json(patch): Json<KnowledgeBasePatch>,
) -> Response {
    if let Err(e) = require_auth(&state, &headers) {
        return e.into_response();
    }
    match blocking(move || {
        crate::knowledge_base::global().update(&id, patch)?;
        detail(&id)
    })
    .await
    {
        Ok(payload) => Json(payload).into_response(),
        Err(error) => failure(error),
    }
}

pub async fn handle_kb_delete(
    State(state): State<AppState>,
    headers: HeaderMap,
    Path(id): Path<String>,
) -> Response {
    if let Err(e) = require_auth(&state, &headers) {
        return e.into_response();
    }
    match blocking(move || crate::knowledge_base::global().delete(&id)).await {
        Ok(()) => Json(json!({ "ok": true })).into_response(),
        Err(error) => failure(error),
    }
}

pub async fn handle_kb_add_paths(
    State(state): State<AppState>,
    headers: HeaderMap,
    Path(id): Path<String>,
    Json(body): Json<AddPathsBody>,
) -> Response {
    if let Err(e) = require_auth(&state, &headers) {
        return e.into_response();
    }
    if body.paths.is_empty() {
        return api_error(StatusCode::BAD_REQUEST, "no files to add");
    }
    match blocking(move || {
        let manager = crate::knowledge_base::global();
        let mut documents = Vec::new();
        let mut errors: Vec<serde_json::Value> = Vec::new();
        for raw in &body.paths {
            let path = PathBuf::from(raw.trim());
            let targets: Vec<PathBuf> = if path.is_dir() {
                crate::experts::walk_files(&path)?
                    .into_iter()
                    .filter(|file| crate::knowledge_base::parse::supported_extension(file))
                    .collect()
            } else {
                vec![path]
            };
            for target in targets {
                match manager.add_file(&id, &target) {
                    Ok(record) => documents.push(record),
                    Err(error) => errors.push(json!({
                        "path": target.to_string_lossy(),
                        "error": format!("{error:#}"),
                    })),
                }
            }
        }
        Ok((documents, errors))
    })
    .await
    {
        Ok((documents, errors)) => {
            Json(json!({ "documents": documents, "errors": errors })).into_response()
        }
        Err(error) => failure(error),
    }
}

pub async fn handle_kb_add_links(
    State(state): State<AppState>,
    headers: HeaderMap,
    Path(id): Path<String>,
    Json(body): Json<AddLinksBody>,
) -> Response {
    if let Err(e) = require_auth(&state, &headers) {
        return e.into_response();
    }
    let urls: Vec<String> = body
        .urls
        .into_iter()
        .map(|value| value.trim().to_string())
        .filter(|value| !value.is_empty())
        .collect();
    if urls.is_empty() {
        return api_error(StatusCode::BAD_REQUEST, "no links to add");
    }
    if urls.len() > 20 {
        return api_error(StatusCode::BAD_REQUEST, "at most 20 links can be added at once");
    }
    if crate::knowledge_base::global().meta(&id).is_none() {
        return failure(anyhow::anyhow!("knowledge base `{id}` not found"));
    }
    let mut documents = Vec::new();
    let mut errors: Vec<serde_json::Value> = Vec::new();
    for url in urls {
        match crate::knowledge_base::web::fetch_page(&url).await {
            Ok(page) => match crate::knowledge_base::global().add_web_page(
                &id, &page.url, &page.title, &page.text,
            ) {
                Ok(record) => documents.push(record),
                Err(error) => errors.push(json!({
                    "url": url,
                    "error": format!("{error:#}"),
                })),
            },
            Err(error) => errors.push(json!({
                "url": url,
                "error": format!("{error:#}"),
            })),
        }
    }
    Json(json!({ "documents": documents, "errors": errors })).into_response()
}

pub async fn handle_kb_upload(
    State(state): State<AppState>,
    headers: HeaderMap,
    Path(id): Path<String>,
    Query(query): Query<UploadQuery>,
    body: Bytes,
) -> Response {
    if let Err(e) = require_auth(&state, &headers) {
        return e.into_response();
    }
    if query.name.trim().is_empty() || body.is_empty() {
        return api_error(StatusCode::BAD_REQUEST, "a non-empty file with a name is required");
    }
    match blocking(move || crate::knowledge_base::global().add_bytes(&id, &query.name, &body)).await
    {
        Ok(document) => Json(json!({ "document": document })).into_response(),
        Err(error) => failure(error),
    }
}

pub async fn handle_kb_document_delete(
    State(state): State<AppState>,
    headers: HeaderMap,
    Path((id, doc_id)): Path<(String, String)>,
) -> Response {
    if let Err(e) = require_auth(&state, &headers) {
        return e.into_response();
    }
    match blocking(move || crate::knowledge_base::global().remove_document(&id, &doc_id)).await {
        Ok(()) => Json(json!({ "ok": true })).into_response(),
        Err(error) => failure(error),
    }
}

pub async fn handle_kb_document_reindex(
    State(state): State<AppState>,
    headers: HeaderMap,
    Path((id, doc_id)): Path<(String, String)>,
) -> Response {
    if let Err(e) = require_auth(&state, &headers) {
        return e.into_response();
    }
    match blocking(move || crate::knowledge_base::global().reindex_document(&id, &doc_id)).await {
        Ok(()) => Json(json!({ "ok": true })).into_response(),
        Err(error) => failure(error),
    }
}

pub async fn handle_kb_document_chunks(
    State(state): State<AppState>,
    headers: HeaderMap,
    Path((id, doc_id)): Path<(String, String)>,
    Query(query): Query<ChunksQuery>,
) -> Response {
    if let Err(e) = require_auth(&state, &headers) {
        return e.into_response();
    }
    let limit = query.limit.unwrap_or(50).clamp(1, 500);
    match blocking(move || {
        let store = crate::knowledge_base::global().store(&id)?;
        if store.get_document(&doc_id).is_none() {
            anyhow::bail!("document `{doc_id}` not found");
        }
        Ok(store
            .document_chunks(&doc_id, limit)
            .into_iter()
            .map(|chunk| {
                json!({
                    "index": chunk.ord,
                    "heading": chunk.heading,
                    "text": chunk.text,
                })
            })
            .collect::<Vec<_>>())
    })
    .await
    {
        Ok(chunks) => Json(json!({ "chunks": chunks })).into_response(),
        Err(error) => failure(error),
    }
}

pub async fn handle_kb_reindex(
    State(state): State<AppState>,
    headers: HeaderMap,
    Path(id): Path<String>,
) -> Response {
    if let Err(e) = require_auth(&state, &headers) {
        return e.into_response();
    }
    match blocking(move || crate::knowledge_base::global().reindex_all(&id)).await {
        Ok(count) => Json(json!({ "ok": true, "queued": count })).into_response(),
        Err(error) => failure(error),
    }
}

pub async fn handle_kb_search(
    State(state): State<AppState>,
    headers: HeaderMap,
    Json(body): Json<SearchBody>,
) -> Response {
    if let Err(e) = require_auth(&state, &headers) {
        return e.into_response();
    }
    if body.query.trim().is_empty() {
        return api_error(StatusCode::BAD_REQUEST, "query is required");
    }
    let limit = body.limit.unwrap_or(8).clamp(1, 30);
    let started = std::time::Instant::now();
    let hits = crate::knowledge_base::global()
        .search(&body.ids, &body.query, limit)
        .await;
    Json(json!({
        "hits": hits,
        "elapsedMs": started.elapsed().as_millis() as u64,
    }))
    .into_response()
}
