// SPDX-License-Identifier: MIT
// Copyright (c) 2025-2026 SenWeaver
// Licensed under the MIT License.

pub mod edit;
pub mod search;

pub(crate) const SKIP_DIRS: &[&str] = &[
    ".git",
    "node_modules",
    "target",
    "dist",
    "build",
    ".venv",
    ".tox",
    "__pycache__",
    ".idea",
    ".vscode",
    ".next",
];

pub(crate) const GLOB_WALK_TIMEOUT_SECS: u64 = 10;

const ALWAYS_SKIP_DIRS: &[&str] = &[".git", ".senwork", ".hg", ".svn"];

fn has_glob_meta(segment: &str) -> bool {
    segment.contains(['*', '?', '[', '{'])
}

pub(crate) struct WorkspaceFile {
    pub absolute: std::path::PathBuf,
    pub relative: String,
}

pub(crate) struct WorkspaceGlobWalk {
    pub files: Vec<WorkspaceFile>,
}

pub(crate) struct WorkspaceGlob {
    matcher: globset::GlobMatcher,
    include_hidden: bool,
    explicit_dirs: std::collections::HashSet<String>,
    normalized: String,
}

impl WorkspaceGlob {
    pub(crate) fn compile(root: &std::path::Path, raw: &str) -> Result<Self, String> {
        let mut pattern = raw.trim().to_string();
        if pattern.is_empty() {
            return Err("pattern is empty".to_string());
        }
        if cfg!(windows) {
            pattern = pattern.replace('\\', "/");
        }
        let root_text = crate::util::strip_verbatim_prefix(root.to_path_buf())
            .to_string_lossy()
            .replace('\\', "/");
        let root_text = root_text.trim_end_matches('/');
        let mut anchored = false;
        if !root_text.is_empty() {
            let prefix = format!("{root_text}/");
            let head = pattern.get(..prefix.len());
            let matches_root = head.is_some_and(|h| {
                if cfg!(windows) {
                    h.eq_ignore_ascii_case(&prefix)
                } else {
                    h == prefix
                }
            });
            if matches_root {
                pattern = pattern[prefix.len()..].to_string();
                anchored = true;
            } else if pattern.eq_ignore_ascii_case(root_text) {
                return Err(
                    "pattern names the workspace root itself; add a file pattern such as \
                     '**/*.rs'"
                        .to_string(),
                );
            }
        }
        let bytes = pattern.as_bytes();
        let windows_absolute = bytes.len() >= 2 && bytes[1] == b':' && bytes[0].is_ascii_alphabetic();
        if windows_absolute || pattern.starts_with("//") {
            return Err(format!(
                "pattern '{raw}' is an absolute path outside the workspace; use a pattern relative \
                 to the workspace root such as 'src/**/*.rs'"
            ));
        }
        while let Some(rest) = pattern.strip_prefix("./") {
            pattern = rest.to_string();
            anchored = true;
        }
        if let Some(rest) = pattern.strip_prefix('/') {
            pattern = rest.to_string();
            anchored = true;
        }
        if pattern.split('/').any(|segment| segment == "..") {
            return Err(format!(
                "pattern '{raw}' must not contain '..'; it is matched inside the workspace root"
            ));
        }
        if pattern.is_empty() {
            return Err("pattern is empty after removing the workspace prefix".to_string());
        }
        if pattern.ends_with('/') {
            pattern.push_str("**");
        } else if !pattern.split('/').any(has_glob_meta) && root.join(&pattern).is_dir() {
            pattern.push_str("/**");
        }
        let explicit_dirs: std::collections::HashSet<String> = pattern
            .split('/')
            .filter(|segment| !segment.is_empty() && !has_glob_meta(segment))
            .map(str::to_string)
            .collect();
        let include_hidden = pattern
            .split('/')
            .any(|segment| segment.starts_with('.') && segment != "." && segment != "..");
        let effective = if anchored || pattern.contains('/') {
            pattern.clone()
        } else {
            format!("**/{pattern}")
        };
        let glob = globset::GlobBuilder::new(&effective)
            .literal_separator(true)
            .case_insensitive(cfg!(windows))
            .backslash_escape(!cfg!(windows))
            .build()
            .map_err(|e| format!("invalid glob pattern '{raw}': {e}"))?;
        Ok(Self {
            matcher: glob.compile_matcher(),
            include_hidden,
            explicit_dirs,
            normalized: effective,
        })
    }

    pub(crate) fn normalized(&self) -> &str {
        &self.normalized
    }

    pub(crate) fn is_match(&self, relative: &str) -> bool {
        self.matcher.is_match(relative)
    }

    pub(crate) fn walk(
        &self,
        root: &std::path::Path,
        max_files: usize,
        budget: std::time::Duration,
    ) -> Result<WorkspaceGlobWalk, String> {
        let mut builder = ignore::WalkBuilder::new(root);
        builder
            .hidden(!self.include_hidden)
            .ignore(true)
            .git_ignore(true)
            .git_global(true)
            .git_exclude(true)
            .parents(true)
            .require_git(false)
            .follow_links(false);
        let explicit = self.explicit_dirs.clone();
        builder.filter_entry(move |entry| {
            if entry.depth() == 0 || !entry.file_type().is_some_and(|t| t.is_dir()) {
                return true;
            }
            let name = entry.file_name().to_string_lossy();
            if ALWAYS_SKIP_DIRS
                .iter()
                .any(|skip| name.eq_ignore_ascii_case(skip))
            {
                return false;
            }
            !(SKIP_DIRS.contains(&name.as_ref()) && !explicit.contains(name.as_ref()))
        });
        let deadline = std::time::Instant::now() + budget;
        let mut files: Vec<WorkspaceFile> = Vec::new();
        for result in builder.build() {
            if std::time::Instant::now() >= deadline {
                return Err(format!(
                    "scanning the workspace for '{}' took longer than {}s; narrow the pattern \
                     (for example add a directory prefix like 'src/')",
                    self.normalized,
                    budget.as_secs()
                ));
            }
            let Ok(entry) = result else {
                continue;
            };
            if !entry.file_type().is_some_and(|t| t.is_file()) {
                continue;
            }
            let Ok(rel) = entry.path().strip_prefix(root) else {
                continue;
            };
            let relative = rel.to_string_lossy().replace('\\', "/");
            if !self.is_match(&relative) {
                continue;
            }
            files.push(WorkspaceFile {
                absolute: entry.path().to_path_buf(),
                relative,
            });
            if files.len() > max_files {
                return Err(format!(
                    "pattern '{}' matches more than {max_files} files; narrow it",
                    self.normalized
                ));
            }
        }
        files.sort_by(|a, b| a.relative.cmp(&b.relative));
        Ok(WorkspaceGlobWalk { files })
    }
}
