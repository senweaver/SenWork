// SPDX-License-Identifier: MIT
// Copyright (c) 2025-2026 SenWeaver
// Licensed under the MIT License.
use super::super::traits::{Tool, ToolResult};
use crate::security::SecurityPolicy;
use async_trait::async_trait;
use serde_json::json;
use std::collections::HashSet;
use std::fmt::Write as _;
use std::path::{Path, PathBuf};
use std::sync::Arc;

const DEFAULT_MAX_RESULTS: usize = 200;
const MAX_RESULTS: usize = 1000;
const HARD_COLLECT_CAP: usize = 100_000;
const OUTPUT_RESERVE_BYTES: usize = 1_024;

use super::{GLOB_WALK_TIMEOUT_SECS, SKIP_DIRS};

pub struct GlobSearchTool {
    security: Arc<SecurityPolicy>,
}

impl GlobSearchTool {
    pub fn new(security: Arc<SecurityPolicy>) -> Self {
        Self { security }
    }
}

fn failure(message: impl Into<String>) -> ToolResult {
    ToolResult {
        success: false,
        output: String::new(),
        error: Some(message.into()),
    }
}

fn has_glob_meta(component: &str) -> bool {
    component.contains(['*', '?', '[', ']', '{', '}'])
}

fn normalize_separators(pattern: &str) -> String {
    if cfg!(windows) {
        pattern.replace('\\', "/")
    } else {
        pattern.to_string()
    }
}

fn is_absolute_pattern(pattern: &str) -> bool {
    let bytes = pattern.as_bytes();
    pattern.starts_with('/')
        || pattern.starts_with('~')
        || (bytes.len() >= 2 && bytes[0].is_ascii_alphabetic() && bytes[1] == b':')
}

fn split_absolute_pattern(pattern: &str) -> (String, String) {
    let components: Vec<&str> = pattern.split('/').collect();
    let literal_len = components
        .iter()
        .position(|c| has_glob_meta(c))
        .unwrap_or(components.len().saturating_sub(1));
    let mut root = components[..literal_len].join("/");
    if root.is_empty() {
        root = "/".to_string();
    } else if root.ends_with(':') {
        root.push('/');
    }
    (root, components[literal_len..].join("/"))
}

fn effective_pattern(relative: &str, anchored: bool) -> String {
    let trimmed = relative.trim_start_matches("./");
    if anchored || trimmed.contains('/') || trimmed.starts_with("**") {
        trimmed.to_string()
    } else {
        format!("**/{trimmed}")
    }
}

fn describe_root(root: &Path, workspace_canon: &Path) -> String {
    match crate::util::path_relative_to(root, workspace_canon) {
        Some(rel) if rel.as_os_str().is_empty() => "the workspace root".to_string(),
        Some(rel) => rel.to_string_lossy().replace('\\', "/"),
        None => crate::util::strip_verbatim_prefix(root.to_path_buf())
            .to_string_lossy()
            .replace('\\', "/"),
    }
}

fn explicit_skip_dirs(pattern: &str) -> HashSet<&'static str> {
    pattern
        .split('/')
        .filter_map(|component| SKIP_DIRS.iter().copied().find(|dir| *dir == component))
        .collect()
}

fn display_path(path: &Path, workspace_canon: &Path) -> String {
    match crate::util::path_relative_to(path, workspace_canon) {
        Some(rel) if !rel.as_os_str().is_empty() => rel.to_string_lossy().replace('\\', "/"),
        _ => crate::util::strip_verbatim_prefix(path.to_path_buf())
            .to_string_lossy()
            .replace('\\', "/"),
    }
}

struct WalkResult {
    entries: Vec<(String, std::time::SystemTime)>,
    hit_cap: bool,
    timed_out: bool,
}

fn walk_matches(
    root: &Path,
    workspace_canon: &Path,
    matcher: &globset::GlobMatcher,
    explicit: &HashSet<&'static str>,
) -> WalkResult {
    let deadline =
        std::time::Instant::now() + std::time::Duration::from_secs(GLOB_WALK_TIMEOUT_SECS);
    let respect_ignore = explicit.is_empty();
    let explicit_owned: HashSet<String> = explicit.iter().map(|s| (*s).to_string()).collect();
    let walker = ignore::WalkBuilder::new(root)
        .hidden(false)
        .parents(respect_ignore)
        .ignore(respect_ignore)
        .git_ignore(respect_ignore)
        .git_exclude(respect_ignore)
        .git_global(respect_ignore)
        .require_git(false)
        .follow_links(false)
        .filter_entry(move |entry| {
            if entry.depth() == 0 || !entry.file_type().is_some_and(|t| t.is_dir()) {
                return true;
            }
            let Some(name) = entry.file_name().to_str() else {
                return true;
            };
            !SKIP_DIRS.contains(&name) || explicit_owned.contains(name)
        })
        .build();
    let mut result = WalkResult {
        entries: Vec::new(),
        hit_cap: false,
        timed_out: false,
    };
    for entry in walker {
        if std::time::Instant::now() >= deadline {
            result.timed_out = true;
            break;
        }
        let Ok(entry) = entry else {
            continue;
        };
        if !entry.file_type().is_some_and(|t| t.is_file()) {
            continue;
        }
        let Ok(rel) = entry.path().strip_prefix(root) else {
            continue;
        };
        if !matcher.is_match(rel) {
            continue;
        }
        if result.entries.len() >= HARD_COLLECT_CAP {
            result.hit_cap = true;
            break;
        }
        let mtime = entry
            .metadata()
            .ok()
            .and_then(|m| m.modified().ok())
            .unwrap_or(std::time::UNIX_EPOCH);
        result
            .entries
            .push((display_path(entry.path(), workspace_canon), mtime));
    }
    result
        .entries
        .sort_by(|a, b| b.1.cmp(&a.1).then_with(|| a.0.cmp(&b.0)));
    result
}

#[async_trait]
impl Tool for GlobSearchTool {
    fn name(&self) -> &str {
        "glob_search"
    }

    fn description(&self) -> &str {
        "Find files by glob pattern. The pattern is matched against paths relative to `path` \
         (default: the workspace root); a pattern without '/' matches file names at any depth, \
         so '*.rs' behaves like '**/*.rs'. '*' does not cross directory separators, '**' does, \
         and '{a,b}' alternatives are supported. Respects .gitignore/.ignore and skips .git, \
         node_modules, target, dist, build and similar build/vendor directories unless the \
         pattern names them explicitly (for example 'node_modules/**/package.json'). Results \
         are workspace-relative paths with forward slashes, newest modification time first \
         (ties alphabetical), capped at max_results with a 'Showing <n> of <total> files' note."
    }

    fn mcp_safe(&self) -> bool {
        true
    }

    fn effect(&self) -> crate::tools::ToolEffect {
        crate::tools::ToolEffect::ReadOnly
    }

    fn parameters_schema(&self) -> serde_json::Value {
        json!({
            "type": "object",
            "properties": {
                "pattern": {
                    "type": "string",
                    "description": "Glob pattern, e.g. '**/*.rs', 'src/**/mod.rs', '*.{ts,tsx}'"
                },
                "path": {
                    "type": "string",
                    "description": "Directory to search in, relative to the workspace root or absolute inside it. Defaults to the workspace root"
                },
                "max_results": {
                    "type": "integer",
                    "description": "Maximum number of paths to return (default 200, max 1000)"
                }
            },
            "required": ["pattern"]
        })
    }

    async fn execute(&self, args: serde_json::Value) -> anyhow::Result<ToolResult> {
        let raw_pattern = args
            .get("pattern")
            .and_then(|v| v.as_str())
            .map(str::trim)
            .filter(|s| !s.is_empty())
            .ok_or_else(|| anyhow::anyhow!("Missing 'pattern' parameter"))?;
        let path_arg = args
            .get("path")
            .and_then(|v| v.as_str())
            .map(str::trim)
            .filter(|s| !s.is_empty() && *s != ".");
        let max_results = args
            .get("max_results")
            .and_then(|v| {
                v.as_u64()
                    .or_else(|| v.as_str().and_then(|s| s.trim().parse::<u64>().ok()))
            })
            .map_or(DEFAULT_MAX_RESULTS, |v| {
                usize::try_from(v).unwrap_or(MAX_RESULTS).clamp(1, MAX_RESULTS)
            });

        if self.security.is_rate_limited() {
            return Ok(failure("Rate limit exceeded: too many actions in the last hour"));
        }

        let pattern = normalize_separators(raw_pattern);
        let anchored = is_absolute_pattern(&pattern);
        let (root_arg, relative_pattern) = if anchored {
            if path_arg.is_some() {
                return Ok(failure(
                    "Pass either an absolute pattern or `path` plus a relative pattern, not both.",
                ));
            }
            split_absolute_pattern(&pattern)
        } else {
            (
                path_arg.unwrap_or(".").to_string(),
                pattern.trim_start_matches("./").to_string(),
            )
        };
        if relative_pattern.is_empty() {
            return Ok(failure(
                "The glob pattern selects a directory, not files; add a file pattern such as '**/*'.",
            ));
        }
        if relative_pattern.split('/').any(|c| c == "..") {
            return Ok(failure(
                "'..' is not allowed inside glob patterns; set `path` to choose a different search directory.",
            ));
        }

        if !self.security.is_path_allowed(&root_arg) {
            return Ok(failure(format!(
                "Path '{root_arg}' is not allowed by the security policy."
            )));
        }

        if !self.security.record_action() {
            return Ok(failure("Rate limit exceeded: action budget exhausted"));
        }

        let glob_pattern = effective_pattern(&relative_pattern, anchored);
        let matcher = match globset::GlobBuilder::new(&glob_pattern)
            .literal_separator(true)
            .case_insensitive(cfg!(windows))
            .backslash_escape(!cfg!(windows))
            .build()
        {
            Ok(glob) => glob.compile_matcher(),
            Err(e) => {
                return Ok(failure(format!(
                    "Invalid glob pattern '{raw_pattern}': {e}. Use '*' within a directory name, '**' across directories and '{{a,b}}' for alternatives."
                )));
            }
        };

        let root = self.security.resolve_tool_path(&root_arg);
        let workspace = self.security.workspace_dir();
        let canon = tokio::task::spawn_blocking(move || {
            let root = std::fs::canonicalize(&root);
            let workspace_canon = std::fs::canonicalize(&workspace).unwrap_or(workspace);
            (root, workspace_canon)
        })
        .await
        .map_err(|e| anyhow::anyhow!("glob_search join error: {e}"))?;
        let workspace_canon = canon.1;
        let root_canon: PathBuf = match canon.0 {
            Ok(p) => p,
            Err(e) => {
                return Ok(failure(format!(
                    "Cannot search in '{root_arg}': {e}. Pass an existing directory relative to the workspace root."
                )));
            }
        };
        if !root_canon.is_dir() {
            return Ok(failure(format!(
                "'{root_arg}' is a file, not a directory; pass its parent directory as `path` or use file_read."
            )));
        }
        if !self.security.is_resolved_path_allowed(&root_canon) {
            return Ok(failure(
                self.security.resolved_path_violation_message(&root_canon),
            ));
        }

        let explicit = explicit_skip_dirs(&glob_pattern);
        let root_for_walk = root_canon.clone();
        let workspace_for_walk = workspace_canon.clone();
        let walk = tokio::task::spawn_blocking(move || {
            walk_matches(&root_for_walk, &workspace_for_walk, &matcher, &explicit)
        })
        .await
        .map_err(|e| anyhow::anyhow!("glob_search join error: {e}"))?;

        let total = walk.entries.len();
        if total == 0 {
            let output = if walk.timed_out {
                format!(
                    "No files matching '{raw_pattern}' were found before the search stopped after {GLOB_WALK_TIMEOUT_SECS}s. Narrow the pattern or set `path` to a subdirectory and retry."
                )
            } else {
                format!(
                    "No files matching '{raw_pattern}' found under {}. .gitignored files and build/vendor directories are skipped unless the pattern names them.",
                    describe_root(&root_canon, &workspace_canon)
                )
            };
            return Ok(ToolResult {
                success: true,
                output,
                error: None,
            });
        }

        let budget = crate::agent::tool_handler::output_compressor::tool_result_char_cap()
            .saturating_sub(OUTPUT_RESERVE_BYTES)
            .max(4_096);
        let mut buf = String::new();
        let mut shown = 0usize;
        for (path, _) in walk.entries.iter().take(max_results) {
            if buf.len() + path.len() + 1 > budget && shown > 0 {
                break;
            }
            buf.push_str(path);
            buf.push('\n');
            shown += 1;
        }
        buf.push('\n');
        if walk.timed_out {
            let _ = writeln!(
                buf,
                "Note: the search stopped after {GLOB_WALK_TIMEOUT_SECS}s, so some matching files may be missing; narrow the pattern or `path` for a complete listing."
            );
        }
        let total_label = if walk.hit_cap {
            format!("at least {total}")
        } else {
            total.to_string()
        };
        let _ = write!(buf, "Total: {total_label} files");
        if shown < total || walk.hit_cap {
            let _ = write!(
                buf,
                "\nShowing {shown} of {total_label} files (most recently modified first); narrow the pattern or `path`, or raise max_results, to see others."
            );
        }

        Ok(ToolResult {
            success: true,
            output: buf,
            error: None,
        })
    }
}
