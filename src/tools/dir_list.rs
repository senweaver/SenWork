// SPDX-License-Identifier: MIT
// Copyright (c) 2025-2026 SenWeaver
// Licensed under the MIT License.

use super::traits::{Tool, ToolResult};
use crate::security::SecurityPolicy;
use async_trait::async_trait;
use serde_json::json;
use std::collections::{BTreeMap, HashSet};
use std::fmt::Write;
use std::path::{Path, PathBuf};
use std::sync::Arc;

const MAX_DEPTH: usize = 5;
const MAX_ENTRIES: usize = 500;
const MAX_COLLECT: usize = 20_000;
const WALK_TIMEOUT_SECS: u64 = 10;
const MAX_IGNORED_NAMES: usize = 8;
const DEFAULT_SKIP_DIRS: &[&str] = &[".git", "node_modules", "target"];

pub struct DirListTool {
    security: Arc<SecurityPolicy>,
}

impl DirListTool {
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

fn arg_bool(args: &serde_json::Value, key: &str, default: bool) -> bool {
    match args.get(key) {
        Some(serde_json::Value::Bool(b)) => *b,
        Some(serde_json::Value::String(s)) => match s.trim().to_ascii_lowercase().as_str() {
            "true" | "1" | "yes" => true,
            "false" | "0" | "no" => false,
            _ => default,
        },
        _ => default,
    }
}

#[derive(Debug, Clone)]
struct Child {
    name: String,
    path: PathBuf,
    is_dir: bool,
    size: u64,
    symlink: bool,
}

struct Listing {
    children: BTreeMap<PathBuf, Vec<Child>>,
    ignored_top: Vec<String>,
    collect_capped: bool,
    timed_out: bool,
}

fn sort_children(children: &mut [Child]) {
    children.sort_by(|a, b| {
        b.is_dir
            .cmp(&a.is_dir)
            .then_with(|| a.name.to_lowercase().cmp(&b.name.to_lowercase()))
            .then_with(|| a.name.cmp(&b.name))
    });
}

fn collect_listing(
    root: &Path,
    depth: usize,
    show_hidden: bool,
    include_ignored: bool,
    security: &SecurityPolicy,
) -> Listing {
    let deadline =
        std::time::Instant::now() + std::time::Duration::from_secs(WALK_TIMEOUT_SECS);
    let respect_ignore = !include_ignored;
    let walker = ignore::WalkBuilder::new(root)
        .max_depth(Some(depth))
        .hidden(!show_hidden)
        .parents(respect_ignore)
        .ignore(respect_ignore)
        .git_ignore(respect_ignore)
        .git_exclude(respect_ignore)
        .git_global(respect_ignore)
        .require_git(false)
        .follow_links(false)
        .filter_entry(move |entry| {
            if include_ignored || entry.depth() == 0 {
                return true;
            }
            if !entry.file_type().is_some_and(|t| t.is_dir()) {
                return true;
            }
            entry
                .file_name()
                .to_str()
                .is_none_or(|name| !DEFAULT_SKIP_DIRS.contains(&name))
        })
        .build();

    let mut listing = Listing {
        children: BTreeMap::new(),
        ignored_top: Vec::new(),
        collect_capped: false,
        timed_out: false,
    };
    let mut collected = 0usize;
    let mut visible_top: HashSet<String> = HashSet::new();
    for entry in walker {
        if std::time::Instant::now() >= deadline {
            listing.timed_out = true;
            break;
        }
        let Ok(entry) = entry else {
            continue;
        };
        if entry.depth() == 0 {
            continue;
        }
        let Some(parent) = entry.path().parent().map(Path::to_path_buf) else {
            continue;
        };
        let name = entry.file_name().to_string_lossy().into_owned();
        let symlink = entry.path_is_symlink();
        let (is_dir, size) = if symlink {
            match std::fs::canonicalize(entry.path()) {
                Ok(target) if security.is_resolved_path_allowed(&target) => {
                    let meta = std::fs::metadata(&target).ok();
                    let is_dir = meta.as_ref().is_some_and(std::fs::Metadata::is_dir);
                    let size = meta.filter(|m| m.is_file()).map_or(0, |m| m.len());
                    (is_dir, size)
                }
                _ => continue,
            }
        } else {
            let is_dir = entry.file_type().is_some_and(|t| t.is_dir());
            let size = if is_dir {
                0
            } else {
                entry.metadata().map(|m| m.len()).unwrap_or(0)
            };
            (is_dir, size)
        };
        if entry.depth() == 1 {
            visible_top.insert(name.clone());
        }
        listing.children.entry(parent).or_default().push(Child {
            name,
            path: entry.path().to_path_buf(),
            is_dir,
            size,
            symlink,
        });
        collected += 1;
        if collected >= MAX_COLLECT {
            listing.collect_capped = true;
            break;
        }
    }
    for children in listing.children.values_mut() {
        sort_children(children);
    }

    if !include_ignored {
        if let Ok(read_dir) = std::fs::read_dir(root) {
            let mut ignored: Vec<String> = read_dir
                .flatten()
                .filter_map(|entry| {
                    let name = entry.file_name().to_string_lossy().into_owned();
                    if visible_top.contains(&name) || (!show_hidden && name.starts_with('.')) {
                        return None;
                    }
                    let is_dir = entry.file_type().is_ok_and(|t| t.is_dir());
                    Some(if is_dir { format!("{name}/") } else { name })
                })
                .collect();
            ignored.sort_by_key(|name| name.to_lowercase());
            listing.ignored_top = ignored;
        }
    }
    listing
}

fn format_size(bytes: u64) -> String {
    if bytes < 1024 {
        format!("{bytes} B")
    } else if bytes < 1024 * 1024 {
        format!("{:.1} KB", bytes as f64 / 1024.0)
    } else if bytes < 1024 * 1024 * 1024 {
        format!("{:.1} MB", bytes as f64 / (1024.0 * 1024.0))
    } else {
        format!("{:.2} GB", bytes as f64 / (1024.0 * 1024.0 * 1024.0))
    }
}

struct RenderState {
    output: String,
    entries: usize,
    dirs: usize,
    files: usize,
    capped: bool,
}

fn render_tree(
    listing: &Listing,
    dir: &Path,
    prefix: &str,
    show_size: bool,
    state: &mut RenderState,
) {
    let Some(children) = listing.children.get(dir) else {
        return;
    };
    let count = children.len();
    for (i, child) in children.iter().enumerate() {
        if state.entries >= MAX_ENTRIES {
            state.capped = true;
            return;
        }
        let is_last = i + 1 == count;
        let connector = if is_last { "\u{2514}\u{2500}\u{2500} " } else { "\u{251c}\u{2500}\u{2500} " };
        let link = if child.symlink { " (symlink)" } else { "" };
        state.entries += 1;
        if child.is_dir {
            state.dirs += 1;
            let _ = writeln!(state.output, "{prefix}{connector}{}/{link}", child.name);
            if !child.symlink {
                let child_prefix = if is_last {
                    format!("{prefix}    ")
                } else {
                    format!("{prefix}\u{2502}   ")
                };
                render_tree(listing, &child.path, &child_prefix, show_size, state);
            }
        } else {
            state.files += 1;
            if show_size {
                let _ = writeln!(
                    state.output,
                    "{prefix}{connector}{} ({}){link}",
                    child.name,
                    format_size(child.size)
                );
            } else {
                let _ = writeln!(state.output, "{prefix}{connector}{}{link}", child.name);
            }
        }
    }
}

fn display_dir(path: &Path, workspace_canon: &Path) -> String {
    match crate::util::path_relative_to(path, workspace_canon) {
        Some(rel) if rel.as_os_str().is_empty() => ".".to_string(),
        Some(rel) => rel.to_string_lossy().replace('\\', "/"),
        None => crate::util::strip_verbatim_prefix(path.to_path_buf())
            .to_string_lossy()
            .replace('\\', "/"),
    }
}

#[async_trait]
impl Tool for DirListTool {
    fn name(&self) -> &str {
        "dir_list"
    }

    fn description(&self) -> &str {
        "List a directory as a tree: directories first (with a trailing '/'), then files with \
         their sizes, each group sorted by name. depth controls recursion (default 1, max 5). \
         Respects .gitignore/.ignore and skips .git, node_modules and target by default; the \
         footer names the hidden top-level entries, and include_ignored=true lists everything. \
         Hidden dot-files are omitted unless show_hidden=true. Output is capped at 500 entries \
         with a note; list a subdirectory or lower depth for large trees."
    }

    fn effect(&self) -> crate::tools::ToolEffect {
        crate::tools::ToolEffect::ReadOnly
    }

    fn parameters_schema(&self) -> serde_json::Value {
        json!({
            "type": "object",
            "properties": {
                "path": {
                    "type": "string",
                    "description": "Directory to list, relative to the workspace root or absolute inside it. Defaults to the workspace root."
                },
                "depth": {
                    "type": "integer",
                    "description": "Maximum recursion depth (default 1, max 5). 1 = immediate children only."
                },
                "show_hidden": {
                    "type": "boolean",
                    "description": "Include hidden dot-files and dot-directories (default false)"
                },
                "include_ignored": {
                    "type": "boolean",
                    "description": "Also list .gitignored entries and the .git/node_modules/target directories (default false)"
                },
                "show_size": {
                    "type": "boolean",
                    "description": "Show file sizes (default true)"
                }
            }
        })
    }

    async fn execute(&self, args: serde_json::Value) -> anyhow::Result<ToolResult> {
        let path_str = args
            .get("path")
            .and_then(|v| v.as_str())
            .map(str::trim)
            .filter(|s| !s.is_empty())
            .unwrap_or(".")
            .to_string();
        let depth = args
            .get("depth")
            .and_then(|v| {
                v.as_u64()
                    .or_else(|| v.as_str().and_then(|s| s.trim().parse::<u64>().ok()))
            })
            .map_or(1, |d| usize::try_from(d).unwrap_or(MAX_DEPTH))
            .clamp(1, MAX_DEPTH);
        let show_hidden = arg_bool(&args, "show_hidden", false);
        let include_ignored = arg_bool(&args, "include_ignored", false);
        let show_size = arg_bool(&args, "show_size", true);

        if !self.security.is_path_allowed(&path_str) {
            return Ok(failure(format!(
                "Path not allowed by security policy: {path_str}"
            )));
        }

        let full_path = self.security.resolve_tool_path(&path_str);
        let full_path = match tokio::fs::canonicalize(&full_path).await {
            Ok(p) => p,
            Err(e) if e.kind() == std::io::ErrorKind::NotFound => {
                return Ok(failure(format!(
                    "Directory not found: {path_str}. Paths are relative to the workspace root."
                )));
            }
            Err(e) => {
                return Ok(failure(format!("Cannot resolve {path_str}: {e}")));
            }
        };
        if !self.security.is_resolved_path_allowed(&full_path) {
            return Ok(failure(
                self.security.resolved_path_violation_message(&full_path),
            ));
        }
        if !full_path.is_dir() {
            return Ok(failure(format!(
                "Not a directory: {path_str}. Use file_read to read a file."
            )));
        }

        let workspace = self.security.workspace_dir();
        let workspace_canon = tokio::fs::canonicalize(&workspace)
            .await
            .unwrap_or(workspace);
        let header = display_dir(&full_path, &workspace_canon);

        let security = Arc::clone(&self.security);
        let root = full_path.clone();
        let listing = tokio::task::spawn_blocking(move || {
            collect_listing(&root, depth, show_hidden, include_ignored, &security)
        })
        .await
        .map_err(|e| anyhow::anyhow!("dir_list join error: {e}"))?;

        let mut output = String::new();
        let _ = writeln!(output, "{}/", header.trim_end_matches('/'));

        let mut state = RenderState {
            output: String::new(),
            entries: 0,
            dirs: 0,
            files: 0,
            capped: false,
        };
        let use_compact = depth == 1
            && crate::token_saver::is_enabled()
            && !matches!(
                crate::token_saver::global().level,
                crate::token_saver::CompactLevel::Conservative
            );
        if use_compact {
            let flat: Vec<crate::token_saver::DirEntry> = listing
                .children
                .get(&full_path)
                .map(|children| {
                    children
                        .iter()
                        .take(MAX_ENTRIES)
                        .map(|child| crate::token_saver::DirEntry {
                            name: child.name.clone(),
                            is_dir: child.is_dir,
                            is_hidden: false,
                            size: child.size,
                        })
                        .collect()
                })
                .unwrap_or_default();
            state.dirs = flat.iter().filter(|e| e.is_dir).count();
            state.files = flat.len() - state.dirs;
            state.capped = listing
                .children
                .get(&full_path)
                .is_some_and(|children| children.len() > MAX_ENTRIES);
            let opts = crate::token_saver::ListOpts {
                level: crate::token_saver::global().level,
                group_by_ext: true,
            };
            state.output = crate::token_saver::compact_dir_listing(&flat, &opts);
        } else {
            render_tree(&listing, &full_path, "", show_size, &mut state);
        }
        output.push_str(&state.output);
        if !output.ends_with('\n') {
            output.push('\n');
        }

        let _ = writeln!(output, "\n{} directories, {} files", state.dirs, state.files);
        if !listing.ignored_top.is_empty() {
            let shown: Vec<&str> = listing
                .ignored_top
                .iter()
                .take(MAX_IGNORED_NAMES)
                .map(String::as_str)
                .collect();
            let more = listing.ignored_top.len().saturating_sub(shown.len());
            let more_note = if more > 0 {
                format!(" and {more} more")
            } else {
                String::new()
            };
            let _ = writeln!(
                output,
                "({} ignored entries not shown: {}{more_note}; pass include_ignored=true to list them)",
                listing.ignored_top.len(),
                shown.join(", ")
            );
        }
        if state.capped || listing.collect_capped {
            let _ = writeln!(
                output,
                "(output truncated at {MAX_ENTRIES} entries; list a subdirectory or use a smaller depth)"
            );
        }
        if listing.timed_out {
            let _ = writeln!(
                output,
                "(listing stopped after {WALK_TIMEOUT_SECS}s; some entries are missing)"
            );
        }

        Ok(ToolResult {
            success: true,
            output,
            error: None,
        })
    }
}
