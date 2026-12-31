// SPDX-License-Identifier: MIT
// Copyright (c) 2025-2026 SenWeaver
// Licensed under the MIT License.

pub struct LineIndex {
    starts: Vec<usize>,
    len: usize,
}

impl LineIndex {
    pub fn new(text: &str) -> Self {
        let bytes = text.as_bytes();
        let mut starts = Vec::with_capacity(bytes.len() / 40 + 1);
        starts.push(0);
        starts.extend(memchr::memchr_iter(b'\n', bytes).map(|pos| pos + 1));
        Self {
            starts,
            len: bytes.len(),
        }
    }

    pub fn line_count(&self) -> usize {
        match self.starts.last() {
            Some(&last) if self.len > 0 && last == self.len => self.starts.len() - 1,
            _ => self.starts.len(),
        }
    }

    pub fn line_of(&self, offset: usize) -> usize {
        let offset = offset.min(self.len);
        self.starts.partition_point(|&start| start <= offset)
    }

    pub fn line_start(&self, line: usize) -> usize {
        self.starts
            .get(line.saturating_sub(1))
            .copied()
            .unwrap_or(self.len)
    }

    pub fn line_end(&self, line: usize) -> usize {
        match self.starts.get(line) {
            Some(next) => next - 1,
            None => self.len,
        }
    }

    pub fn has_newline(&self, line: usize) -> bool {
        line >= 1 && line < self.starts.len()
    }

    pub fn line_text<'a>(&self, text: &'a str, line: usize) -> &'a str {
        let start = self.line_start(line).min(text.len());
        let end = self.line_end(line).clamp(start, text.len());
        text[start..end].trim_end_matches('\r')
    }
}
