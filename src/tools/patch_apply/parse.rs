// SPDX-License-Identifier: MIT
// Copyright (c) 2025-2026 SenWeaver
// Licensed under the MIT License.

use std::sync::LazyLock;

use regex::Regex;

#[derive(Debug, Clone, PartialEq, Eq)]
pub(super) enum HunkLine {
    Context(String),
    Remove(String),
    Add(String),
}

#[derive(Debug, Clone, Default)]
pub(super) struct Hunk {
    pub ordinal: usize,
    pub lines: Vec<HunkLine>,
    pub old_start: Option<usize>,
    pub headers: Vec<String>,
    pub eof: bool,
    pub old_no_newline: bool,
    pub new_no_newline: bool,
}

impl Hunk {
    pub(super) fn old_lines(&self) -> Vec<&str> {
        self.lines
            .iter()
            .filter_map(|line| match line {
                HunkLine::Context(text) | HunkLine::Remove(text) => Some(text.as_str()),
                HunkLine::Add(_) => None,
            })
            .collect()
    }

    pub(super) fn new_lines(&self) -> Vec<&str> {
        self.lines
            .iter()
            .filter_map(|line| match line {
                HunkLine::Context(text) | HunkLine::Add(text) => Some(text.as_str()),
                HunkLine::Remove(_) => None,
            })
            .collect()
    }

    fn has_changes(&self) -> bool {
        self.lines
            .iter()
            .any(|line| !matches!(line, HunkLine::Context(_)))
    }

    fn mark_no_newline(&mut self) {
        match self.lines.last() {
            Some(HunkLine::Remove(_)) => self.old_no_newline = true,
            Some(HunkLine::Add(_)) => self.new_no_newline = true,
            Some(HunkLine::Context(_)) => {
                self.old_no_newline = true;
                self.new_no_newline = true;
            }
            None => {}
        }
    }

    fn trim_trailing_blank_context(&mut self) {
        while matches!(self.lines.last(), Some(HunkLine::Context(text)) if text.is_empty())
            && !self.old_no_newline
            && !self.new_no_newline
        {
            self.lines.pop();
        }
    }
}

#[derive(Debug, Clone)]
pub(super) struct PatchPath {
    pub path: String,
    pub alternate: Option<String>,
}

impl PatchPath {
    fn plain(path: String) -> Self {
        Self {
            path,
            alternate: None,
        }
    }
}

#[derive(Debug, Clone)]
pub(super) enum FileOp {
    Update {
        path: PatchPath,
        move_to: Option<PatchPath>,
        hunks: Vec<Hunk>,
        in_place_fallbacks: Vec<PatchPath>,
    },
    Add {
        path: PatchPath,
        lines: Vec<String>,
        final_newline: bool,
    },
    Delete {
        path: PatchPath,
        expected: Option<Vec<String>>,
    },
    Copy {
        from: PatchPath,
        to: PatchPath,
        hunks: Vec<Hunk>,
    },
}

pub(super) struct ParsedPatch {
    pub ops: Vec<FileOp>,
    pub crlf: bool,
    pub notes: Vec<String>,
}

fn preview(line: &str) -> String {
    const MAX: usize = 120;
    if line.len() <= MAX {
        line.to_string()
    } else {
        format!("{}...", crate::util::truncate_str_bytes(line, MAX))
    }
}

fn split_lines(raw: &str) -> (Vec<String>, bool) {
    let text = raw.strip_prefix('\u{feff}').unwrap_or(raw);
    let mut crlf = 0usize;
    let mut lf = 0usize;
    let mut lines = Vec::new();
    for piece in text.split_inclusive('\n') {
        match piece.strip_suffix('\n') {
            Some(body) => match body.strip_suffix('\r') {
                Some(inner) => {
                    crlf += 1;
                    lines.push(inner.to_string());
                }
                None => {
                    lf += 1;
                    lines.push(body.to_string());
                }
            },
            None => lines.push(piece.strip_suffix('\r').unwrap_or(piece).to_string()),
        }
    }
    strip_markdown_fence(&mut lines);
    (lines, crlf > lf)
}

fn strip_markdown_fence(lines: &mut Vec<String>) {
    let Some(first) = lines.iter().position(|l| !l.trim().is_empty()) else {
        return;
    };
    if !lines[first].trim_start().starts_with("```") {
        return;
    }
    let Some(last) = lines.iter().rposition(|l| !l.trim().is_empty()) else {
        return;
    };
    if last <= first || lines[last].trim() != "```" {
        return;
    }
    lines.truncate(last);
    lines.drain(..=first);
}

pub(super) fn parse_patch(raw: &str) -> Result<ParsedPatch, String> {
    let (lines, crlf) = split_lines(raw);
    if lines.iter().all(|l| l.trim().is_empty()) {
        return Err("the patch is empty".to_string());
    }
    if lines.iter().any(|l| l.starts_with("***************")) {
        return Err(
            "context diffs ('***************' sections) are not supported; send a unified diff \
             (---/+++/@@) or a '*** Begin Patch' envelope"
                .to_string(),
        );
    }
    let envelope = lines.iter().any(|l| {
        let t = l.trim_end();
        t == "*** Begin Patch"
            || t.starts_with("*** Update File:")
            || t.starts_with("*** Add File:")
            || t.starts_with("*** Delete File:")
    });
    let mut parsed = if envelope {
        parse_envelope(&lines)?
    } else {
        parse_unified(&lines)?
    };
    parsed.crlf = crlf;
    if parsed.ops.is_empty() {
        return Err(
            "the patch contains no file changes; expected a unified diff (---/+++ headers \
             followed by @@ hunks) or a '*** Begin Patch' envelope"
                .to_string(),
        );
    }
    Ok(parsed)
}

fn clean_path(raw: &str) -> Option<String> {
    let trimmed = raw.trim();
    let unquoted = if trimmed.len() >= 2 && trimmed.starts_with('"') && trimmed.ends_with('"') {
        unescape_c_quoted(&trimmed[1..trimmed.len() - 1])
    } else {
        trimmed.to_string()
    };
    (!unquoted.is_empty()).then_some(unquoted)
}

enum EnvelopeSection {
    Update {
        path: String,
        move_to: Option<String>,
        hunks: Vec<Hunk>,
        current: Hunk,
    },
    Add {
        path: String,
        lines: Vec<String>,
        pending_blank: usize,
    },
    Delete {
        path: String,
    },
}

fn close_hunk(hunks: &mut Vec<Hunk>, current: &mut Hunk) {
    let mut hunk = std::mem::take(current);
    hunk.trim_trailing_blank_context();
    if hunk.has_changes() {
        hunk.ordinal = hunks.len() + 1;
        hunks.push(hunk);
    }
}

fn finish_envelope_section(
    section: Option<EnvelopeSection>,
    ops: &mut Vec<FileOp>,
) -> Result<(), String> {
    match section {
        None => Ok(()),
        Some(EnvelopeSection::Update {
            path,
            move_to,
            mut hunks,
            mut current,
        }) => {
            close_hunk(&mut hunks, &mut current);
            if hunks.is_empty() && move_to.is_none() {
                return Err(format!(
                    "'*** Update File: {path}' contains no changes; every hunk needs at least one \
                     '-' or '+' line"
                ));
            }
            ops.push(FileOp::Update {
                path: PatchPath::plain(path),
                move_to: move_to.map(PatchPath::plain),
                hunks,
                in_place_fallbacks: Vec::new(),
            });
            Ok(())
        }
        Some(EnvelopeSection::Add { path, lines, .. }) => {
            ops.push(FileOp::Add {
                path: PatchPath::plain(path),
                lines,
                final_newline: true,
            });
            Ok(())
        }
        Some(EnvelopeSection::Delete { path }) => {
            ops.push(FileOp::Delete {
                path: PatchPath::plain(path),
                expected: None,
            });
            Ok(())
        }
    }
}

fn directive<'a>(line: &'a str, prefix: &str) -> Option<&'a str> {
    line.trim_end().strip_prefix(prefix)
}

fn parse_envelope(lines: &[String]) -> Result<ParsedPatch, String> {
    let start = lines
        .iter()
        .position(|l| l.trim_end() == "*** Begin Patch")
        .map(|idx| idx + 1)
        .unwrap_or(0);
    let mut ops: Vec<FileOp> = Vec::new();
    let mut section: Option<EnvelopeSection> = None;
    for (idx, line) in lines.iter().enumerate().skip(start) {
        let lineno = idx + 1;
        if line.trim_end() == "*** End Patch" {
            break;
        }
        if let Some(rest) = directive(line, "*** Update File:") {
            finish_envelope_section(section.take(), &mut ops)?;
            let path = clean_path(rest)
                .ok_or_else(|| format!("line {lineno}: '*** Update File:' needs a path"))?;
            section = Some(EnvelopeSection::Update {
                path,
                move_to: None,
                hunks: Vec::new(),
                current: Hunk::default(),
            });
            continue;
        }
        if let Some(rest) = directive(line, "*** Add File:") {
            finish_envelope_section(section.take(), &mut ops)?;
            let path = clean_path(rest)
                .ok_or_else(|| format!("line {lineno}: '*** Add File:' needs a path"))?;
            section = Some(EnvelopeSection::Add {
                path,
                lines: Vec::new(),
                pending_blank: 0,
            });
            continue;
        }
        if let Some(rest) = directive(line, "*** Delete File:") {
            finish_envelope_section(section.take(), &mut ops)?;
            let path = clean_path(rest)
                .ok_or_else(|| format!("line {lineno}: '*** Delete File:' needs a path"))?;
            section = Some(EnvelopeSection::Delete { path });
            continue;
        }
        if let Some(rest) = directive(line, "*** Move to:") {
            let target = clean_path(rest)
                .ok_or_else(|| format!("line {lineno}: '*** Move to:' needs a path"))?;
            match section.as_mut() {
                Some(EnvelopeSection::Update {
                    move_to,
                    hunks,
                    current,
                    ..
                }) if move_to.is_none() && hunks.is_empty() && current.lines.is_empty() => {
                    *move_to = Some(target);
                }
                _ => {
                    return Err(format!(
                        "line {lineno}: '*** Move to:' must directly follow an '*** Update File:' line"
                    ));
                }
            }
            continue;
        }
        if line.trim_end() == "*** End of File" {
            match section.as_mut() {
                Some(EnvelopeSection::Update { hunks, current, .. }) => {
                    current.eof = true;
                    close_hunk(hunks, current);
                }
                _ => {
                    return Err(format!(
                        "line {lineno}: '*** End of File' is only valid inside an '*** Update File:' section"
                    ));
                }
            }
            continue;
        }
        if line.starts_with("***") {
            return Err(format!(
                "line {lineno}: unknown patch directive '{}'; valid directives are '*** Update File:', \
                 '*** Add File:', '*** Delete File:', '*** Move to:', '*** End of File' and '*** End Patch'",
                preview(line)
            ));
        }
        match section.as_mut() {
            None => {
                if line.trim().is_empty() {
                    continue;
                }
                return Err(format!(
                    "line {lineno}: expected '*** Update File:', '*** Add File:' or '*** Delete File:' \
                     but found '{}'",
                    preview(line)
                ));
            }
            Some(EnvelopeSection::Delete { path }) => {
                if line.trim().is_empty() {
                    continue;
                }
                return Err(format!(
                    "line {lineno}: '*** Delete File: {path}' takes no content lines"
                ));
            }
            Some(EnvelopeSection::Add {
                path,
                lines,
                pending_blank,
            }) => {
                if let Some(rest) = line.strip_prefix('+') {
                    for _ in 0..*pending_blank {
                        lines.push(String::new());
                    }
                    *pending_blank = 0;
                    lines.push(rest.to_string());
                } else if line.is_empty() {
                    *pending_blank += 1;
                } else {
                    return Err(format!(
                        "line {lineno}: every line of '*** Add File: {path}' must start with '+'; \
                         found '{}'",
                        preview(line)
                    ));
                }
            }
            Some(EnvelopeSection::Update {
                path,
                hunks,
                current,
                ..
            }) => {
                if let Some(rest) = line.strip_prefix("@@") {
                    if !current.lines.is_empty() {
                        close_hunk(hunks, current);
                    }
                    let header = rest.trim();
                    if header.starts_with('-') {
                        if let Some(range) = parse_range_header(header) {
                            current.old_start = Some(range.old_start);
                        }
                    } else if !header.is_empty() {
                        current.headers.push(header.to_string());
                    }
                    continue;
                }
                match line.as_bytes().first() {
                    Some(b' ') => current.lines.push(HunkLine::Context(line[1..].to_string())),
                    Some(b'-') => current.lines.push(HunkLine::Remove(line[1..].to_string())),
                    Some(b'+') => current.lines.push(HunkLine::Add(line[1..].to_string())),
                    Some(b'\\') => current.mark_no_newline(),
                    None => current.lines.push(HunkLine::Context(String::new())),
                    Some(_) => {
                        return Err(format!(
                            "line {lineno}: invalid hunk line '{}' in '*** Update File: {path}'; \
                             every hunk line must start with ' ' (unchanged context), '-' (remove) \
                             or '+' (add)",
                            preview(line)
                        ));
                    }
                }
            }
        }
    }
    finish_envelope_section(section.take(), &mut ops)?;
    Ok(ParsedPatch {
        ops,
        crlf: false,
        notes: Vec::new(),
    })
}

struct RangeHeader {
    old_start: usize,
    old_count: i64,
    new_count: Option<i64>,
}

fn parse_range_header(text: &str) -> Option<RangeHeader> {
    let after_minus = text.trim().strip_prefix('-')?;
    let range_part = match after_minus.find("@@") {
        Some(pos) => &after_minus[..pos],
        None => after_minus,
    };
    let mut tokens = range_part.split_whitespace();
    let (old_start, old_count) = parse_range_spec(tokens.next()?)?;
    let new_count = tokens
        .next()
        .and_then(|t| t.strip_prefix('+'))
        .and_then(parse_range_spec)
        .map(|(_, count)| count);
    Some(RangeHeader {
        old_start,
        old_count,
        new_count,
    })
}

fn parse_range_spec(spec: &str) -> Option<(usize, i64)> {
    let mut parts = spec.splitn(2, ',');
    let start = parts.next()?.trim().parse::<usize>().ok()?;
    let count = match parts.next() {
        Some(c) => c.trim().parse::<i64>().ok()?,
        None => 1,
    };
    Some((start, count))
}

#[derive(Default)]
struct UnifiedSection {
    git_old: Option<String>,
    git_new: Option<String>,
    old_path: Option<String>,
    new_path: Option<String>,
    old_dev_null: bool,
    new_dev_null: bool,
    rename_from: Option<String>,
    rename_to: Option<String>,
    copy_from: Option<String>,
    copy_to: Option<String>,
    new_file: bool,
    deleted_file: bool,
    mode_change: bool,
    binary: bool,
    saw_marker: bool,
    hunks: Vec<Hunk>,
}

impl UnifiedSection {
    fn is_empty(&self) -> bool {
        self.git_old.is_none()
            && self.git_new.is_none()
            && !self.saw_marker
            && self.hunks.is_empty()
            && self.rename_from.is_none()
            && self.copy_from.is_none()
    }
}

enum Marker {
    DevNull,
    Path(String),
}

static TIMESTAMP_SUFFIX: LazyLock<Regex> = LazyLock::new(|| {
    Regex::new(
        r"^(?P<path>.+?)\s+\d{4}-\d{2}-\d{2}[ T]\d{2}:\d{2}(?::\d{2}(?:\.\d+)?)?(?:\s*[+-]\d{4})?\s*$",
    )
    .expect("timestamp regex is valid")
});

fn parse_marker(rest: &str) -> Option<Marker> {
    let raw = rest.split('\t').next().unwrap_or(rest).trim_end();
    if raw.trim() == "/dev/null" {
        return Some(Marker::DevNull);
    }
    let raw = TIMESTAMP_SUFFIX
        .captures(raw)
        .and_then(|caps| caps.name("path").map(|m| m.as_str().to_string()))
        .unwrap_or_else(|| raw.to_string());
    clean_path(&raw).map(Marker::Path)
}

fn strip_conventional_prefix(path: &str, prefix: &str) -> PatchPath {
    match path.strip_prefix(prefix) {
        Some(rest) if !rest.is_empty() => PatchPath {
            path: rest.to_string(),
            alternate: Some(path.to_string()),
        },
        _ => PatchPath::plain(path.to_string()),
    }
}

fn strip_prefix_pair(old: Option<&str>, new: Option<&str>) -> (Option<PatchPath>, Option<PatchPath>) {
    (
        old.map(|p| strip_conventional_prefix(p, "a/")),
        new.map(|p| strip_conventional_prefix(p, "b/")),
    )
}

fn same_file(a: &PatchPath, b: &PatchPath) -> Option<PatchPath> {
    let a_candidates = [Some(&a.path), a.alternate.as_ref()];
    let b_candidates = [Some(&b.path), b.alternate.as_ref()];
    for x in a_candidates.iter().flatten() {
        if b_candidates.iter().flatten().any(|y| y == x) {
            let alternate = [Some(&a.path), a.alternate.as_ref(), Some(&b.path), b.alternate.as_ref()]
                .into_iter()
                .flatten()
                .find(|candidate| candidate != x)
                .cloned();
            return Some(PatchPath {
                path: (*x).clone(),
                alternate,
            });
        }
    }
    None
}

fn common_tail(a: &str, b: &str) -> Option<String> {
    let (a_head, a_tail) = a.split_once(['/', '\\'])?;
    let (b_head, b_tail) = b.split_once(['/', '\\'])?;
    (a_head != b_head && !a_tail.is_empty() && a_tail.replace('\\', "/") == b_tail.replace('\\', "/"))
        .then(|| a_tail.to_string())
}

fn parse_git_header(rest: &str) -> (Option<String>, Option<String>) {
    let rest = rest.trim();
    if rest.starts_with('"') {
        if let Some((first, remainder)) = take_quoted(rest) {
            let second = remainder.trim();
            let second = if second.starts_with('"') {
                take_quoted(second).map(|(s, _)| s)
            } else {
                clean_path(second)
            };
            return (Some(first), second);
        }
    }
    let candidates: Vec<usize> = rest.match_indices(" b/").map(|(i, _)| i).collect();
    for &pos in &candidates {
        let left = &rest[..pos];
        let right = &rest[pos + 1..];
        if let (Some(l), Some(r)) = (left.strip_prefix("a/"), right.strip_prefix("b/"))
            && l == r
        {
            return (Some(left.to_string()), Some(right.to_string()));
        }
    }
    if let Some(&pos) = candidates.last() {
        return (
            Some(rest[..pos].to_string()),
            Some(rest[pos + 1..].to_string()),
        );
    }
    match rest.split_once(' ') {
        Some((a, b)) => (clean_path(a), clean_path(b)),
        None => (clean_path(rest), None),
    }
}

fn take_quoted(text: &str) -> Option<(String, &str)> {
    let bytes = text.as_bytes();
    if bytes.first() != Some(&b'"') {
        return None;
    }
    let mut idx = 1usize;
    while idx < bytes.len() {
        match bytes[idx] {
            b'\\' => idx += 2,
            b'"' => {
                let inner = &text[1..idx];
                return Some((unescape_c_quoted(inner), &text[idx + 1..]));
            }
            _ => idx += 1,
        }
    }
    None
}

fn unescape_c_quoted(inner: &str) -> String {
    let bytes = inner.as_bytes();
    let mut out: Vec<u8> = Vec::with_capacity(bytes.len());
    let mut idx = 0usize;
    while idx < bytes.len() {
        if bytes[idx] != b'\\' || idx + 1 >= bytes.len() {
            out.push(bytes[idx]);
            idx += 1;
            continue;
        }
        match bytes[idx + 1] {
            b'n' => {
                out.push(b'\n');
                idx += 2;
            }
            b't' => {
                out.push(b'\t');
                idx += 2;
            }
            b'r' => {
                out.push(b'\r');
                idx += 2;
            }
            b'a' => {
                out.push(0x07);
                idx += 2;
            }
            b'b' => {
                out.push(0x08);
                idx += 2;
            }
            b'f' => {
                out.push(0x0c);
                idx += 2;
            }
            b'v' => {
                out.push(0x0b);
                idx += 2;
            }
            b'0'..=b'7' => {
                let mut value = 0u32;
                let mut digits = 0usize;
                while digits < 3
                    && idx + 1 + digits < bytes.len()
                    && (b'0'..=b'7').contains(&bytes[idx + 1 + digits])
                {
                    value = value * 8 + u32::from(bytes[idx + 1 + digits] - b'0');
                    digits += 1;
                }
                out.push((value & 0xff) as u8);
                idx += 1 + digits;
            }
            other => {
                out.push(other);
                idx += 2;
            }
        }
    }
    String::from_utf8_lossy(&out).into_owned()
}

fn looks_like_file_header(lines: &[String], idx: usize, old_left: Option<i64>, new_left: Option<i64>) -> bool {
    if !lines.get(idx + 1).is_some_and(|next| next.starts_with("+++ ")) {
        return false;
    }
    let satisfied = matches!((old_left, new_left), (Some(o), Some(n)) if o <= 0 && n <= 0);
    let unknown = old_left.is_none() || new_left.is_none();
    let strong = lines.get(idx + 2).is_none_or(|after| {
        after.starts_with("@@") || after.starts_with("diff --git ") || after.trim().is_empty()
    });
    satisfied || unknown || strong
}

fn next_line_continues_hunk(lines: &[String], idx: usize) -> bool {
    let mut cursor = idx;
    while cursor < lines.len() {
        let line = &lines[cursor];
        if line.is_empty() {
            cursor += 1;
            continue;
        }
        if line.starts_with("diff --git ") || line.starts_with("@@") {
            return false;
        }
        if line.starts_with("--- ")
            && lines
                .get(cursor + 1)
                .is_some_and(|next| next.starts_with("+++ "))
        {
            return false;
        }
        return matches!(line.as_bytes().first(), Some(b' ' | b'-' | b'+' | b'\\'));
    }
    false
}

fn parse_unified(lines: &[String]) -> Result<ParsedPatch, String> {
    let mut ops: Vec<FileOp> = Vec::new();
    let mut notes: Vec<String> = Vec::new();
    let mut section = UnifiedSection::default();
    let mut idx = 0usize;
    while idx < lines.len() {
        let line = &lines[idx];
        if let Some(rest) = line.strip_prefix("diff --git ") {
            finish_unified_section(std::mem::take(&mut section), &mut ops, &mut notes)?;
            let (old, new) = parse_git_header(rest);
            section.git_old = old;
            section.git_new = new;
            idx += 1;
            continue;
        }
        if line.starts_with("--- ") && looks_like_file_header(lines, idx, Some(0), Some(0)) {
            if section.saw_marker || !section.hunks.is_empty() {
                finish_unified_section(std::mem::take(&mut section), &mut ops, &mut notes)?;
            }
            section.saw_marker = true;
            match parse_marker(&line[4..]) {
                Some(Marker::DevNull) => section.old_dev_null = true,
                Some(Marker::Path(p)) => section.old_path = Some(p),
                None => {}
            }
            match parse_marker(&lines[idx + 1][4..]) {
                Some(Marker::DevNull) => section.new_dev_null = true,
                Some(Marker::Path(p)) => section.new_path = Some(p),
                None => {}
            }
            idx += 2;
            continue;
        }
        if line.starts_with("@@@") {
            return Err(format!(
                "line {}: combined (merge) diffs are not supported",
                idx + 1
            ));
        }
        if line.starts_with("@@") {
            let ordinal = section.hunks.len() + 1;
            let (hunk, next_idx) = parse_unified_hunk(lines, idx, ordinal);
            if hunk.has_changes() {
                section.hunks.push(hunk);
            }
            idx = next_idx;
            continue;
        }
        if section.hunks.is_empty() {
            if let Some(rest) = line.strip_prefix("rename from ") {
                section.rename_from = clean_path(rest);
            } else if let Some(rest) = line.strip_prefix("rename to ") {
                section.rename_to = clean_path(rest);
            } else if let Some(rest) = line.strip_prefix("copy from ") {
                section.copy_from = clean_path(rest);
            } else if let Some(rest) = line.strip_prefix("copy to ") {
                section.copy_to = clean_path(rest);
            } else if line.starts_with("new file mode ") {
                section.new_file = true;
            } else if line.starts_with("deleted file mode ") {
                section.deleted_file = true;
            } else if line.starts_with("old mode ") || line.starts_with("new mode ") {
                section.mode_change = true;
            } else if line.starts_with("GIT binary patch")
                || (line.starts_with("Binary files ") && line.ends_with(" differ"))
            {
                section.binary = true;
            }
        }
        idx += 1;
    }
    finish_unified_section(section, &mut ops, &mut notes)?;
    Ok(ParsedPatch {
        ops,
        crlf: false,
        notes,
    })
}

fn parse_unified_hunk(lines: &[String], start: usize, ordinal: usize) -> (Hunk, usize) {
    let header_text = lines[start].trim_start_matches('@').trim();
    let mut hunk = Hunk {
        ordinal,
        ..Hunk::default()
    };
    let mut old_left: Option<i64> = None;
    let mut new_left: Option<i64> = None;
    if header_text.starts_with('-') {
        if let Some(range) = parse_range_header(header_text) {
            hunk.old_start = Some(range.old_start);
            old_left = Some(range.old_count);
            new_left = range.new_count;
        }
    } else if !header_text.is_empty() {
        hunk.headers.push(header_text.to_string());
    }
    let mut idx = start + 1;
    while idx < lines.len() {
        let line = &lines[idx];
        if line.starts_with("@@") || line.starts_with("diff --git ") {
            break;
        }
        if line.starts_with("--- ") && looks_like_file_header(lines, idx, old_left, new_left) {
            break;
        }
        let satisfied = matches!((old_left, new_left), (Some(o), Some(n)) if o <= 0 && n <= 0);
        if line == "-- " && satisfied {
            break;
        }
        match line.as_bytes().first() {
            Some(b' ') => {
                hunk.lines.push(HunkLine::Context(line[1..].to_string()));
                old_left = old_left.map(|v| v - 1);
                new_left = new_left.map(|v| v - 1);
            }
            Some(b'-') => {
                hunk.lines.push(HunkLine::Remove(line[1..].to_string()));
                old_left = old_left.map(|v| v - 1);
            }
            Some(b'+') => {
                hunk.lines.push(HunkLine::Add(line[1..].to_string()));
                new_left = new_left.map(|v| v - 1);
            }
            Some(b'\\') => hunk.mark_no_newline(),
            None => {
                let counts_open = matches!((old_left, new_left), (Some(o), Some(n)) if o > 0 || n > 0);
                if counts_open || next_line_continues_hunk(lines, idx + 1) {
                    hunk.lines.push(HunkLine::Context(String::new()));
                    old_left = old_left.map(|v| v - 1);
                    new_left = new_left.map(|v| v - 1);
                } else {
                    break;
                }
            }
            Some(_) => break,
        }
        idx += 1;
    }
    hunk.trim_trailing_blank_context();
    (hunk, idx)
}

fn finish_unified_section(
    section: UnifiedSection,
    ops: &mut Vec<FileOp>,
    notes: &mut Vec<String>,
) -> Result<(), String> {
    if section.is_empty() {
        return Ok(());
    }
    let display_name = section
        .new_path
        .clone()
        .or_else(|| section.old_path.clone())
        .or_else(|| section.git_new.clone())
        .or_else(|| section.git_old.clone())
        .unwrap_or_else(|| "<unknown>".to_string());
    if section.binary {
        return Err(format!(
            "{display_name}: binary patches are not supported; only text changes can be applied"
        ));
    }
    let (marker_old, marker_new) =
        strip_prefix_pair(section.old_path.as_deref(), section.new_path.as_deref());
    let (git_old, git_new) =
        strip_prefix_pair(section.git_old.as_deref(), section.git_new.as_deref());
    let old_path = if section.old_dev_null {
        None
    } else {
        marker_old.or(git_old)
    };
    let new_path = if section.new_dev_null {
        None
    } else {
        marker_new.or(git_new)
    };

    if let (Some(from), Some(to)) = (section.copy_from.clone(), section.copy_to.clone()) {
        ops.push(FileOp::Copy {
            from: PatchPath::plain(from),
            to: PatchPath::plain(to),
            hunks: section.hunks,
        });
        return Ok(());
    }
    if let (Some(from), Some(to)) = (section.rename_from.clone(), section.rename_to.clone()) {
        ops.push(FileOp::Update {
            path: PatchPath::plain(from),
            move_to: Some(PatchPath::plain(to)),
            hunks: section.hunks,
            in_place_fallbacks: Vec::new(),
        });
        return Ok(());
    }
    if section.old_dev_null || section.new_file {
        let Some(path) = new_path else {
            return Err(format!(
                "{display_name}: a file creation needs a target path in its '+++' header"
            ));
        };
        let mut lines = Vec::new();
        let mut final_newline = true;
        for hunk in &section.hunks {
            for line in &hunk.lines {
                match line {
                    HunkLine::Add(text) => lines.push(text.clone()),
                    HunkLine::Context(text) if text.is_empty() => lines.push(String::new()),
                    _ => {
                        return Err(format!(
                            "{}: the diff creates this file (old side is /dev/null) but its hunks \
                             contain context or removed lines; every line must start with '+'",
                            path.path
                        ));
                    }
                }
            }
            if hunk.new_no_newline {
                final_newline = false;
            }
        }
        ops.push(FileOp::Add {
            path,
            lines,
            final_newline,
        });
        return Ok(());
    }
    if section.new_dev_null || section.deleted_file {
        let Some(path) = old_path else {
            return Err(format!(
                "{display_name}: a file deletion needs the deleted path in its '---' header"
            ));
        };
        let expected = if section.hunks.is_empty() {
            None
        } else {
            let mut removed = Vec::new();
            for hunk in &section.hunks {
                for line in &hunk.lines {
                    match line {
                        HunkLine::Remove(text) | HunkLine::Context(text) => removed.push(text.clone()),
                        HunkLine::Add(_) => {
                            return Err(format!(
                                "{}: the diff deletes this file (new side is /dev/null) but its \
                                 hunks contain added lines",
                                path.path
                            ));
                        }
                    }
                }
            }
            Some(removed)
        };
        ops.push(FileOp::Delete { path, expected });
        return Ok(());
    }
    let (path, move_to, in_place_fallbacks) = match (old_path, new_path) {
        (Some(old), Some(new)) => match same_file(&old, &new) {
            Some(merged) => (merged, None, Vec::new()),
            None => {
                let mut fallbacks = Vec::new();
                if old.alternate.is_none()
                    && new.alternate.is_none()
                    && let Some(tail) = common_tail(&old.path, &new.path)
                {
                    fallbacks.push(PatchPath::plain(tail));
                }
                fallbacks.push(new.clone());
                (old, Some(new), fallbacks)
            }
        },
        (Some(only), None) | (None, Some(only)) => (only, None, Vec::new()),
        (None, None) => {
            if section.hunks.is_empty() {
                return Ok(());
            }
            return Err(
                "found @@ hunks without a file header; start each file with '--- a/path' and \
                 '+++ b/path' lines (or use '*** Update File: path')"
                    .to_string(),
            );
        }
    };
    if section.hunks.is_empty() && move_to.is_none() {
        if section.mode_change {
            notes.push(format!(
                "Note: file mode change for {} ignored (permissions are not managed by patch_apply)",
                path.path
            ));
        }
        return Ok(());
    }
    if section.mode_change {
        notes.push(format!(
            "Note: file mode change for {} ignored (permissions are not managed by patch_apply)",
            path.path
        ));
    }
    ops.push(FileOp::Update {
        path,
        move_to,
        hunks: section.hunks,
        in_place_fallbacks,
    });
    Ok(())
}
