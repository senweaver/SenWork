// SPDX-License-Identifier: MIT
// Copyright (c) 2025-2026 SenWeaver
// Licensed under the MIT License.

use std::path::{Path, PathBuf};

use async_trait::async_trait;
use serde_json::json;

use super::super::traits::{Tool, ToolResult};

const MAX_SNIPPET_LINES: usize = 6;
const MAX_SNIPPET_LINE_CHARS: usize = 240;

pub struct CodebaseSearchTool;

impl CodebaseSearchTool {
    pub fn new() -> Self {
        Self
    }
}

impl Default for CodebaseSearchTool {
    fn default() -> Self {
        Self::new()
    }
}

fn resolve_workspace() -> PathBuf {
    crate::session::current_session_context()
        .map(|c| PathBuf::from(c.workspace_dir))
        .filter(|p| !p.as_os_str().is_empty())
        .or_else(|| std::env::current_dir().ok())
        .unwrap_or_else(|| PathBuf::from("."))
}

fn display_path(path: &Path, workspace: &Path, workspace_canon: Option<&Path>) -> String {
    let candidates = [Some(workspace), workspace_canon];
    for base in candidates.into_iter().flatten() {
        if let Some(rel) = crate::util::path_relative_to(path, base) {
            if !rel.as_os_str().is_empty() {
                return rel.to_string_lossy().replace('\\', "/");
            }
        }
        if cfg!(windows) {
            let child = crate::util::strip_verbatim_prefix(path.to_path_buf())
                .to_string_lossy()
                .replace('\\', "/");
            let base = crate::util::strip_verbatim_prefix(base.to_path_buf())
                .to_string_lossy()
                .replace('\\', "/");
            let base = base.trim_end_matches('/');
            if child.len() > base.len() + 1
                && child.is_char_boundary(base.len())
                && child[..base.len()].eq_ignore_ascii_case(base)
                && child.as_bytes()[base.len()] == b'/'
            {
                return child[base.len() + 1..].to_string();
            }
        }
    }
    crate::util::strip_verbatim_prefix(path.to_path_buf())
        .to_string_lossy()
        .replace('\\', "/")
}

fn clip_snippet_line(line: &str) -> String {
    let line = line.trim_end_matches('\r');
    match line.char_indices().nth(MAX_SNIPPET_LINE_CHARS) {
        Some((idx, _)) => format!("{}\u{2026}", &line[..idx]),
        None => line.to_string(),
    }
}

#[async_trait]
impl Tool for CodebaseSearchTool {
    fn name(&self) -> &str {
        "codebase_search"
    }

    fn description(&self) -> &str {
        "Semantic + lexical search over the indexed codebase. Give a natural-language question \
         (e.g. \"where is the websocket auth handled?\") and get back the most relevant code \
         locations. Each result is a line `<n>. <path>:<line>` (workspace-relative path with \
         forward slashes, 1-based line) followed by up to 6 snippet lines indented by 4 spaces. \
         Fuses the dense vector index (when enabled) with the lexical index via reciprocal-rank \
         fusion. Prefer this over content_search when you don't know the exact symbols or \
         strings to grep for."
    }

    fn effect(&self) -> crate::tools::ToolEffect {
        crate::tools::ToolEffect::ReadOnly
    }

    fn parameters_schema(&self) -> serde_json::Value {
        json!({
            "type": "object",
            "properties": {
                "query": {
                    "type": "string",
                    "description": "Natural-language description of what you are looking for."
                },
                "top_k": {
                    "type": "integer",
                    "description": "Maximum number of results to return (default 8, max 25)."
                }
            },
            "required": ["query"]
        })
    }

    async fn execute(&self, args: serde_json::Value) -> anyhow::Result<ToolResult> {
        let query = args
            .get("query")
            .and_then(|v| v.as_str())
            .map(str::trim)
            .filter(|s| !s.is_empty())
            .ok_or_else(|| anyhow::anyhow!("Missing 'query' parameter"))?;
        let top_k = args
            .get("top_k")
            .and_then(|v| v.as_u64())
            .map(|n| n.clamp(1, 25) as usize)
            .unwrap_or(8);

        let workspace = resolve_workspace();
        let Some(source) = crate::agent::loop_::services::rag_source(&workspace) else {
            return Ok(ToolResult {
                success: false,
                output: String::new(),
                error: Some(
                    "Code search index is unavailable (code_rag disabled or not initialized)."
                        .to_string(),
                ),
            });
        };

        let hits = source.retrieve(query, top_k).await;
        if hits.is_empty() {
            return Ok(ToolResult {
                success: true,
                output: format!("No codebase matches for query: {query}"),
                error: None,
            });
        }

        let workspace_canon = std::fs::canonicalize(&workspace).ok();
        let mut out = String::with_capacity(256);
        out.push_str(&format!("Codebase search results for: {query}\n\n"));
        for (i, hit) in hits.iter().enumerate() {
            let rel = display_path(&hit.path, &workspace, workspace_canon.as_deref());
            out.push_str(&format!("{}. {}:{}\n", i + 1, rel, hit.line));
            let snippet = hit.snippet.trim_end();
            if !snippet.is_empty() {
                for line in snippet.lines().take(MAX_SNIPPET_LINES) {
                    out.push_str("    ");
                    out.push_str(&clip_snippet_line(line));
                    out.push('\n');
                }
            }
            out.push('\n');
        }

        Ok(ToolResult {
            success: true,
            output: out,
            error: None,
        })
    }
}
