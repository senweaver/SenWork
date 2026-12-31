// SPDX-License-Identifier: MIT
// Copyright (c) 2025-2026 SenWeaver
// Licensed under the MIT License.

use std::collections::{HashMap, VecDeque};
use std::sync::LazyLock;

use parking_lot::Mutex;
use tokio::sync::mpsc::Sender;
use tokio::sync::mpsc::error::TrySendError;

use crate::agent::loop_::{DraftEvent, ToolOutputStream};

const MAX_FORWARDED_BYTES_PER_CALL: usize = 4 * 1024 * 1024;
const MAX_PENDING_BYTES_PER_CALL: usize = 512 * 1024;
const MAX_TRACKED_CALLS: usize = 1024;
const LIVE_OUTPUT_CAP_NOTICE: &str =
    "\n[live output limit reached; the complete output is available in the tool result]\n";

#[derive(Default)]
struct CallOutputState {
    forwarded_bytes: usize,
    pending_bytes: usize,
    pending: VecDeque<(ToolOutputStream, String)>,
    capped: bool,
}

impl CallOutputState {
    fn enqueue(&mut self, stream: ToolOutputStream, text: &str) {
        self.pending_bytes += text.len();
        match self.pending.back_mut() {
            Some((tail_stream, tail_text)) if *tail_stream == stream => tail_text.push_str(text),
            _ => self.pending.push_back((stream, text.to_string())),
        }
        while self.pending_bytes > MAX_PENDING_BYTES_PER_CALL && self.pending.len() > 1 {
            match self.pending.pop_front() {
                Some((_, dropped)) => {
                    self.pending_bytes = self.pending_bytes.saturating_sub(dropped.len());
                }
                None => break,
            }
        }
    }

    fn flush(&mut self, tx: &Sender<DraftEvent>, tool_call_id: &str) {
        while let Some((stream, text)) = self.pending.pop_front() {
            let len = text.len();
            match tx.try_send(DraftEvent::ToolOutputDelta {
                tool_call_id: tool_call_id.to_string(),
                stream,
                text,
            }) {
                Ok(()) => {
                    self.pending_bytes = self.pending_bytes.saturating_sub(len);
                    self.forwarded_bytes += len;
                }
                Err(TrySendError::Full(DraftEvent::ToolOutputDelta { stream, text, .. })) => {
                    self.pending.push_front((stream, text));
                    break;
                }
                Err(TrySendError::Full(_)) => break,
                Err(TrySendError::Closed(_)) => {
                    self.pending.clear();
                    self.pending_bytes = 0;
                    break;
                }
            }
        }
    }
}

static CALL_OUTPUT: LazyLock<Mutex<HashMap<String, CallOutputState>>> =
    LazyLock::new(|| Mutex::new(HashMap::new()));

fn char_floor(text: &str, max_bytes: usize) -> &str {
    if text.len() <= max_bytes {
        return text;
    }
    let mut end = max_bytes;
    while end > 0 && !text.is_char_boundary(end) {
        end -= 1;
    }
    &text[..end]
}

#[derive(Clone)]
pub struct LiveOutputSink {
    tool_call_id: String,
    tx: Sender<DraftEvent>,
}

impl LiveOutputSink {
    pub fn capture() -> Option<Self> {
        let tool_call_id =
            crate::agent::loop_::current_tool_call_id().filter(|id| !id.is_empty())?;
        let tx = crate::agent::loop_::take_parent_draft_channel()?;
        Some(Self { tool_call_id, tx })
    }

    pub fn emit(&self, stream: &str, text: &str) {
        emit_for_call(&self.tool_call_id, &self.tx, stream, text);
    }
}

fn emit_for_call(tool_call_id: &str, tx: &Sender<DraftEvent>, stream: &str, text: &str) {
    if text.is_empty() {
        return;
    }
    let tool_call_id = tool_call_id.to_string();
    let stream = ToolOutputStream::parse(stream);
    let mut calls = CALL_OUTPUT.lock();
    if calls.len() >= MAX_TRACKED_CALLS && !calls.contains_key(&tool_call_id) {
        calls.retain(|_, state| !state.pending.is_empty());
        if calls.len() >= MAX_TRACKED_CALLS {
            calls.clear();
        }
    }
    let state = calls.entry(tool_call_id.clone()).or_default();
    if state.capped {
        return;
    }
    let budget =
        MAX_FORWARDED_BYTES_PER_CALL.saturating_sub(state.forwarded_bytes + state.pending_bytes);
    let chunk = char_floor(text, budget);
    if !chunk.is_empty() {
        state.enqueue(stream, chunk);
    }
    if chunk.len() < text.len() {
        state.capped = true;
        state.enqueue(stream, LIVE_OUTPUT_CAP_NOTICE);
    }
    state.flush(tx, &tool_call_id);
}

pub(crate) fn finish_tool_output(tool_call_id: &str, tx: Option<&Sender<DraftEvent>>) {
    let Some(mut state) = CALL_OUTPUT.lock().remove(tool_call_id) else {
        return;
    };
    if let Some(tx) = tx {
        state.flush(tx, tool_call_id);
    }
}
