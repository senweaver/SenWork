// SPDX-License-Identifier: MIT
// Copyright (c) 2025-2026 SenWeaver
// Licensed under the MIT License.

use std::sync::Arc;

use async_trait::async_trait;
use serde_json::json;

use super::changeset::{
    self, CommitRequest, DiffBudget, FileChange, PathDisplay, tool_error, tool_success,
};
use super::edit_history::EditHistory;
use super::traits::{Tool, ToolResult};
use crate::apply_model::{EditOrigin, OpsApplier};
use crate::security::SecurityPolicy;

pub struct ApplyEditTool {
    security: Arc<SecurityPolicy>,
    ops_applier: Arc<OpsApplier>,
    edit_history: Option<Arc<EditHistory>>,
}

impl ApplyEditTool {
    pub fn new(
        security: Arc<SecurityPolicy>,
        ops_applier: Arc<OpsApplier>,
        edit_history: Option<Arc<EditHistory>>,
    ) -> Self {
        Self {
            security,
            ops_applier,
            edit_history,
        }
    }

    pub fn is_configured(config: &crate::config::Config) -> bool {
        config.agent_runtime.apply_ladder_enabled
            && crate::providers::resolve_fast_apply_model(config).is_some()
    }

    pub fn is_available() -> bool {
        crate::services::try_get_services()
            .is_some_and(|services| Self::is_configured(&services.config()))
    }
}

#[async_trait]
impl Tool for ApplyEditTool {
    fn name(&self) -> &str {
        "apply_edit"
    }

    fn description(&self) -> &str {
        "Merge a lazy edit snippet into an EXISTING file with the configured fast-apply model. \
         Provide only the changed lines and put `// ... existing code ...` (in the file's comment \
         syntax) on its own line for every unchanged region you skip; omitting a marker deletes that \
         region. The merged result is validated (tree-sitter syntax check and a shrink guard) and \
         written atomically in one checkpointed batch that keeps the file's encoding and line \
         endings. Output: `Edited <path> (+a -d)` plus the applied diff. Best for multi-region or \
         structural edits where an exact old_string is awkward; use file_write for new files and \
         file_edit for a single exact replacement."
    }

    fn parameters_schema(&self) -> serde_json::Value {
        json!({
            "type": "object",
            "properties": {
                "path": {
                    "type": "string",
                    "description": "Path (relative to the workspace) of the existing file to edit."
                },
                "code_edit": {
                    "type": "string",
                    "description": "Only the changed lines. Use `// ... existing code ...` on its own line for every unchanged region (omitting it will delete that region). Preserve exact indentation."
                },
                "instructions": {
                    "type": "string",
                    "description": "A first-person, single-sentence description of the change (e.g. 'I am adding error handling to the auth handler'). Helps the apply model disambiguate."
                }
            },
            "required": ["path", "code_edit", "instructions"]
        })
    }

    fn effect(&self) -> crate::tools::ToolEffect {
        crate::tools::ToolEffect::WritesFiles
    }

    async fn execute(&self, args: serde_json::Value) -> anyhow::Result<ToolResult> {
        let Some(path) = changeset::path_arg(&args, &["file_path"]) else {
            return Ok(tool_error("Missing 'path' parameter"));
        };
        let Some(code_edit) = args.get("code_edit").and_then(|v| v.as_str()) else {
            return Ok(tool_error("Missing 'code_edit' parameter"));
        };
        let instructions = args
            .get("instructions")
            .and_then(|v| v.as_str())
            .map(str::trim)
            .filter(|s| !s.is_empty());

        if !self.security.can_act() {
            return Ok(tool_error("Action blocked: autonomy is read-only"));
        }
        if self.security.is_rate_limited() {
            return Ok(tool_error(
                "Rate limit exceeded: too many actions in the last hour",
            ));
        }

        let resolved = match changeset::resolve_write_target(&self.security, path) {
            Ok(resolved) => resolved,
            Err(e) => return Ok(tool_error(format!("apply_edit refused '{path}': {e}"))),
        };
        let display = PathDisplay::new(&self.security);
        let shown = display.show(&resolved);
        if !resolved.exists() {
            return Ok(tool_error(format!(
                "apply_edit edits existing files; '{shown}' does not exist (use file_write to create it)"
            )));
        }
        if let Err(e) = changeset::ensure_fresh(&resolved) {
            return Ok(tool_error(e));
        }
        let Some(refiner) = crate::apply_model::fast_apply::runtime_ladder_refiner() else {
            return Ok(tool_error(
                "apply_edit requires a fast apply model. Configure agent_runtime.fast_apply_model \
                 (or a model_routes entry with hint=\"fast\") and enable \
                 agent_runtime.apply_ladder_enabled, or use file_edit/patch_apply instead.",
            ));
        };
        if !self.security.record_action() {
            return Ok(tool_error("Rate limit exceeded: action budget exhausted"));
        }
        let _guard = match crate::session::acquire_file_write_guard(&resolved).await {
            Ok(guard) => guard,
            Err(e) => return Ok(tool_error(format!("{e}"))),
        };

        let read_path = resolved.clone();
        let original =
            match tokio::task::spawn_blocking(move || changeset::read_text_file(&read_path)).await {
                Ok(Ok(original)) => original,
                Ok(Err(e)) => return Ok(tool_error(format!("cannot edit '{shown}': {e}"))),
                Err(e) => return Ok(tool_error(format!("apply_edit read task failed: {e}"))),
            };

        let merged = match refiner
            .merge_lazy_snippet(&original.text, code_edit, instructions, Some(resolved.as_path()))
            .await
        {
            Ok(merged) => merged,
            Err(e) => {
                return Ok(tool_error(format!(
                    "apply_edit merge failed for '{shown}': {e}. No files were changed; retry with a \
                     more specific code_edit/instructions, or use file_edit/patch_apply."
                )));
            }
        };
        if merged == original.text {
            return Ok(tool_success(format!(
                "No changes: merging the snippet left '{shown}' unchanged."
            )));
        }

        let change = FileChange::modify(resolved.clone(), &original, merged);
        let diagnostic_paths = [resolved.clone()];
        let baseline =
            crate::code_intel::post_edit_diagnostics::baseline(&diagnostic_paths).await;
        if let Err(e) = changeset::commit_changes(
            CommitRequest {
                ops: &self.ops_applier,
                history: self.edit_history.as_ref(),
                origin: EditOrigin::ApplyEditTool,
                tool_name: "apply_edit",
                description: "merge lazy edit snippet",
            },
            std::slice::from_ref(&change),
        )
        .await
        {
            return Ok(tool_error(format!("apply_edit failed for '{shown}': {e}")));
        }
        crate::session::record_read_for_current_session(&resolved);

        let mut output = changeset::edited_line(&change, &display);
        output.push('\n');
        let mut budget = DiffBudget::new(1, 64 * 1024);
        budget.append(&mut output, &shown, &change.before, &change.after);
        if let Some(feedback) = crate::code_intel::post_edit_diagnostics::new_error_feedback(
            &diagnostic_paths,
            &baseline,
        )
        .await
        {
            output.push_str(&feedback);
        }
        Ok(tool_success(output))
    }
}
