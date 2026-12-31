// SPDX-License-Identifier: MIT
// Copyright (c) 2025-2026 SenWeaver
// Licensed under the MIT License.

use std::path::Path;

use crate::agent::file_edit_emitter::{
    WHOLE_FILE_EMIT_THRESHOLD, count_line_changes, emit_file_edit, emit_file_edit_large,
    relativize_for_workspace, render_minimal_diff,
};

const DIFF_CONTEXT_LINES: usize = 3;
pub const DIFF_BUDGET_PER_FILE: usize = 12 * 1024;
pub const DIFF_BUDGET_TOTAL: usize = 40 * 1024;

pub struct FileChange {
    pub additions: i32,
    pub deletions: i32,
    pub diff: String,
    pub omitted_lines: usize,
}

pub fn display_path(path: &Path) -> String {
    let rel = relativize_for_workspace(path);
    let raw = rel.to_string_lossy();
    let plain = if let Some(rest) = raw.strip_prefix(r"\\?\UNC\") {
        format!(r"\\{rest}")
    } else if let Some(rest) = raw.strip_prefix(r"\\?\") {
        rest.to_string()
    } else {
        raw.into_owned()
    };
    plain.replace('\\', "/")
}

pub async fn mtime_ms(path: &Path) -> Option<u64> {
    let meta = tokio::fs::metadata(path).await.ok()?;
    let modified = meta.modified().ok()?;
    let since = modified.duration_since(std::time::UNIX_EPOCH).ok()?;
    u64::try_from(since.as_millis()).ok()
}

pub fn count_lines(text: &str) -> usize {
    if text.is_empty() {
        return 0;
    }
    let newlines = memchr::memchr_iter(b'\n', text.as_bytes()).count();
    if text.ends_with('\n') {
        newlines
    } else {
        newlines + 1
    }
}

pub fn parse_expected_mtime(value: Option<&serde_json::Value>) -> Result<Option<u64>, String> {
    let Some(value) = value else {
        return Ok(None);
    };
    if value.is_null() {
        return Ok(None);
    }
    let parsed = match value {
        serde_json::Value::Number(n) => n.as_u64().or_else(|| {
            n.as_f64()
                .filter(|f| f.is_finite() && *f >= 0.0 && f.fract() == 0.0 && *f < 9.0e15)
                .map(|f| f as u64)
        }),
        _ => None,
    };
    parsed.map(Some).ok_or_else(|| {
        format!(
            "'expected_mtime_ms' must be a non-negative integer (milliseconds since the Unix \
             epoch, copied verbatim from the mtime_ms reported by file_read); got {value}. \
             Omit it or pass the exact value."
        )
    })
}

pub fn mtime_mismatch(expected: u64, actual: Option<u64>, display: &str) -> Option<String> {
    let actual = actual?;
    if actual == expected {
        return None;
    }
    Some(format!(
        "'{display}' changed on disk since it was read (expected mtime_ms {expected}, found \
         {actual}). Re-read the file with file_read and rebuild the change from its current \
         contents."
    ))
}

struct Window<'a> {
    start_line: usize,
    before: &'a str,
    after: &'a str,
}

fn change_window<'a>(before: &'a str, after: &'a str) -> Window<'a> {
    let b = before.as_bytes();
    let a = after.as_bytes();
    let mut prefix = b.iter().zip(a.iter()).take_while(|(x, y)| x == y).count();
    while prefix > 0 && !(before.is_char_boundary(prefix) && after.is_char_boundary(prefix)) {
        prefix -= 1;
    }
    let max_suffix = (b.len() - prefix).min(a.len() - prefix);
    let mut suffix = b
        .iter()
        .rev()
        .zip(a.iter().rev())
        .take(max_suffix)
        .take_while(|(x, y)| x == y)
        .count();
    while suffix > 0
        && !(before.is_char_boundary(b.len() - suffix) && after.is_char_boundary(a.len() - suffix))
    {
        suffix -= 1;
    }

    let mut start = before[..prefix].rfind('\n').map_or(0, |p| p + 1);
    for _ in 0..DIFF_CONTEXT_LINES {
        if start == 0 {
            break;
        }
        start = before[..start - 1].rfind('\n').map_or(0, |p| p + 1);
    }

    let tail_b = b.len() - suffix;
    let tail_a = a.len() - suffix;
    let shared_tail = &before[tail_b..];
    let mut extend = 0usize;
    let at_line_start = tail_b == 0 || b[tail_b - 1] == b'\n';
    let mut lines_needed = DIFF_CONTEXT_LINES + usize::from(!at_line_start);
    while lines_needed > 0 && extend < shared_tail.len() {
        match shared_tail[extend..].find('\n') {
            Some(p) => extend += p + 1,
            None => extend = shared_tail.len(),
        }
        lines_needed -= 1;
    }

    Window {
        start_line: memchr::memchr_iter(b'\n', &b[..start]).count(),
        before: &before[start..tail_b + extend],
        after: &after[start..tail_a + extend],
    }
}

fn shift_hunk_header(line: &str, offset: usize) -> Option<String> {
    let rest = line.strip_prefix("@@ -")?;
    let (old, rest) = rest.split_once(" +")?;
    let (new, tail) = rest.split_once(" @@")?;
    let (old_start, old_count) = old.split_once(',')?;
    let (new_start, new_count) = new.split_once(',')?;
    let old_start: usize = old_start.parse().ok()?;
    let new_start: usize = new_start.parse().ok()?;
    Some(format!(
        "@@ -{},{old_count} +{},{new_count} @@{tail}",
        old_start + offset,
        new_start + offset
    ))
}

fn fit_diff(diff: &str, budget: usize) -> (String, usize) {
    let mut header = String::new();
    let mut hunks: Vec<Vec<&str>> = Vec::new();
    for line in diff.split_inclusive('\n') {
        if line.starts_with("@@") {
            hunks.push(vec![line]);
        } else if let Some(current) = hunks.last_mut() {
            current.push(line);
        } else {
            header.push_str(line);
        }
    }
    let mut out = header;
    let mut omitted = 0usize;
    let mut truncated = false;
    for hunk in &hunks {
        if truncated {
            omitted += hunk
                .iter()
                .skip(1)
                .filter(|l| l.starts_with('+') || l.starts_with('-'))
                .count();
            continue;
        }
        let size: usize = hunk.iter().map(|l| l.len()).sum();
        if out.len() + size <= budget {
            for line in hunk {
                out.push_str(line);
            }
            continue;
        }
        truncated = true;
        let first_hunk = out.lines().all(|l| !l.starts_with("@@"));
        if !first_hunk {
            omitted += hunk
                .iter()
                .skip(1)
                .filter(|l| l.starts_with('+') || l.starts_with('-'))
                .count();
            continue;
        }
        let Some((old_start, new_start)) = hunk_starts(hunk[0]) else {
            omitted += hunk.len().saturating_sub(1);
            continue;
        };
        let mut body = String::new();
        let mut old_count = 0usize;
        let mut new_count = 0usize;
        let mut taken = 1usize;
        for line in hunk.iter().skip(1) {
            if out.len() + body.len() + line.len() + 48 > budget && taken > 1 {
                break;
            }
            match line.as_bytes().first() {
                Some(b'-') => old_count += 1,
                Some(b'+') => new_count += 1,
                _ => {
                    old_count += 1;
                    new_count += 1;
                }
            }
            body.push_str(line);
            taken += 1;
        }
        out.push_str(&format!(
            "@@ -{old_start},{old_count} +{new_start},{new_count} @@\n"
        ));
        out.push_str(&body);
        omitted += hunk
            .iter()
            .skip(taken)
            .filter(|l| l.starts_with('+') || l.starts_with('-'))
            .count();
    }
    (out, omitted)
}

fn hunk_starts(header: &str) -> Option<(usize, usize)> {
    let rest = header.strip_prefix("@@ -")?;
    let (old, rest) = rest.split_once(" +")?;
    let (new, _) = rest.split_once(" @@")?;
    let old_start = old.split(',').next()?.parse().ok()?;
    let new_start = new.split(',').next()?.parse().ok()?;
    Some((old_start, new_start))
}

pub fn describe_change(display: &str, before: &str, after: &str, budget: usize) -> FileChange {
    let window = change_window(before, after);
    let (additions, deletions) = count_line_changes(window.before, window.after);
    let rendered = render_minimal_diff(Path::new(display), window.before, window.after)
        .unwrap_or_else(|| format!("--- a/{display}\n+++ b/{display}\n"));
    let mut shifted = String::with_capacity(rendered.len());
    for line in rendered.split_inclusive('\n') {
        let body = line.trim_end_matches(['\n', '\r']);
        match shift_hunk_header(body, window.start_line) {
            Some(header) => shifted.push_str(&header),
            None => shifted.push_str(body),
        }
        shifted.push('\n');
    }
    let (diff, omitted_lines) = fit_diff(&shifted, budget.max(1024));
    FileChange {
        additions,
        deletions,
        diff,
        omitted_lines,
    }
}

pub fn render_change_block(verb: &str, display: &str, change: &FileChange) -> String {
    let mut out = format!(
        "{verb} {display} (+{} -{})\n```diff\n",
        change.additions, change.deletions
    );
    out.push_str(&change.diff);
    if !out.ends_with('\n') {
        out.push('\n');
    }
    out.push_str("```\n");
    if change.omitted_lines > 0 {
        out.push_str(&format!(
            "Note: diff truncated ({} more changed line(s) not shown)\n",
            change.omitted_lines
        ));
    }
    out
}

pub async fn emit_change(path: &Path, before: Option<&str>, after: &str, batch_id: &str) {
    let before_len = before.map_or(0, str::len);
    if before_len > WHOLE_FILE_EMIT_THRESHOLD || after.len() > WHOLE_FILE_EMIT_THRESHOLD {
        emit_file_edit_large(path, before_len, after.len(), Some(batch_id.to_string())).await;
        return;
    }
    match before {
        Some(before) => {
            emit_file_edit(
                path,
                Some(before.as_bytes()),
                Some(after.as_bytes()),
                Some(batch_id.to_string()),
            )
            .await
        }
        None => {
            crate::agent::file_edit_emitter::emit_file_create(
                path,
                after.as_bytes(),
                Some(batch_id.to_string()),
            )
            .await
        }
    }
}
