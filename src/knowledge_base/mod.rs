// SPDX-License-Identifier: MIT
// Copyright (c) 2025-2026 SenWeaver
// Licensed under the MIT License.

pub mod embedding;
pub mod manager;
pub mod parse;
pub mod store;
pub mod text;
pub mod types;
pub mod web;

pub use embedding::{EmbeddingOption, EmbeddingPreference};
pub use manager::{
    global, knowledge_root, EmbeddingStatus, EmbeddingTestResult, KnowledgeBaseManager,
};
pub use types::{
    DocStatus, DocumentRecord, KnowledgeBaseMeta, KnowledgeBasePatch, KnowledgeBaseSummary,
    SearchHit,
};

pub fn format_hits_for_prompt(hits: &[SearchHit], max_chars_per_hit: usize, query: &str) -> String {
    let mut out = String::new();
    for (index, hit) in hits.iter().enumerate() {
        let excerpt = text::excerpt_around(&hit.text, query, max_chars_per_hit);
        out.push_str(&format!(
            "[{}] {} — {}{}\n{}\n\n",
            index + 1,
            hit.document_name,
            hit.knowledge_base_name,
            hit.heading
                .as_deref()
                .map(|h| format!(" · {}", h.trim_start_matches('#').trim()))
                .unwrap_or_default(),
            excerpt
        ));
    }
    out.trim_end().to_string()
}
