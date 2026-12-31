// SPDX-License-Identifier: MIT
// Copyright (c) 2025-2026 SenWeaver
// Licensed under the MIT License.

use serde::{Deserialize, Serialize};

fn default_true() -> bool {
    true
}

fn default_chunk_tokens() -> usize {
    384
}

#[derive(Debug, Clone, Serialize, Deserialize)]
#[serde(rename_all = "camelCase")]
pub struct KnowledgeBaseMeta {
    pub id: String,
    pub name: String,
    #[serde(default)]
    pub description: String,
    #[serde(default = "default_true")]
    pub vector_search: bool,
    #[serde(default)]
    pub embedding_fingerprint: Option<String>,
    #[serde(default = "default_chunk_tokens")]
    pub chunk_tokens: usize,
    #[serde(default)]
    pub created_at: i64,
    #[serde(default)]
    pub updated_at: i64,
}

#[derive(Debug, Clone, Copy, PartialEq, Eq, Serialize, Deserialize)]
#[serde(rename_all = "lowercase")]
pub enum DocStatus {
    Pending,
    Indexing,
    Ready,
    Failed,
}

impl DocStatus {
    pub fn as_str(self) -> &'static str {
        match self {
            Self::Pending => "pending",
            Self::Indexing => "indexing",
            Self::Ready => "ready",
            Self::Failed => "failed",
        }
    }

    pub fn parse(raw: &str) -> Self {
        match raw {
            "indexing" => Self::Indexing,
            "ready" => Self::Ready,
            "failed" => Self::Failed,
            _ => Self::Pending,
        }
    }
}

#[derive(Debug, Clone, Serialize)]
#[serde(rename_all = "camelCase")]
pub struct DocumentRecord {
    pub id: String,
    pub name: String,
    pub source_path: Option<String>,
    pub source_url: Option<String>,
    pub stored_path: String,
    pub size: u64,
    pub sha256: String,
    pub status: DocStatus,
    pub error: Option<String>,
    pub chunk_count: u64,
    pub embedded: bool,
    pub created_at: i64,
    pub updated_at: i64,
}

#[derive(Debug, Clone, Default, Serialize)]
#[serde(rename_all = "camelCase")]
pub struct KnowledgeBaseStats {
    pub document_count: u64,
    pub chunk_count: u64,
    pub pending_count: u64,
    pub failed_count: u64,
    pub total_bytes: u64,
}

#[derive(Debug, Clone, Serialize)]
#[serde(rename_all = "camelCase")]
pub struct KnowledgeBaseSummary {
    #[serde(flatten)]
    pub meta: KnowledgeBaseMeta,
    #[serde(flatten)]
    pub stats: KnowledgeBaseStats,
    pub vector_ready: bool,
    pub needs_reindex: bool,
}

#[derive(Debug, Clone, Serialize)]
#[serde(rename_all = "camelCase")]
pub struct SearchHit {
    pub knowledge_base_id: String,
    pub knowledge_base_name: String,
    pub document_id: String,
    pub document_name: String,
    pub chunk_index: u64,
    pub heading: Option<String>,
    pub text: String,
    pub score: f32,
    pub keyword_rank: Option<usize>,
    pub vector_rank: Option<usize>,
}

#[derive(Debug, Clone, Default, Deserialize)]
#[serde(rename_all = "camelCase", default)]
pub struct KnowledgeBasePatch {
    pub name: Option<String>,
    pub description: Option<String>,
    pub vector_search: Option<bool>,
}
