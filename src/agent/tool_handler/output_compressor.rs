// SPDX-License-Identifier: MIT
// Copyright (c) 2025-2026 SenWeaver
// Licensed under the MIT License.

use schemars::JsonSchema;
use serde::{Deserialize, Serialize};
use std::borrow::Cow;
use std::collections::HashMap;
use std::path::PathBuf;
use std::sync::OnceLock;

const MIN_TOOL_RESULT_CHARS: usize = 8_192;
const ARCHIVE_MAX_BYTES: usize = 8 * 1024 * 1024 - 1024;
const COMPACTED_ARCHIVE_MIN_BYTES: usize = 2_048;
const MARKER_SLACK: usize = 8;

const CONTEXT_WINDOW_SHARE_DIVISOR: usize = 8;
const MAX_TRACKED_CONTEXT_WINDOWS: usize = 1024;

static MODEL_CONTEXT_WINDOWS: std::sync::LazyLock<parking_lot::Mutex<HashMap<String, usize>>> =
    std::sync::LazyLock::new(|| parking_lot::Mutex::new(HashMap::new()));

pub fn note_model_context_window(window_tokens: usize) {
    if window_tokens == 0 {
        return;
    }
    let Some(ctx) = crate::session::current_session_context() else {
        return;
    };
    let mut windows = MODEL_CONTEXT_WINDOWS.lock();
    if windows.len() >= MAX_TRACKED_CONTEXT_WINDOWS && !windows.contains_key(&ctx.session_id) {
        windows.clear();
    }
    windows.insert(ctx.session_id, window_tokens);
}

fn context_window_char_share() -> Option<usize> {
    let ctx = crate::session::current_session_context()?;
    let window_tokens = MODEL_CONTEXT_WINDOWS.lock().get(&ctx.session_id).copied()?;
    Some((window_tokens / CONTEXT_WINDOW_SHARE_DIVISOR).saturating_mul(4))
}

pub fn tool_result_char_cap() -> usize {
    let configured_tokens = crate::services::try_get_services()
        .map(|svc| svc.config().token_budget.max_tool_result_tokens)
        .filter(|tokens| *tokens > 0)
        .unwrap_or_else(crate::agent::token::budget::default_max_tool_result_tokens);
    let ceiling = configured_tokens.saturating_mul(4);
    let budgeted = crate::agent::token::optimizer::active_optimizer()
        .map(|optimizer| optimizer.max_tool_result_chars())
        .filter(|cap| *cap > 0)
        .map_or(ceiling, |cap| cap.min(ceiling));
    context_window_char_share()
        .map_or(budgeted, |share| budgeted.min(share))
        .max(MIN_TOOL_RESULT_CHARS)
}

pub fn cap_tool_result(tool_name: &str, text: &str, success: bool) -> String {
    fit_to_cap(tool_name, text, text, tool_result_char_cap(), success, None)
}

fn fit_to_cap(
    tool_name: &str,
    original: &str,
    text: &str,
    max_chars: usize,
    success: bool,
    tee_path: Option<&PathBuf>,
) -> String {
    if text.len() <= max_chars {
        return text.to_string();
    }
    let archived = archive_full_output(original);
    let marker = truncation_marker(original, archived.as_ref(), tee_path);
    let budget = max_chars.saturating_sub(marker.len() + MARKER_SLACK);
    let body = if success {
        head_tail_body(text, budget)
    } else {
        compress_failure_output(tool_name, text, budget)
    };
    format!("{body}\n\n{marker}")
}

struct ArchivedOutput {
    id: String,
    archived_chars: usize,
}

fn archive_full_output(original: &str) -> Option<ArchivedOutput> {
    let slice = crate::util::truncate_str_bytes(original, ARCHIVE_MAX_BYTES);
    let id = crate::agent::history::blob_store::put(slice)?;
    Some(ArchivedOutput {
        id,
        archived_chars: slice.chars().count(),
    })
}

fn truncation_marker(
    original: &str,
    archived: Option<&ArchivedOutput>,
    tee_path: Option<&PathBuf>,
) -> String {
    let total_chars = original.chars().count();
    let mut marker = match archived {
        Some(blob) if blob.archived_chars < total_chars => format!(
            "[Output truncated: {total_chars} chars in total. The first {} chars are archived as blob {}; call tool_result_expand with id=\"{}\" (page with offset_chars) to read the omitted parts.",
            blob.archived_chars, blob.id, blob.id
        ),
        Some(blob) => format!(
            "[Output truncated: {total_chars} chars in total. Full output archived as blob {}; call tool_result_expand with id=\"{}\" (page with offset_chars) to read the omitted parts.",
            blob.id, blob.id
        ),
        None => format!(
            "[Output truncated: {total_chars} chars in total; the omitted parts could not be archived. Re-run the tool with narrower arguments to see them."
        ),
    };
    if let Some(path) = tee_path {
        marker.push_str(&format!(" A copy was also saved to {}.", path.display()));
    }
    marker.push(']');
    marker
}

fn head_tail_body(text: &str, budget: usize) -> String {
    if text.len() <= budget {
        return text.to_string();
    }
    let marker_reserve = 96usize;
    let usable = budget.saturating_sub(marker_reserve);
    let head_target = crate::util::floor_char_boundary(text, usable * 7 / 10);
    let head_end = text[..head_target]
        .rfind('\n')
        .filter(|&idx| idx >= head_target / 2)
        .unwrap_or(head_target);
    let tail_budget = usable.saturating_sub(head_end);
    let tail_floor = crate::util::ceil_char_boundary(text, text.len().saturating_sub(tail_budget));
    let tail_start = text[tail_floor..]
        .find('\n')
        .map(|idx| tail_floor + idx + 1)
        .filter(|&idx| idx < text.len() && idx - tail_floor <= tail_budget / 2)
        .unwrap_or(tail_floor)
        .max(head_end);
    let omitted = &text[head_end..tail_start];
    let mut out = String::with_capacity(budget);
    out.push_str(&text[..head_end]);
    out.push_str(&format!(
        "\n\u{2026} [{} lines / {} bytes omitted] \u{2026}\n",
        omitted.matches('\n').count(),
        omitted.len()
    ));
    out.push_str(&text[tail_start..]);
    if out.len() > budget {
        return crate::util::truncate_str_bytes(&out, budget).to_string();
    }
    out
}

fn error_line_regex() -> &'static regex::Regex {
    static RE: OnceLock<regex::Regex> = OnceLock::new();
    RE.get_or_init(|| {
        regex::Regex::new(
            r#"(?i)(\berr(or)?s?\b|\bwarn(ing)?s?\b|\bfail(ed|ure|ures|s)?\b|\bpanic(ked|s)?\b|\btraceback\b|\bexception\b|\bfatal\b|\bexit (code|status)\b|\bexited with\b|\bassert(ion)?\b|\babort(ed)?\b|\bdenied\b|\bsegmentation fault\b|\bstack overflow\b|\btimed out\b|\bundefined\b|\bcannot\b|\bcould not\b|\bunable to\b|\bnot found\b|^\s*-->\s|^\s+at\s|^\s*File ".+", line \d+|\berror\[E\d+\])"#,
        )
        .expect("error line regex must compile")
    })
}

fn is_command_tool(tool_name: &str) -> bool {
    matches!(
        tool_name,
        "shell"
            | "powershell"
            | "background_status"
            | "background_logs"
            | "background_wait"
            | "claude_code"
            | "claude_code_runner"
            | "codex_cli"
            | "gemini_cli"
            | "opencode_cli"
            | "git_operations"
            | "diagnostics"
    )
}

fn clip_long_line(line: &str, max_len: usize) -> Cow<'_, str> {
    if line.len() <= max_len {
        return Cow::Borrowed(line);
    }
    let keep = max_len.saturating_sub(48) / 2;
    let head = crate::util::truncate_str_bytes(line, keep);
    let tail_start = crate::util::ceil_char_boundary(line, line.len().saturating_sub(keep));
    Cow::Owned(format!(
        "{head} \u{2026} [{} bytes omitted] \u{2026} {}",
        tail_start.saturating_sub(head.len()),
        &line[tail_start..]
    ))
}

fn head_tail_fallback(text: &str, max_chars: usize) -> String {
    match crate::util::truncate_head_tail(text, max_chars.saturating_sub(128), 40) {
        Some(out) if out.len() <= max_chars => out,
        _ => crate::util::truncate_str_bytes(text, max_chars).to_string(),
    }
}

pub fn compress_failure_output(tool_name: &str, text: &str, max_chars: usize) -> String {
    if text.len() <= max_chars {
        return text.to_string();
    }
    if max_chars < 512 {
        return head_tail_fallback(text, max_chars);
    }
    let max_line = (max_chars / 8).max(256);
    let lines: Vec<Cow<'_, str>> = text
        .split('\n')
        .map(|line| clip_long_line(line, max_line))
        .collect();
    if lines.len() < 3 {
        return head_tail_fallback(text, max_chars);
    }
    let (head_pct, tail_pct) = if is_command_tool(tool_name) {
        (20, 45)
    } else {
        (35, 30)
    };
    let usable = max_chars.saturating_sub(192);
    let head_budget = usable * head_pct / 100;
    let tail_budget = usable * tail_pct / 100;
    let mut keep = vec![false; lines.len()];

    let mut head_used = 0usize;
    let mut head_end = 0usize;
    for (i, line) in lines.iter().enumerate() {
        let cost = line.len() + 1;
        if head_used + cost > head_budget {
            break;
        }
        keep[i] = true;
        head_used += cost;
        head_end = i + 1;
    }

    let mut tail_used = 0usize;
    let mut tail_start = lines.len();
    for i in (head_end..lines.len()).rev() {
        let cost = lines[i].len() + 1;
        if tail_used + cost > tail_budget {
            break;
        }
        keep[i] = true;
        tail_used += cost;
        tail_start = i;
    }

    let focus_budget = usable.saturating_sub(head_used + tail_used);
    let mut focus_used = 0usize;
    let pattern = error_line_regex();
    let mut i = head_end;
    while i < tail_start {
        if !pattern.is_match(&lines[i]) {
            i += 1;
            continue;
        }
        let from = i.saturating_sub(1).max(head_end);
        let to = (i + 3).min(tail_start.saturating_sub(1));
        let cost: usize = (from..=to)
            .filter(|&j| !keep[j])
            .map(|j| lines[j].len() + 1)
            .sum::<usize>()
            + 48;
        if focus_used + cost > focus_budget {
            break;
        }
        for flag in keep.iter_mut().take(to + 1).skip(from) {
            *flag = true;
        }
        focus_used += cost;
        i = to + 1;
    }

    let mut out = String::with_capacity(max_chars);
    let mut idx = 0usize;
    while idx < lines.len() {
        if keep[idx] {
            out.push_str(&lines[idx]);
            out.push('\n');
            idx += 1;
            continue;
        }
        let start = idx;
        while idx < lines.len() && !keep[idx] {
            idx += 1;
        }
        let omitted_bytes: usize = lines[start..idx].iter().map(|l| l.len() + 1).sum();
        out.push_str(&format!(
            "\u{2026} [{} lines / {omitted_bytes} bytes omitted] \u{2026}\n",
            idx - start
        ));
    }
    if !text.ends_with('\n') && out.ends_with('\n') {
        out.pop();
    }
    if out.len() > max_chars {
        return head_tail_fallback(&out, max_chars);
    }
    out
}

#[derive(Debug, Clone, Serialize, Deserialize, JsonSchema)]
pub struct ToolOutputCompressorConfig {
    #[serde(default = "default_true")]
    pub enabled: bool,

    #[serde(default = "default_max_output_chars")]
    pub max_output_chars: usize,

    #[serde(default)]
    pub tool_limits: HashMap<String, usize>,

    #[serde(default)]
    pub strip_comments: bool,

    #[serde(default = "default_true")]
    pub dedup_lines: bool,

    #[serde(default)]
    pub error_focus: bool,

    #[serde(default = "default_true")]
    pub json_compact: bool,

    #[serde(default)]
    pub tee_enabled: bool,

    #[serde(default)]
    pub tee_dir: Option<String>,

    #[serde(default = "default_tee_max_files")]
    pub tee_max_files: usize,
}

fn default_max_output_chars() -> usize {
    50_000
}
fn default_true() -> bool {
    true
}
fn default_tee_max_files() -> usize {
    20
}

impl Default for ToolOutputCompressorConfig {
    fn default() -> Self {
        Self {
            enabled: true,
            max_output_chars: default_max_output_chars(),
            tool_limits: HashMap::new(),
            strip_comments: false,
            dedup_lines: true,
            error_focus: false,
            json_compact: true,
            tee_enabled: false,
            tee_dir: None,
            tee_max_files: default_tee_max_files(),
        }
    }
}

pub struct ToolOutputCompressor {
    config: ToolOutputCompressorConfig,
    tee_dir: Option<PathBuf>,
}

pub struct CompressionResult {
    pub output: String,
    pub original_chars: usize,
    pub compressed_chars: usize,
    pub tee_path: Option<PathBuf>,
    pub strategies_applied: Vec<&'static str>,
}

impl CompressionResult {
    pub fn savings_pct(&self) -> f64 {
        if self.original_chars == 0 {
            return 0.0;
        }
        (1.0 - self.compressed_chars as f64 / self.original_chars as f64) * 100.0
    }

    pub fn estimated_tokens_saved(&self) -> usize {
        let chars_saved = self.original_chars.saturating_sub(self.compressed_chars);
        chars_saved / 4
    }
}

impl ToolOutputCompressor {
    pub fn new(config: ToolOutputCompressorConfig) -> Self {
        let tee_dir = config.tee_dir.as_ref().map(PathBuf::from).or_else(|| {
            std::env::temp_dir()
                .join("senwork-tee")
                .to_str()
                .map(PathBuf::from)
        });

        Self { config, tee_dir }
    }

    pub fn is_disabled(&self) -> bool {
        !self.config.enabled
    }

    pub fn compress(&self, tool_name: &str, output: &str) -> CompressionResult {
        if output.is_empty() {
            return CompressionResult {
                output: String::new(),
                original_chars: 0,
                compressed_chars: 0,
                tee_path: None,
                strategies_applied: vec![],
            };
        }
        if !self.config.enabled {
            let capped = cap_tool_result(tool_name, output, true);
            let strategies_applied = if capped.len() == output.len() {
                vec![]
            } else {
                vec!["truncated"]
            };
            return CompressionResult {
                original_chars: output.len(),
                compressed_chars: capped.len(),
                output: capped,
                tee_path: None,
                strategies_applied,
            };
        }

        let original_chars = output.len();
        let max_chars = self.effective_max_chars(tool_name);
        let mut result = output.to_string();
        let mut strategies: Vec<&'static str> = Vec::new();

        if self.config.dedup_lines && max_chars > 0 && result.len() > max_chars {
            let before = result.len();
            result = dedup_lines(&result);
            if result.len() < before {
                strategies.push("line_dedup");
            }
        }

        if self.config.json_compact
            && max_chars > 0
            && result.len() > max_chars
            && looks_like_json(&result)
        {
            let before = result.len();
            result = compact_json(&result);
            if result.len() < before {
                strategies.push("json_compact");
            }
        }

        if self.config.strip_comments && is_code_tool(tool_name) {
            let before = result.len();
            result = strip_code_comments(&result);
            if result.len() < before {
                strategies.push("strip_comments");
            }
        }

        if self.config.error_focus && is_verbose_tool(tool_name) && result.len() > max_chars {
            let extracted = extract_errors(&result);
            if !extracted.is_empty() && extracted.len() < result.len() {
                result = extracted;
                strategies.push("error_focus");
            }
        }

        let mut tee_path = None;
        if result.len() > max_chars {
            if self.config.tee_enabled {
                tee_path = self.write_tee(tool_name, output);
            }
            result = fit_to_cap(tool_name, output, &result, max_chars, true, tee_path.as_ref());
            strategies.push("truncated");
        } else if result != output && output.len() >= COMPACTED_ARCHIVE_MIN_BYTES {
            if let Some(blob) = archive_full_output(output) {
                let note = format!(
                    "\n\n[Output compacted ({}). The original {} chars are archived as blob {}; call tool_result_expand with id=\"{}\" to read them verbatim.]",
                    strategies.join(", "),
                    blob.archived_chars,
                    blob.id,
                    blob.id
                );
                if result.len() + note.len() <= max_chars {
                    result.push_str(&note);
                }
            }
        }

        let compressed_chars = result.len();

        CompressionResult {
            output: result,
            original_chars,
            compressed_chars,
            tee_path,
            strategies_applied: strategies,
        }
    }

    fn max_chars_for_tool(&self, tool_name: &str) -> usize {
        self.config
            .tool_limits
            .get(tool_name)
            .copied()
            .unwrap_or(self.config.max_output_chars)
    }

    fn effective_max_chars(&self, tool_name: &str) -> usize {
        let budget = tool_result_char_cap();
        match self.max_chars_for_tool(tool_name) {
            0 => budget,
            configured => configured.min(budget),
        }
    }

    fn write_tee(&self, tool_name: &str, full_output: &str) -> Option<PathBuf> {
        let dir = self.tee_dir.as_ref()?;
        if std::fs::create_dir_all(dir).is_err() {
            return None;
        }

        self.rotate_tee_files(dir);

        let timestamp = chrono::Utc::now().format("%Y%m%d_%H%M%S");
        let filename = format!("{}_{}.txt", tool_name, timestamp);
        let path = dir.join(&filename);

        let max_tee_size = 1_048_576;
        let content = if full_output.len() > max_tee_size {
            crate::util::truncate_str_bytes(full_output, max_tee_size)
        } else {
            full_output
        };

        match std::fs::write(&path, content) {
            Ok(()) => Some(path),
            Err(_) => None,
        }
    }

    fn rotate_tee_files(&self, dir: &std::path::Path) {
        let max = self.config.tee_max_files;
        if max == 0 {
            return;
        }

        let mut entries: Vec<_> = std::fs::read_dir(dir)
            .ok()
            .into_iter()
            .flatten()
            .filter_map(|e| e.ok())
            .filter(|e| e.path().extension().map_or(false, |ext| ext == "txt"))
            .collect();

        if entries.len() < max {
            return;
        }

        entries.sort_by_key(|e| {
            e.metadata()
                .ok()
                .and_then(|m| m.modified().ok())
                .unwrap_or(std::time::SystemTime::UNIX_EPOCH)
        });

        let to_remove = entries.len().saturating_sub(max - 1);
        for entry in entries.into_iter().take(to_remove) {
            let _ = std::fs::remove_file(entry.path());
        }
    }
}

fn dedup_lines(text: &str) -> String {
    let lines: Vec<&str> = text.lines().collect();
    if lines.len() < 5 {
        return text.to_string();
    }

    let mut result = Vec::new();
    let mut i = 0;

    while i < lines.len() {
        let line = lines[i];
        let mut count = 1usize;

        while i + count < lines.len() && lines[i + count] == line {
            count += 1;
        }

        if count > 2 {
            result.push(line.to_string());
            result.push(format!("  ... (repeated {} more times)", count - 1));
            i += count;
        } else {
            result.push(line.to_string());
            i += 1;
        }
    }

    result.join("\n")
}

fn compact_json(text: &str) -> String {
    let trimmed = text.trim();

    let parsed: serde_json::Value = match serde_json::from_str(trimmed) {
        Ok(v) => v,
        Err(_) => return text.to_string(),
    };

    let compacted = compact_json_value(&parsed, 0);
    serde_json::to_string_pretty(&compacted).unwrap_or_else(|_| text.to_string())
}

fn compact_json_value(value: &serde_json::Value, depth: usize) -> serde_json::Value {
    match value {
        serde_json::Value::String(s) => {
            if s.len() > 200 {
                serde_json::Value::String(format!(
                    "{}... ({} chars)",
                    s.chars().take(100).collect::<String>(),
                    s.len()
                ))
            } else {
                value.clone()
            }
        }
        serde_json::Value::Array(arr) => {
            if arr.len() > 5 && depth > 0 {
                let first_three: Vec<serde_json::Value> = arr
                    .iter()
                    .take(3)
                    .map(|v| compact_json_value(v, depth + 1))
                    .collect();
                let mut result = first_three;
                result.push(serde_json::Value::String(format!(
                    "... ({} more items)",
                    arr.len() - 3
                )));
                serde_json::Value::Array(result)
            } else {
                serde_json::Value::Array(
                    arr.iter()
                        .map(|v| compact_json_value(v, depth + 1))
                        .collect(),
                )
            }
        }
        serde_json::Value::Object(obj) => {
            let compacted: serde_json::Map<String, serde_json::Value> = obj
                .iter()
                .map(|(k, v)| (k.clone(), compact_json_value(v, depth + 1)))
                .collect();
            serde_json::Value::Object(compacted)
        }
        _ => value.clone(),
    }
}

fn strip_code_comments(text: &str) -> String {
    let mut result = Vec::new();
    let mut in_block_comment = false;
    let mut consecutive_empty = 0u32;

    for line in text.lines() {
        let trimmed = line.trim();

        if in_block_comment {
            if trimmed.contains("*/") {
                in_block_comment = false;
            }
            continue;
        }

        if trimmed.starts_with("/*") && !trimmed.contains("*/") {
            in_block_comment = true;
            continue;
        }

        if trimmed.starts_with("/*") && trimmed.ends_with("*/") {
            continue;
        }

        if trimmed.starts_with("//") && !trimmed.starts_with("///") && !trimmed.starts_with("//!") {
            continue;
        }

        if trimmed.starts_with('#') && !trimmed.starts_with("#!") && !trimmed.starts_with("#[") {
            continue;
        }

        if trimmed.is_empty() {
            consecutive_empty += 1;
            if consecutive_empty <= 2 {
                result.push(line.to_string());
            }
        } else {
            consecutive_empty = 0;
            result.push(line.to_string());
        }
    }

    result.join("\n")
}

fn extract_errors(text: &str) -> String {
    let error_patterns = [
        "error",
        "Error",
        "ERROR",
        "warning",
        "Warning",
        "WARN",
        "failed",
        "Failed",
        "FAILED",
        "panic",
        "PANIC",
        "traceback",
        "Traceback",
        "exception",
        "Exception",
        "fatal",
        "Fatal",
        "FATAL",
        "deny",
        "Deny",
    ];

    let lines: Vec<&str> = text.lines().collect();
    let mut selected = Vec::new();
    let mut context_after = 0u32;

    for (i, line) in lines.iter().enumerate() {
        let is_error = error_patterns.iter().any(|p| line.contains(p));

        if is_error {
            if i > 0 && (selected.is_empty() || selected.last() != Some(&(i - 1))) {
                selected.push(i - 1);
            }
            selected.push(i);
            context_after = 3;
        } else if context_after > 0 {
            selected.push(i);
            context_after -= 1;
        }
    }

    if selected.is_empty() {
        return String::new();
    }

    selected.sort_unstable();
    selected.dedup();

    let total_lines = lines.len();
    let mut result = Vec::new();
    let mut last_idx: Option<usize> = None;

    for &idx in &selected {
        if idx >= total_lines {
            continue;
        }
        if let Some(last) = last_idx {
            if idx > last + 1 {
                result.push(format!("  ... ({} lines skipped)", idx - last - 1));
            }
        }
        result.push(lines[idx].to_string());
        last_idx = Some(idx);
    }

    let selected_count = selected.len();
    result.push(format!(
        "\n[Error-focused extraction: {} of {} lines shown]",
        selected_count, total_lines
    ));

    result.join("\n")
}

fn is_code_tool(tool_name: &str) -> bool {
    matches!(
        tool_name,
        "file_read" | "content_search" | "glob_search" | "read_skill"
    )
}

fn is_verbose_tool(tool_name: &str) -> bool {
    matches!(
        tool_name,
        "shell"
            | "delegate"
            | "llm_task"
            | "swarm"
            | "claude_code"
            | "claude_code_runner"
            | "codex_cli"
            | "gemini_cli"
    )
}

fn looks_like_json(text: &str) -> bool {
    let trimmed = text.trim();
    (trimmed.starts_with('{') && trimmed.ends_with('}'))
        || (trimmed.starts_with('[') && trimmed.ends_with(']'))
}
