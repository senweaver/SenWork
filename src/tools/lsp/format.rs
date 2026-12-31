// SPDX-License-Identifier: MIT
// Copyright (c) 2025-2026 SenWeaver
// Licensed under the MIT License.

use std::sync::Arc;
use std::time::Duration;

use async_trait::async_trait;
use serde_json::json;

use super::super::changeset::{
    self, CommitRequest, DiffBudget, FileChange, PathDisplay, tool_error, tool_success,
};
use super::super::traits::{Tool, ToolResult};
use super::text_edit::{adapt_edit_newtext_eols, apply_text_edits};
use crate::apply_model::{EditOrigin, OpsApplier};
use crate::security::SecurityPolicy;

const LSP_FORMAT_TIMEOUT: Duration = Duration::from_secs(30);

pub struct LspFormatTool {
    security: Arc<SecurityPolicy>,
    ops_applier: Arc<OpsApplier>,
}

impl LspFormatTool {
    pub fn new(security: Arc<SecurityPolicy>) -> Self {
        let ops_applier = Arc::new(
            OpsApplier::default_for_shared_workspace(security.workspace_root_handle())
                .with_allowed_roots(security.allowed_roots.clone()),
        );
        Self {
            security,
            ops_applier,
        }
    }

    #[must_use]
    pub fn with_ops_applier(mut self, ops_applier: Arc<OpsApplier>) -> Self {
        self.ops_applier = ops_applier;
        self
    }
}

#[async_trait]
impl Tool for LspFormatTool {
    fn name(&self) -> &str {
        "lsp_format"
    }

    fn description(&self) -> &str {
        "Format a source file with its language server's document formatter \
         (textDocument/formatting). The server is first synced with the file's current contents; \
         the returned edits are applied in memory (keeping the file's encoding and line endings) \
         and written atomically in one checkpointed batch. Output: `Edited <path> (+a -d)` plus the \
         applied diff, or a note that the file is already formatted. Fails without changing anything \
         if no language server is available for the file type."
    }

    fn parameters_schema(&self) -> serde_json::Value {
        json!({
            "type": "object",
            "properties": {
                "path": {
                    "type": "string",
                    "description": "Path to the file to format (absolute or workspace-relative)."
                },
                "tab_size": {
                    "type": "integer",
                    "minimum": 1,
                    "maximum": 16,
                    "description": "Indentation size in spaces (default 4)."
                },
                "insert_spaces": {
                    "type": "boolean",
                    "description": "Use spaces instead of tabs for indentation (default true)."
                }
            },
            "required": ["path"]
        })
    }

    fn effect(&self) -> crate::tools::ToolEffect {
        crate::tools::ToolEffect::WritesFiles
    }

    async fn execute(&self, args: serde_json::Value) -> anyhow::Result<ToolResult> {
        let Some(path) = changeset::path_arg(&args, &["file_path"]) else {
            return Ok(tool_error("Missing 'path' parameter"));
        };
        if !self.security.can_act() {
            return Ok(tool_error("Action blocked: autonomy is read-only"));
        }
        if self.security.is_rate_limited() {
            return Ok(tool_error(
                "Rate limit exceeded: too many actions in the last hour",
            ));
        }
        let tab_size = args
            .get("tab_size")
            .and_then(|v| v.as_u64())
            .unwrap_or(4)
            .clamp(1, 16);
        let insert_spaces = args
            .get("insert_spaces")
            .and_then(|v| v.as_bool())
            .unwrap_or(true);

        let resolved = match changeset::resolve_write_target(&self.security, path) {
            Ok(resolved) => resolved,
            Err(e) => return Ok(tool_error(format!("lsp_format refused '{path}': {e}"))),
        };
        let display = PathDisplay::new(&self.security);
        let shown = display.show(&resolved);
        if !resolved.is_file() {
            return Ok(tool_error(format!("File not found: {shown}")));
        }
        let plain = crate::util::strip_verbatim_prefix(resolved.clone());
        let Some(language) = crate::services::lsp::core::detect_language(&plain) else {
            return Ok(tool_error(format!(
                "no language server is known for {shown}; nothing was changed"
            )));
        };
        let Some(services) = crate::services::try_get_services() else {
            return Ok(tool_error(
                "language services are not initialized; nothing was changed",
            ));
        };
        if !self.security.record_action() {
            return Ok(tool_error("Rate limit exceeded: action budget exhausted"));
        }
        let _guard = match crate::session::acquire_file_write_guard(&resolved).await {
            Ok(guard) => guard,
            Err(e) => return Ok(tool_error(format!("{e}"))),
        };
        if let Err(e) = changeset::ensure_fresh(&resolved) {
            return Ok(tool_error(e));
        }
        let read_path = resolved.clone();
        let original =
            match tokio::task::spawn_blocking(move || changeset::read_text_file(&read_path)).await {
                Ok(Ok(original)) => original,
                Ok(Err(e)) => return Ok(tool_error(format!("cannot format {shown}: {e}"))),
                Err(e) => return Ok(tool_error(format!("lsp_format read task failed: {e}"))),
            };

        let root = crate::services::lsp::core::infer_workspace_root(&plain)
            .unwrap_or_else(|| self.security.workspace_dir());
        if let Err(e) = services
            .lsp
            .change_text_document(&plain, language, &original.text, 0)
            .await
        {
            return Ok(tool_error(format!(
                "the {language} language server could not be started or synced: {e:#}; nothing \
                 was changed"
            )));
        }
        let params = json!({
            "textDocument": { "uri": crate::services::lsp::core::path_to_uri(&plain) },
            "options": {
                "tabSize": tab_size,
                "insertSpaces": insert_spaces
            }
        });
        let request = services.lsp.request(
            language,
            &root,
            Some(&plain),
            "textDocument/formatting",
            params,
        );
        let response = match tokio::time::timeout(LSP_FORMAT_TIMEOUT, request).await {
            Ok(Ok(response)) => response,
            Ok(Err(e)) => {
                return Ok(tool_error(format!(
                    "the {language} language server could not format {shown}: {e:#}; nothing was changed"
                )));
            }
            Err(_) => {
                return Ok(tool_error(format!(
                    "the {language} language server did not answer within {}s; nothing was changed",
                    LSP_FORMAT_TIMEOUT.as_secs()
                )));
            }
        };
        let edits = response.as_array().cloned().unwrap_or_default();
        if edits.is_empty() {
            return Ok(tool_success(format!(
                "{shown} is already formatted (the language server returned no edits)"
            )));
        }
        let dominant = crate::tools::file::eol::dominant_eol(&original.text);
        let adapted = adapt_edit_newtext_eols(&edits, dominant);
        let (formatted, applied) = match apply_text_edits(&original.text, &adapted) {
            Ok(result) => result,
            Err(e) => {
                return Ok(tool_error(format!(
                    "the formatting edits for {shown} cannot be applied safely: {e}; nothing was changed"
                )));
            }
        };
        if formatted == original.text {
            return Ok(tool_success(format!(
                "{shown} is already formatted (no changes needed)"
            )));
        }

        let change = FileChange::modify(resolved.clone(), &original, formatted);
        if let Err(e) = changeset::commit_changes(
            CommitRequest {
                ops: &self.ops_applier,
                history: None,
                origin: EditOrigin::LspFormatTool,
                tool_name: "lsp_format",
                description: "format document",
            },
            std::slice::from_ref(&change),
        )
        .await
        {
            return Ok(tool_error(format!("lsp_format failed for {shown}: {e}")));
        }

        let mut output = changeset::edited_line(&change, &display);
        output.push('\n');
        let mut budget = DiffBudget::new(1, 64 * 1024);
        budget.append(&mut output, &shown, &change.before, &change.after);
        output.push_str(&format!(
            "Note: applied {applied} formatting edit(s) from the {language} language server\n"
        ));
        Ok(tool_success(output))
    }
}
