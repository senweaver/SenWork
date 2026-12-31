// SPDX-License-Identifier: MIT
// Copyright (c) 2025-2026 SenWeaver
// Licensed under the MIT License.

use std::path::PathBuf;

pub fn uri_to_local_path(uri: &str) -> PathBuf {
    let rest = uri.strip_prefix("file://").unwrap_or(uri);
    let (host, path_part) = if rest.starts_with('/') {
        ("", rest)
    } else {
        match rest.find('/') {
            Some(idx) => (&rest[..idx], &rest[idx..]),
            None => (rest, ""),
        }
    };
    let host = if host.eq_ignore_ascii_case("localhost") {
        ""
    } else {
        host
    };
    let decoded = percent_decode_uri(path_part);
    if cfg!(windows) {
        if !host.is_empty() {
            return PathBuf::from(format!(r"\\{host}{}", decoded.replace('/', "\\")));
        }
        let without_slash = decoded.strip_prefix('/').unwrap_or(&decoded);
        let bytes = without_slash.as_bytes();
        let local = if bytes.len() >= 2 && bytes[1] == b':' && bytes[0].is_ascii_alphabetic() {
            without_slash.to_string()
        } else {
            decoded.clone()
        };
        PathBuf::from(local.replace('/', "\\"))
    } else if host.is_empty() {
        PathBuf::from(decoded)
    } else {
        PathBuf::from(format!("//{host}{decoded}"))
    }
}

fn percent_decode_uri(s: &str) -> String {
    let bytes = s.as_bytes();
    let mut out: Vec<u8> = Vec::with_capacity(bytes.len());
    let mut i = 0;
    while i < bytes.len() {
        if bytes[i] == b'%' && i + 2 < bytes.len() {
            let hi = (bytes[i + 1] as char).to_digit(16);
            let lo = (bytes[i + 2] as char).to_digit(16);
            if let (Some(hi), Some(lo)) = (hi, lo) {
                out.push((hi * 16 + lo) as u8);
                i += 3;
                continue;
            }
        }
        out.push(bytes[i]);
        i += 1;
    }
    String::from_utf8_lossy(&out).into_owned()
}

pub fn lsp_position_to_byte_offset(content: &str, line: usize, character_utf16: usize) -> usize {
    let bytes = content.as_bytes();
    let mut idx = 0usize;
    let mut current_line = 0usize;
    while current_line < line && idx < bytes.len() {
        match bytes[idx] {
            b'\n' => current_line += 1,
            b'\r' if bytes.get(idx + 1) != Some(&b'\n') => current_line += 1,
            _ => {}
        }
        idx += 1;
    }
    if current_line < line {
        return content.len();
    }
    let mut utf16_count = 0usize;
    for ch in content[idx..].chars() {
        if ch == '\n' || ch == '\r' || utf16_count >= character_utf16 {
            break;
        }
        utf16_count += ch.len_utf16();
        idx += ch.len_utf8();
    }
    idx
}

pub fn byte_offset_to_lsp_position(content: &str, offset: usize) -> (u32, u32) {
    let offset = offset.min(content.len());
    let bytes = content.as_bytes();
    let mut line = 0usize;
    let mut line_start = 0usize;
    for idx in 0..offset {
        let breaks = match bytes[idx] {
            b'\n' => true,
            b'\r' => bytes.get(idx + 1) != Some(&b'\n'),
            _ => false,
        };
        if breaks {
            line += 1;
            line_start = idx + 1;
        }
    }
    let column: usize = content
        .get(line_start..offset)
        .map(|segment| segment.chars().map(char::len_utf16).sum())
        .unwrap_or(0);
    (line as u32, column as u32)
}

pub fn apply_text_edits(
    content: &str,
    edits: &[serde_json::Value],
) -> Result<(String, usize), String> {
    let mut resolved: Vec<(usize, usize, usize, &str)> = Vec::with_capacity(edits.len());
    for (idx, edit) in edits.iter().enumerate() {
        let position = |pointer: &str| {
            edit.pointer(pointer)
                .and_then(|v| v.as_u64())
                .map(|v| v as usize)
        };
        let (Some(start_line), Some(start_char), Some(end_line), Some(end_char)) = (
            position("/range/start/line"),
            position("/range/start/character"),
            position("/range/end/line"),
            position("/range/end/character"),
        ) else {
            return Err(format!("edit #{} has no valid range", idx + 1));
        };
        let Some(new_text) = edit.get("newText").and_then(|v| v.as_str()) else {
            return Err(format!(
                "edit #{} has no newText (snippet edits are not supported)",
                idx + 1
            ));
        };
        let start = lsp_position_to_byte_offset(content, start_line, start_char);
        let end = lsp_position_to_byte_offset(content, end_line, end_char);
        if start > end {
            return Err(format!(
                "edit #{} has a range whose start is after its end",
                idx + 1
            ));
        }
        resolved.push((start, end, idx, new_text));
    }
    resolved.sort_by(|a, b| a.0.cmp(&b.0).then(a.1.cmp(&b.1)).then(a.2.cmp(&b.2)));
    if resolved.windows(2).any(|pair| pair[1].0 < pair[0].1) {
        return Err("the language server returned overlapping edits".to_string());
    }
    let mut out = String::with_capacity(content.len());
    let mut last = 0usize;
    for (start, end, _, text) in &resolved {
        out.push_str(&content[last..*start]);
        out.push_str(text);
        last = *end;
    }
    out.push_str(&content[last..]);
    Ok((out, resolved.len()))
}

pub fn adapt_edit_newtext_eols(
    edits: &[serde_json::Value],
    dominant: &str,
) -> Vec<serde_json::Value> {
    edits
        .iter()
        .map(|e| {
            let mut edit = e.clone();
            if let Some(new_text) = edit.get("newText").and_then(|v| v.as_str()) {
                if let Some(flavor) = crate::tools::file::eol::eol_flavor(new_text) {
                    if flavor != dominant {
                        let adapted =
                            crate::tools::file::eol::adapt_text_to_eol(new_text, dominant);
                        if let Some(slot) = edit.get_mut("newText") {
                            *slot = serde_json::Value::String(adapted);
                        }
                    }
                }
            }
            edit
        })
        .collect()
}

pub enum WorkspaceEditOp {
    Text {
        uri: String,
        edits: Vec<serde_json::Value>,
    },
    Create {
        uri: String,
        overwrite: bool,
        ignore_if_exists: bool,
    },
    Rename {
        old_uri: String,
        new_uri: String,
        overwrite: bool,
        ignore_if_exists: bool,
    },
    Delete {
        uri: String,
        ignore_if_not_exists: bool,
    },
}

fn required_str(value: &serde_json::Value, key: &str) -> Result<String, String> {
    value
        .get(key)
        .and_then(|v| v.as_str())
        .map(str::to_string)
        .ok_or_else(|| format!("workspace edit operation is missing '{key}'"))
}

pub fn workspace_edit_ops(edit: &serde_json::Value) -> Result<Vec<WorkspaceEditOp>, String> {
    let mut ops = Vec::new();
    if let Some(changes) = edit.get("documentChanges").and_then(|v| v.as_array()) {
        for change in changes {
            let flag = |name: &str| {
                change
                    .get("options")
                    .and_then(|o| o.get(name))
                    .and_then(|v| v.as_bool())
                    .unwrap_or(false)
            };
            match change.get("kind").and_then(|v| v.as_str()) {
                Some("create") => ops.push(WorkspaceEditOp::Create {
                    uri: required_str(change, "uri")?,
                    overwrite: flag("overwrite"),
                    ignore_if_exists: flag("ignoreIfExists"),
                }),
                Some("rename") => ops.push(WorkspaceEditOp::Rename {
                    old_uri: required_str(change, "oldUri")?,
                    new_uri: required_str(change, "newUri")?,
                    overwrite: flag("overwrite"),
                    ignore_if_exists: flag("ignoreIfExists"),
                }),
                Some("delete") => {
                    if flag("recursive") {
                        return Err(
                            "the language server asked to delete a directory recursively, which is \
                             not supported"
                                .to_string(),
                        );
                    }
                    ops.push(WorkspaceEditOp::Delete {
                        uri: required_str(change, "uri")?,
                        ignore_if_not_exists: flag("ignoreIfNotExists"),
                    });
                }
                Some(other) => {
                    return Err(format!("unsupported workspace edit operation '{other}'"));
                }
                None => {
                    let uri = change
                        .pointer("/textDocument/uri")
                        .and_then(|v| v.as_str())
                        .ok_or_else(|| "text document edit is missing its uri".to_string())?;
                    let edits = change
                        .get("edits")
                        .and_then(|v| v.as_array())
                        .cloned()
                        .unwrap_or_default();
                    ops.push(WorkspaceEditOp::Text {
                        uri: uri.to_string(),
                        edits,
                    });
                }
            }
        }
        return Ok(ops);
    }
    if let Some(changes) = edit.get("changes").and_then(|v| v.as_object()) {
        for (uri, edits) in changes {
            ops.push(WorkspaceEditOp::Text {
                uri: uri.clone(),
                edits: edits.as_array().cloned().unwrap_or_default(),
            });
        }
    }
    Ok(ops)
}
