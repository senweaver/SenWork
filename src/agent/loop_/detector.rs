// SPDX-License-Identifier: MIT
// Copyright (c) 2025-2026 SenWeaver
// Licensed under the MIT License.

use std::collections::HashSet;
use std::collections::VecDeque;
use std::collections::hash_map::DefaultHasher;
use std::hash::{Hash, Hasher};

#[derive(Debug, Clone)]
pub struct LoopDetectorConfig {

    pub enabled: bool,

    pub window_size: usize,

    pub max_repeats: usize,
}

impl Default for LoopDetectorConfig {
    fn default() -> Self {
        Self {
            enabled: true,
            window_size: 20,
            max_repeats: 3,
        }
    }
}

#[derive(Debug, Clone, PartialEq, Eq)]
pub enum LoopDetectionResult {

    Ok,

    Warning(String),

    Block(String),

    Break(String),
}

#[derive(Debug, Clone, Copy, Default, PartialEq, Eq)]
pub struct CallTraits {

    pub failed: bool,

    pub changed_state: bool,

    pub live: bool,
}

#[derive(Debug, Clone)]
struct ToolCallRecord {

    name: String,

    args_hash: u64,

    result_hash: u64,

    traits: CallTraits,
}

impl ToolCallRecord {
    fn is_call(&self, name: &str, args_hash: u64) -> bool {
        self.args_hash == args_hash && self.name == name
    }
}

pub(crate) fn hash_canonical_str(canonical: &str) -> u64 {
    let mut hasher = DefaultHasher::new();
    canonical.hash(&mut hasher);
    hasher.finish()
}

pub(crate) fn canonicalise_args_string(value: &serde_json::Value) -> String {
    let mut out = String::with_capacity(128);
    write_canonical(value, 0, &mut out);
    out
}

const MAX_CANON_DEPTH: usize = 96;

fn write_canonical(value: &serde_json::Value, depth: usize, out: &mut String) {
    if depth >= MAX_CANON_DEPTH {
        out.push_str("\"__sen_depth_capped__\"");
        return;
    }
    match value {
        serde_json::Value::Object(map) => {
            let mut keys: Vec<&String> = map.keys().collect();
            keys.sort_unstable();
            out.push('{');
            for (i, key) in keys.into_iter().enumerate() {
                if i > 0 {
                    out.push(',');
                }
                match serde_json::to_string(key) {
                    Ok(k) => out.push_str(&k),
                    Err(_) => out.push_str("\"\""),
                }
                out.push(':');
                if let Some(child) = map.get(key) {
                    write_canonical(child, depth + 1, out);
                } else {
                    out.push_str("null");
                }
            }
            out.push('}');
        }
        serde_json::Value::Array(arr) => {
            out.push('[');
            for (i, v) in arr.iter().enumerate() {
                if i > 0 {
                    out.push(',');
                }
                write_canonical(v, depth + 1, out);
            }
            out.push(']');
        }
        other => match serde_json::to_string(other) {
            Ok(s) => out.push_str(&s),
            Err(_) => out.push_str("null"),
        },
    }
}

fn hash_str(s: &str) -> u64 {
    let mut hasher = DefaultHasher::new();
    s.hash(&mut hasher);
    hasher.finish()
}

fn observes_changing_state(records: &[&ToolCallRecord]) -> bool {
    let mut results: HashSet<u64> = HashSet::new();
    for record in records {
        if record.traits.live {
            return true;
        }
        results.insert(record.result_hash);
    }
    results.len() > 1
}

pub struct LoopDetector {
    config: LoopDetectorConfig,
    window: VecDeque<ToolCallRecord>,
}

impl LoopDetector {
    pub fn new(config: LoopDetectorConfig) -> Self {
        Self {
            window: VecDeque::with_capacity(config.window_size),
            config,
        }
    }

    pub fn record_hashed(
        &mut self,
        name: &str,
        args_hash: u64,
        result: &str,
        traits: CallTraits,
    ) -> LoopDetectionResult {
        let record = ToolCallRecord {
            name: name.to_string(),
            args_hash,
            result_hash: hash_str(result),
            traits,
        };

        if self.window.len() >= self.config.window_size {
            self.window.pop_front();
        }
        self.window.push_back(record);

        if !self.config.enabled {
            return LoopDetectionResult::Ok;
        }

        if let Some(result) = self.detect_exact_repeat() {
            return result;
        }
        if let Some(result) = self.detect_ping_pong() {
            return result;
        }
        if let Some(result) = self.detect_no_progress() {
            return result;
        }

        LoopDetectionResult::Ok
    }

    pub fn peek_consecutive_failures_hashed(&self, name: &str, args_hash: u64) -> usize {
        if !self.config.enabled || self.window.is_empty() {
            return 0;
        }
        self.window
            .iter()
            .rev()
            .take_while(|r| r.is_call(name, args_hash) && r.traits.failed)
            .count()
    }

    pub fn peek_stale_repeats_hashed(&self, name: &str, args_hash: u64) -> usize {
        if !self.config.enabled || self.window.is_empty() {
            return 0;
        }
        let repeats = self.repeats_since_state_change(name, args_hash);
        if repeats.is_empty() || observes_changing_state(&repeats) {
            return 0;
        }
        repeats.len()
    }

    pub fn has_recent_call_hashed(&self, name: &str, args_hash: u64) -> bool {
        self.window.iter().any(|r| r.is_call(name, args_hash))
    }

    pub fn is_enabled(&self) -> bool {
        self.config.enabled
    }

    pub fn max_repeats(&self) -> usize {
        self.config.max_repeats.max(1)
    }

    pub fn reset(&mut self) {
        self.window.clear();
    }

    fn repeats_since_state_change(&self, name: &str, args_hash: u64) -> Vec<&ToolCallRecord> {
        self.window
            .iter()
            .rev()
            .take_while(|r| !r.traits.changed_state || r.is_call(name, args_hash))
            .filter(|r| r.is_call(name, args_hash))
            .collect()
    }

    fn detect_exact_repeat(&self) -> Option<LoopDetectionResult> {
        let max = self.config.max_repeats;
        if self.window.len() < max {
            return None;
        }

        let last = self.window.back()?;
        let matching = self.repeats_since_state_change(&last.name, last.args_hash);
        let count = matching.len();
        if count < max {
            return None;
        }

        if observes_changing_state(&matching) {
            return if count == max {
                Some(LoopDetectionResult::Warning(format!(
                    "Warning: tool '{}' called {} times in the recent window with identical arguments; \
                     treating it as polling for state.",
                    last.name, count
                )))
            } else if count == max + 2 {
                Some(LoopDetectionResult::Warning(format!(
                    "Warning: tool '{}' called {} times in the recent window with identical arguments \
                      - still treated as polling. Prefer one blocking wait or a longer interval over \
                     rapid polling.",
                    last.name, count
                )))
            } else {
                None
            };
        }

        if count >= max + 2 {
            Some(LoopDetectionResult::Break(format!(
                "Circuit breaker: tool '{}' called {} times with identical arguments and identical results while nothing else changed",
                last.name, count
            )))
        } else {
            Some(LoopDetectionResult::Block(format!(
                "Blocked: tool '{}' called {} times with identical arguments and identical results while nothing else changed",
                last.name, count
            )))
        }
    }

    fn detect_ping_pong(&self) -> Option<LoopDetectionResult> {
        const MIN_CYCLES: usize = 4;
        let needed = MIN_CYCLES * 2;

        if self.window.len() < needed {
            return None;
        }

        let tail: Vec<&ToolCallRecord> = self.window.iter().rev().take(needed).collect();

        let a_name = &tail[0].name;
        let a_args_hash = tail[0].args_hash;
        let b_name = &tail[1].name;
        let b_args_hash = tail[1].args_hash;

        if a_name == b_name {
            return None;
        }

        let is_ping_pong = tail.iter().enumerate().all(|(i, r)| {
            if i % 2 == 0 {
                r.is_call(a_name, a_args_hash)
            } else {
                r.is_call(b_name, b_args_hash)
            }
        });

        if !is_ping_pong {
            return None;
        }

        let mut cycles = MIN_CYCLES;
        let extended: Vec<&ToolCallRecord> = self.window.iter().rev().collect();
        for extra_pair in extended.chunks(2).skip(MIN_CYCLES) {
            if extra_pair.len() == 2
                && extra_pair[0].is_call(a_name, a_args_hash)
                && extra_pair[1].is_call(b_name, b_args_hash)
            {
                cycles += 1;
            } else {
                break;
            }
        }

        let a_calls: Vec<&ToolCallRecord> = tail.iter().copied().step_by(2).collect();
        let b_calls: Vec<&ToolCallRecord> = tail.iter().copied().skip(1).step_by(2).collect();
        if observes_changing_state(&a_calls) || observes_changing_state(&b_calls) {
            return (cycles == MIN_CYCLES).then(|| {
                LoopDetectionResult::Warning(format!(
                    "Warning: tools '{}' and '{}' have alternated with identical arguments for {} cycles; \
                     treating it as polling for state. Prefer one blocking wait or a longer interval \
                     over rapid polling.",
                    a_name, b_name, cycles
                ))
            });
        }

        if cycles >= MIN_CYCLES + 2 {
            Some(LoopDetectionResult::Break(format!(
                "Circuit breaker: tools '{}' and '{}' have been alternating with identical arguments for {} cycles",
                a_name, b_name, cycles
            )))
        } else if cycles > MIN_CYCLES {
            Some(LoopDetectionResult::Block(format!(
                "Blocked: tools '{}' and '{}' have been alternating with identical arguments for {} cycles",
                a_name, b_name, cycles
            )))
        } else {
            Some(LoopDetectionResult::Warning(format!(
                "Warning: tools '{}' and '{}' appear to be alternating with identical arguments ({} cycles). \
                 Consider a different strategy.",
                a_name, b_name, cycles
            )))
        }
    }

    fn detect_no_progress(&self) -> Option<LoopDetectionResult> {
        const MIN_CALLS: usize = 5;

        if self.window.len() < MIN_CALLS {
            return None;
        }

        let last = self.window.back()?;
        if last.traits.changed_state {
            return None;
        }
        let same_tool_same_result: Vec<&ToolCallRecord> = self
            .window
            .iter()
            .rev()
            .take_while(|r| {
                r.name == last.name
                    && r.result_hash == last.result_hash
                    && !r.traits.changed_state
            })
            .collect();

        let count = same_tool_same_result.len();
        if count < MIN_CALLS {
            return None;
        }

        let unique_args: HashSet<u64> = same_tool_same_result.iter().map(|r| r.args_hash).collect();
        if unique_args.len() < 2 {

            return None;
        }

        if count >= MIN_CALLS + 2 {
            Some(LoopDetectionResult::Break(format!(
                "Circuit breaker: tool '{}' called {} times with different arguments but identical results  - no progress",
                last.name, count
            )))
        } else if count > MIN_CALLS {
            Some(LoopDetectionResult::Block(format!(
                "Blocked: tool '{}' called {} times with different arguments but identical results",
                last.name, count
            )))
        } else {
            Some(LoopDetectionResult::Warning(format!(
                "Warning: tool '{}' called {} times with different arguments but identical results. \
                 The current approach may not be making progress.",
                last.name, count
            )))
        }
    }
}
