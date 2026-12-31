// SPDX-License-Identifier: MIT
// Copyright (c) 2025-2026 SenWeaver
// Licensed under the MIT License.

use axum::{
    extract::{Path, State},
    http::{HeaderMap, StatusCode},
    response::{IntoResponse, Json, Response},
};
use serde_json::json;

use super::super::AppState;
use super::super::api::require_auth;
use super::api_error;
use crate::agent::scene::Interaction;
use crate::services::container::SessionContextBinding;

fn valid_session_id(id: &str) -> bool {
    !id.is_empty()
        && id.len() <= 128
        && id
            .chars()
            .all(|c| c.is_ascii_alphanumeric() || matches!(c, '-' | '_' | '.' | ':'))
}

fn context_payload(state: &AppState, session_id: &str, binding: &SessionContextBinding) -> Response {
    let key = crate::agent::scene::session_key(session_id);
    let work_dir = state
        .session_backend
        .as_ref()
        .and_then(|backend| backend.get_session_metadata(&key))
        .and_then(|meta| meta.work_dir)
        .filter(|dir| !dir.trim().is_empty());
    let project = work_dir
        .as_deref()
        .and_then(|dir| crate::projects::project_for_path(std::path::Path::new(dir)));
    let expert = binding
        .expert_id
        .as_deref()
        .and_then(|id| crate::experts::global().summary(id));
    Json(json!({
        "sessionId": session_id,
        "scene": binding.scene,
        "interaction": binding.interaction,
        "expertId": binding.expert_id,
        "knowledgeBaseIds": binding.knowledge_base_ids,
        "expert": expert,
        "project": project,
        "workDir": work_dir,
    }))
    .into_response()
}

#[derive(serde::Deserialize)]
#[serde(tag = "mode", rename_all = "camelCase")]
pub enum ConnectorSelection {
    Inherit,
    Selected { servers: Vec<String> },
}

pub async fn session_connectors(
    State(state): State<AppState>,
    headers: HeaderMap,
    Path(id): Path<String>,
) -> Response {
    connectors(&state, &headers, &id, None).await
}

pub async fn update_connectors(
    State(state): State<AppState>,
    headers: HeaderMap,
    Path(id): Path<String>,
    Json(selection): Json<ConnectorSelection>,
) -> Response {
    connectors(&state, &headers, &id, Some(selection)).await
}

async fn connectors(
    state: &AppState,
    headers: &HeaderMap,
    id: &str,
    selection: Option<ConnectorSelection>,
) -> Response {
    if let Err(e) = require_auth(state, headers) {
        return e.into_response();
    }
    if !valid_session_id(id) {
        return api_error(StatusCode::BAD_REQUEST, "invalid session id");
    }
    let Some(svc) = crate::services::try_get_services() else {
        return api_error(StatusCode::SERVICE_UNAVAILABLE, "MCP services unavailable");
    };
    let key = crate::agent::scene::session_key(id);
    let config = state.live_config.load_ref();
    let mut rows = Vec::new();
    let mut available = std::collections::HashSet::new();
    for server in &config.mcp.servers {
        let approval = svc.mcp.approval_state(&server.name).await;
        let enabled = config.mcp.enabled && server.enabled
            && approval != crate::services::mcp_manager::McpApprovalState::Denied;
        if enabled {
            available.insert(server.name.as_str());
        }
        let connection = svc.mcp.get_server(&server.name).await;
        let registered = crate::tools::mcp::client::global_registry()
            .and_then(|registry| registry.registered_tools(&server.name));
        rows.push(json!({
            "name": server.name,
            "transport": server.transport,
            "enabled": enabled,
            "approval": approval,
            "registered": registered,
            "status": connection.as_ref().map(|c| c.status),
            "tools": connection.as_ref().map(|c| c.tools.len()),
            "resources": connection.as_ref().map(|c| c.resources.len()),
        }));
    }
    if let Some(change) = selection {
        let selected = match change {
            ConnectorSelection::Inherit => None,
            ConnectorSelection::Selected { mut servers } => {
                if servers.iter().any(|name| !available.contains(name.as_str())) {
                    return api_error(StatusCode::CONFLICT, "MCP server unavailable; refresh selection");
                }
                servers.sort();
                servers.dedup();
                Some(servers)
            }
        };
        let session_key = key.clone();
        match tokio::task::spawn_blocking(move || svc.set_session_connectors(&session_key, selected)).await {
            Ok(Ok(())) => {}
            Ok(Err(error)) => return api_error(StatusCode::INTERNAL_SERVER_ERROR, error.to_string()),
            Err(error) => return api_error(StatusCode::INTERNAL_SERVER_ERROR, error.to_string()),
        }
    }
    Json(json!({
        "servers": rows,
        "selected": svc.session_context(&key).mcp_servers,
        "enabled": config.mcp.enabled,
    })).into_response()
}

pub async fn handle_scenes_list(State(state): State<AppState>, headers: HeaderMap) -> Response {
    if let Err(e) = require_auth(&state, &headers) {
        return e.into_response();
    }
    Json(json!({ "scenes": crate::agent::scene::descriptors() })).into_response()
}

pub async fn handle_session_context_get(
    State(state): State<AppState>,
    headers: HeaderMap,
    Path(session_id): Path<String>,
) -> Response {
    if let Err(e) = require_auth(&state, &headers) {
        return e.into_response();
    }
    if !valid_session_id(&session_id) {
        return api_error(StatusCode::BAD_REQUEST, "invalid session id");
    }
    let binding = crate::agent::scene::binding_for(&session_id);
    context_payload(&state, &session_id, &binding)
}

pub async fn handle_session_context_put(
    State(state): State<AppState>,
    headers: HeaderMap,
    Path(session_id): Path<String>,
    Json(body): Json<SessionContextBinding>,
) -> Response {
    if let Err(e) = require_auth(&state, &headers) {
        return e.into_response();
    }
    if !valid_session_id(&session_id) {
        return api_error(StatusCode::BAD_REQUEST, "invalid session id");
    }
    let Some(svc) = crate::services::try_get_services() else {
        return api_error(StatusCode::SERVICE_UNAVAILABLE, "services are not initialised");
    };
    let mut binding = crate::agent::scene::normalize_binding(body);
    if let Some(expert_id) = binding.expert_id.clone() {
        if crate::experts::global().get(&expert_id).is_none() {
            return api_error(StatusCode::NOT_FOUND, format!("expert `{expert_id}` not found"));
        }
    }
    let interaction = binding.interaction.as_deref().and_then(Interaction::parse);
    if interaction == Some(Interaction::Expert) && binding.expert_id.is_none() {
        binding.interaction = Some(Interaction::Agent.as_str().to_string());
    }
    let key = crate::agent::scene::session_key(&session_id);
    match tokio::task::spawn_blocking(move || svc.set_session_context(&key, binding)).await {
        Ok(Ok(binding)) => context_payload(&state, &session_id, &binding),
        Ok(Err(error)) => api_error(StatusCode::INTERNAL_SERVER_ERROR, error.to_string()),
        Err(error) => api_error(StatusCode::INTERNAL_SERVER_ERROR, error.to_string()),
    }
}
