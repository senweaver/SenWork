// SPDX-License-Identifier: MIT
// Copyright (c) 2025-2026 SenWeaver
// Licensed under the MIT License.

use super::tools::display_path;
use crate::tools::traits::ToolResult;
use anyhow::{Context as _, Result};
use regex::Regex;
use serde_json::Value;
use sha2::Digest as _;
use std::collections::BTreeMap;
use std::path::{Path, PathBuf};
use std::sync::{LazyLock, Mutex, PoisonError};

static REF_ID_BY_PREFIX_RE: LazyLock<Regex> =
    LazyLock::new(|| Regex::new(r"\[([GL])(\d+)\]").expect("ref id regex compile"));

static ENTRY_HEADING_RE: LazyLock<Regex> = LazyLock::new(|| {
    Regex::new(r"^##\s+(\[[GL]\d+\])\s*(?:-\s*)?(.*)$").expect("reference heading regex compile")
});

static REGISTRY_GUARD: Mutex<()> = Mutex::new(());

const SOURCES_FILE_NAME: &str = "sources.md";
const NOTES_FILE_NAME: &str = "research_notes.md";

const FIELD_TYPE: &str = "Type";
const FIELD_REPOSITORY: &str = "Host / Owner / Repo";
const FIELD_DIRECTORY: &str = "Workspace path";
const FIELD_GIT_REF: &str = "Ref requested";
const FIELD_SUBPATH: &str = "Focused subpath";
const FIELD_TAGS: &str = "Tags";
const FIELD_NOTE: &str = "Note";
const FIELD_CAPTURED: &str = "Captured";

const DOC_EXCERPT_CHARS: usize = 6_000;
const SKELETON_EXCERPT_CHARS: usize = 2_000;
const MANIFEST_EXCERPT_CHARS: usize = 1_500;
const LICENSE_PROBE_CHARS: usize = 2_048;
const LANGUAGE_SAMPLE_FILES: usize = 1_200;
const SKELETON_CANDIDATE_FILES: usize = 240;
const SCAN_DIRECTORY_LIMIT: usize = 4_000;
const LINE_COUNT_BYTE_LIMIT: u64 = 4 * 1024 * 1024;
const SKELETON_FILE_BYTES: std::ops::RangeInclusive<u64> = 256..=250_000;
const MAX_REPORTED_PROBLEMS: usize = 8;
const MAX_SLUG_CHARS: usize = 96;

const URL_FORMS: &str = "an `https://`, `http://`, `ssh://` or `git://` URL, the scp-like form `git@host:owner/repo`, or `host/owner/repo` (cloned over https)";
const LOCAL_TOOL_HINT: &str =
    "register a directory inside the workspace with curator_local_reference(projects=[...]) instead";

const RESERVED_DEVICE_NAMES: &[&str] = &[
    "con", "prn", "aux", "nul", "com1", "com2", "com3", "com4", "com5", "com6", "com7", "com8",
    "com9", "lpt1", "lpt2", "lpt3", "lpt4", "lpt5", "lpt6", "lpt7", "lpt8", "lpt9",
];

const README_FILES: &[&str] = &[
    "README.md",
    "README.rst",
    "README.txt",
    "README",
    "Readme.md",
    "readme.md",
];

const LICENSE_FILES: &[&str] = &["LICENSE", "LICENSE.md", "LICENSE.txt", "COPYING"];

const ARCHITECTURE_FILES: &[&str] = &[
    "ARCHITECTURE.md",
    "DESIGN.md",
    "docs/architecture.md",
    "docs/ARCHITECTURE.md",
    "docs/design.md",
    "docs/DESIGN.md",
    "docs/overview.md",
];

const SUPPORTING_DOC_FILES: &[&str] = &[
    "AGENTS.md",
    "CONTRIBUTING.md",
    "ROADMAP.md",
    "CHANGELOG.md",
];

const MANIFEST_FILES: &[&str] = &[
    "package.json",
    "Cargo.toml",
    "pyproject.toml",
    "requirements.txt",
    "setup.py",
    "setup.cfg",
    "go.mod",
    "pom.xml",
    "build.gradle",
    "build.gradle.kts",
    "settings.gradle",
    "Gemfile",
    "composer.json",
    "mix.exs",
    "stack.yaml",
    "cabal.project",
    "Package.swift",
    "Podfile",
    "pubspec.yaml",
    "deno.json",
    "tsconfig.json",
    "Dockerfile",
    "docker-compose.yml",
    "docker-compose.yaml",
    "Makefile",
    ".tool-versions",
];

const PRIMARY_SOURCE_DIRS: &[&str] = &[
    "src", "lib", "pkg", "internal", "app", "apps", "core", "cmd", "service",
    "services", "server", "frontend", "backend", "web", "api", "modules", "packages",
];

const CODE_EXTENSIONS: &[&str] = &[
    "rs", "ts", "tsx", "js", "jsx", "go", "py", "java", "kt", "kts", "scala",
    "swift", "rb", "php", "cs", "cpp", "cc", "cxx", "c", "h", "hpp", "m", "mm",
    "dart", "lua", "ex", "exs", "erl", "hs", "ml", "clj", "fs", "vue", "svelte",
];

#[derive(Debug, Clone)]
pub struct DocExcerpt {
    pub path: String,
    pub text: String,
    pub truncated: bool,
}

#[derive(Debug, Clone, Default)]
pub struct RepoMetadata {
    pub readme: Option<DocExcerpt>,
    pub architecture: Option<DocExcerpt>,
    pub license_name: Option<String>,
    pub license_path: Option<String>,
    pub supporting_docs: Vec<String>,
    pub build_manifests: Vec<DocExcerpt>,
    pub doc_dirs: Vec<String>,
    pub primary_languages: Vec<String>,
}

impl RepoMetadata {
    pub fn license_summary(&self) -> Option<String> {
        let name = self.license_name.as_deref()?;
        Some(match self.license_path.as_deref() {
            Some(path) => format!("{name} ({path})"),
            None => name.to_string(),
        })
    }
}

#[derive(Debug, Clone)]
pub struct CodeFile {
    pub relative_path: String,
    pub byte_len: u64,
    pub line_count: usize,
    pub head_excerpt: String,
    pub truncated: bool,
}

#[derive(Debug, Clone, Copy, PartialEq, Eq)]
pub enum RefKind {
    Git,
    Local,
}

impl RefKind {
    pub fn prefix_char(self) -> char {
        match self {
            RefKind::Git => 'G',
            RefKind::Local => 'L',
        }
    }

    fn type_label(self) -> &'static str {
        match self {
            RefKind::Git => "git reference repository",
            RefKind::Local => "local reference project",
        }
    }

    fn location_label(self) -> &'static str {
        match self {
            RefKind::Git => FIELD_REPOSITORY,
            RefKind::Local => FIELD_DIRECTORY,
        }
    }
}

#[derive(Debug, Clone)]
pub struct ReferenceKey {
    kind: RefKind,
    location: String,
    git_ref: Option<String>,
    subpath: Option<String>,
}

impl ReferenceKey {
    pub fn git(repository: &str, git_ref: Option<&str>, subpath: Option<&str>) -> Self {
        Self {
            kind: RefKind::Git,
            location: repository.to_string(),
            git_ref: git_ref.map(str::to_string),
            subpath: subpath.map(str::to_string),
        }
    }

    pub fn local(directory: &str, subpath: Option<&str>) -> Self {
        Self {
            kind: RefKind::Local,
            location: directory.to_string(),
            git_ref: None,
            subpath: subpath.map(str::to_string),
        }
    }

    pub fn same_target(&self, other: &ReferenceKey) -> bool {
        self.kind == other.kind
            && self.same_location(&other.location)
            && same_ref(self.git_ref.as_deref(), other.git_ref.as_deref())
            && same_relative_path(self.subpath.as_deref(), other.subpath.as_deref())
    }

    fn same_location(&self, location: &str) -> bool {
        match self.kind {
            RefKind::Git => repository_key(location) == repository_key(&self.location),
            RefKind::Local => relative_path_key(location) == relative_path_key(&self.location),
        }
    }

    fn matches_entry(&self, entry: &RegisteredReference) -> bool {
        entry.id.chars().nth(1) == Some(self.kind.prefix_char())
            && entry
                .field(self.kind.location_label())
                .is_some_and(|location| self.same_location(location))
            && same_ref(entry.field(FIELD_GIT_REF), self.git_ref.as_deref())
            && same_relative_path(entry.field(FIELD_SUBPATH), self.subpath.as_deref())
    }

    fn fields(&self) -> Vec<(&'static str, String)> {
        let mut fields = vec![(self.kind.location_label(), self.location.clone())];
        if let Some(git_ref) = self.git_ref.as_ref() {
            fields.push((FIELD_GIT_REF, git_ref.clone()));
        }
        if let Some(subpath) = self.subpath.as_ref() {
            fields.push((FIELD_SUBPATH, subpath.clone()));
        }
        fields
    }
}

fn repository_key(value: &str) -> String {
    let lowered = value.trim().trim_end_matches('/').to_lowercase();
    match lowered.strip_suffix(".git") {
        Some(stripped) => stripped.to_string(),
        None => lowered,
    }
}

fn relative_path_key(value: &str) -> String {
    let unified = value.trim().replace('\\', "/");
    let joined = unified
        .split('/')
        .filter(|part| !part.is_empty() && *part != ".")
        .collect::<Vec<_>>()
        .join("/");
    if cfg!(windows) {
        joined.to_lowercase()
    } else {
        joined
    }
}

fn same_relative_path(left: Option<&str>, right: Option<&str>) -> bool {
    relative_path_key(left.unwrap_or_default()) == relative_path_key(right.unwrap_or_default())
}

fn same_ref(left: Option<&str>, right: Option<&str>) -> bool {
    let left = left.map(str::trim).filter(|value| !value.is_empty());
    let right = right.map(str::trim).filter(|value| !value.is_empty());
    match (left, right) {
        (None, None) => true,
        (Some(left), Some(right)) => {
            left == right || (is_commit_like(left) && left.eq_ignore_ascii_case(right))
        }
        _ => false,
    }
}

pub fn is_commit_like(value: &str) -> bool {
    matches!(value.len(), 7..=40) && value.bytes().all(|byte| byte.is_ascii_hexdigit())
}

#[derive(Debug, Clone)]
pub struct ParsedGitUrl {
    pub clone_url: String,
    pub display_url: String,
    host: String,
    segments: Vec<String>,
    credentials: Option<String>,
}

impl ParsedGitUrl {
    pub fn pretty(&self) -> String {
        format!("{}/{}", self.host, self.segments.join("/"))
    }

    pub fn identity(&self) -> String {
        self.pretty().to_lowercase()
    }

    pub fn slug(&self) -> String {
        let (owner, repo) = match self.segments.split_first() {
            Some((owner, rest)) if !rest.is_empty() => (Some(owner.as_str()), rest.join("/")),
            _ => (None, self.segments.join("/")),
        };
        let mut lossy = false;
        let mut parts = vec![slug_part(&self.host, &mut lossy)];
        if let Some(owner) = owner {
            parts.push(slug_part(owner, &mut lossy));
        }
        parts.push(slug_part(&repo, &mut lossy));
        let mut slug = parts.join("__");
        let stem = slug.split('.').next().unwrap_or_default();
        if RESERVED_DEVICE_NAMES.contains(&stem) {
            lossy = true;
            slug.insert_str(0, "git-");
        }
        if slug.len() > MAX_SLUG_CHARS {
            lossy = true;
            slug.truncate(MAX_SLUG_CHARS);
        }
        if lossy {
            let digest = sha2::Sha256::digest(self.identity().as_bytes());
            let kept = slug.trim_end_matches(['-', '.', '_']).len();
            slug.truncate(kept);
            slug.push('-');
            slug.push_str(&hex::encode(&digest[..4]));
        }
        slug
    }

    pub fn has_credentials(&self) -> bool {
        self.credentials.is_some()
    }

    pub fn redact(&self, text: &str) -> String {
        match self.credentials.as_deref() {
            Some(secret) => text.replace(secret, ""),
            None => text.to_string(),
        }
    }
}

fn slug_part(value: &str, lossy: &mut bool) -> String {
    let mut out = String::with_capacity(value.len());
    for ch in value.chars().flat_map(char::to_lowercase) {
        if ch.is_ascii_alphanumeric() || matches!(ch, '.' | '_' | '-') {
            out.push(ch);
        } else {
            *lossy = true;
            if !out.ends_with('-') {
                out.push('-');
            }
        }
    }
    let trimmed = out.trim_matches(['-', '.']);
    if trimmed.len() != out.len() {
        *lossy = true;
    }
    if trimmed.is_empty() {
        *lossy = true;
        return "repo".to_string();
    }
    trimmed.to_string()
}

pub fn without_url_credentials(input: &str) -> String {
    let Some((scheme, rest)) = input.split_once("://") else {
        return input.to_string();
    };
    if !matches!(scheme.to_ascii_lowercase().as_str(), "http" | "https") {
        return input.to_string();
    }
    let authority_end = rest.find('/').unwrap_or(rest.len());
    match rest[..authority_end].rfind('@') {
        Some(at) => format!("{scheme}://{}", &rest[at + 1..]),
        None => input.to_string(),
    }
}

pub fn parse_git_url(raw: &str) -> Result<ParsedGitUrl, String> {
    let input = raw.trim();
    if input.is_empty() {
        return Err(format!("the repository address is empty; pass {URL_FORMS}"));
    }
    if input.starts_with('-') {
        return Err(format!(
            "a repository address cannot start with `-`; pass {URL_FORMS}"
        ));
    }
    if input.chars().any(|ch| ch.is_whitespace() || ch.is_control()) {
        return Err(format!(
            "a repository address cannot contain whitespace or control characters; pass {URL_FORMS}"
        ));
    }
    if let Some((scheme, rest)) = input.split_once("://") {
        let lowered = scheme.to_ascii_lowercase();
        return match lowered.as_str() {
            "https" | "http" | "ssh" | "git" => parse_scheme_url(&lowered, rest),
            "file" => Err(format!(
                "`file://` addresses are not accepted; {LOCAL_TOOL_HINT}"
            )),
            _ => Err(format!(
                "the `{scheme}://` scheme is not accepted; pass {URL_FORMS}"
            )),
        };
    }
    if is_remote_helper_address(input) {
        return Err(format!(
            "remote helper addresses (`<helper>::<address>`) are not accepted; pass {URL_FORMS}"
        ));
    }
    if looks_like_local_path(input) {
        return Err(format!("local paths are not accepted; {LOCAL_TOOL_HINT}"));
    }
    if let Some((user, remainder)) = input.split_once('@') {
        return parse_scp_like(input, user, remainder);
    }
    parse_host_path(input)
}

fn is_remote_helper_address(input: &str) -> bool {
    input.split_once("::").is_some_and(|(helper, _)| {
        let mut chars = helper.chars();
        chars.next().is_some_and(|first| first.is_ascii_alphabetic())
            && chars.all(|ch| ch.is_ascii_alphanumeric() || matches!(ch, '+' | '-' | '.'))
    })
}

fn looks_like_local_path(input: &str) -> bool {
    let bytes = input.as_bytes();
    let drive = bytes.len() >= 2
        && bytes[0].is_ascii_alphabetic()
        && bytes[1] == b':'
        && bytes.get(2).is_none_or(|next| matches!(*next, b'/' | b'\\'));
    drive || input.contains('\\') || input.starts_with(['/', '.', '~'])
}

fn is_plain_user(user: &str) -> bool {
    user.chars().next().is_some_and(|first| first.is_ascii_alphanumeric())
        && user
            .chars()
            .all(|ch| ch.is_ascii_alphanumeric() || matches!(ch, '.' | '_' | '-'))
}

fn parse_scp_like(input: &str, user: &str, remainder: &str) -> Result<ParsedGitUrl, String> {
    if !is_plain_user(user) {
        return Err(format!(
            "`{input}` is not a supported repository address (`@` is only valid in the scp-like form `git@host:owner/repo`); pass {URL_FORMS}"
        ));
    }
    let missing_colon = || {
        format!(
            "`{input}` needs a `:` between the host and the repository path, as in `git@host:owner/repo`"
        )
    };
    let (host_text, path) = if let Some(bracketed) = remainder.strip_prefix('[') {
        let (inner, after) = bracketed
            .split_once(']')
            .ok_or_else(|| format!("`{input}` has an unterminated `[` in the host name"))?;
        let path = after.strip_prefix(':').ok_or_else(missing_colon)?;
        (format!("[{inner}]"), path)
    } else {
        let (host, path) = remainder.split_once(':').ok_or_else(missing_colon)?;
        (host.to_string(), path)
    };
    let host = validate_host(&host_text)?;
    let segments = repository_segments(path)?;
    Ok(ParsedGitUrl {
        clone_url: input.to_string(),
        display_url: input.to_string(),
        host,
        segments,
        credentials: None,
    })
}

fn parse_host_path(input: &str) -> Result<ParsedGitUrl, String> {
    let unsupported =
        format!("`{input}` is not a supported repository address; pass {URL_FORMS}");
    if input.contains(':') {
        return Err(unsupported);
    }
    let Some((host_text, path)) = input.split_once('/') else {
        return Err(unsupported);
    };
    if !(host_text.contains('.') || host_text.eq_ignore_ascii_case("localhost")) {
        return Err(unsupported);
    }
    let host = validate_host(host_text)?;
    let segments = repository_segments(path)?;
    let url = format!("https://{input}");
    Ok(ParsedGitUrl {
        clone_url: url.clone(),
        display_url: url,
        host,
        segments,
        credentials: None,
    })
}

fn parse_scheme_url(scheme: &str, rest: &str) -> Result<ParsedGitUrl, String> {
    let (authority, path) = rest.split_once('/').unwrap_or((rest, ""));
    let (userinfo, host_port) = match authority.rsplit_once('@') {
        Some((userinfo, host_port)) => (Some(userinfo), host_port),
        None => (None, authority),
    };
    let (host_text, port_text) = split_host_port(host_port)?;
    let host_name = validate_host(host_text)?;
    let host = match validate_port(port_text, scheme)? {
        Some(port) => format!("{host_name}:{port}"),
        None => host_name,
    };
    let segments = repository_segments(path)?;
    let credentials = match (scheme, userinfo) {
        (_, None) => None,
        ("git", Some(_)) => {
            return Err(
                "`git://` addresses do not take a user name; remove the part before `@`"
                    .to_string(),
            );
        }
        ("ssh", Some(user)) => {
            if !is_plain_user(user) {
                return Err(
                    "the user name of an `ssh://` address may only contain letters, digits, `.`, `_` and `-`"
                        .to_string(),
                );
            }
            None
        }
        (_, Some(userinfo)) => {
            if userinfo.is_empty() || userinfo.starts_with('-') {
                return Err(
                    "the credentials before `@` are empty or start with `-`; remove them or pass `user:token@host`"
                        .to_string(),
                );
            }
            Some(format!("{userinfo}@"))
        }
    };
    let clone_url = format!("{scheme}://{authority}/{path}");
    let display_url = if credentials.is_some() {
        format!("{scheme}://{host_port}/{path}")
    } else {
        clone_url.clone()
    };
    Ok(ParsedGitUrl {
        clone_url,
        display_url,
        host,
        segments,
        credentials,
    })
}

fn split_host_port(host_port: &str) -> Result<(&str, Option<&str>), String> {
    if host_port.starts_with('[') {
        let end = host_port
            .find(']')
            .ok_or_else(|| format!("`{host_port}` has an unterminated `[` in the host name"))?;
        let (host, after) = host_port.split_at(end + 1);
        return match after.strip_prefix(':') {
            Some(port) => Ok((host, Some(port))),
            None if after.is_empty() => Ok((host, None)),
            None => Err(format!("`{host_port}` is not a valid host name")),
        };
    }
    Ok(match host_port.split_once(':') {
        Some((host, port)) => (host, Some(port)),
        None => (host_port, None),
    })
}

fn validate_host(host: &str) -> Result<String, String> {
    let valid = match host.strip_prefix('[').and_then(|rest| rest.strip_suffix(']')) {
        Some(inner) => {
            !inner.is_empty()
                && inner
                    .chars()
                    .all(|ch| ch.is_ascii_hexdigit() || matches!(ch, ':' | '.'))
        }
        None => {
            !host.is_empty()
                && host.len() <= 253
                && !host.starts_with(['-', '.'])
                && !host.ends_with('.')
                && host
                    .chars()
                    .all(|ch| ch.is_ascii_alphanumeric() || matches!(ch, '-' | '.' | '_'))
        }
    };
    if valid {
        Ok(host.to_ascii_lowercase())
    } else {
        Err(format!("`{host}` is not a valid host name"))
    }
}

fn validate_port(port: Option<&str>, scheme: &str) -> Result<Option<String>, String> {
    let Some(port) = port.filter(|text| !text.is_empty()) else {
        return Ok(None);
    };
    let number: u16 = port.parse().map_err(|_| {
        format!(
            "`{port}` is not a valid port number (in a `{scheme}://` address the text after `:` is the port and the repository path starts after the next `/`)"
        )
    })?;
    let default_port = match scheme {
        "https" => 443,
        "http" => 80,
        "ssh" => 22,
        _ => 9418,
    };
    Ok((number != default_port).then(|| number.to_string()))
}

fn repository_segments(path: &str) -> Result<Vec<String>, String> {
    if path.contains(['?', '#']) {
        return Err(
            "remove the query string or fragment (the part from `?` or `#` on) and pass the plain clone address"
                .to_string(),
        );
    }
    let mut segments: Vec<String> = Vec::new();
    for part in path.split('/') {
        match part {
            "" => {}
            "." | ".." => {
                return Err(
                    "the repository path cannot contain `.` or `..` segments".to_string()
                );
            }
            other => segments.push(other.to_string()),
        }
    }
    if let Some(last) = segments.last_mut() {
        let cut = last.len().saturating_sub(4);
        if cut > 0 && last.is_char_boundary(cut) && last[cut..].eq_ignore_ascii_case(".git") {
            last.truncate(cut);
        }
    }
    let Some(first) = segments.first() else {
        return Err("the address has no repository path; pass `host/owner/repo`".to_string());
    };
    if first.starts_with('-') {
        return Err("the repository path cannot start with `-`".to_string());
    }
    let page_marker = (2..segments.len().saturating_sub(1))
        .find(|index| matches!(segments[*index].as_str(), "tree" | "blob" | "commit" | "-"));
    if let Some(index) = page_marker {
        return Err(format!(
            "this is the address of a page inside a repository, not a clone address; pass the address that ends with `{}` and put the branch, tag or commit into `ref` and the directory into `subpath`",
            segments[..index].join("/")
        ));
    }
    Ok(segments)
}

pub fn git_refs_dir(root: &Path) -> PathBuf {
    root.join("refs").join("git")
}

pub fn sources_path(root: &Path) -> PathBuf {
    root.join(SOURCES_FILE_NAME)
}

pub fn notes_path(root: &Path) -> PathBuf {
    root.join(NOTES_FILE_NAME)
}

pub fn iso_now() -> String {
    chrono::Utc::now().format("%Y-%m-%dT%H:%M:%SZ").to_string()
}

pub fn single_line(text: &str) -> String {
    text.split_whitespace().collect::<Vec<_>>().join(" ")
}

pub fn relative_display(target: &Path, base: &Path) -> String {
    match crate::util::path_relative_to(target, base) {
        Some(relative) if relative.as_os_str().is_empty() => ".".to_string(),
        Some(relative) => relative.to_string_lossy().replace('\\', "/"),
        None => display_path(target),
    }
}

pub fn normalize_subpath(raw: &str) -> Result<Option<String>, String> {
    let unified = raw.trim().replace('\\', "/");
    let bytes = unified.as_bytes();
    let drive_prefixed =
        bytes.len() >= 2 && bytes[0].is_ascii_alphabetic() && bytes[1] == b':';
    if unified.starts_with('/') || drive_prefixed {
        return Err(format!(
            "subpath `{raw}` is an absolute path; pass a path relative to the reference root, for example `src/core`"
        ));
    }
    let mut parts: Vec<&str> = Vec::new();
    for part in unified.split('/') {
        match part {
            "" | "." => {}
            ".." => {
                return Err(format!(
                    "subpath `{raw}` contains `..`; pass a path that stays inside the reference root, for example `src/core`"
                ));
            }
            other if other.contains(':') || other.chars().any(char::is_control) => {
                return Err(format!(
                    "subpath `{raw}` contains characters that are not valid in a directory name"
                ));
            }
            other => parts.push(other),
        }
    }
    Ok((!parts.is_empty()).then(|| parts.join("/")))
}

pub fn resolve_scan_root(repo_root: &Path, subpath: Option<&str>) -> Result<PathBuf, String> {
    let normalized = match subpath {
        Some(raw) => normalize_subpath(raw)?,
        None => None,
    };
    let Some(relative) = normalized else {
        return Ok(repo_root.to_path_buf());
    };
    let mut scan_root = repo_root.to_path_buf();
    for part in relative.split('/') {
        scan_root.push(part);
    }
    let metadata = std::fs::metadata(&scan_root).map_err(|_| {
        format!(
            "subpath `{relative}` does not exist under `{}`",
            display_path(repo_root)
        )
    })?;
    if !metadata.is_dir() {
        return Err(format!(
            "subpath `{relative}` is a file; pass the directory that contains it"
        ));
    }
    let canonical_root = std::fs::canonicalize(repo_root)
        .map(crate::util::strip_verbatim_prefix)
        .map_err(|e| format!("`{}` cannot be resolved: {e}", display_path(repo_root)))?;
    let canonical_scan = std::fs::canonicalize(&scan_root)
        .map(crate::util::strip_verbatim_prefix)
        .map_err(|e| format!("subpath `{relative}` cannot be resolved: {e}"))?;
    if !crate::util::path_is_within(&canonical_scan, &canonical_root) {
        return Err(format!(
            "subpath `{relative}` leads outside `{}` (it resolves to `{}`); pass a directory that stays inside it",
            display_path(repo_root),
            display_path(&canonical_scan)
        ));
    }
    Ok(scan_root)
}

pub fn read_head_utf8(path: &Path, max_chars: usize) -> Option<(String, bool)> {
    use std::io::Read;
    let file = std::fs::File::open(path).ok()?;
    let total_bytes = file.metadata().ok()?.len();
    let byte_cap = max_chars.saturating_mul(4);
    let mut head = Vec::with_capacity(byte_cap.min(16 * 1024));
    file.take(byte_cap as u64).read_to_end(&mut head).ok()?;
    if head.contains(&0) {
        return None;
    }
    let body = head
        .strip_prefix(b"\xEF\xBB\xBF".as_slice())
        .unwrap_or(head.as_slice());
    let decoded = String::from_utf8_lossy(body);
    let mut chars = decoded.chars();
    let text: String = chars.by_ref().take(max_chars).collect();
    let truncated = chars.next().is_some() || total_bytes > head.len() as u64;
    Some((text.replace("\r\n", "\n"), truncated))
}

fn count_lines(path: &Path) -> usize {
    use std::io::Read;
    let Ok(file) = std::fs::File::open(path) else {
        return 0;
    };
    let mut reader = file.take(LINE_COUNT_BYTE_LIMIT);
    let mut buffer = vec![0u8; 16 * 1024];
    let mut lines = 0usize;
    let mut last_byte = None;
    loop {
        match reader.read(&mut buffer) {
            Ok(0) => break,
            Ok(read) => {
                lines += buffer[..read].iter().filter(|byte| **byte == b'\n').count();
                last_byte = Some(buffer[read - 1]);
            }
            Err(e) if e.kind() == std::io::ErrorKind::Interrupted => {}
            Err(_) => break,
        }
    }
    if last_byte.is_some_and(|byte| byte != b'\n') {
        lines += 1;
    }
    lines
}

fn is_readable_file(path: &Path, repo_root: &Path) -> bool {
    let Ok(metadata) = std::fs::symlink_metadata(path) else {
        return false;
    };
    let file_type = metadata.file_type();
    if file_type.is_file() {
        return true;
    }
    if !file_type.is_symlink() {
        return false;
    }
    match (std::fs::canonicalize(path), std::fs::canonicalize(repo_root)) {
        (Ok(target), Ok(root)) => target.is_file() && crate::util::path_is_within(&target, &root),
        _ => false,
    }
}

fn rel_within(root: &Path, path: &Path) -> String {
    match path.strip_prefix(root) {
        Ok(relative) => relative.to_string_lossy().replace('\\', "/"),
        Err(_) => display_path(path),
    }
}

fn first_excerpt(
    bases: &[&Path],
    names: &[&str],
    repo_root: &Path,
    max_chars: usize,
) -> Option<DocExcerpt> {
    for base in bases {
        for name in names {
            let path = base.join(name);
            if !is_readable_file(&path, repo_root) {
                continue;
            }
            let Some((text, truncated)) = read_head_utf8(&path, max_chars) else {
                continue;
            };
            if text.trim().is_empty() {
                continue;
            }
            return Some(DocExcerpt {
                path: rel_within(repo_root, &path),
                text,
                truncated,
            });
        }
    }
    None
}

pub fn detect_repo_metadata(repo_root: &Path, scan_root: &Path) -> RepoMetadata {
    let mut bases: Vec<&Path> = vec![scan_root];
    if scan_root != repo_root {
        bases.push(repo_root);
    }
    let mut meta = RepoMetadata {
        readme: first_excerpt(&bases, README_FILES, repo_root, DOC_EXCERPT_CHARS),
        architecture: first_excerpt(&bases, ARCHITECTURE_FILES, repo_root, DOC_EXCERPT_CHARS),
        ..RepoMetadata::default()
    };
    if let Some(license) = first_excerpt(&bases, LICENSE_FILES, repo_root, LICENSE_PROBE_CHARS) {
        meta.license_name = Some(license_name(&license.text).to_string());
        meta.license_path = Some(license.path);
    }
    for name in SUPPORTING_DOC_FILES {
        let found = bases
            .iter()
            .map(|base| base.join(name))
            .find(|path| is_readable_file(path, repo_root));
        if let Some(path) = found {
            meta.supporting_docs.push(rel_within(repo_root, &path));
        }
    }
    for name in MANIFEST_FILES {
        let path = scan_root.join(name);
        if !is_readable_file(&path, repo_root) {
            continue;
        }
        let Some((text, truncated)) = read_head_utf8(&path, MANIFEST_EXCERPT_CHARS) else {
            continue;
        };
        meta.build_manifests.push(DocExcerpt {
            path: rel_within(repo_root, &path),
            text,
            truncated,
        });
    }
    if let Ok(entries) = std::fs::read_dir(scan_root) {
        for entry in entries.flatten() {
            if !entry.file_type().is_ok_and(|file_type| file_type.is_dir()) {
                continue;
            }
            let name = entry.file_name().to_string_lossy().to_ascii_lowercase();
            if matches!(name.as_str(), "docs" | "doc" | "documentation") {
                meta.doc_dirs.push(rel_within(repo_root, &entry.path()));
            }
        }
        meta.doc_dirs.sort();
    }
    meta.primary_languages = detect_primary_languages(scan_root);
    meta
}

fn license_name(head: &str) -> &'static str {
    let text = head.to_ascii_lowercase();
    let has = |needle: &str| text.contains(needle);
    let version = |major: &str| has(&format!("version {major}")) || has(&format!("v{major}"));
    if has("apache license") && has("version 2.0") {
        "Apache-2.0"
    } else if has("mit license") || has("permission is hereby granted, free of charge") {
        "MIT"
    } else if has("bsd 3-clause") {
        "BSD-3-Clause"
    } else if has("bsd 2-clause") {
        "BSD-2-Clause"
    } else if has("mozilla public license") {
        "MPL-2.0"
    } else if has("gnu affero general public license") {
        "AGPL-3.0"
    } else if has("gnu lesser general public license") {
        if version("3") { "LGPL-3.0" } else { "LGPL-2.1" }
    } else if has("gnu library general public license") {
        "LGPL-2.0"
    } else if has("gnu general public license") && version("3") {
        "GPL-3.0"
    } else if has("gnu general public license") && version("2") {
        "GPL-2.0"
    } else if has("the unlicense") || has("unlicense.org") {
        "Unlicense"
    } else if has("creative commons") {
        "Creative Commons"
    } else {
        "Other"
    }
}

fn should_skip_entry(name: &str) -> bool {
    matches!(
        name,
        ".git"
            | ".github"
            | ".gitlab"
            | ".idea"
            | ".vscode"
            | ".senwork"
            | "node_modules"
            | "target"
            | "dist"
            | "build"
            | "out"
            | "bin"
            | "obj"
            | "vendor"
            | "third_party"
            | "third-party"
            | ".venv"
            | "venv"
            | "__pycache__"
            | ".cargo"
            | "tmp"
            | ".next"
            | ".turbo"
            | ".pnpm-store"
    )
}

fn walk_files(root: &Path, mut visit: impl FnMut(&Path) -> bool) {
    let mut pending = vec![root.to_path_buf()];
    let mut directories = 0usize;
    while let Some(dir) = pending.pop() {
        directories += 1;
        if directories > SCAN_DIRECTORY_LIMIT {
            return;
        }
        let Ok(reader) = std::fs::read_dir(&dir) else {
            continue;
        };
        let mut entries: Vec<std::fs::DirEntry> = reader.flatten().collect();
        entries.sort_by_key(std::fs::DirEntry::file_name);
        let inside_app_data = dir
            .file_name()
            .is_some_and(|name| name.eq_ignore_ascii_case(".senwork"));
        let mut subdirectories: Vec<PathBuf> = Vec::new();
        for entry in entries {
            let name = entry.file_name();
            if should_skip_entry(&name.to_string_lossy())
                || (inside_app_data && name.eq_ignore_ascii_case("curators"))
            {
                continue;
            }
            let Ok(file_type) = entry.file_type() else {
                continue;
            };
            if file_type.is_symlink() {
                continue;
            }
            if file_type.is_dir() {
                subdirectories.push(entry.path());
            } else if file_type.is_file() && !visit(&entry.path()) {
                return;
            }
        }
        subdirectories.reverse();
        pending.extend(subdirectories);
    }
}

fn code_extension(path: &Path) -> Option<String> {
    let extension = path.extension()?.to_str()?.to_ascii_lowercase();
    CODE_EXTENSIONS
        .contains(&extension.as_str())
        .then_some(extension)
}

fn detect_primary_languages(scan_root: &Path) -> Vec<String> {
    let mut counts: BTreeMap<&'static str, usize> = BTreeMap::new();
    let mut sampled = 0usize;
    walk_files(scan_root, |path| {
        sampled += 1;
        if let Some(extension) = code_extension(path) {
            *counts.entry(language_label(&extension)).or_default() += 1;
        }
        sampled < LANGUAGE_SAMPLE_FILES
    });
    let mut ranked: Vec<(&'static str, usize)> = counts.into_iter().collect();
    ranked.sort_by(|left, right| right.1.cmp(&left.1).then_with(|| left.0.cmp(right.0)));
    ranked
        .into_iter()
        .take(5)
        .map(|(language, count)| format!("{language} ({count})"))
        .collect()
}

fn language_label(extension: &str) -> &'static str {
    match extension {
        "rs" => "Rust",
        "go" => "Go",
        "py" => "Python",
        "ts" | "tsx" => "TypeScript",
        "js" | "jsx" => "JavaScript",
        "java" => "Java",
        "kt" | "kts" => "Kotlin",
        "swift" => "Swift",
        "scala" => "Scala",
        "rb" => "Ruby",
        "php" => "PHP",
        "cs" => "C#",
        "c" | "h" => "C",
        "cpp" | "cc" | "cxx" | "hpp" => "C++",
        "m" | "mm" => "Objective-C",
        "dart" => "Dart",
        "lua" => "Lua",
        "ex" | "exs" => "Elixir",
        "erl" => "Erlang",
        "hs" => "Haskell",
        "ml" => "OCaml",
        "clj" => "Clojure",
        "fs" => "F#",
        "vue" => "Vue",
        "svelte" => "Svelte",
        _ => "Other",
    }
}

fn collect_code_files(root: &Path, found: &mut Vec<PathBuf>, cap: usize) {
    if found.len() >= cap {
        return;
    }
    walk_files(root, |path| {
        if code_extension(path).is_some() {
            found.push(path.to_path_buf());
        }
        found.len() < cap
    });
}

pub fn scan_code_skeleton(repo_root: &Path, scan_root: &Path, max_files: usize) -> Vec<CodeFile> {
    let mut candidates: Vec<PathBuf> = Vec::new();
    for primary in PRIMARY_SOURCE_DIRS {
        let dir = scan_root.join(primary);
        let plain_directory = std::fs::symlink_metadata(&dir)
            .is_ok_and(|metadata| metadata.file_type().is_dir());
        if !plain_directory {
            continue;
        }
        collect_code_files(&dir, &mut candidates, SKELETON_CANDIDATE_FILES);
        if candidates.len() >= max_files.saturating_mul(4) {
            break;
        }
    }
    if candidates.is_empty() {
        collect_code_files(scan_root, &mut candidates, SKELETON_CANDIDATE_FILES);
    }

    let mut sized: Vec<(PathBuf, u64)> = candidates
        .into_iter()
        .filter_map(|path| {
            let byte_len = std::fs::symlink_metadata(&path)
                .ok()
                .filter(|metadata| metadata.file_type().is_file())?
                .len();
            SKELETON_FILE_BYTES
                .contains(&byte_len)
                .then_some((path, byte_len))
        })
        .collect();
    sized.sort_by(|left, right| right.1.cmp(&left.1).then_with(|| left.0.cmp(&right.0)));

    let mut skeleton: Vec<CodeFile> = Vec::new();
    for (path, byte_len) in sized {
        if skeleton.len() >= max_files {
            break;
        }
        let Some((head_excerpt, truncated)) = read_head_utf8(&path, SKELETON_EXCERPT_CHARS)
        else {
            continue;
        };
        skeleton.push(CodeFile {
            relative_path: rel_within(repo_root, &path),
            byte_len,
            line_count: count_lines(&path),
            head_excerpt,
            truncated,
        });
    }
    skeleton
}

#[derive(Debug, Clone)]
pub struct RegisteredReference {
    pub id: String,
    pub title: String,
    fields: Vec<(String, String)>,
    first_line: usize,
    line_count: usize,
}

impl RegisteredReference {
    pub fn field(&self, label: &str) -> Option<&str> {
        self.fields
            .iter()
            .find(|(name, _)| name == label)
            .map(|(_, value)| value.as_str())
    }
}

fn parse_field_line(line: &str) -> Option<(String, String)> {
    let (label, value) = line.strip_prefix("- ")?.split_once(':')?;
    let label = label.trim();
    (!label.is_empty()).then(|| (label.to_string(), value.trim().to_string()))
}

fn parse_registered_references(text: &str) -> Vec<RegisteredReference> {
    let mut entries: Vec<RegisteredReference> = Vec::new();
    let mut current: Option<RegisteredReference> = None;
    for (index, line) in text.lines().enumerate() {
        if let Some(caps) = ENTRY_HEADING_RE.captures(line.trim_end()) {
            entries.extend(current.take());
            current = Some(RegisteredReference {
                id: caps
                    .get(1)
                    .map(|found| found.as_str().to_string())
                    .unwrap_or_default(),
                title: caps
                    .get(2)
                    .map(|found| found.as_str().trim().to_string())
                    .unwrap_or_default(),
                fields: Vec::new(),
                first_line: index,
                line_count: 1,
            });
            continue;
        }
        let Some(entry) = current.as_mut() else {
            continue;
        };
        if let Some(field) = parse_field_line(line) {
            entry.fields.push(field);
            entry.line_count += 1;
        } else {
            entries.extend(current.take());
        }
    }
    entries.extend(current.take());
    entries
}

pub fn find_registered_reference(root: &Path, key: &ReferenceKey) -> Option<RegisteredReference> {
    let bytes = std::fs::read(sources_path(root)).ok()?;
    parse_registered_references(&String::from_utf8_lossy(&bytes))
        .into_iter()
        .find(|entry| key.matches_entry(entry))
}

fn next_ref_id(sources_text: &str, kind: RefKind) -> String {
    let prefix = kind.prefix_char();
    let highest = REF_ID_BY_PREFIX_RE
        .captures_iter(sources_text)
        .filter(|caps| {
            caps.get(1)
                .is_some_and(|found| found.as_str().starts_with(prefix))
        })
        .filter_map(|caps| {
            caps.get(2)
                .and_then(|found| found.as_str().parse::<usize>().ok())
        })
        .max()
        .unwrap_or(0);
    format!("[{prefix}{}]", highest.saturating_add(1))
}

pub struct ReferenceCapture<'a> {
    pub key: &'a ReferenceKey,
    pub default_title: &'a str,
    pub label: Option<&'a str>,
    pub fields: Vec<(&'static str, String)>,
    pub metadata: &'a RepoMetadata,
    pub skeleton: &'a [CodeFile],
    pub tags: &'a [String],
    pub note: Option<&'a str>,
}

#[derive(Debug, Clone, Copy, PartialEq, Eq)]
pub enum RegistrationStatus {
    Added,
    Refreshed,
    AlreadyRegistered,
}

#[derive(Debug)]
pub struct FileChange {
    pub path: PathBuf,
    pub before: Option<Vec<u8>>,
    pub after: Vec<u8>,
}

#[derive(Debug)]
pub struct Registration {
    pub id: String,
    pub title: String,
    pub status: RegistrationStatus,
    pub changes: Vec<FileChange>,
}

impl Registration {
    pub fn already_registered(entry: RegisteredReference) -> Self {
        Self {
            id: entry.id,
            title: entry.title,
            status: RegistrationStatus::AlreadyRegistered,
            changes: Vec::new(),
        }
    }
}

struct EntryBlock<'a> {
    id: &'a str,
    title: &'a str,
    capture: &'a ReferenceCapture<'a>,
    tags: Option<&'a str>,
    note: Option<&'a str>,
    captured_at: &'a str,
    refreshed: bool,
}

fn push_field(out: &mut String, label: &str, value: &str) {
    let value = single_line(value);
    if !value.is_empty() {
        out.push_str(&format!("- {label}: {value}\n"));
    }
}

fn push_fenced(out: &mut String, content: &str, truncated: bool) {
    let longest_run = content
        .lines()
        .map(|line| line.trim_start().chars().take_while(|ch| *ch == '`').count())
        .max()
        .unwrap_or(0);
    let fence = "`".repeat(longest_run.max(2) + 1);
    out.push_str(&fence);
    out.push_str("text\n");
    out.push_str(content);
    if !content.ends_with('\n') {
        out.push('\n');
    }
    if truncated {
        out.push_str("... [truncated; re-open the file for the rest] ...\n");
    }
    out.push_str(&fence);
    out.push_str("\n\n");
}

impl EntryBlock<'_> {
    fn field_lines(&self) -> String {
        let mut out = String::new();
        push_field(&mut out, FIELD_TYPE, self.capture.key.kind.type_label());
        for (label, value) in self.capture.key.fields() {
            push_field(&mut out, label, &value);
        }
        for (label, value) in &self.capture.fields {
            push_field(&mut out, label, value);
        }
        out
    }

    fn render_source_entry(&self) -> String {
        let mut out = format!("## {}  -  {}\n", self.id, self.title);
        out.push_str(&self.field_lines());
        if let Some(tags) = self.tags {
            push_field(&mut out, FIELD_TAGS, tags);
        }
        if let Some(note) = self.note {
            push_field(&mut out, FIELD_NOTE, note);
        }
        push_field(&mut out, FIELD_CAPTURED, self.captured_at);
        out.push('\n');
        out
    }

    fn render_notes(&self) -> String {
        let metadata = self.capture.metadata;
        let mut out = format!("### {}  -  {}\n", self.id, self.title);
        out.push_str(&self.field_lines());
        if self.refreshed {
            push_field(
                &mut out,
                FIELD_CAPTURED,
                &format!(
                    "{} (refreshed capture of the registered reference)",
                    self.captured_at
                ),
            );
        } else {
            push_field(&mut out, FIELD_CAPTURED, self.captured_at);
        }
        push_field(
            &mut out,
            "Detected languages",
            &metadata.primary_languages.join(", "),
        );
        push_field(
            &mut out,
            "Other project documents",
            &metadata.supporting_docs.join(", "),
        );
        let manifests: Vec<&str> = metadata
            .build_manifests
            .iter()
            .map(|manifest| manifest.path.as_str())
            .collect();
        push_field(&mut out, "Build manifests", &manifests.join(", "));
        push_field(&mut out, "Docs directories", &metadata.doc_dirs.join(", "));
        if let Some(note) = self.note {
            push_field(&mut out, "Curator note", note);
        }
        out.push('\n');
        if let Some(readme) = metadata.readme.as_ref() {
            out.push_str(&format!("#### README excerpt  -  `{}`\n\n", readme.path));
            push_fenced(&mut out, &readme.text, readme.truncated);
        }
        if let Some(document) = metadata.architecture.as_ref() {
            out.push_str(&format!(
                "#### Architecture / design excerpt  -  `{}`\n\n",
                document.path
            ));
            push_fenced(&mut out, &document.text, document.truncated);
        }
        for manifest in &metadata.build_manifests {
            if manifest.text.trim().is_empty() {
                continue;
            }
            out.push_str(&format!("#### `{}` head\n\n", manifest.path));
            push_fenced(&mut out, &manifest.text, manifest.truncated);
        }
        if !self.capture.skeleton.is_empty() {
            out.push_str("#### Key source skeleton (largest in-scope files)\n\n");
            for file in self.capture.skeleton {
                out.push_str(&format!(
                    "##### `{}`  -  {} bytes, {} lines{}\n\n",
                    file.relative_path,
                    file.byte_len,
                    file.line_count,
                    if file.truncated { " (head excerpt)" } else { "" }
                ));
                push_fenced(&mut out, &file.head_excerpt, file.truncated);
            }
        }
        out
    }
}

fn append_block(path: &Path, current: &str, block: &str) -> Result<()> {
    use std::io::Write;
    let separator = if current.is_empty() || current.ends_with("\n\n") {
        ""
    } else if current.ends_with('\n') {
        "\n"
    } else {
        "\n\n"
    };
    let mut file = std::fs::OpenOptions::new()
        .create(true)
        .append(true)
        .open(path)
        .with_context(|| format!("open {} for append", display_path(path)))?;
    file.write_all(format!("{separator}{block}").as_bytes())
        .with_context(|| format!("append to {}", display_path(path)))?;
    Ok(())
}

fn splice_entry(text: &str, entry: &RegisteredReference, block: &str) -> String {
    let newline = if text.contains("\r\n") { "\r\n" } else { "\n" };
    let lines: Vec<&str> = text.lines().collect();
    let end = (entry.first_line + entry.line_count).min(lines.len());
    let start = entry.first_line.min(end);
    let mut rebuilt: Vec<&str> = Vec::with_capacity(lines.len() + 16);
    rebuilt.extend_from_slice(&lines[..start]);
    rebuilt.extend(block.trim_end().lines());
    rebuilt.extend_from_slice(&lines[end..]);
    let mut joined = rebuilt.join(newline);
    joined.push_str(newline);
    joined
}

pub fn register_reference(
    root: &Path,
    capture: &ReferenceCapture<'_>,
    replace_existing: bool,
) -> Result<Registration> {
    let _guard = REGISTRY_GUARD
        .lock()
        .unwrap_or_else(PoisonError::into_inner);
    let sources_file = sources_path(root);
    let sources_before = std::fs::read(&sources_file).ok();
    let sources_text = sources_before
        .as_deref()
        .map(|bytes| String::from_utf8_lossy(bytes).into_owned())
        .unwrap_or_default();
    let existing = parse_registered_references(&sources_text)
        .into_iter()
        .find(|entry| capture.key.matches_entry(entry));
    let existing = match existing {
        Some(entry) if !replace_existing => return Ok(Registration::already_registered(entry)),
        other => other,
    };

    let id = existing.as_ref().map_or_else(
        || next_ref_id(&sources_text, capture.key.kind),
        |entry| entry.id.clone(),
    );
    let title = capture
        .label
        .map(single_line)
        .filter(|label| !label.is_empty())
        .or_else(|| {
            existing
                .as_ref()
                .map(|entry| entry.title.clone())
                .filter(|title| !title.is_empty())
        })
        .unwrap_or_else(|| single_line(capture.default_title));
    let note = capture
        .note
        .map(single_line)
        .filter(|note| !note.is_empty())
        .or_else(|| {
            existing
                .as_ref()
                .and_then(|entry| entry.field(FIELD_NOTE))
                .map(str::to_string)
        });
    let tags = if capture.tags.is_empty() {
        existing
            .as_ref()
            .and_then(|entry| entry.field(FIELD_TAGS))
            .map(str::to_string)
    } else {
        Some(capture.tags.join(", "))
    };
    let captured_at = iso_now();
    let block = EntryBlock {
        id: &id,
        title: &title,
        capture,
        tags: tags.as_deref(),
        note: note.as_deref(),
        captured_at: &captured_at,
        refreshed: existing.is_some(),
    };
    let source_entry = block.render_source_entry();
    let notes_entry = block.render_notes();

    let status = match existing.as_ref() {
        Some(entry) => {
            let lossless = sources_before
                .as_deref()
                .is_some_and(|bytes| std::str::from_utf8(bytes).is_ok());
            if !lossless {
                anyhow::bail!(
                    "{} is not valid UTF-8, so the entry {id} cannot be updated in place; fix the file encoding and retry",
                    display_path(&sources_file)
                );
            }
            let rewritten = splice_entry(&sources_text, entry, &source_entry);
            crate::util::atomic_write(&sources_file, rewritten.as_bytes())
                .with_context(|| format!("rewrite {}", display_path(&sources_file)))?;
            RegistrationStatus::Refreshed
        }
        None => {
            append_block(&sources_file, &sources_text, &source_entry)?;
            RegistrationStatus::Added
        }
    };
    let sources_after = std::fs::read(&sources_file)
        .with_context(|| format!("read back {}", display_path(&sources_file)))?;

    let notes_file = notes_path(root);
    let notes_before = std::fs::read(&notes_file).ok();
    let notes_text = notes_before
        .as_deref()
        .map(|bytes| String::from_utf8_lossy(bytes).into_owned())
        .unwrap_or_default();
    append_block(&notes_file, &notes_text, &notes_entry).with_context(|| {
        format!("{id} is registered in sources.md, but its excerpts were not appended to research_notes.md")
    })?;
    let notes_after = std::fs::read(&notes_file)
        .with_context(|| format!("read back {}", display_path(&notes_file)))?;

    Ok(Registration {
        id,
        title,
        status,
        changes: vec![
            FileChange {
                path: sources_file,
                before: sources_before,
                after: sources_after,
            },
            FileChange {
                path: notes_file,
                before: notes_before,
                after: notes_after,
            },
        ],
    })
}

pub async fn publish_changes(registration: &Registration) {
    for change in &registration.changes {
        crate::session::record_write_for_current_session(&change.path);
        crate::agent::file_edit_emitter::emit_file_edit(
            &change.path,
            change.before.as_deref(),
            Some(change.after.as_slice()),
            None,
        )
        .await;
    }
}

#[derive(Debug, Default)]
pub struct ReceiptLog {
    lines: Vec<String>,
    registered: usize,
    refreshed: usize,
    existing: usize,
    failed: usize,
}

impl ReceiptLog {
    fn push(&mut self, mark: &str, text: &str) {
        let position = self.lines.len() + 1;
        self.lines.push(format!("  {position}. {mark} {text}"));
    }

    pub fn registered(&mut self, text: &str) {
        self.registered += 1;
        self.push("✓", text);
    }

    pub fn refreshed(&mut self, text: &str) {
        self.refreshed += 1;
        self.push("✓", text);
    }

    pub fn existing(&mut self, text: &str) {
        self.existing += 1;
        self.push("=", text);
    }

    pub fn failed(&mut self, text: &str) {
        self.failed += 1;
        self.push("✗", text);
    }

    pub fn into_tool_result(self, tool: &str, parameter: &str, footer: &str) -> ToolResult {
        let total = self.lines.len();
        let entries = if total == 1 { "entry" } else { "entries" };
        let receipts = self.lines.join("\n");
        if self.registered + self.refreshed + self.existing == 0 {
            return ToolResult {
                success: false,
                output: receipts,
                error: Some(format!(
                    "{tool}: nothing was registered, {} of {total} {entries} of `{parameter}` failed; the reason for each one follows.",
                    self.failed
                )),
            };
        }
        let mut counts = vec![format!("{} registered", self.registered)];
        if self.refreshed > 0 {
            counts.push(format!("{} refreshed", self.refreshed));
        }
        counts.push(format!("{} already registered", self.existing));
        counts.push(format!("{} failed", self.failed));
        let mut output = format!(
            "{tool}: {total} {entries} of `{parameter}` processed  -  {}.\n{receipts}\n",
            counts.join(", ")
        );
        if self.registered + self.refreshed > 0 && !footer.is_empty() {
            output.push_str(footer);
            output.push('\n');
        }
        ToolResult {
            success: true,
            output,
            error: None,
        }
    }
}

pub struct ItemShape {
    pub tool: &'static str,
    pub parameter: &'static str,
    pub target_field: &'static str,
    pub option_fields: &'static [&'static str],
    pub example: &'static str,
}

#[derive(Debug, Clone)]
pub struct ReferenceItem {
    pub target: String,
    options: BTreeMap<String, String>,
}

impl ReferenceItem {
    pub fn option(&self, name: &str) -> Option<&str> {
        self.options.get(name).map(String::as_str)
    }
}

fn json_kind(value: &Value) -> &'static str {
    match value {
        Value::Null => "null",
        Value::Bool(_) => "boolean",
        Value::Number(_) => "number",
        Value::String(_) => "string",
        Value::Array(_) => "array",
        Value::Object(_) => "object",
    }
}

fn parse_item_object(
    shape: &ItemShape,
    slot: &str,
    fields: &serde_json::Map<String, Value>,
    problems: &mut Vec<String>,
) -> Option<ReferenceItem> {
    let known_problems = problems.len();
    let mut target: Option<String> = None;
    let mut options: BTreeMap<String, String> = BTreeMap::new();
    for (name, value) in fields {
        let is_target = name == shape.target_field;
        if !is_target && !shape.option_fields.contains(&name.as_str()) {
            problems.push(format!(
                "`{slot}` has an unknown field `{name}` (allowed fields: `{}`, {})",
                shape.target_field,
                shape
                    .option_fields
                    .iter()
                    .map(|field| format!("`{field}`"))
                    .collect::<Vec<_>>()
                    .join(", ")
            ));
            continue;
        }
        match value {
            Value::Null => {}
            Value::String(text) => {
                let text = text.trim();
                if text.is_empty() {
                    continue;
                }
                if is_target {
                    target = Some(text.to_string());
                } else {
                    options.insert(name.clone(), text.to_string());
                }
            }
            other => problems.push(format!(
                "`{slot}.{name}` must be a string but is a {}",
                json_kind(other)
            )),
        }
    }
    let Some(target) = target else {
        problems.push(format!(
            "`{slot}` needs a non-empty `{}` string",
            shape.target_field
        ));
        return None;
    };
    (problems.len() == known_problems).then_some(ReferenceItem { target, options })
}

pub fn parse_reference_items(
    shape: &ItemShape,
    value: Option<&Value>,
) -> Result<Vec<ReferenceItem>, String> {
    let usage = format!(
        "Pass `{}` as a non-empty array, for example {}.",
        shape.parameter, shape.example
    );
    let entries = match value {
        None | Some(Value::Null) => {
            return Err(format!(
                "{} requires `{}`. {usage}",
                shape.tool, shape.parameter
            ));
        }
        Some(Value::Array(entries)) if entries.is_empty() => {
            return Err(format!(
                "{}: `{}` is empty. {usage}",
                shape.tool, shape.parameter
            ));
        }
        Some(Value::Array(entries)) => entries,
        Some(other) => {
            return Err(format!(
                "{}: `{}` must be an array but a {} was passed. {usage}",
                shape.tool,
                shape.parameter,
                json_kind(other)
            ));
        }
    };
    let mut items: Vec<ReferenceItem> = Vec::with_capacity(entries.len());
    let mut problems: Vec<String> = Vec::new();
    for (index, entry) in entries.iter().enumerate() {
        let slot = format!("{}[{index}]", shape.parameter);
        match entry {
            Value::String(text) if text.trim().is_empty() => {
                problems.push(format!("`{slot}` is an empty string"));
            }
            Value::String(text) => items.push(ReferenceItem {
                target: text.trim().to_string(),
                options: BTreeMap::new(),
            }),
            Value::Object(fields) => {
                items.extend(parse_item_object(shape, &slot, fields, &mut problems));
            }
            other => problems.push(format!(
                "`{slot}` must be a string or an object but is a {}",
                json_kind(other)
            )),
        }
    }
    if problems.is_empty() {
        return Ok(items);
    }
    let hidden = problems.len().saturating_sub(MAX_REPORTED_PROBLEMS);
    let mut listed: Vec<String> = problems
        .into_iter()
        .take(MAX_REPORTED_PROBLEMS)
        .map(|problem| format!("- {problem}"))
        .collect();
    if hidden > 0 {
        listed.push(format!("- and {hidden} more"));
    }
    Err(format!(
        "{}: `{}` contains invalid entries; nothing was processed.\n{}\n{usage}",
        shape.tool,
        shape.parameter,
        listed.join("\n")
    ))
}

pub fn parse_bounded_count(
    tool: &str,
    args: &Value,
    name: &str,
    default: usize,
    min: usize,
    max: usize,
) -> Result<usize, String> {
    let number = match args.get(name) {
        None | Some(Value::Null) => return Ok(default),
        Some(Value::Number(number)) => number,
        Some(other) => {
            return Err(format!(
                "{tool}: `{name}` must be a whole number between {min} and {max}, but a {} was passed",
                json_kind(other)
            ));
        }
    };
    let requested = number.as_u64().or_else(|| {
        number
            .as_f64()
            .filter(|value| value.is_finite() && value.fract() == 0.0)
            .map(|value| value.max(0.0) as u64)
    });
    match requested {
        Some(value) => Ok(usize::try_from(value).unwrap_or(max).clamp(min, max)),
        None => Err(format!(
            "{tool}: `{name}` must be a whole number between {min} and {max}"
        )),
    }
}

pub fn parse_tags(tool: &str, value: Option<&Value>) -> Result<Vec<String>, String> {
    let entries = match value {
        None | Some(Value::Null) => return Ok(Vec::new()),
        Some(Value::Array(entries)) => entries,
        Some(other) => {
            return Err(format!(
                "{tool}: `tags` must be an array of strings, for example tags=[\"gateway\", \"rust\"], but a {} was passed",
                json_kind(other)
            ));
        }
    };
    let mut tags: Vec<String> = Vec::with_capacity(entries.len());
    for (index, entry) in entries.iter().enumerate() {
        let Some(text) = entry.as_str() else {
            return Err(format!(
                "{tool}: `tags[{index}]` must be a string but is a {}",
                json_kind(entry)
            ));
        };
        let tag = single_line(text);
        if !tag.is_empty() && !tags.contains(&tag) {
            tags.push(tag);
        }
    }
    Ok(tags)
}

pub fn parse_flag(tool: &str, args: &Value, name: &str) -> Result<bool, String> {
    match args.get(name) {
        None | Some(Value::Null) => Ok(false),
        Some(Value::Bool(flag)) => Ok(*flag),
        Some(other) => Err(format!(
            "{tool}: `{name}` must be true or false, but a {} was passed",
            json_kind(other)
        )),
    }
}
