// SPDX-License-Identifier: MIT
// Copyright (c) 2025-2026 SenWeaver
// Licensed under the MIT License.

use super::super::traits::{Tool, ToolResult};
use crate::code_intel;
use crate::security::SecurityPolicy;
use async_trait::async_trait;
use serde_json::json;
use std::sync::Arc;

pub struct CodeOutlineTool {
    security: Arc<SecurityPolicy>,
}

impl CodeOutlineTool {
    pub fn new(security: Arc<SecurityPolicy>) -> Self {
        Self { security }
    }
}

fn failure(message: impl Into<String>) -> ToolResult {
    ToolResult {
        success: false,
        output: String::new(),
        error: Some(message.into()),
    }
}

#[async_trait]
impl Tool for CodeOutlineTool {
    fn name(&self) -> &str {
        "code_outline"
    }

    fn description(&self) -> &str {
        "Return the structural outline (functions, classes, structs, traits, ...) of one source \
         file with 1-based line numbers, so you can read just the symbol you need with file_read \
         offset/limit. Uses tree-sitter when compiled with `code-intel`, otherwise a heuristic \
         scan. The path is relative to the workspace root (or absolute inside it)."
    }

    fn effect(&self) -> crate::tools::ToolEffect {
        crate::tools::ToolEffect::ReadOnly
    }

    fn parameters_schema(&self) -> serde_json::Value {
        json!({
            "type": "object",
            "properties": {
                "path": {
                    "type": "string",
                    "description": "Path to the source file (workspace-relative, or absolute inside the workspace)."
                },
                "language": {
                    "type": "string",
                    "description": "Optional explicit language id (rust, python, typescript, javascript, go, java, c, cpp)."
                }
            },
            "required": ["path"]
        })
    }

    async fn execute(&self, args: serde_json::Value) -> anyhow::Result<ToolResult> {
        let Some(path) = args
            .get("path")
            .and_then(|v| v.as_str())
            .map(str::trim)
            .filter(|s| !s.is_empty())
        else {
            return Ok(failure("missing 'path' parameter"));
        };
        let language = args
            .get("language")
            .and_then(|v| v.as_str())
            .map(str::trim)
            .filter(|s| !s.is_empty())
            .map(String::from);

        if !self.security.is_path_allowed(path) {
            return Ok(failure(format!("Path not allowed by security policy: {path}")));
        }
        let full_path = self.security.resolve_tool_path(path);
        let resolved = match tokio::fs::canonicalize(&full_path).await {
            Ok(p) => p,
            Err(e) if e.kind() == std::io::ErrorKind::NotFound => {
                return Ok(failure(format!(
                    "File not found: {path}. Paths are relative to the workspace root; use glob_search to locate the file."
                )));
            }
            Err(e) => return Ok(failure(format!("Failed to resolve {path}: {e}"))),
        };
        if !self.security.is_resolved_path_allowed(&resolved) {
            return Ok(failure(
                self.security.resolved_path_violation_message(&resolved),
            ));
        }
        if resolved.is_dir() {
            return Ok(failure(format!(
                "{path} is a directory; code_outline works on a single source file (use dir_list or glob_search to find one)."
            )));
        }

        let extract_outcome = {
            let resolved_owned = resolved.clone();
            tokio::task::spawn_blocking(move || {
                code_intel::extract_outline(&resolved_owned, language.as_deref())
            })
            .await
            .map_err(|e| anyhow::anyhow!("code_outline join error: {e}"))?
        };
        crate::session::record_observed_for_current_session(&resolved);
        match extract_outcome {
            Ok(entries) if entries.is_empty() => Ok(ToolResult {
                success: true,
                output: "(no outline entries found)".to_string(),
                error: None,
            }),
            Ok(entries) => {
                let mut buf = format!("Outline ({} entries)\n", entries.len());
                for e in entries {
                    buf.push_str(&format!(
                        "  {kind}: {name} (line {line})\n",
                        kind = e.kind,
                        name = e.name,
                        line = e.line
                    ));
                }
                Ok(ToolResult {
                    success: true,
                    output: buf,
                    error: None,
                })
            }
            Err(e) => Ok(failure(format!("code_outline failed for {path}: {e}"))),
        }
    }
}
