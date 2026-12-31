// SPDX-License-Identifier: MIT
// Copyright (c) 2025-2026 SenWeaver
// Licensed under the MIT License.

use std::collections::HashMap;
use std::sync::LazyLock;
use std::time::{Duration, Instant};

use parking_lot::Mutex;
use serde::{Deserialize, Serialize};

#[derive(Debug, Clone, Default, PartialEq, Eq, Serialize, Deserialize)]
#[serde(rename_all = "camelCase")]
pub struct ToolImage {
    pub path: String,
    #[serde(default, skip_serializing_if = "Option::is_none")]
    pub mime: Option<String>,
    #[serde(default, skip_serializing_if = "Option::is_none")]
    pub width: Option<u32>,
    #[serde(default, skip_serializing_if = "Option::is_none")]
    pub height: Option<u32>,
    #[serde(default, skip_serializing_if = "Option::is_none")]
    pub bytes: Option<u64>,
}

#[derive(Debug, Clone, Default, PartialEq, Eq, Serialize, Deserialize)]
#[serde(rename_all = "camelCase")]
pub struct ToolRunMeta {
    #[serde(default, skip_serializing_if = "Option::is_none")]
    pub exit_code: Option<i32>,
    #[serde(default, skip_serializing_if = "Option::is_none")]
    pub duration_ms: Option<u64>,
    #[serde(default, skip_serializing_if = "std::ops::Not::not")]
    pub truncated: bool,
    #[serde(default, skip_serializing_if = "Option::is_none")]
    pub full_output_ref: Option<String>,
    #[serde(default, skip_serializing_if = "Option::is_none")]
    pub cwd: Option<String>,
    #[serde(default, skip_serializing_if = "Option::is_none")]
    pub timed_out: Option<bool>,
}

impl ToolRunMeta {
    pub fn is_empty(&self) -> bool {
        self == &Self::default()
    }

    fn merge(&mut self, other: ToolRunMeta) {
        if other.exit_code.is_some() {
            self.exit_code = other.exit_code;
        }
        if other.duration_ms.is_some() {
            self.duration_ms = other.duration_ms;
        }
        self.truncated |= other.truncated;
        if other.full_output_ref.is_some() {
            self.full_output_ref = other.full_output_ref;
        }
        if other.cwd.is_some() {
            self.cwd = other.cwd;
        }
        if other.timed_out.is_some() {
            self.timed_out = other.timed_out;
        }
    }
}

const ENTRY_TTL: Duration = Duration::from_secs(30 * 60);
const MAX_ENTRIES: usize = 4096;

struct Entry {
    meta: ToolRunMeta,
    recorded_at: Instant,
}

static STORE: LazyLock<Mutex<HashMap<String, Entry>>> =
    LazyLock::new(|| Mutex::new(HashMap::new()));

fn prune(map: &mut HashMap<String, Entry>) {
    if map.len() < MAX_ENTRIES {
        return;
    }
    let now = Instant::now();
    map.retain(|_, entry| now.duration_since(entry.recorded_at) < ENTRY_TTL);
    if map.len() >= MAX_ENTRIES {
        let mut oldest: Vec<(String, Instant)> = map
            .iter()
            .map(|(k, v)| (k.clone(), v.recorded_at))
            .collect();
        oldest.sort_by_key(|(_, at)| *at);
        let excess = map.len() + 1 - MAX_ENTRIES;
        for (key, _) in oldest.into_iter().take(excess) {
            map.remove(&key);
        }
    }
}

pub fn current_tool_call_id() -> Option<String> {
    crate::agent::loop_::CURRENT_TOOL_CALL_ID
        .try_with(|id| id.clone())
        .ok()
        .flatten()
        .filter(|id| !id.is_empty())
}

pub fn record_tool_run_meta_for(tool_call_id: &str, meta: ToolRunMeta) {
    if tool_call_id.is_empty() || meta.is_empty() {
        return;
    }
    let mut map = STORE.lock();
    prune(&mut map);
    match map.get_mut(tool_call_id) {
        Some(entry) => {
            entry.meta.merge(meta);
            entry.recorded_at = Instant::now();
        }
        None => {
            map.insert(
                tool_call_id.to_string(),
                Entry {
                    meta,
                    recorded_at: Instant::now(),
                },
            );
        }
    }
}

pub fn record_tool_run_meta(meta: ToolRunMeta) {
    if let Some(id) = current_tool_call_id() {
        record_tool_run_meta_for(&id, meta);
    }
}

pub fn take_tool_run_meta(tool_call_id: &str) -> Option<ToolRunMeta> {
    if tool_call_id.is_empty() {
        return None;
    }
    STORE.lock().remove(tool_call_id).map(|entry| entry.meta)
}

const MAX_IMAGES_PER_CALL: usize = 8;

struct ImageEntry {
    images: Vec<ToolImage>,
    recorded_at: Instant,
}

static IMAGES: LazyLock<Mutex<HashMap<String, ImageEntry>>> =
    LazyLock::new(|| Mutex::new(HashMap::new()));

pub fn record_tool_image(image: ToolImage) -> bool {
    let Some(tool_call_id) = current_tool_call_id() else {
        return false;
    };
    if image.path.trim().is_empty() {
        return false;
    }
    let mut store = IMAGES.lock();
    if store.len() >= MAX_ENTRIES {
        let now = Instant::now();
        store.retain(|_, entry| now.duration_since(entry.recorded_at) < ENTRY_TTL);
        if store.len() >= MAX_ENTRIES {
            store.clear();
        }
    }
    let entry = store.entry(tool_call_id).or_insert_with(|| ImageEntry {
        images: Vec::new(),
        recorded_at: Instant::now(),
    });
    if entry.images.iter().any(|known| known.path == image.path) {
        return true;
    }
    if entry.images.len() >= MAX_IMAGES_PER_CALL {
        return false;
    }
    entry.images.push(image);
    entry.recorded_at = Instant::now();
    true
}

pub fn peek_tool_images(tool_call_id: &str) -> Vec<ToolImage> {
    if tool_call_id.is_empty() {
        return Vec::new();
    }
    IMAGES
        .lock()
        .get(tool_call_id)
        .map(|entry| entry.images.clone())
        .unwrap_or_default()
}

pub fn take_tool_image_paths(tool_call_id: &str) -> Vec<String> {
    if tool_call_id.is_empty() {
        return Vec::new();
    }
    IMAGES
        .lock()
        .remove(tool_call_id)
        .map(|entry| entry.images.into_iter().map(|image| image.path).collect())
        .unwrap_or_default()
}
