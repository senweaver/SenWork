// SPDX-License-Identifier: MIT
// Copyright (c) 2025-2026 SenWeaver
// Licensed under the MIT License.

use serde_json::Value;
use std::ffi::OsString;
use std::path::{Component, Path, PathBuf};

const PATH_KEYS: &[&str] = &[
    "path",
    "file_path",
    "filePath",
    "filepath",
    "target_file",
    "targetFile",
    "notebook_path",
    "notebookPath",
    "source",
    "destination",
    "target_path",
    "old_path",
    "new_path",
];

const PATH_LIST_KEYS: &[&str] = &["paths", "files", "edits"];

const PATCH_KEYS: &[&str] = &["patch", "diff", "input"];

const URL_KEYS: &[&str] = &["url", "uri", "href", "link", "endpoint", "website"];

#[derive(Debug, Clone)]
pub(super) struct FileTarget {
    pub(super) display: String,
    relative: Option<String>,
    absolute: Option<String>,
}

pub(super) fn file_targets(args: &Value, workspace: Option<&Path>) -> Vec<FileTarget> {
    let mut seen: Vec<String> = Vec::new();
    let mut out = Vec::new();
    for raw in raw_targets(args) {
        if let Some(target) = normalize_target(&raw, workspace) {
            if !seen.contains(&target.display) {
                seen.push(target.display.clone());
                out.push(target);
            }
        }
    }
    out
}

fn raw_targets(args: &Value) -> Vec<String> {
    let mut out = Vec::new();
    let Some(obj) = args.as_object() else {
        return out;
    };
    collect_object_paths(args, &mut out);
    for key in PATH_LIST_KEYS {
        if let Some(items) = obj.get(*key).and_then(Value::as_array) {
            for item in items {
                match item {
                    Value::String(s) => out.push(s.clone()),
                    Value::Object(_) => collect_object_paths(item, &mut out),
                    _ => {}
                }
            }
        }
    }
    for key in PATCH_KEYS {
        if let Some(patch) = obj.get(*key).and_then(Value::as_str) {
            out.extend(patch_paths(patch));
        }
    }
    out
}

fn collect_object_paths(value: &Value, out: &mut Vec<String>) {
    let Some(obj) = value.as_object() else {
        return;
    };
    for key in PATH_KEYS {
        if let Some(s) = obj.get(*key).and_then(Value::as_str) {
            out.push(s.to_string());
        }
    }
}

fn patch_paths(patch: &str) -> Vec<String> {
    let lines: Vec<&str> = patch.lines().map(|l| l.trim_end_matches('\r')).collect();
    let mut out = Vec::new();
    for (idx, line) in lines.iter().enumerate() {
        let header_path = |rest: &str| -> String {
            let rest = rest.split('\t').next().unwrap_or(rest).trim();
            let rest = rest
                .strip_prefix("a/")
                .or_else(|| rest.strip_prefix("b/"))
                .unwrap_or(rest);
            rest.trim_matches('"').to_string()
        };
        let candidate = if let Some(rest) = line.strip_prefix("--- ") {
            lines
                .get(idx + 1)
                .is_some_and(|next| next.starts_with("+++ "))
                .then(|| header_path(rest))
        } else if let Some(rest) = line.strip_prefix("+++ ") {
            (idx > 0 && lines[idx - 1].starts_with("--- ")).then(|| header_path(rest))
        } else {
            ["*** Update File:", "*** Add File:", "*** Delete File:", "*** Move to:"]
                .iter()
                .find_map(|prefix| line.strip_prefix(prefix))
                .map(|rest| rest.trim().trim_matches('"').to_string())
        };
        if let Some(path) = candidate {
            if !path.is_empty() && path != "/dev/null" && !out.contains(&path) {
                out.push(path);
            }
        }
    }
    out
}

fn normalize_target(raw: &str, workspace: Option<&Path>) -> Option<FileTarget> {
    let trimmed = raw.trim().trim_matches('"');
    if trimmed.is_empty() {
        return None;
    }
    let expanded = expand_home(trimmed);
    let candidate = PathBuf::from(&expanded);
    let absolute_path = if is_absolute_like(&expanded) {
        Some(lexical_normalize(&candidate))
    } else {
        workspace.map(|ws| lexical_normalize(&ws.join(&candidate)))
    };
    let absolute = absolute_path.as_deref().map(path_to_slash);
    let relative = match (absolute.as_deref(), workspace) {
        (Some(abs), Some(ws)) => strip_root(abs, &path_to_slash(&lexical_normalize(ws))),
        (None, None) => {
            let rel = path_to_slash(&lexical_normalize(&candidate));
            (!rel.starts_with("..")).then_some(rel)
        }
        _ => None,
    }
    .filter(|rel| !rel.is_empty());
    let display = relative.clone().or_else(|| absolute.clone())?;
    Some(FileTarget {
        display,
        relative,
        absolute,
    })
}

fn is_absolute_like(path: &str) -> bool {
    let bytes = path.as_bytes();
    Path::new(path).is_absolute()
        || path.starts_with('/')
        || path.starts_with('\\')
        || (bytes.len() >= 3
            && bytes[0].is_ascii_alphabetic()
            && bytes[1] == b':'
            && (bytes[2] == b'/' || bytes[2] == b'\\'))
}

fn has_drive_prefix(pattern: &str) -> bool {
    let bytes = pattern.as_bytes();
    bytes.len() >= 3 && bytes[0].is_ascii_alphabetic() && bytes[1] == b':' && bytes[2] == b'/'
}

pub(super) fn home_dir() -> Option<PathBuf> {
    for var in ["HOME", "USERPROFILE"] {
        if let Some(value) = std::env::var_os(var) {
            if !value.is_empty() {
                return Some(PathBuf::from(value));
            }
        }
    }
    directories::UserDirs::new().map(|dirs| dirs.home_dir().to_path_buf())
}

fn expand_home(path: &str) -> String {
    if path == "~" || path.starts_with("~/") || path.starts_with("~\\") {
        if let Some(home) = home_dir() {
            return format!("{}{}", path_to_slash(&home), path[1..].replace('\\', "/"));
        }
    }
    path.to_string()
}

pub(super) fn lexical_normalize(path: &Path) -> PathBuf {
    let mut root = PathBuf::new();
    let mut parts: Vec<OsString> = Vec::new();
    for component in path.components() {
        match component {
            Component::Prefix(_) | Component::RootDir => root.push(component.as_os_str()),
            Component::CurDir => {}
            Component::ParentDir => {
                if parts.last().is_some_and(|last| last != "..") {
                    parts.pop();
                } else if root.as_os_str().is_empty() {
                    parts.push(OsString::from(".."));
                }
            }
            Component::Normal(part) => parts.push(part.to_os_string()),
        }
    }
    let mut out = root;
    for part in parts {
        out.push(part);
    }
    out
}

pub(super) fn path_to_slash(path: &Path) -> String {
    let raw = path.to_string_lossy().replace('\\', "/");
    let mut normalized = if let Some(rest) = raw.strip_prefix("//?/UNC/") {
        format!("//{rest}")
    } else if let Some(rest) = raw.strip_prefix("//?/") {
        rest.to_string()
    } else {
        raw
    };
    while normalized.len() > 1 && normalized.ends_with('/') && !normalized.ends_with(":/") {
        normalized.pop();
    }
    normalized
}

fn strip_root(absolute: &str, root: &str) -> Option<String> {
    let root = root.trim_end_matches('/');
    let (abs_cmp, root_cmp) = if cfg!(windows) {
        (absolute.to_ascii_lowercase(), root.to_ascii_lowercase())
    } else {
        (absolute.to_string(), root.to_string())
    };
    if abs_cmp == root_cmp {
        return Some(String::new());
    }
    let prefix = format!("{root_cmp}/");
    abs_cmp
        .starts_with(&prefix)
        .then(|| absolute[prefix.len()..].to_string())
}

pub(super) fn same_path(a: &Path, b: &Path) -> bool {
    let left = path_to_slash(&lexical_normalize(a));
    let right = path_to_slash(&lexical_normalize(b));
    if cfg!(windows) {
        left.eq_ignore_ascii_case(&right)
    } else {
        left == right
    }
}

pub(super) fn escape_glob(path: &str) -> String {
    let mut out = String::with_capacity(path.len() + 4);
    for c in path.chars() {
        match c {
            '*' | '?' | '[' | ']' | '{' | '}' => {
                out.push('[');
                out.push(c);
                out.push(']');
            }
            _ => out.push(c),
        }
    }
    out
}

fn build_glob(pattern: &str, case_insensitive: bool, literal_separator: bool) -> Result<globset::GlobMatcher, String> {
    globset::GlobBuilder::new(pattern)
        .literal_separator(literal_separator)
        .case_insensitive(case_insensitive)
        .backslash_escape(false)
        .build()
        .map(|glob| glob.compile_matcher())
        .map_err(|e| format!("invalid glob pattern '{pattern}': {e}"))
}

#[derive(Debug, Clone)]
pub(super) struct PathPattern {
    matcher: globset::GlobMatcher,
    absolute: bool,
}

impl PathPattern {
    pub(super) fn compile(raw: &str) -> Result<Self, String> {
        let trimmed = raw.trim();
        if trimmed.is_empty() {
            return Err("path pattern must not be empty".to_string());
        }
        let mut pattern = trimmed.replace('\\', "/");
        if pattern == "~" || pattern.starts_with("~/") {
            let home = home_dir().ok_or_else(|| "home directory is unavailable".to_string())?;
            pattern = format!("{}{}", path_to_slash(&home), &pattern[1..]);
        }
        let absolute = pattern.starts_with('/') || has_drive_prefix(&pattern);
        if !absolute {
            while let Some(rest) = pattern.strip_prefix("./") {
                pattern = rest.to_string();
            }
            if pattern.is_empty() || pattern.starts_with("../") || pattern == ".." {
                return Err(
                    "relative path patterns are matched inside the workspace and must not start with '..'"
                        .to_string(),
                );
            }
        }
        let matcher = build_glob(&pattern, cfg!(windows), true)?;
        Ok(Self { matcher, absolute })
    }

    pub(super) fn matches(&self, target: &FileTarget) -> bool {
        let candidate = if self.absolute {
            target.absolute.as_deref()
        } else {
            target.relative.as_deref()
        };
        candidate.is_some_and(|path| self.matcher.is_match(path))
    }
}

#[derive(Debug, Clone)]
pub(super) enum ArgPattern {
    Any,
    Domain(globset::GlobMatcher),
    Field {
        key: String,
        matcher: globset::GlobMatcher,
    },
}

impl ArgPattern {
    pub(super) fn compile(raw: &str) -> Result<Self, String> {
        let trimmed = raw.trim();
        if trimmed.is_empty() || trimmed == "*" {
            return Ok(Self::Any);
        }
        if let Some(host) = trimmed.strip_prefix("domain:") {
            let host = host.trim().to_ascii_lowercase();
            if host.is_empty() {
                return Err("domain pattern must name a host, e.g. domain:*.example.com".to_string());
            }
            return Ok(Self::Domain(build_glob(&host, true, false)?));
        }
        if let Some((key, value)) = trimmed.split_once('=') {
            let key = key.trim();
            let valid_key = !key.is_empty()
                && key
                    .chars()
                    .all(|c| c.is_ascii_alphanumeric() || matches!(c, '_' | '-' | '.'));
            if !valid_key {
                return Err(format!("invalid argument name '{key}' in pattern"));
            }
            return Ok(Self::Field {
                key: key.to_string(),
                matcher: build_glob(value.trim(), false, false)?,
            });
        }
        Err("patterns for this tool must be `argument=glob`, `domain:host-glob`, or `*`".to_string())
    }

    pub(super) fn matches(&self, args: &Value, require_all: bool) -> bool {
        match self {
            Self::Any => true,
            Self::Domain(matcher) => url_host(args).is_some_and(|host| matcher.is_match(host.as_str())),
            Self::Field { key, matcher } => {
                let values = field_values(args, key);
                if values.is_empty() {
                    return false;
                }
                if require_all {
                    values.iter().all(|v| matcher.is_match(v.as_str()))
                } else {
                    values.iter().any(|v| matcher.is_match(v.as_str()))
                }
            }
        }
    }
}

fn url_host(args: &Value) -> Option<String> {
    let raw = URL_KEYS
        .iter()
        .find_map(|key| args.get(*key).and_then(Value::as_str))?;
    let after_scheme = raw.split_once("://").map_or(raw, |(_, rest)| rest);
    let authority = after_scheme.split(['/', '?', '#']).next().unwrap_or("");
    let host_port = authority.rsplit_once('@').map_or(authority, |(_, host)| host);
    let host = match host_port.strip_prefix('[') {
        Some(rest) => rest.split(']').next().unwrap_or(rest),
        None => host_port.split(':').next().unwrap_or(host_port),
    };
    let host = host.trim().trim_end_matches('.').to_ascii_lowercase();
    (!host.is_empty()).then_some(host)
}

fn field_values(args: &Value, key: &str) -> Vec<String> {
    let scalar = |value: &Value| -> Option<String> {
        match value {
            Value::String(s) => Some(s.clone()),
            Value::Number(n) => Some(n.to_string()),
            Value::Bool(b) => Some(b.to_string()),
            _ => None,
        }
    };
    match args.get(key) {
        Some(Value::Array(items)) => items.iter().filter_map(scalar).collect(),
        Some(value) => scalar(value).into_iter().collect(),
        None => Vec::new(),
    }
}
