// SPDX-License-Identifier: MIT
// Copyright (c) 2025-2026 SenWeaver
// Licensed under the MIT License.

use parking_lot::{Mutex, RwLock, RwLockWriteGuard};
use serde::{Deserialize, Serialize};
use sha2::{Digest, Sha256};
use std::collections::HashMap;
use std::path::{Path, PathBuf};
use std::sync::Arc;
use std::time::SystemTime;

pub const WORKSPACE_STATE_DIR_NAME: &str = ".senwork";

const MAX_SNAPSHOTS_PER_FILE: usize = 100;
const MAX_TIMELINE_EVENTS: usize = 4096;
const HISTORY_DIR_NAME: &str = "edit_history";
const INDEX_FILE: &str = "index.json";
const RESTORE_TOOL_NAME: &str = "restore_file";

const SESSION_KEY_SEP: char = '\u{1f}';

fn scoped_session_key(session: &str, rel: &str) -> String {
    format!("{session}{SESSION_KEY_SEP}{rel}")
}

fn rel_from_scoped(key: &str) -> Option<&str> {
    key.split_once(SESSION_KEY_SEP).map(|(_, rel)| rel)
}

fn scoped_matches_bucket(key: &str, bucket: &str) -> bool {
    key.split_once(SESSION_KEY_SEP)
        .map(|(session, _)| session == bucket)
        .unwrap_or(false)
}

fn unix_now_secs() -> u64 {
    SystemTime::now()
        .duration_since(SystemTime::UNIX_EPOCH)
        .unwrap_or_default()
        .as_secs()
}

fn current_session_id() -> Option<String> {
    crate::session::current_session_context()
        .map(|c| c.session_id)
        .filter(|s| !s.is_empty())
}

fn session_workspace_dir() -> Option<PathBuf> {
    crate::session::current_session_context()
        .map(|c| PathBuf::from(c.workspace_dir))
        .filter(|dir| !dir.as_os_str().is_empty())
}

fn read_optional(path: &Path) -> anyhow::Result<Option<Vec<u8>>> {
    match std::fs::read(path) {
        Ok(bytes) => Ok(Some(bytes)),
        Err(e) if e.kind() == std::io::ErrorKind::NotFound => Ok(None),
        Err(e) => Err(anyhow::anyhow!("failed to read {}: {e}", path.display())),
    }
}

fn is_directory(path: &Path) -> bool {
    std::fs::symlink_metadata(path).is_ok_and(|meta| meta.is_dir())
}

fn rel_depth(rel: &str) -> usize {
    rel.split('/').filter(|part| !part.is_empty()).count()
}

enum AbsentRestore {
    Removed,
    DirectoryNotEmpty,
}

fn restore_absent(abs_path: &Path) -> std::io::Result<AbsentRestore> {
    let meta = match std::fs::symlink_metadata(abs_path) {
        Ok(meta) => meta,
        Err(e) if e.kind() == std::io::ErrorKind::NotFound => return Ok(AbsentRestore::Removed),
        Err(e) => return Err(e),
    };
    if meta.is_dir() {
        if std::fs::read_dir(abs_path)?.next().is_some() {
            return Ok(AbsentRestore::DirectoryNotEmpty);
        }
        return match std::fs::remove_dir(abs_path) {
            Ok(()) => Ok(AbsentRestore::Removed),
            Err(e) if e.kind() == std::io::ErrorKind::NotFound => Ok(AbsentRestore::Removed),
            Err(e) => {
                if std::fs::read_dir(abs_path).is_ok_and(|mut entries| entries.next().is_some()) {
                    Ok(AbsentRestore::DirectoryNotEmpty)
                } else {
                    Err(e)
                }
            }
        };
    }
    match std::fs::remove_file(abs_path) {
        Ok(()) => Ok(AbsentRestore::Removed),
        Err(e) if e.kind() == std::io::ErrorKind::NotFound => Ok(AbsentRestore::Removed),
        Err(e) => Err(e),
    }
}

static SHARED_HISTORIES: once_cell::sync::Lazy<
    parking_lot::Mutex<HashMap<PathBuf, Arc<EditHistory>>>,
> = once_cell::sync::Lazy::new(|| parking_lot::Mutex::new(HashMap::new()));

fn acquire_write_guard_blocking(path: &Path) -> Option<crate::session::ResourceGuard> {
    let handle = tokio::runtime::Handle::try_current().ok()?;
    if handle.runtime_flavor() == tokio::runtime::RuntimeFlavor::CurrentThread {
        return None;
    }
    let result = tokio::task::block_in_place(|| {
        handle.block_on(crate::session::acquire_file_write_guard(path))
    });
    match result {
        Ok(guard) => guard,
        Err(e) => {
            tracing::warn!(
                path = %path.display(),
                error = %e,
                "edit_history: failed to acquire file write lock; proceeding without it"
            );
            None
        }
    }
}

#[derive(Debug, Clone, Serialize, Deserialize)]
pub struct FileSnapshot {
    pub sha256: String,
    pub timestamp: u64,
    pub tool_name: String,
    pub description: String,
    pub byte_size: usize,

    #[serde(default)]
    pub absent: bool,

    #[serde(default)]
    pub session_id: Option<String>,

    #[serde(default)]
    pub stash: bool,
}

impl FileSnapshot {
    fn content_id(&self) -> Option<&str> {
        if self.absent {
            None
        } else {
            Some(self.sha256.as_str())
        }
    }
}

#[derive(Debug, Clone, Serialize, Deserialize)]
pub struct EditEvent {
    pub path: String,
    pub snapshot_index: usize,
    pub timestamp: u64,
    pub tool_name: String,
    pub description: String,

    #[serde(default)]
    pub edit_batch_id: Option<String>,

    #[serde(default)]
    pub post_sha256: Option<String>,
}

#[derive(Debug, Clone, Default)]
pub struct RevertOutcome {
    pub reverted: Vec<String>,
    pub skipped_stale: Vec<String>,
}

#[derive(Debug, Clone)]
pub struct SessionEditedFile {
    pub rel_path: String,
    pub first_snapshot_index: usize,
    pub pre_image: FileSnapshot,
    pub batch_ids: Vec<String>,
}

#[derive(Debug, Clone)]
pub struct PendingSnapshot {
    path: PathBuf,
    key: String,
    snapshot: FileSnapshot,
    session: Option<String>,
}

impl PendingSnapshot {
    #[must_use]
    pub fn mark_stash(mut self) -> Self {
        self.snapshot.stash = true;
        self
    }

    #[must_use]
    pub fn path(&self) -> &Path {
        &self.path
    }
}

#[derive(Debug, Clone)]
pub struct SnapshotFailure {
    pub path: PathBuf,
    pub reason: String,
}

impl std::fmt::Display for SnapshotFailure {
    fn fmt(&self, f: &mut std::fmt::Formatter<'_>) -> std::fmt::Result {
        write!(
            f,
            "could not snapshot {}: {}",
            crate::util::strip_verbatim_prefix(self.path.clone()).display(),
            self.reason
        )
    }
}

impl std::error::Error for SnapshotFailure {}

#[derive(Debug, Clone)]
pub struct RestoreOutcome {
    pub snapshot_index: usize,
    pub snapshot: FileSnapshot,
    pub continued: bool,
    pub stash_index: Option<usize>,
    pub older_steps: usize,
    pub superseded_later_changes: bool,
    pub removed_directory: bool,
    pub before: Option<Vec<u8>>,
    pub after: Option<Vec<u8>>,
}

#[derive(Debug, Clone, Serialize, Deserialize)]
struct UndoCursor {
    position: usize,
    #[serde(default)]
    restored: Option<String>,
}

#[derive(Debug, Clone, Default, Serialize, Deserialize)]
struct HistoryIndex {
    files: HashMap<String, Vec<FileSnapshot>>,

    #[serde(default)]
    timeline: Vec<EditEvent>,

    #[serde(default)]
    undo_cursors: HashMap<String, UndoCursor>,
}

#[derive(Serialize)]
struct HistoryIndexView<'a> {
    files: &'a HashMap<String, Vec<FileSnapshot>>,
    timeline: &'a [EditEvent],
    undo_cursors: &'a HashMap<String, UndoCursor>,
}

struct CommitOutcome {
    index: usize,
    evicted: usize,
}

pub struct EditHistory {
    storage_dir: PathBuf,
    workspace_dir: PathBuf,
    state: RwLock<EditHistoryState>,
    persist_lock: Mutex<()>,
}

#[derive(Debug, Default)]
#[allow(dead_code)]
struct EditHistoryState {
    index: HistoryIndex,
    timeline: Vec<EditEvent>,
    session_id: String,
    loaded: bool,

    session_first_index: HashMap<String, usize>,

    dirty: bool,
}

impl EditHistory {
    pub fn shared_for_workspace(workspace_dir: &Path) -> Arc<Self> {
        Self::shared_for_key(crate::util::normalize_path_for_containment(workspace_dir))
    }

    fn shared_for_key(key: PathBuf) -> Arc<Self> {
        let mut map = SHARED_HISTORIES.lock();
        if let Some(history) = map.get(&key) {
            return Arc::clone(history);
        }
        let history = Self::new(key.clone());
        map.insert(key, Arc::clone(&history));
        history
    }

    pub fn shared_for_operating_root(operating_root: &Path) -> Arc<Self> {
        if !operating_root.as_os_str().is_empty() {
            return Self::shared_for_workspace(operating_root);
        }
        if let Some(dir) = session_workspace_dir() {
            return Self::shared_for_workspace(&dir);
        }
        let cwd = std::env::current_dir().unwrap_or_else(|_| PathBuf::from("."));
        Self::shared_for_workspace(&cwd)
    }

    #[must_use]
    pub fn for_workspace(self: &Arc<Self>, operating_root: &Path) -> Arc<Self> {
        let root = if operating_root.as_os_str().is_empty() {
            match session_workspace_dir() {
                Some(dir) => dir,
                None => return Arc::clone(self),
            }
        } else {
            operating_root.to_path_buf()
        };
        if crate::util::strip_verbatim_prefix(root.clone()) == self.workspace_dir {
            return Arc::clone(self);
        }
        let key = crate::util::normalize_path_for_containment(&root);
        if key == self.workspace_dir {
            return Arc::clone(self);
        }
        Self::shared_for_key(key)
    }

    #[must_use]
    pub fn workspace_dir(&self) -> &Path {
        &self.workspace_dir
    }

    #[must_use]
    pub fn current_session_scope() -> Option<String> {
        current_session_id()
    }

    pub fn new(workspace_dir: PathBuf) -> Arc<Self> {
        let storage_dir = workspace_dir
            .join(WORKSPACE_STATE_DIR_NAME)
            .join(HISTORY_DIR_NAME);
        let session_id = format!(
            "session-{}",
            SystemTime::now()
                .duration_since(SystemTime::UNIX_EPOCH)
                .unwrap_or_default()
                .as_millis()
        );
        Arc::new(Self {
            storage_dir,
            workspace_dir,
            state: RwLock::new(EditHistoryState {
                session_id,
                ..Default::default()
            }),
            persist_lock: Mutex::new(()),
        })
    }

    fn ensure_loaded(&self) {
        let mut state = self.state.write();
        if state.loaded {
            return;
        }
        let _ = std::fs::create_dir_all(&self.storage_dir);
        let index_path = self.storage_dir.join(INDEX_FILE);
        if let Ok(data) = std::fs::read_to_string(&index_path) {
            if let Ok(mut idx) = serde_json::from_str::<HistoryIndex>(&data) {
                state.timeline = std::mem::take(&mut idx.timeline);
                state.index = idx;
            }
        }
        state.loaded = true;
    }

    fn persist_index(&self) {
        self.state.write().dirty = true;
        let _io = self.persist_lock.lock();
        let serialized = {
            let mut state = self.state.write();
            if !state.dirty {
                return;
            }
            state.dirty = false;
            let state = RwLockWriteGuard::downgrade(state);
            let start = state.timeline.len().saturating_sub(MAX_TIMELINE_EVENTS);
            serde_json::to_string(&HistoryIndexView {
                files: &state.index.files,
                timeline: &state.timeline[start..],
                undo_cursors: &state.index.undo_cursors,
            })
        };
        let index_path = self.storage_dir.join(INDEX_FILE);
        let outcome = serialized.map_err(|e| e.to_string()).and_then(|json| {
            std::fs::create_dir_all(&self.storage_dir)
                .and_then(|()| crate::util::atomic_write(&index_path, json.as_bytes()))
                .map_err(|e| e.to_string())
        });
        if let Err(e) = outcome {
            self.state.write().dirty = true;
            tracing::warn!(
                path = %index_path.display(),
                error = %e,
                "failed to persist edit-history index"
            );
        }
    }

    fn sha256(content: &[u8]) -> String {
        let mut hasher = Sha256::new();
        hasher.update(content);
        format!("{:x}", hasher.finalize())
    }

    fn relative_key(&self, path: &Path) -> String {
        crate::util::path_relative_to(path, &self.workspace_dir)
            .unwrap_or_else(|| path.to_path_buf())
            .to_string_lossy()
            .replace('\\', "/")
    }

    fn absolute(&self, path: &Path) -> PathBuf {
        if path.is_absolute() {
            path.to_path_buf()
        } else {
            self.workspace_dir.join(path)
        }
    }

    fn prepare_with(
        &self,
        path: &Path,
        pre_image: Option<&[u8]>,
        tool_name: &str,
        description: &str,
        session: Option<String>,
    ) -> anyhow::Result<PendingSnapshot> {
        self.ensure_loaded();
        let abs = self.absolute(path);
        let snapshot = match pre_image {
            Some(content) => {
                let hash = Self::sha256(content);
                let content_path = self.storage_dir.join(&hash);
                if !content_path.exists() {
                    std::fs::create_dir_all(&self.storage_dir)?;
                    crate::util::atomic_write(&content_path, content)?;
                }
                FileSnapshot {
                    sha256: hash,
                    timestamp: unix_now_secs(),
                    tool_name: tool_name.to_string(),
                    description: description.to_string(),
                    byte_size: content.len(),
                    absent: false,
                    session_id: session.clone(),
                    stash: false,
                }
            }
            None => FileSnapshot {
                sha256: String::new(),
                timestamp: unix_now_secs(),
                tool_name: tool_name.to_string(),
                description: description.to_string(),
                byte_size: 0,
                absent: true,
                session_id: session.clone(),
                stash: false,
            },
        };
        Ok(PendingSnapshot {
            key: self.relative_key(&abs),
            path: abs,
            snapshot,
            session,
        })
    }

    fn prepare_from_disk(
        &self,
        path: &Path,
        tool_name: &str,
        description: &str,
        session: Option<String>,
    ) -> anyhow::Result<PendingSnapshot> {
        let abs = self.absolute(path);
        let current = read_optional(&abs)?;
        self.prepare_with(&abs, current.as_deref(), tool_name, description, session)
    }

    pub fn prepare_snapshot(
        &self,
        path: &Path,
        tool_name: &str,
        description: &str,
    ) -> anyhow::Result<PendingSnapshot> {
        self.prepare_from_disk(path, tool_name, description, current_session_id())
    }

    pub fn prepare_snapshot_from_bytes(
        &self,
        path: &Path,
        pre_image: Option<&[u8]>,
        tool_name: &str,
        description: &str,
    ) -> anyhow::Result<PendingSnapshot> {
        self.prepare_with(path, pre_image, tool_name, description, current_session_id())
    }

    pub fn prepare_snapshot_in_session(
        &self,
        path: &Path,
        pre_image: Option<&[u8]>,
        tool_name: &str,
        description: &str,
        session: Option<String>,
    ) -> anyhow::Result<PendingSnapshot> {
        self.prepare_with(path, pre_image, tool_name, description, session)
    }

    pub fn commit_snapshot(&self, pending: PendingSnapshot, edit_batch_id: Option<&str>) {
        let post_sha256 = edit_batch_id.and_then(|_| {
            read_optional(&pending.path)
                .ok()
                .flatten()
                .map(|content| Self::sha256(&content))
        });
        let reset_cursor = !pending.snapshot.stash;
        self.commit_and_persist(pending, edit_batch_id, post_sha256, reset_cursor);
    }

    fn commit_and_persist(
        &self,
        pending: PendingSnapshot,
        edit_batch_id: Option<&str>,
        post_sha256: Option<String>,
        reset_cursor: bool,
    ) -> CommitOutcome {
        self.ensure_loaded();
        let outcome = {
            let mut state = self.state.write();
            Self::commit_locked(&mut state, pending, edit_batch_id, post_sha256, reset_cursor)
        };
        self.persist_index();
        outcome
    }

    fn trim_timeline(state: &mut EditHistoryState) {
        let overflow = state.timeline.len().saturating_sub(MAX_TIMELINE_EVENTS * 2);
        if overflow > 0 {
            state.timeline.drain(0..overflow);
        }
    }

    fn commit_locked(
        state: &mut EditHistoryState,
        pending: PendingSnapshot,
        edit_batch_id: Option<&str>,
        post_sha256: Option<String>,
        reset_cursor: bool,
    ) -> CommitOutcome {
        let PendingSnapshot {
            key,
            snapshot,
            session,
            ..
        } = pending;
        if reset_cursor {
            state.index.undo_cursors.remove(&key);
        }
        let timestamp = snapshot.timestamp;
        let tool_name = snapshot.tool_name.clone();
        let description = snapshot.description.clone();
        let batch = edit_batch_id.map(str::to_string);

        let chain = state.index.files.entry(key.clone()).or_default();
        let duplicate_of_last = chain
            .last()
            .is_some_and(|last| last.absent == snapshot.absent && last.sha256 == snapshot.sha256);
        if duplicate_of_last {
            let index = chain.len() - 1;
            if batch.is_some() {
                state.timeline.push(EditEvent {
                    path: key,
                    snapshot_index: index,
                    timestamp,
                    tool_name,
                    description,
                    edit_batch_id: batch,
                    post_sha256,
                });
                Self::trim_timeline(state);
            }
            return CommitOutcome { index, evicted: 0 };
        }

        chain.push(snapshot);
        let mut evicted = 0usize;
        while chain.len() > MAX_SNAPSHOTS_PER_FILE {
            chain.remove(0);
            evicted += 1;
        }
        let index = chain.len() - 1;

        if evicted > 0 {
            state.timeline.retain_mut(|ev| {
                if ev.path != key {
                    return true;
                }
                if ev.snapshot_index < evicted {
                    return false;
                }
                ev.snapshot_index -= evicted;
                true
            });
            let suffix = format!("{SESSION_KEY_SEP}{key}");
            state.session_first_index.retain(|k, first| {
                if !k.ends_with(&suffix) {
                    return true;
                }
                if *first >= evicted {
                    *first -= evicted;
                    true
                } else {
                    tracing::debug!(
                        target: "rewind",
                        path = %key,
                        "session-start pre-image evicted by snapshot cap; \
                         revert_all_session will skip this path"
                    );
                    false
                }
            });
            let cursor_evicted = match state.index.undo_cursors.get_mut(&key) {
                Some(cursor) if cursor.position >= evicted => {
                    cursor.position -= evicted;
                    false
                }
                Some(_) => true,
                None => false,
            };
            if cursor_evicted {
                state.index.undo_cursors.remove(&key);
            }
        }

        let bucket = session.unwrap_or_else(|| state.session_id.clone());
        state
            .session_first_index
            .entry(scoped_session_key(&bucket, &key))
            .or_insert(index);

        state.timeline.push(EditEvent {
            path: key,
            snapshot_index: index,
            timestamp,
            tool_name,
            description,
            edit_batch_id: batch,
            post_sha256,
        });
        Self::trim_timeline(state);
        CommitOutcome { index, evicted }
    }

    pub fn snapshot_before_write_with_batch(
        &self,
        path: &Path,
        tool_name: &str,
        description: &str,
        edit_batch_id: Option<String>,
    ) -> anyhow::Result<()> {
        let pending = self.prepare_snapshot(path, tool_name, description)?;
        self.commit_and_persist(pending, edit_batch_id.as_deref(), None, false);
        Ok(())
    }

    pub async fn prepare_snapshots_async(
        self: &Arc<Self>,
        paths: Vec<PathBuf>,
        tool_name: String,
        description: String,
    ) -> Vec<PendingSnapshot> {
        if paths.is_empty() {
            return Vec::new();
        }
        let this = Arc::clone(self);
        let session = current_session_id();
        tokio::task::spawn_blocking(move || {
            let mut seen = std::collections::HashSet::new();
            paths
                .iter()
                .filter(|path| seen.insert(this.absolute(path)))
                .filter_map(|path| {
                    match this.prepare_from_disk(path, &tool_name, &description, session.clone()) {
                        Ok(pending) => Some(pending),
                        Err(e) => {
                            tracing::warn!(
                                target: "tools.edit_history",
                                path = %path.display(),
                                error = %e,
                                "failed to prepare an edit history snapshot"
                            );
                            None
                        }
                    }
                })
                .collect()
        })
        .await
        .unwrap_or_default()
    }

    pub async fn try_prepare_snapshots_async(
        self: &Arc<Self>,
        paths: Vec<PathBuf>,
        tool_name: String,
        description: String,
    ) -> Result<Vec<PendingSnapshot>, SnapshotFailure> {
        if paths.is_empty() {
            return Ok(Vec::new());
        }
        let this = Arc::clone(self);
        let session = current_session_id();
        let first = paths[0].clone();
        let joined = tokio::task::spawn_blocking(move || {
            let mut seen = std::collections::HashSet::new();
            let mut prepared = Vec::with_capacity(paths.len());
            for path in &paths {
                let abs = this.absolute(path);
                if !seen.insert(abs.clone()) {
                    continue;
                }
                let current = match std::fs::read(&abs) {
                    Ok(bytes) => Some(bytes),
                    Err(e) if e.kind() == std::io::ErrorKind::NotFound => None,
                    Err(e) => {
                        return Err(SnapshotFailure {
                            path: abs,
                            reason: format!("its content cannot be read ({e})"),
                        });
                    }
                };
                match this.prepare_with(
                    &abs,
                    current.as_deref(),
                    &tool_name,
                    &description,
                    session.clone(),
                ) {
                    Ok(pending) => prepared.push(pending),
                    Err(e) => {
                        return Err(SnapshotFailure {
                            path: abs,
                            reason: format!("the snapshot cannot be stored ({e:#})"),
                        });
                    }
                }
            }
            Ok(prepared)
        })
        .await;
        match joined {
            Ok(result) => result,
            Err(e) => Err(SnapshotFailure {
                path: first,
                reason: format!("snapshot task failed: {e}"),
            }),
        }
    }

    pub async fn commit_snapshots_async(
        self: &Arc<Self>,
        pending: Vec<PendingSnapshot>,
        edit_batch_id: String,
    ) {
        if pending.is_empty() {
            return;
        }
        let this = Arc::clone(self);
        let _ = tokio::task::spawn_blocking(move || {
            this.commit_snapshot_batch(pending, &edit_batch_id);
        })
        .await;
    }

    fn commit_snapshot_batch(&self, pending: Vec<PendingSnapshot>, edit_batch_id: &str) {
        self.ensure_loaded();
        let prepared: Vec<(PendingSnapshot, Option<String>, bool)> = pending
            .into_iter()
            .map(|snapshot| {
                let post_sha256 = read_optional(&snapshot.path)
                    .ok()
                    .flatten()
                    .map(|content| Self::sha256(&content));
                let reset_cursor = !snapshot.snapshot.stash;
                (snapshot, post_sha256, reset_cursor)
            })
            .collect();
        {
            let mut state = self.state.write();
            for (snapshot, post_sha256, reset_cursor) in prepared {
                Self::commit_locked(
                    &mut state,
                    snapshot,
                    Some(edit_batch_id),
                    post_sha256,
                    reset_cursor,
                );
            }
        }
        self.persist_index();
    }

    fn write_content(&self, abs_path: &Path, content: Option<&[u8]>) -> anyhow::Result<()> {
        match content {
            None => match restore_absent(abs_path) {
                Ok(AbsentRestore::Removed) => Ok(()),
                Ok(AbsentRestore::DirectoryNotEmpty) => Err(anyhow::anyhow!(
                    "{} is a directory that is no longer empty, so it was left in place; only an \
                     empty directory is removed when its creation is undone",
                    abs_path.display()
                )),
                Err(e) => Err(anyhow::anyhow!(
                    "failed to delete created file during revert ({}): {e}",
                    abs_path.display()
                )),
            },
            Some(bytes) => {
                if is_directory(abs_path) {
                    anyhow::bail!(
                        "{} is currently a directory; file content cannot be restored over it",
                        abs_path.display()
                    );
                }
                if let Some(parent) = abs_path.parent() {
                    std::fs::create_dir_all(parent)?;
                }
                crate::util::atomic_write(abs_path, bytes)?;
                crate::session::record_write_for_current_session(abs_path);
                Ok(())
            }
        }
    }

    fn snapshot_bytes(&self, snapshot: &FileSnapshot) -> anyhow::Result<Option<Vec<u8>>> {
        if snapshot.absent {
            return Ok(None);
        }
        let content_path = self.storage_dir.join(&snapshot.sha256);
        std::fs::read(&content_path).map(Some).map_err(|e| {
            anyhow::anyhow!("Snapshot content missing ({}): {e}", snapshot.sha256)
        })
    }

    pub fn revert_file(&self, path: &Path, snapshot_index: usize) -> anyhow::Result<()> {
        self.ensure_loaded();
        let key = self.relative_key(path);

        let snapshot = {
            let state = self.state.read();
            let chain = state
                .index
                .files
                .get(&key)
                .ok_or_else(|| anyhow::anyhow!("No edit history for: {key}"))?;
            chain
                .get(snapshot_index)
                .cloned()
                .ok_or_else(|| anyhow::anyhow!("Snapshot index {snapshot_index} out of range"))?
        };

        self.apply_pre_image(path, &snapshot)
    }

    fn session_bucket(&self, explicit: Option<&str>) -> String {
        if let Some(s) = explicit {
            if !s.is_empty() {
                return s.to_string();
            }
        }
        if let Some(ctx) = crate::session::current_session_context() {
            if !ctx.session_id.is_empty() {
                return ctx.session_id;
            }
        }
        self.state.read().session_id.clone()
    }

    pub fn revert_to_session_start(
        &self,
        path: &Path,
        session_id: Option<&str>,
    ) -> anyhow::Result<()> {
        self.ensure_loaded();
        let key = self.relative_key(path);
        let bucket = self.session_bucket(session_id);
        let scoped = scoped_session_key(&bucket, &key);

        let snapshot = {
            let state = self.state.read();
            let idx = *state
                .session_first_index
                .get(&scoped)
                .ok_or_else(|| anyhow::anyhow!("No session edit history for: {key}"))?;
            state
                .index
                .files
                .get(&key)
                .and_then(|chain| chain.get(idx))
                .cloned()
                .ok_or_else(|| {
                    anyhow::anyhow!("Session pre-image snapshot missing for: {key}")
                })?
        };

        self.apply_pre_image(path, &snapshot)
    }

    fn apply_pre_image(&self, path: &Path, snapshot: &FileSnapshot) -> anyhow::Result<()> {
        let abs_path = self.absolute(path);
        let _write_guard = acquire_write_guard_blocking(&abs_path);
        let content = self.snapshot_bytes(snapshot)?;
        self.write_content(&abs_path, content.as_deref())
    }

    pub fn revert_to_latest(&self, path: &Path) -> anyhow::Result<()> {
        self.ensure_loaded();
        let key = self.relative_key(path);

        let idx = {
            let state = self.state.read();
            let chain = state
                .index
                .files
                .get(&key)
                .ok_or_else(|| anyhow::anyhow!("No edit history for: {key}"))?;
            if chain.is_empty() {
                anyhow::bail!("No snapshots available for: {key}");
            }
            chain.len() - 1
        };

        self.revert_file(path, idx)
    }

    pub fn revert_all_session(&self) -> anyhow::Result<Vec<String>> {
        self.ensure_loaded();
        let bucket = self.session_bucket(None);
        let mut reverted = Vec::new();

        let mut targets: Vec<String> = {
            let state = self.state.read();
            state
                .session_first_index
                .keys()
                .filter(|k| scoped_matches_bucket(k, &bucket))
                .filter_map(|k| rel_from_scoped(k).map(String::from))
                .collect()
        };
        targets.sort_by(|a, b| rel_depth(b).cmp(&rel_depth(a)).then_with(|| a.cmp(b)));

        for key in targets {
            let abs_path = self.workspace_dir.join(&key);
            match self.revert_to_session_start(&abs_path, Some(&bucket)) {
                Ok(()) => reverted.push(key),
                Err(e) => {
                    tracing::warn!(
                        target: "rewind",
                        path = %abs_path.display(),
                        error = %e,
                        "revert_all_session: failed to revert file"
                    );
                }
            }
        }

        Ok(reverted)
    }

    pub fn get_file_history(&self, path: &Path) -> Vec<FileSnapshot> {
        self.ensure_loaded();
        let key = self.relative_key(path);
        let state = self.state.read();
        state.index.files.get(&key).cloned().unwrap_or_default()
    }

    pub fn files_summary(&self) -> Vec<(String, usize, u64)> {
        self.ensure_loaded();
        let state = self.state.read();
        let mut out: Vec<(String, usize, u64)> = state
            .index
            .files
            .iter()
            .filter(|(_, chain)| !chain.is_empty())
            .map(|(rel, chain)| {
                let last_ts = chain.iter().map(|s| s.timestamp).max().unwrap_or(0);
                (rel.clone(), chain.len(), last_ts)
            })
            .collect();
        out.sort_by(|a, b| a.0.cmp(&b.0));
        out
    }

    pub fn restore_snapshot_with_stash(
        &self,
        path: &Path,
        snapshot_index: usize,
        expected_sha256: Option<&str>,
        stash_tool: &str,
        stash_description: &str,
    ) -> anyhow::Result<()> {
        self.ensure_loaded();
        let abs_path = self.absolute(path);
        let key = self.relative_key(&abs_path);
        let snapshot = {
            let state = self.state.read();
            let chain = state
                .index
                .files
                .get(&key)
                .ok_or_else(|| anyhow::anyhow!("No edit history for: {key}"))?;
            chain
                .get(snapshot_index)
                .cloned()
                .ok_or_else(|| anyhow::anyhow!("Snapshot index {snapshot_index} out of range"))?
        };

        if let Some(expected) = expected_sha256 {
            if expected != snapshot.sha256 {
                anyhow::bail!(
                    "Snapshot at index {snapshot_index} no longer matches the requested \
                     version; reload the history list and retry"
                );
            }
        }

        let _write_guard = acquire_write_guard_blocking(&abs_path);
        let content = self.snapshot_bytes(&snapshot)?;
        let stash = if is_directory(&abs_path) {
            None
        } else {
            let prepared = read_optional(&abs_path).and_then(|current| {
                self.prepare_with(
                    &abs_path,
                    current.as_deref(),
                    stash_tool,
                    stash_description,
                    current_session_id(),
                )
            });
            match prepared {
                Ok(pending) => Some(pending.mark_stash()),
                Err(e) => {
                    tracing::warn!(
                        path = %abs_path.display(),
                        error = %e,
                        "restore_snapshot: failed to stash current state before revert"
                    );
                    None
                }
            }
        };

        self.write_content(&abs_path, content.as_deref())?;
        if let Some(pending) = stash {
            self.commit_and_persist(pending, None, None, false);
        }
        Ok(())
    }

    pub fn restore_previous(
        &self,
        path: &Path,
        explicit_index: Option<usize>,
        edit_batch_id: &str,
        session: Option<String>,
    ) -> anyhow::Result<Option<RestoreOutcome>> {
        self.ensure_loaded();
        let abs_path = self.absolute(path);
        let key = self.relative_key(&abs_path);
        let _write_guard = acquire_write_guard_blocking(&abs_path);
        if is_directory(&abs_path) {
            return self.undo_directory_creation(&abs_path, &key, explicit_index);
        }
        let before = read_optional(&abs_path)?;
        let current_id = before.as_deref().map(Self::sha256);

        let (chain, cursor, post_images) = {
            let state = self.state.read();
            let Some(chain) = state
                .index
                .files
                .get(&key)
                .filter(|chain| !chain.is_empty())
                .cloned()
            else {
                return Ok(None);
            };
            let cursor = state.index.undo_cursors.get(&key).cloned();
            let post_images: HashMap<usize, String> = state
                .timeline
                .iter()
                .filter(|ev| ev.path == key)
                .filter_map(|ev| ev.post_sha256.clone().map(|sha| (ev.snapshot_index, sha)))
                .collect();
            (chain, cursor, post_images)
        };

        let matches_current = |snap: &FileSnapshot| snap.content_id() == current_id.as_deref();
        let continuing_from = cursor.as_ref().and_then(|c| {
            (explicit_index.is_none()
                && c.position < chain.len()
                && c.restored == current_id
                && matches_current(&chain[c.position]))
            .then_some(c.position)
        });

        let target = match (explicit_index, continuing_from) {
            (Some(idx), _) => {
                let snap = chain.get(idx).ok_or_else(|| {
                    anyhow::anyhow!(
                        "Snapshot {idx} does not exist: {key} has {} edit-history snapshot(s), numbered 0-{}.",
                        chain.len(),
                        chain.len() - 1
                    )
                })?;
                if matches_current(snap) {
                    anyhow::bail!(
                        "Snapshot {idx} of {key} is identical to the file's current content; nothing to restore."
                    );
                }
                idx
            }
            (None, Some(position)) => (0..position)
                .rev()
                .find(|&i| !chain[i].stash && !matches_current(&chain[i]))
                .ok_or_else(|| {
                    let floor = &chain[position];
                    anyhow::anyhow!(
                        "{key} is already at its oldest recorded state (edit-history snapshot #{position}, \
                         saved by {} before an edit at unix time {}); there is nothing earlier to undo. \
                         To return to newer content call restore_file with snapshot={}; to restore from git \
                         instead pass revision=HEAD.",
                        floor.tool_name,
                        floor.timestamp,
                        chain.len() - 1
                    )
                })?,
            (None, None) => (0..chain.len())
                .rev()
                .find(|&i| !matches_current(&chain[i]))
                .ok_or_else(|| {
                    anyhow::anyhow!(
                        "Every edit-history snapshot of {key} matches its current content, so there is no \
                         earlier version to restore. Pass revision=HEAD to restore from git instead."
                    )
                })?,
        };

        let snapshot = chain[target].clone();
        let after = self.snapshot_bytes(&snapshot)?;
        let post_id = after.as_deref().map(Self::sha256);
        let superseded_later_changes = explicit_index.is_none()
            && continuing_from.is_none()
            && post_images
                .get(&target)
                .is_some_and(|post| Some(post.as_str()) != current_id.as_deref());

        let stash = match continuing_from {
            Some(_) => None,
            None => Some(
                self.prepare_with(
                    &abs_path,
                    before.as_deref(),
                    RESTORE_TOOL_NAME,
                    "content before restore_file",
                    session,
                )?
                .mark_stash(),
            ),
        };

        self.write_content(&abs_path, after.as_deref())?;

        let (stash_index, position) = {
            let mut state = self.state.write();
            let (stash_index, evicted) = match (stash, continuing_from) {
                (Some(pending), _) => {
                    let committed = Self::commit_locked(
                        &mut state,
                        pending,
                        Some(edit_batch_id),
                        post_id.clone(),
                        false,
                    );
                    (Some(committed.index), committed.evicted)
                }
                (None, Some(from)) => {
                    state.timeline.push(EditEvent {
                        path: key.clone(),
                        snapshot_index: from,
                        timestamp: unix_now_secs(),
                        tool_name: RESTORE_TOOL_NAME.to_string(),
                        description: "content before restore_file".to_string(),
                        edit_batch_id: Some(edit_batch_id.to_string()),
                        post_sha256: post_id.clone(),
                    });
                    Self::trim_timeline(&mut state);
                    (Some(from), 0)
                }
                (None, None) => (None, 0),
            };
            let position = target.checked_sub(evicted);
            match position {
                Some(position) => {
                    state.index.undo_cursors.insert(
                        key.clone(),
                        UndoCursor {
                            position,
                            restored: post_id.clone(),
                        },
                    );
                }
                None => {
                    state.index.undo_cursors.remove(&key);
                }
            }
            (stash_index, position)
        };
        self.persist_index();

        let evicted = position.map_or(target, |p| target - p);
        let older_steps = (evicted..target)
            .filter(|&i| !chain[i].stash && chain[i].content_id() != post_id.as_deref())
            .count();

        Ok(Some(RestoreOutcome {
            snapshot_index: position.unwrap_or(target),
            snapshot,
            continued: continuing_from.is_some(),
            stash_index,
            older_steps,
            superseded_later_changes,
            removed_directory: false,
            before,
            after,
        }))
    }

    fn undo_directory_creation(
        &self,
        abs_path: &Path,
        key: &str,
        explicit_index: Option<usize>,
    ) -> anyhow::Result<Option<RestoreOutcome>> {
        let chain = {
            let state = self.state.read();
            state
                .index
                .files
                .get(key)
                .filter(|chain| !chain.is_empty())
                .cloned()
        };
        let Some(chain) = chain else {
            return Ok(None);
        };
        let target = match explicit_index {
            Some(idx) => {
                let snap = chain.get(idx).ok_or_else(|| {
                    anyhow::anyhow!(
                        "Snapshot {idx} does not exist: {key} has {} edit-history snapshot(s), numbered 0-{}.",
                        chain.len(),
                        chain.len() - 1
                    )
                })?;
                if !snap.absent {
                    anyhow::bail!(
                        "{key} is currently a directory, but snapshot {idx} holds file content; it cannot be restored over a directory."
                    );
                }
                idx
            }
            None => chain.iter().rposition(|snap| snap.absent).ok_or_else(|| {
                anyhow::anyhow!(
                    "{key} is a directory and its edit history does not record a state in which it did not exist; there is nothing to undo."
                )
            })?,
        };
        match restore_absent(abs_path) {
            Ok(AbsentRestore::Removed) => {}
            Ok(AbsentRestore::DirectoryNotEmpty) => anyhow::bail!(
                "{key} is a directory that is no longer empty, so it was left in place; undoing its creation only removes an empty directory. Delete its contents first (delete_path) if it should go."
            ),
            Err(e) => anyhow::bail!("failed to remove the directory {key}: {e}"),
        }
        {
            let mut state = self.state.write();
            state.index.undo_cursors.insert(
                key.to_string(),
                UndoCursor {
                    position: target,
                    restored: None,
                },
            );
        }
        self.persist_index();
        let older_steps = (0..target)
            .filter(|&i| !chain[i].stash && !chain[i].absent)
            .count();
        Ok(Some(RestoreOutcome {
            snapshot_index: target,
            snapshot: chain[target].clone(),
            continued: false,
            stash_index: None,
            older_steps,
            superseded_later_changes: false,
            removed_directory: true,
            before: None,
            after: None,
        }))
    }

    pub fn file_history_with_batches(
        &self,
        path: &Path,
    ) -> Vec<(FileSnapshot, Option<String>)> {
        self.ensure_loaded();
        let key = self.relative_key(path);
        let state = self.state.read();
        let Some(chain) = state.index.files.get(&key) else {
            return Vec::new();
        };
        chain
            .iter()
            .enumerate()
            .map(|(idx, snap)| {
                let batch = state
                    .timeline
                    .iter()
                    .filter(|ev| ev.path == key && ev.snapshot_index == idx)
                    .find_map(|ev| ev.edit_batch_id.clone());
                (snap.clone(), batch)
            })
            .collect()
    }

    pub fn session_edited_files(&self, session_id: Option<&str>) -> Vec<SessionEditedFile> {
        self.ensure_loaded();
        let bucket = self.session_bucket(session_id);
        let state = self.state.read();
        let mut out: Vec<SessionEditedFile> = Vec::new();
        for (scoped, first_idx) in state.session_first_index.iter() {
            if !scoped_matches_bucket(scoped, &bucket) {
                continue;
            }
            let Some(key) = rel_from_scoped(scoped) else {
                continue;
            };
            let Some(chain) = state.index.files.get(key) else {
                continue;
            };
            let Some(snap) = chain.get(*first_idx) else {
                continue;
            };
            let mut batch_ids: Vec<String> = Vec::new();
            for ev in state
                .timeline
                .iter()
                .filter(|ev| ev.path == key && ev.snapshot_index >= *first_idx)
            {
                if let Some(id) = ev.edit_batch_id.as_deref() {
                    if !batch_ids.iter().any(|b| b == id) {
                        batch_ids.push(id.to_string());
                    }
                }
            }
            out.push(SessionEditedFile {
                rel_path: key.to_string(),
                first_snapshot_index: *first_idx,
                pre_image: snap.clone(),
                batch_ids,
            });
        }
        out.sort_by(|a, b| a.rel_path.cmp(&b.rel_path));
        out
    }

    pub fn session_first_index_for(
        &self,
        path: &Path,
        session_id: Option<&str>,
    ) -> Option<(usize, FileSnapshot)> {
        self.ensure_loaded();
        let key = self.relative_key(path);
        let bucket = self.session_bucket(session_id);
        let scoped = scoped_session_key(&bucket, &key);
        let state = self.state.read();
        let idx = *state.session_first_index.get(&scoped)?;
        let snap = state.index.files.get(&key)?.get(idx)?.clone();
        Some((idx, snap))
    }

    pub fn get_session_timeline(&self) -> Vec<EditEvent> {
        let state = self.state.read();
        state.timeline.clone()
    }

    pub fn latest_batch_id_for(&self, path: &Path) -> Option<String> {
        self.ensure_loaded();
        let key = self.relative_key(path);
        let state = self.state.read();
        state
            .timeline
            .iter()
            .rev()
            .find(|ev| ev.path == key)
            .and_then(|ev| ev.edit_batch_id.clone())
    }

    pub fn snapshots_for_batch(
        &self,
        edit_batch_id: &str,
    ) -> Vec<(String, FileSnapshot)> {
        self.snapshots_for_batch_detailed(edit_batch_id)
            .into_iter()
            .map(|(path, snap, _)| (path, snap))
            .collect()
    }

    fn snapshots_for_batch_detailed(
        &self,
        edit_batch_id: &str,
    ) -> Vec<(String, FileSnapshot, Option<String>)> {
        self.ensure_loaded();
        let state = self.state.read();
        let mut out = Vec::new();
        for ev in state
            .timeline
            .iter()
            .filter(|e| e.edit_batch_id.as_deref() == Some(edit_batch_id))
        {
            if let Some(chain) = state.index.files.get(&ev.path) {
                if let Some(snap) = chain.get(ev.snapshot_index) {
                    out.push((ev.path.clone(), snap.clone(), ev.post_sha256.clone()));
                }
            }
        }
        out
    }

    pub fn revert_batch(&self, edit_batch_id: &str) -> anyhow::Result<Vec<String>> {
        let outcome = self.revert_batch_guarded(edit_batch_id, false)?;
        if !outcome.skipped_stale.is_empty() {
            tracing::warn!(
                batch = %edit_batch_id,
                skipped = ?outcome.skipped_stale,
                "revert_batch skipped files changed after the batch; not clobbering newer edits"
            );
        }
        Ok(outcome.reverted)
    }

    pub fn revert_batch_force(&self, edit_batch_id: &str) -> anyhow::Result<RevertOutcome> {
        self.revert_batch_guarded(edit_batch_id, true)
    }

    pub fn revert_batch_guarded(
        &self,
        edit_batch_id: &str,
        force: bool,
    ) -> anyhow::Result<RevertOutcome> {
        let snaps = self.snapshots_for_batch_detailed(edit_batch_id);
        let mut folded: Vec<(String, FileSnapshot, Option<String>)> = Vec::new();
        let mut slot_by_path: HashMap<String, usize> = HashMap::new();
        for (rel_path, snap, post_sha) in snaps {
            match slot_by_path.get(&rel_path) {
                Some(&slot) => {
                    if post_sha.is_some() {
                        folded[slot].2 = post_sha;
                    }
                }
                None => {
                    slot_by_path.insert(rel_path.clone(), folded.len());
                    folded.push((rel_path, snap, post_sha));
                }
            }
        }
        let (mut created_dirs, mut ordered): (Vec<_>, Vec<_>) = folded
            .into_iter()
            .partition(|(rel_path, snap, _)| {
                snap.absent && is_directory(&self.workspace_dir.join(rel_path))
            });
        created_dirs.sort_by_key(|(rel_path, _, _)| std::cmp::Reverse(rel_depth(rel_path)));
        ordered.extend(created_dirs);
        let mut outcome = RevertOutcome::default();
        for (rel_path, snap, post_sha) in ordered {
            let abs = self.workspace_dir.join(&rel_path);

            let _write_guard = acquire_write_guard_blocking(&abs);

            if !force {
                if let Some(expected) = post_sha.as_deref() {
                    match std::fs::read(&abs) {
                        Ok(current) if Self::sha256(&current) != expected => {
                            outcome.skipped_stale.push(rel_path);
                            continue;
                        }
                        _ => {}
                    }
                }
            }

            if snap.absent {
                match restore_absent(&abs) {
                    Ok(AbsentRestore::Removed) => outcome.reverted.push(rel_path),
                    Ok(AbsentRestore::DirectoryNotEmpty) => {
                        tracing::info!(
                            target: "rewind",
                            path = %abs.display(),
                            "created directory is no longer empty; left in place during batch revert"
                        );
                        outcome.skipped_stale.push(rel_path);
                    }
                    Err(e) => {
                        tracing::warn!(
                            target: "rewind",
                            path = %abs.display(),
                            error = %e,
                            "failed to delete created file during batch revert"
                        );
                    }
                }
                continue;
            }

            if is_directory(&abs) {
                tracing::info!(
                    target: "rewind",
                    path = %abs.display(),
                    "path became a directory after the batch; left in place during batch revert"
                );
                outcome.skipped_stale.push(rel_path);
                continue;
            }

            let content_path = self.storage_dir.join(&snap.sha256);
            let Ok(content) = std::fs::read(&content_path) else {
                continue;
            };
            if let Some(parent) = abs.parent() {
                let _ = std::fs::create_dir_all(parent);
            }
            if crate::util::atomic_write(&abs, &content).is_ok() {
                crate::session::record_write_for_current_session(&abs);
                outcome.reverted.push(rel_path);
            }
        }
        if !outcome.reverted.is_empty() {
            crate::observability::session_write_mode_metrics::incr_checkpoint_rollback_via_edit_history();
        }
        Ok(outcome)
    }

    pub fn read_blob(&self, sha256: &str) -> anyhow::Result<Vec<u8>> {
        let path = self.storage_dir.join(sha256);
        std::fs::read(&path)
            .map_err(|e| anyhow::anyhow!("Edit-history blob missing ({sha256}): {e}"))
    }

    pub fn get_snapshot_content(
        &self,
        path: &Path,
        snapshot_index: usize,
    ) -> anyhow::Result<String> {
        self.ensure_loaded();
        let key = self.relative_key(path);

        let hash = {
            let state = self.state.read();
            let chain = state
                .index
                .files
                .get(&key)
                .ok_or_else(|| anyhow::anyhow!("No edit history for: {key}"))?;
            let snap = chain
                .get(snapshot_index)
                .ok_or_else(|| anyhow::anyhow!("Snapshot index {snapshot_index} out of range"))?;
            snap.sha256.clone()
        };

        let content_path = self.storage_dir.join(&hash);
        let content = std::fs::read_to_string(&content_path)
            .map_err(|e| anyhow::anyhow!("Snapshot content missing ({hash}): {e}"))?;

        Ok(content)
    }

    pub fn get_diff(&self, path: &Path, snapshot_index: usize) -> anyhow::Result<String> {
        let old = self.get_snapshot_content(path, snapshot_index)?;
        let abs_path = self.absolute(path);
        let current =
            std::fs::read_to_string(&abs_path).unwrap_or_else(|_| "(file deleted)".to_string());

        let mut diff_lines = Vec::new();
        let key = self.relative_key(path);
        diff_lines.push(format!("--- a/{key}"));
        diff_lines.push(format!("+++ b/{key}"));

        let diff = similar::TextDiff::from_lines(&old, &current);
        for change in diff.iter_all_changes() {
            let value = change.value();
            let line = value.strip_suffix('\n').unwrap_or(value);
            match change.tag() {
                similar::ChangeTag::Equal => diff_lines.push(format!(" {line}")),
                similar::ChangeTag::Delete => diff_lines.push(format!("-{line}")),
                similar::ChangeTag::Insert => diff_lines.push(format!("+{line}")),
            }
        }

        Ok(diff_lines.join("\n"))
    }

    pub fn get_modified_files(&self) -> Vec<String> {
        self.ensure_loaded();
        let state = self.state.read();
        state.index.files.keys().cloned().collect()
    }

    pub fn cleanup_orphaned_content(&self) -> anyhow::Result<usize> {
        self.ensure_loaded();
        let state = self.state.read();

        let referenced: std::collections::HashSet<&str> = state
            .index
            .files
            .values()
            .flat_map(|chain| chain.iter().map(|s| s.sha256.as_str()))
            .collect();

        let mut removed = 0;
        if let Ok(entries) = std::fs::read_dir(&self.storage_dir) {
            for entry in entries.flatten() {
                let name = entry.file_name();
                let name_str = name.to_string_lossy();
                if name_str == INDEX_FILE {
                    continue;
                }
                if !referenced.contains(name_str.as_ref()) {
                    if std::fs::remove_file(entry.path()).is_ok() {
                        removed += 1;
                    }
                }
            }
        }

        Ok(removed)
    }
}
