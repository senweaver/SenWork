// SPDX-License-Identifier: MIT
// Copyright (c) 2025-2026 SenWeaver
// Licensed under the MIT License.
use super::super::traits::{Tool, ToolResult};
use super::office::{self, OfficeKind};
use crate::security::SecurityPolicy;
use async_trait::async_trait;
use serde_json::json;
use std::sync::Arc;
use std::time::Duration;

const MAX_FILE_SIZE_BYTES: u64 = 10 * 1024 * 1024;
const DOCUMENT_EXTRACT_TIMEOUT_SECS: u64 = 30;
const MAX_READ_OUTPUT_BYTES: usize = 384 * 1024;
const MIN_READ_OUTPUT_BYTES: usize = 8 * 1024;
const READ_FOOTER_RESERVE_BYTES: usize = 512;
const MAX_LINE_OUTPUT_BYTES: usize = 4 * 1024;
const AUTO_SMART_LINE_THRESHOLD: usize = 1500;
const AUTO_SMART_BYTE_THRESHOLD: usize = 128 * 1024;

const VISION_IMAGE_EXTENSIONS: &[&str] = &["png", "jpg", "jpeg", "gif", "webp", "bmp"];

pub struct FileReadTool {
    security: Arc<SecurityPolicy>,
}

impl FileReadTool {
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

fn image_mime(ext: &str) -> Option<&'static str> {
    match ext {
        "png" => Some("image/png"),
        "jpg" | "jpeg" => Some("image/jpeg"),
        "gif" => Some("image/gif"),
        "webp" => Some("image/webp"),
        "bmp" => Some("image/bmp"),
        "ico" => Some("image/x-icon"),
        _ => None,
    }
}

fn arg_u64(args: &serde_json::Value, key: &str) -> Option<u64> {
    match args.get(key)? {
        serde_json::Value::Number(n) => n
            .as_u64()
            .or_else(|| n.as_f64().filter(|f| *f >= 0.0).map(|f| f as u64)),
        serde_json::Value::String(s) => s.trim().parse::<u64>().ok(),
        _ => None,
    }
}

enum Decoded {
    Text { text: String, derived: bool },
    Binary { byte_count: usize },
}

async fn run_extraction<F>(path: &str, task: F) -> Result<Decoded, String>
where
    F: FnOnce() -> anyhow::Result<Decoded> + Send + 'static,
{
    let handle = tokio::task::spawn_blocking(task);
    match tokio::time::timeout(Duration::from_secs(DOCUMENT_EXTRACT_TIMEOUT_SECS), handle).await {
        Err(_) => Err(format!(
            "Text extraction from {path} timed out after {DOCUMENT_EXTRACT_TIMEOUT_SECS}s; the document may be very large, encrypted or malformed. Open a smaller excerpt of it or convert it to text first."
        )),
        Ok(Err(e)) => Err(format!("Document extraction task failed: {e}")),
        Ok(Ok(Err(e))) => Err(format!("Failed to extract document text from {path}: {e:#}")),
        Ok(Ok(Ok(decoded))) => Ok(decoded),
    }
}

#[async_trait]
impl Tool for FileReadTool {
    fn name(&self) -> &str {
        "file_read"
    }

    fn description(&self) -> &str {
        "Read a file from the workspace. Text output has one line per file line, each prefixed with \
         its 1-based line number and ': ' (for example '12: fn main() {'). That prefix is NOT part \
         of the file content: strip it when quoting text in file_edit old_string or new_string. \
         The output ends with a summary line such as '[120 lines total, mtime_ms: N]' or \
         '[Lines 1-50 of 120, mtime_ms: N]'; pass mtime_ms as expected_mtime_ms to \
         file_write/file_edit for conflict detection. Use offset (1-based first line) \
         and limit (line count) to page through large files; lines over 4 KB are shortened and the \
         output is clipped at a line boundary to fit the per-result context budget, with the next \
         offset named in the summary line. level='smart' (head and tail) \
         or 'signatures' (declarations only) returns a compacted view of the selected range; a \
         compacted view does not count as having read the file for edits. An empty file returns \
         '(empty file)' plus the summary line. Word .docx, Excel .xlsx, PowerPoint .pptx and PDF \
         files return their extracted text; raster images (png/jpg/gif/webp/bmp) return a one-line \
         description and the image itself is attached to the result so you can inspect it \
         visually; other binary files return a notice. Directories are rejected: use dir_list \
         for them."
    }

    fn mcp_safe(&self) -> bool {
        true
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
                    "description": "Path to the file. Relative paths resolve from the workspace; outside paths require the policy allowlist."
                },
                "offset": {
                    "type": "integer",
                    "description": "First line to return (1-based, default 1). Also applies to compacted levels."
                },
                "limit": {
                    "type": "integer",
                    "description": "Maximum number of lines to return (default: through the end of the file). Also applies to compacted levels."
                },
                "level": {
                    "type": "string",
                    "enum": ["default", "smart", "signatures"],
                    "description": "'default' returns the selected lines verbatim with line-number prefixes; 'smart' keeps the first 80 and last 40 lines of the selected range with an elision marker; 'signatures' keeps only function/struct/class declarations for .rs/.ts/.js/.py/.go/.java/.c/.cpp files. Compacted views do not satisfy the read-before-edit requirement."
                }
            },
            "required": ["path"]
        })
    }

    async fn execute(&self, args: serde_json::Value) -> anyhow::Result<ToolResult> {
        let path = args
            .get("path")
            .and_then(|v| v.as_str())
            .map(str::trim)
            .filter(|s| !s.is_empty())
            .ok_or_else(|| anyhow::anyhow!("Missing 'path' parameter"))?;

        if self.security.is_rate_limited() {
            return Ok(failure("Rate limit exceeded: too many actions in the last hour"));
        }

        if !self.security.is_path_allowed(path) {
            return Ok(failure(format!("Path not allowed by security policy: {path}")));
        }

        if !self.security.record_action() {
            return Ok(failure("Rate limit exceeded: action budget exhausted"));
        }

        let full_path = self.security.resolve_tool_path(path);

        let resolved_path = match tokio::fs::canonicalize(&full_path).await {
            Ok(p) => p,
            Err(e) if e.kind() == std::io::ErrorKind::NotFound => {
                return Ok(failure(format!(
                    "File not found: {path}. Paths are relative to the workspace root; use glob_search or dir_list to locate the file."
                )));
            }
            Err(e) => {
                return Ok(failure(format!("Failed to resolve file path {path}: {e}")));
            }
        };

        if !self.security.is_resolved_path_allowed(&resolved_path) {
            return Ok(failure(
                self.security.resolved_path_violation_message(&resolved_path),
            ));
        }

        let metadata = match tokio::fs::metadata(&resolved_path).await {
            Ok(meta) => meta,
            Err(e) => {
                return Ok(failure(format!("Failed to read file metadata for {path}: {e}")));
            }
        };
        if metadata.is_dir() {
            return Ok(failure(format!(
                "{path} is a directory; use dir_list to list its contents (or glob_search to find files inside it)."
            )));
        }
        if metadata.len() > MAX_FILE_SIZE_BYTES {
            return Ok(failure(format!(
                "File too large to read: {path} is {} bytes (limit {MAX_FILE_SIZE_BYTES} bytes). Use content_search to locate the relevant lines instead.",
                metadata.len()
            )));
        }
        let mtime_suffix = metadata
            .modified()
            .ok()
            .and_then(|t| t.duration_since(std::time::UNIX_EPOCH).ok())
            .map(|d| format!(", mtime_ms: {}", d.as_millis()))
            .unwrap_or_default();

        let ext = resolved_path
            .extension()
            .and_then(|e| e.to_str())
            .unwrap_or("")
            .to_ascii_lowercase();
        if let Some(result) = Self::read_image(&resolved_path, path, &ext, metadata.len()).await {
            crate::session::record_observed_for_current_session(&resolved_path);
            return Ok(result);
        }

        let explicit_level = args.get("level").and_then(|v| v.as_str()).is_some();
        let mut level = args
            .get("level")
            .and_then(|v| v.as_str())
            .map(crate::token_saver::ReadLevel::parse)
            .unwrap_or(crate::token_saver::ReadLevel::Default);
        let offset_arg = arg_u64(&args, "offset");
        let limit_arg = arg_u64(&args, "limit");

        let decoded = match office::detect_office_kind_by_ext(path) {
            Some(kind) => {
                let bytes = match tokio::fs::read(&resolved_path).await {
                    Ok(bytes) => bytes,
                    Err(e) => return Ok(failure(format!("Failed to read file {path}: {e}"))),
                };
                let outcome = run_extraction(path, move || {
                    match office::extract_office_text(kind, &bytes)? {
                        Some(text) => Ok(Decoded::Text {
                            text,
                            derived: true,
                        }),
                        None => Err(anyhow::anyhow!(office::missing_support_message(kind))),
                    }
                })
                .await;
                match outcome {
                    Ok(decoded) => decoded,
                    Err(message) => {
                        let hint = if kind == OfficeKind::Pdf {
                            " Try pdf_read for PDF documents."
                        } else {
                            ""
                        };
                        return Ok(failure(format!("{message}{hint}")));
                    }
                }
            }
            None => match tokio::fs::read_to_string(&resolved_path).await {
                Ok(text) => Decoded::Text {
                    text,
                    derived: false,
                },
                Err(_) => {
                    let bytes = match tokio::fs::read(&resolved_path).await {
                        Ok(bytes) => bytes,
                        Err(e) => {
                            return Ok(failure(format!("Failed to read file {path}: {e}")));
                        }
                    };
                    let outcome = run_extraction(path, move || {
                        if let Some(text) = office::extract_pdf_text_if_pdf(&bytes) {
                            return Ok(Decoded::Text {
                                text,
                                derived: true,
                            });
                        }
                        if crate::tools::file::encoding::is_probably_binary(&bytes) {
                            return Ok(Decoded::Binary {
                                byte_count: bytes.len(),
                            });
                        }
                        let (text, _label) =
                            crate::tools::file::encoding::decode_best_effort(&bytes);
                        Ok(Decoded::Text {
                            text,
                            derived: false,
                        })
                    })
                    .await;
                    match outcome {
                        Ok(decoded) => decoded,
                        Err(message) => return Ok(failure(message)),
                    }
                }
            },
        };

        let (mut contents, derived) = match decoded {
            Decoded::Text { text, derived } => (text, derived),
            Decoded::Binary { byte_count } => {
                crate::session::record_observed_for_current_session(&resolved_path);
                return Ok(ToolResult {
                    success: true,
                    output: format!(
                        "[Binary file: {path} ({byte_count} bytes). Its raw bytes are not displayable as text; use a tool suited to this file type instead.]"
                    ),
                    error: None,
                });
            }
        };

        if contents.starts_with('\u{feff}') {
            contents = contents.trim_start_matches('\u{feff}').to_string();
        }

        if contents.is_empty() {
            let output = if derived {
                crate::session::record_observed_for_current_session(&resolved_path);
                format!("(no extractable text)\n[0 lines total{mtime_suffix}]")
            } else {
                crate::session::record_read_for_current_session(&resolved_path);
                format!("(empty file)\n[0 lines total{mtime_suffix}]")
            };
            return Ok(ToolResult {
                success: true,
                output,
                error: None,
            });
        }

        if !explicit_level
            && offset_arg.is_none()
            && limit_arg.is_none()
            && crate::token_saver::is_enabled()
            && level == crate::token_saver::ReadLevel::Default
            && (contents.len() >= AUTO_SMART_BYTE_THRESHOLD
                || contents.lines().count() >= AUTO_SMART_LINE_THRESHOLD)
        {
            level = crate::token_saver::ReadLevel::Signatures;
        }

        let lines: Vec<&str> = contents.lines().collect();
        let total = lines.len();
        let start = offset_arg
            .map(|v| usize::try_from(v.max(1)).unwrap_or(usize::MAX).saturating_sub(1))
            .unwrap_or(0)
            .min(total);
        let end = match limit_arg {
            Some(l) => start
                .saturating_add(usize::try_from(l).unwrap_or(usize::MAX))
                .min(total),
            None => total,
        };

        if start >= end {
            return Ok(ToolResult {
                success: true,
                output: format!(
                    "[No lines in range: the file has {total} lines{mtime_suffix}; use an offset between 1 and {total}]"
                ),
                error: None,
            });
        }

        if level != crate::token_saver::ReadLevel::Default {
            let path_owned = path.to_string();
            let body = lines[start..end].join("\n");
            let level_for_compact = level;
            let compacted = tokio::task::spawn_blocking(move || {
                crate::token_saver::compact_file_content(&path_owned, &body, level_for_compact)
            })
            .await
            .map_err(|e| anyhow::anyhow!("file compact task failed: {e}"))?;
            let scope = if start == 0 && end == total {
                format!("{total} lines total")
            } else {
                format!("lines {}-{} of {total}", start + 1, end)
            };
            let footer = format!(
                "\n[Compacted view ({}) - {scope}{mtime_suffix}; use level=default for verbatim, \
                 line-numbered content. A compacted view does NOT satisfy the read-before-edit \
                 requirement; before editing this file, re-read it with level=default (add \
                 offset/limit to page through large files)]",
                level.as_str()
            );
            crate::session::record_observed_for_current_session(&resolved_path);
            return Ok(ToolResult {
                success: true,
                output: format!("{compacted}{footer}"),
                error: None,
            });
        }

        let output_budget = crate::agent::tool_handler::output_compressor::tool_result_char_cap()
            .saturating_sub(READ_FOOTER_RESERVE_BYTES)
            .clamp(MIN_READ_OUTPUT_BYTES, MAX_READ_OUTPUT_BYTES);
        let mut numbered = String::new();
        let mut emitted_bytes = 0usize;
        let mut clipped_end = start;
        let mut truncated_lines = 0usize;
        for (i, line) in lines[start..end].iter().enumerate() {
            let over_long = line.len() > MAX_LINE_OUTPUT_BYTES;
            let entry_len = if over_long {
                MAX_LINE_OUTPUT_BYTES + 64
            } else {
                line.len() + 16
            };
            if i > 0 && emitted_bytes + entry_len > output_budget {
                break;
            }
            if i > 0 {
                numbered.push('\n');
            }
            if over_long {
                let cut = crate::util::floor_char_boundary(line, MAX_LINE_OUTPUT_BYTES);
                numbered.push_str(&format!(
                    "{}: {} [line truncated: {} bytes total]",
                    start + i + 1,
                    &line[..cut],
                    line.len()
                ));
                truncated_lines += 1;
            } else {
                numbered.push_str(&format!("{}: {}", start + i + 1, line));
            }
            emitted_bytes += entry_len;
            clipped_end = start + i + 1;
        }
        let byte_clipped = clipped_end < end;
        let end = clipped_end;

        if derived {
            crate::session::record_observed_for_current_session(&resolved_path);
        } else if start == 0 && end == total {
            crate::session::record_read_for_current_session(&resolved_path);
        } else {
            crate::session::resource_lock::record_partial_read_for_current_session(
                &resolved_path,
                start + 1,
                end,
                total,
            );
        }

        let truncation_note = if truncated_lines > 0 {
            format!(
                "; {truncated_lines} line(s) longer than {} KB were truncated",
                MAX_LINE_OUTPUT_BYTES / 1024
            )
        } else {
            String::new()
        };
        let partial = start > 0 || end < total;
        let summary = if byte_clipped {
            format!(
                "\n[Lines {}-{} of {total}{mtime_suffix}{truncation_note}; output clipped at {} KB - use offset={} to continue]",
                start + 1,
                end,
                output_budget / 1024,
                end + 1
            )
        } else if partial {
            format!(
                "\n[Lines {}-{} of {total}{mtime_suffix}{truncation_note}]",
                start + 1,
                end
            )
        } else {
            format!("\n[{total} lines total{mtime_suffix}{truncation_note}]")
        };

        Ok(ToolResult {
            success: true,
            output: format!("{numbered}{summary}"),
            error: None,
        })
    }
}

impl FileReadTool {
    async fn read_image(
        resolved_path: &std::path::Path,
        path: &str,
        ext: &str,
        size: u64,
    ) -> Option<ToolResult> {
        let mime = image_mime(ext)?;
        if !VISION_IMAGE_EXTENSIONS.contains(&ext) {
            return Some(ToolResult {
                success: true,
                output: format!(
                    "[Image file: {path} ({mime}, {size} bytes). This format cannot be attached for visual inspection.]"
                ),
                error: None,
            });
        }
        match crate::multimodal::report_tool_image(resolved_path, path, true).await {
            Ok(report) => Some(ToolResult {
                success: true,
                output: format!("{}\n{}", report.caption, report.note),
                error: None,
            }),
            Err(e) => Some(failure(format!("Failed to read image {path}: {e}"))),
        }
    }
}
