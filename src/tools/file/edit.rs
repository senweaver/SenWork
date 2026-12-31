// SPDX-License-Identifier: MIT
// Copyright (c) 2025-2026 SenWeaver
// Licensed under the MIT License.

use std::collections::HashMap;
use std::ops::Range;
use std::path::PathBuf;
use std::sync::Arc;

use async_trait::async_trait;
use serde_json::{Map, Value, json};

use super::super::edit_history::EditHistory;
use super::super::traits::{Tool, ToolResult};
use super::eol::{adapt_text_to_eol, dominant_eol};
use super::line_index::LineIndex;
use super::locate::{self, InsertSide, Miss, Query};
use super::report;
use crate::apply_model::{EditBatch, EditOp, EditOrigin, HistoryRecord, OpsApplier};
use crate::security::SecurityPolicy;

const MAX_FILE_BYTES: u64 = 10 * 1024 * 1024;
const MAX_BATCH_EDITS: usize = 200;
const MAX_BATCH_FILES: usize = 50;
const SINGLE_FORM_KEYS: [&str; 7] = [
    "old_string",
    "new_string",
    "replace_all",
    "mode",
    "near_line",
    "scope",
    "force_whole_file",
];

#[derive(Debug, Clone, Copy, PartialEq, Eq)]
enum EditMode {
    Replace,
    Append,
    InsertAfter,
    InsertBefore,
}

impl EditMode {
    fn parse(raw: &str) -> Result<Self, String> {
        match raw.trim().to_ascii_lowercase().replace('-', "_").as_str() {
            "replace" => Ok(Self::Replace),
            "append" => Ok(Self::Append),
            "insert_after" => Ok(Self::InsertAfter),
            "insert_before" => Ok(Self::InsertBefore),
            _ => Err(format!(
                "unknown mode '{raw}'; valid modes: replace, append, insert_after, insert_before"
            )),
        }
    }

    fn label(self) -> &'static str {
        match self {
            Self::Replace => "replace",
            Self::Append => "append",
            Self::InsertAfter => "insert_after",
            Self::InsertBefore => "insert_before",
        }
    }
}

struct EditSpec {
    path: String,
    mode: EditMode,
    old_string: String,
    new_string: String,
    replace_all: bool,
    near_line: Option<usize>,
}

struct CallPlan {
    batch: bool,
    edits: Vec<EditSpec>,
    top_path: Option<String>,
    scope: Option<String>,
    force_whole_file: bool,
    expected_mtime_ms: Option<u64>,
    encoding: Option<&'static str>,
}

struct TargetFile {
    path: PathBuf,
    raw: String,
    display: String,
    original_bytes: Vec<u8>,
    original: String,
    current: String,
    label: &'static str,
    shifts: Vec<Vec<(usize, usize, usize)>>,
    notes: Vec<String>,
    edits: usize,
}

impl TargetFile {
    fn map_line(&self, line: usize) -> usize {
        let mut mapped = line as isize;
        for edit_shifts in &self.shifts {
            let delta: isize = edit_shifts
                .iter()
                .filter(|(start, old_lines, _)| ((start + old_lines) as isize) < mapped)
                .map(|(_, old_lines, new_lines)| *new_lines as isize - *old_lines as isize)
                .sum();
            mapped += delta;
        }
        mapped.max(1) as usize
    }

    fn apply_replacements(&mut self, index: &LineIndex, replacements: &[(Range<usize>, String)]) {
        let mut shifts = Vec::with_capacity(replacements.len());
        let added: usize = replacements.iter().map(|(_, text)| text.len()).sum();
        let mut out = String::with_capacity(self.current.len() + added);
        let mut cursor = 0usize;
        for (range, text) in replacements {
            let old_lines = memchr::memchr_iter(b'\n', &self.current.as_bytes()[range.clone()]).count();
            let new_lines = memchr::memchr_iter(b'\n', text.as_bytes()).count();
            shifts.push((index.line_of(range.start), old_lines, new_lines));
            out.push_str(&self.current[cursor..range.start]);
            out.push_str(text);
            cursor = range.end;
        }
        out.push_str(&self.current[cursor..]);
        self.current = out;
        self.shifts.push(shifts);
    }

    fn commit_op(&self) -> EditOp {
        if self.label == "UTF-8" {
            let (old_range, new_range) = replacement_window(&self.original, &self.current);
            return EditOp::Replace {
                path: self.path.clone(),
                old_text: self.original[old_range.clone()].to_string(),
                new_text: self.current[new_range].to_string(),
                byte_range: old_range,
                anchor: None,
            };
        }
        EditOp::CreateFile {
            path: self.path.clone(),
            contents: self.current.clone(),
            overwrite: true,
            encoding: Some(self.label.to_string()),
            expected_pre_sha256: Some(crate::apply_model::edit_op::sha256_hex(
                &self.original_bytes,
            )),
        }
    }
}

fn replacement_window(before: &str, after: &str) -> (Range<usize>, Range<usize>) {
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
    let tail_b = b.len() - suffix;
    let tail_a = a.len() - suffix;
    let line_tail = |from: usize| -> usize {
        before[from..]
            .find('\n')
            .map_or(before.len() - from, |p| p + 1)
    };
    let mut extend = if tail_b == 0 || b[tail_b - 1] == b'\n' {
        0
    } else {
        line_tail(tail_b)
    };
    if start == tail_b + extend {
        if tail_b < b.len() {
            extend = line_tail(tail_b);
        } else if start > 0 {
            start = before[..start - 1].rfind('\n').map_or(0, |p| p + 1);
        }
    }
    (start..tail_b + extend, start..tail_a + extend)
}

fn fail(message: impl Into<String>) -> ToolResult {
    ToolResult {
        success: false,
        output: String::new(),
        error: Some(message.into()),
    }
}

fn json_type(value: &Value) -> &'static str {
    match value {
        Value::Null => "null",
        Value::Bool(_) => "boolean",
        Value::Number(_) => "number",
        Value::String(_) => "string",
        Value::Array(_) => "array",
        Value::Object(_) => "object",
    }
}

fn get_str<'a>(obj: &'a Map<String, Value>, key: &str, ctx: &str) -> Result<Option<&'a str>, String> {
    match obj.get(key) {
        None | Some(Value::Null) => Ok(None),
        Some(Value::String(s)) => Ok(Some(s.as_str())),
        Some(other) => Err(format!("{ctx}'{key}' must be a string, got {}", json_type(other))),
    }
}

fn get_bool(obj: &Map<String, Value>, key: &str, ctx: &str) -> Result<Option<bool>, String> {
    match obj.get(key) {
        None | Some(Value::Null) => Ok(None),
        Some(Value::Bool(b)) => Ok(Some(*b)),
        Some(other) => Err(format!("{ctx}'{key}' must be a boolean, got {}", json_type(other))),
    }
}

fn get_line(obj: &Map<String, Value>, key: &str, ctx: &str) -> Result<Option<usize>, String> {
    let Some(value) = obj.get(key).filter(|v| !v.is_null()) else {
        return Ok(None);
    };
    let parsed = value.as_u64().or_else(|| {
        value
            .as_f64()
            .filter(|f| f.is_finite() && *f >= 1.0 && f.fract() == 0.0 && *f < 1.0e12)
            .map(|f| f as u64)
    });
    match parsed.and_then(|n| usize::try_from(n).ok()) {
        Some(line) if line >= 1 => Ok(Some(line)),
        _ => Err(format!(
            "{ctx}'{key}' must be a positive 1-based line number, got {value}"
        )),
    }
}

fn trimmed_path(raw: Option<&str>) -> Option<String> {
    raw.map(str::trim)
        .filter(|p| !p.is_empty())
        .map(str::to_string)
}

fn parse_edit(obj: &Map<String, Value>, path: String, ctx: &str) -> Result<EditSpec, String> {
    let mode = match get_str(obj, "mode", ctx)? {
        Some(raw) => EditMode::parse(raw).map_err(|e| format!("{ctx}{e}"))?,
        None => EditMode::Replace,
    };
    let new_string = get_str(obj, "new_string", ctx)?
        .ok_or_else(|| {
            format!(
                "{ctx}missing 'new_string' (the replacement or inserted text; use \"\" to delete \
                 the matched text)"
            )
        })?
        .to_string();
    let old = get_str(obj, "old_string", ctx)?;
    let replace_all = get_bool(obj, "replace_all", ctx)?.unwrap_or(false);
    let near_line = get_line(obj, "near_line", ctx)?;
    if replace_all && mode != EditMode::Replace {
        return Err(format!(
            "{ctx}replace_all only applies to mode 'replace' (got mode '{}').",
            mode.label()
        ));
    }
    if mode == EditMode::Append {
        if new_string.is_empty() {
            return Err(format!("{ctx}new_string is empty; there is nothing to append."));
        }
        return Ok(EditSpec {
            path,
            mode,
            old_string: String::new(),
            new_string,
            replace_all: false,
            near_line: None,
        });
    }
    let Some(old) = old else {
        return Err(format!(
            "{ctx}'old_string' is required for mode '{}': copy the exact text to change from a \
             fresh file_read. file_edit never rewrites a whole file implicitly; use file_write to \
             create or fully replace a file.",
            mode.label()
        ));
    };
    if old.is_empty() {
        return Err(format!(
            "{ctx}'old_string' must not be empty for mode '{}'. Use mode='append' to add text at \
             the end of the file, or file_write to replace the whole file.",
            mode.label()
        ));
    }
    if mode == EditMode::Replace && old == new_string {
        return Err(format!(
            "{ctx}old_string and new_string are identical, so the edit would change nothing. Put \
             the modified text in new_string."
        ));
    }
    if mode != EditMode::Replace && new_string.is_empty() {
        return Err(format!("{ctx}new_string is empty; there is nothing to insert."));
    }
    Ok(EditSpec {
        path,
        mode,
        old_string: old.to_string(),
        new_string,
        replace_all,
        near_line,
    })
}

fn parse_plan(args: &Value) -> Result<CallPlan, String> {
    let obj = args
        .as_object()
        .ok_or_else(|| "file_edit arguments must be a JSON object".to_string())?;
    let encoding = match get_str(obj, "encoding", "")? {
        Some(raw) if !raw.trim().is_empty() => {
            Some(super::encoding::canonical_encoding_label(raw)?)
        }
        _ => None,
    };
    let expected_mtime_ms = report::parse_expected_mtime(obj.get("expected_mtime_ms"))?;
    let top_path = trimmed_path(get_str(obj, "path", "")?);

    let items = match obj.get("edits") {
        None | Some(Value::Null) => None,
        Some(Value::Array(items)) => Some(items),
        Some(other) => {
            return Err(format!(
                "'edits' must be an array of edit objects, got {}",
                json_type(other)
            ));
        }
    };

    let Some(items) = items else {
        let path = top_path.clone().ok_or_else(|| {
            "Missing 'path' (the file to edit). For several edits pass edits=[{path, old_string, \
             new_string}, ...] instead."
                .to_string()
        })?;
        let spec = parse_edit(obj, path, "")?;
        let scope = trimmed_path(get_str(obj, "scope", "")?);
        let force_whole_file = get_bool(obj, "force_whole_file", "")?.unwrap_or(false);
        return Ok(CallPlan {
            batch: false,
            edits: vec![spec],
            top_path,
            scope,
            force_whole_file,
            expected_mtime_ms,
            encoding,
        });
    };

    let conflicts: Vec<&str> = SINGLE_FORM_KEYS
        .iter()
        .copied()
        .filter(|key| obj.get(*key).is_some_and(|v| !v.is_null()))
        .collect();
    if !conflicts.is_empty() {
        return Err(format!(
            "Use either the single-edit form (path + old_string/new_string) or the batch form \
             (edits[]), not both. Move {} into the edits[] items.",
            conflicts.join(", ")
        ));
    }
    if items.is_empty() {
        return Err("'edits' is empty; provide at least one edit.".to_string());
    }
    if items.len() > MAX_BATCH_EDITS {
        return Err(format!(
            "too many edits in one call ({}; the limit is {MAX_BATCH_EDITS}). Split the change \
             into several calls.",
            items.len()
        ));
    }
    let mut edits = Vec::with_capacity(items.len());
    for (i, item) in items.iter().enumerate() {
        let ctx = format!("edits[{i}]: ");
        let item_obj = item
            .as_object()
            .ok_or_else(|| format!("{ctx}each edit must be an object, got {}", json_type(item)))?;
        let path = trimmed_path(get_str(item_obj, "path", &ctx)?)
            .or_else(|| top_path.clone())
            .ok_or_else(|| {
                format!("{ctx}missing 'path' (set it on the edit or pass a top-level path)")
            })?;
        edits.push(parse_edit(item_obj, path, &ctx)?);
    }
    Ok(CallPlan {
        batch: true,
        edits,
        top_path,
        scope: None,
        force_whole_file: false,
        expected_mtime_ms,
        encoding,
    })
}

pub struct FileEditTool {
    security: Arc<SecurityPolicy>,
    edit_history: Option<Arc<EditHistory>>,
    ops_applier: Arc<OpsApplier>,
}

impl FileEditTool {
    pub fn new(security: Arc<SecurityPolicy>) -> Self {
        let ops_applier = Arc::new(
            OpsApplier::default_for_shared_workspace(security.workspace_root_handle())
                .with_allowed_roots(security.allowed_roots.clone()),
        );
        Self {
            security,
            edit_history: None,
            ops_applier,
        }
    }

    pub fn with_edit_history(mut self, history: Arc<EditHistory>) -> Self {
        self.edit_history = Some(history);
        self
    }

    #[must_use]
    pub fn with_ops_applier(mut self, ops_applier: Arc<OpsApplier>) -> Self {
        self.ops_applier = ops_applier;
        self
    }

    async fn resolve_target(&self, raw: &str) -> Result<PathBuf, String> {
        if !self.security.is_path_allowed(raw) {
            return Err(format!("Path not allowed by security policy: {raw}"));
        }
        let full_path = self.security.resolve_tool_path(raw);
        let Some(parent) = full_path.parent() else {
            return Err("Invalid path: missing parent directory".to_string());
        };
        let resolved_parent = tokio::fs::canonicalize(parent).await.map_err(|e| {
            format!(
                "Cannot resolve '{raw}': {e}. file_edit only modifies existing files; create new \
                 files with file_write."
            )
        })?;
        if !self.security.is_resolved_path_allowed(&resolved_parent) {
            return Err(self
                .security
                .resolved_path_violation_message(&resolved_parent));
        }
        if !crate::security::sandbox_allows_path(&resolved_parent) {
            return Err(format!(
                "Sandbox policy denies write to {}",
                resolved_parent.display()
            ));
        }
        let Some(file_name) = full_path.file_name() else {
            return Err("Invalid path: missing file name".to_string());
        };
        let target = resolved_parent.join(file_name);
        if self.security.is_runtime_config_path(&target) {
            return Err(self.security.runtime_config_violation_message(&target));
        }
        match tokio::fs::symlink_metadata(&target).await {
            Ok(meta) if meta.file_type().is_symlink() => {
                return Err(format!(
                    "Refusing to edit through symlink: {}",
                    target.display()
                ));
            }
            Ok(meta) if meta.is_dir() => {
                return Err(format!("'{raw}' is a directory, not a file"));
            }
            Ok(meta) if meta.len() > MAX_FILE_BYTES => {
                return Err(format!(
                    "'{raw}' is too large ({:.1} MB); file_edit supports files up to 10 MB.",
                    meta.len() as f64 / (1024.0 * 1024.0)
                ));
            }
            Ok(_) => {}
            Err(e) if e.kind() == std::io::ErrorKind::NotFound => {
                return Err(format!(
                    "File not found: {raw}. file_edit only modifies existing files; use \
                     file_write to create a new file."
                ));
            }
            Err(e) => return Err(format!("Cannot access '{raw}': {e}")),
        }
        Ok(tokio::fs::canonicalize(&target).await.unwrap_or(target))
    }
}

fn scope_range(
    file: &mut TargetFile,
    plan: &CallPlan,
    note_prefix: &str,
) -> Result<Range<usize>, String> {
    let len = file.current.len();
    let Some(name) = plan.scope.as_deref() else {
        return Ok(0..len);
    };
    match crate::code_intel::outline::locate_named_scope_in(&file.current, name) {
        Some(range) => {
            let start = crate::util::floor_char_boundary(&file.current, range.start.min(len));
            let end = crate::util::floor_char_boundary(&file.current, range.end.min(len));
            Ok(start..end.max(start))
        }
        None if plan.force_whole_file => {
            file.notes.push(format!(
                "{note_prefix}scope '{name}' was not found; searched the whole file \
                 (force_whole_file=true)"
            ));
            Ok(0..len)
        }
        None => Err(format!(
            "scope '{name}' was not found in '{}'; refusing to search the whole file (pass \
             force_whole_file=true to override, or fix the scope name).",
            file.display
        )),
    }
}

fn render_miss(miss: Miss, file: &TargetFile, plan: &CallPlan) -> String {
    match miss {
        Miss::Rejected(message) => message,
        Miss::NotFound {
            diagnostic_old,
            hints,
        } => {
            let mut message = match plan.scope.as_deref() {
                Some(name) => {
                    let mut m = format!(
                        "old_string was not found inside scope '{name}' of '{}'.",
                        file.display
                    );
                    if let Some(diag) =
                        super::match_diagnostics::diagnose(&file.current, &diagnostic_old)
                    {
                        m.push('\n');
                        m.push_str(&diag.message);
                    }
                    m
                }
                None => super::match_diagnostics::failure_message(
                    &file.current,
                    &diagnostic_old,
                    &file.display,
                    true,
                ),
            };
            for hint in hints {
                message.push('\n');
                message.push_str(&hint);
            }
            if file.edits > 0 {
                message.push_str(
                    "\nNote: earlier edits in this call already changed this file; old_string \
                     must match the text as it is after those edits.",
                );
            }
            message
        }
    }
}

fn apply_edit(
    file: &mut TargetFile,
    edit: &EditSpec,
    plan: &CallPlan,
    position: usize,
) -> Result<(), String> {
    let note_prefix = if plan.batch {
        format!("edits[{position}]: ")
    } else {
        String::new()
    };
    let index = LineIndex::new(&file.current);
    if edit.mode == EditMode::Append {
        let eol = dominant_eol(&file.current);
        let had_final_newline = file.current.ends_with('\n');
        let mut addition = String::new();
        if !file.current.is_empty() && !had_final_newline {
            addition.push_str(eol);
        }
        addition.push_str(&adapt_text_to_eol(&edit.new_string, eol));
        if had_final_newline && !addition.ends_with('\n') {
            addition.push_str(eol);
            file.notes.push(format!(
                "{note_prefix}ended the appended text with a line break to keep the file's final \
                 newline"
            ));
        }
        let end = file.current.len();
        file.apply_replacements(&index, &[(end..end, addition)]);
        file.edits += 1;
        return Ok(());
    }

    let within = scope_range(file, plan, &note_prefix)?;
    let outcome = {
        let snapshot: &TargetFile = file;
        let map_line = |line: usize| snapshot.map_line(line);
        let query = Query {
            old: &edit.old_string,
            new: &edit.new_string,
            replace_all: edit.replace_all,
            replace_all_allowed: edit.mode == EditMode::Replace,
            near_line: edit.near_line.map(map_line),
            within,
            map_line: &map_line,
        };
        locate::locate(&snapshot.current, &index, &query)
    };
    let matched = outcome.map_err(|miss| render_miss(miss, file, plan))?;

    let count = matched.hits.len();
    let mut placement_notes: Vec<&'static str> = Vec::new();
    let replacements: Vec<(Range<usize>, String)> = match edit.mode {
        EditMode::Replace => matched
            .hits
            .into_iter()
            .map(|hit| (hit.range, hit.text))
            .collect(),
        EditMode::InsertAfter | EditMode::InsertBefore | EditMode::Append => {
            let side = if edit.mode == EditMode::InsertAfter {
                InsertSide::After
            } else {
                InsertSide::Before
            };
            matched
                .hits
                .into_iter()
                .map(|hit| {
                    let placed = locate::place_insertion(&file.current, &index, hit, side);
                    if let Some(note) = placed.note {
                        if !placement_notes.contains(&note) {
                            placement_notes.push(note);
                        }
                    }
                    (placed.at..placed.at, placed.text)
                })
                .collect()
        }
    };
    let unchanged = replacements
        .iter()
        .all(|(range, text)| file.current[range.clone()] == *text);
    if unchanged {
        return Err(
            "the edit would not change the file: after normalizing line endings and indentation \
             the replacement equals the text already there. Put the intended modification in \
             new_string."
                .to_string(),
        );
    }
    file.apply_replacements(&index, &replacements);
    file.edits += 1;
    for note in matched.notes {
        file.notes.push(format!("{note_prefix}{note}"));
    }
    for note in placement_notes {
        file.notes.push(format!("{note_prefix}{note}"));
    }
    if edit.replace_all && count > 1 {
        file.notes.push(format!("{note_prefix}replaced {count} occurrences"));
    }
    Ok(())
}

#[async_trait]
impl Tool for FileEditTool {
    fn name(&self) -> &str {
        "file_edit"
    }

    fn description(&self) -> &str {
        "Edit EXISTING files by exact string replacement; the preferred tool for targeted \
         changes. Single edit: path + old_string + new_string (optional replace_all, mode, \
         near_line, scope). Several changes in one or more files: edits=[{path?, old_string, \
         new_string, replace_all?, mode?, near_line?}] (top-level path is the default); they \
         apply in order on the progressively edited text and commit atomically (all or \
         nothing). old_string must match the file's current text exactly: copy it from a fresh \
         file_read WITHOUT the 'N: ' line-number prefixes and include enough surrounding lines \
         to be unique. The file must have been read in this session. CRLF/LF and consistent \
         indentation differences are auto-recovered and reported. Modes: replace (default), \
         insert_after / insert_before (old_string is the anchor; when it covers whole lines, \
         new_string is placed on its own line(s) below/above it and a missing line break is \
         added and reported, so use replace to add text inside a line), append (old_string \
         ignored; new_string starts on a new line at the end of the file). \
         Never rewrites a whole file implicitly: use file_write to create or fully overwrite a \
         file, patch_apply for unified diffs. Returns a unified diff per changed file."
    }

    fn parameters_schema(&self) -> Value {
        json!({
            "type": "object",
            "properties": {
                "path": {
                    "type": "string",
                    "description": "File to edit (relative to the workspace). In the batch form it is the default for edits[] items without their own path."
                },
                "old_string": {
                    "type": "string",
                    "description": "Single form: exact text to find (required for replace/insert_after/insert_before, ignored for append). Copy it verbatim from file_read without line-number prefixes."
                },
                "new_string": {
                    "type": "string",
                    "description": "Single form: replacement text, or the text to insert/append. Use an empty string to delete old_string."
                },
                "replace_all": {
                    "type": "boolean",
                    "description": "Single form, mode=replace: replace every occurrence instead of requiring a unique match (default false)."
                },
                "mode": {
                    "type": "string",
                    "enum": ["replace", "append", "insert_after", "insert_before"],
                    "description": "Single form: replace (default), insert_after / insert_before (insert new_string after/before the unique old_string anchor; an anchor made of whole lines makes the insert line-oriented, so new_string lands on its own line(s) and a missing line break is added), append (add new_string on a new line at the end of the file)."
                },
                "near_line": {
                    "type": "integer",
                    "description": "Single form: 1-based line number from file_read used to pick the closest match when old_string occurs several times."
                },
                "scope": {
                    "type": "string",
                    "description": "Single form: optional function/method name (e.g. \"calculate\" or \"fn calculate\") that restricts matching to that symbol's body. Fails if the scope cannot be located unless force_whole_file is true."
                },
                "force_whole_file": {
                    "type": "boolean",
                    "description": "Single form: when scope cannot be located, search the whole file instead of failing (default false)."
                },
                "edits": {
                    "type": "array",
                    "description": "Batch form (use INSTEAD of the single-form fields): edits applied in order; edits to the same file see the result of the previous ones; everything commits atomically or nothing is written.",
                    "items": {
                        "type": "object",
                        "properties": {
                            "path": {
                                "type": "string",
                                "description": "File for this edit; defaults to the top-level path."
                            },
                            "old_string": {
                                "type": "string",
                                "description": "Exact text to find (required unless mode is append)."
                            },
                            "new_string": {
                                "type": "string",
                                "description": "Replacement or inserted text."
                            },
                            "replace_all": {
                                "type": "boolean",
                                "description": "Replace every occurrence (mode=replace only)."
                            },
                            "mode": {
                                "type": "string",
                                "enum": ["replace", "append", "insert_after", "insert_before"],
                                "description": "Edit mode (default replace)."
                            },
                            "near_line": {
                                "type": "integer",
                                "description": "1-based line number (from file_read) to choose among multiple matches."
                            }
                        },
                        "required": ["new_string"]
                    }
                },
                "expected_mtime_ms": {
                    "type": "integer",
                    "description": "Optional conflict check: the mtime_ms reported by file_read. The edit is rejected if the file changed since. Non-negative integer; only valid when the call edits one file (or applies to the top-level path)."
                },
                "encoding": {
                    "type": "string",
                    "description": "Optional encoding override used to decode and re-encode the file(s), e.g. \"GBK\", \"Big5\", \"Shift_JIS\", \"UTF-16LE\", \"UTF-8\". Normally omit it: encoding, BOM and line endings are detected and preserved automatically."
                }
            }
        })
    }

    fn effect(&self) -> crate::tools::ToolEffect {
        crate::tools::ToolEffect::WritesFiles
    }

    async fn execute(&self, args: Value) -> anyhow::Result<ToolResult> {
        let plan = match parse_plan(&args) {
            Ok(plan) => plan,
            Err(message) => return Ok(fail(message)),
        };

        if !self.security.can_act() {
            return Ok(fail("Action blocked: autonomy is read-only"));
        }
        if self.security.is_rate_limited() {
            return Ok(fail("Rate limit exceeded: too many actions in the last hour"));
        }

        let mut files: Vec<TargetFile> = Vec::new();
        let mut file_of_edit: Vec<usize> = Vec::with_capacity(plan.edits.len());
        let mut by_raw: HashMap<String, usize> = HashMap::new();
        for (position, edit) in plan.edits.iter().enumerate() {
            if let Some(&idx) = by_raw.get(&edit.path) {
                file_of_edit.push(idx);
                continue;
            }
            let resolved = match self.resolve_target(&edit.path).await {
                Ok(path) => path,
                Err(message) => {
                    return Ok(fail(if plan.batch {
                        format!(
                            "edits[{position}] ({}): {message}\nThe batch was not applied; no \
                             files were changed.",
                            edit.path
                        )
                    } else {
                        message
                    }));
                }
            };
            let idx = match files.iter().position(|f| f.path == resolved) {
                Some(idx) => idx,
                None => {
                    let display = report::display_path(&resolved);
                    files.push(TargetFile {
                        path: resolved,
                        raw: edit.path.clone(),
                        display,
                        original_bytes: Vec::new(),
                        original: String::new(),
                        current: String::new(),
                        label: "UTF-8",
                        shifts: Vec::new(),
                        notes: Vec::new(),
                        edits: 0,
                    });
                    files.len() - 1
                }
            };
            by_raw.insert(edit.path.clone(), idx);
            file_of_edit.push(idx);
        }
        if files.len() > MAX_BATCH_FILES {
            return Ok(fail(format!(
                "too many files in one call ({}; the limit is {MAX_BATCH_FILES}). Split the \
                 change into several calls.",
                files.len()
            )));
        }

        let mtime_target = match plan.expected_mtime_ms {
            None => None,
            Some(expected) => {
                let idx = if files.len() == 1 {
                    Some(0)
                } else {
                    plan.top_path.as_ref().and_then(|p| by_raw.get(p).copied())
                };
                match idx {
                    Some(idx) => Some((idx, expected)),
                    None => {
                        return Ok(fail(
                            "expected_mtime_ms is only valid when every edit targets one file, \
                             or when it applies to a top-level path that the edits use. Remove \
                             it or split the call per file.",
                        ));
                    }
                }
            }
        };

        if !self.security.record_action() {
            return Ok(fail("Rate limit exceeded: action budget exhausted"));
        }

        let guard_paths: Vec<PathBuf> = files.iter().map(|f| f.path.clone()).collect();
        let _write_guards =
            match crate::session::acquire_many_file_write_guards(guard_paths).await {
                Ok(guards) => guards,
                Err(e) => return Ok(fail(format!("{e}"))),
            };

        for file in &files {
            if crate::session::is_stale_for_current_session(&file.path) {
                return Ok(fail(crate::session::stale_file_error_message(&file.path)));
            }
        }
        for file in &files {
            if !crate::session::has_read_in_current_session(&file.path) {
                return Ok(fail(format!(
                    "Refusing to edit '{}': this session has not read the file yet. Use \
                     file_read on it first (edits must be based on the file's CURRENT contents), \
                     then retry. A compacted/signatures view does not count: use the default \
                     level, paging large files with offset/limit.",
                    file.display
                )));
            }
        }
        if let Some((idx, expected)) = mtime_target {
            let actual = report::mtime_ms(&files[idx].path).await;
            if let Some(message) = report::mtime_mismatch(expected, actual, &files[idx].display) {
                return Ok(fail(message));
            }
        }

        for file in &mut files {
            let bytes = match tokio::fs::read(&file.path).await {
                Ok(bytes) => bytes,
                Err(e) => return Ok(fail(format!("Failed to read '{}': {e}", file.raw))),
            };
            if bytes.len() as u64 > MAX_FILE_BYTES {
                return Ok(fail(format!(
                    "'{}' is too large ({:.1} MB); file_edit supports files up to 10 MB.",
                    file.raw,
                    bytes.len() as f64 / (1024.0 * 1024.0)
                )));
            }
            if super::encoding::is_probably_binary(&bytes) {
                return Ok(fail(format!(
                    "Refusing to edit '{}': it looks like a binary file, not text.",
                    file.raw
                )));
            }
            let (text, label) = match super::encoding::decode_for_edit_with(&bytes, plan.encoding)
            {
                Ok(decoded) => decoded,
                Err(e) => return Ok(fail(format!("Cannot edit '{}' as text: {e}", file.raw))),
            };
            file.original_bytes = bytes;
            file.original = text.clone();
            file.current = text;
            file.label = label;
        }

        for (position, edit) in plan.edits.iter().enumerate() {
            let file = &mut files[file_of_edit[position]];
            if let Err(message) = apply_edit(file, edit, &plan, position) {
                return Ok(fail(if plan.batch {
                    format!(
                        "edits[{position}] ({}): {message}\nThe batch was not applied; no files \
                         were changed.",
                        file.display
                    )
                } else {
                    message
                }));
            }
        }

        let changed: Vec<usize> = (0..files.len())
            .filter(|&i| files[i].current != files[i].original)
            .collect();
        if changed.is_empty() {
            return Ok(fail(
                "The edits cancel each other out and produce no net change; nothing was written.",
            ));
        }
        for &i in &changed {
            let file = &files[i];
            if let Some(sentinel) =
                crate::agent::profile::pii_sanitize::introduced_redaction_sentinel(
                    Some(file.original.as_str()),
                    &file.current,
                )
            {
                return Ok(fail(
                    crate::agent::profile::pii_sanitize::redaction_writeback_error(
                        sentinel,
                        &file.display,
                    ),
                ));
            }
        }

        let mut batch = EditBatch::new(EditOrigin::FileEditTool).with_atomic(true);
        for &i in &changed {
            batch.push(files[i].commit_op());
        }
        let batch_id = batch.batch_id.clone();
        let diag_paths: Vec<PathBuf> = changed.iter().map(|&i| files[i].path.clone()).collect();
        let diag_baseline = crate::code_intel::post_edit_diagnostics::baseline(&diag_paths).await;
        let record = HistoryRecord {
            history: self.edit_history.as_ref(),
            tool_name: "file_edit",
            description: if plan.batch {
                "atomic batch edit"
            } else {
                "edit file"
            },
        };
        if let Err(e) = self.ops_applier.apply_batch_recorded(batch, record).await {
            return Ok(fail(format!(
                "Failed to write the edit{}: {e}. Nothing was changed; re-read the file{} and \
                 retry.",
                if changed.len() > 1 { "s" } else { "" },
                if changed.len() > 1 { "s" } else { "" }
            )));
        }
        for &i in &changed {
            let file = &files[i];
            crate::session::record_write_for_current_session(&file.path);
            report::emit_change(&file.path, Some(file.original.as_str()), &file.current, &batch_id)
                .await;
        }

        let budget = (report::DIFF_BUDGET_TOTAL / changed.len())
            .clamp(2 * 1024, report::DIFF_BUDGET_PER_FILE);
        let mut output = String::new();
        for &i in &changed {
            let file = &files[i];
            let change = report::describe_change(&file.display, &file.original, &file.current, budget);
            output.push_str(&report::render_change_block("Edited", &file.display, &change));
            for note in &file.notes {
                output.push_str("Note: ");
                output.push_str(note);
                output.push('\n');
            }
            if !matches!(file.label, "UTF-8" | "UTF-8-BOM") {
                output.push_str(&format!("Note: kept the file's {} encoding\n", file.label));
            }
        }
        for (i, file) in files.iter().enumerate() {
            if file.edits > 0 && !changed.contains(&i) {
                output.push_str(&format!(
                    "Note: the edits to {} cancel each other out; it was left unchanged\n",
                    file.display
                ));
            }
        }
        let mut output = output.trim_end().to_string();
        if let Some(feedback) =
            crate::code_intel::post_edit_diagnostics::new_error_feedback(&diag_paths, &diag_baseline)
                .await
        {
            output.push_str(&feedback);
        }
        for &i in &changed {
            let file = &files[i];
            if let Some(mtime) = report::mtime_ms(&file.path).await {
                if changed.len() == 1 {
                    output.push_str(&format!("\n[mtime_ms: {mtime}]"));
                } else {
                    output.push_str(&format!("\n[mtime_ms: {mtime}] {}", file.display));
                }
            }
        }
        Ok(ToolResult {
            success: true,
            output,
            error: None,
        })
    }
}
