// SPDX-License-Identifier: MIT
// Copyright (c) 2025-2026 SenWeaver
// Licensed under the MIT License.

use std::ops::Range;

use super::parse::{Hunk, HunkLine};

#[derive(Debug, Clone, Copy, PartialEq, Eq)]
pub(super) enum Tier {
    Exact,
    TrailingWhitespace,
    Indentation,
    Normalized,
}

const TIERS: [Tier; 4] = [
    Tier::Exact,
    Tier::TrailingWhitespace,
    Tier::Indentation,
    Tier::Normalized,
];

const MAX_REPORTED_CANDIDATES: usize = 64;

impl Tier {
    fn reindents(self) -> bool {
        matches!(self, Tier::Indentation | Tier::Normalized)
    }

    pub(super) fn describe(self) -> &'static str {
        match self {
            Tier::Exact => "exactly",
            Tier::TrailingWhitespace => "only after ignoring trailing whitespace",
            Tier::Indentation => {
                "only after ignoring indentation; its added lines were re-indented to match the file"
            }
            Tier::Normalized => {
                "only after normalizing whitespace and typographic punctuation; its added lines were \
                 re-indented to match the file"
            }
        }
    }
}

pub(super) struct Placement {
    pub line: usize,
    pub tier: Tier,
    pub stated: Option<usize>,
    pub offset: Option<isize>,
}

pub(super) enum HunkFailure {
    NotFound(String),
    Ambiguous(String),
}

impl HunkFailure {
    pub(super) fn message(&self) -> &str {
        match self {
            HunkFailure::NotFound(message) | HunkFailure::Ambiguous(message) => message,
        }
    }

    pub(super) fn is_not_found(&self) -> bool {
        matches!(self, HunkFailure::NotFound(_))
    }
}

fn line_content(line: &str) -> &str {
    match line.strip_suffix('\n') {
        Some(body) => body.strip_suffix('\r').unwrap_or(body),
        None => line,
    }
}

fn indent_width(line: &str) -> usize {
    let mut width = 0usize;
    for c in line.chars() {
        match c {
            ' ' => width += 1,
            '\t' => width += 4 - width % 4,
            _ => break,
        }
    }
    width
}

fn fold_char(c: char) -> char {
    match c {
        '\u{2010}'..='\u{2015}' | '\u{2212}' => '-',
        '\u{2018}' | '\u{2019}' | '\u{201A}' | '\u{201B}' | '\u{2032}' => '\'',
        '\u{201C}' | '\u{201D}' | '\u{201E}' | '\u{201F}' | '\u{2033}' => '"',
        '\u{2026}' => '.',
        c if c.is_whitespace() => ' ',
        c => c,
    }
}

struct NormalizedChars<'a> {
    inner: std::iter::Peekable<std::str::Chars<'a>>,
}

impl Iterator for NormalizedChars<'_> {
    type Item = char;

    fn next(&mut self) -> Option<char> {
        let c = fold_char(self.inner.next()?);
        if c == ' ' {
            while self.inner.peek().is_some_and(|n| fold_char(*n) == ' ') {
                self.inner.next();
            }
        }
        Some(c)
    }
}

fn normalized_eq(a: &str, b: &str) -> bool {
    let mut left = NormalizedChars {
        inner: a.chars().peekable(),
    };
    let mut right = NormalizedChars {
        inner: b.chars().peekable(),
    };
    loop {
        match (left.next(), right.next()) {
            (None, None) => return true,
            (Some(x), Some(y)) if x == y => {}
            _ => return false,
        }
    }
}

fn line_matches(actual: &str, expected: &str, tier: Tier) -> bool {
    match tier {
        Tier::Exact => actual == expected,
        Tier::TrailingWhitespace => actual.trim_end() == expected.trim_end(),
        Tier::Indentation => actual.trim() == expected.trim(),
        Tier::Normalized => normalized_eq(actual.trim(), expected.trim()),
    }
}

fn reindent_line(text: &str, delta: isize, use_tabs: bool) -> String {
    if text.trim().is_empty() {
        return String::new();
    }
    let body = text.trim_start_matches([' ', '\t']);
    let width = (indent_width(text) as isize + delta).max(0) as usize;
    let mut out = if use_tabs {
        let mut indent = "\t".repeat(width / 4);
        indent.push_str(&" ".repeat(width % 4));
        indent
    } else {
        " ".repeat(width)
    };
    out.push_str(body);
    out
}

fn show(text: &str) -> String {
    const MAX: usize = 160;
    if text.len() <= MAX {
        format!("{text:?}")
    } else {
        format!("{:?}...", crate::util::truncate_str_bytes(text, MAX))
    }
}

pub(super) fn matches_whole(text: &str, expected: &[String]) -> bool {
    let lines: Vec<&str> = text.split_inclusive('\n').map(line_content).collect();
    lines.len() == expected.len()
        && lines
            .iter()
            .zip(expected)
            .all(|(actual, wanted)| actual.trim_end() == wanted.trim_end())
}

#[derive(Clone)]
pub(super) struct Document {
    lines: Vec<String>,
    eol: &'static str,
    use_tabs: bool,
    original_final_newline: bool,
    original_empty: bool,
    cursor: usize,
    overlap_from: usize,
    last_start: usize,
    delta: isize,
    drift: isize,
    applied: Vec<Range<usize>>,
    eof_flags: Option<(bool, bool)>,
}

impl Document {
    pub(super) fn new(text: &str) -> Self {
        let lines: Vec<String> = text.split_inclusive('\n').map(str::to_string).collect();
        let crlf = text.matches("\r\n").count();
        let lf = text.bytes().filter(|b| *b == b'\n').count().saturating_sub(crlf);
        let mut tab_indented = 0usize;
        let mut space_indented = 0usize;
        for line in &lines {
            match line.as_bytes().first() {
                Some(b'\t') => tab_indented += 1,
                Some(b' ') if !line.trim().is_empty() => space_indented += 1,
                _ => {}
            }
        }
        Self {
            lines,
            eol: if crlf > lf { "\r\n" } else { "\n" },
            use_tabs: tab_indented > space_indented,
            original_final_newline: text.ends_with('\n'),
            original_empty: text.is_empty(),
            cursor: 0,
            overlap_from: 0,
            last_start: 0,
            delta: 0,
            drift: 0,
            applied: Vec::new(),
            eof_flags: None,
        }
    }

    fn content(&self, idx: usize) -> &str {
        line_content(&self.lines[idx])
    }

    fn overlaps_applied(&self, pos: usize, len: usize) -> bool {
        self.applied
            .iter()
            .any(|range| range.start < pos + len && pos < range.end)
    }

    fn expected_index(&self, hunk: &Hunk, stated: usize) -> usize {
        let base = if hunk.old_lines().is_empty() {
            stated as isize
        } else {
            stated.max(1) as isize - 1
        };
        (base + self.delta).max(0) as usize
    }

    fn matches_at(&self, pos: usize, old: &[&str], tier: Tier) -> Option<isize> {
        if pos + old.len() > self.lines.len() {
            return None;
        }
        for (offset, expected) in old.iter().enumerate() {
            if !line_matches(self.content(pos + offset), expected, tier) {
                return None;
            }
        }
        if !tier.reindents() {
            return Some(0);
        }
        let mut delta: Option<isize> = None;
        for (offset, expected) in old.iter().enumerate() {
            let actual = self.content(pos + offset);
            if actual.trim().is_empty() || expected.trim().is_empty() {
                continue;
            }
            let current = indent_width(actual) as isize - indent_width(expected) as isize;
            match delta {
                None => delta = Some(current),
                Some(previous) if previous == current => {}
                Some(_) => return None,
            }
        }
        delta
    }

    fn find_starts(
        &self,
        old: &[&str],
        tier: Tier,
        lo: usize,
        hi: usize,
        skip_applied: bool,
    ) -> Vec<(usize, isize)> {
        let len = self.lines.len();
        if old.len() > len {
            return Vec::new();
        }
        let hi = hi.min(len - old.len() + 1);
        let mut hits = Vec::new();
        for pos in lo..hi {
            if skip_applied && self.overlaps_applied(pos, old.len()) {
                continue;
            }
            if let Some(delta) = self.matches_at(pos, old, tier) {
                hits.push((pos, delta));
                if hits.len() >= MAX_REPORTED_CANDIDATES {
                    break;
                }
            }
        }
        hits
    }

    fn region_uses_tabs(&self, pos: usize, old_len: usize) -> bool {
        for idx in pos..(pos + old_len).min(self.lines.len()) {
            let line = self.content(idx);
            if line.trim().is_empty() {
                continue;
            }
            match line.as_bytes().first() {
                Some(b'\t') => return true,
                Some(b' ') => return false,
                _ => {}
            }
        }
        self.use_tabs
    }

    fn find_header(&self, header: &str, lo: usize, hi: usize) -> Vec<usize> {
        let wanted = header.trim();
        if wanted.is_empty() {
            return Vec::new();
        }
        let hi = hi.min(self.lines.len());
        let tiers: [&dyn Fn(&str) -> bool; 4] = [
            &|line: &str| line.trim() == wanted,
            &|line: &str| normalized_eq(line.trim(), wanted),
            &|line: &str| line.trim_start().starts_with(wanted),
            &|line: &str| {
                let folded: String = line.trim().chars().map(fold_char).collect();
                let target: String = wanted.chars().map(fold_char).collect();
                folded.starts_with(&target)
            },
        ];
        for test in tiers {
            let hits: Vec<usize> = (lo..hi).filter(|idx| test(self.content(*idx))).collect();
            if !hits.is_empty() {
                return hits;
            }
        }
        Vec::new()
    }

    fn scope_end(&self, header_idx: usize) -> usize {
        let header_indent = indent_width(self.content(header_idx));
        for idx in header_idx + 1..self.lines.len() {
            let line = self.content(idx);
            if line.trim().is_empty() {
                continue;
            }
            if indent_width(line) <= header_indent {
                let trimmed = line.trim();
                let closer = trimmed.starts_with(['}', ')', ']']);
                let reopens = trimmed.ends_with(['{', ':', '(', '[']);
                if trimmed == "{" || (closer && reopens) {
                    continue;
                }
                let closes = closer || trimmed == "end" || trimmed.starts_with("end ");
                return if closes { idx + 1 } else { idx };
            }
        }
        self.lines.len()
    }

    fn header_bases(&self, headers: &[String]) -> Vec<(usize, usize)> {
        let len = self.lines.len();
        let mut bases: Vec<(usize, usize)> = vec![(self.cursor.min(len), len)];
        for (depth, header) in headers.iter().enumerate() {
            let mut next: Vec<(usize, usize)> = Vec::new();
            for &(from, to) in &bases {
                let mut found = self.find_header(header, from, to);
                if found.is_empty() && to < len {
                    found = self.find_header(header, from, len);
                }
                if found.is_empty() && depth == 0 && from > 0 {
                    found = self.find_header(header, 0, len);
                }
                for idx in found {
                    let pair = (idx + 1, self.scope_end(idx).max(idx + 1));
                    if !next.contains(&pair) {
                        next.push(pair);
                    }
                }
            }
            if next.is_empty() {
                return Vec::new();
            }
            bases = next;
        }
        bases
    }

    fn label(hunk: &Hunk) -> String {
        match hunk.old_start {
            Some(start) => format!("hunk {} (stated at line {start})", hunk.ordinal),
            None => format!("hunk {}", hunk.ordinal),
        }
    }

    fn ambiguous(hunk: &Hunk, hits: &[(usize, isize)], scope: &str) -> HunkFailure {
        let shown: Vec<String> = hits.iter().take(12).map(|(pos, _)| (pos + 1).to_string()).collect();
        let count = if hits.len() >= MAX_REPORTED_CANDIDATES {
            format!("{MAX_REPORTED_CANDIDATES}+")
        } else {
            hits.len().to_string()
        };
        HunkFailure::Ambiguous(format!(
            "{}: its context matches {count} locations{scope} (starting at lines {}); add more \
             unchanged lines before/after the change (or an @@ line naming the enclosing \
             function/class) so it matches exactly one location",
            Self::label(hunk),
            shown.join(", ")
        ))
    }

    pub(super) fn apply(&mut self, hunk: &Hunk) -> Result<Placement, HunkFailure> {
        let old = hunk.old_lines();
        if old.is_empty() {
            return self.apply_insertion(hunk);
        }
        let len = self.lines.len();
        if hunk.eof && len >= old.len() && !self.overlaps_applied(len - old.len(), old.len()) {
            let pos = len - old.len();
            for tier in TIERS {
                if let Some(delta) = self.matches_at(pos, &old, tier) {
                    return Ok(self.commit(hunk, pos, tier, delta));
                }
            }
        }
        if let Some(stated) = hunk.old_start {
            let expected = self.expected_index(hunk, stated);
            let mut anchors = vec![expected];
            let shifted = expected as isize + self.drift;
            if self.drift != 0 && shifted >= 0 {
                anchors.push(shifted as usize);
            }
            for tier in TIERS {
                let hits: Vec<(usize, isize)> = anchors
                    .iter()
                    .filter(|pos| !self.overlaps_applied(**pos, old.len()))
                    .filter_map(|pos| self.matches_at(*pos, &old, tier).map(|d| (*pos, d)))
                    .collect();
                match hits.len() {
                    0 => continue,
                    1 => return Ok(self.commit(hunk, hits[0].0, tier, hits[0].1)),
                    _ => break,
                }
            }
        }
        if !hunk.headers.is_empty() {
            let bases = self.header_bases(&hunk.headers);
            if !bases.is_empty() {
                for scoped in [true, false] {
                    for tier in TIERS {
                        let mut hits: Vec<(usize, isize)> = Vec::new();
                        for &(from, to) in &bases {
                            let end = if scoped { to } else { len };
                            if end < from + old.len() {
                                continue;
                            }
                            for hit in self.find_starts(&old, tier, from, end - old.len() + 1, true)
                            {
                                if !hits.iter().any(|existing| existing.0 == hit.0) {
                                    hits.push(hit);
                                }
                            }
                        }
                        match hits.len() {
                            0 => continue,
                            1 => return Ok(self.commit(hunk, hits[0].0, tier, hits[0].1)),
                            _ => {
                                return Err(Self::ambiguous(
                                    hunk,
                                    &hits,
                                    " after its @@ context line",
                                ));
                            }
                        }
                    }
                }
            }
        }
        let cursor = self.cursor.min(len);
        let overlap_from = self.overlap_from.min(cursor);
        for tier in TIERS {
            for (lo, hi) in [(cursor, len), (overlap_from, cursor)] {
                if lo >= hi {
                    continue;
                }
                let hits = self.find_starts(&old, tier, lo, hi, true);
                match hits.len() {
                    0 => continue,
                    1 => return Ok(self.commit(hunk, hits[0].0, tier, hits[0].1)),
                    _ => return Err(Self::ambiguous(hunk, &hits, "")),
                }
            }
        }
        if overlap_from > 0 {
            for tier in TIERS {
                let hits = self.find_starts(&old, tier, 0, overlap_from, true);
                match hits.len() {
                    0 => continue,
                    1 => return Ok(self.commit(hunk, hits[0].0, tier, hits[0].1)),
                    _ => return Err(Self::ambiguous(hunk, &hits, " before the previous hunk")),
                }
            }
        }
        Err(self.not_found(hunk, &old))
    }

    pub(super) fn apply_relaxed(&mut self, hunk: &Hunk) -> Result<Option<Placement>, HunkFailure> {
        let old = hunk.old_lines();
        if old.iter().all(|line| line.trim().is_empty()) {
            return Ok(None);
        }
        let len = self.lines.len();
        let pivot = self.last_start.min(len);
        let zones = [
            (
                pivot,
                len,
                " at or after the previous hunk (line numbers as of the file with the earlier \
                 hunks applied)",
            ),
            (
                0,
                pivot,
                " before the previous hunk (line numbers as of the file with the earlier hunks \
                 applied)",
            ),
        ];
        for (lo, hi, scope) in zones {
            if lo >= hi {
                continue;
            }
            for tier in TIERS {
                let hits = self.find_starts(&old, tier, lo, hi, false);
                match hits.len() {
                    0 => continue,
                    1 => return Ok(Some(self.commit(hunk, hits[0].0, tier, hits[0].1))),
                    _ => return Err(Self::ambiguous(hunk, &hits, scope)),
                }
            }
        }
        Ok(None)
    }

    fn apply_insertion(&mut self, hunk: &Hunk) -> Result<Placement, HunkFailure> {
        let len = self.lines.len();
        if !hunk.headers.is_empty() {
            let bases = self.header_bases(&hunk.headers);
            return match bases.len() {
                1 => Ok(self.commit(hunk, bases[0].0, Tier::Exact, 0)),
                0 => Err(HunkFailure::NotFound(format!(
                    "{}: could not find its @@ context line `{}` in the file",
                    Self::label(hunk),
                    hunk.headers.join(" > ")
                ))),
                _ => {
                    let lines: Vec<String> = bases.iter().take(12).map(|(pos, _)| pos.to_string()).collect();
                    Err(HunkFailure::Ambiguous(format!(
                        "{}: its @@ context line `{}` matches {} lines ({}); make it more specific \
                         or add unchanged context lines",
                        Self::label(hunk),
                        hunk.headers.join(" > "),
                        bases.len(),
                        lines.join(", ")
                    )))
                }
            };
        }
        let pos = match hunk.old_start {
            Some(stated) if !hunk.eof => {
                let idx = self.expected_index(hunk, stated);
                if idx > len {
                    return Err(HunkFailure::NotFound(format!(
                        "{}: it inserts after line {stated} but the file has only {len} lines; \
                         include a few unchanged context lines so the location can be verified",
                        Self::label(hunk)
                    )));
                }
                idx
            }
            _ => len,
        };
        if self
            .applied
            .iter()
            .any(|range| range.start < pos && pos < range.end)
        {
            return Err(HunkFailure::NotFound(format!(
                "{}: its insertion point falls inside another hunk's change; include unchanged \
                 context lines so the location can be verified",
                Self::label(hunk)
            )));
        }
        Ok(self.commit(hunk, pos, Tier::Exact, 0))
    }

    fn commit(&mut self, hunk: &Hunk, pos: usize, tier: Tier, indent_delta: isize) -> Placement {
        let expected = hunk.old_start.map(|stated| self.expected_index(hunk, stated));
        let old_total = self.lines.len();
        let old_len = hunk.old_lines().len();
        let reindent = tier.reindents();
        let use_tabs = reindent && self.region_uses_tabs(pos, old_len);
        let mut replacement: Vec<String> = Vec::with_capacity(hunk.lines.len());
        let mut cursor = pos;
        for line in &hunk.lines {
            match line {
                HunkLine::Context(_) => {
                    replacement.push(self.lines[cursor].clone());
                    cursor += 1;
                }
                HunkLine::Remove(_) => cursor += 1,
                HunkLine::Add(text) => {
                    let body = if reindent {
                        reindent_line(text, indent_delta, use_tabs)
                    } else {
                        text.clone()
                    };
                    replacement.push(format!("{body}{}", self.eol));
                }
            }
        }
        let inserted = replacement.len();
        let lead = hunk
            .lines
            .iter()
            .take_while(|line| matches!(line, HunkLine::Context(_)))
            .count();
        let trail = hunk
            .lines
            .iter()
            .rev()
            .take_while(|line| matches!(line, HunkLine::Context(_)))
            .count()
            .min(inserted - lead);
        let shift = inserted as isize - (cursor - pos) as isize;
        let touches_eof = cursor == old_total;
        self.lines.splice(pos..cursor, replacement);
        let replaced = pos + lead..cursor - trail;
        let mut changed = pos + lead..pos + inserted - trail;
        self.applied.retain_mut(|range| {
            if range.end <= replaced.start {
                return true;
            }
            if range.start >= replaced.end {
                range.start = (range.start as isize + shift) as usize;
                range.end = (range.end as isize + shift) as usize;
                return true;
            }
            changed.start = changed.start.min(range.start);
            if range.end > replaced.end {
                changed.end = changed.end.max((range.end as isize + shift) as usize);
            }
            false
        });
        self.applied.push(changed);
        self.overlap_from = pos + inserted - trail;
        self.last_start = pos;
        self.cursor = pos + inserted;
        self.delta += shift;
        if touches_eof {
            self.eof_flags = Some((hunk.old_no_newline, hunk.new_no_newline));
        }
        let offset = expected.map(|e| pos as isize - e as isize);
        if let Some(found_offset) = offset {
            self.drift = found_offset;
        }
        Placement {
            line: pos + 1,
            tier,
            stated: hunk.old_start,
            offset,
        }
    }

    fn already_applied(&self, hunk: &Hunk) -> Option<usize> {
        let new = hunk.new_lines();
        if new.is_empty() || new == hunk.old_lines() {
            return None;
        }
        let len = self.lines.len();
        if new.len() > len {
            return None;
        }
        (0..=len - new.len())
            .find(|pos| self.matches_at(*pos, &new, Tier::TrailingWhitespace).is_some())
            .map(|pos| pos + 1)
    }

    fn closest(&self, old: &[&str], target: usize) -> Option<(usize, usize, usize)> {
        let len = self.lines.len();
        if old.is_empty() || len == 0 {
            return None;
        }
        let span = old.len().min(len);
        let last_start = len - span;
        let positions: Vec<usize> = if len.saturating_mul(span) <= 20_000_000 {
            (0..=last_start).collect()
        } else {
            let Some((anchor_idx, anchor)) = old
                .iter()
                .enumerate()
                .take(span)
                .find(|(_, line)| !line.trim().is_empty())
            else {
                return None;
            };
            let anchor = anchor.trim();
            (0..len)
                .filter(|idx| self.content(*idx).trim() == anchor)
                .filter_map(|idx| idx.checked_sub(anchor_idx))
                .filter(|pos| *pos <= last_start)
                .collect()
        };
        let mut best: Option<(usize, usize, usize)> = None;
        for pos in positions {
            let mut score = 0usize;
            let mut mismatch: Option<usize> = None;
            for (offset, expected) in old.iter().enumerate().take(span) {
                if self.content(pos + offset).trim() == expected.trim() {
                    if !expected.trim().is_empty() {
                        score += 1;
                    }
                } else if mismatch.is_none() {
                    mismatch = Some(offset);
                }
            }
            if score == 0 {
                continue;
            }
            let mismatch = mismatch.unwrap_or(span);
            let better = match best {
                None => true,
                Some((best_pos, best_score, _)) => {
                    score > best_score
                        || (score == best_score && pos.abs_diff(target) < best_pos.abs_diff(target))
                }
            };
            if better {
                best = Some((pos, score, mismatch));
            }
        }
        best
    }

    fn not_found(&self, hunk: &Hunk, old: &[&str]) -> HunkFailure {
        let label = Self::label(hunk);
        if let Some(line) = self.already_applied(hunk) {
            return HunkFailure::NotFound(format!(
                "{label}: its context/removed lines are not in the file but its resulting lines \
                 already are (starting at line {line}); the change appears to be applied already — \
                 re-read the file and drop this hunk"
            ));
        }
        if old.len() > self.lines.len() {
            return HunkFailure::NotFound(format!(
                "{label}: it has {} context/removed lines but the file has only {} lines; re-read \
                 the file and rebuild the hunk from its current contents",
                old.len(),
                self.lines.len()
            ));
        }
        let target = hunk
            .old_start
            .map(|stated| self.expected_index(hunk, stated))
            .unwrap_or(self.cursor);
        let meaningful = old.iter().filter(|line| !line.trim().is_empty()).count().max(1);
        match self.closest(old, target) {
            Some((pos, _, mismatch)) if mismatch >= old.len() => {
                HunkFailure::NotFound(format!(
                    "{label}: its {} line(s) match lines {}-{} only when indentation is ignored, and \
                     the indentation differences are not consistent from line to line; copy the \
                     context lines with their exact indentation from a fresh file_read",
                    old.len(),
                    pos + 1,
                    pos + old.len()
                ))
            }
            Some((pos, score, mismatch)) => HunkFailure::NotFound(format!(
                "{label}: could not find its {} context/removed line(s) in the file ({} lines). \
                 Closest region starts at line {} where {score} of {meaningful} non-blank lines \
                 match; first difference at line {}:\n    expected: {}\n    actual:   {}\nRe-read the \
                 file and rebuild the hunk from its current contents.",
                old.len(),
                self.lines.len(),
                pos + 1,
                pos + mismatch + 1,
                show(old[mismatch]),
                show(self.content(pos + mismatch))
            )),
            None => {
                let first = old
                    .iter()
                    .find(|line| !line.trim().is_empty())
                    .copied()
                    .unwrap_or("");
                HunkFailure::NotFound(format!(
                    "{label}: none of its {} context/removed line(s) appear in the file (first \
                     non-blank one: {}); the file may have changed or the path may be wrong — \
                     re-read it",
                    old.len(),
                    show(first)
                ))
            }
        }
    }

    pub(super) fn hunk_diff(&self, hunk: &Hunk, display: &str) -> String {
        let old = hunk.old_lines();
        let old_len = old.len();
        let new_len = hunk.new_lines().len();
        let assumed = match hunk.old_start {
            Some(stated) => self.expected_index(hunk, stated),
            None => self.cursor,
        };
        let start = self
            .closest(&old, assumed)
            .map_or(assumed, |(pos, _, _)| pos)
            + 1;
        let mut out = format!(
            "--- a/{display}\n+++ b/{display}\n@@ -{start},{old_len} +{start},{new_len} @@\n"
        );
        for line in &hunk.lines {
            let (sign, text) = match line {
                HunkLine::Context(text) => (' ', text),
                HunkLine::Remove(text) => ('-', text),
                HunkLine::Add(text) => ('+', text),
            };
            out.push(sign);
            out.push_str(text);
            out.push('\n');
        }
        out
    }

    pub(super) fn finish(&self) -> String {
        if self.lines.is_empty() {
            return String::new();
        }
        let want_final_newline = match self.eof_flags {
            Some((_, true)) => false,
            Some((true, false)) => true,
            _ => self.original_empty || self.original_final_newline,
        };
        let mut out = String::with_capacity(self.lines.iter().map(|l| l.len() + 2).sum());
        let last = self.lines.len() - 1;
        for (idx, line) in self.lines.iter().enumerate() {
            let body = line_content(line);
            let terminator = &line[body.len()..];
            out.push_str(body);
            if idx < last || want_final_newline {
                out.push_str(if terminator.is_empty() {
                    self.eol
                } else {
                    terminator
                });
            }
        }
        out
    }
}
