// SPDX-License-Identifier: MIT
// Copyright (c) 2025-2026 SenWeaver
// Licensed under the MIT License.

use std::path::Path;

use serde::{Deserialize, Serialize};

#[derive(Debug, Clone, Copy, PartialEq, Eq, Serialize, Deserialize)]
#[serde(rename_all = "lowercase")]
pub enum ItemKind {
    Image,
    Video,
    Audio,
    Document,
    Spreadsheet,
    Presentation,
    Pdf,
    Web,
    Text,
    Archive,
    Other,
}

impl ItemKind {
    pub const ALL: [ItemKind; 11] = [
        Self::Image,
        Self::Video,
        Self::Audio,
        Self::Document,
        Self::Spreadsheet,
        Self::Presentation,
        Self::Pdf,
        Self::Web,
        Self::Text,
        Self::Archive,
        Self::Other,
    ];

    pub fn from_extension(ext: &str) -> Self {
        match ext.to_ascii_lowercase().as_str() {
            "png" | "jpg" | "jpeg" | "gif" | "webp" | "bmp" | "svg" | "avif" | "ico" | "tif"
            | "tiff" | "heic" => Self::Image,
            "mp4" | "mov" | "webm" | "mkv" | "avi" | "m4v" => Self::Video,
            "mp3" | "wav" | "m4a" | "ogg" | "flac" | "aac" | "opus" => Self::Audio,
            "docx" | "doc" | "odt" | "rtf" => Self::Document,
            "xlsx" | "xls" | "ods" | "csv" | "tsv" => Self::Spreadsheet,
            "pptx" | "ppt" | "odp" | "key" => Self::Presentation,
            "pdf" => Self::Pdf,
            "html" | "htm" => Self::Web,
            "md" | "markdown" | "txt" | "json" | "yaml" | "yml" | "toml" | "xml" | "log" => {
                Self::Text
            }
            "zip" | "7z" | "rar" | "tar" | "gz" | "tgz" | "senpkg" => Self::Archive,
            _ => Self::Other,
        }
    }

    pub fn from_path(path: &Path) -> Self {
        Self::from_extension(
            path.extension()
                .and_then(|ext| ext.to_str())
                .unwrap_or_default(),
        )
    }

    pub fn as_str(self) -> &'static str {
        match self {
            Self::Image => "image",
            Self::Video => "video",
            Self::Audio => "audio",
            Self::Document => "document",
            Self::Spreadsheet => "spreadsheet",
            Self::Presentation => "presentation",
            Self::Pdf => "pdf",
            Self::Web => "web",
            Self::Text => "text",
            Self::Archive => "archive",
            Self::Other => "other",
        }
    }

    pub fn parse(raw: &str) -> Option<Self> {
        Self::ALL
            .into_iter()
            .find(|kind| kind.as_str().eq_ignore_ascii_case(raw.trim()))
    }

    pub fn indexes_text(self) -> bool {
        matches!(
            self,
            Self::Document | Self::Spreadsheet | Self::Presentation | Self::Pdf | Self::Web | Self::Text
        )
    }
}

pub fn mime_for_path(path: &Path) -> &'static str {
    let ext = path
        .extension()
        .and_then(|ext| ext.to_str())
        .map(str::to_ascii_lowercase)
        .unwrap_or_default();
    match ext.as_str() {
        "png" => "image/png",
        "jpg" | "jpeg" => "image/jpeg",
        "gif" => "image/gif",
        "webp" => "image/webp",
        "bmp" => "image/bmp",
        "svg" => "image/svg+xml",
        "avif" => "image/avif",
        "ico" => "image/x-icon",
        "tif" | "tiff" => "image/tiff",
        "mp4" | "m4v" => "video/mp4",
        "mov" => "video/quicktime",
        "webm" => "video/webm",
        "mkv" => "video/x-matroska",
        "avi" => "video/x-msvideo",
        "mp3" => "audio/mpeg",
        "wav" => "audio/wav",
        "m4a" => "audio/mp4",
        "ogg" | "opus" => "audio/ogg",
        "flac" => "audio/flac",
        "aac" => "audio/aac",
        "pdf" => "application/pdf",
        "docx" => "application/vnd.openxmlformats-officedocument.wordprocessingml.document",
        "doc" => "application/msword",
        "xlsx" => "application/vnd.openxmlformats-officedocument.spreadsheetml.sheet",
        "xls" => "application/vnd.ms-excel",
        "pptx" => "application/vnd.openxmlformats-officedocument.presentationml.presentation",
        "ppt" => "application/vnd.ms-powerpoint",
        "csv" => "text/csv; charset=utf-8",
        "tsv" => "text/tab-separated-values; charset=utf-8",
        "html" | "htm" => "text/html; charset=utf-8",
        "md" | "markdown" => "text/markdown; charset=utf-8",
        "txt" | "log" => "text/plain; charset=utf-8",
        "json" => "application/json",
        "xml" => "application/xml",
        "zip" | "senpkg" => "application/zip",
        _ => "application/octet-stream",
    }
}

#[derive(Debug, Clone, Copy, PartialEq, Eq, Serialize, Deserialize)]
#[serde(rename_all = "lowercase")]
pub enum ItemOrigin {
    Upload,
    Generated,
}

impl ItemOrigin {
    pub fn as_str(self) -> &'static str {
        match self {
            Self::Upload => "upload",
            Self::Generated => "generated",
        }
    }

    pub fn parse(raw: &str) -> Option<Self> {
        match raw.trim() {
            "upload" => Some(Self::Upload),
            "generated" => Some(Self::Generated),
            _ => None,
        }
    }
}

#[derive(Debug, Clone, Serialize)]
#[serde(rename_all = "camelCase")]
pub struct LibraryItem {
    pub id: String,
    pub kind: ItemKind,
    pub title: String,
    pub file_name: String,
    pub path: String,
    pub origin: ItemOrigin,
    pub tool: Option<String>,
    pub session_id: Option<String>,
    pub project_id: Option<String>,
    pub mime: String,
    pub size: u64,
    pub deck_dir: Option<String>,
    pub prompt: Option<String>,
    pub favorite: bool,
    pub tags: Vec<String>,
    pub collection_ids: Vec<String>,
    pub exists: bool,
    pub created_at: i64,
    pub updated_at: i64,
}

#[derive(Debug, Clone, Serialize)]
#[serde(rename_all = "camelCase")]
pub struct Collection {
    pub id: String,
    pub name: String,
    pub description: String,
    pub item_count: u64,
    pub created_at: i64,
    pub updated_at: i64,
}

#[derive(Debug, Clone, Default, Deserialize)]
#[serde(rename_all = "camelCase", default)]
pub struct ListQuery {
    pub kind: Option<String>,
    pub collection_id: Option<String>,
    pub query: Option<String>,
    pub favorite: Option<bool>,
    pub tag: Option<String>,
    pub session_id: Option<String>,
    pub project_id: Option<String>,
    pub origin: Option<String>,
    pub sort: Option<String>,
    pub limit: Option<usize>,
    pub offset: Option<usize>,
}

#[derive(Debug, Clone, Default, Deserialize)]
#[serde(rename_all = "camelCase", default)]
pub struct ItemPatch {
    pub title: Option<String>,
    pub tags: Option<Vec<String>>,
    pub favorite: Option<bool>,
    pub project_id: Option<String>,
    pub clear_project: Option<bool>,
}

#[derive(Debug, Clone, Default)]
pub struct ImportOptions {
    pub title: Option<String>,
    pub tags: Vec<String>,
    pub collection_id: Option<String>,
    pub project_id: Option<String>,
    pub session_id: Option<String>,
}

#[derive(Debug, Clone, Default)]
pub struct GeneratedSource {
    pub tool: String,
    pub session_id: Option<String>,
    pub project_id: Option<String>,
    pub title: Option<String>,
    pub deck_dir: Option<String>,
    pub prompt: Option<String>,
}

impl GeneratedSource {
    pub fn tool(name: &str) -> Self {
        Self {
            tool: name.to_string(),
            ..Self::default()
        }
    }

    pub fn with_session(mut self, session_id: &str) -> Self {
        let trimmed = session_id.trim();
        if !trimmed.is_empty() {
            self.session_id = Some(trimmed.trim_start_matches("gw_").to_string());
        }
        self
    }

    pub fn with_title(mut self, title: Option<String>) -> Self {
        self.title = title.filter(|t| !t.trim().is_empty());
        self
    }

    pub fn with_deck_dir(mut self, deck_dir: &Path) -> Self {
        self.deck_dir = Some(crate::util::strip_verbatim_prefix(deck_dir.to_path_buf()).to_string_lossy().into_owned());
        self
    }

    pub fn with_prompt(mut self, prompt: &str) -> Self {
        let trimmed = prompt.trim();
        if !trimmed.is_empty() {
            self.prompt = Some(trimmed.chars().take(2000).collect());
        }
        self
    }
}
