// SPDX-License-Identifier: MIT
// Copyright (c) 2025-2026 SenWeaver
// Licensed under the MIT License.

use super::reference_helpers::{
    self as helpers, ItemShape, ParsedGitUrl, ReceiptLog, ReferenceCapture, ReferenceItem,
    ReferenceKey, Registration, RegistrationStatus,
};
use super::state::CuratorState;
use super::tools::{display_path, rejected, writable_session};
use crate::security::SecurityPolicy;
use crate::tools::traits::{Tool, ToolResult};
use async_trait::async_trait;
use serde_json::{Value, json};
use std::collections::HashMap;
use std::ffi::OsString;
use std::path::{Path, PathBuf};
use std::sync::{Arc, LazyLock, Mutex, PoisonError};
use std::time::Duration;
use tokio::io::AsyncReadExt;
use tokio::time::Instant;

const TOOL_NAME: &str = "curator_git_reference";
const REF_MARKER_FILE: &str = "sen-curator-ref";
const FULL_COMMIT_CHARS: usize = 40;
const SHORT_COMMIT_CHARS: usize = 12;
const UNLIMITED_DEPTH: &str = "--depth=2147483647";
const HISTORY_FILTERS: &[&str] = &["--filter=tree:0", "--filter=blob:none"];
const ALL_BRANCHES: &str = "+refs/heads/*:refs/remotes/origin/*";
const ALL_TAGS: &str = "+refs/tags/*:refs/tags/*";
const DEFAULT_TOOL_TIMEOUT_SECS: u64 = 600;
const BUDGET_RESERVE_SECS: u64 = 20;
const MAX_BUDGET_SECS: u64 = 480;
const MIN_BUDGET_SECS: u64 = 10;
const PER_REPOSITORY_TIMEOUT: Duration = Duration::from_secs(180);
const MIN_REPOSITORY_SHARE: Duration = Duration::from_secs(60);
const MIN_START_BUDGET: Duration = Duration::from_secs(20);
const LOCAL_GIT_TIMEOUT: Duration = Duration::from_secs(20);
const PIPE_DRAIN_TIMEOUT: Duration = Duration::from_secs(3);
const REAP_TIMEOUT: Duration = Duration::from_secs(3);
const MAX_CAPTURED_BYTES: usize = 4 * 1024 * 1024;
const REMOVE_ATTEMPTS: u32 = 6;
const STDERR_SUMMARY_LINES: usize = 6;
const STDERR_SUMMARY_CHARS: usize = 600;

const INHERITED_REPOSITORY_ENV: &[&str] = &[
    "GIT_DIR",
    "GIT_WORK_TREE",
    "GIT_INDEX_FILE",
    "GIT_OBJECT_DIRECTORY",
    "GIT_ALTERNATE_OBJECT_DIRECTORIES",
    "GIT_COMMON_DIR",
    "GIT_NAMESPACE",
];

const CREDENTIAL_FAILURE_SIGNS: &[&str] = &[
    "terminal prompts disabled",
    "could not read username",
    "could not read password",
    "authentication failed",
    "permission denied (publickey",
];

const MISSING_REF_SIGNS: &[&str] = &[
    "not our ref",
    "couldn't find remote ref",
    "not found in upstream",
];

const REPO_ITEMS: ItemShape = ItemShape {
    tool: TOOL_NAME,
    parameter: "repos",
    target_field: "url",
    option_fields: &["ref", "subpath", "label", "note"],
    example: r#"repos=["https://github.com/owner/repo", {"url": "https://github.com/owner/other", "ref": "main", "subpath": "src"}]"#,
};

type DirectoryLock = Arc<tokio::sync::Mutex<()>>;

static CLONE_LOCKS: LazyLock<Mutex<HashMap<String, DirectoryLock>>> =
    LazyLock::new(|| Mutex::new(HashMap::new()));

pub struct CuratorGitReferenceTool {
    state: CuratorState,
    security: Arc<SecurityPolicy>,
}

impl CuratorGitReferenceTool {
    pub fn new(state: CuratorState, security: Arc<SecurityPolicy>) -> Self {
        Self { state, security }
    }
}

#[async_trait]
impl Tool for CuratorGitReferenceTool {
    fn name(&self) -> &str {
        TOOL_NAME
    }

    fn effect(&self) -> crate::tools::ToolEffect {
        crate::tools::ToolEffect::ExecutesCommands
    }

    fn description(&self) -> &str {
        "Add one or more remote git repositories as Curator reference projects. Each repository \
         is shallow-cloned (depth 1 by default, blobs fetched on demand) into \
         `.senwork/curators/<slug>/refs/git/<host>__<owner>__<repo>/`, then scanned for \
         README / LICENSE / architecture or design docs / build manifests (Cargo.toml, \
         package.json, go.mod, pyproject.toml, …) and the largest in-scope source files. Each \
         repository produces one `[Gn]` entry in `sources.md` (origin URL, requested ref, commit \
         SHA, license, local cache path, optional note) and a structured section in \
         `research_notes.md` (README excerpt, architecture excerpt, build-manifest heads, key \
         source skeletons). A repository that is already registered with the same URL, `ref` \
         and `subpath` keeps its `[Gn]` id and nothing is added; a cached clone is reused while \
         it still matches the requested ref. Accepted addresses: `https://`, `http://`, \
         `ssh://`, `git://`, `git@host:owner/repo`, or `host/owner/repo` (cloned over https). \
         Credential prompts are disabled, so private repositories need stored credentials or \
         keys. The result lists one receipt per requested repository."
    }

    fn parameters_schema(&self) -> Value {
        json!({
            "type": "object",
            "properties": {
                "repos": {
                    "type": "array",
                    "description": "Git repositories to add as reference material. Each entry is a clone URL string or an object with `url` and optional `ref`, `subpath`, `label`, `note`.",
                    "items": {
                        "oneOf": [
                            {"type": "string"},
                            {
                                "type": "object",
                                "properties": {
                                    "url": {"type": "string", "description": "Clone address: an https://, http://, ssh:// or git:// URL, `git@host:owner/repo`, or `host/owner/repo` (cloned over https). Required when the entry is an object."},
                                    "ref": {"type": "string", "description": "Optional branch name, tag name or commit SHA (7 to 40 hex characters; the full 40-character SHA is the fastest) to check out. Defaults to the remote's default branch."},
                                    "subpath": {"type": "string", "description": "Optional directory inside the repository, relative to its root (no leading `/`, no `..`), to focus the metadata and source scan on."},
                                    "label": {"type": "string", "description": "Optional human-readable title (defaults to `<host>/<owner>/<repo>`)."},
                                    "note": {"type": "string", "description": "Optional one-line context note (why this repository is being added)."}
                                },
                                "required": ["url"]
                            }
                        ]
                    },
                    "minItems": 1
                },
                "max_files_per_repo": {
                    "type": "integer",
                    "minimum": 1,
                    "maximum": 30,
                    "description": "How many source files to include in each repository's skeleton (default 10)."
                },
                "clone_depth": {
                    "type": "integer",
                    "minimum": 1,
                    "maximum": 50,
                    "description": "History depth of the shallow clone (default 1)."
                },
                "tags": {
                    "type": "array",
                    "items": {"type": "string"},
                    "description": "Tags to attach to every appended source/note entry."
                },
                "refresh": {
                    "type": "boolean",
                    "description": "If true, discard the cached clones and clone again; a repository that is already registered keeps its `[Gn]` id, its `sources.md` entry is updated in place and a fresh excerpt section is appended to `research_notes.md`. Default false."
                }
            },
            "required": ["repos"]
        })
    }

    async fn execute(&self, args: Value) -> anyhow::Result<ToolResult> {
        let params = match CallParams::parse(&args) {
            Ok(params) => params,
            Err(message) => return Ok(rejected(message)),
        };
        let active = match writable_session(&self.state, &self.security, TOOL_NAME).await {
            Ok(session) => session,
            Err(e) => return Ok(rejected(e.to_string())),
        };
        let root_dir = crate::util::strip_verbatim_prefix(active.root_dir.clone());
        let budget = call_budget();
        let call = CallContext {
            refs_dir: helpers::git_refs_dir(&root_dir),
            workspace: crate::util::strip_verbatim_prefix(self.security.workspace_dir()),
            root_dir,
            budget,
            deadline: Instant::now() + budget,
            max_files: params.max_files,
            clone_depth: params.clone_depth,
            tags: params.tags,
            refresh: params.refresh,
        };
        let mut log = ReceiptLog::default();
        let mut seen: Vec<(ReferenceKey, Option<String>)> = Vec::new();
        let total = params.items.len();

        for (index, item) in params.items.iter().enumerate() {
            let request = match RepoRequest::from_item(item) {
                Ok(request) => request,
                Err(reason) => {
                    log.failed(&format!(
                        "{}  -  {reason}",
                        helpers::without_url_credentials(&item.target)
                    ));
                    continue;
                }
            };
            let key = request.key();
            let label = request.describe();
            if let Some((_, earlier)) = seen.iter().find(|(known, _)| known.same_target(&key)) {
                match earlier {
                    Some(id) => log.existing(&format!(
                        "{label}  -  listed more than once in this call; it is registered as {id}. Cite it as {id}."
                    )),
                    None => log.failed(&format!(
                        "{label}  -  listed more than once in this call; the earlier entry failed, see its reason above"
                    )),
                }
                continue;
            }
            let registered = match register_repository(&call, request, total - index).await {
                ItemOutcome::Registered { id, detail } => {
                    log.registered(&format!(
                        "{label}  -  registered as {id} {detail}. Cite it as {id}."
                    ));
                    Some(id)
                }
                ItemOutcome::Refreshed { id, detail } => {
                    log.refreshed(&format!(
                        "{label}  -  refreshed {id} {detail}. The id is unchanged; cite it as {id}."
                    ));
                    Some(id)
                }
                ItemOutcome::Existing { id } => {
                    log.existing(&format!(
                        "{label}  -  already registered as {id}; nothing was added. Cite it as {id}."
                    ));
                    Some(id)
                }
                ItemOutcome::Failed(reason) => {
                    log.failed(&format!("{label}  -  {reason}"));
                    None
                }
            };
            seen.push((key, registered));
        }

        let footer = format!(
            "Entries are in `{}`; excerpts are in `{}`.",
            display_path(&helpers::sources_path(&call.root_dir)),
            display_path(&helpers::notes_path(&call.root_dir))
        );
        Ok(log.into_tool_result(TOOL_NAME, REPO_ITEMS.parameter, &footer))
    }
}

fn task_failure(error: &tokio::task::JoinError) -> String {
    format!(
        "an internal task of {TOOL_NAME} stopped unexpectedly ({error}); call {TOOL_NAME} again with this repository"
    )
}

fn call_budget() -> Duration {
    let tool_timeout_secs = crate::services::try_get_services()
        .and_then(|svc| svc.config().pacing.tool_timeout_secs)
        .filter(|secs| *secs > 0)
        .unwrap_or(DEFAULT_TOOL_TIMEOUT_SECS);
    let share = tool_timeout_secs.saturating_mul(3) / 4;
    let secs = share
        .min(tool_timeout_secs.saturating_sub(BUDGET_RESERVE_SECS))
        .clamp(MIN_BUDGET_SECS, MAX_BUDGET_SECS);
    Duration::from_secs(secs)
}

fn repository_allowance(remaining: Duration, repositories_left: usize) -> Duration {
    let divisor = u32::try_from(repositories_left.max(1)).unwrap_or(u32::MAX);
    (remaining / divisor)
        .max(MIN_REPOSITORY_SHARE)
        .min(PER_REPOSITORY_TIMEOUT)
        .min(remaining)
}

fn short_commit(commit: &str) -> &str {
    commit.get(..SHORT_COMMIT_CHARS).unwrap_or(commit)
}

struct CallParams {
    items: Vec<ReferenceItem>,
    max_files: usize,
    clone_depth: usize,
    tags: Vec<String>,
    refresh: bool,
}

impl CallParams {
    fn parse(args: &Value) -> Result<Self, String> {
        Ok(Self {
            items: helpers::parse_reference_items(&REPO_ITEMS, args.get("repos"))?,
            max_files: helpers::parse_bounded_count(
                TOOL_NAME,
                args,
                "max_files_per_repo",
                10,
                1,
                30,
            )?,
            clone_depth: helpers::parse_bounded_count(TOOL_NAME, args, "clone_depth", 1, 1, 50)?,
            tags: helpers::parse_tags(TOOL_NAME, args.get("tags"))?,
            refresh: helpers::parse_flag(TOOL_NAME, args, "refresh")?,
        })
    }
}

struct CallContext {
    root_dir: PathBuf,
    workspace: PathBuf,
    refs_dir: PathBuf,
    budget: Duration,
    deadline: Instant,
    max_files: usize,
    clone_depth: usize,
    tags: Vec<String>,
    refresh: bool,
}

enum ItemOutcome {
    Registered { id: String, detail: String },
    Refreshed { id: String, detail: String },
    Existing { id: String },
    Failed(String),
}

async fn register_repository(
    call: &CallContext,
    request: RepoRequest,
    repositories_left: usize,
) -> ItemOutcome {
    if !call.refresh {
        let root = call.root_dir.clone();
        let key = request.key();
        let known =
            tokio::task::spawn_blocking(move || helpers::find_registered_reference(&root, &key))
                .await;
        match known {
            Ok(Some(entry)) => return ItemOutcome::Existing { id: entry.id },
            Ok(None) => {}
            Err(e) => return ItemOutcome::Failed(task_failure(&e)),
        }
    }
    let remaining = call.deadline.saturating_duration_since(Instant::now());
    if remaining < MIN_START_BUDGET.min(call.budget / 2) {
        return ItemOutcome::Failed(format!(
            "not started: the {}s time budget that the repositories of one call share is used up. Call {TOOL_NAME} again with this repository.",
            call.budget.as_secs()
        ));
    }
    let deadline = Instant::now() + repository_allowance(remaining, repositories_left);
    let target_dir = call.refs_dir.join(request.parsed.slug());
    let Some(mut slot) = CloneSlot::acquire(&target_dir, deadline).await else {
        return ItemOutcome::Failed(format!(
            "another {TOOL_NAME} call is still working on the cached clone of this repository and did not release it in time. Call {TOOL_NAME} again with this repository."
        ));
    };
    let clone =
        match materialize_clone(&request, &mut slot, call.clone_depth, call.refresh, deadline)
            .await
        {
            Ok(clone) => clone,
            Err(reason) => return ItemOutcome::Failed(reason),
        };
    let summary = format!("commit {}, {}", short_commit(&clone.commit), clone.describe());
    let plan = CapturePlan {
        root_dir: call.root_dir.clone(),
        workspace: call.workspace.clone(),
        target_dir,
        request,
        clone,
        max_files: call.max_files,
        tags: call.tags.clone(),
        refresh: call.refresh,
    };
    let scanned = tokio::task::spawn_blocking(move || {
        let captured = capture_repository(&plan);
        drop(slot);
        captured
    })
    .await;
    let captured = match scanned {
        Ok(Ok(captured)) => captured,
        Ok(Err(reason)) => return ItemOutcome::Failed(reason),
        Err(e) => return ItemOutcome::Failed(task_failure(&e)),
    };
    helpers::publish_changes(&captured.registration).await;
    let detail = format!(
        "({}): {summary}, license {}, {} key files",
        captured.registration.title,
        captured.license.as_deref().unwrap_or("not detected"),
        captured.key_files
    );
    let id = captured.registration.id;
    match captured.registration.status {
        RegistrationStatus::Added => ItemOutcome::Registered { id, detail },
        RegistrationStatus::Refreshed => ItemOutcome::Refreshed { id, detail },
        RegistrationStatus::AlreadyRegistered => ItemOutcome::Existing { id },
    }
}

#[derive(Debug, Clone)]
enum GitRef {
    Default,
    Named(String),
    Commit(String),
}

impl GitRef {
    fn requested(&self) -> Option<&str> {
        match self {
            GitRef::Default => None,
            GitRef::Named(name) | GitRef::Commit(name) => Some(name.as_str()),
        }
    }
}

fn parse_git_ref(raw: &str) -> Result<GitRef, String> {
    let trimmed = raw.trim();
    let name = trimmed
        .strip_prefix("refs/heads/")
        .or_else(|| trimmed.strip_prefix("refs/tags/"))
        .unwrap_or(trimmed);
    let invalid = name.is_empty()
        || name.len() > 255
        || name.starts_with(['-', '/', '+'])
        || name.ends_with(['/', '.'])
        || name.ends_with(".lock")
        || name.contains("..")
        || name.contains("//")
        || name.contains("@{")
        || name.chars().any(|ch| {
            ch.is_whitespace()
                || ch.is_control()
                || matches!(ch, '~' | '^' | ':' | '?' | '*' | '[' | '\\')
        });
    if invalid {
        return Err(format!(
            "`ref` value `{raw}` is not valid; pass a branch name, a tag name or a commit SHA (7 to 40 hex characters)"
        ));
    }
    if helpers::is_commit_like(name) {
        Ok(GitRef::Commit(name.to_ascii_lowercase()))
    } else {
        Ok(GitRef::Named(name.to_string()))
    }
}

#[derive(Debug, Clone)]
struct RepoRequest {
    parsed: ParsedGitUrl,
    git_ref: GitRef,
    subpath: Option<String>,
    label: Option<String>,
    note: Option<String>,
}

impl RepoRequest {
    fn from_item(item: &ReferenceItem) -> Result<Self, String> {
        let parsed = helpers::parse_git_url(&item.target)?;
        let git_ref = match item.option("ref") {
            Some(raw) => parse_git_ref(raw)?,
            None => GitRef::Default,
        };
        let subpath = match item.option("subpath") {
            Some(raw) => helpers::normalize_subpath(raw)?,
            None => None,
        };
        Ok(Self {
            parsed,
            git_ref,
            subpath,
            label: item.option("label").map(helpers::single_line),
            note: item.option("note").map(helpers::single_line),
        })
    }

    fn key(&self) -> ReferenceKey {
        ReferenceKey::git(
            &self.parsed.pretty(),
            self.git_ref.requested(),
            self.subpath.as_deref(),
        )
    }

    fn describe(&self) -> String {
        let mut text = self.parsed.pretty();
        if let Some(git_ref) = self.git_ref.requested() {
            text.push_str(&format!(" @ {git_ref}"));
        }
        if let Some(subpath) = self.subpath.as_deref() {
            text.push_str(&format!(" (subpath `{subpath}`)"));
        }
        text
    }

    fn marker(&self) -> String {
        format!(
            "{}\n{}\n",
            self.git_ref.requested().unwrap_or_default(),
            self.parsed.identity()
        )
    }
}

#[derive(Debug, Clone, Copy)]
enum CloneStatus {
    Cloned,
    Recloned,
    Cached,
}

#[derive(Debug, Clone)]
struct CloneOutcome {
    status: CloneStatus,
    commit: String,
    elapsed: Duration,
}

impl CloneOutcome {
    fn describe(&self) -> String {
        match self.status {
            CloneStatus::Cloned => format!("cloned in {:.1}s", self.elapsed.as_secs_f64()),
            CloneStatus::Recloned => format!(
                "cloned again in {:.1}s (the previous cache was replaced)",
                self.elapsed.as_secs_f64()
            ),
            CloneStatus::Cached => "reused the cached clone".to_string(),
        }
    }
}

enum GitFailure {
    Unavailable(String),
    TimedOut,
    Exited { code: Option<i32>, stderr: String },
    Unresolved(String),
}

impl GitFailure {
    fn mentions(&self, needle: &str) -> bool {
        match self {
            GitFailure::Exited { stderr, .. } => stderr.to_ascii_lowercase().contains(needle),
            _ => false,
        }
    }
}

fn failure_hint(stderr: &str) -> &'static str {
    let lowered = stderr.to_ascii_lowercase();
    let has_any = |signs: &[&str]| signs.iter().any(|sign| lowered.contains(sign));
    if has_any(CREDENTIAL_FAILURE_SIGNS) {
        " (the repository is private or does not exist; credential prompts are disabled, so only repositories reachable with stored credentials or keys can be cloned)"
    } else if has_any(MISSING_REF_SIGNS) {
        " (the repository has no branch, tag or commit with that name)"
    } else {
        ""
    }
}

fn describe_failure(failure: &GitFailure, request: &RepoRequest, allowed: Duration) -> String {
    match failure {
        GitFailure::Unavailable(reason) => format!(
            "git could not be started ({reason}); make sure git is installed and on PATH"
        ),
        GitFailure::TimedOut => format!(
            "git did not finish within the {}s this repository was given from the time budget of the call; call {TOOL_NAME} again with only this repository",
            allowed.as_secs()
        ),
        GitFailure::Exited { code, stderr } => {
            let exit = code.map_or_else(
                || "was terminated by a signal".to_string(),
                |code| format!("exited with code {code}"),
            );
            format!(
                "git {exit}: {}{}",
                summarize_stderr(&request.parsed.redact(stderr)),
                failure_hint(stderr)
            )
        }
        GitFailure::Unresolved(reason) => reason.clone(),
    }
}

fn summarize_stderr(stderr: &str) -> String {
    let joined = stderr
        .lines()
        .map(str::trim)
        .filter(|line| !line.is_empty())
        .take(STDERR_SUMMARY_LINES)
        .collect::<Vec<_>>()
        .join(" | ");
    if joined.is_empty() {
        return "no error output".to_string();
    }
    crate::util::truncate_with_ellipsis(&joined, STDERR_SUMMARY_CHARS)
}

struct PipeReader {
    task: tokio::task::JoinHandle<()>,
    captured: Arc<Mutex<Vec<u8>>>,
}

impl PipeReader {
    fn spawn<R>(pipe: Option<R>) -> Self
    where
        R: tokio::io::AsyncRead + Unpin + Send + 'static,
    {
        let captured: Arc<Mutex<Vec<u8>>> = Arc::default();
        let sink = Arc::clone(&captured);
        let task = tokio::spawn(async move {
            let Some(mut pipe) = pipe else {
                return;
            };
            let mut chunk = vec![0u8; 8 * 1024];
            loop {
                let read = match pipe.read(&mut chunk).await {
                    Ok(0) | Err(_) => break,
                    Ok(read) => read,
                };
                let mut kept = sink.lock().unwrap_or_else(PoisonError::into_inner);
                let room = MAX_CAPTURED_BYTES.saturating_sub(kept.len());
                kept.extend_from_slice(&chunk[..read.min(room)]);
            }
        });
        Self { task, captured }
    }

    async fn finish(mut self) -> Vec<u8> {
        if tokio::time::timeout(PIPE_DRAIN_TIMEOUT, &mut self.task)
            .await
            .is_err()
        {
            self.task.abort();
        }
        let mut captured = self.captured.lock().unwrap_or_else(PoisonError::into_inner);
        std::mem::take(&mut *captured)
    }

    fn abandon(self) {
        self.task.abort();
    }
}

async fn wait_for_git(
    cmd: tokio::process::Command,
    limit: Duration,
) -> Result<(std::process::ExitStatus, PipeReader, PipeReader), GitFailure> {
    let (_job, mut child) = crate::security::job_object::spawn_in_job(
        cmd,
        crate::security::job_object::JobLimits::unlimited(),
    )
    .await
    .map_err(|e| GitFailure::Unavailable(e.to_string()))?;
    let stdout = PipeReader::spawn(child.stdout.take());
    let stderr = PipeReader::spawn(child.stderr.take());
    match tokio::time::timeout(limit, child.wait()).await {
        Ok(Ok(status)) => Ok((status, stdout, stderr)),
        Ok(Err(e)) => {
            stdout.abandon();
            stderr.abandon();
            Err(GitFailure::Unavailable(e.to_string()))
        }
        Err(_) => {
            crate::util::kill_child_process_tree(&mut child).await;
            let _ = tokio::time::timeout(REAP_TIMEOUT, child.wait()).await;
            stdout.abandon();
            stderr.abandon();
            Err(GitFailure::TimedOut)
        }
    }
}

async fn run_git(
    working_dir: Option<&Path>,
    args: Vec<OsString>,
    deadline: Instant,
) -> Result<String, GitFailure> {
    let limit = deadline.saturating_duration_since(Instant::now());
    if limit.is_zero() {
        return Err(GitFailure::TimedOut);
    }
    let mut cmd = crate::util::hidden_async_command("git");
    cmd.args(["-c", "core.askPass=", "-c", "core.longpaths=true"])
        .args(args);
    if let Some(dir) = working_dir {
        cmd.current_dir(dir);
    }
    for name in INHERITED_REPOSITORY_ENV {
        cmd.env_remove(name);
    }
    cmd.env("GIT_TERMINAL_PROMPT", "0")
        .env("GCM_INTERACTIVE", "Never")
        .env("GIT_ASKPASS", "")
        .env("SSH_ASKPASS", "")
        .env("SSH_ASKPASS_REQUIRE", "never")
        .env("GIT_LFS_SKIP_SMUDGE", "1")
        .stdin(std::process::Stdio::null())
        .stdout(std::process::Stdio::piped())
        .stderr(std::process::Stdio::piped())
        .kill_on_drop(true);
    #[cfg(unix)]
    {
        cmd.process_group(0);
    }
    let (status, stdout, stderr) = wait_for_git(cmd, limit).await?;
    let stdout = stdout.finish().await;
    let stderr = stderr.finish().await;
    if status.success() {
        Ok(crate::util::decode_subprocess_bytes(&stdout))
    } else {
        Err(GitFailure::Exited {
            code: status.code(),
            stderr: crate::util::decode_subprocess_bytes(&stderr),
        })
    }
}

async fn run_repo_git(
    target_dir: &Path,
    args: &[&str],
    deadline: Instant,
) -> Result<String, GitFailure> {
    let mut git_dir = OsString::from("--git-dir=");
    git_dir.push(target_dir.join(".git"));
    let mut work_tree = OsString::from("--work-tree=");
    work_tree.push(target_dir);
    let mut full: Vec<OsString> = vec![git_dir, work_tree];
    full.extend(args.iter().map(|arg| OsString::from(*arg)));
    run_git(Some(target_dir), full, deadline).await
}

fn local_deadline() -> Instant {
    Instant::now() + LOCAL_GIT_TIMEOUT
}

fn full_commit_id(stdout: &str) -> Option<String> {
    let commit = stdout.trim();
    (commit.len() >= FULL_COMMIT_CHARS && commit.bytes().all(|byte| byte.is_ascii_hexdigit()))
        .then(|| commit.to_ascii_lowercase())
}

async fn head_commit(target_dir: &Path) -> Option<String> {
    let stdout = run_repo_git(
        target_dir,
        &["rev-parse", "--verify", "HEAD"],
        local_deadline(),
    )
    .await
    .ok()?;
    full_commit_id(&stdout)
}

async fn resolve_commit(target_dir: &Path, commit: &str) -> Option<String> {
    let spec = format!("{commit}^{{commit}}");
    let stdout = run_repo_git(
        target_dir,
        &["rev-parse", "--verify", "--quiet", spec.as_str()],
        local_deadline(),
    )
    .await
    .ok()?;
    full_commit_id(&stdout)
}

async fn fetch_shallow(
    target_dir: &Path,
    depth: usize,
    revision: &str,
    deadline: Instant,
) -> Result<(), GitFailure> {
    let depth_arg = format!("--depth={depth}");
    run_repo_git(
        target_dir,
        &[
            "fetch",
            "--quiet",
            "--no-tags",
            depth_arg.as_str(),
            "origin",
            revision,
        ],
        deadline,
    )
    .await
    .map(drop)
}

async fn checkout_detached(
    target_dir: &Path,
    revision: &str,
    deadline: Instant,
) -> Result<(), GitFailure> {
    run_repo_git(
        target_dir,
        &["checkout", "--quiet", "--detach", revision],
        deadline,
    )
    .await
    .map(drop)
}

async fn fetch_full_history(target_dir: &Path, deadline: Instant) -> Result<(), GitFailure> {
    let mut failure = GitFailure::TimedOut;
    for filter in HISTORY_FILTERS.iter().copied() {
        let fetched = run_repo_git(
            target_dir,
            &[
                "fetch",
                "--quiet",
                filter,
                UNLIMITED_DEPTH,
                "origin",
                ALL_BRANCHES,
                ALL_TAGS,
            ],
            deadline,
        )
        .await;
        match fetched {
            Ok(_) => return Ok(()),
            Err(exited @ GitFailure::Exited { .. }) => failure = exited,
            Err(other) => return Err(other),
        }
    }
    Err(failure)
}

enum TipMatch {
    Unique(String),
    Ambiguous(usize),
    Missing,
}

async fn remote_tip_with_prefix(
    target_dir: &Path,
    prefix: &str,
    deadline: Instant,
) -> Result<TipMatch, GitFailure> {
    let listing = run_repo_git(target_dir, &["ls-remote", "origin"], deadline).await?;
    let mut tips: Vec<String> = Vec::new();
    for line in listing.lines() {
        let Some(id) = line.split_whitespace().next() else {
            continue;
        };
        let id = id.to_ascii_lowercase();
        let matches = id.len() >= FULL_COMMIT_CHARS
            && id.starts_with(prefix)
            && id.bytes().all(|byte| byte.is_ascii_hexdigit());
        if matches && !tips.contains(&id) {
            tips.push(id);
        }
    }
    let count = tips.len();
    Ok(match tips.pop() {
        Some(tip) if count == 1 => TipMatch::Unique(tip),
        Some(_) => TipMatch::Ambiguous(count),
        None => TipMatch::Missing,
    })
}

async fn checkout_commit(
    target_dir: &Path,
    commit: &str,
    depth: usize,
    deadline: Instant,
) -> Result<(), GitFailure> {
    let failure = match fetch_shallow(target_dir, depth, commit, deadline).await {
        Ok(()) => return checkout_detached(target_dir, "FETCH_HEAD", deadline).await,
        Err(failure @ GitFailure::Exited { .. }) => failure,
        Err(other) => return Err(other),
    };
    let abbreviated = commit.len() < FULL_COMMIT_CHARS;
    if !abbreviated && !failure.mentions("unadvertised") {
        return Err(failure);
    }
    if let Some(full) = resolve_commit(target_dir, commit).await {
        return checkout_detached(target_dir, &full, deadline).await;
    }
    if abbreviated {
        match remote_tip_with_prefix(target_dir, commit, deadline).await? {
            TipMatch::Unique(full) => {
                fetch_shallow(target_dir, depth, &full, deadline).await?;
                return checkout_detached(target_dir, "FETCH_HEAD", deadline).await;
            }
            TipMatch::Ambiguous(count) => {
                return Err(GitFailure::Unresolved(format!(
                    "the abbreviated commit `{commit}` matches {count} different branch or tag tips; pass more characters or the full 40-character SHA"
                )));
            }
            TipMatch::Missing => {}
        }
    }
    fetch_full_history(target_dir, deadline).await?;
    match resolve_commit(target_dir, commit).await {
        Some(full) => checkout_detached(target_dir, &full, deadline).await,
        None => Err(GitFailure::Unresolved(format!(
            "commit `{commit}` was not found in any branch or tag of the repository, or the abbreviation is ambiguous; pass the full 40-character SHA, a branch name or a tag name"
        ))),
    }
}

async fn clone_at_ref(
    request: &RepoRequest,
    target_dir: &Path,
    depth: usize,
    deadline: Instant,
) -> Result<(), GitFailure> {
    let mut args: Vec<OsString> = [
        "clone",
        "--quiet",
        "--no-tags",
        "--single-branch",
        "--filter=blob:none",
    ]
    .iter()
    .map(|arg| OsString::from(*arg))
    .collect();
    match &request.git_ref {
        GitRef::Default => args.push(OsString::from(format!("--depth={depth}"))),
        GitRef::Named(name) => {
            args.push(OsString::from(format!("--depth={depth}")));
            args.push(OsString::from(format!("--branch={name}")));
        }
        GitRef::Commit(_) => {
            args.push(OsString::from("--depth=1"));
            args.push(OsString::from("--no-checkout"));
        }
    }
    args.push(OsString::from("--"));
    args.push(OsString::from(&request.parsed.clone_url));
    args.push(target_dir.as_os_str().to_os_string());
    run_git(None, args, deadline).await?;
    if let GitRef::Commit(commit) = &request.git_ref {
        checkout_commit(target_dir, commit, depth, deadline).await?;
    }
    Ok(())
}

#[cfg(windows)]
#[allow(clippy::permissions_set_readonly_false)]
fn make_tree_writable(root: &Path) {
    let mut pending = vec![root.to_path_buf()];
    while let Some(dir) = pending.pop() {
        let Ok(entries) = std::fs::read_dir(&dir) else {
            continue;
        };
        for entry in entries.flatten() {
            let Ok(file_type) = entry.file_type() else {
                continue;
            };
            if file_type.is_symlink() {
                continue;
            }
            let path = entry.path();
            if let Ok(metadata) = std::fs::symlink_metadata(&path) {
                let mut permissions = metadata.permissions();
                if permissions.readonly() {
                    permissions.set_readonly(false);
                    let _ = std::fs::set_permissions(&path, permissions);
                }
            }
            if file_type.is_dir() {
                pending.push(path);
            }
        }
    }
}

#[cfg(not(windows))]
fn make_tree_writable(_root: &Path) {}

fn remove_dir_with_retries(dir: &Path) -> std::io::Result<()> {
    let mut last_error: Option<std::io::Error> = None;
    for attempt in 0..REMOVE_ATTEMPTS {
        if std::fs::symlink_metadata(dir).is_err() {
            return Ok(());
        }
        let removed = std::fs::remove_dir_all(dir)
            .or_else(|first| std::fs::remove_file(dir).map_err(|_| first));
        match removed {
            Ok(()) => return Ok(()),
            Err(e) if e.kind() == std::io::ErrorKind::NotFound => return Ok(()),
            Err(e) => {
                last_error = Some(e);
                make_tree_writable(dir);
                std::thread::sleep(Duration::from_millis(200 * u64::from(attempt + 1)));
            }
        }
    }
    if std::fs::symlink_metadata(dir).is_err() {
        return Ok(());
    }
    Err(last_error.unwrap_or_else(|| std::io::Error::other("the directory is still present")))
}

fn remove_clone_tree(dir: &Path) -> std::io::Result<()> {
    let _ = std::fs::remove_file(dir.join(".git").join(REF_MARKER_FILE));
    remove_dir_with_retries(dir)
}

fn directory_lock(dir: &Path) -> DirectoryLock {
    let text = dir.to_string_lossy().replace('\\', "/");
    let key = if cfg!(windows) {
        text.to_lowercase()
    } else {
        text
    };
    let mut locks = CLONE_LOCKS.lock().unwrap_or_else(PoisonError::into_inner);
    locks.retain(|_, lock| Arc::strong_count(lock) > 1);
    Arc::clone(locks.entry(key).or_default())
}

struct CloneSlot {
    dir: PathBuf,
    incomplete: bool,
    held: Option<tokio::sync::OwnedMutexGuard<()>>,
}

impl CloneSlot {
    async fn acquire(dir: &Path, deadline: Instant) -> Option<Self> {
        let held = tokio::time::timeout_at(deadline, directory_lock(dir).lock_owned())
            .await
            .ok()?;
        Some(Self {
            dir: dir.to_path_buf(),
            incomplete: false,
            held: Some(held),
        })
    }

    async fn remove_dir(&mut self) -> Result<(), String> {
        let dir = self.dir.clone();
        let held = self.held.take();
        let joined =
            tokio::task::spawn_blocking(move || (remove_clone_tree(&dir), held)).await;
        match joined {
            Ok((removed, held)) => {
                self.held = held;
                removed.map_err(|e| e.to_string())
            }
            Err(e) => Err(format!("internal task error: {e}")),
        }
    }
}

impl Drop for CloneSlot {
    fn drop(&mut self) {
        let Some(held) = self.held.take() else {
            return;
        };
        if !self.incomplete {
            return;
        }
        let dir = std::mem::take(&mut self.dir);
        let remove = move || {
            let _ = remove_clone_tree(&dir);
            drop(held);
        };
        match tokio::runtime::Handle::try_current() {
            Ok(runtime) => {
                runtime.spawn_blocking(remove);
            }
            Err(_) => remove(),
        }
    }
}

async fn seal_clone(
    request: &RepoRequest,
    target_dir: &Path,
    marker_path: &Path,
    marker: &str,
) -> Result<String, String> {
    let commit = head_commit(target_dir).await.ok_or_else(|| {
        "git finished, but nothing is checked out: the repository is empty or its default branch does not exist; pass a branch or tag name as `ref`"
            .to_string()
    })?;
    if request.parsed.has_credentials() {
        let not_kept = || {
            "the clone succeeded, but the credentials of the address could not be removed from its git metadata, so it is not kept"
                .to_string()
        };
        run_repo_git(
            target_dir,
            &[
                "remote",
                "set-url",
                "--",
                "origin",
                request.parsed.display_url.as_str(),
            ],
            local_deadline(),
        )
        .await
        .map_err(|_| not_kept())?;
        let reflogs = target_dir.join(".git").join("logs");
        let cleared =
            tokio::task::spawn_blocking(move || remove_dir_with_retries(&reflogs)).await;
        if !matches!(cleared, Ok(Ok(()))) {
            return Err(not_kept());
        }
    }
    tokio::fs::write(marker_path, marker.as_bytes())
        .await
        .map_err(|e| {
            format!(
                "the clone succeeded, but its cache marker `{}` could not be written ({e})",
                display_path(marker_path)
            )
        })?;
    Ok(commit)
}

async fn materialize_clone(
    request: &RepoRequest,
    slot: &mut CloneSlot,
    depth: usize,
    refresh: bool,
    deadline: Instant,
) -> Result<CloneOutcome, String> {
    let target_dir = slot.dir.clone();
    let marker = request.marker();
    let marker_path = target_dir.join(".git").join(REF_MARKER_FILE);
    let present = tokio::fs::symlink_metadata(&target_dir).await.is_ok();
    if present && !refresh {
        let recorded = tokio::fs::read_to_string(&marker_path).await.ok();
        if recorded.as_deref() == Some(marker.as_str()) {
            if let Some(commit) = head_commit(&target_dir).await {
                return Ok(CloneOutcome {
                    status: CloneStatus::Cached,
                    commit,
                    elapsed: Duration::ZERO,
                });
            }
        }
    }
    if present {
        slot.remove_dir().await.map_err(|e| {
            format!(
                "the cached clone at `{}` has to be replaced but could not be removed ({e}); close the programs that use it and retry",
                display_path(&target_dir)
            )
        })?;
    }
    if let Some(parent) = target_dir.parent() {
        tokio::fs::create_dir_all(parent)
            .await
            .map_err(|e| format!("could not create `{}`: {e}", display_path(parent)))?;
    }

    let started = Instant::now();
    let allowed = deadline.saturating_duration_since(started);
    slot.incomplete = true;
    let sealed = match clone_at_ref(request, &target_dir, depth, deadline).await {
        Ok(()) => seal_clone(request, &target_dir, &marker_path, &marker).await,
        Err(failure) => Err(describe_failure(&failure, request, allowed)),
    };
    let commit = match sealed {
        Ok(commit) => commit,
        Err(reason) => {
            let removed = slot.remove_dir().await;
            slot.incomplete = false;
            return Err(match removed {
                Ok(()) => format!("{reason}. The incomplete clone directory was removed"),
                Err(e) => format!(
                    "{reason}. The incomplete clone directory `{}` could not be removed ({e}); it is replaced on the next attempt",
                    display_path(&target_dir)
                ),
            });
        }
    };
    slot.incomplete = false;
    Ok(CloneOutcome {
        status: if present {
            CloneStatus::Recloned
        } else {
            CloneStatus::Cloned
        },
        commit,
        elapsed: started.elapsed(),
    })
}

struct CapturePlan {
    root_dir: PathBuf,
    workspace: PathBuf,
    target_dir: PathBuf,
    request: RepoRequest,
    clone: CloneOutcome,
    max_files: usize,
    tags: Vec<String>,
    refresh: bool,
}

struct Captured {
    registration: Registration,
    key_files: usize,
    license: Option<String>,
}

fn capture_repository(plan: &CapturePlan) -> Result<Captured, String> {
    let scan_root = helpers::resolve_scan_root(&plan.target_dir, plan.request.subpath.as_deref())
        .map_err(|reason| {
            format!(
                "{reason}. The clone stays cached, so a corrected `subpath` does not download it again"
            )
        })?;
    let metadata = helpers::detect_repo_metadata(&plan.target_dir, &scan_root);
    let skeleton = helpers::scan_code_skeleton(&plan.target_dir, &scan_root, plan.max_files);
    let key = plan.request.key();
    let mut fields: Vec<(&'static str, String)> = vec![
        ("Origin URL", plan.request.parsed.display_url.clone()),
        ("Commit SHA", plan.clone.commit.clone()),
    ];
    if let Some(license) = metadata.license_summary() {
        fields.push(("License", license));
    }
    fields.push((
        "Local cache",
        helpers::relative_display(&plan.target_dir, &plan.workspace),
    ));
    fields.push(("Clone outcome", plan.clone.describe()));
    let default_title = plan.request.parsed.pretty();
    let capture = ReferenceCapture {
        key: &key,
        default_title: &default_title,
        label: plan.request.label.as_deref(),
        fields,
        metadata: &metadata,
        skeleton: &skeleton,
        tags: &plan.tags,
        note: plan.request.note.as_deref(),
    };
    let registration = helpers::register_reference(&plan.root_dir, &capture, plan.refresh)
        .map_err(|e| format!("the repository was scanned but could not be recorded: {e:#}"))?;
    Ok(Captured {
        registration,
        key_files: skeleton.len(),
        license: metadata.license_name.clone(),
    })
}
