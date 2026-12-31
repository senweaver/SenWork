// SPDX-License-Identifier: MIT
// Copyright (c) 2025-2026 SenWeaver
// Licensed under the MIT License.

use std::path::{Path as FsPath, PathBuf};

use axum::{
    body::Bytes,
    extract::State,
    http::{HeaderMap, StatusCode},
    response::{IntoResponse, Json, Response},
};
use serde::Deserialize;
use serde_json::json;

use super::super::api::require_auth;
use super::super::AppState;
use super::api_error;
use crate::packages::ConflictMode;
use crate::skills::archive::{audit_tree, install_dir, MAX_ARCHIVE_BYTES};

#[derive(Debug, Default, Deserialize)]
#[serde(rename_all = "camelCase", default)]
pub struct StageBody {
    pub path: Option<String>,
    pub url: Option<String>,
}

#[derive(Debug, Default, Deserialize)]
#[serde(rename_all = "camelCase", default)]
pub struct InstallStagedBody {
    pub staging_id: String,
    pub skills: Vec<String>,
    pub conflict: ConflictMode,
}

#[cfg(feature = "skill-creation")]
#[derive(Debug, Default, Deserialize)]
#[serde(rename_all = "camelCase", default)]
pub struct DraftBody {
    pub session_id: String,
    pub focus: Option<String>,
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
        .map_err(|error| anyhow::anyhow!("skill task failed: {error}"))?
}

fn copy_folder(src: &FsPath, dest: &FsPath) -> anyhow::Result<()> {
    for file in crate::experts::walk_files(src)? {
        let Ok(relative) = file.strip_prefix(src) else {
            continue;
        };
        if relative
            .components()
            .any(|component| component.as_os_str() == ".git")
        {
            continue;
        }
        let target = dest.join(relative);
        if let Some(parent) = target.parent() {
            std::fs::create_dir_all(parent)?;
        }
        std::fs::copy(&file, &target)?;
    }
    Ok(())
}

pub(crate) fn stage_archive_bytes(bytes: &[u8]) -> anyhow::Result<serde_json::Value> {
    if bytes.len() as u64 > MAX_ARCHIVE_BYTES {
        anyhow::bail!("archive is larger than {} MB", MAX_ARCHIVE_BYTES / (1024 * 1024));
    }
    let (staging_id, dir) = crate::packages::new_staging()?;
    let root = dir.join("skills");
    let result: anyhow::Result<()> = if bytes.starts_with(b"PK\x03\x04") || bytes.starts_with(b"PK\x05\x06") {
        crate::packages::format::extract_zip(bytes, &root, MAX_ARCHIVE_BYTES.saturating_mul(4)).map(|_| ())
    } else if let Ok(content) = std::str::from_utf8(bytes) {
        let name = content
            .lines()
            .find_map(|line| line.strip_prefix("name:").map(str::trim))
            .filter(|name| !name.is_empty())
            .and_then(crate::skills::archive::sanitize_skill_name)
            .unwrap_or_else(|| "skill".to_string());
        let skill_dir = root.join(name);
        std::fs::create_dir_all(&skill_dir)?;
        std::fs::write(skill_dir.join("SKILL.md"), content).map_err(anyhow::Error::from)
    } else {
        anyhow::bail!("upload must be a ZIP archive or a UTF-8 SKILL.md file");
    };
    if let Err(error) = result {
        let _ = std::fs::remove_dir_all(&dir);
        return Err(error);
    }
    staged_report(staging_id, &dir, &root)
}

fn staged_report(staging_id: String, dir: &FsPath, root: &FsPath) -> anyhow::Result<serde_json::Value> {
    let audits = audit_tree(root);
    if audits.is_empty() {
        let _ = std::fs::remove_dir_all(dir);
        anyhow::bail!("no skill (a folder with SKILL.md or SKILL.toml) was found");
    }
    Ok(json!({ "stagingId": staging_id, "audits": audits }))
}

fn stage_path(path: &FsPath) -> anyhow::Result<serde_json::Value> {
    if path.is_dir() {
        let (staging_id, dir) = crate::packages::new_staging()?;
        let name = path
            .file_name()
            .map(|n| n.to_os_string())
            .unwrap_or_else(|| "skill".into());
        let root = dir.join("skills");
        if let Err(error) = copy_folder(path, &root.join(name)) {
            let _ = std::fs::remove_dir_all(&dir);
            return Err(error);
        }
        return staged_report(staging_id, &dir, &root);
    }
    let size = std::fs::metadata(path)
        .map_err(|error| anyhow::anyhow!("cannot read {}: {error}", path.display()))?
        .len();
    if size > MAX_ARCHIVE_BYTES {
        anyhow::bail!("archive is larger than {} MB", MAX_ARCHIVE_BYTES / (1024 * 1024));
    }
    let is_markdown = path
        .extension()
        .and_then(|ext| ext.to_str())
        .is_some_and(|ext| ext.eq_ignore_ascii_case("md"));
    if is_markdown {
        let (staging_id, dir) = crate::packages::new_staging()?;
        let stem = path
            .file_stem()
            .and_then(|s| s.to_str())
            .and_then(crate::skills::archive::sanitize_skill_name)
            .unwrap_or_else(|| "skill".to_string());
        let root = dir.join("skills");
        let skill_dir = root.join(stem);
        std::fs::create_dir_all(&skill_dir)?;
        std::fs::copy(path, skill_dir.join("SKILL.md"))?;
        return staged_report(staging_id, &dir, &root);
    }
    let bytes = std::fs::read(path)?;
    stage_archive_bytes(&bytes)
}

pub async fn handle_skills_stage(
    State(state): State<AppState>,
    headers: HeaderMap,
    Json(body): Json<StageBody>,
) -> Response {
    if let Err(e) = require_auth(&state, &headers) {
        return e.into_response();
    }
    if let Some(url) = body.url.as_deref().map(str::trim).filter(|u| !u.is_empty()) {
        let downloaded = match crate::skills::archive::download_archive(url).await {
            Ok(bytes) => bytes,
            Err(error) => return failure(error),
        };
        return match blocking(move || stage_archive_bytes(&downloaded)).await {
            Ok(payload) => Json(payload).into_response(),
            Err(error) => failure(error),
        };
    }
    let Some(path) = body
        .path
        .as_deref()
        .map(str::trim)
        .filter(|p| !p.is_empty())
        .map(PathBuf::from)
    else {
        return api_error(StatusCode::BAD_REQUEST, "provide a folder, a .zip path or a URL");
    };
    match blocking(move || stage_path(&path)).await {
        Ok(payload) => Json(payload).into_response(),
        Err(error) => failure(error),
    }
}

pub async fn handle_skills_stage_archive(
    State(state): State<AppState>,
    headers: HeaderMap,
    body: Bytes,
) -> Response {
    if let Err(e) = require_auth(&state, &headers) {
        return e.into_response();
    }
    if body.is_empty() {
        return api_error(StatusCode::BAD_REQUEST, "the archive is empty");
    }
    match blocking(move || stage_archive_bytes(&body)).await {
        Ok(payload) => Json(payload).into_response(),
        Err(error) => failure(error),
    }
}

pub async fn handle_skills_install_staged(
    State(state): State<AppState>,
    headers: HeaderMap,
    Json(body): Json<InstallStagedBody>,
) -> Response {
    if let Err(e) = require_auth(&state, &headers) {
        return e.into_response();
    }
    match blocking(move || {
        let dir = crate::packages::staging_dir(&body.staging_id)
            .ok_or_else(|| anyhow::anyhow!("the upload expired; add the skill again"))?;
        let root = dir.join("skills");
        let audits = audit_tree(&root);
        let mut results: Vec<serde_json::Value> = Vec::new();
        for audit in audits {
            if !body.skills.is_empty() && !body.skills.contains(&audit.relative_path) {
                continue;
            }
            let source = if audit.relative_path.is_empty() {
                root.clone()
            } else {
                root.join(&audit.relative_path)
            };
            match install_dir(&source, body.conflict) {
                Ok(installed) => results.push(json!({
                    "source": audit.relative_path,
                    "name": installed.name,
                    "path": installed.path,
                    "status": installed.status,
                })),
                Err(error) => results.push(json!({
                    "source": audit.relative_path,
                    "name": audit.name,
                    "status": "error",
                    "error": format!("{error:#}"),
                })),
            }
        }
        let _ = std::fs::remove_dir_all(&dir);
        Ok(results)
    })
    .await
    {
        Ok(results) => Json(json!({ "results": results })).into_response(),
        Err(error) => failure(error),
    }
}

#[cfg(feature = "skill-creation")]
pub async fn handle_skills_draft_from_session(
    State(state): State<AppState>,
    headers: HeaderMap,
    Json(body): Json<DraftBody>,
) -> Response {
    if let Err(e) = require_auth(&state, &headers) {
        return e.into_response();
    }
    let session_id = body.session_id.trim().to_string();
    if session_id.is_empty() {
        return api_error(StatusCode::BAD_REQUEST, "sessionId is required");
    }
    let Some(backend) = state.session_backend.clone() else {
        return api_error(StatusCode::SERVICE_UNAVAILABLE, "session storage is unavailable");
    };
    let key = crate::agent::scene::session_key(&session_id);
    let messages = match tokio::task::spawn_blocking(move || backend.load(&key)).await {
        Ok(messages) => messages,
        Err(error) => return api_error(StatusCode::INTERNAL_SERVER_ERROR, error.to_string()),
    };
    if messages.is_empty() {
        return api_error(StatusCode::NOT_FOUND, "the conversation was not found or is empty");
    }
    let config = state.live_config.load_ref();
    match crate::skills::author::draft_from_conversation(&config, &messages, body.focus.as_deref())
        .await
    {
        Ok(draft) => Json(json!({ "draft": draft })).into_response(),
        Err(error) => failure(error),
    }
}

#[cfg(not(feature = "skill-creation"))]
pub async fn handle_skills_draft_from_session(
    State(state): State<AppState>,
    headers: HeaderMap,
) -> Response {
    if let Err(e) = require_auth(&state, &headers) {
        return e.into_response();
    }
    api_error(
        StatusCode::NOT_IMPLEMENTED,
        "skill drafting requires the skill-creation feature",
    )
}
