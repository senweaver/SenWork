// SPDX-License-Identifier: MIT
// Copyright (c) 2025-2026 SenWeaver
// Licensed under the MIT License.
use super::edit_history::{EditHistory, RestoreOutcome};
use super::traits::{Tool, ToolResult};
use crate::security::SecurityPolicy;
use async_trait::async_trait;
use serde_json::json;
use std::path::{Path, PathBuf};
use std::sync::Arc;
use std::time::Duration;

const GIT_STEP_TIMEOUT_SECS: u64 = 30;
const MAX_REVISION_LEN: usize = 256;

pub struct RestoreFileTool {
    security: Arc<SecurityPolicy>,
    edit_history: Option<Arc<EditHistory>>,
}

impl RestoreFileTool {
    pub fn new(security: Arc<SecurityPolicy>) -> Self {
        Self {
            security,
            edit_history: None,
        }
    }

    #[must_use]
    pub fn with_edit_history(mut self, history: Arc<EditHistory>) -> Self {
        self.edit_history = Some(history);
        self
    }
}

fn failure(message: impl Into<String>) -> ToolResult {
    ToolResult {
        success: false,
        output: String::new(),
        error: Some(message.into()),
    }
}

fn describe_age(timestamp: u64) -> String {
    let now = std::time::SystemTime::now()
        .duration_since(std::time::UNIX_EPOCH)
        .map(|d| d.as_secs())
        .unwrap_or(timestamp);
    let elapsed = now.saturating_sub(timestamp);
    match elapsed {
        0..=59 => format!("{elapsed}s ago"),
        60..=3_599 => format!("{}m ago", elapsed / 60),
        3_600..=86_399 => format!("{}h ago", elapsed / 3_600),
        _ => format!("{}d ago", elapsed / 86_400),
    }
}

fn validate_revision(revision: &str) -> Result<(), String> {
    if revision.is_empty() || revision.len() > MAX_REVISION_LEN {
        return Err(format!(
            "Invalid git revision: it must be 1-{MAX_REVISION_LEN} characters long."
        ));
    }
    if revision.starts_with('-') {
        return Err(format!(
            "Invalid git revision '{revision}': revisions may not start with '-'."
        ));
    }
    if revision.chars().any(|c| c.is_whitespace() || c.is_control()) {
        return Err(format!(
            "Invalid git revision '{revision}': it may not contain whitespace or control characters."
        ));
    }
    Ok(())
}

struct GitOutput {
    success: bool,
    stdout: String,
    stderr: String,
}

async fn run_git(cwd: &Path, args: &[&str], timeout: Duration) -> Result<GitOutput, String> {
    let mut cmd = crate::util::hidden_async_command("git");
    cmd.args(args)
        .current_dir(cwd)
        .env("GIT_TERMINAL_PROMPT", "0")
        .env("GIT_LITERAL_PATHSPECS", "1")
        .env("GIT_OPTIONAL_LOCKS", "0")
        .stdin(std::process::Stdio::null())
        .kill_on_drop(true);
    match tokio::time::timeout(timeout, cmd.output()).await {
        Err(_) => Err(format!(
            "`git {}` timed out after {}s",
            args.join(" "),
            timeout.as_secs()
        )),
        Ok(Err(e)) => Err(format!("failed to run git ({e}); is git installed and on PATH?")),
        Ok(Ok(out)) => Ok(GitOutput {
            success: out.status.success(),
            stdout: crate::util::decode_subprocess_bytes(&out.stdout),
            stderr: crate::util::decode_subprocess_bytes(&out.stderr),
        }),
    }
}

struct GitStash {
    commit: String,
    message: String,
}

struct GitRestore {
    rel: String,
    stash: Option<GitStash>,
}

fn nearest_existing_dir(full_path: &Path) -> Result<(PathBuf, String), String> {
    let mut anchor = crate::util::strip_verbatim_prefix(full_path.to_path_buf());
    let mut tail: Vec<String> = Vec::new();
    loop {
        let name = anchor
            .file_name()
            .map(|n| n.to_string_lossy().into_owned())
            .ok_or_else(|| format!("{} has no file name", full_path.display()))?;
        tail.push(name);
        if !anchor.pop() {
            return Err(format!(
                "no existing parent directory found for {}",
                full_path.display()
            ));
        }
        if anchor.is_dir() {
            break;
        }
    }
    tail.reverse();
    Ok((anchor, tail.join("/")))
}

async fn restore_from_git(
    full_path: &Path,
    revision: &str,
    timeout: Duration,
) -> Result<GitRestore, String> {
    let (anchor, remainder) = nearest_existing_dir(full_path)?;
    let located = run_git(&anchor, &["rev-parse", "--show-toplevel", "--show-prefix"], timeout).await?;
    if !located.success {
        let stderr = located.stderr.trim();
        return Err(if stderr.contains("not a git repository") {
            "the file is not inside a git repository".to_string()
        } else {
            format!("could not locate the git repository: {stderr}")
        });
    }
    let mut lines = located.stdout.lines();
    let toplevel = PathBuf::from(lines.next().unwrap_or("").trim());
    if toplevel.as_os_str().is_empty() {
        return Err("git did not report a repository root".to_string());
    }
    let prefix = lines.next().unwrap_or("").trim().to_string();
    let rel = format!("{prefix}{remainder}");

    let commit_ref = format!("{revision}^{{commit}}");
    let verified = run_git(
        &toplevel,
        &["rev-parse", "--verify", "--quiet", &commit_ref],
        timeout,
    )
    .await?;
    if !verified.success {
        return Err(format!(
            "unknown git revision '{revision}' (try HEAD, a branch or tag name, or a commit hash)"
        ));
    }

    let object = format!("{revision}:{rel}");
    let exists = run_git(&toplevel, &["cat-file", "-e", &object], timeout).await?;
    if !exists.success {
        return Err(format!(
            "'{rel}' does not exist at git revision {revision}; nothing to restore from git"
        ));
    }

    let status = run_git(
        &toplevel,
        &[
            "status",
            "--porcelain=v1",
            "--untracked-files=all",
            "-z",
            "--",
            &rel,
        ],
        timeout,
    )
    .await?;
    if !status.success {
        return Err(format!(
            "could not check '{rel}' for uncommitted changes, so it was left untouched: {}",
            status.stderr.trim()
        ));
    }

    let mut stash = None;
    if !status.stdout.trim_matches(['\0', '\n', ' ']).is_empty() {
        let message = format!("restore_file: uncommitted changes to {rel} before restoring {revision}");
        let pushed = run_git(
            &toplevel,
            &[
                "stash",
                "push",
                "--include-untracked",
                "--message",
                &message,
                "--",
                &rel,
            ],
            timeout,
        )
        .await
        .map_err(|e| {
            format!(
                "Refusing to restore '{rel}' from git: it has uncommitted changes and `git stash push` could not run ({e}). Commit or stash the changes yourself, or call restore_file without revision to step back through the edit history instead."
            )
        })?;
        if !pushed.success {
            return Err(format!(
                "Refusing to restore '{rel}' from git: it has uncommitted changes and `git stash push` failed ({}). Commit or stash the changes yourself, or call restore_file without revision to step back through the edit history instead.",
                pushed.stderr.trim()
            ));
        }
        if !pushed.stdout.contains("No local changes to save") {
            let head = run_git(
                &toplevel,
                &["rev-parse", "--verify", "--quiet", "refs/stash"],
                timeout,
            )
            .await?;
            stash = Some(GitStash {
                commit: head.stdout.trim().to_string(),
                message,
            });
        }
    }

    let checkout = run_git(&toplevel, &["checkout", revision, "--", &rel], timeout).await?;
    if !checkout.success {
        let saved = stash
            .as_ref()
            .map(|s| {
                format!(
                    " Your uncommitted changes were already stashed as {}; recover them with `git stash apply {}`.",
                    s.commit, s.commit
                )
            })
            .unwrap_or_default();
        return Err(format!(
            "git checkout of '{rel}' from {revision} failed: {}.{saved}",
            checkout.stderr.trim()
        ));
    }

    Ok(GitRestore { rel, stash })
}

async fn read_optional(path: &Path) -> Result<Option<Vec<u8>>, String> {
    match tokio::fs::read(path).await {
        Ok(bytes) => Ok(Some(bytes)),
        Err(e) if e.kind() == std::io::ErrorKind::NotFound => Ok(None),
        Err(e) => Err(format!("failed to read {}: {e}", path.display())),
    }
}

async fn publish_restore(
    path: &Path,
    before: Option<&[u8]>,
    after: Option<&[u8]>,
    edit_batch_id: &str,
) {
    crate::session::record_write_for_current_session(path);
    crate::session::resource_lock::drop_read_baseline_for_current_session(path);
    let changed = vec![path.to_path_buf()];
    crate::code_intel::symbol_graph::incremental::note_files_changed_global(&changed);
    crate::agent::loop_::services::note_code_files_changed(&changed);
    if let (Some(bytes), Some(svc)) = (after, crate::services::try_get_services()) {
        if let Ok(text) = std::str::from_utf8(bytes) {
            if let Err(e) = svc.lsp.notify_file_changed(path, text).await {
                tracing::debug!(
                    path = %path.display(),
                    error = %e,
                    "restore_file: LSP change notification failed"
                );
            }
        }
    }
    crate::agent::file_edit_emitter::emit_file_edit(
        path,
        before,
        after,
        Some(edit_batch_id.to_string()),
    )
    .await;
}

fn history_restore_message(display: &str, outcome: &RestoreOutcome, explicit: bool) -> String {
    let snap = &outcome.snapshot;
    let origin = format!(
        "{}: {}, {}",
        snap.tool_name,
        snap.description,
        describe_age(snap.timestamp)
    );
    let mut message = if explicit {
        format!(
            "Restored {display} to edit-history snapshot #{} ({origin}).",
            outcome.snapshot_index
        )
    } else if outcome.continued {
        format!(
            "Restored {display} one more step back, to edit-history snapshot #{}: the content saved before an earlier change ({origin}).",
            outcome.snapshot_index
        )
    } else {
        format!(
            "Restored {display} to edit-history snapshot #{}: the content saved before its most recent recorded change ({origin}).",
            outcome.snapshot_index
        )
    };
    if outcome.after.is_none() {
        message.push_str(" The file did not exist at that point, so it was deleted.");
    }
    if outcome.superseded_later_changes {
        message.push_str(
            " Note: the file had changed again after that edit was applied, so those later changes were reverted as well.",
        );
    }
    if let Some(stash) = outcome.stash_index {
        message.push_str(&format!(
            " The content from before this restore is kept as snapshot #{stash}; call restore_file with snapshot={stash} to undo this restore."
        ));
    }
    if outcome.older_steps > 0 {
        message.push_str(&format!(
            " Calling restore_file again (without arguments) steps one more edit back; {} older snapshot(s) remain.",
            outcome.older_steps
        ));
    } else {
        message.push_str(" This is the oldest recorded state of this file.");
    }
    message.push_str(" Re-read the file before editing it again.");
    message
}

fn directory_restore_message(display: &str, outcome: &RestoreOutcome) -> String {
    let snap = &outcome.snapshot;
    let mut message = format!(
        "Removed the empty directory {display}: it did not exist before {} created it ({}, {}).",
        snap.tool_name,
        snap.description,
        describe_age(snap.timestamp)
    );
    if outcome.older_steps > 0 {
        message.push_str(&format!(
            " Calling restore_file again (without arguments) steps one more edit back; {} older snapshot(s) of a file at this path remain.",
            outcome.older_steps
        ));
    }
    message
}

#[async_trait]
impl Tool for RestoreFileTool {
    fn name(&self) -> &str {
        "restore_file"
    }

    fn description(&self) -> &str {
        "Undo changes to a file. Without extra arguments it restores the content saved before the \
         file's most recent recorded edit (edit history, works offline); calling it again steps \
         one more edit back each time, and any new change to the file restarts from the newest \
         snapshot. Every restore first saves the current content as a snapshot, so the output \
         names a snapshot=<index> that undoes the restore. snapshot=<index> restores a specific \
         edit-history snapshot. revision=<git rev> restores from git instead; if the file has \
         uncommitted changes they are saved with `git stash push` first (the stash commit is \
         reported) and the restore is refused when stashing fails. Files with no edit history \
         fall back to git HEAD under the same protection. Passing a directory that a tool \
         created (create_directory, copy_path, move_path) removes it again, but only while it \
         is empty. Re-read the file before editing it after a restore."
    }

    fn parameters_schema(&self) -> serde_json::Value {
        json!({
            "type": "object",
            "properties": {
                "path": {
                    "type": "string",
                    "description": "File to restore (or an empty tool-created directory to remove), relative to the workspace root (or absolute inside it)"
                },
                "snapshot": {
                    "type": "integer",
                    "description": "Optional edit-history snapshot index to restore, e.g. the index reported by an earlier restore_file call to undo it"
                },
                "revision": {
                    "type": "string",
                    "description": "Optional git revision to restore from (e.g. HEAD, HEAD~1, a branch, tag or commit). Uncommitted changes are stashed first"
                }
            },
            "required": ["path"]
        })
    }

    fn effect(&self) -> crate::tools::ToolEffect {
        crate::tools::ToolEffect::WritesFiles
    }

    async fn execute(&self, args: serde_json::Value) -> anyhow::Result<ToolResult> {
        if !self.security.can_act() {
            return Ok(failure("Action blocked: autonomy is read-only"));
        }

        let path = args
            .get("path")
            .and_then(|v| v.as_str())
            .map(str::trim)
            .filter(|s| !s.is_empty())
            .ok_or_else(|| anyhow::anyhow!("Missing 'path' parameter"))?;

        let revision = args
            .get("revision")
            .and_then(|v| v.as_str())
            .map(str::trim)
            .filter(|s| !s.is_empty());
        let snapshot = match args.get("snapshot") {
            None | Some(serde_json::Value::Null) => None,
            Some(value) => match value
                .as_u64()
                .or_else(|| value.as_str().and_then(|s| s.trim().parse::<u64>().ok()))
                .and_then(|v| usize::try_from(v).ok())
            {
                Some(index) => Some(index),
                None => {
                    return Ok(failure(
                        "Invalid 'snapshot': pass a non-negative integer snapshot index.",
                    ));
                }
            },
        };
        if revision.is_some() && snapshot.is_some() {
            return Ok(failure(
                "Pass either `snapshot` (edit-history index) or `revision` (git), not both.",
            ));
        }

        if !self.security.is_path_allowed(path) {
            return Ok(failure(format!("Path not allowed by security policy: {path}")));
        }

        let full_path = self.security.resolve_tool_path(path);

        let mut is_directory = false;
        if let Ok(meta) = tokio::fs::symlink_metadata(&full_path).await {
            if meta.file_type().is_symlink() {
                return Ok(failure(format!(
                    "Refusing to restore through symlink: {}",
                    full_path.display()
                )));
            }
            is_directory = meta.is_dir();
        }
        if is_directory && revision.is_some() {
            return Ok(failure(format!(
                "{path} is a directory; a git revision can only be restored for individual files."
            )));
        }
        let canonical = tokio::fs::canonicalize(&full_path)
            .await
            .unwrap_or_else(|_| full_path.clone());
        if !self.security.is_resolved_path_allowed(&canonical) {
            return Ok(failure(
                self.security.resolved_path_violation_message(&canonical),
            ));
        }

        if !self.security.record_action() {
            return Ok(failure("Rate limit exceeded"));
        }

        let workspace = self.security.workspace_dir();
        let display = crate::util::path_relative_to(&canonical, &workspace)
            .or_else(|| crate::util::path_relative_to(&full_path, &workspace))
            .filter(|rel| !rel.as_os_str().is_empty())
            .map(|rel| rel.to_string_lossy().replace('\\', "/"))
            .unwrap_or_else(|| path.replace('\\', "/"));
        let edit_batch_id = format!("restore-{}", uuid::Uuid::new_v4().simple());
        let edit_history = self
            .edit_history
            .as_ref()
            .map(|bound| bound.for_workspace(&workspace));

        let mut history_note = String::new();
        if revision.is_none() {
            match edit_history.as_ref() {
                Some(history) => {
                    let history = Arc::clone(history);
                    let target = full_path.clone();
                    let batch = edit_batch_id.clone();
                    let session = crate::session::current_session_context()
                        .map(|c| c.session_id)
                        .filter(|s| !s.is_empty());
                    let restored = tokio::task::spawn_blocking(move || {
                        history.restore_previous(&target, snapshot, &batch, session)
                    })
                    .await;
                    match restored {
                        Ok(Ok(Some(outcome))) if outcome.removed_directory => {
                            crate::agent::file_edit_emitter::emit_directory_change(
                                &full_path,
                                crate::agent::file_edit_emitter::DirectoryChange::Removed,
                                None,
                            )
                            .await;
                            return Ok(ToolResult {
                                success: true,
                                output: directory_restore_message(&display, &outcome),
                                error: None,
                            });
                        }
                        Ok(Ok(Some(outcome))) => {
                            publish_restore(
                                &full_path,
                                outcome.before.as_deref(),
                                outcome.after.as_deref(),
                                &edit_batch_id,
                            )
                            .await;
                            return Ok(ToolResult {
                                success: true,
                                output: history_restore_message(
                                    &display,
                                    &outcome,
                                    snapshot.is_some(),
                                ),
                                error: None,
                            });
                        }
                        Ok(Ok(None)) => {
                            if is_directory {
                                return Ok(failure(format!(
                                    "{display} is a directory with no edit history. restore_file restores individual files, or removes an empty directory that a tool created; use delete_path to remove other directories."
                                )));
                            }
                            if let Some(index) = snapshot {
                                return Ok(failure(format!(
                                    "{display} has no edit history, so snapshot={index} cannot be restored. Pass revision=<git rev> to restore it from git."
                                )));
                            }
                            history_note = " It had no edit-history snapshots, so git HEAD was used.".to_string();
                        }
                        Ok(Err(e)) => return Ok(failure(format!("{e:#}"))),
                        Err(e) => {
                            return Ok(failure(format!("restore_file task failed: {e}")));
                        }
                    }
                }
                None => {
                    if is_directory {
                        return Ok(failure(format!(
                            "{display} is a directory and edit history is not available in this session; restore_file restores individual files."
                        )));
                    }
                    if snapshot.is_some() {
                        return Ok(failure(
                            "Edit history is not available in this session; pass revision=<git rev> to restore from git instead.",
                        ));
                    }
                }
            }
        }

        let revision = revision.unwrap_or("HEAD");
        if let Err(message) = validate_revision(revision) {
            return Ok(failure(message));
        }

        let before = match read_optional(&full_path).await {
            Ok(before) => before,
            Err(message) => return Ok(failure(message)),
        };
        let pending = edit_history.as_ref().and_then(|history| {
            history
                .prepare_snapshot_from_bytes(
                    &full_path,
                    before.as_deref(),
                    "restore_file",
                    &format!("content before restoring from git {revision}"),
                )
                .map_err(|e| {
                    tracing::warn!(
                        path = %full_path.display(),
                        error = %e,
                        "restore_file: could not snapshot the file before a git restore"
                    );
                    e
                })
                .ok()
                .map(|pending| pending.mark_stash())
        });

        let configured_timeout = crate::services::try_get_services()
            .and_then(|s| s.config().pacing.tool_timeout_secs)
            .unwrap_or(120)
            .max(1);
        let timeout = Duration::from_secs(GIT_STEP_TIMEOUT_SECS.min(configured_timeout));

        let restored = match restore_from_git(&full_path, revision, timeout).await {
            Ok(restored) => restored,
            Err(message) => {
                return Ok(failure(format!(
                    "Cannot restore {display} from git: {message}{history_note}"
                )));
            }
        };

        let after = read_optional(&full_path).await.ok().flatten();
        let mut undo_hint = String::new();
        if let (Some(history), Some(pending)) = (edit_history.as_ref(), pending) {
            let history = Arc::clone(history);
            let batch = edit_batch_id.clone();
            if tokio::task::spawn_blocking(move || history.commit_snapshot(pending, Some(&batch)))
                .await
                .is_ok()
            {
                undo_hint = " The previous content was saved in the edit history; call restore_file again without revision to undo this restore.".to_string();
            }
        }
        publish_restore(&full_path, before.as_deref(), after.as_deref(), &edit_batch_id).await;

        let stash_note = restored
            .stash
            .as_ref()
            .map(|s| {
                format!(
                    " Its uncommitted changes were saved first with `git stash push` (stash commit {}, message \"{}\"); recover them with `git stash apply {}`.",
                    s.commit, s.message, s.commit
                )
            })
            .unwrap_or_default();
        Ok(ToolResult {
            success: true,
            output: format!(
                "Restored {display} from git revision {revision} (repository path {}).{history_note}{stash_note}{undo_hint} Re-read the file before editing it again.",
                restored.rel
            ),
            error: None,
        })
    }
}
