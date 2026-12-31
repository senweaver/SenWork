// SPDX-License-Identifier: MIT
// Copyright (c) 2025-2026 SenWeaver
// Licensed under the MIT License.

use std::collections::{HashMap, HashSet, VecDeque};
use std::sync::atomic::{AtomicBool, AtomicU64, Ordering};
use std::sync::{Arc, OnceLock};

use arc_swap::ArcSwap;
use parking_lot::{Mutex, RwLock};
use tokio::sync::broadcast;
use tokio_util::sync::CancellationToken;

const TURN_FEED_BROADCAST_CAPACITY: usize = 512;
const TURN_FEED_HISTORY_MAX_FRAMES: usize = 2048;
const TURN_FEED_HISTORY_MAX_BYTES: usize = 2 * 1024 * 1024;
const TURN_FEED_FRAME_STORE_LIMIT: usize = 64 * 1024;
const TURN_FEED_STRING_SOFT_CAP: usize = 16 * 1024;
const TURN_FEED_STRING_HARD_CAP: usize = 2 * 1024;
const TURN_FEED_EPHEMERAL_BUDGET: usize = 512 * 1024;

fn next_feed_seq() -> u64 {
    static SEQ: OnceLock<AtomicU64> = OnceLock::new();
    SEQ.get_or_init(|| {
        let start = std::time::SystemTime::now()
            .duration_since(std::time::UNIX_EPOCH)
            .map(|d| d.as_micros() as u64)
            .unwrap_or(1);
        AtomicU64::new(start.max(1))
    })
    .fetch_add(1, Ordering::Relaxed)
}

const TURN_FEED_DELTA_RUN_MAX_BYTES: usize = 32 * 1024;
const TURN_FEED_DELTA_MARK_BYTES: usize = 16;

struct DeltaRun {
    kind: &'static str,
    turn_seq: u64,
    text: String,
    marks: Vec<(u64, usize)>,
}

fn delta_frame(kind: &str, text: &str, turn_seq: u64, feed_seq: u64) -> String {
    serde_json::json!({
        "type": kind,
        "text": text,
        "turnSeq": turn_seq,
        "feedSeq": feed_seq,
    })
    .to_string()
}

struct StoredFrame {
    index: u64,
    frame: Arc<str>,
    ephemeral: bool,
    delta: Option<DeltaRun>,
}

impl StoredFrame {
    fn stored_len(&self) -> usize {
        match &self.delta {
            Some(run) => run.text.len() + run.marks.len() * TURN_FEED_DELTA_MARK_BYTES,
            None => self.frame.len(),
        }
    }

    fn replay_after(&self, after: Option<u64>) -> Arc<str> {
        let Some(run) = &self.delta else {
            return Arc::clone(&self.frame);
        };
        let start = match after {
            Some(last) => run
                .marks
                .iter()
                .find(|(seq, _)| *seq > last)
                .map_or(run.text.len(), |(_, offset)| *offset),
            None => 0,
        };
        Arc::from(delta_frame(run.kind, &run.text[start..], run.turn_seq, self.index))
    }
}

struct FeedHistory {
    frames: VecDeque<StoredFrame>,
    bytes: usize,
    ephemeral_bytes: usize,
    evicted_through: Option<u64>,
}

impl FeedHistory {
    fn lost_after(&self, after: Option<u64>) -> bool {
        match (self.evicted_through, after) {
            (Some(evicted), Some(last)) => evicted > last,
            (Some(_), None) => true,
            (None, _) => false,
        }
    }

    fn collect_after(&self, after: Option<u64>) -> Vec<(u64, Arc<str>)> {
        self.frames
            .iter()
            .filter(|stored| after.is_none_or(|last| stored.index > last))
            .map(|stored| (stored.index, stored.replay_after(after)))
            .collect()
    }

    fn evict_overflow(&mut self) {
        while self.frames.len() > TURN_FEED_HISTORY_MAX_FRAMES
            || self.bytes > TURN_FEED_HISTORY_MAX_BYTES
        {
            let Some(evicted) = self.frames.pop_front() else {
                break;
            };
            let len = evicted.stored_len();
            self.bytes = self.bytes.saturating_sub(len);
            if evicted.ephemeral {
                self.ephemeral_bytes = self.ephemeral_bytes.saturating_sub(len);
            }
            self.evicted_through = Some(evicted.index);
        }
    }
}

pub struct FeedSubscription {
    pub frames: Vec<(u64, Arc<str>)>,
    pub lost: bool,
    pub receiver: broadcast::Receiver<(u64, Arc<str>)>,
}

pub struct SessionTurnFeed {
    tx: broadcast::Sender<(u64, Arc<str>)>,
    history: Mutex<FeedHistory>,
    subscribers: Mutex<HashSet<u64>>,
    cancelled: Arc<AtomicBool>,
    cancel_signal: Arc<ArcSwap<CancellationToken>>,
}

fn truncate_char_boundary(text: &str, max_bytes: usize) -> &str {
    if text.len() <= max_bytes {
        return text;
    }
    let mut end = max_bytes;
    while end > 0 && !text.is_char_boundary(end) {
        end -= 1;
    }
    &text[..end]
}

fn shrink_strings(value: &mut serde_json::Value, cap: usize, depth: usize) -> bool {
    if depth > 32 {
        return false;
    }
    match value {
        serde_json::Value::String(text) if text.len() > cap => {
            let omitted = text.len() - cap;
            let kept = truncate_char_boundary(text, cap).to_string();
            *text = format!("{kept}\n…[{omitted} bytes omitted from the replay buffer]");
            true
        }
        serde_json::Value::Array(items) => {
            let mut changed = false;
            for item in items.iter_mut() {
                changed |= shrink_strings(item, cap, depth + 1);
            }
            changed
        }
        serde_json::Value::Object(map) => {
            let mut changed = false;
            for child in map.values_mut() {
                changed |= shrink_strings(child, cap, depth + 1);
            }
            changed
        }
        _ => false,
    }
}

fn shrink_for_replay(frame: &str) -> Arc<str> {
    if frame.len() <= TURN_FEED_FRAME_STORE_LIMIT {
        return Arc::from(frame);
    }
    let Ok(mut value) = serde_json::from_str::<serde_json::Value>(frame) else {
        return Arc::from(truncate_char_boundary(frame, TURN_FEED_FRAME_STORE_LIMIT));
    };
    for cap in [TURN_FEED_STRING_SOFT_CAP, TURN_FEED_STRING_HARD_CAP] {
        if shrink_strings(&mut value, cap, 0) {
            if let Some(obj) = value.as_object_mut() {
                obj.insert("replayTruncated".to_string(), serde_json::Value::Bool(true));
            }
        }
        let encoded = value.to_string();
        if encoded.len() <= TURN_FEED_FRAME_STORE_LIMIT {
            return Arc::from(encoded);
        }
    }
    let mut stub = serde_json::Map::new();
    if let Some(obj) = value.as_object() {
        for (key, field) in obj {
            let keep = matches!(
                field,
                serde_json::Value::Bool(_) | serde_json::Value::Number(_) | serde_json::Value::Null
            ) || field.as_str().is_some_and(|s| s.len() <= 256);
            if keep {
                stub.insert(key.clone(), field.clone());
            }
        }
    }
    stub.insert("replayTruncated".to_string(), serde_json::Value::Bool(true));
    Arc::from(serde_json::Value::Object(stub).to_string())
}

impl SessionTurnFeed {
    fn new(
        cancelled: Arc<AtomicBool>,
        cancel_signal: Arc<ArcSwap<CancellationToken>>,
    ) -> Self {
        let (tx, _rx) = broadcast::channel(TURN_FEED_BROADCAST_CAPACITY);
        Self {
            tx,
            history: Mutex::new(FeedHistory {
                frames: VecDeque::new(),
                bytes: 0,
                ephemeral_bytes: 0,
                evicted_through: None,
            }),
            subscribers: Mutex::new(HashSet::new()),
            cancelled,
            cancel_signal,
        }
    }

    pub fn publish_with(&self, ephemeral: bool, build: impl FnOnce(u64) -> String) -> String {
        let (index, full, live) = {
            let mut history = self.history.lock();
            let index = next_feed_seq();
            let full = build(index);
            let live: Arc<str> = Arc::from(full.as_str());
            let within_budget = !ephemeral
                || history.ephemeral_bytes + full.len() <= TURN_FEED_EPHEMERAL_BUDGET;
            if within_budget {
                let stored = if full.len() <= TURN_FEED_FRAME_STORE_LIMIT {
                    Arc::clone(&live)
                } else {
                    shrink_for_replay(&full)
                };
                history.bytes += stored.len();
                if ephemeral {
                    history.ephemeral_bytes += stored.len();
                }
                history.frames.push_back(StoredFrame {
                    index,
                    frame: stored,
                    ephemeral,
                    delta: None,
                });
                history.evict_overflow();
            }
            (index, full, live)
        };
        let _ = self.tx.send((index, live));
        full
    }

    pub fn publish_delta(&self, kind: &'static str, turn_seq: u64, text: &str) -> u64 {
        let (index, live) = {
            let mut history = self.history.lock();
            let index = next_feed_seq();
            let live: Arc<str> = Arc::from(delta_frame(kind, text, turn_seq, index));
            let extended = match history.frames.back_mut() {
                Some(last) => match last.delta.as_mut() {
                    Some(run)
                        if run.kind == kind
                            && run.turn_seq == turn_seq
                            && run.text.len() + text.len() <= TURN_FEED_DELTA_RUN_MAX_BYTES =>
                    {
                        run.marks.push((index, run.text.len()));
                        run.text.push_str(text);
                        last.index = index;
                        true
                    }
                    _ => false,
                },
                None => false,
            };
            history.bytes += text.len() + TURN_FEED_DELTA_MARK_BYTES;
            if !extended {
                history.frames.push_back(StoredFrame {
                    index,
                    frame: Arc::from(""),
                    ephemeral: false,
                    delta: Some(DeltaRun {
                        kind,
                        turn_seq,
                        text: text.to_string(),
                        marks: vec![(index, 0)],
                    }),
                });
            }
            history.evict_overflow();
            (index, live)
        };
        let _ = self.tx.send((index, live));
        index
    }

    #[must_use]
    pub fn subscribe_after(&self, after: Option<u64>) -> FeedSubscription {
        let history = self.history.lock();
        let receiver = self.tx.subscribe();
        FeedSubscription {
            frames: history.collect_after(after),
            lost: history.lost_after(after),
            receiver,
        }
    }

    #[must_use]
    pub fn frames_after(&self, last_index: Option<u64>) -> (Vec<(u64, Arc<str>)>, bool) {
        let history = self.history.lock();
        (history.collect_after(last_index), history.lost_after(last_index))
    }

    pub fn claim_subscriber(&self, subscriber: u64) -> bool {
        self.subscribers.lock().insert(subscriber)
    }

    #[must_use]
    pub fn has_subscribers(&self) -> bool {
        self.tx.receiver_count() > 0
    }

    #[must_use]
    pub fn current_cancel_token(&self) -> CancellationToken {
        self.cancel_signal.load_full().as_ref().clone()
    }

    pub fn request_cancel(&self) {
        self.cancelled.store(true, Ordering::Relaxed);
        self.cancel_signal.load_full().cancel();
    }
}

type FeedMap = RwLock<HashMap<String, Arc<SessionTurnFeed>>>;

fn registry() -> &'static FeedMap {
    static FEEDS: OnceLock<FeedMap> = OnceLock::new();
    FEEDS.get_or_init(|| RwLock::new(HashMap::new()))
}

#[must_use]
pub fn register_turn_feed(
    session_id: &str,
    cancelled: Arc<AtomicBool>,
    cancel_signal: Arc<ArcSwap<CancellationToken>>,
) -> Arc<SessionTurnFeed> {
    let feed = Arc::new(SessionTurnFeed::new(cancelled, cancel_signal));
    registry()
        .write()
        .insert(session_id.to_string(), Arc::clone(&feed));
    feed
}

#[must_use]
pub fn get_turn_feed(session_id: &str) -> Option<Arc<SessionTurnFeed>> {
    registry().read().get(session_id).cloned()
}

pub fn deregister_turn_feed(session_id: &str) {
    registry().write().remove(session_id);
}

pub struct TurnFeedGuard {
    session_id: String,
    feed: Arc<SessionTurnFeed>,
}

impl TurnFeedGuard {
    #[must_use]
    pub fn new(session_id: impl Into<String>, feed: Arc<SessionTurnFeed>) -> Self {
        Self {
            session_id: session_id.into(),
            feed,
        }
    }
}

impl Drop for TurnFeedGuard {
    fn drop(&mut self) {
        let mut guard = registry().write();
        if guard
            .get(&self.session_id)
            .is_some_and(|current| Arc::ptr_eq(current, &self.feed))
        {
            guard.remove(&self.session_id);
        }
    }
}
