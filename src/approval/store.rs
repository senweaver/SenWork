// SPDX-License-Identifier: MIT
// Copyright (c) 2025-2026 SenWeaver
// Licensed under the MIT License.

use super::rules::{ApprovalRule, RuleScope};
use super::targets;
use chrono::{DateTime, Utc};
use parking_lot::{Mutex, MutexGuard};
use serde_json::Value;
use std::collections::{BTreeMap, BTreeSet, HashMap, HashSet};
use std::io::Write as _;
use std::path::{Path, PathBuf};
use std::sync::{Arc, OnceLock};
use std::time::{Duration, Instant, SystemTime};

const RULES_FILE_NAME: &str = "approval-rules.json";
const STAT_THROTTLE: Duration = Duration::from_millis(1000);
const FILE_FORMAT_VERSION: u32 = 1;
const MAX_RULE_FILE_BYTES: u64 = 2 * 1024 * 1024;
const MAX_CACHED_FILES: usize = 256;
const PERSIST_ATTEMPTS: u32 = 5;

#[derive(Debug, Default)]
pub(super) struct RuleFile {
    pub(super) rules: Vec<ApprovalRule>,
    pub(super) trusted_project_rules: BTreeMap<String, BTreeSet<String>>,
    corrupt: bool,
}

struct CacheEntry {
    stamp: Option<(SystemTime, u64)>,
    checked: Instant,
    file: Arc<RuleFile>,
}

fn cache() -> &'static Mutex<HashMap<PathBuf, CacheEntry>> {
    static CACHE: OnceLock<Mutex<HashMap<PathBuf, CacheEntry>>> = OnceLock::new();
    CACHE.get_or_init(|| Mutex::new(HashMap::new()))
}

pub(super) fn lock_writes() -> MutexGuard<'static, ()> {
    static WRITE_LOCK: OnceLock<Mutex<()>> = OnceLock::new();
    WRITE_LOCK.get_or_init(|| Mutex::new(())).lock()
}

pub(super) fn global_rules_path() -> Option<PathBuf> {
    Some(crate::config::schema::resolved_sen_dir_sync().join(RULES_FILE_NAME))
}

pub(super) fn project_rules_path(workspace: &Path) -> PathBuf {
    workspace.join(".senwork").join(RULES_FILE_NAME)
}

pub(super) fn workspace_key(workspace: &Path) -> String {
    let resolved = std::fs::canonicalize(workspace)
        .unwrap_or_else(|_| targets::lexical_normalize(workspace));
    let key = targets::path_to_slash(&resolved);
    if cfg!(windows) {
        key.to_ascii_lowercase()
    } else {
        key
    }
}

pub(super) fn load(path: &Path, scope: RuleScope) -> Arc<RuleFile> {
    load_with(path, scope, false)
}

pub(super) fn load_fresh(path: &Path, scope: RuleScope) -> Arc<RuleFile> {
    load_with(path, scope, true)
}

fn load_with(path: &Path, scope: RuleScope, force: bool) -> Arc<RuleFile> {
    let now = Instant::now();
    if !force {
        let guard = cache().lock();
        if let Some(entry) = guard.get(path) {
            if now.duration_since(entry.checked) < STAT_THROTTLE {
                return Arc::clone(&entry.file);
            }
        }
    }
    let stamp = file_stamp(path);
    {
        let mut guard = cache().lock();
        if let Some(entry) = guard.get_mut(path) {
            if entry.stamp == stamp {
                entry.checked = now;
                return Arc::clone(&entry.file);
            }
        }
    }
    let file = Arc::new(read_rule_file(path, scope, stamp));
    remember(path, stamp, Arc::clone(&file));
    file
}

fn remember(path: &Path, stamp: Option<(SystemTime, u64)>, file: Arc<RuleFile>) {
    let mut guard = cache().lock();
    if guard.len() >= MAX_CACHED_FILES && !guard.contains_key(path) {
        guard.clear();
    }
    guard.insert(
        path.to_path_buf(),
        CacheEntry {
            stamp,
            checked: Instant::now(),
            file,
        },
    );
}

fn file_stamp(path: &Path) -> Option<(SystemTime, u64)> {
    let meta = std::fs::metadata(path).ok()?;
    if !meta.is_file() {
        return None;
    }
    Some((meta.modified().unwrap_or(SystemTime::UNIX_EPOCH), meta.len()))
}

fn read_rule_file(path: &Path, scope: RuleScope, stamp: Option<(SystemTime, u64)>) -> RuleFile {
    let Some((modified, len)) = stamp else {
        return RuleFile::default();
    };
    if len > MAX_RULE_FILE_BYTES {
        tracing::warn!(
            target: "approval.rules",
            path = %path.display(),
            len,
            "approval rules file exceeds the size limit; ignoring it"
        );
        return RuleFile {
            corrupt: true,
            ..RuleFile::default()
        };
    }
    match std::fs::read(path) {
        Ok(bytes) => parse_rule_file(&bytes, scope, modified.into(), path),
        Err(error) => {
            tracing::warn!(
                target: "approval.rules",
                path = %path.display(),
                %error,
                "failed to read approval rules file"
            );
            RuleFile::default()
        }
    }
}

fn parse_rule_file(bytes: &[u8], scope: RuleScope, fallback_time: DateTime<Utc>, path: &Path) -> RuleFile {
    let text = String::from_utf8_lossy(bytes);
    let text = text.trim_start_matches('\u{feff}');
    if text.trim().is_empty() {
        return RuleFile::default();
    }
    let value: Value = match serde_json::from_str(text) {
        Ok(value) => value,
        Err(error) => {
            tracing::warn!(
                target: "approval.rules",
                path = %path.display(),
                %error,
                "approval rules file is not valid JSON; its rules are ignored until it is fixed"
            );
            return RuleFile {
                corrupt: true,
                ..RuleFile::default()
            };
        }
    };
    let empty: Vec<Value> = Vec::new();
    let (items, trusted) = match &value {
        Value::Array(items) => (items, None),
        Value::Object(map) => (
            map.get("rules").and_then(Value::as_array).unwrap_or(&empty),
            map.get("trustedProjectRules").and_then(Value::as_object),
        ),
        _ => {
            tracing::warn!(
                target: "approval.rules",
                path = %path.display(),
                "approval rules file must contain an object with a `rules` array"
            );
            return RuleFile {
                corrupt: true,
                ..RuleFile::default()
            };
        }
    };
    let mut rules = Vec::with_capacity(items.len());
    let mut seen_ids: HashSet<String> = HashSet::new();
    for (index, item) in items.iter().enumerate() {
        match super::rules::rule_from_json(item, scope, fallback_time) {
            Ok(mut rule) => {
                if !seen_ids.insert(rule.id.clone()) {
                    rule.id = format!("{}-{index}", rule.id);
                    seen_ids.insert(rule.id.clone());
                }
                rules.push(rule);
            }
            Err(reason) => tracing::warn!(
                target: "approval.rules",
                path = %path.display(),
                index,
                %reason,
                "skipping invalid approval rule"
            ),
        }
    }
    let trusted_project_rules = trusted
        .map(|map| {
            map.iter()
                .map(|(workspace, fingerprints)| {
                    let set: BTreeSet<String> = fingerprints
                        .as_array()
                        .map(|items| {
                            items
                                .iter()
                                .filter_map(Value::as_str)
                                .map(str::to_string)
                                .collect()
                        })
                        .unwrap_or_default();
                    (workspace.clone(), set)
                })
                .collect()
        })
        .unwrap_or_default();
    RuleFile {
        rules,
        trusted_project_rules,
        corrupt: false,
    }
}

pub(super) fn save(
    path: &Path,
    rules: &[ApprovalRule],
    trusted_project_rules: &BTreeMap<String, BTreeSet<String>>,
) -> std::io::Result<Arc<RuleFile>> {
    let mut doc = serde_json::json!({
        "version": FILE_FORMAT_VERSION,
        "rules": rules.iter().map(super::rules::rule_to_json).collect::<Vec<_>>(),
    });
    let trusted: BTreeMap<&String, &BTreeSet<String>> = trusted_project_rules
        .iter()
        .filter(|(_, set)| !set.is_empty())
        .collect();
    if !trusted.is_empty() {
        doc["trustedProjectRules"] = serde_json::to_value(&trusted).map_err(std::io::Error::other)?;
    }
    let mut bytes = serde_json::to_vec_pretty(&doc).map_err(std::io::Error::other)?;
    bytes.push(b'\n');
    let previous = cache().lock().get(path).map(|entry| Arc::clone(&entry.file));
    if previous.is_some_and(|file| file.corrupt) {
        backup_corrupt(path);
    }
    write_atomic(path, &bytes)?;
    let file = Arc::new(RuleFile {
        rules: rules.to_vec(),
        trusted_project_rules: trusted_project_rules
            .iter()
            .filter(|(_, set)| !set.is_empty())
            .map(|(k, v)| (k.clone(), v.clone()))
            .collect(),
        corrupt: false,
    });
    remember(path, file_stamp(path), Arc::clone(&file));
    Ok(file)
}

fn backup_corrupt(path: &Path) {
    if !path.is_file() {
        return;
    }
    let stamp = Utc::now().format("%Y%m%d%H%M%S");
    let backup = path.with_extension(format!("json.corrupt-{stamp}"));
    if let Err(error) = std::fs::copy(path, &backup) {
        tracing::warn!(
            target: "approval.rules",
            path = %path.display(),
            %error,
            "failed to back up the unreadable approval rules file before rewriting it"
        );
    }
}

fn write_atomic(path: &Path, bytes: &[u8]) -> std::io::Result<()> {
    let dir = path
        .parent()
        .filter(|p| !p.as_os_str().is_empty())
        .ok_or_else(|| std::io::Error::other("approval rules path has no parent directory"))?;
    std::fs::create_dir_all(dir)?;
    let mut temp = tempfile::Builder::new()
        .prefix(".approval-rules-")
        .suffix(".tmp")
        .tempfile_in(dir)?;
    temp.write_all(bytes)?;
    temp.as_file().sync_all()?;
    let mut attempt = 0;
    loop {
        match temp.persist(path) {
            Ok(_) => return Ok(()),
            Err(error) => {
                attempt += 1;
                if attempt >= PERSIST_ATTEMPTS {
                    return Err(error.error);
                }
                temp = error.file;
                std::thread::sleep(Duration::from_millis(40 * u64::from(attempt)));
            }
        }
    }
}
