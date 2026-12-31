// SPDX-License-Identifier: MIT
// Copyright (c) 2025-2026 SenWeaver
// Licensed under the MIT License.

use super::adapters::{audio, image, video, MediaJob};
use super::credentials;
use super::registry::{self, MediaSurface};
use crate::security::policy::ToolOperation;
use crate::security::SecurityPolicy;
use crate::tools::traits::{Tool, ToolResult};
use async_trait::async_trait;
use serde_json::json;
use std::path::PathBuf;
use std::sync::Arc;

const DEFAULT_TOOL_TIMEOUT_SECS: u64 = 600;
const BUDGET_RESERVE_SECS: u64 = 15;
const MIN_BUDGET_SECS: u64 = 30;
const MAX_BUDGET_SECS: u64 = 1800;

pub struct MediaGenTool {
    security: Arc<SecurityPolicy>,
}

pub struct MediaRequest {
    pub surface: MediaSurface,
    pub prompt: String,
    pub model: Option<String>,
    pub provider: Option<String>,
    pub aspect: String,
    pub audio_kind: String,
    pub voice: Option<String>,
    pub count: usize,
    pub resolution: Option<String>,
    pub seconds: u32,
    pub source_image: Option<PathBuf>,
    pub mask: Option<PathBuf>,
    pub fidelity: Option<String>,
    pub output_dir: PathBuf,
    pub stem: String,
}

pub struct MediaOutcome {
    pub files: Vec<PathBuf>,
    pub provider_id: String,
    pub model: String,
    pub size_note: Option<String>,
    pub stopped_early: Option<String>,
}

fn safe_stem(name: &str, fallback: &str) -> String {
    let stem = PathBuf::from(name)
        .file_stem()
        .map(|s| s.to_string_lossy().to_string())
        .filter(|s| !s.trim().is_empty())
        .unwrap_or_else(|| fallback.to_string());
    stem.chars()
        .map(|c| if c.is_alphanumeric() || c == '-' || c == '_' { c } else { '_' })
        .collect()
}

fn unique_output_path(dir: &std::path::Path, stem: &str, ext: &str) -> PathBuf {
    let mut path = dir.join(format!("{stem}.{ext}"));
    let mut k = 2;
    while path.exists() {
        path = dir.join(format!("{stem}-{k}.{ext}"));
        k += 1;
    }
    path
}

fn infer_provider(surface: MediaSurface, model: &str) -> Option<String> {
    if registry::is_fal_model(model) {
        return Some("fal".to_string());
    }
    if surface == MediaSurface::Image && registry::is_gemini_image_model(model) {
        return Some("gemini".to_string());
    }
    let lower = model.trim().to_ascii_lowercase();
    if lower.starts_with("gpt-image") || lower.starts_with("dall-e") {
        return Some("openai".to_string());
    }
    registry::provider_for_known_model(surface, model)
}

fn time_budget(config: &crate::config::schema::Config) -> std::time::Duration {
    let tool_timeout = config
        .pacing
        .tool_timeout_secs
        .filter(|secs| *secs > 0)
        .unwrap_or(DEFAULT_TOOL_TIMEOUT_SECS);
    std::time::Duration::from_secs(
        tool_timeout
            .saturating_sub(BUDGET_RESERVE_SECS)
            .clamp(MIN_BUDGET_SECS, MAX_BUDGET_SECS),
    )
}

pub fn default_model(
    config: &crate::config::schema::Config,
    surface: MediaSurface,
    audio_kind: &str,
) -> Result<(String, String), String> {
    let wanted = registry::model_type_for(surface, audio_kind);
    if let Some(found) = credentials::configured_models_of_type(config, wanted)
        .into_iter()
        .find(|m| credentials::provider_has_key(config, &m.provider_id))
    {
        return Ok((found.model, found.provider_id));
    }
    let wants_effects = surface == MediaSurface::Audio && audio_kind != "speech";
    let mut hints: Vec<String> = Vec::new();
    for entry in registry::known_models(surface) {
        if surface == MediaSurface::Audio && wants_effects != entry.id.contains("sfx") {
            continue;
        }
        if credentials::provider_has_key(config, entry.provider) {
            return Ok((entry.id.to_string(), entry.provider.to_string()));
        }
        let hint = format!(
            "{} (model `{}`): {}",
            entry.provider,
            entry.id,
            credentials::key_setup_hint(config, entry.provider)
        );
        if !hints.contains(&hint) {
            hints.push(hint);
        }
    }
    Err(format!(
        "No {} model can be used: none of the providers that offer one has an API key. Configure one of them, or pass `model` explicitly:\n- {}",
        surface.as_str(),
        hints.join("\n- ")
    ))
}

fn size_note(family: &str, model: &str, aspect: &str, resolution: Option<&str>) -> String {
    if registry::is_fal_model(model) {
        return match resolution.and_then(|res| registry::aspect_to_pixels(aspect, res)) {
            Some((w, h)) => format!("size {w}x{h}"),
            None => format!("size preset {}", registry::aspect_to_fal_size(aspect)),
        };
    }
    if let Some(note) = registry::provider_size_note(family, model, aspect, resolution) {
        return note;
    }
    let resolution_note = if resolution.is_some() {
        " (2k/4k output depends on the provider)"
    } else {
        ""
    };
    if family == "gemini" || family == "openrouter" || registry::is_gemini_image_model(model) {
        return format!("aspect {aspect} requested from the model{resolution_note}");
    }
    format!("size {}{resolution_note}", registry::openai_image_size(model, aspect))
}

pub async fn run_media_request(
    config: &crate::config::schema::Config,
    client: reqwest::Client,
    request: MediaRequest,
) -> Result<MediaOutcome, String> {
    let (model, provider_hint) = match request.model.clone() {
        Some(model) => {
            let listed = credentials::provider_for_model(config, &model).is_some();
            let hint = request.provider.clone().or_else(|| {
                if listed {
                    None
                } else {
                    infer_provider(request.surface, &model)
                }
            });
            let usable = credentials::resolve(config, hint.as_deref(), &model)
                .api_key
                .is_some();
            if usable || listed {
                (model, hint)
            } else {
                let (fallback_model, found) =
                    default_model(config, request.surface, &request.audio_kind)?;
                (fallback_model, Some(found))
            }
        }
        None => {
            let (model, found) = default_model(config, request.surface, &request.audio_kind)?;
            (model, Some(request.provider.clone().unwrap_or(found)))
        }
    };
    let resolved = credentials::resolve(config, provider_hint.as_deref(), &model);
    if resolved.api_key.is_none() {
        return Err(format!(
            "provider '{}' has no API key for model '{model}': {}",
            resolved.provider_id, resolved.key_hint
        ));
    }
    tokio::fs::create_dir_all(&request.output_dir)
        .await
        .map_err(|e| {
            format!(
                "could not create the output directory {}: {e}",
                request.output_dir.display()
            )
        })?;

    let (_, default_ext) = match request.surface {
        MediaSurface::Image => ("images", MediaSurface::Image.extension(None)),
        MediaSurface::Video => ("videos", MediaSurface::Video.extension(None)),
        MediaSurface::Audio => (
            "audio",
            MediaSurface::Audio.extension(Some(&request.audio_kind)),
        ),
    };
    let budget = time_budget(config);
    let deadline = tokio::time::Instant::now() + budget;
    let iterations = if request.surface == MediaSurface::Image {
        request.count.clamp(1, 4)
    } else {
        1
    };
    let surface_label = request.surface.as_str();
    let mut files: Vec<PathBuf> = Vec::new();
    let mut stopped_early: Option<String> = None;
    for i in 0..iterations {
        let job = MediaJob {
            client: client.clone(),
            provider: resolved.clone(),
            model: model.clone(),
            prompt: request.prompt.clone(),
            aspect: request.aspect.clone(),
            seconds: request.seconds,
            voice: request.voice.clone(),
            audio_kind: request.audio_kind.clone(),
            resolution: request.resolution.clone(),
            source_image: request.source_image.clone(),
            mask: request.mask.clone(),
            fidelity: request.fidelity.clone(),
        };
        let generation = async {
            match request.surface {
                MediaSurface::Image => image::generate(&job).await,
                MediaSurface::Video => video::generate(&job).await,
                MediaSurface::Audio => audio::generate(&job).await,
            }
        };
        let failure = match tokio::time::timeout_at(deadline, generation).await {
            Err(_) => Some(format!(
                "{surface_label} generation did not finish within {}s (provider '{}', model '{model}'). The provider may still be working; retry later, lower the duration or resolution, or choose a faster model.",
                budget.as_secs(),
                resolved.provider_id
            )),
            Ok(Err(e)) => Some(format!(
                "{surface_label} generation failed (provider '{}', model '{model}'): {e}",
                resolved.provider_id
            )),
            Ok(Ok(bytes)) if bytes.is_empty() || registry::looks_like_text_payload(&bytes) => {
                let excerpt: String = String::from_utf8_lossy(&bytes).chars().take(300).collect();
                Some(format!(
                    "provider '{}' returned no {surface_label} data for model '{model}': {}",
                    resolved.provider_id,
                    if excerpt.trim().is_empty() { "(empty response)" } else { excerpt.trim() }
                ))
            }
            Ok(Ok(bytes)) => {
                let ext = registry::sniff_media_extension(&bytes).unwrap_or(default_ext);
                let name_base = if iterations > 1 {
                    format!("{}_{}", request.stem, i + 1)
                } else {
                    request.stem.clone()
                };
                let path = unique_output_path(&request.output_dir, &name_base, ext);
                tokio::fs::write(&path, &bytes)
                    .await
                    .map_err(|e| format!("could not write {}: {e}", path.display()))?;
                files.push(crate::util::strip_verbatim_prefix(path));
                None
            }
        };
        if let Some(message) = failure {
            if files.is_empty() {
                return Err(message);
            }
            stopped_early = Some(message);
            break;
        }
    }
    let size_note = (request.surface == MediaSurface::Image).then(|| {
        size_note(
            &resolved.family,
            &model,
            &request.aspect,
            request.resolution.as_deref(),
        )
    });
    Ok(MediaOutcome {
        files,
        provider_id: resolved.provider_id,
        model,
        size_note,
        stopped_early,
    })
}

impl MediaGenTool {
    pub fn new(security: Arc<SecurityPolicy>) -> Self {
        Self { security }
    }

    fn workspace_root(&self) -> PathBuf {
        crate::session::current_session_context()
            .map(|session| PathBuf::from(session.workspace_dir))
            .filter(|dir| dir.is_absolute())
            .unwrap_or_else(|| self.security.workspace_dir())
    }

    fn u64_arg(args: &serde_json::Value, keys: &[&str]) -> Option<u64> {
        for key in keys {
            if let Some(v) = args.get(*key) {
                if let Some(n) = v.as_u64() {
                    return Some(n);
                }
                if let Some(s) = v.as_str() {
                    if let Ok(n) = s.trim().trim_end_matches('s').parse::<u64>() {
                        return Some(n);
                    }
                }
            }
        }
        None
    }

    fn str_arg<'a>(args: &'a serde_json::Value, keys: &[&str]) -> Option<&'a str> {
        for key in keys {
            if let Some(s) = args.get(*key).and_then(|v| v.as_str()) {
                let trimmed = s.trim();
                if !trimmed.is_empty() {
                    return Some(trimmed);
                }
            }
        }
        None
    }

    async fn resolve_workspace_file(&self, raw: &str, what: &str) -> anyhow::Result<PathBuf> {
        let workspace_dir = self.workspace_root();
        let cleaned = raw.replace('\\', "/");
        let p = PathBuf::from(&cleaned);
        let abs = if p.is_absolute() {
            p
        } else {
            workspace_dir.join(p)
        };
        let canon = tokio::fs::canonicalize(&abs)
            .await
            .map_err(|_| anyhow::anyhow!("{what} `{raw}` not found in the workspace"))?;
        let ws = tokio::fs::canonicalize(&workspace_dir)
            .await
            .unwrap_or_else(|_| workspace_dir.clone());
        let library = tokio::fs::canonicalize(crate::library::library_root())
            .await
            .unwrap_or_else(|_| crate::library::library_root());
        if !canon.starts_with(&ws) && !canon.starts_with(&library) {
            anyhow::bail!("{what} `{raw}` resolves outside the workspace and the library");
        }
        if !canon.is_file() {
            anyhow::bail!("{what} `{raw}` is not a file");
        }
        Ok(canon)
    }

    fn rejected(message: impl Into<String>) -> ToolResult {
        ToolResult {
            success: false,
            output: String::new(),
            error: Some(message.into()),
        }
    }

    fn resolve_output_dir(&self, raw: Option<&str>, subdir: &str) -> Result<PathBuf, String> {
        let base = self.workspace_root();
        let Some(raw) = raw else {
            return Ok(base.join(subdir));
        };
        let cleaned = raw.trim().replace('\\', "/");
        let rel = std::path::Path::new(&cleaned);
        if rel.is_absolute() || cleaned.starts_with('/') || cleaned.contains(':') {
            return Err(format!(
                "`output_dir` must be a relative path inside the workspace (got `{raw}`)."
            ));
        }
        if rel
            .components()
            .any(|c| !matches!(c, std::path::Component::Normal(_) | std::path::Component::CurDir))
        {
            return Err(format!("`output_dir` must not contain `..` (got `{raw}`)."));
        }
        let target = base.join(rel);
        std::fs::create_dir_all(&target)
            .map_err(|e| format!("could not create `output_dir` `{raw}`: {e}"))?;
        let canonical_base = std::fs::canonicalize(&base).unwrap_or_else(|_| base.clone());
        let canonical_target = std::fs::canonicalize(&target).unwrap_or_else(|_| target.clone());
        if !crate::util::path_is_within(&canonical_target, &canonical_base) {
            return Err(format!("`output_dir` `{raw}` resolves outside the workspace."));
        }
        Ok(crate::util::strip_verbatim_prefix(canonical_target))
    }

    async fn run(&self, args: serde_json::Value) -> anyhow::Result<ToolResult> {
        let surface_raw = args
            .get("surface")
            .and_then(|v| v.as_str())
            .unwrap_or_default();
        let Some(surface) = MediaSurface::from_str(surface_raw) else {
            return Ok(Self::rejected(
                "Missing/invalid 'surface' (expected image|video|audio)",
            ));
        };
        let Some(prompt) = Self::str_arg(&args, &["prompt"]).map(str::to_string) else {
            return Ok(Self::rejected("Missing required parameter: 'prompt'"));
        };
        let model = Self::str_arg(&args, &["model"])
            .filter(|s| !s.eq_ignore_ascii_case("auto"))
            .map(str::to_string);
        let provider = Self::str_arg(&args, &["provider"]).map(str::to_string);
        let aspect_raw = Self::str_arg(&args, &["aspect"]).unwrap_or("1:1");
        let Some(aspect) = registry::normalize_aspect(aspect_raw) else {
            return Ok(Self::rejected(format!(
                "Unsupported aspect `{aspect_raw}`; use one of {}.",
                registry::SUPPORTED_ASPECTS.join(", ")
            )));
        };
        let audio_kind = Self::str_arg(&args, &["audio_kind"])
            .map(str::to_ascii_lowercase)
            .unwrap_or_else(|| "speech".to_string());
        if !matches!(audio_kind.as_str(), "speech" | "sfx" | "music") {
            return Ok(Self::rejected(format!(
                "Unsupported audio_kind `{audio_kind}`; use speech, sfx or music."
            )));
        }
        let count = Self::u64_arg(&args, &["count"]).unwrap_or(1).clamp(1, 4) as usize;
        let resolution = Self::str_arg(&args, &["resolution"])
            .map(str::to_ascii_lowercase)
            .filter(|s| matches!(s.as_str(), "2k" | "4k"));
        let seconds = Self::u64_arg(&args, &["length", "duration"]).unwrap_or(match surface {
            MediaSurface::Video => 5,
            MediaSurface::Audio => 15,
            MediaSurface::Image => 0,
        }) as u32;

        let mut source_image: Option<PathBuf> = None;
        let mut mask: Option<PathBuf> = None;
        let mut fidelity: Option<String> = None;
        if matches!(surface, MediaSurface::Image | MediaSurface::Video) {
            if let Some(raw) = Self::str_arg(&args, &["source_image"]) {
                match self.resolve_workspace_file(raw, "source_image").await {
                    Ok(p) => source_image = Some(p),
                    Err(e) => return Ok(Self::rejected(e.to_string())),
                }
            }
        }
        if surface == MediaSurface::Image {
            if let Some(raw) = Self::str_arg(&args, &["mask"]) {
                if source_image.is_none() {
                    return Ok(Self::rejected(
                        "'mask' requires 'source_image' — a mask only makes sense when editing an existing image",
                    ));
                }
                match self.resolve_workspace_file(raw, "mask").await {
                    Ok(p) => mask = Some(p),
                    Err(e) => return Ok(Self::rejected(e.to_string())),
                }
            }
            fidelity = Self::str_arg(&args, &["fidelity"])
                .map(str::to_ascii_lowercase)
                .filter(|f| matches!(f.as_str(), "high" | "low"));
        }

        let subdir = match surface {
            MediaSurface::Image => "images",
            MediaSurface::Video => "videos",
            MediaSurface::Audio => "audio",
        };
        let output_dir = match self.resolve_output_dir(Self::str_arg(&args, &["output_dir"]), subdir) {
            Ok(dir) => dir,
            Err(message) => return Ok(Self::rejected(message)),
        };
        let filename = Self::str_arg(&args, &["filename"]).unwrap_or("media");
        let stem = match (source_image.as_deref(), Self::str_arg(&args, &["filename"])) {
            (Some(source), None) if surface == MediaSurface::Image => {
                let src_stem = source
                    .file_stem()
                    .map(|s| safe_stem(&s.to_string_lossy(), "media"))
                    .unwrap_or_else(|| "media".to_string());
                format!("{src_stem}-edit")
            }
            _ => safe_stem(filename, "media"),
        };

        let Some(services) = crate::services::try_get_services() else {
            return Ok(Self::rejected(
                "media generation blocked: service container unavailable (fail-closed)",
            ));
        };
        let config = services.config();
        let client = services
            .proxy_runtime()
            .build_client_with_timeouts("tool.media_generate", 600, 15);
        let edited = source_image.is_some();
        let masked = mask.is_some();
        let request = MediaRequest {
            surface,
            prompt: prompt.clone(),
            model,
            provider,
            aspect: aspect.to_string(),
            audio_kind,
            voice: Self::str_arg(&args, &["voice"]).map(str::to_string),
            count,
            resolution,
            seconds,
            source_image,
            mask,
            fidelity,
            output_dir,
            stem,
        };
        let outcome = match run_media_request(&config, client, request).await {
            Ok(outcome) => outcome,
            Err(message) => return Ok(Self::rejected(message)),
        };
        for path in &outcome.files {
            crate::session::record_write_for_current_session(path);
            crate::library::register_tool_output(path, "media_generate", None, Some(&prompt));
        }
        let mode_label = match (surface, edited, masked) {
            (MediaSurface::Image, true, true) => "edited (masked region repaint)",
            (MediaSurface::Image, true, false) => "edited (whole-image)",
            (MediaSurface::Video, true, _) => "generated from the reference image",
            _ => "generated",
        };
        let mut output = format!(
            "{} {} {} via provider '{}' (model '{}').",
            outcome.files.len(),
            surface.as_str(),
            mode_label,
            outcome.provider_id,
            outcome.model,
        );
        if let Some(note) = outcome.size_note.as_deref() {
            output.push_str(&format!(" Output {note}."));
        }
        let listed: Vec<String> = outcome
            .files
            .iter()
            .map(|p| p.display().to_string())
            .collect();
        output.push_str(&format!(
            "\nFiles (also saved to the user's library):\n{}",
            listed.join("\n")
        ));
        if let Some(reason) = outcome.stopped_early {
            output.push_str(&format!(
                "\nStopped after {} file(s): {reason}",
                outcome.files.len()
            ));
        }
        Ok(ToolResult {
            success: true,
            output,
            error: None,
        })
    }
}

#[async_trait]
impl Tool for MediaGenTool {
    fn name(&self) -> &str {
        "media_generate"
    }

    fn effect(&self) -> crate::tools::ToolEffect {
        crate::tools::ToolEffect::WritesFiles
    }

    fn description(&self) -> &str {
        "Generate or edit real media files — images, videos and audio — through the user's \
         configured media providers (OpenAI, Gemini, fal, Alibaba Cloud Bailian/DashScope, \
         Volcengine Ark, Kling, MiniMax, Zhipu and more), reusing their credentials and base URLs. \
         Image editing: pass 'source_image' (workspace path) for whole-image instruction edits, \
         plus 'mask' for masked-region repaint (white = repaint); edited results are written as \
         NEW files. Video: text-to-video, or image-to-video when 'source_image' is given. Outputs \
         are saved into the workspace (images/ videos/ audio/ by default) and registered in the \
         user's library; the result lists the file paths."
    }

    fn parameters_schema(&self) -> serde_json::Value {
        json!({
            "type": "object",
            "required": ["surface", "prompt"],
            "properties": {
                "surface": {
                    "type": "string",
                    "enum": ["image", "video", "audio"],
                    "description": "Media surface to generate."
                },
                "prompt": {
                    "type": "string",
                    "description": "Generation prompt. For speech audio this is the text to read aloud."
                },
                "model": {
                    "type": "string",
                    "description": "Model id from the configured providers. When omitted, the first configured model of this media type whose provider has an API key is used."
                },
                "provider": {
                    "type": "string",
                    "description": "Optional provider id override; otherwise inferred from the model or the default provider."
                },
                "aspect": {
                    "type": "string",
                    "enum": ["1:1", "16:9", "9:16", "4:3", "3:4"],
                    "description": "Aspect ratio. It is mapped to a size the chosen model accepts; the result reports the size used."
                },
                "length": {
                    "type": "integer",
                    "description": "Video length in seconds."
                },
                "duration": {
                    "type": "integer",
                    "description": "Audio duration in seconds."
                },
                "voice": {
                    "type": "string",
                    "description": "Voice id/name for speech audio."
                },
                "audio_kind": {
                    "type": "string",
                    "enum": ["speech", "sfx", "music"],
                    "description": "Audio kind (default speech). sfx and music need a sound-generation model such as 'elevenlabs-sfx'; speech-only models reject them."
                },
                "count": {
                    "type": "integer",
                    "description": "Number of images to generate (1-4, image surface only)."
                },
                "source_image": {
                    "type": "string",
                    "description": "Workspace-relative (or library) path of an EXISTING image. Image surface: edit it (with 'mask' → masked repaint, without → whole-image instruction edit); the result is a NEW file. Video surface: animate it (image-to-video) on providers that support it."
                },
                "mask": {
                    "type": "string",
                    "description": "Image surface only: workspace-relative path of a grayscale mask PNG (WHITE = region to repaint, BLACK = keep). Requires 'source_image'."
                },
                "fidelity": {
                    "type": "string",
                    "enum": ["high", "low"],
                    "description": "Image edit only: how closely the untouched parts must match the source (high = preserve faithfully, default)."
                },
                "resolution": {
                    "type": "string",
                    "enum": ["2k", "4k"],
                    "description": "Optional high-resolution request for image surface (provider permitting)."
                },
                "filename": {
                    "type": "string",
                    "description": "Output filename stem (default 'media'). The extension follows the actual file format returned by the provider."
                },
                "output_dir": {
                    "type": "string",
                    "description": "Optional output folder relative to the workspace, e.g. `.senwork/decks/q3-review/assets` for deck images. Defaults to images/, videos/ or audio/."
                }
            }
        })
    }

    async fn execute(&self, args: serde_json::Value) -> anyhow::Result<ToolResult> {
        if let Err(error) = self
            .security
            .enforce_tool_operation(ToolOperation::Act, "media_generate")
        {
            return Ok(ToolResult {
                success: false,
                output: String::new(),
                error: Some(error),
            });
        }
        self.run(args).await
    }
}
