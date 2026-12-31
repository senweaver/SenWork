// SPDX-License-Identifier: MIT
// Copyright (c) 2025-2026 SenWeaver
// Licensed under the MIT License.

use std::collections::VecDeque;

const HEAD_CAPTURE_BYTES: usize = 256 * 1024;
const TAIL_CAPTURE_BYTES: usize = 768 * 1024;
const MAX_SEGMENT_BYTES: usize = 64 * 1024;

const UTF8_BOM: &[u8] = &[0xEF, 0xBB, 0xBF];

#[derive(Debug, Clone, Default)]
pub(crate) struct CapturedText {
    pub(crate) text: String,
    pub(crate) omitted_bytes: u64,
}

impl CapturedText {
    pub(crate) fn truncated(&self) -> bool {
        self.omitted_bytes > 0
    }
}

pub(crate) struct OutputCapture {
    head: String,
    head_cap: usize,
    head_closed: bool,
    tail: VecDeque<String>,
    tail_bytes: usize,
    tail_cap: usize,
    omitted_bytes: u64,
}

impl Default for OutputCapture {
    fn default() -> Self {
        Self::new()
    }
}

impl OutputCapture {
    pub(crate) fn new() -> Self {
        Self {
            head: String::new(),
            head_cap: HEAD_CAPTURE_BYTES,
            head_closed: false,
            tail: VecDeque::new(),
            tail_bytes: 0,
            tail_cap: TAIL_CAPTURE_BYTES,
            omitted_bytes: 0,
        }
    }

    pub(crate) fn push_line(&mut self, line: &str) {
        let collapsed = collapse_carriage_returns(line);
        self.push(&collapsed);
    }

    fn push(&mut self, text: &str) {
        if text.is_empty() {
            return;
        }
        let mut rest = text;
        if !self.head_closed {
            let room = self.head_cap.saturating_sub(self.head.len());
            if rest.len() <= room {
                self.head.push_str(rest);
                return;
            }
            let cut = crate::util::floor_char_boundary(rest, room);
            self.head.push_str(&rest[..cut]);
            self.head_closed = true;
            rest = &rest[cut..];
        }
        if rest.is_empty() {
            return;
        }
        self.tail.push_back(rest.to_string());
        self.tail_bytes += rest.len();
        while self.tail_bytes > self.tail_cap {
            let excess = self.tail_bytes - self.tail_cap;
            let Some(front) = self.tail.front_mut() else {
                break;
            };
            if front.len() <= excess {
                self.tail_bytes -= front.len();
                self.omitted_bytes = self.omitted_bytes.saturating_add(front.len() as u64);
                self.tail.pop_front();
            } else {
                let cut = crate::util::ceil_char_boundary(front, excess);
                front.drain(..cut);
                self.tail_bytes -= cut;
                self.omitted_bytes = self.omitted_bytes.saturating_add(cut as u64);
            }
        }
    }

    pub(crate) fn snapshot(&self) -> CapturedText {
        let mut text = String::with_capacity(self.head.len() + self.tail_bytes + 64);
        text.push_str(&self.head);
        if self.omitted_bytes > 0 {
            if !text.is_empty() && !text.ends_with('\n') {
                text.push('\n');
            }
            text.push_str(&omission_marker(self.omitted_bytes));
            text.push('\n');
        }
        for segment in &self.tail {
            text.push_str(segment);
        }
        CapturedText {
            text,
            omitted_bytes: self.omitted_bytes,
        }
    }
}

pub(crate) fn omission_marker(bytes: u64) -> String {
    format!("... [{bytes} bytes omitted] ...")
}

pub(crate) fn collapse_carriage_returns(line: &str) -> std::borrow::Cow<'_, str> {
    if !line.contains('\r') {
        return std::borrow::Cow::Borrowed(line);
    }
    let (body, newline) = match line.strip_suffix('\n') {
        Some(stripped) => (stripped.strip_suffix('\r').unwrap_or(stripped), "\n"),
        None => (line, ""),
    };
    let trimmed = body.trim_end_matches('\r');
    let visible = match trimmed.rfind('\r') {
        Some(idx) => &trimmed[idx + 1..],
        None => trimmed,
    };
    std::borrow::Cow::Owned(format!("{visible}{newline}"))
}

pub(crate) fn utf8_safe_cut(bytes: &[u8], max: usize) -> usize {
    if bytes.len() <= max {
        return bytes.len();
    }
    match std::str::from_utf8(&bytes[..max]) {
        Ok(_) => max,
        Err(err) if err.error_len().is_none() && err.valid_up_to() > 0 => err.valid_up_to(),
        Err(_) => max,
    }
}

pub(crate) struct LineSplitter {
    pending: Vec<u8>,
}

impl Default for LineSplitter {
    fn default() -> Self {
        Self::new()
    }
}

impl LineSplitter {
    pub(crate) fn new() -> Self {
        Self {
            pending: Vec::new(),
        }
    }

    pub(crate) fn push(&mut self, data: &[u8], mut emit: impl FnMut(&[u8])) {
        if data.is_empty() {
            return;
        }
        self.pending.extend_from_slice(data);
        let mut start = 0usize;
        while let Some(pos) = memchr::memchr(b'\n', &self.pending[start..]) {
            let end = start + pos + 1;
            emit_bounded(&self.pending[start..end], &mut emit);
            start = end;
        }
        if start > 0 {
            self.pending.drain(..start);
        }
        while self.pending.len() > MAX_SEGMENT_BYTES {
            let cut = utf8_safe_cut(&self.pending, MAX_SEGMENT_BYTES);
            emit(&self.pending[..cut]);
            self.pending.drain(..cut);
        }
    }

    pub(crate) fn finish(&mut self, mut emit: impl FnMut(&[u8])) {
        if !self.pending.is_empty() {
            let rest = std::mem::take(&mut self.pending);
            emit_bounded(&rest, &mut emit);
        }
    }
}

fn emit_bounded(mut segment: &[u8], emit: &mut impl FnMut(&[u8])) {
    while segment.len() > MAX_SEGMENT_BYTES {
        let cut = utf8_safe_cut(segment, MAX_SEGMENT_BYTES);
        emit(&segment[..cut]);
        segment = &segment[cut..];
    }
    if !segment.is_empty() {
        emit(segment);
    }
}

pub(crate) struct StreamDecoder {
    at_start: bool,
}

impl Default for StreamDecoder {
    fn default() -> Self {
        Self::new()
    }
}

impl StreamDecoder {
    pub(crate) fn new() -> Self {
        Self { at_start: true }
    }

    pub(crate) fn decode(&mut self, segment: &[u8]) -> String {
        let bytes = if self.at_start {
            self.at_start = false;
            segment.strip_prefix(UTF8_BOM).unwrap_or(segment)
        } else {
            segment
        };
        decode_segment(bytes)
    }
}

pub(crate) fn decode_segment(bytes: &[u8]) -> String {
    if bytes.is_empty() {
        return String::new();
    }
    crate::util::decode_subprocess_bytes(bytes)
}
