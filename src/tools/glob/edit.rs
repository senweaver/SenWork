// SPDX-License-Identifier: MIT
// Copyright (c) 2025-2026 SenWeaver
// Licensed under the MIT License.

use std::path::{Path, PathBuf};
use std::sync::Arc;

use async_trait::async_trait;
use regex::{Regex, RegexBuilder};
use serde_json::json;
use sha2::{Digest, Sha256};

use super::super::changeset::{
    self, CommitRequest, DiffBudget, FileChange, PathDisplay, TextFile, tool_error, tool_success,
};
use super::super::edit_history::EditHistory;
use super::super::traits::{Tool, ToolResult};
use super::WorkspaceGlob;
use crate::apply_model::{EditOrigin, OpsApplier};
use crate::security::SecurityPolicy;

const DEFAULT_MAX_FILES: u64 = 100;
const MAX_FILES_CAP: u64 = 1000;
const MAX_GLOB_MATCHES: usize = 50_000;
const WALK_BUDGET_SECS: u64 = 30;
const PREVIEW_DIFFS: usize = 3;
const APPLY_DIFFS: usize = 10;
const DIFF_BYTES: usize = 64 * 1024;
const MAX_BATCH_BYTES: u64 = 256 * 1024 * 1024;

pub struct GlobEditTool {
    security: Arc<SecurityPolicy>,
    ops_applier: Arc<OpsApplier>,
    edit_history: Option<Arc<EditHistory>>,
}

struct GlobEditArgs {
    pattern: String,
    old_string: String,
    new_string: String,
    regex: bool,
    word_boundary: bool,
    max_files: usize,
    confirm_token: Option<String>,
}

struct Replacer {
    regex: Regex,
    literal: bool,
    word_boundary: bool,
    new_string: String,
}

fn literal_pattern(old: &str) -> String {
    old.replace("\r\n", "\n")
        .split('\n')
        .map(regex::escape)
        .collect::<Vec<_>>()
        .join(r"\r?\n")
}

fn is_word_char(c: char) -> bool {
    c.is_alphanumeric() || c == '_'
}

fn is_word_bounded(text: &str, start: usize, end: usize) -> bool {
    let matched = &text[start..end];
    let starts_word = matched.chars().next().is_some_and(is_word_char);
    let ends_word = matched.chars().next_back().is_some_and(is_word_char);
    let before_ok = !starts_word || !text[..start].chars().next_back().is_some_and(is_word_char);
    let after_ok = !ends_word || !text[end..].chars().next().is_some_and(is_word_char);
    before_ok && after_ok
}

fn next_char_boundary(text: &str, idx: usize) -> usize {
    text[idx..]
        .chars()
        .next()
        .map(|c| idx + c.len_utf8())
        .unwrap_or(text.len() + 1)
}

impl Replacer {
    fn build(args: &GlobEditArgs) -> Result<Self, String> {
        let pattern = if args.regex {
            args.old_string.clone()
        } else {
            literal_pattern(&args.old_string)
        };
        let regex = RegexBuilder::new(&pattern)
            .multi_line(true)
            .crlf(true)
            .size_limit(32 * 1024 * 1024)
            .build()
            .map_err(|e| {
                if args.regex {
                    format!("old_string is not a valid Rust regex: {e}")
                } else {
                    format!("old_string cannot be searched: {e}")
                }
            })?;
        Ok(Self {
            regex,
            literal: !args.regex,
            word_boundary: args.word_boundary,
            new_string: args.new_string.clone(),
        })
    }

    fn replace(&self, text: &str) -> Option<(String, usize)> {
        let dominant = crate::tools::file::eol::dominant_eol(text);
        let mut out = String::with_capacity(text.len() + 64);
        let mut last = 0usize;
        let mut count = 0usize;
        let mut pos = 0usize;
        while pos <= text.len() {
            let Some(caps) = self.regex.captures_at(text, pos) else {
                break;
            };
            let Some(whole) = caps.get(0) else {
                break;
            };
            if whole.start() == whole.end() {
                pos = next_char_boundary(text, whole.end());
                continue;
            }
            if self.word_boundary && !is_word_bounded(text, whole.start(), whole.end()) {
                pos = next_char_boundary(text, whole.start());
                continue;
            }
            let mut replacement = String::new();
            if self.literal {
                replacement.push_str(&self.new_string);
            } else {
                caps.expand(&self.new_string, &mut replacement);
            }
            if replacement.contains('\n') {
                let matched = whole.as_str();
                let eol = if matched.contains("\r\n") {
                    "\r\n"
                } else if matched.contains('\n') {
                    "\n"
                } else {
                    dominant
                };
                replacement = crate::tools::file::eol::adapt_text_to_eol(&replacement, eol);
            }
            out.push_str(&text[last..whole.start()]);
            out.push_str(&replacement);
            last = whole.end();
            pos = whole.end();
            count += 1;
        }
        if count == 0 {
            return None;
        }
        out.push_str(&text[last..]);
        Some((out, count))
    }
}

struct Candidate {
    resolved: PathBuf,
    relative: String,
    original: TextFile,
    size: u64,
    mtime_ms: u128,
    updated: String,
    count: usize,
}

#[derive(Default)]
struct ScanResult {
    candidates: Vec<Candidate>,
    scanned: usize,
    skipped_binary: usize,
    skipped_large: usize,
    skipped_undecodable: usize,
    skipped_policy: usize,
    matching_files: usize,
    matching_total: usize,
}

impl ScanResult {
    fn skipped(&self) -> usize {
        self.skipped_binary + self.skipped_large + self.skipped_undecodable + self.skipped_policy
    }
}

fn scan_workspace(
    security: &SecurityPolicy,
    root: &Path,
    glob: &WorkspaceGlob,
    replacer: &Replacer,
    max_files: usize,
) -> Result<ScanResult, String> {
    let walk = glob.walk(
        root,
        MAX_GLOB_MATCHES,
        std::time::Duration::from_secs(WALK_BUDGET_SECS),
    )?;
    let mut result = ScanResult::default();
    for file in walk.files {
        result.scanned += 1;
        let Ok(meta) = std::fs::metadata(&file.absolute) else {
            result.skipped_undecodable += 1;
            continue;
        };
        if meta.len() > changeset::MAX_EDIT_FILE_BYTES {
            result.skipped_large += 1;
            continue;
        }
        let Ok(bytes) = std::fs::read(&file.absolute) else {
            result.skipped_undecodable += 1;
            continue;
        };
        if crate::tools::file::encoding::is_probably_binary(&bytes) {
            result.skipped_binary += 1;
            continue;
        }
        let Ok((text, label)) = crate::tools::file::encoding::decode_for_edit(&bytes) else {
            result.skipped_undecodable += 1;
            continue;
        };
        let Some((updated, count)) = replacer.replace(&text) else {
            continue;
        };
        if updated == text {
            continue;
        }
        let allowed = security.is_path_allowed(&file.absolute.to_string_lossy());
        let resolved = match changeset::secure_target(security, &file.absolute) {
            Ok(resolved) if allowed => resolved,
            _ => {
                result.skipped_policy += 1;
                continue;
            }
        };
        result.matching_files += 1;
        result.matching_total += count;
        if result.candidates.len() >= max_files {
            continue;
        }
        let mtime_ms = meta
            .modified()
            .ok()
            .and_then(|t| t.duration_since(std::time::UNIX_EPOCH).ok())
            .map(|d| d.as_millis())
            .unwrap_or(0);
        result.candidates.push(Candidate {
            resolved,
            relative: file.relative,
            original: TextFile {
                text,
                label,
                sha256: crate::apply_model::edit_op::sha256_hex(&bytes),
            },
            size: bytes.len() as u64,
            mtime_ms,
            updated,
            count,
        });
    }
    Ok(result)
}

fn compute_token(root: &Path, glob: &WorkspaceGlob, args: &GlobEditArgs, scan: &ScanResult) -> String {
    let normalized = json!({
        "root": root.to_string_lossy(),
        "pattern": glob.normalized(),
        "old_string": args.old_string,
        "new_string": args.new_string,
        "regex": args.regex,
        "word_boundary": args.word_boundary,
        "max_files": args.max_files,
    });
    let mut hasher = Sha256::new();
    hasher.update(normalized.to_string().as_bytes());
    for candidate in &scan.candidates {
        hasher.update(candidate.relative.as_bytes());
        hasher.update([0u8]);
        hasher.update(candidate.size.to_le_bytes());
        hasher.update(candidate.mtime_ms.to_le_bytes());
        hasher.update(candidate.original.sha256.as_bytes());
    }
    hex::encode(&hasher.finalize()[..16])
}

fn plural(count: usize, one: &str, many: &str) -> String {
    format!("{count} {}", if count == 1 { one } else { many })
}

impl GlobEditTool {
    pub fn new(security: Arc<SecurityPolicy>) -> Self {
        let ops_applier = Arc::new(
            OpsApplier::default_for_shared_workspace(security.workspace_root_handle())
                .with_allowed_roots(security.allowed_roots.clone()),
        );
        Self {
            security,
            ops_applier,
            edit_history: None,
        }
    }

    #[must_use]
    pub fn with_ops_applier(mut self, ops_applier: Arc<OpsApplier>) -> Self {
        self.ops_applier = ops_applier;
        self
    }

    #[must_use]
    pub fn with_edit_history(mut self, history: Arc<EditHistory>) -> Self {
        self.edit_history = Some(history);
        self
    }

    fn parse_args(args: &serde_json::Value) -> Result<GlobEditArgs, String> {
        let text = |key: &str| args.get(key).and_then(|v| v.as_str()).map(str::to_string);
        let pattern = text("pattern").ok_or("Missing 'pattern' parameter")?;
        let old_string = text("old_string").ok_or("Missing 'old_string' parameter")?;
        let new_string = text("new_string").ok_or("Missing 'new_string' parameter")?;
        let regex = args.get("regex").and_then(|v| v.as_bool()).unwrap_or(false);
        let word_boundary = args
            .get("word_boundary")
            .and_then(|v| v.as_bool())
            .unwrap_or(false);
        let max_files = args
            .get("max_files")
            .and_then(|v| v.as_u64())
            .unwrap_or(DEFAULT_MAX_FILES)
            .clamp(1, MAX_FILES_CAP) as usize;
        let confirm_token = text("confirm_token")
            .map(|t| t.trim().to_ascii_lowercase())
            .filter(|t| !t.is_empty());
        if old_string.is_empty() {
            return Err("old_string must not be empty".to_string());
        }
        if !regex && old_string == new_string {
            return Err("old_string and new_string are identical; nothing would change".to_string());
        }
        Ok(GlobEditArgs {
            pattern,
            old_string,
            new_string,
            regex,
            word_boundary,
            max_files,
            confirm_token,
        })
    }

    fn notes(args: &GlobEditArgs, scan: &ScanResult) -> Vec<String> {
        let mut notes = Vec::new();
        if scan.matching_files > scan.candidates.len() {
            notes.push(format!(
                "Note: {} contain matches ({}); only the first {} by path are included — raise \
                 max_files (up to {MAX_FILES_CAP}) or narrow the pattern to cover the rest",
                plural(scan.matching_files, "file", "files"),
                plural(scan.matching_total, "match", "matches"),
                scan.candidates.len()
            ));
        }
        if scan.skipped() > 0 {
            notes.push(format!(
                "Note: skipped {} binary, {} larger than {} MB, {} undecodable, {} blocked by the \
                 security policy",
                scan.skipped_binary,
                scan.skipped_large,
                changeset::MAX_EDIT_FILE_BYTES / (1024 * 1024),
                scan.skipped_undecodable,
                scan.skipped_policy
            ));
        }
        if !args.regex && args.new_string.contains(&args.old_string) {
            notes.push(
                "Note: new_string contains old_string, so repeating this edit would apply it again"
                    .to_string(),
            );
        }
        notes
    }
}

#[async_trait]
impl Tool for GlobEditTool {
    fn name(&self) -> &str {
        "glob_edit"
    }

    fn description(&self) -> &str {
        "Bulk find-and-replace of the same text across many files selected by a glob, in two \
         steps. Step 1 (no confirm_token): preview only — returns `Preview: N matches in M files \
         (scanned S files, K skipped)`, one `<path>: <n> matches` line per file, up to 3 sample \
         diffs and a final `confirm_token: <token>` line; nothing is written. Step 2: call again \
         with the same arguments plus that confirm_token to apply all replacements atomically in \
         one checkpointed batch (fails with 'files changed since preview' if any file or argument \
         changed). The glob is relative to the workspace root ('*.rs' matches at any depth, \
         'src/**/*.ts' is anchored); .gitignore/.ignore are respected and hidden files, .git, \
         node_modules, target and build output folders are skipped unless the pattern names them. \
         old_string is literal by default (line endings are matched flexibly); regex=true makes it \
         a Rust regex and new_string may use $1/${name} captures ($$ for a literal $). \
         word_boundary=true only replaces whole-word occurrences. Binary and >10 MB files are \
         skipped. max_files (default 100, max 1000) is applied after content filtering. For edits \
         in one file use file_edit; for structured multi-file changes use patch_apply."
    }

    fn parameters_schema(&self) -> serde_json::Value {
        json!({
            "type": "object",
            "properties": {
                "pattern": {
                    "type": "string",
                    "description": "Glob relative to the workspace root, e.g. 'src/**/*.rs' or '*.md' (no '/' means any depth)."
                },
                "old_string": {
                    "type": "string",
                    "description": "Text to find (literal unless regex=true)."
                },
                "new_string": {
                    "type": "string",
                    "description": "Replacement text. With regex=true it may reference capture groups as $1 or ${name}; write $$ for a literal $."
                },
                "regex": {
                    "type": "boolean",
                    "description": "Treat old_string as a Rust regex (multi-line mode: ^ and $ match at line boundaries). Default false."
                },
                "word_boundary": {
                    "type": "boolean",
                    "description": "Only replace matches that are not part of a larger identifier/word. Default false."
                },
                "max_files": {
                    "type": "integer",
                    "minimum": 1,
                    "maximum": 1000,
                    "description": "Maximum number of matching files to edit (default 100), applied after filtering by content."
                },
                "confirm_token": {
                    "type": "string",
                    "description": "Token returned by the preview call. Omit it to preview; pass it (with identical other arguments) to apply."
                }
            },
            "required": ["pattern", "old_string", "new_string"]
        })
    }

    fn effect(&self) -> crate::tools::ToolEffect {
        crate::tools::ToolEffect::WritesFiles
    }

    async fn execute(&self, args: serde_json::Value) -> anyhow::Result<ToolResult> {
        let args = match Self::parse_args(&args) {
            Ok(args) => args,
            Err(e) => return Ok(tool_error(e)),
        };
        let replacer = match Replacer::build(&args) {
            Ok(replacer) => replacer,
            Err(e) => return Ok(tool_error(e)),
        };
        let display = PathDisplay::new(&self.security);
        let root = display.root().to_path_buf();
        if root.as_os_str().is_empty() || !root.is_dir() {
            return Ok(tool_error(
                "glob_edit needs an open workspace folder; none is configured",
            ));
        }
        let glob = match WorkspaceGlob::compile(&root, &args.pattern) {
            Ok(glob) => glob,
            Err(e) => return Ok(tool_error(e)),
        };

        if args.confirm_token.is_some() {
            if !self.security.can_act() {
                return Ok(tool_error("Action blocked: autonomy is read-only"));
            }
            if self.security.is_rate_limited() {
                return Ok(tool_error(
                    "Rate limit exceeded: too many actions in the last hour",
                ));
            }
        }

        let security = Arc::clone(&self.security);
        let scan_root = root.clone();
        let max_files = args.max_files;
        let (glob, scan) = match tokio::task::spawn_blocking(move || {
            let scan = scan_workspace(&security, &scan_root, &glob, &replacer, max_files);
            (glob, scan)
        })
        .await
        {
            Ok((glob, Ok(scan))) => (glob, scan),
            Ok((_, Err(e))) => return Ok(tool_error(e)),
            Err(e) => return Ok(tool_error(format!("glob_edit scan task failed: {e}"))),
        };
        let token = compute_token(&root, &glob, &args, &scan);
        let notes = Self::notes(&args, &scan);
        let selected_matches: usize = scan.candidates.iter().map(|c| c.count).sum();

        let Some(provided) = args.confirm_token.as_deref() else {
            let mut output = format!(
                "Preview: {} in {} (scanned {}, {} skipped)\n",
                plural(selected_matches, "match", "matches"),
                plural(scan.candidates.len(), "file", "files"),
                plural(scan.scanned, "file", "files"),
                scan.skipped()
            );
            for candidate in &scan.candidates {
                output.push_str(&format!(
                    "{}: {}\n",
                    candidate.relative,
                    plural(candidate.count, "match", "matches")
                ));
                crate::session::record_observed_for_current_session(&candidate.resolved);
            }
            let mut diffs = String::new();
            let mut budget = DiffBudget::new(PREVIEW_DIFFS, DIFF_BYTES);
            for candidate in scan.candidates.iter().take(PREVIEW_DIFFS) {
                budget.append(
                    &mut diffs,
                    &candidate.relative,
                    &candidate.original.text,
                    &candidate.updated,
                );
            }
            if !diffs.is_empty() {
                output.push('\n');
                output.push_str(&diffs);
            }
            for note in &notes {
                output.push_str(note);
                output.push('\n');
            }
            if scan.candidates.is_empty() {
                output.push_str(&format!(
                    "Note: no file matching '{}' contains old_string; nothing to change\n",
                    glob.normalized()
                ));
            } else {
                output.push_str(&format!("confirm_token: {token}"));
            }
            return Ok(tool_success(output));
        };

        if provided != token {
            return Ok(tool_error(
                "files changed since preview; run the preview again (the confirm_token no longer \
                 matches the current files or the arguments differ from the preview call)",
            ));
        }
        if scan.candidates.is_empty() {
            return Ok(tool_success(
                "Applied: 0 replacements in 0 files (nothing matched)",
            ));
        }
        let total_bytes: u64 = scan.candidates.iter().map(|c| c.size).sum();
        if total_bytes > MAX_BATCH_BYTES {
            return Ok(tool_error(format!(
                "the selected files total {} MB, more than one atomic batch may hold ({} MB); \
                 narrow the pattern or lower max_files",
                total_bytes / (1024 * 1024),
                MAX_BATCH_BYTES / (1024 * 1024)
            )));
        }
        if !self.security.record_action() {
            return Ok(tool_error("Rate limit exceeded: action budget exhausted"));
        }
        let paths: Vec<PathBuf> = scan.candidates.iter().map(|c| c.resolved.clone()).collect();
        let _guards = match crate::session::acquire_many_file_write_guards(paths.clone()).await {
            Ok(guards) => guards,
            Err(e) => return Ok(tool_error(format!("{e}"))),
        };
        for path in &paths {
            if let Err(e) = changeset::ensure_fresh(path) {
                return Ok(tool_error(e));
            }
        }

        let changes: Vec<FileChange> = scan
            .candidates
            .iter()
            .map(|c| FileChange::modify(c.resolved.clone(), &c.original, c.updated.clone()))
            .collect();
        let description = format!("bulk replace across glob '{}'", args.pattern);
        if let Err(e) = changeset::commit_changes(
            CommitRequest {
                ops: &self.ops_applier,
                history: self.edit_history.as_ref(),
                origin: EditOrigin::GlobEditTool,
                tool_name: "glob_edit",
                description: &description,
            },
            &changes,
        )
        .await
        {
            return Ok(tool_error(format!("glob_edit failed: {e}")));
        }

        let mut output = format!(
            "Applied: {} in {}\n",
            plural(selected_matches, "replacement", "replacements"),
            plural(changes.len(), "file", "files")
        );
        for (candidate, change) in scan.candidates.iter().zip(&changes) {
            let (added, deleted) = change.line_stats();
            output.push_str(&format!(
                "{}: {} (+{added} -{deleted})\n",
                candidate.relative,
                plural(candidate.count, "replacement", "replacements")
            ));
        }
        let mut diffs = String::new();
        let mut budget = DiffBudget::new(APPLY_DIFFS, DIFF_BYTES);
        for (candidate, change) in scan.candidates.iter().zip(&changes) {
            budget.append(&mut diffs, &candidate.relative, &change.before, &change.after);
        }
        if !diffs.is_empty() {
            output.push('\n');
            output.push_str(&diffs);
        }
        for note in &notes {
            output.push_str(note);
            output.push('\n');
        }
        if let Some(note) = budget.omitted_note() {
            output.push_str(&note);
            output.push('\n');
        }
        Ok(tool_success(output))
    }
}
