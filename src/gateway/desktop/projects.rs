// SPDX-License-Identifier: MIT
// Copyright (c) 2025-2026 SenWeaver
// Licensed under the MIT License.

use std::path::Path as FsPath;

use axum::{
    extract::{Path, State},
    http::{HeaderMap, StatusCode},
    response::{IntoResponse, Json, Response},
};
use serde_json::json;

use super::super::api::require_auth;
use super::super::AppState;
use super::api_error;
use crate::channels::session::backend::SessionMetadata;
use crate::projects::{Project, ProjectInput};

const SESSION_PREFIX: &str = "gw_";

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
        .map_err(|error| anyhow::anyhow!("project task failed: {error}"))?
}

fn desktop_sessions(state: &AppState) -> Vec<SessionMetadata> {
    state
        .session_backend
        .as_ref()
        .map(|backend| {
            backend
                .list_sessions_with_metadata()
                .into_iter()
                .filter(|meta| meta.key.starts_with(SESSION_PREFIX))
                .collect()
        })
        .unwrap_or_default()
}

fn belongs(project: &Project, meta: &SessionMetadata) -> bool {
    meta.work_dir
        .as_deref()
        .filter(|dir| !dir.trim().is_empty())
        .is_some_and(|dir| crate::util::path_is_within(FsPath::new(dir), FsPath::new(&project.work_dir)))
}

fn session_json(meta: &SessionMetadata) -> serde_json::Value {
    json!({
        "id": meta.key.trim_start_matches(SESSION_PREFIX),
        "name": meta.name,
        "workDir": meta.work_dir,
        "lastActivity": meta.last_activity.to_rfc3339(),
        "messageCount": meta.message_count,
    })
}

pub async fn handle_projects_list(State(state): State<AppState>, headers: HeaderMap) -> Response {
    if let Err(e) = require_auth(&state, &headers) {
        return e.into_response();
    }
    let state_for_io = state.clone();
    match blocking(move || {
        let sessions = desktop_sessions(&state_for_io);
        Ok(crate::projects::registry()
            .list()
            .into_iter()
            .map(|project| {
                let owned: Vec<&SessionMetadata> =
                    sessions.iter().filter(|meta| belongs(&project, meta)).collect();
                let last_activity = owned
                    .iter()
                    .map(|meta| meta.last_activity)
                    .max()
                    .map(|at| at.to_rfc3339());
                json!({
                    "project": project,
                    "sessionCount": owned.len(),
                    "lastActivity": last_activity,
                })
            })
            .collect::<Vec<_>>())
    })
    .await
    {
        Ok(projects) => Json(json!({ "projects": projects })).into_response(),
        Err(error) => failure(error),
    }
}

pub async fn handle_project_create(
    State(state): State<AppState>,
    headers: HeaderMap,
    Json(input): Json<ProjectInput>,
) -> Response {
    if let Err(e) = require_auth(&state, &headers) {
        return e.into_response();
    }
    match blocking(move || crate::projects::registry().create(input)).await {
        Ok(project) => Json(json!({ "project": project })).into_response(),
        Err(error) => failure(error),
    }
}

pub async fn handle_project_get(
    State(state): State<AppState>,
    headers: HeaderMap,
    Path(id): Path<String>,
) -> Response {
    if let Err(e) = require_auth(&state, &headers) {
        return e.into_response();
    }
    let state_for_io = state.clone();
    match blocking(move || {
        let project = crate::projects::registry()
            .get(&id)
            .ok_or_else(|| anyhow::anyhow!("project `{id}` not found"))?;
        let mut sessions: Vec<SessionMetadata> = desktop_sessions(&state_for_io)
            .into_iter()
            .filter(|meta| belongs(&project, meta))
            .collect();
        sessions.sort_by(|a, b| b.last_activity.cmp(&a.last_activity));
        let manager = crate::knowledge_base::global();
        let knowledge_bases: Vec<_> = project
            .knowledge_base_ids
            .iter()
            .filter_map(|kb| manager.summary(kb))
            .collect();
        let pinned: Vec<_> = crate::library::global()
            .map(|store| {
                project
                    .pinned_item_ids
                    .iter()
                    .filter_map(|item| store.get(item))
                    .collect()
            })
            .unwrap_or_default();
        let expert = project
            .default_expert_id
            .as_deref()
            .and_then(|expert| crate::experts::global().summary(expert));
        Ok(json!({
            "project": project,
            "sessions": sessions.iter().map(session_json).collect::<Vec<_>>(),
            "knowledgeBases": knowledge_bases,
            "pinnedItems": pinned,
            "expert": expert,
        }))
    })
    .await
    {
        Ok(payload) => Json(payload).into_response(),
        Err(error) => failure(error),
    }
}

pub async fn handle_project_update(
    State(state): State<AppState>,
    headers: HeaderMap,
    Path(id): Path<String>,
    Json(input): Json<ProjectInput>,
) -> Response {
    if let Err(e) = require_auth(&state, &headers) {
        return e.into_response();
    }
    match blocking(move || crate::projects::registry().update(&id, input)).await {
        Ok(project) => Json(json!({ "project": project })).into_response(),
        Err(error) => failure(error),
    }
}

pub async fn handle_project_delete(
    State(state): State<AppState>,
    headers: HeaderMap,
    Path(id): Path<String>,
) -> Response {
    if let Err(e) = require_auth(&state, &headers) {
        return e.into_response();
    }
    match blocking(move || crate::projects::registry().delete(&id)).await {
        Ok(()) => Json(json!({ "ok": true })).into_response(),
        Err(error) => failure(error),
    }
}
