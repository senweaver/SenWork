// SPDX-License-Identifier: MIT
// Copyright (c) 2025-2026 SenWeaver
// Licensed under the MIT License.

pub mod bridge;
pub mod experts;
pub mod knowledge_bases;
pub mod library;
pub mod mcp_market;
pub mod packages;
pub mod plugin_market;
pub mod projects;
pub mod routes;
pub mod skill_market;
pub mod scenes;
pub mod skills_center;
pub mod studio;
pub mod system_settings;
#[cfg(feature = "computer-use")]
pub mod voice_settings;

use axum::{
    http::StatusCode,
    response::{IntoResponse, Json, Response},
};

pub(super) fn api_error(status: StatusCode, message: impl Into<String>) -> Response {
    (status, Json(serde_json::json!({ "error": message.into() }))).into_response()
}
