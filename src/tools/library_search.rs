// SPDX-License-Identifier: MIT
// Copyright (c) 2025-2026 SenWeaver
// Licensed under the MIT License.

use async_trait::async_trait;
use serde_json::{json, Value};

use super::traits::{Tool, ToolResult};

pub struct LibrarySearchTool;

impl LibrarySearchTool {
    pub fn new() -> Self {
        Self
    }
}

impl Default for LibrarySearchTool {
    fn default() -> Self {
        Self::new()
    }
}

fn human_size(bytes: u64) -> String {
    if bytes >= 1024 * 1024 {
        format!("{:.1} MB", bytes as f64 / (1024.0 * 1024.0))
    } else {
        format!("{} KB", (bytes / 1024).max(1))
    }
}

#[async_trait]
impl Tool for LibrarySearchTool {
    fn name(&self) -> &str {
        "library_search"
    }

    fn effect(&self) -> crate::tools::ToolEffect {
        crate::tools::ToolEffect::ReadOnly
    }

    fn description(&self) -> &str {
        "Search the user's library — every file they uploaded plus every deliverable produced by \
         earlier tasks (images, videos, audio, Word, Excel, PowerPoint, PDF, web pages). Matches \
         titles, tags, generation prompts and document text, and returns each item's id, type, \
         title, absolute path and a matching excerpt. Read or reuse a result through its path \
         (`file_read`, `pdf_read`, `media_generate source_image=…`, `document_convert`…)."
    }

    fn parameters_schema(&self) -> Value {
        json!({
            "type": "object",
            "required": ["query"],
            "properties": {
                "query": {
                    "type": "string",
                    "description": "Keywords or a description of the file you are looking for."
                },
                "kind": {
                    "type": "string",
                    "enum": ["image", "video", "audio", "document", "spreadsheet", "presentation", "pdf", "web", "text", "archive", "other"],
                    "description": "Optional file type filter."
                },
                "limit": {
                    "type": "integer",
                    "description": "Maximum number of results (1-30, default 10)."
                }
            }
        })
    }

    async fn execute(&self, args: Value) -> anyhow::Result<ToolResult> {
        let Some(query) = args
            .get("query")
            .and_then(Value::as_str)
            .map(str::trim)
            .filter(|q| !q.is_empty())
            .map(str::to_string)
        else {
            return Ok(ToolResult {
                success: false,
                output: String::new(),
                error: Some("Missing required parameter: 'query'".to_string()),
            });
        };
        let kind = args
            .get("kind")
            .and_then(Value::as_str)
            .and_then(crate::library::ItemKind::parse);
        let limit = args
            .get("limit")
            .and_then(Value::as_u64)
            .map(|n| n as usize)
            .unwrap_or(10)
            .clamp(1, 30);
        let Some(store) = crate::library::global() else {
            return Ok(ToolResult {
                success: false,
                output: String::new(),
                error: Some("The library is unavailable on this machine.".to_string()),
            });
        };
        let query_for_task = query.clone();
        let results = tokio::task::spawn_blocking(move || store.search(&query_for_task, kind, limit))
            .await
            .unwrap_or_default();
        if results.is_empty() {
            return Ok(ToolResult {
                success: true,
                output: format!("No library items matched `{query}`."),
                error: None,
            });
        }
        let mut out = format!("{} library item(s) for `{query}`:\n", results.len());
        for (index, (item, snippet)) in results.iter().enumerate() {
            out.push_str(&format!(
                "\n[{}] {} ({}, {}, {}{})\n    id: {}\n    path: {}\n",
                index + 1,
                item.title,
                item.kind.as_str(),
                human_size(item.size),
                item.origin.as_str(),
                item.tool
                    .as_deref()
                    .map(|tool| format!(" by {tool}"))
                    .unwrap_or_default(),
                item.id,
                item.path,
            ));
            if !item.exists {
                out.push_str("    (the file no longer exists on disk)\n");
            }
            if !snippet.trim().is_empty() {
                out.push_str(&format!("    excerpt: {}\n", snippet.replace('\n', " ")));
            }
        }
        Ok(ToolResult {
            success: true,
            output: out,
            error: None,
        })
    }
}
