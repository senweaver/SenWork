// SPDX-License-Identifier: MIT
// Copyright (c) 2025-2026 SenWeaver
// Licensed under the MIT License.

use std::path::{Path, PathBuf};
use std::sync::Arc;
use std::time::Duration;

use async_trait::async_trait;
use serde_json::json;

use super::super::changeset::{
    self, CommitRequest, DiffBudget, FileChange, PathDisplay, VirtualTree, tool_error,
    tool_success,
};
use super::super::code::xfile_refactor::{self, FileRename};
use super::super::glob::WorkspaceGlob;
use super::super::traits::{Tool, ToolResult};
use super::text_edit::{
    WorkspaceEditOp, adapt_edit_newtext_eols, apply_text_edits, byte_offset_to_lsp_position,
    uri_to_local_path, workspace_edit_ops,
};
use crate::apply_model::{EditOrigin, OpsApplier};
use crate::security::SecurityPolicy;

const LSP_RENAME_TIMEOUT: Duration = Duration::from_secs(60);
const GLOB_WALK_BUDGET: Duration = Duration::from_secs(30);
const MAX_GLOB_FILES: usize = 20_000;
const MAX_DIFF_BLOCKS: usize = 12;
const MAX_DIFF_BYTES: usize = 64 * 1024;

pub struct LspRenameTool {
    security: Arc<SecurityPolicy>,
    ops_applier: Arc<OpsApplier>,
}

struct RenameOutcome {
    headline: String,
    changes: Vec<FileChange>,
    notes: Vec<String>,
}

enum LspRenameAttempt {
    Edit(serde_json::Value),
    Unavailable(String),
    Refused(String),
}

fn refused_rename_error(symbol: &str, shown: &str, reason: &str) -> String {
    format!(
        "lsp_rename did not rename `{symbol}` in {shown}: {reason}. Nothing was renamed and no \
         files were changed. Check that line/column point at an occurrence of `{symbol}`, retry \
         once the language server has finished indexing, or pass glob_pattern explicitly for a \
         tree-sitter identifier rename."
    )
}

enum ResolvedEdit {
    Text {
        path: PathBuf,
        edits: Vec<serde_json::Value>,
    },
    Create {
        path: PathBuf,
        overwrite: bool,
        ignore_if_exists: bool,
    },
    Rename {
        from: PathBuf,
        to: PathBuf,
        overwrite: bool,
        ignore_if_exists: bool,
    },
    Delete {
        path: PathBuf,
        ignore_if_not_exists: bool,
    },
}

fn is_identifier_char(c: char) -> bool {
    c.is_alphanumeric() || c == '_' || c == '$'
}

fn word_occurrences(text: &str, symbol: &str) -> Vec<usize> {
    let mut found = Vec::new();
    let mut from = 0usize;
    while let Some(rel) = text[from..].find(symbol) {
        let start = from + rel;
        let end = start + symbol.len();
        let before_ok = !text[..start].chars().next_back().is_some_and(is_identifier_char);
        let after_ok = !text[end..].chars().next().is_some_and(is_identifier_char);
        if before_ok && after_ok {
            found.push(start);
        }
        from = start + symbol.chars().next().map(char::len_utf8).unwrap_or(1);
        if from >= text.len() {
            break;
        }
    }
    found
}

fn locate_symbol(
    text: &str,
    path: &Path,
    symbol: &str,
    line: Option<usize>,
    column: Option<usize>,
) -> Result<(u32, u32), String> {
    if let Some(line_no) = line {
        let lines: Vec<&str> = text.split('\n').collect();
        let content = line_no
            .checked_sub(1)
            .and_then(|idx| lines.get(idx).copied())
            .map(|l| l.strip_suffix('\r').unwrap_or(l))
            .ok_or_else(|| {
                format!(
                    "line {line_no} is outside the file ({} lines)",
                    lines.len()
                )
            })?;
        let occurrences = word_occurrences(content, symbol);
        let chosen = match column.filter(|c| *c > 0) {
            Some(column) => {
                let target = column - 1;
                let symbol_chars = symbol.chars().count();
                occurrences.iter().copied().min_by_key(|start| {
                    let char_start = content[..*start].chars().count();
                    if target >= char_start && target < char_start + symbol_chars {
                        0
                    } else {
                        target.abs_diff(char_start) + 1
                    }
                })
            }
            None => occurrences.first().copied(),
        }
        .ok_or_else(|| format!("`{symbol}` does not appear as a whole word on line {line_no}"))?;
        let line_offset: usize = lines[..line_no - 1].iter().map(|l| l.len() + 1).sum();
        return Ok(byte_offset_to_lsp_position(text, line_offset + chosen));
    }
    let offset = xfile_refactor::identifier_ranges(text, path, symbol)
        .and_then(|ranges| ranges.first().map(|(start, _)| *start))
        .or_else(|| word_occurrences(text, symbol).first().copied())
        .ok_or_else(|| format!("`{symbol}` does not appear as a whole word in the file"))?;
    Ok(byte_offset_to_lsp_position(text, offset))
}

impl LspRenameTool {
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

    fn resolve_uri(&self, uri: &str) -> Result<PathBuf, String> {
        let local = uri_to_local_path(uri);
        if !self.security.is_path_allowed(&local.to_string_lossy()) {
            return Err(format!(
                "{} is outside the paths this session may edit",
                local.display()
            ));
        }
        changeset::secure_target(&self.security, &local)
            .map_err(|e| format!("{}: {e}", local.display()))
    }

    async fn request_lsp_rename(
        &self,
        path: &Path,
        text: &str,
        position: (u32, u32),
        new_name: &str,
    ) -> LspRenameAttempt {
        let Some(services) = crate::services::try_get_services() else {
            return LspRenameAttempt::Unavailable(
                "language services are not initialized".to_string(),
            );
        };
        let plain = crate::util::strip_verbatim_prefix(path.to_path_buf());
        let Some(language) = crate::services::lsp::core::detect_language(&plain) else {
            return LspRenameAttempt::Unavailable(
                "no language server is known for this file type".to_string(),
            );
        };
        let root = crate::services::lsp::core::infer_workspace_root(&plain)
            .unwrap_or_else(|| self.security.workspace_dir());
        if let Err(e) = services.lsp.ensure_server_started(language, &root).await {
            return LspRenameAttempt::Unavailable(format!(
                "the {language} language server could not be started: {e:#}"
            ));
        }
        if let Err(e) = services
            .lsp
            .change_text_document(&plain, language, text, 0)
            .await
        {
            return LspRenameAttempt::Unavailable(format!(
                "the {language} language server could not be synced with the file: {e:#}"
            ));
        }
        let params = json!({
            "textDocument": { "uri": crate::services::lsp::core::path_to_uri(&plain) },
            "position": { "line": position.0, "character": position.1 },
            "newName": new_name
        });
        let answered = tokio::time::timeout(
            LSP_RENAME_TIMEOUT,
            services
                .lsp
                .request(language, &root, Some(&plain), "textDocument/rename", params),
        )
        .await;
        let response = match answered {
            Ok(Ok(response)) => response,
            Ok(Err(e)) => {
                if services.lsp.is_server_running(language, &root).await {
                    return LspRenameAttempt::Refused(format!(
                        "the {language} language server did not complete the rename: {e:#}"
                    ));
                }
                return LspRenameAttempt::Unavailable(format!(
                    "the {language} language server stopped while handling the rename: {e:#}"
                ));
            }
            Err(_) => {
                return LspRenameAttempt::Refused(format!(
                    "the {language} language server did not answer the rename request within {}s",
                    LSP_RENAME_TIMEOUT.as_secs()
                ));
            }
        };
        if response.is_null() {
            return LspRenameAttempt::Refused(format!(
                "the {language} language server answered with no result: it found no renameable \
                 symbol at that position"
            ));
        }
        LspRenameAttempt::Edit(response)
    }

    async fn changes_from_workspace_edit(
        &self,
        response: &serde_json::Value,
        symbol: &str,
    ) -> Result<(Vec<FileChange>, usize), String> {
        let ops = workspace_edit_ops(response)?;
        let mut resolved: Vec<ResolvedEdit> = Vec::with_capacity(ops.len());
        let mut paths: Vec<PathBuf> = Vec::new();
        for op in ops {
            let edit = match op {
                WorkspaceEditOp::Text { uri, edits } => ResolvedEdit::Text {
                    path: self.resolve_uri(&uri)?,
                    edits,
                },
                WorkspaceEditOp::Create {
                    uri,
                    overwrite,
                    ignore_if_exists,
                } => ResolvedEdit::Create {
                    path: self.resolve_uri(&uri)?,
                    overwrite,
                    ignore_if_exists,
                },
                WorkspaceEditOp::Rename {
                    old_uri,
                    new_uri,
                    overwrite,
                    ignore_if_exists,
                } => ResolvedEdit::Rename {
                    from: self.resolve_uri(&old_uri)?,
                    to: self.resolve_uri(&new_uri)?,
                    overwrite,
                    ignore_if_exists,
                },
                WorkspaceEditOp::Delete {
                    uri,
                    ignore_if_not_exists,
                } => ResolvedEdit::Delete {
                    path: self.resolve_uri(&uri)?,
                    ignore_if_not_exists,
                },
            };
            match &edit {
                ResolvedEdit::Text { path, .. }
                | ResolvedEdit::Create { path, .. }
                | ResolvedEdit::Delete { path, .. } => paths.push(path.clone()),
                ResolvedEdit::Rename { from, to, .. } => {
                    paths.push(from.clone());
                    paths.push(to.clone());
                }
            }
            resolved.push(edit);
        }
        let mut tree = tokio::task::spawn_blocking(move || VirtualTree::load(&paths))
            .await
            .map_err(|e| format!("file loading task failed: {e}"))?;
        let mut edit_count = 0usize;
        for edit in resolved {
            match edit {
                ResolvedEdit::Text { path, edits } => {
                    let shown = path.display().to_string();
                    let text = tree.text(&path).map_err(|e| format!("{shown}: {e}"))?;
                    let dominant = crate::tools::file::eol::dominant_eol(text);
                    let adapted = adapt_edit_newtext_eols(&edits, dominant);
                    for edit in &adapted {
                        let start = super::text_edit::lsp_position_to_byte_offset(
                            text,
                            edit.pointer("/range/start/line").and_then(|v| v.as_u64()).unwrap_or(0) as usize,
                            edit.pointer("/range/start/character").and_then(|v| v.as_u64()).unwrap_or(0) as usize,
                        );
                        let end = super::text_edit::lsp_position_to_byte_offset(
                            text,
                            edit.pointer("/range/end/line").and_then(|v| v.as_u64()).unwrap_or(0) as usize,
                            edit.pointer("/range/end/character").and_then(|v| v.as_u64()).unwrap_or(0) as usize,
                        );
                        if start < end && end <= text.len() && !text[start..end].contains(symbol) {
                            return Err(format!(
                                "{shown}: an edit replaces `{}`, which does not contain `{symbol}`; the \
                                 language server's view of this file looks out of date",
                                crate::util::truncate_str_bytes(&text[start..end], 80)
                            ));
                        }
                    }
                    let (updated, applied) =
                        apply_text_edits(text, &adapted).map_err(|e| format!("{shown}: {e}"))?;
                    edit_count += applied;
                    tree.set_text(&path, updated)
                        .map_err(|e| format!("{shown}: {e}"))?;
                }
                ResolvedEdit::Create {
                    path,
                    overwrite,
                    ignore_if_exists,
                } => {
                    let shown = path.display().to_string();
                    if tree.exists(&path) {
                        if overwrite {
                            tree.set_text(&path, String::new())
                                .map_err(|e| format!("{shown}: {e}"))?;
                        } else if !ignore_if_exists {
                            return Err(format!("{shown}: the server asked to create a file that already exists"));
                        }
                    } else {
                        tree.create(&path, String::new())
                            .map_err(|e| format!("{shown}: {e}"))?;
                    }
                }
                ResolvedEdit::Rename {
                    from,
                    to,
                    overwrite,
                    ignore_if_exists,
                } => {
                    let shown = format!("{} -> {}", from.display(), to.display());
                    if tree.exists(&to) && from != to {
                        if overwrite {
                            tree.delete(&to).map_err(|e| format!("{shown}: {e}"))?;
                        } else if ignore_if_exists {
                            continue;
                        } else {
                            return Err(format!("{shown}: the destination already exists"));
                        }
                    }
                    tree.rename(&from, &to).map_err(|e| format!("{shown}: {e}"))?;
                }
                ResolvedEdit::Delete {
                    path,
                    ignore_if_not_exists,
                } => {
                    if !tree.exists(&path) && ignore_if_not_exists {
                        continue;
                    }
                    tree.delete(&path)
                        .map_err(|e| format!("{}: {e}", path.display()))?;
                }
            }
        }
        Ok((tree.changes()?, edit_count))
    }

    async fn tree_sitter_fallback(
        &self,
        path: &Path,
        shown: &str,
        symbol: &str,
        new_name: &str,
        reason: &str,
    ) -> Result<RenameOutcome, String> {
        if !xfile_refactor::tree_sitter_rename_supported(path) {
            return Err(format!(
                "lsp_rename could not rename `{symbol}` in {shown}: no language server is \
                 available ({reason}) and no tree-sitter grammar is available for this file type, so \
                 there is no safe fallback. No files were changed. Configure a language server for \
                 this language, or change the references explicitly with patch_apply."
            ));
        }
        let security = Arc::clone(&self.security);
        let target = path.to_path_buf();
        let shown_target = shown.to_string();
        let symbol_owned = symbol.to_string();
        let new_name_owned = new_name.to_string();
        let plan = tokio::task::spawn_blocking(move || {
            let display = PathDisplay::new(&security);
            let workspace = security.workspace_dir();
            let mut plan = xfile_refactor::plan_symbol_rename(
                &security,
                &workspace,
                &display,
                &symbol_owned,
                &new_name_owned,
                false,
            )?;
            if !plan.files.iter().any(|file| file.path == target) {
                match xfile_refactor::rename_in_file(
                    &security,
                    &target,
                    &shown_target,
                    &symbol_owned,
                    &new_name_owned,
                    None,
                ) {
                    FileRename::Renamed(planned) => plan.files.push(planned),
                    FileRename::Unchanged => {}
                    FileRename::Skipped(reason) => plan.skipped.push(reason),
                }
            }
            anyhow::Ok(plan)
        })
        .await
        .map_err(|e| format!("tree-sitter rename task failed: {e}"))?
        .map_err(|e| format!("tree-sitter rename could not build the symbol graph: {e}"))?;
        if plan.files.is_empty() {
            return Err(format!(
                "lsp_rename could not rename `{symbol}`: no language server is available \
                 ({reason}) and the tree-sitter fallback found no identifier named `{symbol}` to \
                 rename. No files were changed."
            ));
        }
        let occurrences: usize = plan.files.iter().map(|file| file.occurrences).sum();
        let changes: Vec<FileChange> = plan
            .files
            .iter()
            .map(|file| FileChange::modify(file.path.clone(), &file.original, file.updated.clone()))
            .collect();
        let mut notes = vec![format!(
            "Note: no language server is available ({reason}); renamed identifier \
             tokens named `{symbol}` with tree-sitter in the files the symbol graph links to it \
             (comments and strings untouched). Identifiers with the same name that belong to other \
             symbols in those files were renamed too — review the diff"
        )];
        notes.extend(plan.skipped.iter().map(|reason| format!("Note: skipped {reason}")));
        Ok(RenameOutcome {
            headline: format!(
                "`{symbol}` -> `{new_name}` with tree-sitter (language server unavailable): \
                 {occurrences} occurrence(s) in {} file(s)",
                changes.len()
            ),
            changes,
            notes,
        })
    }

    async fn file_rename(
        &self,
        raw_path: &str,
        symbol: &str,
        new_name: &str,
        line: Option<usize>,
        column: Option<usize>,
        display: &PathDisplay,
    ) -> Result<RenameOutcome, String> {
        let path = changeset::resolve_write_target(&self.security, raw_path)
            .map_err(|e| format!("{raw_path}: {e}"))?;
        let shown = display.show(&path);
        let read_path = path.clone();
        let original = tokio::task::spawn_blocking(move || changeset::read_text_file(&read_path))
            .await
            .map_err(|e| format!("read task failed: {e}"))?
            .map_err(|e| format!("{shown}: {e}"))?;
        let position = locate_symbol(&original.text, &path, symbol, line, column)
            .map_err(|e| format!("{shown}: {e}"))?;
        match self
            .request_lsp_rename(&path, &original.text, position, new_name)
            .await
        {
            LspRenameAttempt::Edit(response) => {
                let (changes, edit_count) = self
                    .changes_from_workspace_edit(&response, symbol)
                    .await
                    .map_err(|e| {
                        format!(
                            "the language server proposed a rename that cannot be applied safely: \
                             {e}. No files were changed."
                        )
                    })?;
                if changes.is_empty() {
                    return Err(refused_rename_error(
                        symbol,
                        &shown,
                        "the language server returned no edits for that position",
                    ));
                }
                Ok(RenameOutcome {
                    headline: format!(
                        "`{symbol}` -> `{new_name}` via the language server: \
                         {edit_count} edit(s) in {} file(s)",
                        changes.len()
                    ),
                    changes,
                    notes: Vec::new(),
                })
            }
            LspRenameAttempt::Unavailable(reason) => {
                self.tree_sitter_fallback(&path, &shown, symbol, new_name, &reason)
                    .await
            }
            LspRenameAttempt::Refused(reason) => {
                Err(refused_rename_error(symbol, &shown, &reason))
            }
        }
    }

    async fn glob_rename(
        &self,
        pattern: &str,
        symbol: &str,
        new_name: &str,
        display: &PathDisplay,
    ) -> Result<RenameOutcome, String> {
        let root = display.root().to_path_buf();
        if root.as_os_str().is_empty() || !root.is_dir() {
            return Err("glob_pattern mode needs an open workspace folder".to_string());
        }
        let glob = WorkspaceGlob::compile(&root, pattern)?;
        let security = Arc::clone(&self.security);
        let symbol_owned = symbol.to_string();
        let new_name_owned = new_name.to_string();
        let (planned, skipped, unsupported, searched) = tokio::task::spawn_blocking(move || {
            let walk = glob.walk(&root, MAX_GLOB_FILES, GLOB_WALK_BUDGET)?;
            let searched = walk.files.len();
            let mut planned = Vec::new();
            let mut skipped = Vec::new();
            let mut unsupported = 0usize;
            for file in walk.files {
                if !xfile_refactor::tree_sitter_rename_supported(&file.absolute) {
                    unsupported += 1;
                    continue;
                }
                match xfile_refactor::rename_in_file(
                    &security,
                    &file.absolute,
                    &file.relative,
                    &symbol_owned,
                    &new_name_owned,
                    None,
                ) {
                    FileRename::Renamed(file) => planned.push(file),
                    FileRename::Unchanged => {}
                    FileRename::Skipped(reason) => skipped.push(reason),
                }
            }
            Ok::<_, String>((planned, skipped, unsupported, searched))
        })
        .await
        .map_err(|e| format!("glob rename task failed: {e}"))??;
        if planned.is_empty() {
            return Err(format!(
                "no file matching '{pattern}' contains `{symbol}` as an identifier (searched \
                 {searched} file(s); {unsupported} had no tree-sitter grammar). No files were changed."
            ));
        }
        let occurrences: usize = planned.iter().map(|file| file.occurrences).sum();
        let changes: Vec<FileChange> = planned
            .iter()
            .map(|file| FileChange::modify(file.path.clone(), &file.original, file.updated.clone()))
            .collect();
        let mut notes: Vec<String> = skipped
            .iter()
            .map(|reason| format!("Note: skipped {reason}"))
            .collect();
        if unsupported > 0 {
            notes.push(format!(
                "Note: {unsupported} matching file(s) have no tree-sitter grammar and were not \
                 searched; rename occurrences in them explicitly if needed"
            ));
        }
        notes.push(format!(
            "Note: glob mode renames every identifier token named `{symbol}` in the matching files \
             (comments and strings untouched), including unrelated symbols that share the name; use \
             path mode for a language-server rename"
        ));
        Ok(RenameOutcome {
            headline: format!(
                "`{symbol}` -> `{new_name}` with tree-sitter in files matching '{pattern}': \
                 {occurrences} occurrence(s) in {} file(s)",
                changes.len()
            ),
            changes,
            notes,
        })
    }

    async fn finish(
        &self,
        outcome: RenameOutcome,
        dry_run: bool,
        display: &PathDisplay,
        description: &str,
    ) -> ToolResult {
        let RenameOutcome {
            headline,
            changes,
            mut notes,
        } = outcome;
        let mut touched: Vec<PathBuf> = Vec::new();
        for change in &changes {
            for path in change.touched_paths() {
                if !touched.contains(&path) {
                    touched.push(path);
                }
            }
        }
        let diagnostic_paths: Vec<PathBuf> = changes
            .iter()
            .filter(|change| !matches!(change.kind, changeset::ChangeKind::Delete))
            .map(|change| change.path.clone())
            .collect();
        let mut feedback = None;
        if !dry_run {
            if !self.security.record_action() {
                return tool_error("Rate limit exceeded: action budget exhausted");
            }
            let _guards = match crate::session::acquire_many_file_write_guards(touched.clone()).await
            {
                Ok(guards) => guards,
                Err(e) => return tool_error(format!("{e}")),
            };
            for path in &touched {
                if path.exists()
                    && let Err(e) = changeset::ensure_fresh(path)
                {
                    return tool_error(e);
                }
            }
            let baseline =
                crate::code_intel::post_edit_diagnostics::baseline(&diagnostic_paths).await;
            if let Err(e) = changeset::commit_changes(
                CommitRequest {
                    ops: &self.ops_applier,
                    history: None,
                    origin: EditOrigin::LspRenameTool,
                    tool_name: "lsp_rename",
                    description,
                },
                &changes,
            )
            .await
            {
                return tool_error(format!("lsp_rename failed: {e}"));
            }
            feedback = crate::code_intel::post_edit_diagnostics::new_error_feedback(
                &diagnostic_paths,
                &baseline,
            )
            .await;
        }
        let mut output = if dry_run {
            format!("Preview (dry run; no files were written): rename {headline}\n")
        } else {
            format!("Renamed {headline}\n")
        };
        for change in &changes {
            output.push_str(&if dry_run {
                changeset::summary_line(change, display)
            } else {
                changeset::edited_line(change, display)
            });
            output.push('\n');
        }
        let mut budget = DiffBudget::new(MAX_DIFF_BLOCKS, MAX_DIFF_BYTES);
        let mut diffs = String::new();
        for change in &changes {
            if matches!(change.kind, changeset::ChangeKind::Delete) {
                continue;
            }
            budget.append(
                &mut diffs,
                &display.show(&change.path),
                &change.before,
                &change.after,
            );
        }
        if !diffs.is_empty() {
            output.push('\n');
            output.push_str(&diffs);
        }
        notes.extend(budget.omitted_note());
        for note in &notes {
            output.push_str(note);
            output.push('\n');
        }
        if let Some(feedback) = feedback {
            output.push_str(&feedback);
        }
        tool_success(output)
    }
}

#[async_trait]
impl Tool for LspRenameTool {
    fn name(&self) -> &str {
        "lsp_rename"
    }

    fn description(&self) -> &str {
        "Rename a symbol semantically. path mode asks the file's language server \
         (textDocument/rename) for a binding-accurate rename of the symbol at line/column (or of its \
         first identifier occurrence) and applies every returned edit — across all files, including \
         file renames — atomically in one checkpointed batch. If no language server is available \
         (none is known for the file type, or it cannot be started), it falls back to a tree-sitter \
         identifier rename in the files the workspace symbol graph links to the symbol (comments \
         and strings untouched, but same-named identifiers in those files are renamed too, and the \
         output says so); if the file type has no tree-sitter grammar it fails without changing \
         anything — it never does a plain text replace. If a running language server does not \
         produce a rename (an error, a timeout, no renameable symbol at that position, or no \
         edits), the call fails with the server's answer and changes nothing instead of falling \
         back: fix line/column, retry after indexing, or use glob_pattern mode explicitly. \
         glob_pattern mode renames identifier tokens with tree-sitter in every matching \
         file (respecting .gitignore, skipping build folders). Output: a `Renamed ...` headline, one \
         `Edited <path> (+a -d)` line per file (or `Renamed old -> new`, `Created`, `Deleted` for \
         file operations), the diffs, then Note lines. dry_run=true writes nothing and returns a \
         `Preview (dry run; no files were written): rename ...` headline with `M path (+a -d)` / \
         `A path (+n)` / `D path` / `R old -> new (+a -d)` lines and the same diffs."
    }

    fn parameters_schema(&self) -> serde_json::Value {
        json!({
            "type": "object",
            "properties": {
                "path": {
                    "type": "string",
                    "description": "File containing the symbol (language-server mode). Use either path or glob_pattern."
                },
                "glob_pattern": {
                    "type": "string",
                    "description": "Glob relative to the workspace (e.g. 'src/**/*.ts') for a tree-sitter identifier rename across matching files."
                },
                "symbol_name": {
                    "type": "string",
                    "description": "Current name of the symbol."
                },
                "new_name": {
                    "type": "string",
                    "description": "New name for the symbol."
                },
                "line": {
                    "type": "integer",
                    "minimum": 1,
                    "description": "1-based line of an occurrence of the symbol in path (recommended when the name occurs more than once)."
                },
                "column": {
                    "type": "integer",
                    "minimum": 1,
                    "description": "1-based character column of that occurrence on the line."
                },
                "dry_run": {
                    "type": "boolean",
                    "description": "Show the resulting diffs without writing (default false)."
                }
            },
            "required": ["symbol_name", "new_name"]
        })
    }

    fn effect(&self) -> crate::tools::ToolEffect {
        crate::tools::ToolEffect::WritesFiles
    }

    async fn execute(&self, args: serde_json::Value) -> anyhow::Result<ToolResult> {
        let symbol = args
            .get("symbol_name")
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
        if symbol.is_empty() || new_name.is_empty() {
            return Ok(tool_error("symbol_name and new_name are required"));
        }
        if symbol == new_name {
            return Ok(tool_error("symbol_name and new_name must be different"));
        }
        if !xfile_refactor::is_valid_identifier_name(&new_name) {
            return Ok(tool_error(format!(
                "`{new_name}` is not a valid identifier name (no whitespace, brackets, quotes or \
                 separators)"
            )));
        }
        let dry_run = args
            .get("dry_run")
            .and_then(|v| v.as_bool())
            .unwrap_or(false)
            || crate::util::get_runtime_var("SEN_DRY_RUN").as_deref() == Some("1");
        if !dry_run {
            if !self.security.can_act() {
                return Ok(tool_error("Action blocked: autonomy is read-only"));
            }
            if self.security.is_rate_limited() {
                return Ok(tool_error(
                    "Rate limit exceeded: too many actions in the last hour",
                ));
            }
        }
        let display = PathDisplay::new(&self.security);
        let line = args
            .get("line")
            .and_then(|v| v.as_u64())
            .map(|v| v as usize);
        let column = args
            .get("column")
            .or_else(|| args.get("character"))
            .and_then(|v| v.as_u64())
            .map(|v| v as usize);
        let outcome = match (
            args.get("glob_pattern").and_then(|v| v.as_str()),
            changeset::path_arg(&args, &["file_path"]),
        ) {
            (Some(pattern), _) => {
                self.glob_rename(pattern, &symbol, &new_name, &display)
                    .await
            }
            (None, Some(path)) => {
                self.file_rename(path, &symbol, &new_name, line, column, &display)
                    .await
            }
            (None, None) => Err("either path or glob_pattern is required".to_string()),
        };
        let outcome = match outcome {
            Ok(outcome) => outcome,
            Err(e) => return Ok(tool_error(e)),
        };
        let description = format!("rename {symbol} -> {new_name}");
        Ok(self.finish(outcome, dry_run, &display, &description).await)
    }
}
