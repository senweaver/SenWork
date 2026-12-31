// SPDX-License-Identifier: MIT
// Copyright (c) 2025-2026 SenWeaver
// Licensed under the MIT License.
use super::super::background::registry::{self, BackgroundShellSignal, BgStream};
use super::super::traits::{Tool, ToolResult};
use super::capture::CapturedText;
use super::foreground::{
    CANCELLED_BANNER, ForegroundOutcome, ForegroundRequest, JobWatch, StreamReader,
    spawn_job_watchdog,
};
use super::preflight::ShellPreflight;
use super::process_tree::ProcessTree;
use super::session_state::{self, ShellDialect, ShellSessionState, StateProbe};
use crate::agent::tool_handler::run_meta::{ToolRunMeta, record_tool_run_meta};
use crate::runtime::RuntimeAdapter;
use crate::security::SecurityPolicy;
use crate::security::job_object::JobLimits;
use crate::security::traits::Sandbox;
use async_trait::async_trait;
use serde_json::json;
use std::collections::HashSet;
use std::path::{Path, PathBuf};
use std::sync::Arc;
use std::time::{Duration, Instant};

const DEFAULT_SHELL_TIMEOUT_SECS: u64 = 60;

pub(crate) const MAX_COMMAND_TIMEOUT_SECS: u64 = 30 * 60;

pub(crate) const COMMAND_TIMEOUT_GRACE_SECS: u64 = 30;

const DEFAULT_LLM_OUTPUT_CAP: usize = 32_768;

pub(crate) fn workspace_build_lock_enabled() -> bool {
    crate::util::get_runtime_var("SENWORK_WORKSPACE_BUILD_LOCK")
        .map(|v| {
            let t = v.trim();
            !(t == "0"
                || t.eq_ignore_ascii_case("false")
                || t.eq_ignore_ascii_case("no")
                || t.eq_ignore_ascii_case("off"))
        })
        .unwrap_or(true)
}

pub(crate) fn extract_shell_write_targets(command: &str, dialect: ShellDialect) -> Vec<String> {
    const WRITE_CMDS: &[&str] = &["tee", "cp", "mv", "install", "touch", "truncate"];
    const CMD_WRITE_CMDS: &[&str] = &["copy", "move", "xcopy", "robocopy", "ren", "rename"];
    let cmd_dialect = dialect == ShellDialect::Cmd;
    let mut targets = Vec::new();

    for words in tokenize_shell_segments(command, cmd_dialect) {
        for (i, word) in words.iter().enumerate() {
            if !word.redirect {
                continue;
            }
            let body = word
                .text
                .trim_start_matches(|c: char| c.is_ascii_digit())
                .trim_start_matches('>');
            if body.starts_with('&') {
                continue;
            }
            if !body.is_empty() {
                targets.push(body.to_string());
            } else if let Some(next) = words.get(i + 1).filter(|next| !next.redirect) {
                targets.push(next.text.clone());
            }
        }

        let plain: Vec<&str> = words
            .iter()
            .filter(|word| !word.redirect)
            .map(|word| word.text.as_str())
            .collect();
        let head = plain
            .first()
            .map(|s| {
                let base = s.rsplit(['/', '\\']).next().unwrap_or(s).to_ascii_lowercase();
                base.strip_suffix(".exe").map(str::to_string).unwrap_or(base)
            })
            .unwrap_or_default();
        let windows_write = cmd_dialect && CMD_WRITE_CMDS.contains(&head.as_str());
        if WRITE_CMDS.contains(&head.as_str()) || windows_write {
            let positionals: Vec<&str> = plain
                .iter()
                .skip(1)
                .copied()
                .filter(|arg| {
                    let is_switch =
                        arg.starts_with('-') || (windows_write && arg.starts_with('/'));
                    !is_switch && !arg.contains('=')
                })
                .collect();
            let names_target_dir = plain.iter().any(|arg| {
                *arg == "-t"
                    || arg
                        .strip_prefix("--target-directory")
                        .is_some_and(|rest| rest.is_empty() || rest.starts_with('='))
            });
            match head.as_str() {
                "robocopy" | "xcopy" => {
                    targets.extend(positionals.get(1).map(|dest| (*dest).to_string()));
                }
                "cp" | "install" | "copy" if !names_target_dir => {
                    if positionals.len() >= 2 {
                        targets.extend(positionals.last().map(|dest| (*dest).to_string()));
                    }
                }
                _ => {
                    targets.extend(positionals.iter().map(|arg| (*arg).to_string()));
                    targets.extend(plain.iter().filter_map(|arg| {
                        arg.strip_prefix("--target-directory=").map(str::to_string)
                    }));
                }
            }
        }
        for arg in &plain {
            if let Some(rest) = arg.strip_prefix("of=") {
                if !rest.is_empty() {
                    targets.push(rest.to_string());
                }
            }
        }
    }

    targets
        .into_iter()
        .map(|t| t.trim_matches(|c| c == '"' || c == '\'').to_string())
        .filter(|t| {
            !t.is_empty()
                && t != "/dev/null"
                && !t.eq_ignore_ascii_case("nul")
                && !t.starts_with('$')
                && !t.starts_with('%')
        })
        .collect()
}

struct ShellWord {
    text: String,
    redirect: bool,
}

struct ShellWordBuilder {
    segments: Vec<Vec<ShellWord>>,
    words: Vec<ShellWord>,
    text: String,
    started: bool,
    redirect: bool,
}

impl ShellWordBuilder {
    fn end_word(&mut self) {
        if self.started {
            self.words.push(ShellWord {
                text: std::mem::take(&mut self.text),
                redirect: self.redirect,
            });
        }
        self.text.clear();
        self.started = false;
        self.redirect = false;
    }

    fn end_segment(&mut self) {
        self.end_word();
        if !self.words.is_empty() {
            self.segments.push(std::mem::take(&mut self.words));
        }
    }

    fn open_redirect(&mut self) {
        let continues_operator = self.redirect && self.text.ends_with('>');
        let descriptor_prefix = self.started
            && !self.redirect
            && !self.text.is_empty()
            && self.text.chars().all(|c| c.is_ascii_digit());
        if self.started && !continues_operator && !descriptor_prefix {
            self.end_word();
        }
        self.text.push('>');
        self.started = true;
        self.redirect = true;
    }
}

fn tokenize_shell_segments(command: &str, cmd_dialect: bool) -> Vec<Vec<ShellWord>> {
    let escape = if cmd_dialect { '^' } else { '\\' };
    let mut builder = ShellWordBuilder {
        segments: Vec::new(),
        words: Vec::new(),
        text: String::new(),
        started: false,
        redirect: false,
    };
    let mut quote: Option<char> = None;
    let mut chars = command.chars().peekable();
    while let Some(ch) = chars.next() {
        if let Some(open) = quote {
            if ch == open {
                quote = None;
            } else if open == '"'
                && !cmd_dialect
                && ch == '\\'
                && matches!(chars.peek(), Some('"' | '\\' | '$' | '`'))
            {
                if let Some(next) = chars.next() {
                    builder.text.push(next);
                }
            } else {
                builder.text.push(ch);
            }
            continue;
        }
        if ch == escape {
            if let Some(next) = chars.next() {
                builder.text.push(next);
                builder.started = true;
            }
            continue;
        }
        match ch {
            '"' => {
                quote = Some('"');
                builder.started = true;
            }
            '\'' if !cmd_dialect => {
                quote = Some('\'');
                builder.started = true;
            }
            '\n' | '\r' | ';' | '|' => builder.end_segment(),
            '&' => {
                if builder.redirect && builder.text.ends_with(['>', '<']) {
                    builder.text.push('&');
                } else if !cmd_dialect && chars.peek() == Some(&'>') {
                    builder.end_word();
                    chars.next();
                    builder.open_redirect();
                } else {
                    builder.end_segment();
                }
            }
            '>' => builder.open_redirect(),
            c if c.is_whitespace() => builder.end_word(),
            c => {
                builder.text.push(c);
                builder.started = true;
            }
        }
    }
    builder.end_segment();
    builder.segments
}

pub(crate) fn command_is_build_like(command: &str) -> bool {
    let lower = command.to_ascii_lowercase();
    const NEEDLES: &[&str] = &[
        "cargo build",
        "cargo test",
        "cargo run",
        "cargo check",
        "cargo clippy",
        "cargo fix",
        "npm install",
        "npm ci",
        "npm run build",
        "pnpm install",
        "pnpm build",
        "yarn install",
        "yarn build",
        "bun install",
        "bun run build",
        "go build",
        "go test",
        "make",
        "cmake --build",
        "gradle",
        "mvn ",
        "pip install",
        "git checkout",
        "git merge",
        "git rebase",
        "git pull",
        "git reset",
        "git stash",
    ];
    NEEDLES.iter().any(|n| lower.contains(n))
}

#[cfg(not(target_os = "windows"))]
const SAFE_ENV_VARS: &[&str] = &[
    "PATH", "HOME", "TERM", "LANG", "LC_ALL", "LC_CTYPE", "USER", "SHELL", "TMPDIR",
];

#[cfg(target_os = "windows")]
const SAFE_ENV_VARS: &[&str] = &[
    "PATH",
    "PATHEXT",
    "HOME",
    "USERPROFILE",
    "HOMEDRIVE",
    "HOMEPATH",
    "SYSTEMROOT",
    "SYSTEMDRIVE",
    "WINDIR",
    "COMSPEC",
    "TEMP",
    "TMP",
    "TERM",
    "LANG",
    "USERNAME",
    "APPDATA",
    "LOCALAPPDATA",
    "PROGRAMDATA",
    "PROGRAMFILES",
    "PROCESSOR_ARCHITECTURE",
    "NUMBER_OF_PROCESSORS",
];

pub struct ShellTool {
    security: Arc<SecurityPolicy>,
    runtime: Arc<dyn RuntimeAdapter>,
    sandbox: Arc<dyn Sandbox>,
    timeout_secs: u64,

    job_limits: Option<JobLimits>,
}

impl ShellTool {
    pub fn new(security: Arc<SecurityPolicy>, runtime: Arc<dyn RuntimeAdapter>) -> Self {
        Self {
            security,
            runtime,
            sandbox: Arc::new(crate::security::NoopSandbox),
            timeout_secs: DEFAULT_SHELL_TIMEOUT_SECS,
            job_limits: None,
        }
    }

    pub fn new_with_sandbox(
        security: Arc<SecurityPolicy>,
        runtime: Arc<dyn RuntimeAdapter>,
        sandbox: Arc<dyn Sandbox>,
    ) -> Self {
        let job_limits = if sandbox.name() == "windows-job-object" {
            Some(JobLimits::default())
        } else {
            None
        };
        Self {
            security,
            runtime,
            sandbox,
            timeout_secs: DEFAULT_SHELL_TIMEOUT_SECS,
            job_limits,
        }
    }

    pub fn with_timeout_secs(mut self, secs: u64) -> Self {
        self.timeout_secs = secs;
        self
    }

    pub fn with_job_limits(mut self, limits: Option<JobLimits>) -> Self {
        self.job_limits = limits;
        self
    }

    pub fn with_resource_limits(
        self,
        resources: &crate::config::schema::ResourceLimitsConfig,
    ) -> Self {
        let merged = self
            .job_limits
            .map(|limits| limits.with_resource_overrides(resources));
        self.with_job_limits(merged)
    }

    fn default_timeout_secs(&self) -> u64 {
        if self.timeout_secs == 0 {
            DEFAULT_SHELL_TIMEOUT_SECS
        } else {
            self.timeout_secs
        }
    }

    fn max_timeout_secs(&self) -> u64 {
        MAX_COMMAND_TIMEOUT_SECS.max(self.default_timeout_secs())
    }
}

fn is_valid_env_var_name(name: &str) -> bool {
    let mut chars = name.chars();
    match chars.next() {
        Some(first) if first.is_ascii_alphabetic() || first == '_' => {}
        _ => return false,
    }
    chars.all(|ch| ch.is_ascii_alphanumeric() || ch == '_')
}

pub(crate) fn is_sensitive_env_var(name: &str) -> bool {
    let upper = name.to_ascii_uppercase();
    const NEEDLES: &[&str] = &[
        "API_KEY",
        "APIKEY",
        "SECRET",
        "TOKEN",
        "PASSWORD",
        "PASSWD",
        "CREDENTIAL",
        "PRIVATE_KEY",
        "PRIVATEKEY",
        "ACCESS_KEY",
        "SESSION_KEY",
        "BEARER",
        "OPENAI",
        "ANTHROPIC",
        "GEMINI",
        "CLAUDE",
        "AWS_SECRET",
        "AWS_SESSION",
        "GITHUB_TOKEN",
        "GH_TOKEN",
        "SENAGENTOS",
    ];
    NEEDLES.iter().any(|n| upper.contains(n))
}

const MIRROR_MAX_LINES_PER_STREAM: usize = 2048;

pub(crate) fn emit_mirror_chunks(id: &str, body: &str, stream: BgStream, session_id: Option<&str>) {
    if body.is_empty() {
        return;
    }
    let sid_owned = session_id.map(|s| s.to_string());
    for (count, line) in body.split_inclusive('\n').enumerate() {
        if count >= MIRROR_MAX_LINES_PER_STREAM {
            registry::publish(BackgroundShellSignal::Chunk {
                id: id.to_string(),
                stream,
                line: "... [mirror output truncated; agent still sees full result]\n".to_string(),
                session_id: sid_owned.clone(),
            });
            break;
        }
        registry::publish(BackgroundShellSignal::Chunk {
            id: id.to_string(),
            stream,
            line: line.to_string(),
            session_id: sid_owned.clone(),
        });
    }
}

pub(crate) fn collect_allowed_shell_env_vars(security: &SecurityPolicy) -> Vec<String> {
    let mut out = Vec::new();
    let mut seen = HashSet::new();
    for key in SAFE_ENV_VARS
        .iter()
        .copied()
        .chain(security.shell_env_passthrough.iter().map(|s| s.as_str()))
    {
        let candidate = key.trim();
        if candidate.is_empty() || !is_valid_env_var_name(candidate) {
            continue;
        }
        if seen.insert(candidate.to_string()) {
            out.push(candidate.to_string());
        }
    }
    out
}

pub(crate) fn validate_shell_write_targets(targets: &[String], cwd: &Path) -> Option<String> {
    for target in targets {
        let resolved = if Path::new(target).is_absolute() {
            PathBuf::from(target)
        } else {
            cwd.join(target)
        };
        if !crate::security::sandbox::sandbox_allows_path(&resolved) {
            return Some(format!(
                "Shell write target '{target}' is outside the sandbox workspace \
                 confinement. Add it to [autonomy].allowed_roots, or disable \
                 [security.sandbox].confine_filesystem to permit it."
            ));
        }
    }
    None
}

pub(crate) fn collect_isolated_shell_env(security: &SecurityPolicy) -> Vec<(String, String)> {
    let mut out: Vec<(String, String)> = Vec::new();
    if security.should_filter_shell_env() {
        for var in collect_allowed_shell_env_vars(security) {
            if let Ok(val) = std::env::var(&var) {
                out.push((var, val));
            }
        }
    } else {
        let passthrough: HashSet<&str> = security
            .shell_env_passthrough
            .iter()
            .map(|s| s.as_str())
            .collect();
        for (key_os, value_os) in std::env::vars_os() {
            let (Some(key), Some(value)) = (key_os.to_str(), value_os.to_str()) else {
                continue;
            };
            if is_sensitive_env_var(key) && !passthrough.contains(key) {
                continue;
            }
            out.push((key.to_string(), value.to_string()));
        }
    }
    for (k, v) in crate::python_env::activation_env(&security.workspace_dir()) {
        out.retain(|(existing, _)| existing != &k);
        out.push((k, v));
    }
    out.retain(|(k, _)| k != "PYTHONHOME");
    out
}

pub(crate) fn prepare_isolated_command(
    cmd: &mut tokio::process::Command,
    sandbox: &dyn Sandbox,
    base_env: &[(String, String)],
) -> std::io::Result<()> {
    sandbox.wrap_command(cmd.as_std_mut())?;
    cmd.env_clear();
    for (k, v) in base_env {
        cmd.env(k, v);
    }
    cmd.stdout(std::process::Stdio::piped());
    cmd.stderr(std::process::Stdio::piped());
    cmd.stdin(std::process::Stdio::null());
    cmd.kill_on_drop(true);
    #[cfg(unix)]
    {
        cmd.process_group(0);
    }
    Ok(())
}

pub(crate) fn short_id(prefix: &str) -> String {
    let raw = uuid::Uuid::new_v4().as_simple().to_string();
    format!("{prefix}-{}", &raw[..8])
}

pub(crate) fn not_executed(reason: impl Into<String>) -> ToolResult {
    ToolResult {
        success: false,
        output: String::new(),
        error: Some(reason.into()),
    }
}

pub(crate) fn display_path(path: &Path) -> String {
    crate::util::strip_verbatim_prefix(path.to_path_buf())
        .to_string_lossy()
        .into_owned()
}

pub(crate) struct WorkingDir {
    pub(crate) path: PathBuf,
    pub(crate) explicit: bool,
    pub(crate) note: Option<String>,
}

pub(crate) async fn resolve_working_dir(
    security: &SecurityPolicy,
    workspace: &Path,
    explicit: Option<&str>,
    session_cwd: Option<&Path>,
    parameter: &str,
) -> Result<WorkingDir, String> {
    if let Some(raw) = explicit {
        let full_dir = security.resolve_tool_path(raw);
        let resolved = tokio::fs::canonicalize(&full_dir)
            .await
            .map_err(|e| format!("Invalid {parameter} '{raw}': {e}"))?;
        if !resolved.is_dir() {
            return Err(format!("{parameter} is not a directory: {raw}"));
        }
        if !security.is_resolved_path_allowed(&resolved) {
            return Err(security.resolved_path_violation_message(&resolved));
        }
        return Ok(WorkingDir {
            path: crate::util::strip_verbatim_prefix(resolved),
            explicit: true,
            note: None,
        });
    }
    let mut note = None;
    if let Some(cwd) = session_cwd {
        match tokio::fs::canonicalize(cwd).await {
            Ok(resolved) if resolved.is_dir() && security.is_resolved_path_allowed(&resolved) => {
                return Ok(WorkingDir {
                    path: crate::util::strip_verbatim_prefix(resolved),
                    explicit: false,
                    note: None,
                });
            }
            _ => {
                note = Some(format!(
                    "[the session working directory {} no longer exists or is no longer allowed; this command ran in the workspace root]",
                    cwd.display()
                ));
            }
        }
    }
    if !workspace.is_dir() {
        return Err(format!(
            "The workspace directory {} does not exist or is not a directory.",
            workspace.display()
        ));
    }
    Ok(WorkingDir {
        path: workspace.to_path_buf(),
        explicit: false,
        note,
    })
}

pub(crate) fn clamp_timeout(
    requested: Option<Duration>,
    default: Duration,
    max: Duration,
    call_started: Instant,
    parameter: &str,
    requested_display: &str,
) -> (Duration, Option<String>) {
    let mut note = None;
    let mut wanted = requested.filter(|d| !d.is_zero()).unwrap_or(default);
    if wanted > max {
        note = Some(format!(
            "[{parameter} {requested_display} exceeds the maximum; clamped to {}s]",
            max.as_secs()
        ));
        wanted = max;
    }
    let remaining = max
        .saturating_sub(call_started.elapsed())
        .max(Duration::from_secs(1));
    (wanted.min(remaining), note)
}

#[derive(Debug, Clone)]
pub(crate) enum RunStatus {
    Exited(i32),
    #[cfg(unix)]
    Signaled(i32),
    TimedOut(u64),
    Cancelled,
    Lost(String),
}

impl RunStatus {
    pub(crate) fn from_exit(status: &std::process::ExitStatus, reported: Option<i32>) -> Self {
        if let Some(code) = reported {
            return Self::Exited(code);
        }
        if let Some(code) = status.code() {
            return Self::Exited(code);
        }
        #[cfg(unix)]
        {
            use std::os::unix::process::ExitStatusExt;
            if let Some(signal) = status.signal() {
                return Self::Signaled(signal);
            }
        }
        Self::Exited(-1)
    }

    pub(crate) fn exit_code(&self) -> Option<i32> {
        match self {
            Self::Exited(code) => Some(*code),
            _ => None,
        }
    }

    fn succeeded(&self) -> bool {
        matches!(self, Self::Exited(0))
    }

    fn status_line(&self) -> String {
        match self {
            Self::Exited(code) => format!("exit code: {code}"),
            #[cfg(unix)]
            Self::Signaled(signal) => format!("killed (signal {signal})"),
            Self::TimedOut(secs) => format!("timed out after {secs}s"),
            Self::Cancelled => "killed (cancelled by user)".to_string(),
            Self::Lost(reason) => format!("killed ({reason})"),
        }
    }
}

pub(crate) struct CommandReport<'a> {
    pub(crate) command: &'a str,
    pub(crate) dialect: ShellDialect,
    pub(crate) stdout: CapturedText,
    pub(crate) stderr: CapturedText,
    pub(crate) status: RunStatus,
    pub(crate) compact: bool,
    pub(crate) notes: Vec<String>,
    pub(crate) cwd_line: Option<String>,
    pub(crate) final_cwd: String,
    pub(crate) duration: Duration,
}

const ARCHIVE_MAX_BYTES: usize = 8 * 1024 * 1024 - 1024;

struct ArchivedOutput {
    marker: String,
    reference: Option<String>,
}

fn full_output_text(stdout: &str, stderr: &str) -> String {
    let out = stdout.trim_end_matches(['\n', '\r']);
    let err = stderr.trim_end_matches(['\n', '\r']);
    let mut text = String::with_capacity(out.len() + err.len() + 16);
    if !out.trim().is_empty() {
        text.push_str(out);
    }
    if !err.trim().is_empty() {
        if !text.is_empty() {
            text.push('\n');
        }
        text.push_str("stderr:\n");
        text.push_str(err);
    }
    text
}

fn archive_full_output(stdout: &str, stderr: &str) -> ArchivedOutput {
    let full = crate::agent::profile::pii_sanitize::scrub_credentials(&full_output_text(
        stdout, stderr,
    ));
    let total_chars = full.chars().count();
    let slice = crate::util::truncate_str_bytes(&full, ARCHIVE_MAX_BYTES);
    let Some(id) = crate::agent::history::blob_store::put(slice) else {
        return ArchivedOutput {
            marker: format!(
                "[Output truncated: {total_chars} chars in total; the omitted parts could not be archived. Re-run the tool with narrower arguments to see them.]"
            ),
            reference: None,
        };
    };
    let archived_chars = if slice.len() == full.len() {
        total_chars
    } else {
        slice.chars().count()
    };
    let marker = if archived_chars < total_chars {
        format!(
            "[Output truncated: {total_chars} chars in total. The first {archived_chars} chars are archived as blob {id}; call tool_result_expand with id=\"{id}\" (page with offset_chars) to read the omitted parts.]"
        )
    } else {
        format!(
            "[Output truncated: {total_chars} chars in total. Full output archived as blob {id}; call tool_result_expand with id=\"{id}\" (page with offset_chars) to read the omitted parts.]"
        )
    };
    let reference = crate::agent::history::blob_store::path_for(&id)
        .map(|path| display_path(&path))
        .unwrap_or(id);
    ArchivedOutput {
        marker,
        reference: Some(reference),
    }
}

fn format_duration(duration: Duration) -> String {
    format!("{:.1}s", duration.as_secs_f64())
}

fn clip_hint(dialect: ShellDialect) -> &'static str {
    match dialect {
        ShellDialect::Cmd => {
            "[output clipped to fit the context window: narrow it with `findstr`, or redirect it to a file inside the workspace and read the relevant part with the `file_read` tool]"
        }
        ShellDialect::Posix => {
            "[output clipped to fit the context window: narrow it with `grep`, `head` or `tail`, or redirect it to a file inside the workspace and read the relevant part with the `file_read` tool]"
        }
        ShellDialect::PowerShell => {
            "[output clipped to fit the context window: narrow it with `Select-String` or `Select-Object -First/-Last`, or redirect it to a file inside the workspace and read the relevant part with the `file_read` tool]"
        }
    }
}

impl CommandReport<'_> {
    pub(crate) fn finish(self) -> ToolResult {
        let CommandReport {
            command,
            dialect,
            stdout,
            stderr,
            status,
            compact,
            mut notes,
            cwd_line,
            final_cwd,
            duration,
        } = self;
        let mut truncated = stdout.truncated() || stderr.truncated();
        let compaction_code = status.exit_code().unwrap_or(-1);
        let compacted = (compact && crate::token_saver::is_enabled()).then(|| {
            let ctx = crate::token_saver::global();
            crate::token_saver::compact_command_output(
                command,
                &stdout.text,
                &stderr.text,
                compaction_code,
                &ctx,
            )
        });
        let (out_source, err_source, tee_path) = match compacted.as_ref() {
            Some(compacted) => (
                compacted.stdout.as_str(),
                compacted.stderr.as_str(),
                compacted.tee_path.clone(),
            ),
            None => (stdout.text.as_str(), stderr.text.as_str(), None),
        };

        let out_cut = crate::util::truncate_head_tail(out_source, DEFAULT_LLM_OUTPUT_CAP, 25);
        if out_cut.is_some() {
            tracing::debug!(
                target: "shell.output_truncated",
                command = %command,
                total_bytes = out_source.len(),
                "shell stdout exceeded the model-facing cap"
            );
        }
        let err_cut = crate::util::truncate_head_tail(err_source, DEFAULT_LLM_OUTPUT_CAP, 25);
        if err_cut.is_some() {
            tracing::debug!(
                target: "shell.output_truncated",
                command = %command,
                total_bytes = err_source.len(),
                "shell stderr exceeded the model-facing cap"
            );
        }
        let clipped = out_cut.is_some() || err_cut.is_some();
        truncated |= clipped;
        let mut full_output_ref = tee_path.map(|p| p.to_string_lossy().into_owned());
        if clipped {
            let archived = archive_full_output(&stdout.text, &stderr.text);
            notes.push(archived.marker);
            notes.push(clip_hint(dialect).to_string());
            if archived.reference.is_some() {
                full_output_ref = archived.reference;
            }
        }
        let out_text = out_cut.as_deref().unwrap_or(out_source);
        let err_text = err_cut.as_deref().unwrap_or(err_source);
        if matches!(status, RunStatus::Cancelled) {
            notes.push("[command cancelled by user]".to_string());
            notes.push(CANCELLED_BANNER.to_string());
        }

        let mut body = String::new();
        let out_trimmed = out_text.trim_end_matches(['\n', '\r']);
        if !out_trimmed.trim().is_empty() {
            body.push_str(out_trimmed);
        }
        let err_trimmed = err_text.trim_end_matches(['\n', '\r']);
        if !err_trimmed.trim().is_empty() {
            if !body.is_empty() {
                body.push('\n');
            }
            body.push_str("stderr:\n");
            body.push_str(err_trimmed);
        }
        for note in &notes {
            if !body.is_empty() {
                body.push('\n');
            }
            body.push_str(note);
        }
        if !body.is_empty() {
            body.push('\n');
        }
        body.push_str("duration: ");
        body.push_str(&format_duration(duration));
        if let Some(cwd) = &cwd_line {
            body.push_str("\ncwd: ");
            body.push_str(cwd);
        }
        let status_line = status.status_line();
        body.push('\n');
        body.push_str(&status_line);

        record_tool_run_meta(ToolRunMeta {
            exit_code: status.exit_code(),
            duration_ms: Some(duration.as_millis().min(u128::from(u64::MAX)) as u64),
            truncated,
            full_output_ref,
            cwd: Some(final_cwd),
            timed_out: Some(matches!(status, RunStatus::TimedOut(_))),
        });

        let success = status.succeeded() || matches!(status, RunStatus::Cancelled);
        ToolResult {
            success,
            output: body,
            error: (!success).then_some(status_line),
        }
    }
}

pub(crate) fn publish_exit(
    id: &str,
    started: Instant,
    exit_code: Option<i32>,
    session_id: Option<&str>,
) {
    registry::publish(BackgroundShellSignal::Exited {
        id: id.to_string(),
        elapsed_secs: started.elapsed().as_secs(),
        exit_code,
        session_id: session_id.map(str::to_string),
    });
}

pub(crate) fn background_handoff_message(id: &str, waited_ms: u128, preview: &str) -> String {
    let mut msg = format!(
        "Command still running after {waited_ms}ms; moved to background as '{id}'. \
         Wait for it with background_wait(id=\"{id}\") instead of polling background_status \
         in a loop. Read its output with background_logs(id=\"{id}\") or stop it with \
         background_kill."
    );
    if !preview.trim().is_empty() {
        msg.push_str("\n\n--- output so far ---\n");
        msg.push_str(preview);
    }
    msg
}

pub(crate) struct ShellRun<'a> {
    pub(crate) command: &'a str,
    pub(crate) dialect: ShellDialect,
    pub(crate) location: WorkingDir,
    pub(crate) workspace: PathBuf,
    pub(crate) session_id: Option<String>,
    pub(crate) session: Option<ShellSessionState>,
    pub(crate) base_env: Vec<(String, String)>,
    pub(crate) notes: Vec<String>,
    pub(crate) compact: bool,
    pub(crate) timeout: Duration,
}

impl ShellRun<'_> {
    fn session_cwd_line(&self, cwd: Option<&Path>) -> Option<String> {
        if self.session.is_none() {
            return None;
        }
        cwd.filter(|c| !session_state::same_dir(c, &self.workspace))
            .map(display_path)
    }
}

pub(crate) struct ForegroundLaunch<'a> {
    pub(crate) security: &'a SecurityPolicy,
    pub(crate) job_limits: Option<JobLimits>,
    pub(crate) preflight: ShellPreflight,
    pub(crate) block_until: Option<Duration>,
    pub(crate) probe: Option<StateProbe>,
    pub(crate) mirror_prefix: &'a str,
}

pub(crate) async fn launch_foreground(
    cmd: tokio::process::Command,
    run: ShellRun<'_>,
    launch: ForegroundLaunch<'_>,
) -> ToolResult {
    let ForegroundLaunch {
        security,
        job_limits,
        preflight,
        block_until,
        probe,
        mirror_prefix,
    } = launch;
    let mirror_id = short_id(mirror_prefix);
    registry::publish(BackgroundShellSignal::Spawned {
        id: mirror_id.clone(),
        command: run.command.to_string(),
        session_id: run.session_id.clone(),
    });
    let started = Instant::now();
    let (tree, child) = match ProcessTree::spawn(cmd, job_limits).await {
        Ok(pair) => pair,
        Err(e) => {
            let error_text = format!("Failed to execute command: {e}");
            emit_mirror_chunks(
                &mirror_id,
                &format!("{error_text}\n"),
                BgStream::Stderr,
                run.session_id.as_deref(),
            );
            publish_exit(&mirror_id, started, None, run.session_id.as_deref());
            return not_executed(error_text);
        }
    };

    let outcome = super::foreground::run_foreground(ForegroundRequest {
        child,
        tree,
        preflight: Some(preflight),
        mirror_id: &mirror_id,
        session_id: run.session_id.as_deref(),
        started,
        timeout: run.timeout,
        block_until,
        command_text: run.command,
        scanner: probe.as_ref().map(StateProbe::scanner),
    })
    .await;

    finish_foreground(security, run, outcome, &mirror_id, started, block_until).await
}

async fn spawn_background(
    cmd: tokio::process::Command,
    run: ShellRun<'_>,
    job_limits: Option<JobLimits>,
    preflight: ShellPreflight,
) -> ToolResult {
    let (tree, mut child) = match ProcessTree::spawn(cmd, job_limits).await {
        Ok(pair) => pair,
        Err(e) => return not_executed(format!("Failed to spawn background command: {e}")),
    };

    let id = short_id("bg");
    let (kill_tx, kill_rx) = tokio::sync::oneshot::channel::<()>();
    registry::register(
        id.clone(),
        run.command.to_string(),
        kill_tx,
        run.session_id.clone(),
    );
    let stdout = StreamReader::spawn(
        child.stdout.take(),
        id.clone(),
        BgStream::Stdout,
        run.session_id.clone(),
        None,
        false,
        "tools.shell.bg.stdout",
    );
    let stderr = StreamReader::spawn(
        child.stderr.take(),
        id.clone(),
        BgStream::Stderr,
        run.session_id.clone(),
        None,
        false,
        "tools.shell.bg.stderr",
    );
    let max_lifetime = crate::util::get_runtime_var("SEN_BACKGROUND_SHELL_MAX_SECS")
        .and_then(|v| v.trim().parse::<u64>().ok())
        .filter(|v| *v > 0)
        .map(Duration::from_secs);
    spawn_job_watchdog(JobWatch {
        id: id.clone(),
        child,
        tree,
        stdout,
        stderr,
        preflight: Some(preflight),
        kill_rx,
        started: Instant::now(),
        session_id: run.session_id.clone(),
        max_lifetime,
    });

    let ran_in = display_path(&run.location.path);
    record_tool_run_meta(ToolRunMeta {
        cwd: Some(ran_in.clone()),
        ..ToolRunMeta::default()
    });
    let mut output = format!(
        "[background-shell:{id}] command started in {ran_in}\n$ {}\n\
         Wait for it with background_wait (id: \"{id}\") instead of polling background_status in a loop. \
         Read its output with background_logs and stop it with background_kill.",
        run.command
    );
    for note in &run.notes {
        output.push('\n');
        output.push_str(note);
    }
    ToolResult {
        success: true,
        output,
        error: None,
    }
}

#[async_trait]
impl Tool for ShellTool {
    fn name(&self) -> &str {
        "shell"
    }

    fn description(&self) -> &str {
        #[cfg(target_os = "windows")]
        {
            concat!(
                "Execute a command through `cmd.exe /S /C` (Windows CMD syntax, NOT bash) and return its stdout, ",
                "a `stderr:` section, a `duration:` line and a final `exit code:` line. The working directory and environment variables ",
                "persist across calls in this chat session like a terminal: `cd sub` and `set NAME=value` carry over ",
                "to later commands; pass `reset_session: true` to start fresh in the workspace root, or `working_dir` ",
                "to run a single command in another directory without moving the session. Unix utilities like `grep`, ",
                "`head`, `tail`, `wc`, `sed`, `awk`, `cat`, `ls` are NOT available and fail with 'not recognized as an ",
                "internal or external command': use the `content_search` tool to search file contents, the `file_read` ",
                "tool to read files, the CMD commands `dir`, `type`, `findstr`, `where`, `more`, `fc`, `tree`, or the ",
                "`powershell` tool. Under the default command policy `%NAME%` expansion, a single `&` and programs ",
                "outside the allowlist are refused: write literal values, quote with double quotes (single quotes are ",
                "not quotes in CMD) and chain with `&&`. stdin is closed, so interactive prompts receive end-of-file: pass non-interactive ",
                "flags such as `--yes`. Default timeout 60s, raise it with `timeout_ms` (max 1800000); on timeout or ",
                "cancellation the whole process tree is killed. Very long output keeps its beginning and its end; the ",
                "full output is archived and the truncation marker names the blob id to pass to `tool_result_expand`. ",
                "**For long-running processes** (dev servers such as `vite`, `next dev`, `npm run dev`, ",
                "`python -m http.server`, or watchers such as `cargo watch`) set `background: true`: it returns a ",
                "`bg-<id>` handle immediately so you can keep working (for example open the `browser`), then use ",
                "background_wait, background_logs and background_kill. Without it the timeout kills the server and the ",
                "browser gets `ERR_CONNECTION_REFUSED`; processes a foreground command leaves running while still ",
                "attached to its output are terminated when it returns."
            )
        }
        #[cfg(not(target_os = "windows"))]
        {
            concat!(
                "Execute a command through `sh -c` and return its stdout, a `stderr:` section, a `duration:` line and a ",
                "final `exit code:` line. The working directory and exported environment variables persist across calls in this chat ",
                "session like a terminal: `cd sub` and `export NAME=value` carry over to later commands; pass ",
                "`reset_session: true` to start fresh in the workspace root, or `working_dir` to run a single command ",
                "in another directory without moving the session. Prefer the `content_search` tool to search file ",
                "contents and the `file_read` tool to read files. Under the default command policy `$NAME` / `$(...)` ",
                "expansion, backticks, a single `&` and programs outside the allowlist are refused: write literal ",
                "values and chain with `&&`. stdin is closed, so interactive prompts receive ",
                "end-of-file: pass non-interactive flags such as `--yes`. Default timeout 60s, raise it with ",
                "`timeout_ms` (max 1800000); on timeout or cancellation the whole process group is killed. Very long ",
                "output keeps its beginning and its end; the full output is archived and the truncation marker names the ",
                "blob id to pass to `tool_result_expand`. **For long-running processes** (dev servers such as `vite`, ",
                "`next dev`, `npm run dev`, `python -m http.server`, or watchers such as `cargo watch`, `tail -f`) set ",
                "`background: true`: it returns a `bg-<id>` handle immediately so you can keep working (for example ",
                "open the `browser`), then use background_wait, background_logs and background_kill. Without it the ",
                "timeout kills the server and the browser gets `ERR_CONNECTION_REFUSED`; processes a foreground ",
                "command leaves running while still attached to its output are terminated when it returns."
            )
        }
    }

    fn parameters_schema(&self) -> serde_json::Value {
        let command_desc = if cfg!(target_os = "windows") {
            "The command to execute (runs via cmd.exe; use Windows CMD syntax, not Unix tools like grep/head/tail)"
        } else {
            "The shell command to execute (runs via sh -c)"
        };
        json!({
            "type": "object",
            "properties": {
                "command": {
                    "type": "string",
                    "description": command_desc
                },
                "timeout_ms": {
                    "type": "integer",
                    "description": format!(
                        "Timeout in milliseconds (default {}000, maximum {}000). The whole process tree is killed when it elapses.",
                        self.default_timeout_secs(),
                        self.max_timeout_secs()
                    )
                },
                "block_until_ms": {
                    "type": "integer",
                    "description": "Run in the foreground for at most this many ms; if the command has not finished by then it is moved to the background and a handle is returned so you can keep working. Wait with background_wait (not a tight background_status loop); use background_logs for output. Use for commands that may be long-running (dev servers, watchers, builds) without committing to background: true up front."
                },
                "compact": {
                    "type": "boolean",
                    "description": "Enable token-saver output compaction. Defaults to true. Set false to receive the raw, uncompacted command output (still subject to the 32KB per-stream cap that keeps the beginning and the end).",
                    "default": true
                },
                "background": {
                    "type": "boolean",
                    "description": "When true, start the command in the background and return immediately with a 'bg-<id>' handle. It starts in the session working directory with the session environment. The GUI shows live stdout/stderr and you can issue further tool calls in parallel. Use for long-running servers and watchers like `cargo watch`, `ping`, dev servers.",
                    "default": false
                },
                "pty": {
                    "type": "boolean",
                    "description": "Run the command inside a pseudo-terminal (ConPTY on Windows). Use for programs that need a TTY (progress bars, programs that refuse piped stdio). Foreground only; combined stdout/stderr is returned with ANSI codes stripped. Directory and environment changes made by a pty command are not carried over to the session.",
                    "default": false
                },
                "working_dir": {
                    "type": "string",
                    "description": "Run this command in the given directory (absolute, or relative to the workspace root) instead of the session working directory. Prefer this over chaining 'cd <dir> && <command>' when the directory change should not persist."
                },
                "reset_session": {
                    "type": "boolean",
                    "description": "Clear the persisted working directory and environment of this chat session before running, so the command starts in the workspace root with the default environment.",
                    "default": false
                }
            },
            "required": ["command"]
        })
    }

    fn effect(&self) -> crate::tools::ToolEffect {
        crate::tools::ToolEffect::ExecutesCommands
    }

    fn timeout_secs(&self) -> Option<u64> {
        Some(self.max_timeout_secs() + COMMAND_TIMEOUT_GRACE_SECS)
    }

    async fn execute(&self, args: serde_json::Value) -> anyhow::Result<ToolResult> {
        let call_started = Instant::now();
        let command = args
            .get("command")
            .and_then(|v| v.as_str())
            .ok_or_else(|| anyhow::anyhow!("Missing 'command' parameter"))?;

        if command.trim().is_empty() {
            return Ok(not_executed(
                "The 'command' parameter is empty. Provide the exact shell command to run.",
            ));
        }

        let flag = |name: &str| args.get(name).and_then(|v| v.as_bool()).unwrap_or(false);
        let background = flag("background");
        let want_pty = flag("pty") && !background;
        let compact = args
            .get("compact")
            .and_then(|v| v.as_bool())
            .unwrap_or(true);

        if want_pty {
            #[cfg(feature = "pty")]
            {
                let sandbox_name = self.sandbox.name();
                if sandbox_name != "none" && sandbox_name != "windows-job-object" {
                    return Ok(not_executed(format!(
                        "pty mode cannot run under the '{sandbox_name}' sandbox (the PTY child cannot be wrapped); rerun without pty:true"
                    )));
                }
            }
            #[cfg(not(feature = "pty"))]
            {
                return Ok(not_executed(
                    "this build was compiled without the `pty` feature; rebuild with `--features pty` or omit pty:true",
                ));
            }
        }

        let native = self.runtime.name() == "native";
        let session_id = session_state::current_session_id();
        if flag("reset_session") {
            if let Some(sid) = session_id.as_deref() {
                session_state::remove_session_state(sid);
            }
        }
        let session = match (session_id.as_deref(), native) {
            (Some(sid), true) => Some(session_state::load(sid)),
            _ => None,
        };

        let workspace = crate::util::strip_verbatim_prefix(self.security.workspace_dir());
        let explicit = args
            .get("working_dir")
            .and_then(|v| v.as_str())
            .map(str::trim)
            .filter(|s| !s.is_empty());
        let location = match resolve_working_dir(
            &self.security,
            &workspace,
            explicit,
            session.as_ref().and_then(|s| s.cwd.as_deref()),
            "working_dir",
        )
        .await
        {
            Ok(loc) => loc,
            Err(reason) => return Ok(not_executed(reason)),
        };

        let dialect = ShellDialect::host_shell();
        let preflight = match crate::tools::shell::preflight::acquire_shell_execution_clearance(
            &self.security,
            command,
            dialect,
            &location.path,
        )
        .await
        {
            Ok(guards) => guards,
            Err(result) => return Ok(result),
        };

        let requested_ms = args.get("timeout_ms").and_then(|v| v.as_u64());
        let (timeout, timeout_note) = clamp_timeout(
            requested_ms.map(Duration::from_millis),
            Duration::from_secs(self.default_timeout_secs()),
            Duration::from_secs(self.max_timeout_secs()),
            call_started,
            "timeout_ms",
            &requested_ms.map(|ms| ms.to_string()).unwrap_or_default(),
        );

        let mut notes: Vec<String> = Vec::new();
        notes.extend(timeout_note);
        notes.extend(location.note.clone());

        let run = ShellRun {
            command,
            dialect,
            location,
            workspace,
            session_id,
            session,
            base_env: collect_isolated_shell_env(&self.security),
            notes,
            compact,
            timeout,
        };

        #[cfg(feature = "pty")]
        {
            if want_pty {
                return Ok(run_in_pty(run, preflight).await);
            }
        }

        let probe = (native && run.session_id.is_some() && !background).then(StateProbe::new);
        let wrapped = probe.as_ref().and_then(|p| p.wrap(dialect, command));
        let probe = probe.filter(|_| wrapped.is_some());
        let shell_text = wrapped.as_deref().unwrap_or(command);

        let mut cmd = match self
            .runtime
            .build_shell_command(shell_text, &run.location.path)
        {
            Ok(cmd) => cmd,
            Err(e) => {
                return Ok(not_executed(format!(
                    "Failed to build runtime command: {e}"
                )));
            }
        };
        if let Err(e) = prepare_isolated_command(&mut cmd, self.sandbox.as_ref(), &run.base_env) {
            return Ok(not_executed(format!("Sandbox error: {e}")));
        }
        if let Some(state) = run.session.as_ref() {
            state.apply_to_command(&mut cmd);
        }

        if background {
            return Ok(spawn_background(cmd, run, self.job_limits, preflight).await);
        }

        let block_until = args
            .get("block_until_ms")
            .and_then(|v| v.as_u64())
            .filter(|ms| *ms > 0)
            .map(Duration::from_millis);

        Ok(launch_foreground(
            cmd,
            run,
            ForegroundLaunch {
                security: &self.security,
                job_limits: self.job_limits,
                preflight,
                block_until,
                probe,
                mirror_prefix: "sync",
            },
        )
        .await)
    }
}

async fn finish_foreground(
    security: &SecurityPolicy,
    run: ShellRun<'_>,
    outcome: ForegroundOutcome,
    mirror_id: &str,
    started: Instant,
    block_until: Option<Duration>,
) -> ToolResult {
    let ran_in = display_path(&run.location.path);
    let dialect = run.dialect;
    let mut notes = run.notes.clone();
    let previous_cwd = run.session.as_ref().and_then(|s| s.cwd.clone());
    let (stdout, stderr, status) = match outcome {
        ForegroundOutcome::Backgrounded { preview } => {
            record_tool_run_meta(ToolRunMeta {
                cwd: Some(ran_in),
                ..ToolRunMeta::default()
            });
            let waited = block_until.map(|d| d.as_millis()).unwrap_or(0);
            return ToolResult {
                success: true,
                output: background_handoff_message(mirror_id, waited, &preview),
                error: None,
            };
        }
        ForegroundOutcome::Exited {
            status,
            capture,
            preflight,
            survivors_terminated,
        } => {
            let report = capture.probe.as_ref().map(session_state::parse_probe_block);
            let run_status =
                RunStatus::from_exit(&status, report.as_ref().and_then(|r| r.exit_code));
            let mut session_cwd = previous_cwd.clone();
            let mut ended_in: Option<PathBuf> = None;
            if let (Some(sid), Some(previous), Some(report)) = (
                run.session_id.as_deref(),
                run.session.as_ref(),
                report.as_ref(),
            ) {
                let absorbed = session_state::absorb_probe(
                    sid,
                    previous,
                    report,
                    &run.base_env,
                    &run.location.path,
                    run.location.explicit,
                    security,
                )
                .await;
                if let Some(rejected) = absorbed.rejected_cwd {
                    notes.push(format!(
                            "[the command changed directory to {rejected}, which is outside the allowed roots; the session keeps its previous working directory]"
                        ));
                }
                session_cwd = absorbed.cwd;
                ended_in = absorbed.ended_in;
            }
            if survivors_terminated {
                notes.push(
                        "[processes the command left running were still attached to its output and were terminated; start servers and watchers with background: true]"
                            .to_string(),
                    );
            }
            if run_status.succeeded() {
                if let Some(guards) = preflight.as_ref() {
                    guards.record_guarded_writes();
                }
            }
            drop(preflight);
            publish_exit(
                mirror_id,
                started,
                run_status.exit_code(),
                run.session_id.as_deref(),
            );
            let cwd_line = run.session_cwd_line(session_cwd.as_deref());
            let final_cwd = ended_in.as_deref().map(display_path).unwrap_or(ran_in);
            return CommandReport {
                command: run.command,
                dialect,
                stdout: capture.stdout,
                stderr: capture.stderr,
                status: run_status,
                compact: run.compact,
                notes,
                cwd_line,
                final_cwd,
                duration: started.elapsed(),
            }
            .finish();
        }
        ForegroundOutcome::TimedOut(capture) => (
            capture.stdout,
            capture.stderr,
            RunStatus::TimedOut(run.timeout.as_secs().max(1)),
        ),
        ForegroundOutcome::Cancelled(capture) => {
            (capture.stdout, capture.stderr, RunStatus::Cancelled)
        }
        ForegroundOutcome::WaitFailed(err, capture) => (
            capture.stdout,
            capture.stderr,
            RunStatus::Lost(format!("waiting for the process failed: {err}")),
        ),
    };
    publish_exit(mirror_id, started, None, run.session_id.as_deref());
    let cwd_line = run.session_cwd_line(previous_cwd.as_deref());
    CommandReport {
        command: run.command,
        dialect,
        stdout,
        stderr,
        status,
        compact: run.compact,
        notes,
        cwd_line,
        final_cwd: ran_in,
        duration: started.elapsed(),
    }
    .finish()
}

#[cfg(feature = "pty")]
async fn run_in_pty(run: ShellRun<'_>, preflight: ShellPreflight) -> ToolResult {
    let mut env = run.base_env.clone();
    if let Some(state) = run.session.as_ref() {
        state.apply_to_env(&mut env);
    }
    let mirror_id = short_id("pty");
    registry::publish(BackgroundShellSignal::Spawned {
        id: mirror_id.clone(),
        command: run.command.to_string(),
        session_id: run.session_id.clone(),
    });
    let started = Instant::now();
    let outcome = super::pty::run_command_in_pty(super::pty::PtyRequest {
        command: run.command.to_string(),
        cwd: run.location.path.clone(),
        env,
        timeout: run.timeout,
        mirror_id: mirror_id.clone(),
        session_id: run.session_id.clone(),
    })
    .await;
    let result = match outcome {
        Ok(pty_run) => {
            let status = if pty_run.cancelled {
                RunStatus::Cancelled
            } else if pty_run.timed_out {
                RunStatus::TimedOut(run.timeout.as_secs().max(1))
            } else {
                RunStatus::Exited(pty_run.exit_code.unwrap_or(-1))
            };
            if status.succeeded() {
                preflight.record_guarded_writes();
            }
            publish_exit(
                &mirror_id,
                started,
                status.exit_code(),
                run.session_id.as_deref(),
            );
            let cwd_line =
                run.session_cwd_line(run.session.as_ref().and_then(|s| s.cwd.as_deref()));
            CommandReport {
                command: run.command,
                dialect: run.dialect,
                stdout: pty_run.output,
                stderr: CapturedText::default(),
                status,
                compact: run.compact,
                notes: run.notes.clone(),
                cwd_line,
                final_cwd: display_path(&run.location.path),
                duration: started.elapsed(),
            }
            .finish()
        }
        Err(e) => {
            publish_exit(&mirror_id, started, None, run.session_id.as_deref());
            not_executed(format!("pty execution failed: {e}"))
        }
    };
    drop(preflight);
    result
}
