// SPDX-License-Identifier: MIT
// Copyright (c) 2025-2026 SenWeaver
// Licensed under the MIT License.

use super::traits::{Tool, ToolResult};
use crate::security::SecurityPolicy;
use async_trait::async_trait;
use serde_json::json;
use std::sync::Arc;

const SUPPORTED_EXTENSIONS: &[&str] = &["jpg", "jpeg", "png", "gif", "webp", "bmp", "svg"];

pub struct ViewImageTool {
    security: Arc<SecurityPolicy>,
}

impl ViewImageTool {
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
impl Tool for ViewImageTool {
    fn name(&self) -> &str {
        "view_image"
    }

    fn effect(&self) -> crate::tools::ToolEffect {
        crate::tools::ToolEffect::ReadOnly
    }

    fn description(&self) -> &str {
        "View an image file (png, jpg, gif, webp, bmp). Returns a one-line description with the \
         format, pixel dimensions and size, and attaches the image itself to the result so you \
         can inspect it visually. Use it to examine, analyze or describe screenshots, diagrams, \
         UI mockups and other pictures. Set attach=false to get the metadata only. SVG files are \
         vector markup: read them with file_read instead."
    }

    fn parameters_schema(&self) -> serde_json::Value {
        json!({
            "type": "object",
            "properties": {
                "path": {
                    "type": "string",
                    "description": "Path to the image file"
                },
                "attach": {
                    "type": "boolean",
                    "description": "Attach the image for visual inspection (default true). Set false for metadata only."
                },
                "include_base64": {
                    "type": "boolean",
                    "description": "Deprecated alias of attach."
                }
            },
            "required": ["path"]
        })
    }

    async fn execute(&self, args: serde_json::Value) -> anyhow::Result<ToolResult> {
        let path_str = args
            .get("path")
            .and_then(|v| v.as_str())
            .map(str::trim)
            .filter(|s| !s.is_empty())
            .ok_or_else(|| anyhow::anyhow!("Missing 'path' parameter"))?;

        let attach = args
            .get("attach")
            .and_then(|v| v.as_bool())
            .or_else(|| args.get("include_base64").and_then(|v| v.as_bool()))
            .unwrap_or(true);

        if !self.security.is_path_allowed(path_str) {
            return Ok(failure(format!(
                "Path not allowed by security policy: {path_str}"
            )));
        }

        let full_path = self.security.resolve_tool_path(path_str);
        let resolved_path = match tokio::fs::canonicalize(&full_path).await {
            Ok(path) => path,
            Err(e) if e.kind() == std::io::ErrorKind::NotFound => {
                return Ok(failure(format!(
                    "File not found: {path_str}. Paths are relative to the workspace root; use glob_search or dir_list to locate the image."
                )));
            }
            Err(e) => {
                return Ok(failure(format!(
                    "Failed to resolve image path {path_str}: {e}"
                )));
            }
        };
        if !self.security.is_resolved_path_allowed(&resolved_path) {
            return Ok(failure(
                self.security.resolved_path_violation_message(&resolved_path),
            ));
        }

        let metadata = match tokio::fs::metadata(&resolved_path).await {
            Ok(metadata) => metadata,
            Err(e) => return Ok(failure(format!("Cannot read file metadata: {e}"))),
        };
        if metadata.is_dir() {
            return Ok(failure(format!(
                "{path_str} is a directory; pass the path of an image file."
            )));
        }

        let ext = resolved_path
            .extension()
            .and_then(|e| e.to_str())
            .unwrap_or("")
            .to_ascii_lowercase();
        if !SUPPORTED_EXTENSIONS.contains(&ext.as_str()) {
            return Ok(failure(format!(
                "Unsupported image format: .{ext}. Supported: {}",
                SUPPORTED_EXTENSIONS.join(", ")
            )));
        }
        if ext == "svg" {
            return Ok(ToolResult {
                success: true,
                output: format!(
                    "[Image file: {path_str} (image/svg+xml, {} bytes). SVG is vector markup and cannot be attached as a picture; read it with file_read to inspect its contents.]",
                    metadata.len()
                ),
                error: None,
            });
        }

        match crate::multimodal::report_tool_image(&resolved_path, path_str, attach).await {
            Ok(report) => {
                crate::session::record_observed_for_current_session(&resolved_path);
                Ok(ToolResult {
                    success: true,
                    output: format!("{}\n{}", report.caption, report.note),
                    error: None,
                })
            }
            Err(e) => Ok(failure(format!("Failed to read image {path_str}: {e}"))),
        }
    }
}
