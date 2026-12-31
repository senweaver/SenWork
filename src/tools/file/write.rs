// SPDX-License-Identifier: MIT
// Copyright (c) 2025-2026 SenWeaver
// Licensed under the MIT License.

use std::sync::Arc;

use async_trait::async_trait;
use serde_json::{Value, json};

use super::super::edit_history::EditHistory;
use super::super::traits::{Tool, ToolResult};
use super::eol::{adapt_text_to_eol, dominant_eol, eol_flavor};
use super::report;
use crate::apply_model::{EditBatch, EditOp, EditOrigin, HistoryRecord, OpsApplier};
use crate::security::SecurityPolicy;

const MAX_WRITE_BYTES: usize = 10 * 1024 * 1024;

pub struct FileWriteTool {
    security: Arc<SecurityPolicy>,
    edit_history: Option<Arc<EditHistory>>,
    ops_applier: Arc<OpsApplier>,
}

impl FileWriteTool {
    pub fn new(security: Arc<SecurityPolicy>) -> Self {
        let ops_applier = Arc::new(
            OpsApplier::default_for_shared_workspace(security.workspace_root_handle())
                .with_allowed_roots(security.allowed_roots.clone()),
        );
        Self {
            security,
            edit_history: None,
            ops_applier,
        }
    }

    pub fn with_edit_history(mut self, history: Arc<EditHistory>) -> Self {
        self.edit_history = Some(history);
        self
    }

    #[must_use]
    pub fn with_ops_applier(mut self, ops_applier: Arc<OpsApplier>) -> Self {
        self.ops_applier = ops_applier;
        self
    }
}

fn fail(message: impl Into<String>) -> ToolResult {
    ToolResult {
        success: false,
        output: String::new(),
        error: Some(message.into()),
    }
}

fn json_type(value: &Value) -> &'static str {
    match value {
        Value::Null => "null",
        Value::Bool(_) => "boolean",
        Value::Number(_) => "number",
        Value::String(_) => "string",
        Value::Array(_) => "array",
        Value::Object(_) => "object",
    }
}

fn keep_bom_state(requested: &'static str, detected: &'static str) -> &'static str {
    match (requested, detected) {
        ("UTF-8", "UTF-8-BOM") => "UTF-8-BOM",
        ("UTF-16LE", "UTF-16LE-NOBOM") => "UTF-16LE-NOBOM",
        ("UTF-16BE", "UTF-16BE-NOBOM") => "UTF-16BE-NOBOM",
        _ => requested,
    }
}

fn writes_bom(label: &str) -> bool {
    matches!(label, "UTF-8-BOM" | "UTF-16LE" | "UTF-16BE")
}

#[async_trait]
impl Tool for FileWriteTool {
    fn name(&self) -> &str {
        "file_write"
    }

    fn description(&self) -> &str {
        "Create a new file, or COMPLETELY overwrite an existing file, with `content` (the full \
         file text). An existing file must have been read with file_read in this session \
         before it can be overwritten. For partial changes to an existing file use file_edit \
         instead (cheaper and safer). Parent directories are created automatically. When \
         overwriting, the file's encoding, BOM and line endings are preserved unless `encoding` \
         is given. Returns a unified diff against the previous content for overwrites."
    }

    fn parameters_schema(&self) -> Value {
        json!({
            "type": "object",
            "properties": {
                "path": {
                    "type": "string",
                    "description": "File to create or overwrite (relative to the workspace). Outside paths require the policy allowlist."
                },
                "content": {
                    "type": "string",
                    "description": "The complete new file content (not a fragment or a diff)."
                },
                "expected_mtime_ms": {
                    "type": "integer",
                    "description": "Optional conflict check for overwrites: the mtime_ms reported by file_read. The write is rejected if the file changed since. Non-negative integer."
                },
                "encoding": {
                    "type": "string",
                    "description": "Optional output encoding, e.g. \"UTF-8\", \"UTF-8-BOM\", \"GBK\", \"Big5\", \"Shift_JIS\", \"UTF-16LE\". Default: keep the existing file's encoding, or UTF-8 for new files."
                }
            },
            "required": ["path", "content"]
        })
    }

    fn effect(&self) -> crate::tools::ToolEffect {
        crate::tools::ToolEffect::WritesFiles
    }

    async fn execute(&self, args: Value) -> anyhow::Result<ToolResult> {
        let Some(obj) = args.as_object() else {
            return Ok(fail("file_write arguments must be a JSON object"));
        };
        let path = match obj.get("path") {
            Some(Value::String(s)) if !s.trim().is_empty() => s.trim().to_string(),
            None | Some(Value::Null) | Some(Value::String(_)) => {
                return Ok(fail("Missing 'path' parameter (the file to create or overwrite)"));
            }
            Some(other) => {
                return Ok(fail(format!("'path' must be a string, got {}", json_type(other))));
            }
        };
        let content = match obj.get("content") {
            Some(Value::String(s)) => s.as_str(),
            None | Some(Value::Null) => {
                return Ok(fail(
                    "Missing 'content' parameter (the complete file text; use \"\" for an empty \
                     file)",
                ));
            }
            Some(other) => {
                return Ok(fail(format!(
                    "'content' must be a string, got {}",
                    json_type(other)
                )));
            }
        };
        let expected_mtime_ms = match report::parse_expected_mtime(obj.get("expected_mtime_ms")) {
            Ok(value) => value,
            Err(message) => return Ok(fail(message)),
        };
        let requested_encoding = match obj.get("encoding") {
            None | Some(Value::Null) => None,
            Some(Value::String(s)) if s.trim().is_empty() => None,
            Some(Value::String(s)) => match super::encoding::canonical_encoding_label(s) {
                Ok(label) => Some(label),
                Err(message) => return Ok(fail(message)),
            },
            Some(other) => {
                return Ok(fail(format!(
                    "'encoding' must be a string, got {}",
                    json_type(other)
                )));
            }
        };

        if content.len() > MAX_WRITE_BYTES {
            return Ok(fail(format!(
                "Content too large: {} bytes exceeds the 10 MB limit",
                content.len()
            )));
        }
        if !self.security.can_act() {
            return Ok(fail("Action blocked: autonomy is read-only"));
        }
        if self.security.is_rate_limited() {
            return Ok(fail("Rate limit exceeded: too many actions in the last hour"));
        }
        if !self.security.is_path_allowed(&path) {
            return Ok(fail(format!("Path not allowed by security policy: {path}")));
        }

        let full_path = self.security.resolve_tool_path(&path);
        let Some(parent) = full_path.parent() else {
            return Ok(fail("Invalid path: missing parent directory"));
        };
        let resolved_parent = crate::util::normalize_path_for_containment(parent);
        if !self.security.is_resolved_path_allowed(&resolved_parent) {
            return Ok(fail(
                self.security
                    .resolved_path_violation_message(&resolved_parent),
            ));
        }
        if !crate::security::sandbox_allows_path(&resolved_parent) {
            return Ok(fail(format!(
                "Sandbox policy denies write to {}",
                resolved_parent.display()
            )));
        }
        let Some(file_name) = full_path.file_name() else {
            return Ok(fail("Invalid path: missing file name"));
        };
        let resolved_target = resolved_parent.join(file_name);
        if self.security.is_runtime_config_path(&resolved_target) {
            return Ok(fail(
                self.security
                    .runtime_config_violation_message(&resolved_target),
            ));
        }
        let existing_meta = match tokio::fs::symlink_metadata(&resolved_target).await {
            Ok(meta) if meta.file_type().is_symlink() => {
                return Ok(fail(format!(
                    "Refusing to write through symlink: {}",
                    resolved_target.display()
                )));
            }
            Ok(meta) if meta.is_dir() => {
                return Ok(fail(format!("'{path}' is a directory, not a file")));
            }
            Ok(meta) => Some(meta),
            Err(_) => None,
        };

        if !self.security.record_action() {
            return Ok(fail("Rate limit exceeded: action budget exhausted"));
        }
        let _resource_guard = match crate::session::acquire_file_write_guard(&resolved_target).await
        {
            Ok(guard) => guard,
            Err(e) => return Ok(fail(format!("{e}"))),
        };
        if crate::session::is_stale_for_current_session(&resolved_target) {
            return Ok(fail(crate::session::stale_file_error_message(
                &resolved_target,
            )));
        }

        let existed = existing_meta.is_some();
        if existed && !crate::session::has_read_in_current_session(&resolved_target) {
            return Ok(fail(format!(
                "Refusing to overwrite '{path}': this session has not read the file yet. Use \
                 file_read on it first (the write replaces the file's CURRENT contents), then \
                 retry; for a partial change use file_edit. A compacted/signatures view does not \
                 count: use the default level, paging large files with offset/limit."
            )));
        }
        if let Some(expected) = expected_mtime_ms {
            if !existed {
                return Ok(fail(format!(
                    "expected_mtime_ms was given but '{path}' does not exist (it may have been \
                     moved or deleted). Re-check the path; omit expected_mtime_ms to create a new \
                     file."
                )));
            }
            let actual = report::mtime_ms(&resolved_target).await;
            if let Some(message) = report::mtime_mismatch(expected, actual, &path) {
                return Ok(fail(message));
            }
        }

        let original_bytes: Option<Vec<u8>> = if existed {
            match tokio::fs::read(&resolved_target).await {
                Ok(bytes) => Some(bytes),
                Err(e) => {
                    return Ok(fail(format!("Failed to read existing file '{path}': {e}")));
                }
            }
        } else {
            None
        };

        let mut notes: Vec<String> = Vec::new();
        let (original_text, label): (Option<String>, &'static str) = match &original_bytes {
            None => (None, requested_encoding.unwrap_or("UTF-8")),
            Some(bytes) => {
                if super::encoding::is_probably_binary(bytes) {
                    return Ok(fail(format!(
                        "Refusing to overwrite '{path}': the existing file is binary. Delete it \
                         first (delete_path) if you really intend to replace it with text."
                    )));
                }
                match (super::encoding::decode_for_edit(bytes), requested_encoding) {
                    (Ok((text, detected)), None) => (Some(text), detected),
                    (Ok((text, detected)), Some(requested)) => {
                        let label = keep_bom_state(requested, detected);
                        if label != detected {
                            notes.push(format!("converted the file from {detected} to {label}"));
                        }
                        (Some(text), label)
                    }
                    (Err(_), Some(requested)) => {
                        let (text, detected) = super::encoding::decode_best_effort(bytes);
                        notes.push(format!(
                            "the previous content could not be decoded reliably (best guess \
                             {detected}); the diff below is approximate"
                        ));
                        (Some(text), requested)
                    }
                    (Err(e), None) => {
                        return Ok(fail(format!(
                            "Refusing to overwrite '{path}': {e} Pass `encoding` to choose the \
                             output encoding explicitly, or delete the file first."
                        )));
                    }
                }
            }
        };

        let mut new_content = content.to_string();
        if writes_bom(label) {
            if let Some(stripped) = new_content.strip_prefix('\u{feff}') {
                new_content = stripped.to_string();
            }
        }
        if let Some(original) = original_text.as_deref() {
            if let (Some(_), Some(content_eol)) = (eol_flavor(original), eol_flavor(&new_content)) {
                let target = dominant_eol(original);
                let mixed = new_content.contains("\r\n")
                    && new_content.replace("\r\n", "").contains('\n');
                if content_eol != target || mixed {
                    new_content = adapt_text_to_eol(&new_content, target);
                    notes.push(format!(
                        "normalized line endings to {} to match the existing file",
                        if target == "\r\n" { "CRLF" } else { "LF" }
                    ));
                }
            }
        }

        if let Some(sentinel) = crate::agent::profile::pii_sanitize::introduced_redaction_sentinel(
            original_text.as_deref(),
            &new_content,
        ) {
            return Ok(fail(crate::agent::profile::pii_sanitize::redaction_writeback_error(
                sentinel, &path,
            )));
        }

        if let (Some(original), Some(bytes)) = (original_text.as_deref(), original_bytes.as_deref())
        {
            let same_bytes = super::encoding::encode_with_label(label, &new_content)
                .is_some_and(|encoded| encoded == bytes);
            if original == new_content && same_bytes {
                let display = report::display_path(&resolved_target);
                let mut output = format!(
                    "Unchanged {display} (it already has exactly this content; nothing was \
                     written)"
                );
                if let Some(mtime) = report::mtime_ms(&resolved_target).await {
                    output.push_str(&format!("\n[mtime_ms: {mtime}]"));
                }
                return Ok(ToolResult {
                    success: true,
                    output,
                    error: None,
                });
            }
        }

        let encoding = if super::encoding::is_utf8_label(label) {
            None
        } else {
            Some(label.to_string())
        };
        let op = EditOp::CreateFile {
            path: resolved_target.clone(),
            contents: new_content.clone(),
            overwrite: existed,
            encoding,
            expected_pre_sha256: original_bytes
                .as_deref()
                .map(crate::apply_model::edit_op::sha256_hex),
        };
        let batch = EditBatch::new(EditOrigin::FileWriteTool).with_op(op);
        let batch_id = batch.batch_id.clone();
        let diag_paths = [resolved_target.clone()];
        let diag_baseline = crate::code_intel::post_edit_diagnostics::baseline(&diag_paths).await;
        let record = HistoryRecord {
            history: self.edit_history.as_ref(),
            tool_name: "file_write",
            description: "write file",
        };
        if let Err(e) = self.ops_applier.apply_batch_recorded(batch, record).await {
            return Ok(fail(format!("Failed to write file: {e}")));
        }
        crate::session::record_write_for_current_session(&resolved_target);
        report::emit_change(
            &resolved_target,
            original_text.as_deref(),
            &new_content,
            &batch_id,
        )
        .await;

        let display = report::display_path(&resolved_target);
        let mut output = match original_text.as_deref() {
            Some(original) => {
                let change = report::describe_change(
                    &display,
                    original,
                    &new_content,
                    report::DIFF_BUDGET_PER_FILE,
                );
                report::render_change_block("Wrote", &display, &change)
            }
            None => format!(
                "Created {display} ({} lines)\n",
                report::count_lines(&new_content)
            ),
        };
        for note in &notes {
            output.push_str("Note: ");
            output.push_str(note);
            output.push('\n');
        }
        if !matches!(label, "UTF-8" | "UTF-8-BOM") && notes.iter().all(|n| !n.contains(label)) {
            output.push_str(&format!("Note: written as {label}\n"));
        }
        let mut output = output.trim_end().to_string();
        if let Some(feedback) =
            crate::code_intel::post_edit_diagnostics::new_error_feedback(&diag_paths, &diag_baseline)
                .await
        {
            output.push_str(&feedback);
        }
        if let Some(mtime) = report::mtime_ms(&resolved_target).await {
            output.push_str(&format!("\n[mtime_ms: {mtime}]"));
        }
        Ok(ToolResult {
            success: true,
            output,
            error: None,
        })
    }
}
