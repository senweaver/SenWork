// SPDX-License-Identifier: MIT
// Copyright (c) 2025-2026 SenWeaver
// Licensed under the MIT License.

use std::collections::VecDeque;
use std::path::PathBuf;
use std::sync::OnceLock;

use axum::{
    extract::{Path, State},
    http::{HeaderMap, StatusCode},
    response::{IntoResponse, Json, Response},
};
use parking_lot::Mutex;
use serde::{Deserialize, Serialize};
use serde_json::json;

use super::super::api::require_auth;
use super::super::AppState;
use super::api_error;
use crate::library::{GeneratedSource, ItemKind};
use crate::tools::media::credentials;
use crate::tools::media::generate::{run_media_request, MediaRequest};
use crate::tools::media::registry::{self, MediaSurface};

const MAX_JOBS: usize = 60;
const MAX_ACTIVE_JOBS: usize = 6;
const MAX_PROMPT_CHARS: usize = 4000;
const STUDIO_TOOL: &str = "media_studio";

#[derive(Debug, Clone, Copy, PartialEq, Eq, Serialize)]
#[serde(rename_all = "lowercase")]
enum JobStatus {
    Running,
    Succeeded,
    Failed,
    Cancelled,
}

#[derive(Debug, Clone, Serialize)]
#[serde(rename_all = "camelCase")]
struct StudioJob {
    id: String,
    surface: MediaSurface,
    prompt: String,
    title: Option<String>,
    model: Option<String>,
    provider: Option<String>,
    aspect: String,
    count: usize,
    seconds: u32,
    audio_kind: String,
    source_item_id: Option<String>,
    status: JobStatus,
    error: Option<String>,
    note: Option<String>,
    item_ids: Vec<String>,
    created_at: i64,
    finished_at: Option<i64>,
}

struct JobEntry {
    job: StudioJob,
    handle: Option<tokio::task::AbortHandle>,
}

#[derive(Debug, Default, Deserialize)]
#[serde(rename_all = "camelCase", default)]
pub struct JobBody {
    pub surface: String,
    pub prompt: String,
    pub title: Option<String>,
    pub model: Option<String>,
    pub provider: Option<String>,
    pub aspect: Option<String>,
    pub count: Option<usize>,
    pub seconds: Option<u32>,
    pub audio_kind: Option<String>,
    pub voice: Option<String>,
    pub resolution: Option<String>,
    pub source_item_id: Option<String>,
}

#[derive(Debug, Clone, Serialize)]
#[serde(rename_all = "camelCase")]
struct StudioModel {
    id: String,
    label: String,
    provider: String,
    configured: bool,
    ready: bool,
    image_input: bool,
    max_seconds: u32,
}

fn jobs() -> &'static Mutex<VecDeque<JobEntry>> {
    static JOBS: OnceLock<Mutex<VecDeque<JobEntry>>> = OnceLock::new();
    JOBS.get_or_init(|| Mutex::new(VecDeque::new()))
}

fn now_ms() -> i64 {
    chrono::Utc::now().timestamp_millis()
}

fn non_empty(value: Option<String>) -> Option<String> {
    value
        .map(|v| v.trim().to_string())
        .filter(|v| !v.is_empty())
}

fn snapshot() -> Vec<StudioJob> {
    jobs().lock().iter().map(|entry| entry.job.clone()).collect()
}

fn update_job(id: &str, apply: impl FnOnce(&mut StudioJob)) {
    let mut guard = jobs().lock();
    if let Some(entry) = guard.iter_mut().find(|entry| entry.job.id == id) {
        if entry.job.status == JobStatus::Running {
            apply(&mut entry.job);
            if entry.job.status != JobStatus::Running {
                entry.handle = None;
            }
        }
    }
}

fn prune(queue: &mut VecDeque<JobEntry>) {
    while queue.len() > MAX_JOBS {
        let Some(position) = queue
            .iter()
            .rposition(|entry| entry.job.status != JobStatus::Running)
        else {
            break;
        };
        queue.remove(position);
    }
}

fn model_type(surface: MediaSurface, audio_kind: &str) -> &'static str {
    registry::model_type_for(surface, audio_kind)
}

fn models_for(config: &crate::config::schema::Config, surface: MediaSurface) -> Vec<StudioModel> {
    let mut out: Vec<StudioModel> = Vec::new();
    let mut push = |model: StudioModel| {
        if !out
            .iter()
            .any(|existing| existing.id.eq_ignore_ascii_case(&model.id))
        {
            out.push(model);
        }
    };
    let types: &[&str] = match surface {
        MediaSurface::Audio => &["audio-generation", "music-generation"],
        _ => &[model_type(surface, "speech")],
    };
    for wanted in types {
        for configured in credentials::configured_models_of_type(config, wanted) {
            let known = registry::known_model(&configured.model);
            push(StudioModel {
                label: known
                    .map(|k| k.label.to_string())
                    .unwrap_or_else(|| configured.model.clone()),
                image_input: known.is_some_and(|k| k.image_input),
                max_seconds: known.map(|k| k.max_seconds).unwrap_or(0),
                ready: credentials::provider_has_key(config, &configured.provider_id),
                configured: true,
                provider: configured.provider_id,
                id: configured.model,
            });
        }
    }
    for known in registry::known_models(surface) {
        push(StudioModel {
            id: known.id.to_string(),
            label: known.label.to_string(),
            provider: known.provider.to_string(),
            configured: false,
            ready: credentials::provider_has_key(config, known.provider),
            image_input: known.image_input,
            max_seconds: known.max_seconds,
        });
    }
    out.sort_by(|a, b| {
        b.ready
            .cmp(&a.ready)
            .then_with(|| b.configured.cmp(&a.configured))
    });
    out
}

pub async fn handle_studio_models(State(state): State<AppState>, headers: HeaderMap) -> Response {
    if let Err(e) = require_auth(&state, &headers) {
        return e.into_response();
    }
    let config = state.live_config.load_ref();
    Json(json!({
        "image": models_for(&config, MediaSurface::Image),
        "video": models_for(&config, MediaSurface::Video),
        "audio": models_for(&config, MediaSurface::Audio),
        "aspects": registry::SUPPORTED_ASPECTS,
    }))
    .into_response()
}

pub async fn handle_studio_jobs(State(state): State<AppState>, headers: HeaderMap) -> Response {
    if let Err(e) = require_auth(&state, &headers) {
        return e.into_response();
    }
    let mut list = snapshot();
    list.sort_by(|a, b| b.created_at.cmp(&a.created_at));
    Json(json!({ "jobs": list })).into_response()
}

fn resolve_source(item_id: &str) -> Result<PathBuf, String> {
    let store = crate::library::global().ok_or_else(|| "the library is unavailable".to_string())?;
    let item = store
        .get(item_id)
        .ok_or_else(|| format!("library item `{item_id}` not found"))?;
    if item.kind != ItemKind::Image {
        return Err("the reference must be an image".to_string());
    }
    let path = PathBuf::from(&item.path);
    if !item.exists || !path.is_file() {
        return Err("the reference image was moved or deleted".to_string());
    }
    Ok(path)
}

fn output_stem(surface: MediaSurface) -> String {
    format!(
        "{}-{}",
        surface.as_str(),
        chrono::Local::now().format("%Y%m%d-%H%M%S")
    )
}

async fn register_outputs(files: Vec<PathBuf>, source: GeneratedSource) -> Vec<String> {
    let joined = tokio::task::spawn_blocking(move || {
        let Some(store) = crate::library::global() else {
            return Vec::new();
        };
        files
            .iter()
            .filter_map(|path| match store.register_generated(path, &source) {
                Ok(item) => Some(item.id),
                Err(error) => {
                    tracing::warn!(
                        target: "studio",
                        path = %path.display(),
                        %error,
                        "failed to register studio output in the library"
                    );
                    None
                }
            })
            .collect::<Vec<_>>()
    })
    .await;
    joined.unwrap_or_default()
}

pub async fn handle_studio_job_create(
    State(state): State<AppState>,
    headers: HeaderMap,
    Json(body): Json<JobBody>,
) -> Response {
    if let Err(e) = require_auth(&state, &headers) {
        return e.into_response();
    }
    let Some(surface) = MediaSurface::from_str(&body.surface) else {
        return api_error(StatusCode::BAD_REQUEST, "surface must be image, video or audio");
    };
    let prompt = body.prompt.trim().to_string();
    if prompt.is_empty() {
        return api_error(StatusCode::BAD_REQUEST, "a prompt is required");
    }
    if prompt.chars().count() > MAX_PROMPT_CHARS {
        return api_error(StatusCode::BAD_REQUEST, "the prompt is too long");
    }
    let aspect_raw = body.aspect.clone().unwrap_or_else(|| "1:1".to_string());
    let Some(aspect) = registry::normalize_aspect(&aspect_raw) else {
        return api_error(
            StatusCode::BAD_REQUEST,
            format!("unsupported aspect `{aspect_raw}`"),
        );
    };
    let audio_kind = non_empty(body.audio_kind.clone())
        .map(|kind| kind.to_ascii_lowercase())
        .unwrap_or_else(|| "speech".to_string());
    if !matches!(audio_kind.as_str(), "speech" | "sfx" | "music") {
        return api_error(StatusCode::BAD_REQUEST, "audioKind must be speech, sfx or music");
    }
    let source_item_id = non_empty(body.source_item_id.clone());
    let source_image = match (&source_item_id, surface) {
        (Some(id), MediaSurface::Image | MediaSurface::Video) => match resolve_source(id) {
            Ok(path) => Some(path),
            Err(message) => return api_error(StatusCode::BAD_REQUEST, message),
        },
        _ => None,
    };
    let Some(services) = crate::services::try_get_services() else {
        return api_error(StatusCode::SERVICE_UNAVAILABLE, "services are not initialised");
    };
    {
        let guard = jobs().lock();
        let active = guard
            .iter()
            .filter(|entry| entry.job.status == JobStatus::Running)
            .count();
        if active >= MAX_ACTIVE_JOBS {
            return api_error(
                StatusCode::TOO_MANY_REQUESTS,
                "too many generations are running; wait for one to finish",
            );
        }
    }
    let count = match surface {
        MediaSurface::Image => body.count.unwrap_or(1).clamp(1, 4),
        _ => 1,
    };
    let seconds = match surface {
        MediaSurface::Image => 0,
        MediaSurface::Video => body.seconds.unwrap_or(5).clamp(1, 60),
        MediaSurface::Audio => body.seconds.unwrap_or(15).clamp(1, 300),
    };
    let model = non_empty(body.model.clone()).filter(|m| !m.eq_ignore_ascii_case("auto"));
    let provider = non_empty(body.provider.clone());
    let title = non_empty(body.title.clone());
    let resolution = non_empty(body.resolution.clone())
        .map(|r| r.to_ascii_lowercase())
        .filter(|r| matches!(r.as_str(), "2k" | "4k"));
    let subdir = match surface {
        MediaSurface::Image => "images",
        MediaSurface::Video => "videos",
        MediaSurface::Audio => "audio",
    };
    let request = MediaRequest {
        surface,
        prompt: prompt.clone(),
        model: model.clone(),
        provider: provider.clone(),
        aspect: aspect.to_string(),
        audio_kind: audio_kind.clone(),
        voice: non_empty(body.voice.clone()),
        count,
        resolution,
        seconds,
        source_image,
        mask: None,
        fidelity: None,
        output_dir: crate::library::library_root().join("studio").join(subdir),
        stem: output_stem(surface),
    };
    let job = StudioJob {
        id: uuid::Uuid::new_v4().simple().to_string(),
        surface,
        prompt: prompt.clone(),
        title: title.clone(),
        model,
        provider,
        aspect: aspect.to_string(),
        count,
        seconds,
        audio_kind,
        source_item_id,
        status: JobStatus::Running,
        error: None,
        note: None,
        item_ids: Vec::new(),
        created_at: now_ms(),
        finished_at: None,
    };
    let job_id = job.id.clone();
    let config = services.config();
    let client = services
        .proxy_runtime()
        .build_client_with_timeouts("studio.media_generate", 600, 15);
    let library_source = GeneratedSource::tool(STUDIO_TOOL)
        .with_title(title)
        .with_prompt(&prompt);
    {
        let mut guard = jobs().lock();
        guard.push_front(JobEntry {
            job: job.clone(),
            handle: None,
        });
        prune(&mut guard);
    }
    let task_id = job_id.clone();
    let handle = tokio::spawn(async move {
        match run_media_request(&config, client, request).await {
            Ok(outcome) => {
                let item_ids = register_outputs(outcome.files.clone(), library_source).await;
                let note = match (outcome.size_note, outcome.stopped_early) {
                    (Some(size), Some(stopped)) => Some(format!("{size}; {stopped}")),
                    (Some(size), None) => Some(size),
                    (None, stopped) => stopped,
                };
                let model = outcome.model;
                let provider = outcome.provider_id;
                update_job(&task_id, move |job| {
                    job.status = JobStatus::Succeeded;
                    job.item_ids = item_ids;
                    job.note = note;
                    job.model = Some(model);
                    job.provider = Some(provider);
                    job.finished_at = Some(now_ms());
                });
            }
            Err(message) => {
                update_job(&task_id, move |job| {
                    job.status = JobStatus::Failed;
                    job.error = Some(message);
                    job.finished_at = Some(now_ms());
                });
            }
        }
    });
    if let Some(entry) = jobs()
        .lock()
        .iter_mut()
        .find(|entry| entry.job.id == job_id)
    {
        if entry.job.status == JobStatus::Running {
            entry.handle = Some(handle.abort_handle());
        }
    }
    Json(json!({ "job": job })).into_response()
}

pub async fn handle_studio_job_delete(
    State(state): State<AppState>,
    headers: HeaderMap,
    Path(id): Path<String>,
) -> Response {
    if let Err(e) = require_auth(&state, &headers) {
        return e.into_response();
    }
    let mut guard = jobs().lock();
    let Some(position) = guard.iter().position(|entry| entry.job.id == id) else {
        return api_error(StatusCode::NOT_FOUND, format!("job `{id}` not found"));
    };
    let running = guard
        .get(position)
        .is_some_and(|entry| entry.job.status == JobStatus::Running);
    if running {
        if let Some(entry) = guard.get_mut(position) {
            if let Some(handle) = entry.handle.take() {
                handle.abort();
            }
            entry.job.status = JobStatus::Cancelled;
            entry.job.finished_at = Some(now_ms());
        }
    } else {
        guard.remove(position);
    }
    Json(json!({ "ok": true, "cancelled": running })).into_response()
}
