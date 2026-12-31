// SPDX-License-Identifier: MIT
// Copyright (c) 2025-2026 SenWeaver
// Licensed under the MIT License.

use std::collections::{HashMap, HashSet};
use std::sync::LazyLock;

use parking_lot::Mutex;

use crate::providers::{ChatMessage, ToolCall};

const MAX_TRACKED_SESSIONS: usize = 256;
const MAX_IDS_PER_SESSION: usize = 65_536;

#[derive(Default)]
struct SessionLedger {
    used: HashSet<String>,
    last_used: u64,
}

impl SessionLedger {
    fn claim(&mut self, raw: &str) -> String {
        let normalized = crate::providers::sanitize::normalize_tool_call_id(Some(raw.to_string()));
        if self.used.insert(normalized.clone()) {
            return normalized;
        }
        loop {
            let candidate = crate::providers::sanitize::distinct_tool_call_id(&normalized);
            if self.used.insert(candidate.clone()) {
                tracing::debug!(
                    target: "agent.tool_call_ids",
                    original = %normalized,
                    reissued = %candidate,
                    "tool-call id was already used in this session; issued a distinct id"
                );
                return candidate;
            }
        }
    }
}

#[derive(Default)]
struct Ledgers {
    sessions: HashMap<String, SessionLedger>,
    clock: u64,
}

impl Ledgers {
    fn session(&mut self, session_id: &str) -> &mut SessionLedger {
        self.clock += 1;
        if !self.sessions.contains_key(session_id) && self.sessions.len() >= MAX_TRACKED_SESSIONS {
            let stalest = self
                .sessions
                .iter()
                .min_by_key(|(_, ledger)| ledger.last_used)
                .map(|(id, _)| id.clone());
            if let Some(id) = stalest {
                self.sessions.remove(&id);
            }
        }
        let clock = self.clock;
        let ledger = self.sessions.entry(session_id.to_string()).or_default();
        ledger.last_used = clock;
        ledger
    }
}

static LEDGERS: LazyLock<Mutex<Ledgers>> = LazyLock::new(|| Mutex::new(Ledgers::default()));

fn current_session_id() -> String {
    crate::session::current_session_context()
        .map(|ctx| ctx.session_id)
        .unwrap_or_default()
}

pub(crate) fn claim(raw: &str) -> String {
    let session_id = current_session_id();
    LEDGERS.lock().session(&session_id).claim(raw)
}

pub(crate) fn reserve_history_ids(history: &[ChatMessage]) {
    let ids: Vec<String> = history
        .iter()
        .filter(|message| message.role == "assistant")
        .flat_map(|message| crate::providers::sanitize::assistant_tool_call_ids(&message.content))
        .collect();
    let session_id = current_session_id();
    let mut ledgers = LEDGERS.lock();
    let ledger = ledgers.session(&session_id);
    if ledger.used.len().saturating_add(ids.len()) > MAX_IDS_PER_SESSION {
        ledger.used.clear();
    }
    ledger.used.extend(ids);
}

pub(crate) fn claim_response_ids(calls: &mut [ToolCall]) {
    if calls.is_empty() {
        return;
    }
    let session_id = current_session_id();
    let mut ledgers = LEDGERS.lock();
    let ledger = ledgers.session(&session_id);
    for call in calls {
        call.id = ledger.claim(&call.id);
    }
}

pub fn forget_session(session_id: &str) {
    LEDGERS.lock().sessions.remove(session_id);
}

struct StreamSlot {
    call_index: Option<u32>,
    name: String,
    raw: String,
    issued: String,
    finalized: bool,
}

#[derive(Default)]
pub(crate) struct StreamCallIds {
    slots: Vec<StreamSlot>,
}

impl StreamCallIds {
    pub(crate) fn preview(&mut self, call_index: u32, name: &str, raw: &str) -> String {
        if let Some(slot) = self
            .slots
            .iter()
            .find(|slot| slot.call_index == Some(call_index) && slot.raw == raw)
        {
            return slot.issued.clone();
        }
        let issued = claim(raw);
        self.slots.push(StreamSlot {
            call_index: Some(call_index),
            name: name.to_string(),
            raw: raw.to_string(),
            issued: issued.clone(),
            finalized: false,
        });
        issued
    }

    pub(crate) fn finalize(&mut self, name: &str, raw: &str) -> String {
        if let Some(slot) = self
            .slots
            .iter_mut()
            .find(|slot| !slot.finalized && slot.raw == raw && slot.name == name)
        {
            slot.finalized = true;
            return slot.issued.clone();
        }
        let issued = claim(raw);
        self.slots.push(StreamSlot {
            call_index: None,
            name: name.to_string(),
            raw: raw.to_string(),
            issued: issued.clone(),
            finalized: true,
        });
        issued
    }

    pub(crate) fn restart(&mut self) {
        self.slots.clear();
    }
}
