// SPDX-License-Identifier: MIT
// Copyright (c) 2025-2026 SenWeaver
// Licensed under the MIT License.

use std::borrow::Cow;
use std::ops::Range;

use super::eol::{adapt_new_text_for_span, adapt_text_to_eol, find_eol_insensitive_spans};
use super::gutter::{self, Gutters};
use super::indent::{IndentTransform, describe_indent, leading_whitespace};
use super::line_index::LineIndex;

const MAX_CANDIDATES: usize = 100_000;
const WHITESPACE_SCAN_BUDGET: usize = 4_000_000;
const PREVIEW_HITS: usize = 3;
const PREVIEW_CHARS: usize = 160;
const MAX_MISMATCH_LINES: usize = 6;

pub struct Query<'a> {
    pub old: &'a str,
    pub new: &'a str,
    pub replace_all: bool,
    pub replace_all_allowed: bool,
    pub near_line: Option<usize>,
    pub within: Range<usize>,
    pub map_line: &'a dyn Fn(usize) -> usize,
}

pub struct Located {
    pub range: Range<usize>,
    pub text: String,
}

pub struct Matched {
    pub hits: Vec<Located>,
    pub notes: Vec<String>,
}

#[derive(Debug, Clone, Copy, PartialEq, Eq)]
pub enum InsertSide {
    Before,
    After,
}

pub struct Insertion {
    pub at: usize,
    pub text: String,
    pub note: Option<&'static str>,
}

const NOTE_LINE_BELOW: &str = "the anchor covers whole lines, so new_string was placed on its own \
     line below it (line break added); use mode=replace to add text inside a line";
const NOTE_LINE_ABOVE: &str = "the anchor covers whole lines, so new_string was placed on its own \
     line above it (line break added); use mode=replace to add text inside a line";
const NOTE_NEXT_LINE_KEPT: &str = "added a line break after new_string so the line that follows \
     the anchor stays on its own line";
const NOTE_INDENT_KEPT: &str = "new_string was inserted as whole lines above the anchor line, \
     which keeps its own indentation";

pub enum Miss {
    NotFound {
        diagnostic_old: String,
        hints: Vec<String>,
    },
    Rejected(String),
}

#[derive(Clone, Copy, PartialEq, Eq)]
enum Stage {
    Exact,
    LineEndings,
    Whitespace,
}

struct Variant<'a> {
    old: Cow<'a, str>,
    new: Result<Cow<'a, str>, usize>,
    implied_line: Option<usize>,
    stripped_new: bool,
    stripped: bool,
}

struct Candidate {
    range: Range<usize>,
    text: String,
    transform: Option<IndentTransform>,
    rejection: Option<String>,
}

fn text_eol(text: &str) -> Option<&'static str> {
    if text.contains("\r\n") {
        Some("\r\n")
    } else if text.contains('\n') {
        Some("\n")
    } else {
        None
    }
}

fn line_eol(content: &str, index: &LineIndex, line: usize, dominant: &'static str) -> &'static str {
    if !index.has_newline(line) {
        return dominant;
    }
    let end = index.line_end(line);
    if end > 0 && content.as_bytes().get(end - 1) == Some(&b'\r') {
        "\r\n"
    } else {
        "\n"
    }
}

fn window_eol(
    content: &str,
    index: &LineIndex,
    first: usize,
    last: usize,
    dominant: &'static str,
) -> &'static str {
    let mut crlf = 0usize;
    let mut lf = 0usize;
    for line in first..=last {
        if !index.has_newline(line) {
            continue;
        }
        let end = index.line_end(line);
        if end > 0 && content.as_bytes().get(end - 1) == Some(&b'\r') {
            crlf += 1;
        } else {
            lf += 1;
        }
    }
    match (crlf, lf) {
        (0, 0) => dominant,
        (c, l) if c >= l => "\r\n",
        _ => "\n",
    }
}

fn preview_line(text: &str) -> String {
    let trimmed = text.trim_end();
    if trimmed.chars().count() <= PREVIEW_CHARS {
        return trimmed.to_string();
    }
    let cut: String = trimmed.chars().take(PREVIEW_CHARS).collect();
    format!("{cut}\u{2026}")
}

fn exact(
    content: &str,
    index: &LineIndex,
    within: &Range<usize>,
    old: &str,
    new: &str,
    dominant: &'static str,
) -> Vec<Candidate> {
    if old.is_empty() || within.end <= within.start {
        return Vec::new();
    }
    let hay = &content.as_bytes()[within.clone()];
    let finder = memchr::memmem::Finder::new(old.as_bytes());
    let local = text_eol(old);
    let mut lf_text: Option<String> = None;
    let mut crlf_text: Option<String> = None;
    let mut out = Vec::new();
    for pos in finder.find_iter(hay).take(MAX_CANDIDATES) {
        let start = within.start + pos;
        let eol = local.unwrap_or_else(|| line_eol(content, index, index.line_of(start), dominant));
        let slot = if eol == "\r\n" {
            &mut crlf_text
        } else {
            &mut lf_text
        };
        let text = slot
            .get_or_insert_with(|| adapt_text_to_eol(new, eol))
            .clone();
        out.push(Candidate {
            range: start..start + old.len(),
            text,
            transform: None,
            rejection: None,
        });
    }
    out
}

fn line_endings(content: &str, within: &Range<usize>, old: &str, new: &str) -> Vec<Candidate> {
    if within.end <= within.start {
        return Vec::new();
    }
    find_eol_insensitive_spans(&content[within.clone()], old, MAX_CANDIDATES)
        .into_iter()
        .map(|span| Candidate {
            range: within.start + span.start..within.start + span.end,
            text: adapt_new_text_for_span(new, span.had_crlf),
            transform: None,
            rejection: None,
        })
        .collect()
}

fn mismatch_detail(old_lines: &[&str], content: &str, index: &LineIndex, start: usize) -> String {
    let mut lines = Vec::new();
    for (offset, old_line) in old_lines.iter().enumerate() {
        if old_line.trim().is_empty() {
            continue;
        }
        let file_line = index.line_text(content, start + offset);
        let file_indent = leading_whitespace(file_line);
        let old_indent = leading_whitespace(old_line);
        lines.push(format!(
            "  line {}: file has {}, old_string has {}",
            start + offset,
            describe_indent(file_indent),
            describe_indent(old_indent)
        ));
        if lines.len() >= MAX_MISMATCH_LINES {
            break;
        }
    }
    lines.join("\n")
}

fn anchored_first_line(
    old_lines: &[&str],
    new_lf: &str,
    content: &str,
    index: &LineIndex,
    start: usize,
) -> Option<(usize, String, IndentTransform)> {
    if old_lines.len() < 2 || !leading_whitespace(old_lines[0]).is_empty() {
        return None;
    }
    let first_file_line = index.line_text(content, start);
    let file_indent = leading_whitespace(first_file_line).len();
    if file_indent == 0 {
        return None;
    }
    let transform = IndentTransform::infer(
        old_lines
            .iter()
            .enumerate()
            .skip(1)
            .map(|(offset, old)| (*old, index.line_text(content, start + offset))),
    )?;
    let (first, rest) = match new_lf.find('\n') {
        Some(pos) => new_lf.split_at(pos + 1),
        None => (new_lf, ""),
    };
    let rest = transform.apply_text(rest).ok()?;
    Some((file_indent, format!("{first}{rest}"), transform))
}

fn whitespace(
    content: &str,
    index: &LineIndex,
    within: &Range<usize>,
    old: &str,
    new: &str,
    dominant: &'static str,
) -> Vec<Candidate> {
    let old_lf = old.replace("\r\n", "\n");
    let new_lf = new.replace("\r\n", "\n");
    let trailing_newline = old_lf.ends_with('\n');
    let mut old_lines: Vec<&str> = old_lf.split('\n').collect();
    if trailing_newline {
        old_lines.pop();
    }
    if old_lines.is_empty() || old_lines.iter().all(|l| l.trim().is_empty()) {
        return Vec::new();
    }
    if within.end <= within.start {
        return Vec::new();
    }
    let m = old_lines.len();
    let anchor_idx = (0..m)
        .max_by_key(|&i| (old_lines[i].trim().len(), std::cmp::Reverse(i)))
        .unwrap_or(0);
    let anchor = old_lines[anchor_idx].trim();
    let first_line = index.line_of(within.start);
    let last_line = index.line_of(within.end - 1).min(index.line_count().max(1));
    if last_line < first_line || last_line - first_line + 1 < m {
        return Vec::new();
    }

    let mut budget = WHITESPACE_SCAN_BUDGET;
    let mut found = Vec::new();
    for start in first_line..=(last_line + 1 - m) {
        if index.line_text(content, start + anchor_idx).trim() != anchor {
            continue;
        }
        if budget < m {
            break;
        }
        budget -= m;
        let equal = (0..m).all(|i| index.line_text(content, start + i).trim() == old_lines[i].trim());
        if !equal {
            continue;
        }
        let last = start + m - 1;
        let window_start = index.line_start(start);
        let window_end = if trailing_newline {
            if index.has_newline(last) {
                index.line_start(last + 1)
            } else {
                content.len()
            }
        } else {
            let end = index.line_end(last);
            if index.has_newline(last) && end > 0 && content.as_bytes().get(end - 1) == Some(&b'\r') {
                end - 1
            } else {
                end
            }
        };
        if window_start < within.start || window_end > within.end {
            continue;
        }
        let eol = window_eol(content, index, start, last, dominant);
        let inferred = IndentTransform::infer(
            (0..m).map(|i| (old_lines[i], index.line_text(content, start + i))),
        );
        let rejected = |detail: String| Candidate {
            range: window_start..window_end,
            text: String::new(),
            transform: None,
            rejection: Some(detail),
        };
        match inferred {
            Some(transform) => match transform.apply_text(&new_lf) {
                Ok(text) => found.push(Candidate {
                    range: window_start..window_end,
                    text: adapt_text_to_eol(&text, eol),
                    transform: Some(transform),
                    rejection: None,
                }),
                Err(line) => found.push(rejected(format!(
                    "the file's indentation differs from old_string consistently ({}), but \
                     new_string line {line} is indented too little to be adjusted the same way",
                    transform.describe()
                ))),
            },
            None => match anchored_first_line(&old_lines, &new_lf, content, index, start) {
                Some((indent_len, text, transform)) if window_start + indent_len <= window_end => {
                    found.push(Candidate {
                        range: window_start + indent_len..window_end,
                        text: adapt_text_to_eol(&text, eol),
                        transform: Some(transform),
                        rejection: None,
                    });
                }
                _ => found.push(rejected(format!(
                    "the indentation differences are not consistent across those lines:\n{}",
                    mismatch_detail(&old_lines, content, index, start)
                ))),
            },
        }
        if found.len() >= MAX_CANDIDATES {
            break;
        }
    }
    found
}

fn drop_overlaps(mut candidates: Vec<Candidate>) -> Vec<Candidate> {
    candidates.sort_by_key(|c| c.range.start);
    let mut out: Vec<Candidate> = Vec::with_capacity(candidates.len());
    for candidate in candidates {
        if out
            .last()
            .is_some_and(|prev| candidate.range.start < prev.range.end)
        {
            continue;
        }
        out.push(candidate);
    }
    out
}

fn ambiguity_message(
    candidates: &[Candidate],
    content: &str,
    index: &LineIndex,
    stage: Stage,
    query: &Query<'_>,
    tie: Option<usize>,
) -> String {
    let lines: Vec<usize> = candidates
        .iter()
        .map(|c| index.line_of(c.range.start))
        .collect();
    let mut listed: Vec<String> = lines.iter().take(8).map(|l| l.to_string()).collect();
    if lines.len() > 8 {
        listed.push(format!("and {} more", lines.len() - 8));
    }
    let qualifier = match stage {
        Stage::Exact => "",
        Stage::LineEndings => " (ignoring CRLF/LF differences)",
        Stage::Whitespace => " (ignoring indentation differences)",
    };
    let mut msg = match tie {
        Some(anchor) => format!(
            "old_string matches {} locations{qualifier} and two of them are equally close to \
             line {anchor} (lines: {}).",
            candidates.len(),
            listed.join(", ")
        ),
        None => format!(
            "old_string matches {} locations{qualifier} (lines: {}), so the target is ambiguous.",
            candidates.len(),
            listed.join(", ")
        ),
    };
    msg.push_str(" Include more surrounding lines in old_string to make it unique, or pass near_line=<line number> to choose one");
    if query.replace_all_allowed {
        msg.push_str(", or set replace_all=true to change every occurrence");
    }
    msg.push('.');
    for line in lines.iter().take(PREVIEW_HITS) {
        msg.push_str(&format!(
            "\n  - line {line}: {}",
            preview_line(index.line_text(content, *line))
        ));
    }
    msg
}

fn select(
    candidates: Vec<Candidate>,
    content: &str,
    index: &LineIndex,
    stage: Stage,
    query: &Query<'_>,
    implied_line: Option<usize>,
) -> Result<(Vec<Candidate>, Option<String>), Miss> {
    if query.replace_all {
        return Ok((drop_overlaps(candidates), None));
    }
    if candidates.len() == 1 {
        return Ok((candidates, None));
    }
    let anchor = query.near_line.map(|l| (l, true)).or(implied_line.map(|l| (l, false)));
    let Some((anchor_line, explicit)) = anchor else {
        return Err(Miss::Rejected(ambiguity_message(
            &candidates,
            content,
            index,
            stage,
            query,
            None,
        )));
    };
    let mut scored: Vec<(usize, usize)> = candidates
        .iter()
        .enumerate()
        .map(|(i, c)| (index.line_of(c.range.start).abs_diff(anchor_line), i))
        .collect();
    scored.sort_unstable();
    if scored.len() >= 2 && scored[0].0 == scored[1].0 {
        return Err(Miss::Rejected(ambiguity_message(
            &candidates,
            content,
            index,
            stage,
            query,
            Some(anchor_line),
        )));
    }
    let chosen_idx = scored[0].1;
    let total = candidates.len();
    let chosen = candidates
        .into_iter()
        .nth(chosen_idx)
        .map(|c| vec![c])
        .unwrap_or_default();
    let chosen_line = chosen
        .first()
        .map(|c| index.line_of(c.range.start))
        .unwrap_or(anchor_line);
    let source = if explicit {
        format!("near_line={anchor_line}")
    } else {
        "the file_read line numbers in old_string".to_string()
    };
    Ok((
        chosen,
        Some(format!(
            "old_string occurs {total} times; used the occurrence at line {chosen_line} (closest to {source})"
        )),
    ))
}

fn stage_note(stage: Stage, chosen: &[Candidate]) -> Option<String> {
    match stage {
        Stage::Exact => None,
        Stage::LineEndings => Some(
            "auto-recovered CRLF/LF line-ending differences between old_string and the file"
                .to_string(),
        ),
        Stage::Whitespace => {
            let mut descriptions: Vec<String> = chosen
                .iter()
                .filter_map(|c| c.transform.as_ref().map(IndentTransform::describe))
                .collect();
            descriptions.dedup();
            let detail = if descriptions.len() == 1 {
                descriptions.remove(0)
            } else {
                "indentation adjusted per occurrence".to_string()
            };
            Some(format!("auto-recovered whitespace differences ({detail})"))
        }
    }
}

fn render_rejection(candidate: &Candidate, detail: &str, content: &str, index: &LineIndex) -> String {
    let first_line = index.line_of(candidate.range.start);
    let last_line = index
        .line_of(candidate.range.end.saturating_sub(1).max(candidate.range.start))
        .max(first_line);
    let source_lines: Vec<&str> = content.split_inclusive('\n').collect();
    let snippet = super::match_diagnostics::render_snippet(
        &source_lines,
        first_line.saturating_sub(1),
        last_line - first_line + 1,
    );
    format!(
        "old_string matches lines {first_line}-{last_line} only when whitespace is ignored, and \
         {detail}. Refusing to guess the indentation. Actual file content:\n{snippet}Copy the \
         exact indentation shown above into old_string (and indent new_string to match), then \
         retry."
    )
}

pub fn locate(content: &str, index: &LineIndex, query: &Query<'_>) -> Result<Matched, Miss> {
    let dominant = super::eol::dominant_eol(content);
    let mut variants: Vec<Variant<'_>> = vec![Variant {
        old: Cow::Borrowed(query.old),
        new: Ok(Cow::Borrowed(query.new)),
        implied_line: None,
        stripped_new: false,
        stripped: false,
    }];
    let numbered = gutter::strip_line_numbers(query.old);
    if let Some(stripped) = numbered.as_ref() {
        if !stripped.text.trim().is_empty() && stripped.text != query.old {
            let (new, stripped_new) = match gutter::strip_replacement_numbers(query.new) {
                Gutters::Absent => (Ok(Cow::Borrowed(query.new)), false),
                Gutters::Stripped(text) => (Ok(Cow::Owned(text)), true),
                Gutters::Mixed(line) => (Err(line), false),
            };
            variants.push(Variant {
                old: Cow::Owned(stripped.text.clone()),
                new,
                implied_line: Some((query.map_line)(stripped.first_line)),
                stripped_new,
                stripped: true,
            });
        }
    }

    for stage in [Stage::Exact, Stage::LineEndings, Stage::Whitespace] {
        for variant in &variants {
            let new_text: &str = match &variant.new {
                Ok(text) => &**text,
                Err(_) => query.new,
            };
            let candidates = match stage {
                Stage::Exact => exact(content, index, &query.within, &variant.old, new_text, dominant),
                Stage::LineEndings => line_endings(content, &query.within, &variant.old, new_text),
                Stage::Whitespace => {
                    whitespace(content, index, &query.within, &variant.old, new_text, dominant)
                }
            };
            if candidates.is_empty() {
                continue;
            }
            if candidates.len() >= MAX_CANDIDATES {
                return Err(Miss::Rejected(format!(
                    "old_string matches {MAX_CANDIDATES} or more locations, so it is far too \
                     generic to edit safely. Use a longer, more specific old_string."
                )));
            }
            if let Err(line) = &variant.new {
                return Err(Miss::Rejected(format!(
                    "old_string only matches after removing the file_read line-number prefixes \
                     ('N: '), but new_string mixes prefixed and unprefixed lines (line {line} has \
                     no prefix). Remove every line-number prefix from old_string and new_string, \
                     then retry."
                )));
            }
            let (chosen, selection_note) =
                select(candidates, content, index, stage, query, variant.implied_line)?;
            if let Some((candidate, detail)) = chosen
                .iter()
                .find_map(|c| c.rejection.as_deref().map(|detail| (c, detail)))
            {
                return Err(Miss::Rejected(render_rejection(candidate, detail, content, index)));
            }
            let mut notes = Vec::new();
            if variant.stripped {
                notes.push(if variant.stripped_new {
                    "stripped file_read line-number prefixes from old_string and new_string"
                        .to_string()
                } else {
                    "stripped file_read line-number prefixes from old_string".to_string()
                });
            }
            if let Some(note) = stage_note(stage, &chosen) {
                notes.push(note);
            }
            if let Some(note) = selection_note {
                notes.push(note);
            }
            let hits = chosen
                .into_iter()
                .map(|c| Located {
                    range: c.range,
                    text: c.text,
                })
                .collect();
            return Ok(Matched { hits, notes });
        }
    }

    let mut hints = Vec::new();
    if numbered.is_none() && gutter::looks_numbered(query.old) {
        hints.push(
            "Hint: old_string appears to contain line-number prefixes copied from file_read \
             output (like '12: '). old_string must contain only the file's own text."
                .to_string(),
        );
    }
    let diagnostic_old = match numbered {
        Some(stripped) if !stripped.text.trim().is_empty() => stripped.text,
        _ => query.old.to_string(),
    };
    Err(Miss::NotFound {
        diagnostic_old,
        hints,
    })
}

fn is_horizontal_space(text: &str) -> bool {
    text.bytes().all(|b| b == b' ' || b == b'\t')
}

fn starts_with_line_break(text: &str) -> bool {
    text.starts_with('\n') || text.starts_with("\r\n")
}

fn line_content_end(content: &str, index: &LineIndex, line: usize) -> usize {
    let end = index.line_end(line);
    if index.has_newline(line) && end > 0 && content.as_bytes().get(end - 1) == Some(&b'\r') {
        end - 1
    } else {
        end
    }
}

fn attaches_to_anchor_line(text: &str) -> bool {
    if text.starts_with(',') {
        return true;
    }
    if !text.contains('\n') && text.trim().is_empty() {
        return true;
    }
    matches!(text.lines().next().map(str::trim_end), Some(";" | ":"))
}

pub fn place_insertion(
    content: &str,
    index: &LineIndex,
    hit: Located,
    side: InsertSide,
) -> Insertion {
    let Located { range, text } = hit;
    let literal_at = match side {
        InsertSide::Before => range.start,
        InsertSide::After => range.end,
    };
    if text.is_empty() || range.is_empty() || range.end > content.len() {
        return Insertion {
            at: literal_at,
            text,
            note: None,
        };
    }
    let dominant = super::eol::dominant_eol(content);
    let first_line = index.line_of(range.start);
    let last_line = index.line_of(range.end - 1);
    let line_start = index.line_start(first_line);
    let lead = &content[line_start..range.start];
    let tail_end = line_content_end(content, index, last_line);
    let ends_with_break = content[range.clone()].ends_with('\n');
    let whole_lines = is_horizontal_space(lead)
        && (ends_with_break
            || (range.end <= tail_end && is_horizontal_space(&content[range.end..tail_end])));

    match side {
        InsertSide::After => {
            if ends_with_break {
                if text.ends_with('\n') || is_horizontal_space(&text) {
                    return Insertion {
                        at: range.end,
                        text,
                        note: None,
                    };
                }
                let mut text = text;
                text.push_str(line_eol(content, index, last_line, dominant));
                return Insertion {
                    at: range.end,
                    text,
                    note: Some(NOTE_NEXT_LINE_KEPT),
                };
            }
            if !whole_lines || starts_with_line_break(&text) || attaches_to_anchor_line(&text) {
                return Insertion {
                    at: range.end,
                    text,
                    note: None,
                };
            }
            let eol = line_eol(content, index, last_line, dominant);
            let body = if index.has_newline(last_line) {
                text.strip_suffix("\r\n")
                    .or_else(|| text.strip_suffix('\n'))
                    .unwrap_or(&text)
            } else {
                text.as_str()
            };
            Insertion {
                at: tail_end,
                text: format!("{eol}{body}"),
                note: Some(NOTE_LINE_BELOW),
            }
        }
        InsertSide::Before => {
            if !whole_lines || text.ends_with([' ', '\t']) {
                return Insertion {
                    at: range.start,
                    text,
                    note: None,
                };
            }
            let needs_break = !text.ends_with('\n');
            let brings_indent = text.starts_with(char::is_whitespace);
            let mut text = text;
            if needs_break {
                text.push_str(line_eol(content, index, first_line, dominant));
            }
            let at = if lead.is_empty() || brings_indent {
                line_start
            } else {
                text.push_str(lead);
                range.start
            };
            let note = if needs_break {
                Some(NOTE_LINE_ABOVE)
            } else if !lead.is_empty() {
                Some(NOTE_INDENT_KEPT)
            } else {
                None
            };
            Insertion { at, text, note }
        }
    }
}
