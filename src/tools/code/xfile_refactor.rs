// SPDX-License-Identifier: MIT
// Copyright (c) 2025-2026 SenWeaver
// Licensed under the MIT License.

use std::collections::BTreeSet;
use std::path::{Path, PathBuf};
use std::sync::Arc;

use async_trait::async_trait;
use regex::Regex;
use serde_json::json;

use crate::agent::flows::checkpoint::Checkpoint;
use crate::agent::flows::registry::global_checkpoint_store;
use crate::agent::flows::traits::Artifact;
use crate::apply_model::{EditOrigin, OpsApplier};
use crate::code_intel::symbol_graph::SymbolGraph;
use crate::security::SecurityPolicy;

use super::super::changeset::{
    self, CommitRequest, DiffBudget, FileChange, PathDisplay, TextFile, tool_error, tool_success,
};
use super::super::traits::{Tool, ToolResult};

const MAX_DIFF_BLOCKS: usize = 12;
const MAX_DIFF_BYTES: usize = 64 * 1024;

pub struct CodeXfileRefactorTool {
    security: Arc<SecurityPolicy>,
    ops_applier: Arc<OpsApplier>,
}

impl CodeXfileRefactorTool {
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

pub(crate) struct PlannedRename {
    pub path: PathBuf,
    pub original: TextFile,
    pub updated: String,
    pub occurrences: usize,
    pub identifier_scoped: bool,
}

pub(crate) struct RenamePlan {
    pub files: Vec<PlannedRename>,
    pub skipped: Vec<String>,
}

pub(crate) enum FileRename {
    Renamed(PlannedRename),
    Unchanged,
    Skipped(String),
}

pub(crate) fn is_valid_identifier_name(name: &str) -> bool {
    !name.is_empty()
        && !name.chars().any(|c| c.is_whitespace() || c.is_control())
        && !name.contains(['(', ')', '{', '}', '[', ']', ';', ',', '"', '\'', '`'])
}

pub(crate) fn tree_sitter_rename_supported(path: &Path) -> bool {
    crate::apply_model::grammar_id_for_path(path)
        .is_some_and(|id| crate::code_intel::grammars::grammar_for(id).is_some())
}

pub(crate) fn identifier_ranges(
    source: &str,
    path: &Path,
    symbol: &str,
) -> Option<Vec<(usize, usize)>> {
    #[cfg(feature = "code-intel")]
    {
        let lang = crate::apply_model::grammar_id_for_path(path)?;
        let language = crate::code_intel::grammars::grammar_for(lang)?;
        let mut parser = tree_sitter::Parser::new();
        parser.set_language(&language).ok()?;
        let tree = parser.parse(source, None)?;
        let bytes = source.as_bytes();
        let mut walker = tree.root_node().walk();
        let mut stack = vec![tree.root_node()];
        let mut ranges: Vec<(usize, usize)> = Vec::new();
        while let Some(node) = stack.pop() {
            if node.child_count() == 0 {
                if node.kind().contains("identifier")
                    && node.utf8_text(bytes).is_ok_and(|text| text == symbol)
                {
                    ranges.push((node.start_byte(), node.end_byte()));
                }
            } else {
                for child in node.children(&mut walker) {
                    stack.push(child);
                }
            }
        }
        ranges.sort_by_key(|(start, _)| *start);
        Some(ranges)
    }
    #[cfg(not(feature = "code-intel"))]
    {
        let _ = (source, path, symbol);
        None
    }
}

pub(crate) fn rename_identifiers(
    source: &str,
    path: &Path,
    symbol: &str,
    new_name: &str,
) -> Option<(String, usize)> {
    let ranges = identifier_ranges(source, path, symbol)?;
    let mut out = String::with_capacity(source.len());
    let mut last = 0usize;
    let mut count = 0usize;
    for (start, end) in ranges {
        if start < last {
            continue;
        }
        out.push_str(&source[last..start]);
        out.push_str(new_name);
        last = end;
        count += 1;
    }
    out.push_str(&source[last..]);
    Some((out, count))
}

fn word_boundary_re(name: &str) -> anyhow::Result<Regex> {
    let escaped = regex::escape(name);
    Regex::new(&format!(r"\b{escaped}\b")).map_err(|e| anyhow::anyhow!("bad regex: {e}"))
}

pub(crate) fn rename_in_file(
    security: &SecurityPolicy,
    path: &Path,
    shown: &str,
    symbol: &str,
    new_name: &str,
    text_fallback: Option<&Regex>,
) -> FileRename {
    let resolved = match changeset::secure_target(security, path) {
        Ok(resolved) => resolved,
        Err(e) => return FileRename::Skipped(format!("{shown}: {e}")),
    };
    let original = match changeset::read_text_file(&resolved) {
        Ok(original) => original,
        Err(e) => return FileRename::Skipped(format!("{shown}: {e}")),
    };
    let (updated, occurrences, identifier_scoped) =
        match rename_identifiers(&original.text, &resolved, symbol, new_name) {
            Some((updated, occurrences)) => (updated, occurrences, true),
            None => match text_fallback {
                Some(re) => {
                    let occurrences = re.find_iter(&original.text).count();
                    let updated = re
                        .replace_all(&original.text, regex::NoExpand(new_name))
                        .into_owned();
                    (updated, occurrences, false)
                }
                None => {
                    return FileRename::Skipped(format!(
                        "{shown}: no tree-sitter grammar is available for this file type, so it \
                         cannot be renamed safely"
                    ));
                }
            },
        };
    if occurrences == 0 || updated == original.text {
        return FileRename::Unchanged;
    }
    FileRename::Renamed(PlannedRename {
        path: resolved,
        original,
        updated,
        occurrences,
        identifier_scoped,
    })
}

pub(crate) fn plan_symbol_rename(
    security: &SecurityPolicy,
    workspace: &Path,
    display: &PathDisplay,
    symbol: &str,
    new_name: &str,
    allow_text_fallback: bool,
) -> anyhow::Result<RenamePlan> {
    let graph = match SymbolGraph::load(workspace) {
        Ok(Some(graph)) => graph,
        _ => {
            let graph = SymbolGraph::build(workspace)?;
            let _ = graph.persist(workspace);
            graph
        }
    };
    let mut affected: BTreeSet<PathBuf> = BTreeSet::new();
    for entry in &graph.symbols {
        if entry.id.name == symbol {
            affected.insert(entry.id.file.clone());
        }
    }
    for edge in &graph.edges {
        if edge.to.name == symbol || edge.from.name == symbol {
            affected.insert(edge.from.file.clone());
        }
    }
    let fallback = if allow_text_fallback {
        Some(word_boundary_re(symbol)?)
    } else {
        None
    };
    let mut plan = RenamePlan {
        files: Vec::new(),
        skipped: Vec::new(),
    };
    for rel in affected {
        let absolute = if rel.is_absolute() {
            rel
        } else {
            workspace.join(rel)
        };
        let shown = display.show(&absolute);
        match rename_in_file(
            security,
            &absolute,
            &shown,
            symbol,
            new_name,
            fallback.as_ref(),
        ) {
            FileRename::Renamed(planned) => plan.files.push(planned),
            FileRename::Unchanged => {}
            FileRename::Skipped(reason) => plan.skipped.push(reason),
        }
    }
    Ok(plan)
}

#[async_trait]
impl Tool for CodeXfileRefactorTool {
    fn name(&self) -> &str {
        "code_xfile_refactor"
    }

    fn description(&self) -> &str {
        "Rename a symbol across every file the workspace SymbolGraph links to it (definitions and \
         references). With code-intel grammars only identifier tokens equal to `symbol` are renamed \
         (never text inside comments or string literals); for file types without a grammar it falls \
         back to a whole-word text match and says so. Note that every identifier with that exact \
         name in those files is renamed, including unrelated locals that share it — prefer \
         lsp_rename for binding-accurate renames. mode=preview (default) writes nothing and returns \
         one `<path> (+a -d)` line per file plus diffs; mode=apply writes all files atomically in one \
         checkpointed batch, records a flow_rollback checkpoint and returns `Edited <path> (+a -d)` \
         lines plus diffs."
    }

    fn parameters_schema(&self) -> serde_json::Value {
        json!({
            "type": "object",
            "properties": {
                "symbol": { "type": "string", "description": "Current identifier name." },
                "new_name": { "type": "string", "description": "New identifier name." },
                "mode": {
                    "type": "string",
                    "enum": ["preview", "apply"],
                    "description": "preview (default) shows the diffs without writing; apply writes them."
                },
                "workspace": {
                    "type": "string",
                    "description": "Optional workspace root; must resolve inside the session workspace."
                }
            },
            "required": ["symbol", "new_name"]
        })
    }

    fn effect(&self) -> crate::tools::ToolEffect {
        crate::tools::ToolEffect::WritesFiles
    }

    async fn execute(&self, args: serde_json::Value) -> anyhow::Result<ToolResult> {
        let symbol = args
            .get("symbol")
            .and_then(|v| v.as_str())
            .unwrap_or("")
            .trim()
            .to_string();
        let new_name = args
            .get("new_name")
            .and_then(|v| v.as_str())
            .unwrap_or("")
            .trim()
            .to_string();
        let mode = args
            .get("mode")
            .and_then(|v| v.as_str())
            .unwrap_or("preview")
            .to_ascii_lowercase();
        if symbol.is_empty() || new_name.is_empty() {
            return Ok(tool_error("`symbol` and `new_name` are required"));
        }
        if symbol == new_name {
            return Ok(tool_error("`new_name` equals `symbol`; nothing to do"));
        }
        if !is_valid_identifier_name(&new_name) {
            return Ok(tool_error(format!(
                "`{new_name}` is not a valid identifier name (no whitespace, brackets, quotes or \
                 separators)"
            )));
        }
        if mode != "preview" && mode != "apply" {
            return Ok(tool_error(format!(
                "unknown mode '{mode}'; use 'preview' or 'apply'"
            )));
        }
        let applying = mode == "apply";
        if applying {
            if !self.security.can_act() {
                return Ok(tool_error("Action blocked: autonomy is read-only"));
            }
            if self.security.is_rate_limited() {
                return Ok(tool_error(
                    "Rate limit exceeded: too many actions in the last hour",
                ));
            }
        }

        let workspace = match args.get("workspace").and_then(|v| v.as_str()) {
            Some(ws) => {
                if !self.security.is_path_allowed(ws) {
                    return Ok(tool_error(format!(
                        "workspace '{ws}' is outside the session workspace"
                    )));
                }
                let resolved = self.security.resolve_tool_path(ws);
                let canonical = tokio::fs::canonicalize(&resolved).await.unwrap_or(resolved);
                if !self.security.is_resolved_path_allowed(&canonical) {
                    return Ok(tool_error(
                        self.security.resolved_path_violation_message(&canonical),
                    ));
                }
                canonical
            }
            None => self.security.workspace_dir(),
        };

        let security = Arc::clone(&self.security);
        let symbol_for_plan = symbol.clone();
        let new_name_for_plan = new_name.clone();
        let (plan, display) = tokio::task::spawn_blocking(move || {
            let display = PathDisplay::new(&security);
            let plan = plan_symbol_rename(
                &security,
                &workspace,
                &display,
                &symbol_for_plan,
                &new_name_for_plan,
                true,
            );
            (plan, display)
        })
        .await
        .map_err(|e| anyhow::anyhow!("code_xfile_refactor task failed: {e}"))?;
        let plan = match plan {
            Ok(plan) => plan,
            Err(e) => {
                return Ok(tool_error(format!(
                    "could not build the symbol graph for the rename: {e}"
                )));
            }
        };

        let mut notes: Vec<String> = plan
            .skipped
            .iter()
            .map(|reason| format!("Note: skipped {reason}"))
            .collect();
        if plan.files.iter().any(|file| !file.identifier_scoped) {
            notes.push(
                "Note: at least one file has no code-intel grammar and was renamed by whole-word \
                 text match, which also rewrites matches inside comments and strings; review the diff"
                    .to_string(),
            );
        }
        if plan.files.is_empty() {
            let mut output = format!(
                "No changes: no file linked to `{symbol}` in the symbol graph contains it as an identifier.\n"
            );
            for note in &notes {
                output.push_str(note);
                output.push('\n');
            }
            return Ok(tool_success(output));
        }

        let changes: Vec<FileChange> = plan
            .files
            .iter()
            .map(|file| FileChange::modify(file.path.clone(), &file.original, file.updated.clone()))
            .collect();
        let occurrences: usize = plan.files.iter().map(|file| file.occurrences).sum();
        let mut budget = DiffBudget::new(MAX_DIFF_BLOCKS, MAX_DIFF_BYTES);

        if !applying {
            let mut output = format!(
                "Preview: rename `{symbol}` -> `{new_name}`: {occurrences} occurrence(s) in {} \
                 file(s); nothing was written\n",
                changes.len()
            );
            for change in &changes {
                let (added, deleted) = change.line_stats();
                output.push_str(&format!(
                    "{} (+{added} -{deleted})\n",
                    display.show(&change.path)
                ));
            }
            let mut diffs = String::new();
            for change in &changes {
                budget.append(&mut diffs, &display.show(&change.path), &change.before, &change.after);
            }
            if !diffs.is_empty() {
                output.push('\n');
                output.push_str(&diffs);
            }
            notes.extend(budget.omitted_note());
            notes.push(
                "Note: run again with mode=apply to write these changes".to_string(),
            );
            for note in &notes {
                output.push_str(note);
                output.push('\n');
            }
            return Ok(tool_success(output));
        }

        if !self.security.record_action() {
            return Ok(tool_error("Rate limit exceeded: action budget exhausted"));
        }
        let paths: Vec<PathBuf> = changes.iter().map(|change| change.path.clone()).collect();
        let _guards = match crate::session::acquire_many_file_write_guards(paths.clone()).await {
            Ok(guards) => guards,
            Err(e) => return Ok(tool_error(format!("{e}"))),
        };
        for path in &paths {
            if let Err(e) = changeset::ensure_fresh(path) {
                return Ok(tool_error(e));
            }
        }
        let baseline = crate::code_intel::post_edit_diagnostics::baseline(&paths).await;
        let description = format!("rename {symbol} -> {new_name}");
        if let Err(e) = changeset::commit_changes(
            CommitRequest {
                ops: &self.ops_applier,
                history: None,
                origin: EditOrigin::XfileRefactorTool,
                tool_name: "code_xfile_refactor",
                description: &description,
            },
            &changes,
        )
        .await
        {
            return Ok(tool_error(format!("cross-file refactor failed: {e}")));
        }

        let checkpoint_id = format!("xfile_refactor::{symbol}->{new_name}");
        let artifacts: Vec<Artifact> = changes
            .iter()
            .map(|change| Artifact::new(display.show(&change.path), change.before.clone()))
            .collect();
        global_checkpoint_store().push(Checkpoint::new(
            checkpoint_id.clone(),
            format!("rename {symbol} -> {new_name}"),
            artifacts,
            vec![],
        ));

        let mut output = format!(
            "Renamed `{symbol}` -> `{new_name}`: {occurrences} occurrence(s) in {} file(s)\n",
            changes.len()
        );
        for change in &changes {
            output.push_str(&changeset::edited_line(change, &display));
            output.push('\n');
        }
        let mut diffs = String::new();
        for change in &changes {
            budget.append(&mut diffs, &display.show(&change.path), &change.before, &change.after);
        }
        if !diffs.is_empty() {
            output.push('\n');
            output.push_str(&diffs);
        }
        notes.extend(budget.omitted_note());
        notes.push(format!(
            "Note: flow_rollback checkpoint `{checkpoint_id}` recorded for this rename"
        ));
        for note in &notes {
            output.push_str(note);
            output.push('\n');
        }
        if let Some(feedback) =
            crate::code_intel::post_edit_diagnostics::new_error_feedback(&paths, &baseline).await
        {
            output.push_str(&feedback);
        }
        Ok(tool_success(output))
    }
}
