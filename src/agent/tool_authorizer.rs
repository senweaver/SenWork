// SPDX-License-Identifier: MIT
// Copyright (c) 2025-2026 SenWeaver
// Licensed under the MIT License.

use serde_json::{Map, Value};

const PATH_ALIASES: &[&str] = &["file_path", "filePath", "filepath", "target_file", "targetFile"];
const NOTEBOOK_PATH_ALIASES: &[&str] = &[
    "notebook_path",
    "notebookPath",
    "target_notebook",
    "targetNotebook",
    "file_path",
    "filePath",
    "filepath",
];
const COLUMN_ALIASES: &[&str] = &["character"];
const CHARACTER_ALIASES: &[&str] = &["column", "col"];
const OPERATION_ALIASES: &[&str] = &["action", "op"];
const OLD_STRING_ALIASES: &[&str] = &["old_str", "oldString", "old_text", "oldText"];
const NEW_STRING_ALIASES: &[&str] = &["new_str", "newString", "new_text", "newText"];
const REPLACE_ALL_ALIASES: &[&str] = &["replaceAll"];
const NEAR_LINE_ALIASES: &[&str] = &["nearLine"];
const CONTENT_ALIASES: &[&str] = &["contents", "text", "file_text", "fileText"];
const EXPECTED_MTIME_ALIASES: &[&str] = &["expectedMtimeMs"];

pub fn canonical_tool_alias(name: &str) -> Option<&'static str> {
    let mapped = match name.to_ascii_lowercase().as_str() {
        "grep" | "ripgrep" | "rg" | "code_search" | "codesearch" | "search_files"
        | "searchfiles" | "search_code" => "content_search",
        "read" | "readfile" | "read_file" | "cat" | "view" | "viewfile" => "file_read",
        "write" | "writefile" | "write_file" | "create_file" | "createfile" => "file_write",
        "edit" | "str_replace" | "str_replace_editor" | "str_replace_based_edit_tool"
        | "edit_file" | "editfile" | "search_replace" | "multi_edit" | "multiedit" => "file_edit",
        "apply_patch" | "applypatch" | "diff_apply" | "diffapply" => "patch_apply",
        "bash" | "sh" | "exec" | "command" | "cmd" | "terminal" | "run_command"
        | "runcommand" | "shell_command" => "shell",
        "web_search" | "websearch" | "web-search" | "search_web" | "websearch_tool" => {
            "web_search_tool"
        }
        "ls" | "list_files" | "listfiles" | "list_dir" | "listdir" | "dir" | "file_list"
        | "filelist" => "dir_list",
        "askquestion" => "ask_question",
        "askuser" => "ask_user",
        "memory_search" | "memorysearch" | "memrecall" | "memory_query" => "memory_recall",
        "lsp_symbols" | "lspsymbols" | "symbols" | "lsp_hover" | "lsphover"
        | "lsp_definition" => "lsp",
        _ => return None,
    };
    Some(mapped)
}

pub fn canonical_tool_name(name: &str) -> &str {
    canonical_tool_alias(name).unwrap_or(name)
}

fn rename_key(obj: &mut Map<String, Value>, aliases: &[&str], canonical: &str) {
    for alias in aliases {
        let Some(value) = obj.remove(*alias) else {
            continue;
        };
        match obj.get(canonical) {
            None | Some(Value::Null) => {
                obj.insert(canonical.to_string(), value);
            }
            Some(existing) if *existing == value => {}
            Some(_) => {
                obj.insert((*alias).to_string(), value);
            }
        }
    }
}

fn rename_edit_keys(obj: &mut Map<String, Value>) {
    rename_key(obj, PATH_ALIASES, "path");
    rename_key(obj, OLD_STRING_ALIASES, "old_string");
    rename_key(obj, NEW_STRING_ALIASES, "new_string");
    rename_key(obj, REPLACE_ALL_ALIASES, "replace_all");
    rename_key(obj, NEAR_LINE_ALIASES, "near_line");
    rename_key(obj, EXPECTED_MTIME_ALIASES, "expected_mtime_ms");
}

fn edit_args(args: Value) -> Value {
    let Value::Object(mut obj) = args else {
        return args;
    };
    rename_edit_keys(&mut obj);
    if let Some(Value::Array(items)) = obj.get_mut("edits") {
        for item in items.iter_mut() {
            if let Value::Object(item_obj) = item {
                rename_edit_keys(item_obj);
            }
        }
    }
    Value::Object(obj)
}

fn write_args(args: Value) -> Value {
    let Value::Object(mut obj) = args else {
        return args;
    };
    rename_key(&mut obj, PATH_ALIASES, "path");
    rename_key(&mut obj, CONTENT_ALIASES, "content");
    rename_key(&mut obj, EXPECTED_MTIME_ALIASES, "expected_mtime_ms");
    Value::Object(obj)
}

fn path_args(args: Value, aliases: &[&str]) -> Value {
    let Value::Object(mut obj) = args else {
        return args;
    };
    rename_key(&mut obj, aliases, "path");
    Value::Object(obj)
}

fn lsp_rename_args(args: Value) -> Value {
    let Value::Object(mut obj) = args else {
        return args;
    };
    rename_key(&mut obj, PATH_ALIASES, "path");
    rename_key(&mut obj, COLUMN_ALIASES, "column");
    Value::Object(obj)
}

fn lsp_args(called_as: &str, args: Value) -> Value {
    let Value::Object(mut obj) = args else {
        return args;
    };
    rename_key(&mut obj, PATH_ALIASES, "path");
    rename_key(&mut obj, OPERATION_ALIASES, "operation");
    rename_key(&mut obj, CHARACTER_ALIASES, "character");
    let has_text = |obj: &Map<String, Value>, key: &str| {
        obj.get(key)
            .and_then(Value::as_str)
            .is_some_and(|value| !value.trim().is_empty())
    };
    if !has_text(&obj, "operation") {
        let implied = match called_as {
            "lsp_hover" | "lsphover" => Some("hover"),
            "lsp_definition" => Some("goto_definition"),
            "lsp_symbols" | "lspsymbols" | "symbols" => Some(if has_text(&obj, "path") {
                "document_symbols"
            } else {
                "workspace_symbols"
            }),
            _ => None,
        };
        if let Some(operation) = implied {
            obj.insert("operation".to_string(), Value::String(operation.to_string()));
        }
    }
    Value::Object(obj)
}

fn read_args(args: Value) -> Value {
    let Value::Object(mut obj) = args else {
        return args;
    };
    rename_key(&mut obj, PATH_ALIASES, "path");
    if let Some(range) = obj.remove("view_range") {
        let bounds: Vec<i64> = range
            .as_array()
            .map(|items| items.iter().filter_map(Value::as_i64).collect())
            .unwrap_or_default();
        if let Some(&start) = bounds.first() {
            if start >= 1 && !obj.contains_key("offset") {
                obj.insert("offset".to_string(), Value::from(start));
            }
            if let Some(&end) = bounds.get(1) {
                if end >= start && !obj.contains_key("limit") {
                    obj.insert("limit".to_string(), Value::from(end - start + 1));
                }
            }
        }
    }
    Value::Object(obj)
}

fn multi_edit_call(args: Value) -> (String, Value) {
    let Value::Object(mut obj) = args else {
        return ("file_edit".to_string(), args);
    };
    rename_key(&mut obj, PATH_ALIASES, "path");
    rename_key(&mut obj, EXPECTED_MTIME_ALIASES, "expected_mtime_ms");
    let top_path = obj.get("path").and_then(Value::as_str).map(str::to_string);
    let mut items: Vec<Value> = match obj.remove("edits") {
        Some(Value::Array(items)) => items,
        Some(other) => vec![other],
        None => Vec::new(),
    };
    let mut item_mtimes: Vec<Value> = Vec::new();
    let mut item_paths: Vec<String> = Vec::new();
    for item in items.iter_mut() {
        if let Value::Object(item_obj) = item {
            rename_edit_keys(item_obj);
            if let Some(mtime) = item_obj.remove("expected_mtime_ms") {
                if !mtime.is_null() {
                    item_mtimes.push(mtime);
                }
            }
            if let Some(path) = item_obj
                .get("path")
                .and_then(Value::as_str)
                .map(str::to_string)
                .or_else(|| top_path.clone())
            {
                if !item_paths.contains(&path) {
                    item_paths.push(path);
                }
            }
        }
    }
    if !obj.contains_key("expected_mtime_ms")
        && item_paths.len() == 1
        && !item_mtimes.is_empty()
        && item_mtimes.iter().all(|m| *m == item_mtimes[0])
    {
        obj.insert("expected_mtime_ms".to_string(), item_mtimes[0].clone());
    }

    let mut edit = Map::new();
    if let Some(path) = top_path {
        edit.insert("path".to_string(), Value::String(path));
    }
    edit.insert("edits".to_string(), Value::Array(items));
    for key in ["expected_mtime_ms", "encoding"] {
        if let Some(value) = obj.remove(key) {
            edit.insert(key.to_string(), value);
        }
    }
    ("file_edit".to_string(), Value::Object(edit))
}

fn has_file_headers(diff: &str) -> bool {
    let mut previous_minus = false;
    for line in diff.lines() {
        if line.starts_with("@@") {
            return false;
        }
        if line.starts_with("diff --git ") {
            return true;
        }
        if previous_minus && line.starts_with("+++ ") {
            return true;
        }
        previous_minus = line.starts_with("--- ");
    }
    false
}

fn diff_apply_args(args: Value) -> Value {
    let Value::Object(obj) = args else {
        return args;
    };
    let mut patch = String::new();
    if let Some(Value::Array(files)) = obj.get("files") {
        for entry in files {
            let path = entry
                .get("path")
                .or_else(|| entry.get("file_path"))
                .and_then(Value::as_str)
                .unwrap_or("")
                .trim()
                .replace('\\', "/");
            let diff = entry
                .get("diff")
                .or_else(|| entry.get("patch"))
                .and_then(Value::as_str)
                .unwrap_or("");
            if diff.trim().is_empty() {
                continue;
            }
            if !patch.is_empty() && !patch.ends_with('\n') {
                patch.push('\n');
            }
            if !path.is_empty() && !has_file_headers(diff) {
                patch.push_str(&format!("--- a/{path}\n+++ b/{path}\n"));
            }
            patch.push_str(diff);
            if !patch.ends_with('\n') {
                patch.push('\n');
            }
        }
    } else if let Some(Value::String(single)) = obj
        .get("patch")
        .or_else(|| obj.get("diff"))
        .or_else(|| obj.get("input"))
    {
        let path = obj
            .get("path")
            .or_else(|| obj.get("file_path"))
            .and_then(Value::as_str)
            .map(|p| p.trim().replace('\\', "/"))
            .filter(|p| !p.is_empty());
        if let Some(path) = path.filter(|_| !has_file_headers(single)) {
            patch.push_str(&format!("--- a/{path}\n+++ b/{path}\n"));
        }
        patch.push_str(single);
    }
    let mut out = Map::new();
    out.insert("patch".to_string(), Value::String(patch));
    let action_dry_run = obj
        .get("action")
        .and_then(Value::as_str)
        .map(|action| action.trim().to_ascii_lowercase())
        .and_then(|action| match action.as_str() {
            "preview" | "stats" | "check" | "dry_run" | "dry-run" => Some(true),
            "apply" => Some(false),
            _ => None,
        });
    match obj.get("dry_run").filter(|v| !v.is_null()) {
        Some(dry_run) => {
            out.insert("dry_run".to_string(), dry_run.clone());
        }
        None => {
            if let Some(dry_run) = action_dry_run {
                out.insert("dry_run".to_string(), Value::Bool(dry_run));
            }
        }
    }
    Value::Object(out)
}

fn apply_patch_args(args: Value) -> Value {
    match args {
        Value::String(patch) => {
            let mut out = Map::new();
            out.insert("patch".to_string(), Value::String(patch));
            Value::Object(out)
        }
        Value::Object(mut obj) => {
            if !obj.get("patch").is_some_and(Value::is_string) {
                let moved = ["input", "diff"]
                    .iter()
                    .find_map(|key| obj.remove(*key).filter(Value::is_string));
                if let Some(patch) = moved {
                    obj.insert("patch".to_string(), patch);
                }
            }
            obj.remove("input");
            Value::Object(obj)
        }
        other => other,
    }
}

fn editor_command_call(args: Value) -> (String, Value) {
    let command = args
        .get("command")
        .and_then(Value::as_str)
        .map(str::to_ascii_lowercase);
    let strip_command = |value: Value| -> Value {
        let Value::Object(mut obj) = value else {
            return value;
        };
        obj.remove("command");
        Value::Object(obj)
    };
    match command.as_deref() {
        Some("view") => ("file_read".to_string(), read_args(strip_command(args))),
        Some("create") => ("file_write".to_string(), write_args(strip_command(args))),
        Some("str_replace") => ("file_edit".to_string(), edit_args(strip_command(args))),
        _ => ("file_edit".to_string(), edit_args(args)),
    }
}

pub fn canonicalize_tool_call(name: &str, args: Value) -> (String, Value) {
    let called_as = name.to_ascii_lowercase();
    match called_as.as_str() {
        "multi_edit" | "multiedit" => multi_edit_call(args),
        "diff_apply" | "diffapply" => ("patch_apply".to_string(), diff_apply_args(args)),
        "apply_patch" | "applypatch" => ("patch_apply".to_string(), apply_patch_args(args)),
        "str_replace_editor" | "str_replace_based_edit_tool" => editor_command_call(args),
        "str_replace" | "edit" | "edit_file" | "editfile" | "search_replace" | "file_edit" => {
            ("file_edit".to_string(), edit_args(args))
        }
        "write" | "writefile" | "write_file" | "create_file" | "createfile" | "file_write" => {
            ("file_write".to_string(), write_args(args))
        }
        "read" | "readfile" | "read_file" | "cat" | "view" | "viewfile" | "file_read" => {
            ("file_read".to_string(), read_args(args))
        }
        _ => {
            let canonical = canonical_tool_name(name);
            let args = match canonical {
                "apply_edit" | "lsp_format" | "inline_complete" => path_args(args, PATH_ALIASES),
                "lsp" => lsp_args(&called_as, args),
                "lsp_rename" => lsp_rename_args(args),
                "notebook_edit" => path_args(args, NOTEBOOK_PATH_ALIASES),
                _ => args,
            };
            (canonical.to_string(), args)
        }
    }
}

pub fn authorize_tool_dispatch(tool_name: &str) -> Result<(), String> {
    if crate::security::estop::is_kill_all() {
        return Err(
            "Emergency stop engaged (kill_all): all tool execution is halted".to_string(),
        );
    }
    let canonical = canonical_tool_name(tool_name);
    if crate::security::estop::is_tool_frozen(tool_name)
        || (canonical != tool_name && crate::security::estop::is_tool_frozen(canonical))
    {
        return Err(format!(
            "Tool '{tool_name}' is frozen by an active emergency stop"
        ));
    }
    Ok(())
}
