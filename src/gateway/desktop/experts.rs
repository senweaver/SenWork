// SPDX-License-Identifier: MIT
// Copyright (c) 2025-2026 SenWeaver
// Licensed under the MIT License.

use axum::{
    body::{Body, Bytes},
    extract::{Path, Query, State},
    http::{header, HeaderMap, HeaderValue, StatusCode},
    response::{IntoResponse, Json, Response},
};
use serde::Deserialize;
use serde_json::json;

use super::super::api::require_auth;
use super::super::AppState;
use super::api_error;
use crate::experts::{ExpertInput, CATEGORIES};

#[derive(Debug, Default, Deserialize)]
#[serde(rename_all = "camelCase", default)]
pub struct ExpertListQuery {
    pub scene: Option<String>,
    pub category: Option<String>,
}

fn failure(error: anyhow::Error) -> Response {
    let message = error.to_string();
    let status = if message.contains("not found") {
        StatusCode::NOT_FOUND
    } else if message.contains("read-only") {
        StatusCode::FORBIDDEN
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
        .map_err(|error| anyhow::anyhow!("expert task failed: {error}"))?
}

pub async fn handle_experts_list(
    State(state): State<AppState>,
    headers: HeaderMap,
    Query(query): Query<ExpertListQuery>,
) -> Response {
    if let Err(e) = require_auth(&state, &headers) {
        return e.into_response();
    }
    let scene = query
        .scene
        .as_deref()
        .and_then(crate::agent::scene::Scene::parse)
        .map(|scene| scene.as_str().to_string());
    let category = query.category.filter(|c| !c.trim().is_empty());
    let listed = blocking(move || Ok(crate::experts::global().summaries())).await;
    match listed {
        Ok(experts) => {
            let filtered: Vec<_> = experts
                .into_iter()
                .filter(|expert| {
                    scene
                        .as_ref()
                        .is_none_or(|scene| expert.manifest.scenes.contains(scene))
                })
                .filter(|expert| {
                    category
                        .as_ref()
                        .is_none_or(|category| &expert.manifest.category == category)
                })
                .collect();
            Json(json!({ "experts": filtered, "categories": CATEGORIES })).into_response()
        }
        Err(error) => failure(error),
    }
}

pub async fn handle_expert_get(
    State(state): State<AppState>,
    headers: HeaderMap,
    Path(id): Path<String>,
) -> Response {
    if let Err(e) = require_auth(&state, &headers) {
        return e.into_response();
    }
    match blocking(move || {
        crate::experts::global()
            .get(&id)
            .map(|expert| expert.detail())
            .ok_or_else(|| anyhow::anyhow!("expert `{id}` not found"))
    })
    .await
    {
        Ok(detail) => Json(json!({ "expert": detail })).into_response(),
        Err(error) => failure(error),
    }
}

pub async fn handle_expert_create(
    State(state): State<AppState>,
    headers: HeaderMap,
    Json(input): Json<ExpertInput>,
) -> Response {
    if let Err(e) = require_auth(&state, &headers) {
        return e.into_response();
    }
    match blocking(move || crate::experts::global().create(input)).await {
        Ok(expert) => Json(json!({ "expert": expert.detail() })).into_response(),
        Err(error) => failure(error),
    }
}

pub async fn handle_expert_update(
    State(state): State<AppState>,
    headers: HeaderMap,
    Path(id): Path<String>,
    Json(input): Json<ExpertInput>,
) -> Response {
    if let Err(e) = require_auth(&state, &headers) {
        return e.into_response();
    }
    match blocking(move || crate::experts::global().update(&id, input)).await {
        Ok(expert) => Json(json!({ "expert": expert.detail() })).into_response(),
        Err(error) => failure(error),
    }
}

pub async fn handle_expert_delete(
    State(state): State<AppState>,
    headers: HeaderMap,
    Path(id): Path<String>,
) -> Response {
    if let Err(e) = require_auth(&state, &headers) {
        return e.into_response();
    }
    match blocking(move || crate::experts::global().delete(&id)).await {
        Ok(()) => Json(json!({ "ok": true })).into_response(),
        Err(error) => failure(error),
    }
}

pub async fn handle_expert_duplicate(
    State(state): State<AppState>,
    headers: HeaderMap,
    Path(id): Path<String>,
) -> Response {
    if let Err(e) = require_auth(&state, &headers) {
        return e.into_response();
    }
    match blocking(move || crate::experts::global().duplicate(&id)).await {
        Ok(expert) => Json(json!({ "expert": expert.detail() })).into_response(),
        Err(error) => failure(error),
    }
}

pub async fn handle_expert_avatar_get(
    State(state): State<AppState>,
    headers: HeaderMap,
    Path(id): Path<String>,
) -> Response {
    if let Err(e) = require_auth(&state, &headers) {
        return e.into_response();
    }
    let loaded = blocking(move || {
        let expert = crate::experts::global()
            .get(&id)
            .ok_or_else(|| anyhow::anyhow!("expert `{id}` not found"))?;
        let path = expert
            .avatar_path()
            .ok_or_else(|| anyhow::anyhow!("expert `{id}` has no avatar (not found)"))?;
        let bytes = std::fs::read(&path)?;
        Ok((bytes, crate::experts::avatar_mime(&path)))
    })
    .await;
    match loaded {
        Ok((bytes, mime)) => {
            let mut response = Response::new(Body::from(bytes));
            let out = response.headers_mut();
            out.insert(header::CONTENT_TYPE, HeaderValue::from_static(mime));
            out.insert(header::CACHE_CONTROL, HeaderValue::from_static("no-cache"));
            out.insert(
                header::X_CONTENT_TYPE_OPTIONS,
                HeaderValue::from_static("nosniff"),
            );
            response
        }
        Err(error) => failure(error),
    }
}

pub async fn handle_expert_avatar_put(
    State(state): State<AppState>,
    headers: HeaderMap,
    Path(id): Path<String>,
    body: Bytes,
) -> Response {
    if let Err(e) = require_auth(&state, &headers) {
        return e.into_response();
    }
    match blocking(move || crate::experts::global().set_avatar(&id, &body)).await {
        Ok(expert) => Json(json!({ "expert": expert.detail() })).into_response(),
        Err(error) => failure(error),
    }
}

pub async fn handle_expert_avatar_delete(
    State(state): State<AppState>,
    headers: HeaderMap,
    Path(id): Path<String>,
) -> Response {
    if let Err(e) = require_auth(&state, &headers) {
        return e.into_response();
    }
    match blocking(move || crate::experts::global().clear_avatar(&id)).await {
        Ok(expert) => Json(json!({ "expert": expert.detail() })).into_response(),
        Err(error) => failure(error),
    }
}
