// SPDX-License-Identifier: MIT
// Copyright (c) 2025-2026 SenWeaver
// Licensed under the MIT License.
use super::edit_history::{EditHistory, PendingSnapshot, SnapshotFailure, WORKSPACE_STATE_DIR_NAME};
use super::effect::ToolEffect;
use super::traits::{Tool, ToolResult};
use crate::agent::file_edit_emitter::{self, DirectoryChange, OpaqueContent};
use crate::security::SecurityPolicy;
use async_trait::async_trait;
use serde_json::json;
use std::collections::{HashMap, HashSet};
use std::path::{Component, Path, PathBuf};
use std::sync::Arc;

const MAX_TREE_FILES: usize = 2000;
const MAX_TREE_DIRS: usize = 10_000;
const MAX_PREVIEWED_FILES: usize = 100;
const MAX_EVENT_FILE_BYTES: u64 = 1024 * 1024;
const GLOBAL_STATE_DIR_NAME: &str = ".senwork";

fn failure(message: impl Into<String>) -> ToolResult {
    ToolResult {
        success: false,
        output: String::new(),
        error: Some(message.into()),
    }
}

fn security_precheck(security: &SecurityPolicy) -> Option<ToolResult> {
    if !security.can_act() {
        return Some(failure("Action blocked: autonomy is read-only"));
    }
    if security.is_rate_limited() {
        return Some(failure("Rate limit exceeded"));
    }
    None
}

fn path_check(security: &SecurityPolicy, path: &str) -> Option<ToolResult> {
    if path.trim().is_empty() {
        return Some(failure("Path must not be empty"));
    }
    if !security.is_path_allowed(path) {
        return Some(failure(format!("Path not allowed by security policy: {path}")));
    }
    None
}

async fn canonical_or_normalized(path: &Path) -> PathBuf {
    match tokio::fs::canonicalize(path).await {
        Ok(resolved) => crate::util::normalize_path_for_containment(&resolved),
        Err(_) => crate::util::normalize_path_for_containment(path),
    }
}

fn protected_state_component(path: &Path) -> Option<&'static str> {
    path.components().find_map(|component| match component {
        Component::Normal(name) => [WORKSPACE_STATE_DIR_NAME, GLOBAL_STATE_DIR_NAME]
            .into_iter()
            .find(|protected| name.eq_ignore_ascii_case(protected)),
        _ => None,
    })
}

fn state_dir_reason(path: &Path, name: &str) -> String {
    format!(
        "Refusing to modify {}: it is (inside) {name}, where SenWork keeps its own state \
         (edit history, checkpoints, sessions and configuration). Changing it would break undo \
         and rewind.",
        path.display()
    )
}

async fn protected_target_reason(security: &SecurityPolicy, path: &Path) -> Option<String> {
    let target = canonical_or_normalized(path).await;
    let mut roots = vec![security.workspace_dir()];
    roots.extend(security.allowed_roots.iter().cloned());
    let mut innermost: Option<PathBuf> = None;
    for root in roots {
        if root.as_os_str().is_empty() {
            continue;
        }
        let root_norm = canonical_or_normalized(&root).await;
        if target == root_norm || crate::util::path_is_within(&root_norm, &target) {
            return Some(format!(
                "Refusing to operate on {}: it is a workspace root or contains one. Target a \
                 specific file or subdirectory instead.",
                path.display()
            ));
        }
        if crate::util::path_is_within(&target, &root_norm)
            && innermost
                .as_ref()
                .is_none_or(|best| root_norm.components().count() > best.components().count())
        {
            innermost = Some(root_norm);
        }
    }
    let touches_git = target.components().any(|c| match c {
        Component::Normal(name) => name.eq_ignore_ascii_case(".git"),
        _ => false,
    });
    if touches_git {
        return Some(
            "Refusing to modify the .git directory directly; use git_operations or a shell git \
             command for repository changes."
                .to_string(),
        );
    }
    let scoped: PathBuf = match innermost.as_ref() {
        Some(root) => target
            .components()
            .skip(root.components().count())
            .collect(),
        None => target.clone(),
    };
    if let Some(name) = protected_state_component(&scoped) {
        return Some(state_dir_reason(path, name));
    }
    let resolved = tokio::task::spawn_blocking(crate::config::schema::resolved_sen_dir_sync)
        .await
        .ok();
    if let Some(sen_dir) = resolved.filter(|dir| !dir.as_os_str().is_empty()) {
        let sen_norm = canonical_or_normalized(&sen_dir).await;
        let root_inside_state = innermost
            .as_ref()
            .is_some_and(|root| crate::util::path_is_within(root, &sen_norm));
        if !root_inside_state
            && (crate::util::path_is_within(&target, &sen_norm)
                || crate::util::path_is_within(&sen_norm, &target))
        {
            return Some(state_dir_reason(path, "the SenWork data directory"));
        }
    }
    None
}

async fn verify_resolved_path(
    security: &SecurityPolicy,
    path: &Path,
    label: &str,
) -> Option<ToolResult> {
    if let Ok(meta) = tokio::fs::symlink_metadata(path).await {
        if meta.file_type().is_symlink() {
            return Some(failure(format!(
                "Refusing to operate through symlink: {label}"
            )));
        }
    }
    if let Ok(resolved) = tokio::fs::canonicalize(path).await {
        if !security.is_resolved_path_allowed(&resolved) {
            return Some(failure(format!("Path escapes workspace boundary: {label}")));
        }
    }
    None
}

async fn verify_destination(
    security: &SecurityPolicy,
    dst_path: &Path,
    label: &str,
) -> Option<ToolResult> {
    if dst_path
        .components()
        .any(|c| matches!(c, Component::ParentDir))
    {
        return Some(failure(format!(
            "Destination must not contain '..' segments: {label}"
        )));
    }
    let mut probe = dst_path.parent();
    while let Some(dir) = probe {
        if dir.as_os_str().is_empty() {
            break;
        }
        if tokio::fs::metadata(dir).await.is_ok() {
            return match tokio::fs::canonicalize(dir).await {
                Ok(resolved) if security.is_resolved_path_allowed(&resolved) => None,
                Ok(_) => Some(failure(format!(
                    "Destination escapes workspace boundary: {label}"
                ))),
                Err(e) => Some(failure(format!(
                    "Cannot resolve destination parent for {label}: {e}"
                ))),
            };
        }
        probe = dir.parent();
    }
    None
}

pub(crate) fn collect_files_bounded(root: &Path, limit: usize) -> Vec<PathBuf> {
    let mut out = Vec::new();
    if root.is_file() {
        out.push(root.to_path_buf());
        return out;
    }
    let mut stack = vec![root.to_path_buf()];
    while let Some(dir) = stack.pop() {
        if out.len() >= limit {
            break;
        }
        let Ok(entries) = std::fs::read_dir(&dir) else {
            continue;
        };
        for entry in entries.flatten() {
            let path = entry.path();
            match entry.file_type() {
                Ok(ft) if ft.is_dir() => stack.push(path),
                Ok(ft) if ft.is_file() => {
                    out.push(path);
                    if out.len() >= limit {
                        break;
                    }
                }
                _ => {}
            }
        }
    }
    out
}

#[derive(Default)]
struct TreeListing {
    files: Vec<PathBuf>,
    links: Vec<PathBuf>,
    dirs: Vec<PathBuf>,
    truncated: bool,
}

impl TreeListing {
    fn entry_count(&self) -> usize {
        self.files.len() + self.links.len()
    }
}

fn list_tree(root: &Path) -> Result<TreeListing, String> {
    let mut listing = TreeListing::default();
    let meta = std::fs::symlink_metadata(root)
        .map_err(|e| format!("cannot inspect {}: {e}", root.display()))?;
    if !meta.is_dir() {
        if meta.is_file() {
            listing.files.push(root.to_path_buf());
        } else {
            listing.links.push(root.to_path_buf());
        }
        return Ok(listing);
    }
    let mut stack = vec![root.to_path_buf()];
    while let Some(dir) = stack.pop() {
        let entries = std::fs::read_dir(&dir)
            .map_err(|e| format!("cannot list directory {}: {e}", dir.display()))?;
        listing.dirs.push(dir.clone());
        if listing.dirs.len() > MAX_TREE_DIRS {
            listing.truncated = true;
            return Ok(listing);
        }
        for entry in entries {
            let entry =
                entry.map_err(|e| format!("cannot list directory {}: {e}", dir.display()))?;
            let path = entry.path();
            let file_type = entry
                .file_type()
                .map_err(|e| format!("cannot inspect {}: {e}", path.display()))?;
            if file_type.is_dir() {
                stack.push(path);
            } else if file_type.is_file() {
                listing.files.push(path);
            } else {
                listing.links.push(path);
            }
            if listing.entry_count() > MAX_TREE_FILES {
                listing.truncated = true;
                return Ok(listing);
            }
        }
    }
    Ok(listing)
}

async fn list_tree_async(root: PathBuf) -> Result<TreeListing, String> {
    tokio::task::spawn_blocking(move || list_tree(&root))
        .await
        .map_err(|e| format!("file enumeration failed: {e}"))?
}

fn too_many_files(action: &str, label: &str) -> ToolResult {
    failure(format!(
        "Refusing to {action} '{label}': it contains more than {MAX_TREE_FILES} files (or more \
         than {MAX_TREE_DIRS} directories). Operate on smaller subdirectories, or ask the user to \
         perform this bulk operation."
    ))
}

fn plural(count: usize, one: &str, many: &str) -> String {
    format!("{count} {}", if count == 1 { one } else { many })
}

async fn missing_ancestors(path: Option<&Path>) -> Vec<PathBuf> {
    let mut missing = Vec::new();
    let mut probe = path;
    while let Some(dir) = probe {
        if dir.as_os_str().is_empty() || tokio::fs::symlink_metadata(dir).await.is_ok() {
            break;
        }
        missing.push(dir.to_path_buf());
        probe = dir.parent();
    }
    missing
}

async fn existing_directories(candidates: Vec<PathBuf>) -> Vec<PathBuf> {
    let mut out = Vec::with_capacity(candidates.len());
    for dir in candidates {
        if tokio::fs::symlink_metadata(&dir)
            .await
            .is_ok_and(|meta| meta.is_dir())
        {
            out.push(dir);
        }
    }
    out
}

async fn remove_empty_directories(dirs: &[PathBuf]) {
    for dir in dirs {
        let _ = tokio::fs::remove_dir(dir).await;
    }
}

struct FsCheckpoint {
    history: Arc<EditHistory>,
    batch_id: String,
    tool: &'static str,
    pending: Vec<PendingSnapshot>,
}

impl FsCheckpoint {
    fn new(security: &SecurityPolicy, tool: &'static str) -> Self {
        Self {
            history: EditHistory::shared_for_operating_root(&security.workspace_dir()),
            batch_id: uuid::Uuid::new_v4().to_string(),
            tool,
            pending: Vec::new(),
        }
    }

    async fn snapshot(
        &mut self,
        paths: Vec<PathBuf>,
        description: &str,
    ) -> Result<(), SnapshotFailure> {
        let prepared = self
            .history
            .try_prepare_snapshots_async(paths, self.tool.to_string(), description.to_string())
            .await?;
        self.pending.extend(prepared);
        Ok(())
    }

    async fn record_created_directories(&mut self, dirs: Vec<PathBuf>, description: &str) {
        if dirs.is_empty() {
            return;
        }
        let history = self.history.clone();
        let tool = self.tool;
        let description = description.to_string();
        let session = EditHistory::current_session_scope();
        let prepared = tokio::task::spawn_blocking(move || {
            dirs.iter()
                .filter_map(|dir| {
                    match history.prepare_snapshot_in_session(
                        dir,
                        None,
                        tool,
                        &description,
                        session.clone(),
                    ) {
                        Ok(pending) => Some(pending),
                        Err(e) => {
                            tracing::warn!(
                                target: "tools.fs_ops",
                                path = %dir.display(),
                                error = %e,
                                "failed to record a created directory in the edit history"
                            );
                            None
                        }
                    }
                })
                .collect::<Vec<_>>()
        })
        .await
        .unwrap_or_default();
        self.pending.extend(prepared);
    }

    fn retain_paths(&mut self, keep: &HashSet<PathBuf>) {
        self.pending
            .retain(|snapshot| keep.contains(snapshot.path()));
    }

    fn is_empty(&self) -> bool {
        self.pending.is_empty()
    }

    async fn commit(self) -> String {
        let Self {
            history,
            batch_id,
            pending,
            ..
        } = self;
        history
            .commit_snapshots_async(pending, batch_id.clone())
            .await;
        batch_id
    }
}

enum EventContent {
    Absent,
    Text(Vec<u8>),
    Opaque { len: u64, kind: OpaqueContent },
}

impl EventContent {
    fn len(&self) -> Option<u64> {
        match self {
            Self::Absent => None,
            Self::Text(bytes) => Some(bytes.len() as u64),
            Self::Opaque { len, .. } => Some(*len),
        }
    }

    fn opaque_kind(&self) -> Option<OpaqueContent> {
        match self {
            Self::Opaque { kind, .. } => Some(*kind),
            _ => None,
        }
    }
}

async fn read_event_content(path: &Path) -> EventContent {
    let Ok(meta) = tokio::fs::metadata(path).await else {
        return EventContent::Absent;
    };
    if !meta.is_file() {
        return EventContent::Absent;
    }
    let len = meta.len();
    if len > MAX_EVENT_FILE_BYTES {
        return EventContent::Opaque {
            len,
            kind: OpaqueContent::Oversized,
        };
    }
    match tokio::fs::read(path).await {
        Ok(bytes) if crate::tools::file::encoding::is_probably_binary(&bytes) => {
            EventContent::Opaque {
                len: bytes.len() as u64,
                kind: OpaqueContent::Binary,
            }
        }
        Ok(bytes) => EventContent::Text(bytes),
        Err(_) => EventContent::Opaque {
            len,
            kind: OpaqueContent::Unreadable,
        },
    }
}

async fn stat_event_content(path: &Path) -> EventContent {
    match tokio::fs::metadata(path).await {
        Ok(meta) if meta.is_file() => EventContent::Opaque {
            len: meta.len(),
            kind: OpaqueContent::Unpreviewed,
        },
        _ => EventContent::Absent,
    }
}

async fn event_content_at(index: usize, path: &Path) -> EventContent {
    if index < MAX_PREVIEWED_FILES {
        read_event_content(path).await
    } else {
        stat_event_content(path).await
    }
}

async fn read_events_for(paths: &[PathBuf]) -> Vec<(PathBuf, EventContent)> {
    let mut out = Vec::with_capacity(paths.len());
    for (index, path) in paths.iter().enumerate() {
        out.push((path.clone(), event_content_at(index, path).await));
    }
    out
}

async fn emit_transition(path: &Path, before: &EventContent, after: &EventContent, batch_id: &str) {
    let batch = Some(batch_id.to_string());
    match (before, after) {
        (EventContent::Absent, EventContent::Absent) => {}
        (EventContent::Text(old), EventContent::Text(new)) => {
            file_edit_emitter::emit_file_edit(path, Some(old), Some(new), batch).await;
        }
        (EventContent::Absent, EventContent::Text(new)) => {
            file_edit_emitter::emit_file_edit(path, None, Some(new), batch).await;
        }
        (EventContent::Text(old), EventContent::Absent) => {
            file_edit_emitter::emit_file_edit(path, Some(old), None, batch).await;
        }
        _ => {
            let kind = after
                .opaque_kind()
                .or_else(|| before.opaque_kind())
                .unwrap_or(OpaqueContent::Binary);
            file_edit_emitter::emit_file_edit_opaque(path, before.len(), after.len(), kind, batch)
                .await;
        }
    }
}

fn notify_indexes_paths_changed(paths: &[PathBuf]) {
    crate::agent::loop_::services::note_code_files_changed(paths);
    crate::code_intel::symbol_graph::incremental::note_files_changed_global(paths);
}

fn notify_indexes_paths_removed(paths: &[PathBuf]) {
    crate::agent::loop_::services::note_code_files_changed(paths);
    crate::code_intel::symbol_graph::incremental::note_files_removed_global(paths);
}

fn map_into(src_root: &Path, dst_root: &Path, file: &Path) -> PathBuf {
    match file.strip_prefix(src_root) {
        Ok(rel) if !rel.as_os_str().is_empty() => dst_root.join(rel),
        _ => dst_root.to_path_buf(),
    }
}

#[cfg(windows)]
#[allow(clippy::permissions_set_readonly_false)]
fn clear_readonly(path: &Path) -> bool {
    let Ok(meta) = std::fs::symlink_metadata(path) else {
        return false;
    };
    let mut permissions = meta.permissions();
    if !permissions.readonly() {
        return false;
    }
    permissions.set_readonly(false);
    std::fs::set_permissions(path, permissions).is_ok()
}

#[cfg(not(windows))]
fn clear_readonly(_path: &Path) -> bool {
    false
}

fn remove_file_entry(path: &Path) -> std::io::Result<()> {
    match std::fs::remove_file(path) {
        Ok(()) => Ok(()),
        Err(e) if e.kind() == std::io::ErrorKind::NotFound => Ok(()),
        Err(e) if e.kind() == std::io::ErrorKind::PermissionDenied && clear_readonly(path) => {
            match std::fs::remove_file(path) {
                Ok(()) => Ok(()),
                Err(e) if e.kind() == std::io::ErrorKind::NotFound => Ok(()),
                Err(e) => Err(e),
            }
        }
        Err(e) => Err(e),
    }
}

fn remove_directory_entry(path: &Path) -> std::io::Result<()> {
    match std::fs::remove_dir(path) {
        Ok(()) => Ok(()),
        Err(e) if e.kind() == std::io::ErrorKind::NotFound => Ok(()),
        Err(e) if e.kind() == std::io::ErrorKind::PermissionDenied && clear_readonly(path) => {
            match std::fs::remove_dir(path) {
                Ok(()) => Ok(()),
                Err(e) if e.kind() == std::io::ErrorKind::NotFound => Ok(()),
                Err(e) => Err(e),
            }
        }
        Err(e) => Err(e),
    }
}

fn remove_link_entry(path: &Path) -> std::io::Result<()> {
    #[cfg(windows)]
    {
        use std::os::windows::fs::FileTypeExt;
        if std::fs::symlink_metadata(path).is_ok_and(|meta| meta.file_type().is_symlink_dir()) {
            return remove_directory_entry(path);
        }
    }
    remove_file_entry(path)
}

#[derive(Default)]
struct Removal {
    files: usize,
    links: usize,
    dirs: usize,
    failure: Option<(PathBuf, String)>,
}

fn remove_listing(listing: &TreeListing) -> Removal {
    let mut removal = Removal::default();
    for file in &listing.files {
        if let Err(e) = remove_file_entry(file) {
            removal.failure = Some((file.clone(), e.to_string()));
            return removal;
        }
        removal.files += 1;
    }
    for link in &listing.links {
        if let Err(e) = remove_link_entry(link) {
            removal.failure = Some((link.clone(), e.to_string()));
            return removal;
        }
        removal.links += 1;
    }
    for dir in listing.dirs.iter().rev() {
        if let Err(e) = remove_directory_entry(dir) {
            removal.failure = Some((dir.clone(), e.to_string()));
            return removal;
        }
        removal.dirs += 1;
    }
    removal
}

fn survey_removal(listing: &TreeListing) -> Removal {
    let gone = |path: &PathBuf| std::fs::symlink_metadata(path).is_err();
    Removal {
        files: listing.files.iter().take_while(|p| gone(p)).count(),
        links: listing.links.iter().take_while(|p| gone(p)).count(),
        dirs: listing.dirs.iter().rev().take_while(|p| gone(p)).count(),
        failure: None,
    }
}

#[derive(Default)]
struct CopyProgress {
    copied: usize,
    failure: Option<(PathBuf, String)>,
}

fn copy_entries(dirs: &[PathBuf], files: &[(PathBuf, PathBuf)]) -> CopyProgress {
    let mut progress = CopyProgress::default();
    for dir in dirs {
        if let Err(e) = std::fs::create_dir_all(dir) {
            progress.failure = Some((dir.clone(), format!("cannot create the directory: {e}")));
            return progress;
        }
    }
    for (source, destination) in files {
        if let Some(parent) = destination.parent() {
            if let Err(e) = std::fs::create_dir_all(parent) {
                progress.failure = Some((
                    destination.clone(),
                    format!("cannot create its parent directory: {e}"),
                ));
                return progress;
            }
        }
        if let Err(e) = std::fs::copy(source, destination) {
            progress.failure = Some((destination.clone(), e.to_string()));
            return progress;
        }
        progress.copied += 1;
    }
    progress
}

fn overwrite_flag(args: &serde_json::Value) -> bool {
    args.get("overwrite")
        .and_then(serde_json::Value::as_bool)
        .unwrap_or(false)
}

fn display_plain(path: &Path) -> String {
    crate::util::strip_verbatim_prefix(path.to_path_buf())
        .display()
        .to_string()
}

pub struct CopyPathTool {
    security: Arc<SecurityPolicy>,
}

impl CopyPathTool {
    pub fn new(security: Arc<SecurityPolicy>) -> Self {
        Self { security }
    }
}

#[async_trait]
impl Tool for CopyPathTool {
    fn name(&self) -> &str {
        "copy_path"
    }

    fn description(&self) -> &str {
        "Copy a file or directory to a new location within the workspace. Fails if the \
         destination exists unless overwrite is true (files only); symlinks are skipped. The \
         workspace root, .git and the application's state directories (.sen, .senwork) \
         cannot be a destination. The change is recorded as a checkpoint and can be undone from \
         the review panel."
    }

    fn parameters_schema(&self) -> serde_json::Value {
        json!({
            "type": "object",
            "properties": {
                "source": {
                    "type": "string",
                    "description": "Source path (relative to workspace)"
                },
                "destination": {
                    "type": "string",
                    "description": "Destination path (relative to workspace)"
                },
                "overwrite": {
                    "type": "boolean",
                    "description": "Replace an existing destination file (default false). Existing directories are never merged."
                }
            },
            "required": ["source", "destination"]
        })
    }

    fn effect(&self) -> ToolEffect {
        ToolEffect::WritesFiles
    }

    async fn execute(&self, args: serde_json::Value) -> anyhow::Result<ToolResult> {
        if let Some(r) = security_precheck(&self.security) {
            return Ok(r);
        }

        let src = args
            .get("source")
            .and_then(|v| v.as_str())
            .ok_or_else(|| anyhow::anyhow!("Missing 'source'"))?;
        let dst = args
            .get("destination")
            .and_then(|v| v.as_str())
            .ok_or_else(|| anyhow::anyhow!("Missing 'destination'"))?;
        let overwrite = overwrite_flag(&args);

        if let Some(r) = path_check(&self.security, src) {
            return Ok(r);
        }
        if let Some(r) = path_check(&self.security, dst) {
            return Ok(r);
        }

        let src_path = self.security.resolve_tool_path(src);
        let dst_path = self.security.resolve_tool_path(dst);

        if !src_path.exists() {
            return Ok(failure(format!("Source does not exist: {src}")));
        }
        if let Some(r) = verify_resolved_path(&self.security, &src_path, src).await {
            return Ok(r);
        }
        if let Some(r) = verify_destination(&self.security, &dst_path, dst).await {
            return Ok(r);
        }
        if let Some(reason) = protected_target_reason(&self.security, &dst_path).await {
            return Ok(failure(reason));
        }

        let src_is_dir = src_path.is_dir();
        let dst_exists = tokio::fs::symlink_metadata(&dst_path).await.is_ok();
        if dst_exists {
            if src_is_dir || dst_path.is_dir() {
                return Ok(failure(format!(
                    "Destination already exists: {dst}. Directories are never merged or replaced; \
                     choose a new destination path."
                )));
            }
            if !overwrite {
                return Ok(failure(format!(
                    "Destination already exists: {dst}. Pass overwrite: true to replace it (the \
                     previous content is snapshotted and can be undone)."
                )));
            }
            if let Some(r) = verify_resolved_path(&self.security, &dst_path, dst).await {
                return Ok(r);
            }
        }

        if src_is_dir {
            let src_norm = crate::util::normalize_path_for_containment(&src_path);
            let dst_norm = crate::util::normalize_path_for_containment(&dst_path);
            if dst_norm == src_norm || crate::util::path_is_within(&dst_norm, &src_norm) {
                return Ok(failure(format!(
                    "Refusing to copy directory {src} into itself or a subdirectory ({dst})"
                )));
            }
        }

        let listing = match list_tree_async(src_path.clone()).await {
            Ok(listing) => listing,
            Err(reason) => return Ok(failure(format!("Cannot copy '{src}': {reason}"))),
        };
        if listing.truncated {
            return Ok(too_many_files("copy", src));
        }
        let skipped_links = listing.links.len();
        let pairs: Vec<(PathBuf, PathBuf)> = listing
            .files
            .iter()
            .map(|file| (file.clone(), map_into(&src_path, &dst_path, file)))
            .collect();
        let dest_files: Vec<PathBuf> = pairs.iter().map(|(_, to)| to.clone()).collect();
        let dest_dirs: Vec<PathBuf> = listing
            .dirs
            .iter()
            .map(|dir| map_into(&src_path, &dst_path, dir))
            .collect();

        if !self.security.record_action() {
            return Ok(failure("Rate limit exceeded"));
        }

        let _write_guards =
            match crate::session::acquire_many_file_write_guards(dest_files.clone()).await {
                Ok(guards) => guards,
                Err(e) => return Ok(failure(format!("{e}"))),
            };

        let previous = read_events_for(&dest_files).await;
        let mut checkpoint = FsCheckpoint::new(&self.security, "copy_path");
        if let Err(e) = checkpoint
            .snapshot(dest_files.clone(), "pre-copy snapshot")
            .await
        {
            return Ok(failure(format!(
                "Refusing to copy to '{dst}': {e}. Nothing was copied, because the change could \
                 not be undone."
            )));
        }
        let mut new_dirs: Vec<PathBuf> = dest_dirs.iter().rev().cloned().collect();
        new_dirs.extend(missing_ancestors(dst_path.parent()).await);

        let progress = {
            let dirs = dest_dirs.clone();
            let pairs = pairs.clone();
            tokio::task::spawn_blocking(move || copy_entries(&dirs, &pairs)).await
        };
        let progress = match progress {
            Ok(progress) => progress,
            Err(e) => CopyProgress {
                copied: 0,
                failure: Some((dst_path.clone(), format!("copy task failed: {e}"))),
            },
        };

        let mut created: Vec<PathBuf> = Vec::with_capacity(dest_files.len());
        for (index, file) in dest_files.iter().enumerate() {
            if index < progress.copied || tokio::fs::symlink_metadata(file).await.is_ok() {
                created.push(file.clone());
            }
        }
        if progress.failure.is_some() {
            let keep: HashSet<PathBuf> = created.iter().cloned().collect();
            checkpoint.retain_paths(&keep);
        }
        checkpoint
            .record_created_directories(
                existing_directories(new_dirs).await,
                "directory created by copy",
            )
            .await;
        let recorded = !checkpoint.is_empty();
        let batch_id = checkpoint.commit().await;

        let created_set: HashSet<&PathBuf> = created.iter().collect();
        for (index, (path, before)) in previous.iter().enumerate() {
            if !created_set.contains(path) {
                continue;
            }
            let after = event_content_at(index, path).await;
            emit_transition(path, before, &after, &batch_id).await;
        }
        if created.is_empty() && recorded && dst_path.is_dir() {
            file_edit_emitter::emit_directory_change(
                &dst_path,
                DirectoryChange::Created,
                Some(batch_id.clone()),
            )
            .await;
        }

        for file in &created {
            crate::session::record_write_for_current_session(file);
        }
        if !created.is_empty() {
            notify_indexes_paths_changed(std::slice::from_ref(&dst_path));
        }

        if let Some((failed_path, reason)) = progress.failure {
            let undo = if recorded {
                " What was already copied is recorded in a checkpoint: undo it from the review \
                 panel before retrying."
            } else {
                ""
            };
            return Ok(failure(format!(
                "Copy {src} → {dst} failed after {} of {}: cannot write {}: {reason}.{undo}",
                progress.copied,
                plural(dest_files.len(), "file", "files"),
                display_plain(&failed_path)
            )));
        }

        let mut details: Vec<String> = Vec::new();
        if src_is_dir {
            details.push(plural(progress.copied, "file", "files"));
        } else if dst_exists {
            details.push("overwrote existing file".to_string());
        }
        if skipped_links > 0 {
            details.push(format!(
                "{} skipped",
                plural(skipped_links, "symbolic link", "symbolic links")
            ));
        }
        let detail = if details.is_empty() {
            String::new()
        } else {
            format!(" ({})", details.join("; "))
        };
        Ok(ToolResult {
            success: true,
            output: format!("Copied {src} → {dst}{detail}"),
            error: None,
        })
    }
}

pub struct MovePathTool {
    security: Arc<SecurityPolicy>,
}

impl MovePathTool {
    pub fn new(security: Arc<SecurityPolicy>) -> Self {
        Self { security }
    }
}

#[async_trait]
impl Tool for MovePathTool {
    fn name(&self) -> &str {
        "move_path"
    }

    fn description(&self) -> &str {
        "Move (rename) a file or directory within the workspace. Fails if the destination exists \
         unless overwrite is true (files only). The workspace root, .git and the application's \
         state directories (.sen, .senwork) are protected. Symbolic links inside a moved \
         directory move with it and are never followed. The change is recorded as a checkpoint \
         and can be undone from the review panel (undo moves the files back; symbolic links stay \
         at the destination and empty source directories are not recreated)."
    }

    fn parameters_schema(&self) -> serde_json::Value {
        json!({
            "type": "object",
            "properties": {
                "source": {
                    "type": "string",
                    "description": "Source path (relative to workspace)"
                },
                "destination": {
                    "type": "string",
                    "description": "Destination path (relative to workspace)"
                },
                "overwrite": {
                    "type": "boolean",
                    "description": "Replace an existing destination file (default false). Existing directories are never replaced."
                }
            },
            "required": ["source", "destination"]
        })
    }

    fn effect(&self) -> ToolEffect {
        ToolEffect::WritesFiles
    }

    async fn execute(&self, args: serde_json::Value) -> anyhow::Result<ToolResult> {
        if let Some(r) = security_precheck(&self.security) {
            return Ok(r);
        }

        let src = args
            .get("source")
            .and_then(|v| v.as_str())
            .ok_or_else(|| anyhow::anyhow!("Missing 'source'"))?;
        let dst = args
            .get("destination")
            .and_then(|v| v.as_str())
            .ok_or_else(|| anyhow::anyhow!("Missing 'destination'"))?;
        let overwrite = overwrite_flag(&args);

        if let Some(r) = path_check(&self.security, src) {
            return Ok(r);
        }
        if let Some(r) = path_check(&self.security, dst) {
            return Ok(r);
        }

        let src_path = self.security.resolve_tool_path(src);
        let dst_path = self.security.resolve_tool_path(dst);

        if !src_path.exists() {
            return Ok(failure(format!("Source does not exist: {src}")));
        }
        if let Some(r) = verify_resolved_path(&self.security, &src_path, src).await {
            return Ok(r);
        }
        if let Some(r) = verify_destination(&self.security, &dst_path, dst).await {
            return Ok(r);
        }
        if let Some(reason) = protected_target_reason(&self.security, &src_path).await {
            return Ok(failure(reason));
        }
        if let Some(reason) = protected_target_reason(&self.security, &dst_path).await {
            return Ok(failure(reason));
        }

        let src_is_dir = src_path.is_dir();
        let src_norm = crate::util::normalize_path_for_containment(&src_path);
        let dst_norm = crate::util::normalize_path_for_containment(&dst_path);
        if src_is_dir && crate::util::path_is_within(&dst_norm, &src_norm) && dst_norm != src_norm
        {
            return Ok(failure(format!(
                "Refusing to move directory {src} into its own subdirectory ({dst})"
            )));
        }
        let same_target = dst_norm == src_norm;
        if same_target && src_path.file_name() == dst_path.file_name() {
            return Ok(failure(format!(
                "Source and destination are the same path ({src}); nothing to move."
            )));
        }
        let dst_exists = !same_target && tokio::fs::symlink_metadata(&dst_path).await.is_ok();
        if dst_exists {
            if src_is_dir || dst_path.is_dir() {
                return Ok(failure(format!(
                    "Destination already exists: {dst}. Directories are never merged or replaced; \
                     choose a new destination path."
                )));
            }
            if !overwrite {
                return Ok(failure(format!(
                    "Destination already exists: {dst}. Pass overwrite: true to replace it (the \
                     previous content is snapshotted and can be undone)."
                )));
            }
            if let Some(r) = verify_resolved_path(&self.security, &dst_path, dst).await {
                return Ok(r);
            }
        }

        let listing = match list_tree_async(src_path.clone()).await {
            Ok(listing) => listing,
            Err(reason) => return Ok(failure(format!("Cannot move '{src}': {reason}"))),
        };
        if listing.truncated {
            return Ok(too_many_files("move", src));
        }
        let source_files = listing.files.clone();
        let moved_links = listing.links.len();
        let dest_files: Vec<PathBuf> = source_files
            .iter()
            .map(|file| map_into(&src_path, &dst_path, file))
            .collect();

        if !self.security.record_action() {
            return Ok(failure("Rate limit exceeded"));
        }

        let mut guarded: Vec<PathBuf> = source_files.clone();
        guarded.extend(dest_files.iter().cloned());
        guarded.push(src_path.clone());
        guarded.push(dst_path.clone());
        let _write_guards = match crate::session::acquire_many_file_write_guards(guarded).await {
            Ok(guards) => guards,
            Err(e) => return Ok(failure(format!("{e}"))),
        };

        let moved_contents = read_events_for(&source_files).await;
        let replaced_contents = if dst_exists {
            read_events_for(&dest_files).await
        } else {
            Vec::new()
        };
        let mut checkpoint = FsCheckpoint::new(&self.security, "move_path");
        let mut snapshot_paths = source_files.clone();
        snapshot_paths.extend(dest_files.iter().cloned());
        if let Err(e) = checkpoint
            .snapshot(snapshot_paths, "pre-move snapshot")
            .await
        {
            return Ok(failure(format!(
                "Refusing to move '{src}': {e}. Nothing was moved, because the move could not be \
                 undone."
            )));
        }

        let missing_parents = missing_ancestors(dst_path.parent()).await;
        if let Some(parent) = dst_path.parent() {
            if let Err(e) = tokio::fs::create_dir_all(parent).await {
                remove_empty_directories(&missing_parents).await;
                return Ok(failure(format!(
                    "Move {src} → {dst} failed: cannot create the destination directory {}: {e}. \
                     Nothing was moved.",
                    display_plain(parent)
                )));
            }
        }
        if let Err(e) = tokio::fs::rename(&src_path, &dst_path).await {
            remove_empty_directories(&missing_parents).await;
            return Ok(failure(format!(
                "Move {src} → {dst} failed: {e}. Nothing was moved (moving between different \
                 drives or file systems is not supported; use copy_path followed by delete_path)."
            )));
        }

        let mut new_dirs: Vec<PathBuf> = listing
            .dirs
            .iter()
            .rev()
            .map(|dir| map_into(&src_path, &dst_path, dir))
            .collect();
        new_dirs.extend(missing_parents);
        checkpoint
            .record_created_directories(
                existing_directories(new_dirs).await,
                "directory created by move",
            )
            .await;
        let recorded = !checkpoint.is_empty();
        let batch_id = checkpoint.commit().await;

        let replaced: HashMap<PathBuf, EventContent> = replaced_contents.into_iter().collect();
        let absent = EventContent::Absent;
        for ((src_file, content), dst_file) in moved_contents.iter().zip(dest_files.iter()) {
            emit_transition(src_file, content, &absent, &batch_id).await;
            let before = replaced.get(dst_file).unwrap_or(&absent);
            emit_transition(dst_file, before, content, &batch_id).await;
        }
        if source_files.is_empty() && recorded && dst_path.is_dir() {
            file_edit_emitter::emit_directory_change(
                &dst_path,
                DirectoryChange::Created,
                Some(batch_id.clone()),
            )
            .await;
        }

        for file in &dest_files {
            crate::session::record_write_for_current_session(file);
        }
        notify_indexes_paths_removed(std::slice::from_ref(&src_path));
        notify_indexes_paths_changed(std::slice::from_ref(&dst_path));

        let mut details: Vec<String> = Vec::new();
        if src_is_dir {
            details.push(plural(source_files.len(), "file", "files"));
        } else if dst_exists {
            details.push("replaced existing file".to_string());
        }
        if moved_links > 0 {
            details.push(format!(
                "{} moved as links",
                plural(moved_links, "symbolic link", "symbolic links")
            ));
        }
        let detail = if details.is_empty() {
            String::new()
        } else {
            format!(" ({})", details.join("; "))
        };
        Ok(ToolResult {
            success: true,
            output: format!("Moved {src} → {dst}{detail}"),
            error: None,
        })
    }
}

pub struct DeletePathTool {
    security: Arc<SecurityPolicy>,
}

impl DeletePathTool {
    pub fn new(security: Arc<SecurityPolicy>) -> Self {
        Self { security }
    }
}

#[async_trait]
impl Tool for DeletePathTool {
    fn name(&self) -> &str {
        "delete_path"
    }

    fn description(&self) -> &str {
        "Delete a file or directory within the workspace. Deleting a directory requires \
         recursive: true and is refused for very large trees; the workspace root, .git and the \
         application's state directories (.sen, .senwork) are protected. Deleted files \
         are snapshotted as a checkpoint and can be restored from the review panel; the deletion \
         is refused when a file cannot be snapshotted. Symbolic links inside the directory are \
         removed as links (never followed) and are not restorable."
    }

    fn parameters_schema(&self) -> serde_json::Value {
        json!({
            "type": "object",
            "properties": {
                "path": {
                    "type": "string",
                    "description": "Path to delete (relative to workspace)"
                },
                "recursive": {
                    "type": "boolean",
                    "description": "Required (true) to delete a directory and everything inside it"
                }
            },
            "required": ["path"]
        })
    }

    fn effect(&self) -> ToolEffect {
        ToolEffect::WritesFiles
    }

    async fn execute(&self, args: serde_json::Value) -> anyhow::Result<ToolResult> {
        if let Some(r) = security_precheck(&self.security) {
            return Ok(r);
        }

        let path = args
            .get("path")
            .and_then(|v| v.as_str())
            .ok_or_else(|| anyhow::anyhow!("Missing 'path'"))?;
        let recursive = args
            .get("recursive")
            .and_then(serde_json::Value::as_bool)
            .unwrap_or(false);

        if let Some(r) = path_check(&self.security, path) {
            return Ok(r);
        }

        let full = self.security.resolve_tool_path(path);

        let Ok(top_meta) = tokio::fs::symlink_metadata(&full).await else {
            return Ok(failure(format!("Path does not exist: {path}")));
        };

        if let Some(r) = verify_resolved_path(&self.security, &full, path).await {
            return Ok(r);
        }
        if let Some(reason) = protected_target_reason(&self.security, &full).await {
            return Ok(failure(reason));
        }

        let is_dir = top_meta.is_dir();
        if is_dir && !recursive {
            return Ok(failure(format!(
                "'{path}' is a directory. Pass recursive: true to delete it and everything inside \
                 it, or delete specific files instead."
            )));
        }

        let listing = match list_tree_async(full.clone()).await {
            Ok(listing) => listing,
            Err(reason) => {
                return Ok(failure(format!(
                    "Cannot delete '{path}': {reason}. Nothing was deleted."
                )));
            }
        };
        if listing.truncated {
            return Ok(too_many_files("delete", path));
        }

        if !self.security.record_action() {
            return Ok(failure("Rate limit exceeded"));
        }

        let mut guarded = listing.files.clone();
        guarded.push(full.clone());
        let _write_guards = match crate::session::acquire_many_file_write_guards(guarded).await {
            Ok(guards) => guards,
            Err(e) => return Ok(failure(format!("{e}"))),
        };

        let removed_contents = read_events_for(&listing.files).await;
        let mut checkpoint = FsCheckpoint::new(&self.security, "delete_path");
        if let Err(e) = checkpoint
            .snapshot(listing.files.clone(), "pre-delete snapshot")
            .await
        {
            return Ok(failure(format!(
                "Refusing to delete '{path}': {e}. Nothing was deleted, because the deletion \
                 could not be undone."
            )));
        }

        let listing = Arc::new(listing);
        let removal = {
            let listing = Arc::clone(&listing);
            tokio::task::spawn_blocking(move || remove_listing(&listing)).await
        };
        let removal = match removal {
            Ok(removal) => removal,
            Err(e) => {
                let listing = Arc::clone(&listing);
                let mut surveyed = tokio::task::spawn_blocking(move || survey_removal(&listing))
                    .await
                    .unwrap_or_default();
                surveyed.failure = Some((full.clone(), format!("delete task failed: {e}")));
                surveyed
            }
        };

        if removal.failure.is_some() {
            let mut keep: HashSet<PathBuf> =
                listing.files[..removal.files].iter().cloned().collect();
            for file in &listing.files[removal.files..] {
                if tokio::fs::symlink_metadata(file).await.is_err() {
                    keep.insert(file.clone());
                }
            }
            checkpoint.retain_paths(&keep);
        }
        let batch_id = checkpoint.commit().await;
        let absent = EventContent::Absent;
        for (file, content) in removed_contents.iter().take(removal.files) {
            emit_transition(file, content, &absent, &batch_id).await;
        }
        if is_dir && removal.files == 0 && removal.failure.is_none() {
            file_edit_emitter::emit_directory_change(&full, DirectoryChange::Removed, None).await;
        }

        if removal.failure.is_none() {
            notify_indexes_paths_removed(std::slice::from_ref(&full));
        } else if removal.files > 0 {
            notify_indexes_paths_removed(&listing.files[..removal.files]);
        }

        let total_entries = listing.entry_count();
        let removed_entries = removal.files + removal.links;
        if let Some((failed_path, reason)) = removal.failure {
            let restorable = if removal.files > 0 {
                format!(
                    " The {} already deleted {} recorded in a checkpoint and can be restored from \
                     the review panel.",
                    plural(removal.files, "file", "files"),
                    if removal.files == 1 { "is" } else { "are" }
                )
            } else {
                String::new()
            };
            return Ok(failure(format!(
                "Delete '{path}' failed after removing {removed_entries} of {} ({} and {}): \
                 cannot remove {}: {reason}. The rest was left in place.{restorable}",
                plural(total_entries, "entry", "entries"),
                plural(removal.files, "file", "files"),
                plural(removal.links, "symbolic link", "symbolic links"),
                display_plain(&failed_path)
            )));
        }

        let mut details: Vec<String> = Vec::new();
        if is_dir {
            details.push(plural(removal.files, "file", "files"));
            if removal.links > 0 {
                details.push(format!(
                    "{} removed without following {}, not restorable",
                    plural(removal.links, "symbolic link", "symbolic links"),
                    if removal.links == 1 { "it" } else { "them" }
                ));
            }
            if removal.files > 0 {
                details.push("files restorable from the review panel".to_string());
            }
        } else if removal.files > 0 {
            details.push("restorable from the review panel".to_string());
        } else {
            details.push("special file, not restorable".to_string());
        }
        let detail = if details.is_empty() {
            String::new()
        } else {
            format!(" ({})", details.join("; "))
        };
        Ok(ToolResult {
            success: true,
            output: format!("Deleted {path}{detail}"),
            error: None,
        })
    }
}

pub struct CreateDirectoryTool {
    security: Arc<SecurityPolicy>,
}

impl CreateDirectoryTool {
    pub fn new(security: Arc<SecurityPolicy>) -> Self {
        Self { security }
    }
}

#[async_trait]
impl Tool for CreateDirectoryTool {
    fn name(&self) -> &str {
        "create_directory"
    }

    fn description(&self) -> &str {
        "Create a directory (including any missing parent directories) within the workspace. The \
         creation is recorded as a checkpoint: it can be undone from the review panel or with \
         restore_file while the directory is still empty."
    }

    fn parameters_schema(&self) -> serde_json::Value {
        json!({
            "type": "object",
            "properties": {
                "path": {
                    "type": "string",
                    "description": "Directory path to create (relative to workspace)"
                }
            },
            "required": ["path"]
        })
    }

    fn effect(&self) -> ToolEffect {
        ToolEffect::WritesFiles
    }

    async fn execute(&self, args: serde_json::Value) -> anyhow::Result<ToolResult> {
        if let Some(r) = security_precheck(&self.security) {
            return Ok(r);
        }

        let path = args
            .get("path")
            .and_then(|v| v.as_str())
            .ok_or_else(|| anyhow::anyhow!("Missing 'path'"))?;

        if let Some(r) = path_check(&self.security, path) {
            return Ok(r);
        }

        let full = self.security.resolve_tool_path(path);

        if let Ok(meta) = tokio::fs::metadata(&full).await {
            if meta.is_dir() {
                return Ok(ToolResult {
                    success: true,
                    output: format!("Directory already exists: {path}"),
                    error: None,
                });
            }
            return Ok(failure(format!(
                "A file already exists at {path}; cannot create a directory there"
            )));
        }
        if let Some(r) = verify_destination(&self.security, &full, path).await {
            return Ok(r);
        }
        if let Some(reason) = protected_target_reason(&self.security, &full).await {
            return Ok(failure(reason));
        }

        if !self.security.record_action() {
            return Ok(failure("Rate limit exceeded"));
        }

        let missing = missing_ancestors(Some(&full)).await;
        if let Err(e) = tokio::fs::create_dir_all(&full).await {
            remove_empty_directories(&missing).await;
            return Ok(failure(format!("Failed to create directory {path}: {e}")));
        }

        if let Ok(resolved) = tokio::fs::canonicalize(&full).await {
            if !self.security.is_resolved_path_allowed(&resolved) {
                remove_empty_directories(&missing).await;
                return Ok(failure(format!(
                    "Path escapes workspace boundary: {path}"
                )));
            }
        }

        let mut checkpoint = FsCheckpoint::new(&self.security, "create_directory");
        checkpoint
            .record_created_directories(existing_directories(missing).await, "directory created")
            .await;
        let undoable = !checkpoint.is_empty();
        let batch_id = checkpoint.commit().await;
        if undoable {
            file_edit_emitter::emit_directory_change(
                &full,
                DirectoryChange::Created,
                Some(batch_id),
            )
            .await;
        }

        Ok(ToolResult {
            success: true,
            output: format!("Created directory {path}"),
            error: None,
        })
    }
}
