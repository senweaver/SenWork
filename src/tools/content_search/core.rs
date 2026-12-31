// SPDX-License-Identifier: MIT
// Copyright (c) 2025-2026 SenWeaver
// Licensed under the MIT License.
use super::super::traits::{Tool, ToolResult};
use super::engine;
use crate::security::SecurityPolicy;
use async_trait::async_trait;
use serde_json::json;
use std::fmt::Write as _;
use std::path::{Path, PathBuf};
use std::sync::Arc;

const MAX_RESULTS: u64 = 1000;
const DEFAULT_MAX_RESULTS: u64 = 50;
const DEFAULT_CONTEXT_LINES: usize = 3;
const MAX_CONTEXT_LINES: usize = 50;
const MAX_LINE_CHARS: usize = 400;
const MAX_OUTPUT_BYTES: usize = 1_048_576;
const FOOTER_RESERVE_BYTES: usize = 1_536;
const MIN_OUTPUT_BYTES: usize = 4_096;
const TIMEOUT_SECS: u64 = 30;

pub struct ContentSearchTool {
    security: Arc<SecurityPolicy>,
}

impl ContentSearchTool {
    pub fn new(security: Arc<SecurityPolicy>) -> Self {
        Self { security }
    }
}

#[derive(Debug, Clone, Copy, PartialEq, Eq)]
enum OutputMode {
    Content,
    FilesWithMatches,
    Count,
}

struct SearchArgs {
    pattern: String,
    path: String,
    mode: OutputMode,
    include: Vec<String>,
    literal: bool,
    include_hidden: bool,
    case_sensitive: bool,
    whole_word: bool,
    multiline: bool,
    context_before: usize,
    context_after: usize,
    encoding: Option<String>,
    page_size: u64,
    offset: u64,
}

fn failure(message: impl Into<String>) -> ToolResult {
    ToolResult {
        success: false,
        output: String::new(),
        error: Some(message.into()),
    }
}

fn arg_bool(args: &serde_json::Value, key: &str, default: bool) -> bool {
    match args.get(key) {
        Some(serde_json::Value::Bool(b)) => *b,
        Some(serde_json::Value::String(s)) => match s.trim().to_ascii_lowercase().as_str() {
            "true" | "1" | "yes" => true,
            "false" | "0" | "no" => false,
            _ => default,
        },
        Some(serde_json::Value::Number(n)) => n.as_u64().map_or(default, |v| v != 0),
        _ => default,
    }
}

fn arg_u64(args: &serde_json::Value, key: &str) -> Option<u64> {
    match args.get(key)? {
        serde_json::Value::Number(n) => n
            .as_u64()
            .or_else(|| n.as_f64().filter(|f| *f >= 0.0).map(|f| f as u64)),
        serde_json::Value::String(s) => s.trim().parse::<u64>().ok(),
        _ => None,
    }
}

fn split_globs(raw: &str) -> Vec<String> {
    let mut globs = Vec::new();
    let mut depth = 0i32;
    let mut current = String::new();
    for ch in raw.chars() {
        match ch {
            '{' => {
                depth += 1;
                current.push(ch);
            }
            '}' => {
                depth -= 1;
                current.push(ch);
            }
            ',' if depth <= 0 => {
                let trimmed = current.trim();
                if !trimmed.is_empty() {
                    globs.push(trimmed.to_string());
                }
                current.clear();
            }
            _ => current.push(ch),
        }
    }
    let trimmed = current.trim();
    if !trimmed.is_empty() {
        globs.push(trimmed.to_string());
    }
    globs
}

fn parse_include(value: Option<&serde_json::Value>) -> Vec<String> {
    match value {
        Some(serde_json::Value::String(s)) => split_globs(s),
        Some(serde_json::Value::Array(items)) => items
            .iter()
            .filter_map(|v| v.as_str())
            .flat_map(split_globs)
            .collect(),
        _ => Vec::new(),
    }
}

fn parse_args(args: &serde_json::Value) -> Result<SearchArgs, String> {
    let pattern = args
        .get("pattern")
        .and_then(|v| v.as_str())
        .ok_or_else(|| "Missing required 'pattern' parameter (the text or regex to search for).".to_string())?;
    if pattern.is_empty() {
        return Err("Empty pattern is not allowed.".to_string());
    }
    let path = args
        .get("path")
        .and_then(|v| v.as_str())
        .map(str::trim)
        .filter(|s| !s.is_empty())
        .unwrap_or(".")
        .to_string();
    let mode = match args
        .get("output_mode")
        .and_then(|v| v.as_str())
        .map(str::trim)
        .unwrap_or("content")
    {
        "content" | "" => OutputMode::Content,
        "files_with_matches" | "files" => OutputMode::FilesWithMatches,
        "count" => OutputMode::Count,
        other => {
            return Err(format!(
                "Invalid output_mode '{other}'. Allowed values: content, files_with_matches, count."
            ));
        }
    };
    let context = arg_u64(args, "context").map(|v| v as usize);
    let context_before = arg_u64(args, "context_before")
        .map(|v| v as usize)
        .or(context)
        .unwrap_or(DEFAULT_CONTEXT_LINES)
        .min(MAX_CONTEXT_LINES);
    let context_after = arg_u64(args, "context_after")
        .map(|v| v as usize)
        .or(context)
        .unwrap_or(DEFAULT_CONTEXT_LINES)
        .min(MAX_CONTEXT_LINES);
    let encoding = args
        .get("encoding")
        .and_then(|v| v.as_str())
        .map(str::trim)
        .filter(|s| !s.is_empty() && !s.eq_ignore_ascii_case("auto"))
        .map(str::to_string);
    let page_size = arg_u64(args, "max_results")
        .unwrap_or(DEFAULT_MAX_RESULTS)
        .clamp(1, MAX_RESULTS);
    Ok(SearchArgs {
        pattern: pattern.to_string(),
        path,
        mode,
        include: parse_include(args.get("include")),
        literal: arg_bool(args, "literal", false),
        include_hidden: arg_bool(args, "include_hidden", false),
        case_sensitive: arg_bool(args, "case_sensitive", true),
        whole_word: arg_bool(args, "whole_word", false),
        multiline: arg_bool(args, "multiline", false),
        context_before,
        context_after,
        encoding,
        page_size,
        offset: arg_u64(args, "offset").unwrap_or(0),
    })
}

fn pattern_needs_multiline(pattern: &str, literal: bool) -> bool {
    pattern.contains('\n') || (!literal && pattern.contains("\\n"))
}

fn has_regex_metachar(pattern: &str) -> bool {
    pattern
        .chars()
        .any(|c| matches!(c, '(' | ')' | '[' | ']' | '{' | '}' | '.' | '*' | '+' | '?' | '|' | '\\' | '^' | '$'))
}

fn output_budget() -> usize {
    crate::agent::tool_handler::output_compressor::tool_result_char_cap()
        .saturating_sub(FOOTER_RESERVE_BYTES)
        .clamp(MIN_OUTPUT_BYTES, MAX_OUTPUT_BYTES)
}

fn display_path(path: &Path, workspace_canon: &Path) -> String {
    match crate::util::path_relative_to(path, workspace_canon) {
        Some(rel) if !rel.as_os_str().is_empty() => rel.to_string_lossy().replace('\\', "/"),
        _ => crate::util::strip_verbatim_prefix(path.to_path_buf())
            .to_string_lossy()
            .replace('\\', "/"),
    }
}

fn near_shown_match(shown: &[u64], line: u64, before: usize, after: usize) -> bool {
    let idx = shown.partition_point(|&m| m < line);
    if let Some(&next) = shown.get(idx) {
        if next >= line && next - line <= before as u64 {
            return true;
        }
    }
    if idx > 0 {
        let prev = shown[idx - 1];
        if line - prev <= after as u64 {
            return true;
        }
    }
    false
}

struct ContentPage {
    body: String,
    last_shown: Option<u64>,
    shown_files: Vec<PathBuf>,
    clipped: bool,
}

fn render_content_page(
    outcome: &engine::SearchOutcome,
    workspace_canon: &Path,
    args: &SearchArgs,
    budget: usize,
) -> ContentPage {
    let window_end = args.offset.saturating_add(args.page_size);
    let with_context = args.context_before + args.context_after > 0;
    let mut page = ContentPage {
        body: String::new(),
        last_shown: None,
        shown_files: Vec::new(),
        clipped: false,
    };
    let mut safe_len = 0usize;
    let mut emitted_any = false;
    'files: for file in &outcome.files {
        let start = file.first_match_index;
        let end = start.saturating_add(file.match_count);
        if end <= args.offset || start >= window_end || file.lines.is_empty() {
            continue;
        }
        let mut index = start;
        let mut shown: Vec<u64> = Vec::new();
        let mut match_index: Vec<Option<u64>> = Vec::with_capacity(file.lines.len());
        for lm in &file.lines {
            if lm.is_context {
                match_index.push(None);
                continue;
            }
            if index >= args.offset && index < window_end {
                shown.push(lm.line_number);
                match_index.push(Some(index));
            } else {
                match_index.push(None);
            }
            index += 1;
        }
        if shown.is_empty() {
            continue;
        }
        let rel = display_path(&file.path, workspace_canon);
        let mut prev_line: Option<u64> = None;
        let mut last_match_line: Option<u64> = None;
        let mut file_emitted = false;
        for (lm, global) in file.lines.iter().zip(match_index.iter()) {
            let show = global.is_some()
                || near_shown_match(&shown, lm.line_number, args.context_before, args.context_after);
            if !show {
                continue;
            }
            let needs_separator = with_context
                && emitted_any
                && prev_line.is_none_or(|prev| lm.line_number > prev + 1);
            let sep = if global.is_some() { ':' } else { '-' };
            let rendered = format!("{rel}{sep}{}{sep}{}\n", lm.line_number, lm.text);
            let projected = page.body.len()
                + rendered.len()
                + if needs_separator { 3 } else { 0 };
            if projected > budget && page.last_shown.is_some() {
                page.body.truncate(safe_len);
                break 'files;
            }
            if needs_separator {
                page.body.push_str("--\n");
            }
            page.body.push_str(&rendered);
            page.clipped |= lm.clipped;
            if !file_emitted {
                page.shown_files.push(file.path.clone());
                file_emitted = true;
            }
            if let Some(idx) = global {
                page.last_shown = Some(*idx);
                last_match_line = Some(lm.line_number);
                safe_len = page.body.len();
            } else if last_match_line
                .is_some_and(|m| lm.line_number > m && lm.line_number - m <= args.context_after as u64)
            {
                safe_len = page.body.len();
            }
            prev_line = Some(lm.line_number);
            emitted_any = true;
        }
    }
    page
}

fn zero_result_hint(args: &SearchArgs, timed_out: bool) -> Option<String> {
    if timed_out {
        return Some(format!(
            "Hint: the search stopped after {TIMEOUT_SECS}s before covering every file; narrow `path` or add an `include` glob and retry."
        ));
    }
    let mut tips: Vec<String> = Vec::new();
    if !args.literal && has_regex_metachar(&args.pattern) {
        tips.push(
            "pass literal: true if the pattern is plain text (characters such as ( ) [ ] . * + ? | are regex syntax)"
                .to_string(),
        );
    }
    if args.case_sensitive && args.pattern.chars().any(char::is_alphabetic) {
        tips.push("retry with case_sensitive: false".to_string());
    }
    if !args.include.is_empty() {
        tips.push(format!(
            "check the include filter ({}), which is matched relative to `path`",
            args.include.join(", ")
        ));
    }
    if !args.include_hidden {
        tips.push(
            "set include_hidden: true to also search dot-files and dot-directories (.gitignored paths are always skipped)"
                .to_string(),
        );
    }
    if args.encoding.is_none() && !args.pattern.is_ascii() {
        tips.push(
            "set encoding (for example 'gbk' or 'shift_jis') if the files use a legacy encoding"
                .to_string(),
        );
    }
    if tips.is_empty() {
        None
    } else {
        Some(format!("Hint: {}.", tips.join("; ")))
    }
}

fn no_matches_output(args: &SearchArgs, timed_out: bool) -> String {
    match zero_result_hint(args, timed_out) {
        Some(hint) => format!("No matches found.\n{hint}"),
        None => "No matches found.".to_string(),
    }
}

fn push_footer(
    buf: &mut String,
    total_matches: u64,
    total_files: usize,
    showing: Option<(&str, u64, u64, u64)>,
) {
    let _ = write!(
        buf,
        "Total: {total_matches} matching lines in {total_files} files"
    );
    if let Some((unit, first, last, total)) = showing {
        if last < total {
            let _ = write!(
                buf,
                "\nShowing {unit} {first}-{last} of {total}; pass offset={last} to continue."
            );
        } else {
            let _ = write!(buf, "\nShowing {unit} {first}-{last} of {total}.");
        }
    }
}

fn render_output(
    outcome: &engine::SearchOutcome,
    workspace_canon: &Path,
    args: &SearchArgs,
) -> (String, Vec<PathBuf>) {
    if outcome.total_matches == 0 {
        return (no_matches_output(args, outcome.timed_out), Vec::new());
    }
    let budget = output_budget();
    let total_files = outcome.files.len();
    let mut notes: Vec<String> = Vec::new();
    if outcome.timed_out {
        notes.push(format!(
            "Note: the search stopped after {TIMEOUT_SECS}s; totals are lower bounds and some files were not searched. Narrow `path` or add an `include` glob for complete results."
        ));
    }
    let (mut buf, showing, shown_files) = match args.mode {
        OutputMode::Content => {
            if args.offset >= outcome.total_matches {
                (
                    format!(
                        "Offset {} is past the last match; valid offsets are 0-{}.\n",
                        args.offset,
                        outcome.total_matches - 1
                    ),
                    None,
                    Vec::new(),
                )
            } else {
                let page = render_content_page(outcome, workspace_canon, args, budget);
                if page.clipped {
                    notes.push(format!(
                        "Note: lines longer than {MAX_LINE_CHARS} characters are shortened around the first match; \u{2026} marks omitted text that is not part of the file."
                    ));
                }
                let showing = page.last_shown.and_then(|last| {
                    let shown_end = last + 1;
                    (args.offset > 0 || shown_end < outcome.total_matches).then_some((
                        "matches",
                        args.offset + 1,
                        shown_end,
                        outcome.total_matches,
                    ))
                });
                (page.body, showing, page.shown_files)
            }
        }
        OutputMode::FilesWithMatches | OutputMode::Count => {
            let total = total_files as u64;
            if args.offset >= total {
                (
                    format!(
                        "Offset {} is past the last file; valid offsets are 0-{}.\n",
                        args.offset,
                        total.saturating_sub(1)
                    ),
                    None,
                    Vec::new(),
                )
            } else {
                let mut body = String::new();
                let mut shown_end = args.offset;
                for file in outcome
                    .files
                    .iter()
                    .skip(usize::try_from(args.offset).unwrap_or(usize::MAX))
                    .take(usize::try_from(args.page_size).unwrap_or(usize::MAX))
                {
                    let rel = display_path(&file.path, workspace_canon);
                    let line = if args.mode == OutputMode::Count {
                        format!("{rel}:{}\n", file.match_count)
                    } else {
                        format!("{rel}\n")
                    };
                    if body.len() + line.len() > budget && shown_end > args.offset {
                        break;
                    }
                    body.push_str(&line);
                    shown_end += 1;
                }
                let showing = (args.offset > 0 || shown_end < total).then_some((
                    "files",
                    args.offset + 1,
                    shown_end,
                    total,
                ));
                (body, showing, Vec::new())
            }
        }
    };
    buf.push('\n');
    for note in &notes {
        buf.push_str(note);
        buf.push('\n');
    }
    push_footer(&mut buf, outcome.total_matches, total_files, showing);
    (buf, shown_files)
}

fn pattern_error_message(err: &engine::PatternError, args: &SearchArgs) -> String {
    if args.literal {
        format!(
            "The search pattern could not be compiled: {}. Literal searches match one line at a time; set multiline: true to search for text that spans lines.",
            err.0
        )
    } else {
        format!(
            "Invalid regular expression: {}. To search for this text literally, pass literal: true (or escape regex metacharacters such as ( ) [ ] {{ }} . * + ? | \\ ^ $ with a backslash).",
            err.0
        )
    }
}

#[async_trait]
impl Tool for ContentSearchTool {
    fn name(&self) -> &str {
        "content_search"
    }

    fn description(&self) -> &str {
        "Search file contents in the workspace with the built-in ripgrep engine. The pattern is a \
         regular expression (Rust regex syntax) unless literal=true, which searches for the exact \
         text. .gitignored paths are always skipped and hidden dot-files/directories are skipped \
         unless include_hidden=true. Results are deterministic: files in path order, lines in line \
         order. Content-mode output: match lines as `path:line:text`, context lines as \
         `path-line-text`, `--` between non-adjacent groups; paths are workspace-relative with \
         forward slashes; lines over 400 characters are shortened around the match with `\u{2026}`. \
         The output ends with `Total: X matching lines in Y files` and, when more results exist, \
         `Showing matches a-b of X; pass offset=b to continue.` max_results and offset count \
         matching lines, not context lines. Other modes: files_with_matches (one path per line) \
         and count (`path:count`), both paged by file. Zero results print `No matches found.` \
         plus at most one hint line. Example: pattern='fn main', include='*.rs'."
    }

    fn parameters_schema(&self) -> serde_json::Value {
        json!({
            "type": "object",
            "properties": {
                "pattern": {
                    "type": "string",
                    "description": "Regular expression to search for, or plain text when literal=true"
                },
                "literal": {
                    "type": "boolean",
                    "description": "Treat the pattern as plain text instead of a regex. Default false",
                    "default": false
                },
                "path": {
                    "type": "string",
                    "description": "File or directory to search: relative to the workspace root, or an absolute path inside it. Defaults to '.'",
                    "default": "."
                },
                "output_mode": {
                    "type": "string",
                    "description": "'content' (matching lines with context), 'files_with_matches' (paths only) or 'count' (matching lines per file)",
                    "enum": ["content", "files_with_matches", "count"],
                    "default": "content"
                },
                "include": {
                    "type": "string",
                    "description": "Glob filter matched relative to `path`, e.g. '*.rs', '*.{ts,tsx}' or 'src/**/*.go'. Separate several globs with commas; prefix with '!' to exclude"
                },
                "include_hidden": {
                    "type": "boolean",
                    "description": "Also search hidden dot-files and dot-directories (.git is never searched). Default false",
                    "default": false
                },
                "case_sensitive": {
                    "type": "boolean",
                    "description": "Case-sensitive matching. Default true",
                    "default": true
                },
                "whole_word": {
                    "type": "boolean",
                    "description": "Only match whole words. Default false",
                    "default": false
                },
                "context_before": {
                    "type": "integer",
                    "description": "Context lines before each match (content mode). Default 3, max 50",
                    "default": 3
                },
                "context_after": {
                    "type": "integer",
                    "description": "Context lines after each match (content mode). Default 3, max 50",
                    "default": 3
                },
                "multiline": {
                    "type": "boolean",
                    "description": "Let the pattern span lines ('.' also matches newlines). Enabled automatically when the pattern contains a line break",
                    "default": false
                },
                "encoding": {
                    "type": "string",
                    "description": "Force a text encoding such as 'gbk', 'shift_jis' or 'utf-16'. Default: UTF-8 with BOM detection"
                },
                "max_results": {
                    "type": "integer",
                    "description": "Page size: matching lines in content mode, files in the other modes. Default 50, max 1000",
                    "default": 50
                },
                "offset": {
                    "type": "integer",
                    "description": "Skip this many matching lines (content mode) or files (other modes); use the value suggested by the 'Showing ...' footer line. Default 0",
                    "default": 0
                }
            },
            "required": ["pattern"]
        })
    }

    fn mcp_safe(&self) -> bool {
        true
    }

    fn effect(&self) -> crate::tools::ToolEffect {
        crate::tools::ToolEffect::ReadOnly
    }

    async fn execute(&self, args: serde_json::Value) -> anyhow::Result<ToolResult> {
        let parsed = match parse_args(&args) {
            Ok(parsed) => parsed,
            Err(message) => return Ok(failure(message)),
        };

        if self.security.is_rate_limited() {
            return Ok(failure("Rate limit exceeded: too many actions in the last hour"));
        }

        if !self.security.is_path_allowed(&parsed.path) {
            return Ok(failure(format!(
                "Path '{}' is not allowed by the security policy. Search inside the workspace (relative paths resolve from the workspace root).",
                parsed.path
            )));
        }

        if !self.security.record_action() {
            return Ok(failure("Rate limit exceeded: action budget exhausted"));
        }

        let resolved = self.security.resolve_tool_path(&parsed.path);
        let workspace = self.security.workspace_dir();
        let (resolved_canon, workspace_canon) = tokio::task::spawn_blocking(move || {
            let resolved = std::fs::canonicalize(&resolved);
            let workspace_canon = std::fs::canonicalize(&workspace).unwrap_or(workspace);
            (resolved, workspace_canon)
        })
        .await
        .map_err(|e| anyhow::anyhow!("content_search canonicalize join error: {e}"))?;
        let resolved_canon = match resolved_canon {
            Ok(p) => p,
            Err(e) => {
                return Ok(failure(format!(
                    "Cannot search '{}': {e}. Pass an existing file or directory, relative to the workspace root (e.g. 'src') or absolute inside it.",
                    parsed.path
                )));
            }
        };
        if !self.security.is_resolved_path_allowed(&resolved_canon) {
            return Ok(failure(
                self.security.resolved_path_violation_message(&resolved_canon),
            ));
        }

        let content_mode = parsed.mode == OutputMode::Content;
        let request = engine::SearchRequest {
            root: resolved_canon,
            pattern: parsed.pattern.clone(),
            fixed_string: parsed.literal,
            case_sensitive: parsed.case_sensitive,
            smart_case: false,
            whole_word: parsed.whole_word,
            multiline: parsed.multiline || pattern_needs_multiline(&parsed.pattern, parsed.literal),
            include_globs: parsed.include.clone(),
            respect_ignore: true,
            include_hidden: parsed.include_hidden,
            max_file_size: None,
            max_count_per_file: None,
            context_before: if content_mode { parsed.context_before } else { 0 },
            context_after: if content_mode { parsed.context_after } else { 0 },
            encoding: parsed.encoding.clone(),
            timeout: Some(std::time::Duration::from_secs(TIMEOUT_SECS)),
            max_total_matches: u64::MAX,
            collect_lines: content_mode,
        };
        let window = engine::MatchWindow {
            skip: if content_mode { parsed.offset } else { 0 },
            take: if content_mode { parsed.page_size } else { 0 },
            max_line_chars: Some(MAX_LINE_CHARS),
        };

        let outcome = tokio::task::spawn_blocking(move || engine::search_window(&request, &window))
            .await
            .map_err(|e| anyhow::anyhow!("content_search join error: {e}"))?;
        let outcome = match outcome {
            Ok(outcome) => outcome,
            Err(e) => {
                let message = match e.downcast_ref::<engine::PatternError>() {
                    Some(pattern_error) => pattern_error_message(pattern_error, &parsed),
                    None => format!("Search failed: {e:#}"),
                };
                return Ok(failure(message));
            }
        };

        let (output, shown_files) = render_output(&outcome, &workspace_canon, &parsed);
        for path in &shown_files {
            crate::session::record_observed_for_current_session(path);
        }

        Ok(ToolResult {
            success: true,
            output,
            error: None,
        })
    }
}
