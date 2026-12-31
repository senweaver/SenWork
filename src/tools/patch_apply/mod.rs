// SPDX-License-Identifier: MIT
// Copyright (c) 2025-2026 SenWeaver
// Licensed under the MIT License.

mod locate;
mod parse;

use std::path::PathBuf;
use std::sync::Arc;

use async_trait::async_trait;
use serde_json::json;

use self::locate::{Document, Placement, Tier};
use self::parse::{FileOp, Hunk, PatchPath};
use super::changeset::{
    self, ChangeKind, CommitRequest, DiffBudget, PathDisplay, VirtualTree, tool_error,
    tool_success,
};
use super::traits::{Tool, ToolResult};
use crate::apply_model::{EditOrigin, FastApplyRefiner, LlmRefiner, OpsApplier};
use crate::security::SecurityPolicy;

const MAX_NOTES: usize = 24;
const MAX_DIFF_BLOCKS: usize = 40;
const MAX_DIFF_BYTES: usize = 96 * 1024;

pub struct PatchApplyTool {
    security: Arc<SecurityPolicy>,
    ops_applier: Arc<OpsApplier>,
}

enum ResolvedOp {
    Update {
        path: PathBuf,
        move_to: Option<PathBuf>,
        hunks: Vec<Hunk>,
    },
    Add {
        path: PathBuf,
        text: String,
    },
    Delete {
        path: PathBuf,
        expected: Option<Vec<String>>,
    },
    Copy {
        from: PathBuf,
        to: PathBuf,
        hunks: Vec<Hunk>,
    },
}

impl ResolvedOp {
    fn read_paths(&self) -> Vec<&PathBuf> {
        match self {
            ResolvedOp::Update { path, .. } => vec![path],
            ResolvedOp::Copy { from, .. } => vec![from],
            ResolvedOp::Add { .. } | ResolvedOp::Delete { .. } => Vec::new(),
        }
    }

    fn written_paths(&self) -> Vec<&PathBuf> {
        match self {
            ResolvedOp::Update { path, move_to, .. } => {
                let mut out = vec![path];
                if let Some(target) = move_to {
                    out.push(target);
                }
                out
            }
            ResolvedOp::Add { path, .. } | ResolvedOp::Delete { path, .. } => vec![path],
            ResolvedOp::Copy { to, .. } => vec![to],
        }
    }

    fn needs_prior_read(&self) -> Option<&PathBuf> {
        match self {
            ResolvedOp::Update { path, hunks, .. } if !hunks.is_empty() => Some(path),
            ResolvedOp::Copy { from, hunks, .. } if !hunks.is_empty() => Some(from),
            _ => None,
        }
    }
}

#[derive(Default)]
struct Ladder {
    refiner: Option<Option<Arc<FastApplyRefiner>>>,
    abandoned: bool,
}

impl Ladder {
    fn get(&mut self) -> Option<Arc<FastApplyRefiner>> {
        if self.abandoned {
            return None;
        }
        self.refiner
            .get_or_insert_with(crate::apply_model::fast_apply::runtime_ladder_refiner)
            .clone()
    }

    fn abandon(&mut self) {
        self.abandoned = true;
    }
}

fn failure_message(errors: &[String]) -> String {
    let mut unique: Vec<&String> = Vec::new();
    for error in errors {
        if !unique.contains(&error) {
            unique.push(error);
        }
    }
    let body: Vec<&str> = unique.iter().map(|e| e.as_str()).collect();
    format!(
        "patch_apply failed; no files were changed.\n{}",
        body.join("\n")
    )
}

fn append_notes(output: &mut String, notes: &[String]) {
    if notes.is_empty() {
        return;
    }
    if !output.is_empty() && !output.ends_with('\n') {
        output.push('\n');
    }
    for note in notes.iter().take(MAX_NOTES) {
        output.push_str(note);
        output.push('\n');
    }
    if notes.len() > MAX_NOTES {
        output.push_str(&format!(
            "Note: {} more note(s) omitted\n",
            notes.len() - MAX_NOTES
        ));
    }
}

struct RepairedHunk {
    doc: Document,
    line: usize,
}

fn refined_hunks(refined: &str, shown: &str) -> Result<Vec<Hunk>, String> {
    let parsed = match parse::parse_patch(refined) {
        Ok(parsed) => parsed,
        Err(_) => parse::parse_patch(&format!("--- a/{shown}\n+++ b/{shown}\n{refined}"))
            .map_err(|e| format!("its diff could not be parsed: {e}"))?,
    };
    let mut ops = parsed.ops.into_iter();
    match (ops.next(), ops.next()) {
        (
            Some(FileOp::Update {
                move_to: None,
                hunks,
                ..
            }),
            None,
        ) if !hunks.is_empty() => Ok(hunks),
        _ => Err("its diff is not a single in-place change of this file".to_string()),
    }
}

async fn repair_hunk(
    doc: &Document,
    hunk: &Hunk,
    shown: &str,
    refiner: &FastApplyRefiner,
) -> Result<RepairedHunk, String> {
    let current = doc.finish();
    let diff = doc.hunk_diff(hunk, shown);
    let hint = (!hunk.headers.is_empty())
        .then(|| format!("The change belongs inside `{}`.", hunk.headers.join(" > ")));
    let refined = refiner
        .refine(&current, &diff, hint.as_deref())
        .await
        .map_err(|e| format!("it returned no usable diff ({e})"))?;
    let mut trial = doc.clone();
    let mut first_line: Option<usize> = None;
    for mut piece in refined_hunks(&refined, shown)? {
        piece.ordinal = hunk.ordinal;
        piece.old_start = None;
        match trial.apply_relaxed(&piece) {
            Ok(Some(placement)) => {
                if first_line.is_none() {
                    first_line = Some(placement.line);
                }
            }
            Ok(None) => {
                return Err(
                    "the context of its rewritten hunk is not in the file either".to_string(),
                );
            }
            Err(ambiguous) => {
                return Err(format!(
                    "its rewritten hunk is still ambiguous: {}",
                    ambiguous.message()
                ));
            }
        }
    }
    let line = first_line.ok_or_else(|| "its diff contains no hunks".to_string())?;
    if trial.finish() == current {
        return Err("its rewritten hunk leaves the file unchanged".to_string());
    }
    Ok(RepairedHunk { doc: trial, line })
}

fn describe_placement(placement: &Placement, hunk: &Hunk, shown: &str, notes: &mut Vec<String>) {
    if placement.tier != Tier::Exact {
        notes.push(format!(
            "Note: hunk {} of {shown} matched at line {} {}",
            hunk.ordinal,
            placement.line,
            placement.tier.describe()
        ));
    }
    if let (Some(stated), Some(offset)) = (placement.stated, placement.offset)
        && offset.unsigned_abs() > 3
    {
        notes.push(format!(
            "Note: hunk {} of {shown} was applied at line {} although its header stated line {stated}",
            hunk.ordinal, placement.line
        ));
    }
}

impl PatchApplyTool {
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

    fn resolve_existing(&self, path: &PatchPath) -> Result<PathBuf, String> {
        let primary = changeset::resolve_write_target(&self.security, &path.path);
        if matches!(&primary, Ok(p) if p.exists()) {
            return primary;
        }
        if let Some(alternate) = &path.alternate
            && let Ok(candidate) = changeset::resolve_write_target(&self.security, alternate)
            && candidate.exists()
        {
            return Ok(candidate);
        }
        primary
    }

    fn resolve_new(&self, path: &PatchPath) -> Result<PathBuf, String> {
        changeset::resolve_write_target(&self.security, &path.path)
    }

    fn resolve_op(
        &self,
        op: FileOp,
        eol: &str,
        notes: &mut Vec<String>,
    ) -> Result<ResolvedOp, String> {
        match op {
            FileOp::Update {
                path,
                move_to,
                hunks,
                in_place_fallbacks,
            } => {
                let primary = self.resolve_existing(&path);
                if !matches!(&primary, Ok(p) if p.exists()) {
                    for fallback in &in_place_fallbacks {
                        if let Ok(candidate) = self.resolve_existing(fallback)
                            && candidate.exists()
                        {
                            notes.push(format!(
                                "Note: the diff headers name different files ('{}' and '{}') \
                                 without rename headers; '{}' does not exist, so the hunks were \
                                 applied in place to the existing file '{}' (no rename)",
                                path.path,
                                move_to.as_ref().map_or(path.path.as_str(), |m| m.path.as_str()),
                                path.path,
                                fallback.path
                            ));
                            return Ok(ResolvedOp::Update {
                                path: candidate,
                                move_to: None,
                                hunks,
                            });
                        }
                    }
                }
                let resolved = primary.map_err(|e| format!("{}: {e}", path.path))?;
                let target = match move_to {
                    Some(target) => Some(
                        self.resolve_new(&target)
                            .map_err(|e| format!("{}: {e}", target.path))?,
                    ),
                    None => None,
                };
                Ok(ResolvedOp::Update {
                    path: resolved,
                    move_to: target,
                    hunks,
                })
            }
            FileOp::Add {
                path,
                lines,
                final_newline,
            } => {
                let resolved = self
                    .resolve_new(&path)
                    .map_err(|e| format!("{}: {e}", path.path))?;
                let mut text = lines.join(eol);
                if final_newline && !lines.is_empty() {
                    text.push_str(eol);
                }
                Ok(ResolvedOp::Add {
                    path: resolved,
                    text,
                })
            }
            FileOp::Delete { path, expected } => {
                let resolved = self
                    .resolve_existing(&path)
                    .map_err(|e| format!("{}: {e}", path.path))?;
                Ok(ResolvedOp::Delete {
                    path: resolved,
                    expected,
                })
            }
            FileOp::Copy { from, to, hunks } => {
                let source = self
                    .resolve_existing(&from)
                    .map_err(|e| format!("{}: {e}", from.path))?;
                let target = self
                    .resolve_new(&to)
                    .map_err(|e| format!("{}: {e}", to.path))?;
                Ok(ResolvedOp::Copy {
                    from: source,
                    to: target,
                    hunks,
                })
            }
        }
    }

    async fn apply_hunks(
        &self,
        shown: &str,
        text: &str,
        hunks: &[Hunk],
        notes: &mut Vec<String>,
        ladder: &mut Ladder,
    ) -> Result<String, String> {
        let mut doc = Document::new(text);
        let mut failures: Vec<String> = Vec::new();
        for hunk in hunks {
            let failure = match doc.apply(hunk) {
                Ok(placement) => {
                    describe_placement(&placement, hunk, shown, notes);
                    continue;
                }
                Err(failure) => failure,
            };
            if !failure.is_not_found() {
                failures.push(failure.message().to_string());
                ladder.abandon();
                continue;
            }
            match doc.apply_relaxed(hunk) {
                Ok(Some(placement)) => {
                    describe_placement(&placement, hunk, shown, notes);
                    notes.push(format!(
                        "Note: hunk {} of {shown} does not match the file as it was before this \
                         patch; its context spans a region changed by an earlier hunk, so the \
                         fallback locator applied it on top of that change at line {}, the only \
                         location it matches; review the diff",
                        hunk.ordinal, placement.line
                    ));
                    continue;
                }
                Ok(None) => {}
                Err(ambiguous) => {
                    failures.push(ambiguous.message().to_string());
                    ladder.abandon();
                    continue;
                }
            }
            let Some(refiner) = ladder.get() else {
                failures.push(failure.message().to_string());
                ladder.abandon();
                continue;
            };
            match repair_hunk(&doc, hunk, shown, refiner.as_ref()).await {
                Ok(repaired) => {
                    doc = repaired.doc;
                    notes.push(format!(
                        "Note: hunk {} of {shown} could not be located and was rewritten by the \
                         fast-apply model; the rewritten hunk was applied at line {}, the only \
                         location it matches; review the diff",
                        hunk.ordinal, repaired.line
                    ));
                }
                Err(reason) => {
                    failures.push(format!(
                        "{} (the fast-apply model could not repair this hunk: {reason})",
                        failure.message()
                    ));
                    ladder.abandon();
                }
            }
        }
        if failures.is_empty() {
            Ok(doc.finish())
        } else {
            Err(format!("{shown}:\n  {}", failures.join("\n  ")))
        }
    }

    async fn apply_op(
        &self,
        op: &ResolvedOp,
        tree: &mut VirtualTree,
        display: &PathDisplay,
        notes: &mut Vec<String>,
        ladder: &mut Ladder,
    ) -> Result<(), String> {
        match op {
            ResolvedOp::Update {
                path,
                move_to,
                hunks,
            } => {
                let shown = display.show(path);
                if !tree.exists(path) {
                    return Err(format!(
                        "{shown}: file does not exist; to create it use '*** Add File: {shown}' or a \
                         diff whose old side is '--- /dev/null'"
                    ));
                }
                if !hunks.is_empty() {
                    let text = tree
                        .text(path)
                        .map_err(|e| format!("{shown}: {e}"))?
                        .to_string();
                    let updated = self
                        .apply_hunks(&shown, &text, hunks, notes, ladder)
                        .await?;
                    tree.set_text(path, updated)
                        .map_err(|e| format!("{shown}: {e}"))?;
                }
                if let Some(target) = move_to {
                    tree.rename(path, target)
                        .map_err(|e| format!("{shown} -> {}: {e}", display.show(target)))?;
                }
                Ok(())
            }
            ResolvedOp::Add { path, text } => {
                let shown = display.show(path);
                if tree.exists(path) {
                    if tree.text(path).is_ok_and(|current| current == text) {
                        notes.push(format!(
                            "Note: {shown} already exists with identical content; left unchanged"
                        ));
                        return Ok(());
                    }
                    return Err(format!(
                        "{shown}: file already exists; change it with '*** Update File: {shown}' \
                         or a ---/+++ diff, or delete it first"
                    ));
                }
                tree.create(path, text.clone())
                    .map_err(|e| format!("{shown}: {e}"))
            }
            ResolvedOp::Delete { path, expected } => {
                let shown = display.show(path);
                if let Some(expected) = expected {
                    let current = tree.text(path).map_err(|e| format!("{shown}: {e}"))?;
                    if !locate::matches_whole(current, expected) {
                        return Err(format!(
                            "{shown}: the deletion diff ({} lines) does not match the file's current \
                             content; re-read the file, or delete it regardless of content with \
                             '*** Delete File: {shown}'",
                            expected.len()
                        ));
                    }
                }
                tree.delete(path).map_err(|e| format!("{shown}: {e}"))
            }
            ResolvedOp::Copy { from, to, hunks } => {
                let source_shown = display.show(from);
                let target_shown = display.show(to);
                let text = tree
                    .text(from)
                    .map_err(|e| format!("{source_shown}: {e}"))?
                    .to_string();
                let copied = if hunks.is_empty() {
                    text
                } else {
                    self.apply_hunks(&target_shown, &text, hunks, notes, ladder)
                        .await?
                };
                tree.create(to, copied)
                    .map_err(|e| format!("{target_shown}: {e}"))
            }
        }
    }
}

#[async_trait]
impl Tool for PatchApplyTool {
    fn name(&self) -> &str {
        "patch_apply"
    }

    fn description(&self) -> &str {
        "The single tool for applying patches to workspace files. Accepts (1) a unified diff for any \
         number of files (`diff --git` headers, `--- a/x` / `+++ b/x` with or without a/ b/ \
         prefixes, `/dev/null` to create or delete, `rename from`/`rename to`, `copy from`/`copy to`, \
         `\\ No newline at end of file`, CRLF) or (2) the context-anchored envelope: `*** Begin Patch`, \
         then per file `*** Update File: path` (optionally followed by `*** Move to: new/path`) with \
         hunks introduced by `@@` or `@@ <line naming the enclosing function/class>` and lines \
         prefixed ' ' (unchanged), '-' (remove), '+' (add), optional `*** End of File`; \
         `*** Add File: path` followed by '+' lines; `*** Delete File: path`; then `*** End Patch`. \
         Hunks are located by their context: a match at the stated @@ line wins; otherwise the \
         context must match exactly ONE place, searched after the previous hunk first and then \
         earlier in the file (exact, then ignoring trailing whitespace, then ignoring indentation); \
         if it matches several places the call fails and lists the candidate lines so you can add \
         context. A hunk whose context only matches once the earlier hunks of the patch are \
         applied, or one that had to be rewritten by the fast-apply model, is accepted only when \
         it matches exactly ONE place and is reported in a `Note:`. Wrong @@ line numbers and \
         counts are tolerated. All files \
         change atomically in one checkpointed batch (any failure changes nothing). Existing files \
         must have been read with file_read in this session. Output: one line per file \
         (`M path (+a -d)`, `A path (+n)`, `D path`, `R old -> new (+a -d)`), then the applied diffs, \
         then `Note:` lines. Use dry_run=true to validate and preview without writing."
    }

    fn parameters_schema(&self) -> serde_json::Value {
        json!({
            "type": "object",
            "properties": {
                "patch": {
                    "type": "string",
                    "description": "The patch text: a unified diff (one or more files) or a '*** Begin Patch' ... '*** End Patch' envelope."
                },
                "dry_run": {
                    "type": "boolean",
                    "description": "Validate the patch and return the summary and resulting diffs without writing any file (default false)."
                }
            },
            "required": ["patch"]
        })
    }

    fn effect(&self) -> crate::tools::ToolEffect {
        crate::tools::ToolEffect::WritesFiles
    }

    async fn execute(&self, args: serde_json::Value) -> anyhow::Result<ToolResult> {
        let Some(patch) = ["patch", "input", "diff"]
            .iter()
            .find_map(|key| args.get(*key).and_then(|v| v.as_str()))
        else {
            return Ok(tool_error(
                "Missing 'patch' parameter: pass the patch text (a unified diff or a \
                 '*** Begin Patch' envelope)",
            ));
        };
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

        let patch_owned = patch.to_string();
        let parsed = match tokio::task::spawn_blocking(move || parse::parse_patch(&patch_owned)).await
        {
            Ok(Ok(parsed)) => parsed,
            Ok(Err(e)) => {
                return Ok(tool_error(format!(
                    "patch_apply could not parse the patch; no files were changed.\n{e}"
                )));
            }
            Err(e) => return Ok(tool_error(format!("patch_apply parser task failed: {e}"))),
        };
        let mut notes = parsed.notes;
        let eol = if parsed.crlf { "\r\n" } else { "\n" };
        let mut resolved: Vec<ResolvedOp> = Vec::with_capacity(parsed.ops.len());
        let mut errors: Vec<String> = Vec::new();
        for op in parsed.ops {
            match self.resolve_op(op, eol, &mut notes) {
                Ok(op) => resolved.push(op),
                Err(e) => errors.push(e),
            }
        }
        if !errors.is_empty() {
            return Ok(tool_error(failure_message(&errors)));
        }

        let display = PathDisplay::new(&self.security);
        let mut touched: Vec<PathBuf> = Vec::new();
        for op in &resolved {
            for path in op.read_paths().into_iter().chain(op.written_paths()) {
                if !touched.contains(path) {
                    touched.push(path.clone());
                }
            }
        }

        if !dry_run && !self.security.record_action() {
            return Ok(tool_error("Rate limit exceeded: action budget exhausted"));
        }
        let _guards = if dry_run {
            None
        } else {
            match crate::session::acquire_many_file_write_guards(touched.clone()).await {
                Ok(guards) => guards,
                Err(e) => return Ok(tool_error(format!("{e}"))),
            }
        };

        let load_paths = touched.clone();
        let mut tree = tokio::task::spawn_blocking(move || VirtualTree::load(&load_paths))
            .await
            .map_err(|e| anyhow::anyhow!("patch_apply file loading task failed: {e}"))?;

        let mut problems: Vec<String> = Vec::new();
        for op in resolved.iter().filter(|_| !dry_run) {
            if let Some(path) = op.needs_prior_read()
                && tree.originally_exists(path)
                && let Err(e) = changeset::ensure_read(path, &display.show(path))
            {
                problems.push(e);
            }
            for path in op.written_paths() {
                if tree.originally_exists(path)
                    && let Err(e) = changeset::ensure_fresh(path)
                {
                    problems.push(e);
                }
            }
        }
        if !problems.is_empty() {
            return Ok(tool_error(failure_message(&problems)));
        }

        let mut ladder = Ladder::default();
        for op in &resolved {
            if let Err(e) = self
                .apply_op(op, &mut tree, &display, &mut notes, &mut ladder)
                .await
            {
                errors.push(e);
                ladder.abandon();
            }
        }
        if !errors.is_empty() {
            return Ok(tool_error(failure_message(&errors)));
        }

        let changes = match tree.changes() {
            Ok(changes) => changes,
            Err(e) => return Ok(tool_error(failure_message(&[e]))),
        };
        if changes.is_empty() {
            let mut output = String::from("No changes: the patch leaves every file unchanged.\n");
            append_notes(&mut output, &notes);
            return Ok(tool_success(output));
        }

        let mut budget = DiffBudget::new(MAX_DIFF_BLOCKS, MAX_DIFF_BYTES);
        let mut output = changeset::render_changes(&changes, &display, &mut budget);
        if let Some(note) = budget.omitted_note() {
            notes.push(note);
        }
        if dry_run {
            notes.insert(0, "Note: dry run; no files were written".to_string());
            append_notes(&mut output, &notes);
            return Ok(tool_success(output));
        }

        let diagnostic_paths: Vec<PathBuf> = changes
            .iter()
            .filter(|change| !matches!(change.kind, ChangeKind::Delete))
            .map(|change| change.path.clone())
            .collect();
        let baseline =
            crate::code_intel::post_edit_diagnostics::baseline(&diagnostic_paths).await;
        let description = format!("apply patch ({} file(s))", changes.len());
        if let Err(e) = changeset::commit_changes(
            CommitRequest {
                ops: &self.ops_applier,
                history: None,
                origin: EditOrigin::PatchTool,
                tool_name: "patch_apply",
                description: &description,
            },
            &changes,
        )
        .await
        {
            return Ok(tool_error(format!("patch_apply failed: {e}")));
        }
        append_notes(&mut output, &notes);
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
