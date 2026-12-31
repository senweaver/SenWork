// SPDX-License-Identifier: MIT
// Copyright (c) 2025-2026 SenWeaver
// Licensed under the MIT License.

use std::collections::BTreeMap;
use std::path::{Path, PathBuf};
use std::sync::atomic::{AtomicBool, Ordering};
use std::sync::Mutex;
use std::time::{Duration, Instant};

use anyhow::{anyhow, Context as _};
use grep::matcher::Matcher;
use grep::regex::{RegexMatcher, RegexMatcherBuilder};
use grep::searcher::{
    BinaryDetection, Encoding, Searcher, SearcherBuilder, Sink, SinkContext, SinkMatch,
};
use ignore::overrides::OverrideBuilder;
use ignore::{WalkBuilder, WalkState};

const MAX_SEARCH_THREADS: usize = 12;
const PRUNE_LINE_THRESHOLD: usize = 20_000;
const PRUNE_BYTE_THRESHOLD: usize = 64 * 1024 * 1024;
const CLIP_MARKER: char = '\u{2026}';

#[derive(Debug, Clone)]
pub struct SearchRequest {
    pub root: PathBuf,
    pub pattern: String,
    pub fixed_string: bool,
    pub case_sensitive: bool,
    pub smart_case: bool,
    pub whole_word: bool,
    pub multiline: bool,
    pub include_globs: Vec<String>,
    pub respect_ignore: bool,
    pub include_hidden: bool,
    pub max_file_size: Option<u64>,
    pub max_count_per_file: Option<u64>,
    pub context_before: usize,
    pub context_after: usize,
    pub encoding: Option<String>,
    pub timeout: Option<Duration>,
    pub max_total_matches: u64,
    pub collect_lines: bool,
}

#[derive(Debug, Clone, Copy)]
pub struct MatchWindow {
    pub skip: u64,
    pub take: u64,
    pub max_line_chars: Option<usize>,
}

impl MatchWindow {
    fn end(&self) -> u64 {
        self.skip.saturating_add(self.take)
    }
}

#[derive(Debug, thiserror::Error)]
#[error("invalid search pattern: {0}")]
pub struct PatternError(pub String);

#[derive(Debug, Clone)]
pub struct LineMatch {
    pub line_number: u64,
    pub text: String,
    pub is_context: bool,
    pub submatches: Vec<(usize, usize)>,
    pub clipped: bool,
}

#[derive(Debug)]
pub struct FileMatches {
    pub path: PathBuf,
    pub lines: Vec<LineMatch>,
    pub match_count: u64,
    pub first_match_index: u64,
}

#[derive(Debug, Default)]
pub struct SearchOutcome {
    pub files: Vec<FileMatches>,
    pub total_matches: u64,
    pub timed_out: bool,
}

pub fn search(req: &SearchRequest) -> anyhow::Result<SearchOutcome> {
    search_window(
        req,
        &MatchWindow {
            skip: 0,
            take: req.max_total_matches,
            max_line_chars: None,
        },
    )
}

pub fn search_window(req: &SearchRequest, window: &MatchWindow) -> anyhow::Result<SearchOutcome> {
    let matcher = build_matcher(req)?;
    let searcher_builder = build_searcher(req)?;
    let walk_builder = build_walker(req)?;

    let deadline = req.timeout.map(|t| Instant::now() + t);
    let timed_out = AtomicBool::new(false);
    let collector = Mutex::new(Collector::new());

    walk_builder.build_parallel().run(|| {
        let matcher = matcher.clone();
        let mut searcher = searcher_builder.build();
        let timed_out = &timed_out;
        let collector = &collector;
        Box::new(move |entry| {
            if timed_out.load(Ordering::Relaxed) {
                return WalkState::Quit;
            }
            if deadline.is_some_and(|d| Instant::now() >= d) {
                timed_out.store(true, Ordering::Relaxed);
                return WalkState::Quit;
            }
            let Ok(entry) = entry else {
                return WalkState::Continue;
            };
            if !entry.file_type().is_some_and(|t| t.is_file()) {
                return WalkState::Continue;
            }
            let Some(found) =
                search_one(&mut searcher, &matcher, req, window.max_line_chars, entry.path())
            else {
                return WalkState::Continue;
            };
            if found.match_count == 0 {
                return WalkState::Continue;
            }
            if let Ok(mut guard) = collector.lock() {
                guard.insert(entry.into_path(), found, window);
            }
            WalkState::Continue
        })
    });

    let timed_out = timed_out.load(Ordering::Relaxed);
    let collected = collector
        .into_inner()
        .unwrap_or_else(std::sync::PoisonError::into_inner);
    let window_end = window.end();
    let mut refill_searcher: Option<Searcher> = None;
    let mut files = Vec::with_capacity(collected.files.len());
    let mut prefix = 0u64;
    for (path, found) in collected.files {
        let first = prefix;
        prefix = prefix.saturating_add(found.match_count);
        let intersects = prefix > window.skip && first < window_end;
        let lines = if !intersects {
            Vec::new()
        } else if found.lines_dropped && req.collect_lines {
            let searcher = refill_searcher.get_or_insert_with(|| searcher_builder.build());
            search_one(searcher, &matcher, req, window.max_line_chars, &path)
                .map(|refetched| refetched.lines)
                .unwrap_or_default()
        } else {
            found.lines
        };
        files.push(FileMatches {
            path,
            lines,
            match_count: found.match_count,
            first_match_index: first,
        });
    }

    Ok(SearchOutcome {
        files,
        total_matches: prefix,
        timed_out,
    })
}

fn build_matcher(req: &SearchRequest) -> anyhow::Result<RegexMatcher> {
    let pattern = if req.fixed_string {
        regex::escape(&req.pattern)
    } else {
        req.pattern.clone()
    };
    let mut matcher_builder = RegexMatcherBuilder::new();
    matcher_builder
        .case_smart(req.smart_case)
        .case_insensitive(!req.smart_case && !req.case_sensitive)
        .word(req.whole_word);
    if req.multiline {
        matcher_builder.multi_line(true).dot_matches_new_line(true);
    }
    matcher_builder
        .build(&pattern)
        .map_err(|e| anyhow::Error::new(PatternError(e.to_string())))
}

fn build_searcher(req: &SearchRequest) -> anyhow::Result<SearcherBuilder> {
    let mut searcher_builder = SearcherBuilder::new();
    searcher_builder
        .line_number(true)
        .binary_detection(BinaryDetection::quit(b'\x00'))
        .multi_line(req.multiline)
        .before_context(req.context_before)
        .after_context(req.context_after);
    if let Some(label) = req.encoding.as_deref() {
        let encoding = Encoding::new(label)
            .map_err(|e| anyhow!("unsupported encoding '{label}': {e}"))?;
        searcher_builder.encoding(Some(encoding));
    }
    Ok(searcher_builder)
}

fn build_walker(req: &SearchRequest) -> anyhow::Result<WalkBuilder> {
    let mut walk_builder = WalkBuilder::new(&req.root);
    walk_builder
        .hidden(!req.include_hidden)
        .parents(req.respect_ignore)
        .ignore(req.respect_ignore)
        .git_ignore(req.respect_ignore)
        .git_global(req.respect_ignore)
        .git_exclude(req.respect_ignore)
        .require_git(false)
        .follow_links(false)
        .max_filesize(req.max_file_size)
        .threads(
            std::thread::available_parallelism()
                .map(std::num::NonZeroUsize::get)
                .unwrap_or(4)
                .min(MAX_SEARCH_THREADS),
        )
        .filter_entry(|entry| {
            entry.depth() == 0
                || entry.file_name() != ".git"
                || !entry.file_type().is_some_and(|t| t.is_dir())
        });
    if !req.include_globs.is_empty() && req.root.is_dir() {
        let mut override_builder = OverrideBuilder::new(&req.root);
        for glob in &req.include_globs {
            override_builder
                .add(glob)
                .with_context(|| format!("invalid glob '{glob}'"))?;
        }
        walk_builder.overrides(
            override_builder
                .build()
                .context("building glob override set")?,
        );
    }
    Ok(walk_builder)
}

struct Found {
    match_count: u64,
    lines: Vec<LineMatch>,
    lines_dropped: bool,
}

struct Collector {
    files: BTreeMap<PathBuf, Found>,
    stored_lines: usize,
    stored_bytes: usize,
    next_prune_lines: usize,
    next_prune_bytes: usize,
}

impl Collector {
    fn new() -> Self {
        Self {
            files: BTreeMap::new(),
            stored_lines: 0,
            stored_bytes: 0,
            next_prune_lines: PRUNE_LINE_THRESHOLD,
            next_prune_bytes: PRUNE_BYTE_THRESHOLD,
        }
    }

    fn insert(&mut self, path: PathBuf, found: Found, window: &MatchWindow) {
        self.stored_lines += found.lines.len();
        self.stored_bytes += lines_bytes(&found.lines);
        if let Some(previous) = self.files.insert(path, found) {
            self.stored_lines = self.stored_lines.saturating_sub(previous.lines.len());
            self.stored_bytes = self.stored_bytes.saturating_sub(lines_bytes(&previous.lines));
        }
        if self.stored_lines > self.next_prune_lines || self.stored_bytes > self.next_prune_bytes {
            self.prune(window);
        }
    }

    fn prune(&mut self, window: &MatchWindow) {
        let window_end = window.end();
        let mut lines = 0usize;
        let mut bytes = 0usize;
        let mut prefix = 0u64;
        for found in self.files.values_mut() {
            let first = prefix;
            prefix = prefix.saturating_add(found.match_count);
            if first >= window_end {
                if !found.lines.is_empty() {
                    found.lines = Vec::new();
                }
                continue;
            }
            lines += found.lines.len();
            bytes += lines_bytes(&found.lines);
        }
        if lines > PRUNE_LINE_THRESHOLD / 2 || bytes > PRUNE_BYTE_THRESHOLD / 2 {
            prefix = 0;
            for found in self.files.values_mut() {
                prefix = prefix.saturating_add(found.match_count);
                if prefix <= window.skip && !found.lines.is_empty() {
                    lines = lines.saturating_sub(found.lines.len());
                    bytes = bytes.saturating_sub(lines_bytes(&found.lines));
                    found.lines = Vec::new();
                    found.lines_dropped = true;
                }
            }
        }
        self.stored_lines = lines;
        self.stored_bytes = bytes;
        self.next_prune_lines = PRUNE_LINE_THRESHOLD.max(lines.saturating_mul(2));
        self.next_prune_bytes = PRUNE_BYTE_THRESHOLD.max(bytes.saturating_mul(2));
    }
}

fn lines_bytes(lines: &[LineMatch]) -> usize {
    lines.iter().map(|l| l.text.len()).sum()
}

fn search_one(
    searcher: &mut Searcher,
    matcher: &RegexMatcher,
    req: &SearchRequest,
    max_line_chars: Option<usize>,
    path: &Path,
) -> Option<Found> {
    let mut sink = CollectSink {
        matcher,
        collect_lines: req.collect_lines,
        per_file_cap: req.max_count_per_file,
        multiline: req.multiline,
        max_line_chars,
        lines: Vec::new(),
        match_count: 0,
        events: 0,
    };
    if let Err(err) = searcher.search_path(matcher, path, &mut sink) {
        tracing::debug!(
            target: "tools.content_search",
            path = %path.display(),
            error = %err,
            "skipping unreadable file during search"
        );
        return None;
    }
    Some(Found {
        match_count: sink.match_count,
        lines: sink.lines,
        lines_dropped: false,
    })
}

fn strip_line_terminator(bytes: &[u8]) -> &[u8] {
    let bytes = bytes.strip_suffix(b"\n").unwrap_or(bytes);
    bytes.strip_suffix(b"\r").unwrap_or(bytes)
}

fn clip_line(
    line: &str,
    submatches: Vec<(usize, usize)>,
    max_chars: Option<usize>,
) -> (String, Vec<(usize, usize)>, bool) {
    let Some(max_chars) = max_chars.filter(|m| *m > 0) else {
        return (line.to_string(), submatches, false);
    };
    if line.len() <= max_chars || line.chars().count() <= max_chars {
        return (line.to_string(), submatches, false);
    }
    let anchor = crate::util::floor_char_boundary(
        line,
        submatches.first().map_or(0, |&(start, _)| start),
    );
    let lead = max_chars / 4;
    let mut start = anchor;
    for (stepped, (idx, _)) in line[..anchor].char_indices().rev().enumerate() {
        if stepped >= lead {
            break;
        }
        start = idx;
    }
    let mut end = line[start..]
        .char_indices()
        .nth(max_chars)
        .map_or(line.len(), |(idx, _)| start + idx);
    if end == line.len() {
        if let Some((idx, _)) = line.char_indices().rev().nth(max_chars.saturating_sub(1)) {
            start = start.min(idx);
        }
        end = line[start..]
            .char_indices()
            .nth(max_chars)
            .map_or(line.len(), |(idx, _)| start + idx);
    }
    let mut out = String::with_capacity(end - start + 2 * CLIP_MARKER.len_utf8());
    let shift = if start > 0 {
        out.push(CLIP_MARKER);
        CLIP_MARKER.len_utf8()
    } else {
        0
    };
    out.push_str(&line[start..end]);
    if end < line.len() {
        out.push(CLIP_MARKER);
    }
    let shifted = submatches
        .into_iter()
        .filter(|&(s, e)| s >= start && e <= end)
        .map(|(s, e)| (s - start + shift, e - start + shift))
        .collect();
    (out, shifted, true)
}

struct CollectSink<'a> {
    matcher: &'a RegexMatcher,
    collect_lines: bool,
    per_file_cap: Option<u64>,
    multiline: bool,
    max_line_chars: Option<usize>,
    lines: Vec<LineMatch>,
    match_count: u64,
    events: u64,
}

impl Sink for CollectSink<'_> {
    type Error = std::io::Error;

    fn matched(
        &mut self,
        _searcher: &Searcher,
        mat: &SinkMatch<'_>,
    ) -> Result<bool, Self::Error> {
        self.events += 1;
        let body = strip_line_terminator(mat.bytes());
        let line_count = if self.multiline {
            body.iter().filter(|&&b| b == b'\n').count() as u64 + 1
        } else {
            1
        };
        self.match_count += line_count;
        if self.collect_lines {
            let base_line = mat.line_number().unwrap_or(0);
            let text = String::from_utf8_lossy(body);
            for (i, raw_line) in text.split('\n').enumerate() {
                let line = raw_line.strip_suffix('\r').unwrap_or(raw_line);
                let submatches = if self.multiline {
                    Vec::new()
                } else {
                    let mut subs: Vec<(usize, usize)> = Vec::new();
                    let _ = self.matcher.find_iter(line.as_bytes(), |m| {
                        subs.push((m.start(), m.end()));
                        true
                    });
                    subs
                };
                let (text, submatches, clipped) =
                    clip_line(line, submatches, self.max_line_chars);
                self.lines.push(LineMatch {
                    line_number: base_line + i as u64,
                    text,
                    is_context: false,
                    submatches,
                    clipped,
                });
            }
        }
        if let Some(cap) = self.per_file_cap {
            if self.events >= cap {
                return Ok(false);
            }
        }
        Ok(true)
    }

    fn context(
        &mut self,
        _searcher: &Searcher,
        ctx: &SinkContext<'_>,
    ) -> Result<bool, Self::Error> {
        if self.collect_lines {
            let text = String::from_utf8_lossy(strip_line_terminator(ctx.bytes()));
            let (text, _, clipped) = clip_line(&text, Vec::new(), self.max_line_chars);
            self.lines.push(LineMatch {
                line_number: ctx.line_number().unwrap_or(0),
                text,
                is_context: true,
                submatches: Vec::new(),
                clipped,
            });
        }
        Ok(true)
    }
}
