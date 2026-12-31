// SPDX-License-Identifier: MIT
// Copyright (c) 2025-2026 SenWeaver
// Licensed under the MIT License.

use std::path::PathBuf;

use serde_json::Value;

const MAX_PATHS_PER_CALL: usize = 8;

pub fn note_tool_focus_paths(tool_name: &str, args: &Value) {
    let paths = extract_tool_paths(tool_name, args);
    if paths.is_empty() {
        return;
    }
    crate::context::builder::FocusPathRegistry::note(&paths);
}

pub fn extract_result_paths(tool_name: &str, result_output: &str) -> Vec<PathBuf> {
    let workspace = crate::session::current_session_context()
        .map(|c| PathBuf::from(c.workspace_dir))
        .or_else(|| std::env::current_dir().ok());
    let resolve = |raw: &str| -> Option<PathBuf> {
        let trimmed = raw.trim();
        if trimmed.is_empty() {
            return None;
        }
        let p = PathBuf::from(trimmed);
        if p.is_absolute() {
            Some(p)
        } else if let Some(ws) = workspace.as_ref() {
            Some(ws.join(p))
        } else {
            Some(p)
        }
    };

    let mut out: Vec<PathBuf> = Vec::new();
    let push = |raw: &str, out: &mut Vec<PathBuf>| {
        if let Some(abs) = resolve(raw) {
            if !out.contains(&abs) {
                out.push(abs);
            }
        }
    };
    match crate::agent::tool_authorizer::canonical_tool_name(tool_name) {
        "glob_edit" => {
            if result_output.trim_start().starts_with("Applied:") {
                for line in result_output.lines().skip(1) {
                    let trimmed = line.trim();
                    if trimmed.starts_with("```") {
                        break;
                    }
                    if let Some((path, rest)) = trimmed.rsplit_once(": ") {
                        if rest.contains("replacement") {
                            push(path, &mut out);
                        }
                    }
                }
            }
        }
        "patch_apply" => {
            for line in result_output.lines() {
                if line.starts_with("```") {
                    break;
                }
                let (kind, rest) = match line.split_once(' ') {
                    Some(parts) => parts,
                    None => continue,
                };
                let rest = rest.split(" (").next().unwrap_or(rest).trim();
                match kind {
                    "M" | "A" => push(rest, &mut out),
                    "R" => {
                        if let Some((_, to)) = rest.split_once(" -> ") {
                            push(to, &mut out);
                        }
                    }
                    _ => {}
                }
            }
        }
        "write_plan" => {
            for token in result_output.split(|c: char| c.is_whitespace() || c == ':' || c == ',') {
                let cleaned = token.trim_matches(|c: char| {
                    matches!(c, '`' | '"' | '\'' | '(' | ')' | '[' | ']')
                });
                if cleaned.len() < 4 || !(cleaned.contains('/') || cleaned.contains('\\')) {
                    continue;
                }
                let has_code_ext = std::path::Path::new(cleaned)
                    .extension()
                    .and_then(|e| e.to_str())
                    .is_some_and(|e| {
                        matches!(
                            e,
                            "rs" | "ts" | "tsx" | "js" | "jsx" | "mjs" | "cjs" | "py" | "go"
                                | "java" | "c" | "h" | "cpp" | "cc" | "cxx" | "hpp" | "hh"
                                | "hxx" | "json" | "toml" | "md"
                        )
                    });
                if !has_code_ext {
                    continue;
                }
                if let Some(abs) = resolve(cleaned) {
                    if !out.contains(&abs) {
                        out.push(abs);
                    }
                }
            }
        }
        canonical
            if crate::tools::effect::writes_files(canonical)
                && !crate::security::permissions::is_curator_owned_tool(canonical) =>
        {
            for line in result_output.lines() {
                let trimmed = line.trim_start();
                let rest = trimmed
                    .strip_prefix("Edited ")
                    .or_else(|| trimmed.strip_prefix("Wrote "))
                    .or_else(|| trimmed.strip_prefix("Created "));
                if let Some(rest) = rest {
                    let path = rest
                        .split(" (")
                        .next()
                        .unwrap_or(rest)
                        .split(": ")
                        .next()
                        .unwrap_or(rest);
                    push(path, &mut out);
                }
            }
        }
        _ => {}
    }
    out
}

pub fn extract_tool_paths(tool_name: &str, args: &Value) -> Vec<PathBuf> {
    let canonical = crate::agent::tool_authorizer::canonical_tool_name(tool_name);
    let observes_file = matches!(canonical, "file_read" | "pdf_read");
    if crate::security::permissions::is_curator_owned_tool(canonical)
        || (!observes_file && !crate::tools::effect::writes_files(canonical))
    {
        return Vec::new();
    }
    let mut raw: Vec<String> = Vec::new();
    let mut add = |value: &str| {
        let value = value.trim();
        if !value.is_empty() && !raw.iter().any(|existing| existing == value) {
            raw.push(value.to_string());
        }
    };
    for key in ["path", "file_path", "notebook_path", "target_notebook", "destination"] {
        if let Some(p) = args.get(key).and_then(Value::as_str) {
            add(p);
        }
    }
    for list in ["edits", "files"] {
        if let Some(items) = args.get(list).and_then(Value::as_array) {
            for item in items {
                if let Some(p) = item
                    .get("path")
                    .and_then(Value::as_str)
                    .or_else(|| item.as_str())
                {
                    add(p);
                }
            }
        }
    }
    for key in ["patch", "diff", "input"] {
        if let Some(patch) = args.get(key).and_then(Value::as_str) {
            for p in paths_from_patch_text(patch) {
                add(&p);
            }
        }
    }

    let workspace = crate::session::current_session_context()
        .map(|c| PathBuf::from(c.workspace_dir))
        .or_else(|| std::env::current_dir().ok());

    let mut out: Vec<PathBuf> = Vec::new();
    for candidate in raw.into_iter().take(MAX_PATHS_PER_CALL) {
        let trimmed = candidate.trim();
        if trimmed.is_empty() {
            continue;
        }
        let p = PathBuf::from(trimmed);
        let abs = if p.is_absolute() {
            p
        } else if let Some(ws) = workspace.as_ref() {
            ws.join(p)
        } else {
            p
        };
        if !out.contains(&abs) {
            out.push(abs);
        }
    }
    out
}

fn paths_from_patch_text(patch: &str) -> Vec<String> {
    let mut out = Vec::new();
    for line in patch.lines() {
        let line = line.trim_end_matches('\r');
        let candidate = if let Some(rest) = line.strip_prefix("+++ ") {
            Some(rest.split('\t').next().unwrap_or(rest).trim())
        } else if let Some(rest) = line.strip_prefix("*** Update File:") {
            Some(rest.trim())
        } else if let Some(rest) = line.strip_prefix("*** Add File:") {
            Some(rest.trim())
        } else if let Some(rest) = line.strip_prefix("*** Move to:") {
            Some(rest.trim())
        } else if let Some(rest) = line.strip_prefix("rename to ") {
            Some(rest.trim())
        } else {
            None
        };
        let Some(candidate) = candidate else { continue };
        if candidate.is_empty() || candidate == "/dev/null" {
            continue;
        }
        let cleaned = candidate
            .strip_prefix("b/")
            .or_else(|| candidate.strip_prefix("a/"))
            .unwrap_or(candidate);
        if !cleaned.is_empty() {
            out.push(cleaned.to_string());
        }
        if out.len() >= MAX_PATHS_PER_CALL {
            break;
        }
    }
    out
}
