// SPDX-License-Identifier: MIT
// Copyright (c) 2025-2026 SenWeaver
// Licensed under the MIT License.

use std::collections::{HashMap, HashSet};
use std::path::{Component, Path, PathBuf};
use std::sync::Arc;

use super::edit_history::EditHistory;
use super::traits::ToolResult;
use crate::agent::file_edit_emitter::{self, WHOLE_FILE_EMIT_THRESHOLD};
use crate::apply_model::edit_op::sha256_hex;
use crate::apply_model::{EditBatch, EditOp, EditOrigin, HistoryRecord, OpsApplier};
use crate::security::SecurityPolicy;

pub const MAX_EDIT_FILE_BYTES: u64 = 10 * 1024 * 1024;

pub fn tool_error(message: impl Into<String>) -> ToolResult {
    ToolResult {
        success: false,
        output: String::new(),
        error: Some(message.into()),
    }
}

pub fn tool_success(output: impl Into<String>) -> ToolResult {
    ToolResult {
        success: true,
        output: output.into(),
        error: None,
    }
}

pub fn path_arg<'a>(args: &'a serde_json::Value, legacy_keys: &[&str]) -> Option<&'a str> {
    std::iter::once("path")
        .chain(legacy_keys.iter().copied())
        .find_map(|key| {
            args.get(key)
                .and_then(|value| value.as_str())
                .filter(|value| !value.trim().is_empty())
        })
}

fn lexical_normalize(path: &Path) -> PathBuf {
    let mut out = PathBuf::new();
    for component in path.components() {
        match component {
            Component::CurDir => {}
            Component::ParentDir => {
                if matches!(out.components().next_back(), Some(Component::Normal(_))) {
                    out.pop();
                } else if !out.has_root() {
                    out.push("..");
                }
            }
            other => out.push(other.as_os_str()),
        }
    }
    out
}

fn canonicalize_allowing_missing_tail(path: &Path) -> Result<PathBuf, String> {
    let mut existing = path.to_path_buf();
    let mut tail: Vec<std::ffi::OsString> = Vec::new();
    loop {
        match std::fs::canonicalize(&existing) {
            Ok(mut canonical) => {
                for part in tail.iter().rev() {
                    canonical.push(part);
                }
                return Ok(canonical);
            }
            Err(_) => {
                let Some(name) = existing.file_name().map(|n| n.to_os_string()) else {
                    return Err(format!("cannot resolve directory {}", path.display()));
                };
                tail.push(name);
                if !existing.pop() || existing.as_os_str().is_empty() {
                    return Err(format!("cannot resolve directory {}", path.display()));
                }
            }
        }
    }
}

fn windows_name_problem(name: &str) -> Option<String> {
    if !cfg!(windows) {
        return None;
    }
    if name.ends_with('.') || name.ends_with(' ') {
        return Some(format!(
            "'{name}' ends with a dot or a space, which Windows silently strips"
        ));
    }
    if name
        .chars()
        .any(|c| matches!(c, '<' | '>' | ':' | '"' | '|' | '?' | '*') || (c as u32) < 32)
    {
        return Some(format!(
            "'{name}' contains a character that is not allowed in Windows file names"
        ));
    }
    let stem = name
        .split('.')
        .next()
        .unwrap_or(name)
        .trim_end()
        .to_ascii_uppercase();
    let reserved = matches!(stem.as_str(), "CON" | "PRN" | "AUX" | "NUL")
        || (stem.len() == 4
            && (stem.starts_with("COM") || stem.starts_with("LPT"))
            && matches!(stem.as_bytes()[3], b'1'..=b'9'));
    reserved.then(|| format!("'{name}' is a reserved device name on Windows"))
}

pub fn resolve_write_target(security: &SecurityPolicy, raw: &str) -> Result<PathBuf, String> {
    let trimmed = raw.trim();
    if trimmed.is_empty() {
        return Err("path is empty".to_string());
    }
    if !security.is_path_allowed(trimmed) {
        return Err(format!("path not allowed by security policy: {trimmed}"));
    }
    secure_target(security, &security.resolve_tool_path(trimmed))
}

pub fn secure_target(security: &SecurityPolicy, full: &Path) -> Result<PathBuf, String> {
    let normalized = lexical_normalize(full);
    let file_name = match normalized.components().next_back() {
        Some(Component::Normal(name)) => name.to_os_string(),
        _ => return Err(format!("not a file path: {}", full.display())),
    };
    let parent = normalized
        .parent()
        .filter(|p| !p.as_os_str().is_empty())
        .ok_or_else(|| format!("invalid path (no parent directory): {}", full.display()))?;
    let resolved_parent = canonicalize_allowing_missing_tail(parent)?;
    if !security.is_resolved_path_allowed(&resolved_parent) {
        return Err(security.resolved_path_violation_message(&resolved_parent));
    }
    if !crate::security::sandbox_allows_path(&resolved_parent) {
        return Err(format!(
            "sandbox policy denies writes to {}",
            resolved_parent.display()
        ));
    }
    if let Some(problem) = windows_name_problem(&file_name.to_string_lossy()) {
        return Err(format!("invalid file name: {problem}"));
    }
    let mut target = resolved_parent.join(&file_name);
    if security.is_runtime_config_path(&target) {
        return Err(security.runtime_config_violation_message(&target));
    }
    if let Ok(meta) = std::fs::symlink_metadata(&target) {
        if meta.file_type().is_symlink() {
            return Err(format!(
                "refusing to write through symlink: {}",
                target.display()
            ));
        }
        if meta.is_dir() {
            return Err(format!("{} is a directory, not a file", target.display()));
        }
        if let Ok(actual) = std::fs::canonicalize(&target) {
            target = actual;
        }
    }
    Ok(target)
}

pub struct PathDisplay {
    root: PathBuf,
}

impl PathDisplay {
    pub fn new(security: &SecurityPolicy) -> Self {
        let workspace = security.workspace_dir();
        let canonical = std::fs::canonicalize(&workspace).unwrap_or(workspace);
        Self {
            root: crate::util::strip_verbatim_prefix(canonical),
        }
    }

    pub fn root(&self) -> &Path {
        &self.root
    }

    pub fn relative(&self, path: &Path) -> Option<String> {
        let plain = crate::util::strip_verbatim_prefix(path.to_path_buf());
        let rel = relative_to(&plain, &self.root)?;
        let text = rel.to_string_lossy().replace('\\', "/");
        (!text.is_empty()).then_some(text)
    }

    pub fn show(&self, path: &Path) -> String {
        self.relative(path).unwrap_or_else(|| {
            crate::util::strip_verbatim_prefix(path.to_path_buf())
                .to_string_lossy()
                .replace('\\', "/")
        })
    }
}

fn relative_to(path: &Path, root: &Path) -> Option<PathBuf> {
    if root.as_os_str().is_empty() {
        return None;
    }
    if let Ok(rel) = path.strip_prefix(root) {
        return Some(rel.to_path_buf());
    }
    if !cfg!(windows) {
        return None;
    }
    let path_text = path.to_string_lossy().replace('/', "\\");
    let root_text = root.to_string_lossy().replace('/', "\\");
    let root_text = root_text.trim_end_matches('\\');
    let head = path_text.get(..root_text.len())?;
    if !head.eq_ignore_ascii_case(root_text) {
        return None;
    }
    let rest = path_text.get(root_text.len()..)?;
    let rest = rest.strip_prefix('\\')?;
    Some(PathBuf::from(rest))
}

#[derive(Debug, Clone)]
pub struct TextFile {
    pub text: String,
    pub label: &'static str,
    pub sha256: String,
}

impl TextFile {
    pub fn encoding(&self) -> Option<String> {
        (!crate::tools::file::encoding::is_utf8_label(self.label)).then(|| self.label.to_string())
    }
}

fn io_problem(error: &std::io::Error) -> String {
    match error.kind() {
        std::io::ErrorKind::NotFound => "file does not exist".to_string(),
        std::io::ErrorKind::PermissionDenied => "permission denied".to_string(),
        _ => error.to_string(),
    }
}

pub fn read_text_file(path: &Path) -> Result<TextFile, String> {
    let meta = std::fs::metadata(path).map_err(|e| io_problem(&e))?;
    if meta.is_dir() {
        return Err("is a directory, not a file".to_string());
    }
    if meta.len() > MAX_EDIT_FILE_BYTES {
        return Err(format!(
            "file is {:.1} MB; files larger than {} MB cannot be edited",
            meta.len() as f64 / (1024.0 * 1024.0),
            MAX_EDIT_FILE_BYTES / (1024 * 1024)
        ));
    }
    let bytes = std::fs::read(path).map_err(|e| io_problem(&e))?;
    if crate::tools::file::encoding::is_probably_binary(&bytes) {
        return Err("binary file; only text files can be edited".to_string());
    }
    let (text, label) = crate::tools::file::encoding::decode_for_edit(&bytes)
        .map_err(|e| format!("cannot decode file safely: {e}"))?;
    Ok(TextFile {
        text,
        label,
        sha256: sha256_hex(&bytes),
    })
}

pub fn ensure_fresh(path: &Path) -> Result<(), String> {
    if crate::session::is_stale_for_current_session(path) {
        return Err(crate::session::stale_file_error_message(path));
    }
    Ok(())
}

pub fn ensure_read(path: &Path, display: &str) -> Result<(), String> {
    if crate::session::has_read_in_current_session(path) {
        return Ok(());
    }
    Err(format!(
        "{display} has not been read in this session; read it with file_read first so the \
         change is based on its current contents (a compacted/signatures view does not count: \
         use level=default, paging large files with offset/limit)"
    ))
}

#[derive(Debug, Clone)]
pub enum ChangeKind {
    Modify,
    Create,
    Delete,
    Rename { from: PathBuf },
}

#[derive(Debug, Clone)]
pub struct FileChange {
    pub path: PathBuf,
    pub kind: ChangeKind,
    pub before: String,
    pub after: String,
    pub encoding: Option<String>,
    pub original_sha256: Option<String>,
}

impl FileChange {
    pub fn modify(path: PathBuf, original: &TextFile, after: String) -> Self {
        Self {
            path,
            kind: ChangeKind::Modify,
            before: original.text.clone(),
            after,
            encoding: original.encoding(),
            original_sha256: Some(original.sha256.clone()),
        }
    }

    pub fn create(path: PathBuf, after: String) -> Self {
        Self {
            path,
            kind: ChangeKind::Create,
            before: String::new(),
            after,
            encoding: None,
            original_sha256: None,
        }
    }

    fn delete(path: PathBuf, original: Option<&TextFile>) -> Self {
        Self {
            path,
            kind: ChangeKind::Delete,
            before: original.map(|o| o.text.clone()).unwrap_or_default(),
            after: String::new(),
            encoding: None,
            original_sha256: original.map(|o| o.sha256.clone()),
        }
    }

    fn rename(from: PathBuf, to: PathBuf, original: Option<&TextFile>, after: String) -> Self {
        Self {
            path: to,
            kind: ChangeKind::Rename { from },
            before: original.map(|o| o.text.clone()).unwrap_or_default(),
            after,
            encoding: original.and_then(TextFile::encoding),
            original_sha256: original.map(|o| o.sha256.clone()),
        }
    }

    pub fn line_stats(&self) -> (usize, usize) {
        match self.kind {
            ChangeKind::Create => (count_lines(&self.after), 0),
            ChangeKind::Delete => (0, count_lines(&self.before)),
            ChangeKind::Modify | ChangeKind::Rename { .. } => line_changes(&self.before, &self.after),
        }
    }

    pub fn touched_paths(&self) -> Vec<PathBuf> {
        match &self.kind {
            ChangeKind::Rename { from } => vec![from.clone(), self.path.clone()],
            _ => vec![self.path.clone()],
        }
    }
}

fn count_lines(text: &str) -> usize {
    text.lines().count()
}

pub fn line_changes(before: &str, after: &str) -> (usize, usize) {
    let (added, deleted) = file_edit_emitter::count_line_changes(before, after);
    (added.max(0) as usize, deleted.max(0) as usize)
}

#[derive(Debug, Clone)]
enum Original {
    Absent,
    Text(TextFile),
    Opaque(String),
    Directory,
}

#[derive(Debug, Clone)]
enum State {
    Absent,
    Text {
        text: String,
        origin: Option<PathBuf>,
    },
    Opaque {
        origin: PathBuf,
    },
    Directory,
}

pub struct VirtualTree {
    originals: HashMap<PathBuf, Original>,
    states: HashMap<PathBuf, State>,
    order: Vec<PathBuf>,
}

impl VirtualTree {
    pub fn load(paths: &[PathBuf]) -> Self {
        let mut tree = Self {
            originals: HashMap::new(),
            states: HashMap::new(),
            order: Vec::new(),
        };
        for path in paths {
            if tree.originals.contains_key(path) {
                continue;
            }
            let original = match std::fs::metadata(path) {
                Err(e) if e.kind() == std::io::ErrorKind::NotFound => Original::Absent,
                Ok(meta) if meta.is_dir() => Original::Directory,
                _ => match read_text_file(path) {
                    Ok(text) => Original::Text(text),
                    Err(reason) => Original::Opaque(reason),
                },
            };
            let state = match &original {
                Original::Absent => State::Absent,
                Original::Text(text) => State::Text {
                    text: text.text.clone(),
                    origin: Some(path.clone()),
                },
                Original::Opaque(_) => State::Opaque {
                    origin: path.clone(),
                },
                Original::Directory => State::Directory,
            };
            tree.originals.insert(path.clone(), original);
            tree.states.insert(path.clone(), state);
            tree.order.push(path.clone());
        }
        tree
    }

    fn state(&self, path: &Path) -> &State {
        self.states.get(path).unwrap_or(&State::Absent)
    }

    fn opaque_reason(&self, origin: &Path) -> String {
        match self.originals.get(origin) {
            Some(Original::Opaque(reason)) => reason.clone(),
            _ => "content is not editable text".to_string(),
        }
    }

    pub fn exists(&self, path: &Path) -> bool {
        !matches!(self.state(path), State::Absent)
    }

    pub fn originally_exists(&self, path: &Path) -> bool {
        !matches!(self.originals.get(path), None | Some(Original::Absent))
    }

    pub fn text(&self, path: &Path) -> Result<&str, String> {
        match self.state(path) {
            State::Text { text, .. } => Ok(text.as_str()),
            State::Absent => Err("file does not exist".to_string()),
            State::Opaque { origin } => Err(self.opaque_reason(origin)),
            State::Directory => Err("is a directory, not a file".to_string()),
        }
    }

    pub fn set_text(&mut self, path: &Path, new_text: String) -> Result<(), String> {
        let state = self.states.get_mut(path);
        match state {
            Some(State::Text { text, .. }) => {
                *text = new_text;
                Ok(())
            }
            Some(State::Opaque { origin }) => {
                let origin = origin.clone();
                Err(self.opaque_reason(&origin))
            }
            Some(State::Directory) => Err("is a directory, not a file".to_string()),
            Some(State::Absent) | None => Err("file does not exist".to_string()),
        }
    }

    pub fn create(&mut self, path: &Path, text: String) -> Result<(), String> {
        match self.state(path) {
            State::Absent => {}
            State::Directory => return Err("a directory with this name exists".to_string()),
            _ => return Err("file already exists".to_string()),
        }
        self.touch(path);
        self.states
            .insert(path.to_path_buf(), State::Text { text, origin: None });
        Ok(())
    }

    pub fn delete(&mut self, path: &Path) -> Result<(), String> {
        match self.state(path) {
            State::Absent => return Err("file does not exist".to_string()),
            State::Directory => return Err("is a directory; only files can be deleted".to_string()),
            _ => {}
        }
        self.states.insert(path.to_path_buf(), State::Absent);
        Ok(())
    }

    pub fn rename(&mut self, from: &Path, to: &Path) -> Result<(), String> {
        if from == to {
            return Ok(());
        }
        if cfg!(windows)
            && from
                .to_string_lossy()
                .eq_ignore_ascii_case(&to.to_string_lossy())
        {
            return Err(
                "case-only renames are not supported on case-insensitive file systems; \
                 rename through an intermediate name in two separate calls"
                    .to_string(),
            );
        }
        let moved = match self.state(from) {
            State::Absent => return Err("source file does not exist".to_string()),
            State::Directory => return Err("source is a directory; only files can be moved".to_string()),
            other => other.clone(),
        };
        match self.state(to) {
            State::Absent => {}
            State::Directory => return Err("destination is an existing directory".to_string()),
            _ => return Err("destination file already exists".to_string()),
        }
        self.touch(to);
        self.states.insert(to.to_path_buf(), moved);
        self.states.insert(from.to_path_buf(), State::Absent);
        Ok(())
    }

    fn touch(&mut self, path: &Path) {
        if !self.originals.contains_key(path) {
            self.originals.insert(path.to_path_buf(), Original::Absent);
            self.order.push(path.to_path_buf());
        }
    }

    pub fn changes(&self) -> Result<Vec<FileChange>, String> {
        let mut rename_by_source: HashMap<PathBuf, PathBuf> = HashMap::new();
        let mut rename_targets: HashSet<PathBuf> = HashSet::new();
        for path in &self.order {
            let origin = match self.state(path) {
                State::Text {
                    origin: Some(origin),
                    ..
                } => origin,
                State::Opaque { origin } => origin,
                _ => continue,
            };
            if origin == path
                || self.originally_exists(path)
                || !matches!(self.state(origin), State::Absent)
                || !self.originally_exists(origin)
                || rename_by_source.contains_key(origin)
            {
                continue;
            }
            rename_by_source.insert(origin.clone(), path.clone());
            rename_targets.insert(path.clone());
        }

        let mut out = Vec::new();
        for path in &self.order {
            if rename_targets.contains(path) {
                continue;
            }
            if let Some(target) = rename_by_source.get(path) {
                let source_text = match self.originals.get(path) {
                    Some(Original::Text(text)) => Some(text),
                    _ => None,
                };
                let after = match self.state(target) {
                    State::Text { text, .. } => text.clone(),
                    _ => String::new(),
                };
                out.push(FileChange::rename(
                    path.clone(),
                    target.clone(),
                    source_text,
                    after,
                ));
                continue;
            }
            let original = self.originals.get(path).unwrap_or(&Original::Absent);
            match (original, self.state(path)) {
                (Original::Text(orig), State::Text { text, .. }) => {
                    if *text != orig.text {
                        out.push(FileChange::modify(path.clone(), orig, text.clone()));
                    }
                }
                (Original::Text(orig), State::Absent) => {
                    out.push(FileChange::delete(path.clone(), Some(orig)));
                }
                (Original::Opaque(_), State::Absent) => {
                    out.push(FileChange::delete(path.clone(), None));
                }
                (Original::Opaque(_), State::Opaque { origin }) if origin == path => {}
                (Original::Absent, State::Text { text, .. }) => {
                    out.push(FileChange::create(path.clone(), text.clone()));
                }
                (Original::Absent, State::Absent)
                | (Original::Directory, State::Directory) => {}
                (_, State::Opaque { origin }) => {
                    return Err(format!(
                        "{} would receive the content of {} which is not editable text ({}); \
                         move such files in a separate step",
                        path.display(),
                        origin.display(),
                        self.opaque_reason(origin)
                    ));
                }
                (Original::Opaque(reason), State::Text { .. }) => {
                    return Err(format!(
                        "{} cannot be replaced: {reason}",
                        path.display()
                    ));
                }
                (Original::Directory, _) | (_, State::Directory) => {
                    return Err(format!("{} is a directory", path.display()));
                }
            }
        }
        Ok(out)
    }
}

pub struct CommitRequest<'a> {
    pub ops: &'a OpsApplier,
    pub history: Option<&'a Arc<EditHistory>>,
    pub origin: EditOrigin,
    pub tool_name: &'a str,
    pub description: &'a str,
}

pub async fn commit_changes(
    request: CommitRequest<'_>,
    changes: &[FileChange],
) -> Result<String, String> {
    if changes.is_empty() {
        return Err("there are no changes to apply".to_string());
    }
    for change in changes {
        if let Some(label) = change.encoding.as_deref()
            && crate::tools::file::encoding::encode_with_label(label, &change.after).is_none()
        {
            return Err(format!(
                "the new content of {} contains characters that cannot be encoded as {label} \
                 (the file's original encoding); no files were changed",
                change.path.display()
            ));
        }
    }

    let mut batch = EditBatch::new(request.origin).with_atomic(true);
    for change in changes {
        match &change.kind {
            ChangeKind::Modify => batch.push(EditOp::CreateFile {
                path: change.path.clone(),
                contents: change.after.clone(),
                overwrite: true,
                encoding: change.encoding.clone(),
                expected_pre_sha256: change.original_sha256.clone(),
            }),
            ChangeKind::Create => batch.push(EditOp::CreateFile {
                path: change.path.clone(),
                contents: change.after.clone(),
                overwrite: false,
                encoding: None,
                expected_pre_sha256: None,
            }),
            ChangeKind::Delete => batch.push(EditOp::DeleteFile {
                path: change.path.clone(),
                missing_ok: false,
            }),
            ChangeKind::Rename { from } => {
                batch.push(EditOp::RenameFile {
                    from: from.clone(),
                    to: change.path.clone(),
                    overwrite: false,
                });
                if change.after != change.before {
                    batch.push(EditOp::CreateFile {
                        path: change.path.clone(),
                        contents: change.after.clone(),
                        overwrite: true,
                        encoding: change.encoding.clone(),
                        expected_pre_sha256: None,
                    });
                }
            }
        }
    }

    let batch_id = batch.batch_id.clone();
    request
        .ops
        .apply_batch_recorded(
            batch,
            HistoryRecord {
                history: request.history,
                tool_name: request.tool_name,
                description: request.description,
            },
        )
        .await
        .map_err(|e| format!("the edit batch was rolled back and no files were changed: {e}"))?;

    for change in changes {
        emit_change(change, &batch_id).await;
    }
    Ok(batch_id)
}

async fn emit_change(change: &FileChange, batch_id: &str) {
    let id = Some(batch_id.to_string());
    match &change.kind {
        ChangeKind::Create => {
            file_edit_emitter::emit_file_create(&change.path, change.after.as_bytes(), id).await;
        }
        ChangeKind::Delete => {
            file_edit_emitter::emit_file_delete(&change.path, change.before.as_bytes(), id).await;
        }
        ChangeKind::Modify => {
            if change.before.len() > WHOLE_FILE_EMIT_THRESHOLD
                || change.after.len() > WHOLE_FILE_EMIT_THRESHOLD
            {
                file_edit_emitter::emit_file_edit_large(
                    &change.path,
                    change.before.len(),
                    change.after.len(),
                    id,
                )
                .await;
            } else {
                file_edit_emitter::emit_file_edit(
                    &change.path,
                    Some(change.before.as_bytes()),
                    Some(change.after.as_bytes()),
                    id,
                )
                .await;
            }
        }
        ChangeKind::Rename { from } => {
            file_edit_emitter::emit_file_delete(from, change.before.as_bytes(), id.clone()).await;
            file_edit_emitter::emit_file_create(&change.path, change.after.as_bytes(), id).await;
        }
    }
}

pub fn summary_line(change: &FileChange, display: &PathDisplay) -> String {
    let (added, deleted) = change.line_stats();
    match &change.kind {
        ChangeKind::Modify => format!("M {} (+{added} -{deleted})", display.show(&change.path)),
        ChangeKind::Create => format!("A {} (+{added})", display.show(&change.path)),
        ChangeKind::Delete => format!("D {}", display.show(&change.path)),
        ChangeKind::Rename { from } => format!(
            "R {} -> {} (+{added} -{deleted})",
            display.show(from),
            display.show(&change.path)
        ),
    }
}

pub fn edited_line(change: &FileChange, display: &PathDisplay) -> String {
    let (added, deleted) = change.line_stats();
    match &change.kind {
        ChangeKind::Rename { from } => format!(
            "Renamed {} -> {} (+{added} -{deleted})",
            display.show(from),
            display.show(&change.path)
        ),
        ChangeKind::Create => format!("Created {} (+{added})", display.show(&change.path)),
        ChangeKind::Delete => format!("Deleted {}", display.show(&change.path)),
        ChangeKind::Modify => format!(
            "Edited {} (+{added} -{deleted})",
            display.show(&change.path)
        ),
    }
}

fn fence_for(body: &str) -> String {
    let mut longest = 0usize;
    for line in body.lines() {
        let trimmed = line.trim_start_matches(' ');
        if line.len() - trimmed.len() > 3 {
            continue;
        }
        let run = trimmed.chars().take_while(|c| *c == '`').count();
        longest = longest.max(run);
    }
    "`".repeat(longest.max(2) + 1)
}

fn fenced_diff(display: &str, before: &str, after: &str) -> Option<String> {
    let diff = file_edit_emitter::render_minimal_diff(Path::new(display), before, after)?;
    let fence = fence_for(&diff);
    let mut out = String::with_capacity(diff.len() + 2 * fence.len() + 8);
    out.push_str(&fence);
    out.push_str("diff\n");
    out.push_str(&diff);
    if !diff.ends_with('\n') {
        out.push('\n');
    }
    out.push_str(&fence);
    out.push('\n');
    Some(out)
}

pub struct DiffBudget {
    max_blocks: usize,
    max_bytes: usize,
    used_bytes: usize,
    blocks: usize,
    omitted: usize,
}

impl DiffBudget {
    pub fn new(max_blocks: usize, max_bytes: usize) -> Self {
        Self {
            max_blocks,
            max_bytes,
            used_bytes: 0,
            blocks: 0,
            omitted: 0,
        }
    }

    pub fn append(&mut self, out: &mut String, display: &str, before: &str, after: &str) {
        if before == after {
            return;
        }
        if self.blocks >= self.max_blocks || self.used_bytes >= self.max_bytes {
            self.omitted += 1;
            return;
        }
        let Some(block) = fenced_diff(display, before, after) else {
            return;
        };
        if self.blocks > 0 && self.used_bytes + block.len() > self.max_bytes {
            self.omitted += 1;
            return;
        }
        self.used_bytes += block.len();
        self.blocks += 1;
        out.push_str(&block);
    }

    pub fn omitted_note(&self) -> Option<String> {
        (self.omitted > 0).then(|| {
            format!(
                "Note: diffs for {} more file(s) were omitted to keep this output short; \
                 re-read those files to review them",
                self.omitted
            )
        })
    }
}

pub fn render_changes(
    changes: &[FileChange],
    display: &PathDisplay,
    budget: &mut DiffBudget,
) -> String {
    let mut out = String::new();
    for change in changes {
        out.push_str(&summary_line(change, display));
        out.push('\n');
    }
    let mut diffs = String::new();
    for change in changes {
        if matches!(change.kind, ChangeKind::Delete) {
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
        out.push('\n');
        out.push_str(&diffs);
    }
    out
}
