// SPDX-License-Identifier: MIT
// Copyright (c) 2025-2026 SenWeaver
// Licensed under the MIT License.

use crate::security::SecurityPolicy;
use parking_lot::Mutex;
use serde::{Deserialize, Serialize};
use std::collections::{BTreeMap, BTreeSet, HashMap};
use std::path::{Path, PathBuf};
use std::sync::atomic::{AtomicBool, Ordering};
use std::sync::{LazyLock, OnceLock};

const MAX_PROBE_BLOCK_BYTES: usize = 8 * 1024 * 1024;
const MAX_CACHED_SESSIONS: usize = 1024;
const STATE_RETENTION: std::time::Duration = std::time::Duration::from_secs(30 * 24 * 60 * 60);

#[derive(Debug, Clone, Copy, PartialEq, Eq)]
pub(crate) enum ShellDialect {
    Cmd,
    Posix,
    PowerShell,
}

impl ShellDialect {
    pub(crate) fn host_shell() -> Self {
        if cfg!(windows) {
            Self::Cmd
        } else {
            Self::Posix
        }
    }
}

#[derive(Debug, Clone, Default, PartialEq, Eq, Serialize, Deserialize)]
#[serde(rename_all = "camelCase")]
pub(crate) struct ShellSessionState {
    #[serde(default, skip_serializing_if = "Option::is_none")]
    pub(crate) cwd: Option<PathBuf>,
    #[serde(default, skip_serializing_if = "BTreeMap::is_empty")]
    pub(crate) env: BTreeMap<String, String>,
    #[serde(default, skip_serializing_if = "BTreeSet::is_empty")]
    pub(crate) unset: BTreeSet<String>,
    #[serde(default)]
    pub(crate) updated_at: u64,
}

const SECRET_ENV_MARKERS: &[&str] = &[
    "TOKEN",
    "SECRET",
    "PASSWORD",
    "PASSWD",
    "API_KEY",
    "APIKEY",
    "ACCESS_KEY",
    "PRIVATE_KEY",
    "CREDENTIAL",
];

pub(crate) fn is_secret_env_name(name: &str) -> bool {
    let upper = name.to_ascii_uppercase();
    SECRET_ENV_MARKERS
        .iter()
        .any(|marker| upper.contains(marker))
        || upper == "AUTH"
        || upper.ends_with("_AUTH")
        || upper.ends_with("AUTHORIZATION")
}

impl ShellSessionState {
    fn holds_secret_env(&self) -> bool {
        self.env.keys().any(|name| is_secret_env_name(name))
    }

    fn persistable(&self) -> Self {
        let mut persisted = self.clone();
        persisted.env.retain(|name, _| !is_secret_env_name(name));
        persisted
    }

    pub(crate) fn apply_to_command(&self, cmd: &mut tokio::process::Command) {
        for key in &self.unset {
            cmd.env_remove(key);
        }
        for (key, value) in &self.env {
            cmd.env(key, value);
        }
    }

    #[cfg(feature = "pty")]
    pub(crate) fn apply_to_env(&self, env: &mut Vec<(String, String)>) {
        for key in &self.unset {
            let wanted = env_key(key);
            env.retain(|(k, _)| env_key(k) != wanted);
        }
        for (key, value) in &self.env {
            let wanted = env_key(key);
            env.retain(|(k, _)| env_key(k) != wanted);
            env.push((key.clone(), value.clone()));
        }
    }
}

pub(crate) struct StateProbe {
    token: String,
}

impl StateProbe {
    pub(crate) fn new() -> Self {
        Self {
            token: format!("SENSTATE{}", uuid::Uuid::new_v4().as_simple()),
        }
    }

    fn halves(&self) -> (&str, &str) {
        self.token.split_at(self.token.len() / 2)
    }

    pub(crate) fn wrap(&self, dialect: ShellDialect, command: &str) -> Option<String> {
        let (head, tail) = self.halves();
        match dialect {
            ShellDialect::Cmd => {
                if !cmd_command_is_wrappable(command) {
                    return None;
                }
                Some(format!(
                    "{command} & call echo {head}^{tail}B%^ERRORLEVEL%& cd & set & echo {head}^{tail}E"
                ))
            }
            ShellDialect::Posix => {
                let trimmed = command.trim_end();
                if trimmed.is_empty() || trimmed.ends_with('\\') {
                    return None;
                }
                Some(format!(
                    "{command}\n__sen_ec=$?\nprintf '%s%s%s\\n' '{head}' '{tail}' \"B$__sen_ec\"\npwd\n(env -0 2>/dev/null || env)\nprintf '%s%s%s\\n' '{head}' '{tail}' 'E'\nexit $__sen_ec"
                ))
            }
            ShellDialect::PowerShell => Some(powershell_script(command, Some(self))),
        }
    }

    pub(crate) fn scanner(&self) -> ProbeScanner {
        let mut begin = self.token.as_bytes().to_vec();
        begin.push(b'B');
        let mut end = self.token.as_bytes().to_vec();
        end.push(b'E');
        ProbeScanner {
            begin,
            end,
            in_block: false,
            skip_newline: false,
            carry: Vec::new(),
            block: Vec::new(),
            overflowed: false,
            completed: None,
        }
    }
}

pub(crate) fn powershell_script(user: &str, probe: Option<&StateProbe>) -> String {
    let mut script = String::with_capacity(user.len() + 768);
    script.push_str(user);
    script.push_str(
        "\n$__senOk = $?\n$__senCode = if ($__senOk) { 0 } \
         elseif ($global:LASTEXITCODE -is [int] -and $global:LASTEXITCODE -ne 0) { $global:LASTEXITCODE } \
         elseif ($global:LASTEXITCODE -is [int] -and $Error.Count -gt 0 -and \"$($Error[0].FullyQualifiedErrorId)\" -like 'NativeCommandError*') { 0 } \
         else { 1 }\n",
    );
    if let Some(probe) = probe {
        let (head, tail) = probe.halves();
        script.push_str(&format!(
            "Write-Output ('{head}' + '{tail}' + 'B' + $__senCode)\n\
             Write-Output (Get-Location).ProviderPath\n\
             Get-ChildItem Env: | ForEach-Object {{ $_.Name + '=' + $_.Value }}\n\
             Write-Output ('{head}' + '{tail}' + 'E')\n"
        ));
    }
    script.push_str("exit $__senCode\n");
    script
}

fn strip_powershell_keyword<'a>(text: &'a str, keyword: &str) -> Option<&'a str> {
    let head = text.get(..keyword.len())?;
    head.eq_ignore_ascii_case(keyword)
        .then(|| &text[keyword.len()..])
}

fn skip_powershell_bracket_group(text: &str) -> Option<&str> {
    let mut depth = 0usize;
    let mut quote: Option<char> = None;
    for (idx, ch) in text.char_indices() {
        if let Some(open) = quote {
            if ch == open {
                quote = None;
            }
            continue;
        }
        match ch {
            '\'' | '"' => quote = Some(ch),
            '[' => depth += 1,
            ']' => {
                depth = depth.checked_sub(1)?;
                if depth == 0 {
                    return Some(&text[idx + ch.len_utf8()..]);
                }
            }
            _ => {}
        }
    }
    None
}

pub(crate) fn powershell_requires_leading_position(script: &str) -> bool {
    let mut rest = script.trim_start_matches('\u{feff}').trim_start();
    let mut after_attribute = false;
    loop {
        if let Some(after) = rest.strip_prefix("<#") {
            match after.find("#>") {
                Some(end) => {
                    rest = after[end + 2..].trim_start();
                    continue;
                }
                None => return false,
            }
        }
        if rest.starts_with('#') {
            if strip_powershell_keyword(rest, "#requires").is_some() {
                return true;
            }
            rest = rest
                .split_once('\n')
                .map(|(_, r)| r.trim_start())
                .unwrap_or("");
            continue;
        }
        if rest.starts_with('[') {
            match skip_powershell_bracket_group(rest) {
                Some(after) => {
                    rest = after.trim_start();
                    after_attribute = true;
                    continue;
                }
                None => return false,
            }
        }
        break;
    }
    if let Some(after) = strip_powershell_keyword(rest, "param") {
        return after.trim_start().starts_with('(');
    }
    if after_attribute {
        return false;
    }
    strip_powershell_keyword(rest, "using")
        .is_some_and(|after| after.starts_with(char::is_whitespace))
}

fn cmd_command_is_wrappable(command: &str) -> bool {
    if command.contains('\n') || command.contains('\r') {
        return false;
    }
    let trimmed = command.trim();
    if trimmed.is_empty() {
        return false;
    }
    if trimmed.ends_with(['&', '|', '^', '(', '<', '>']) {
        return false;
    }
    let first = trimmed
        .trim_start_matches('@')
        .split(|c: char| c.is_whitespace() || c == '(')
        .next()
        .unwrap_or("")
        .to_ascii_lowercase();
    if matches!(
        first.as_str(),
        "if" | "for" | "rem" | "goto" | "exit" | "::"
    ) {
        return false;
    }
    let mut in_quotes = false;
    let mut depth: i32 = 0;
    for ch in trimmed.chars() {
        match ch {
            '"' => in_quotes = !in_quotes,
            '(' if !in_quotes => depth += 1,
            ')' if !in_quotes => {
                depth -= 1;
                if depth < 0 {
                    return false;
                }
            }
            _ => {}
        }
    }
    !in_quotes && depth == 0
}

pub(crate) struct ProbeBlock {
    bytes: Vec<u8>,
    complete: bool,
}

pub(crate) struct ProbeScanner {
    begin: Vec<u8>,
    end: Vec<u8>,
    in_block: bool,
    skip_newline: bool,
    carry: Vec<u8>,
    block: Vec<u8>,
    overflowed: bool,
    completed: Option<ProbeBlock>,
}

impl ProbeScanner {
    pub(crate) fn feed(&mut self, data: &[u8], out: &mut Vec<u8>) {
        let mut buf = std::mem::take(&mut self.carry);
        buf.extend_from_slice(data);
        let mut rest: &[u8] = &buf;
        loop {
            if self.skip_newline {
                if rest.starts_with(b"\r\n") {
                    rest = &rest[2..];
                    self.skip_newline = false;
                } else if rest.starts_with(b"\n") {
                    rest = &rest[1..];
                    self.skip_newline = false;
                } else if rest == b"\r" {
                    self.carry = rest.to_vec();
                    return;
                } else if rest.is_empty() {
                    return;
                } else {
                    self.skip_newline = false;
                }
            }
            let found = if self.in_block {
                memchr::memmem::find(rest, &self.end)
            } else {
                memchr::memmem::find(rest, &self.begin)
            };
            let marker_len = self.begin.len();
            match found {
                Some(pos) => {
                    let (before, after) = rest.split_at(pos);
                    if self.in_block {
                        self.push_block(before);
                        let bytes = std::mem::take(&mut self.block);
                        self.completed = Some(ProbeBlock {
                            bytes,
                            complete: !self.overflowed,
                        });
                        self.overflowed = false;
                        self.in_block = false;
                        self.skip_newline = true;
                    } else {
                        out.extend_from_slice(before);
                        self.block.clear();
                        self.overflowed = false;
                        self.in_block = true;
                    }
                    rest = &after[marker_len..];
                }
                None => {
                    let hold = if self.in_block {
                        partial_marker_suffix(rest, &self.end)
                    } else {
                        partial_marker_suffix(rest, &self.begin)
                    };
                    let (emit, keep) = rest.split_at(rest.len() - hold);
                    if self.in_block {
                        self.push_block(emit);
                    } else {
                        out.extend_from_slice(emit);
                    }
                    self.carry = keep.to_vec();
                    return;
                }
            }
        }
    }

    pub(crate) fn finish(&mut self, out: &mut Vec<u8>) {
        let carry = std::mem::take(&mut self.carry);
        if self.in_block {
            self.push_block(&carry);
            let bytes = std::mem::take(&mut self.block);
            self.completed = Some(ProbeBlock {
                bytes,
                complete: false,
            });
            self.in_block = false;
        } else if !(self.skip_newline && carry == b"\r") {
            out.extend_from_slice(&carry);
        }
    }

    pub(crate) fn take_completed(&mut self) -> Option<ProbeBlock> {
        self.completed.take()
    }

    fn push_block(&mut self, data: &[u8]) {
        let room = MAX_PROBE_BLOCK_BYTES.saturating_sub(self.block.len());
        if data.len() > room {
            self.overflowed = true;
        }
        self.block.extend_from_slice(&data[..data.len().min(room)]);
    }
}

fn partial_marker_suffix(buf: &[u8], marker: &[u8]) -> usize {
    let max = marker.len().saturating_sub(1).min(buf.len());
    (1..=max)
        .rev()
        .find(|&k| buf.ends_with(&marker[..k]))
        .unwrap_or(0)
}

pub(crate) struct ProbeReport {
    pub(crate) exit_code: Option<i32>,
    pub(crate) cwd: Option<String>,
    pub(crate) env: Option<Vec<(String, String)>>,
}

pub(crate) fn parse_probe_block(block: &ProbeBlock) -> ProbeReport {
    let (first, rest, first_done) = split_first_line(&block.bytes);
    let exit_code = (first_done || block.complete)
        .then(|| super::capture::decode_segment(first))
        .and_then(|text| text.trim().parse::<i64>().ok())
        .map(|code| code as i32);
    let (second, rest, second_done) = split_first_line(rest);
    let cwd = (second_done || block.complete)
        .then(|| super::capture::decode_segment(second).trim().to_string())
        .filter(|text| !text.is_empty());
    let env = block.complete.then(|| parse_env_dump(rest));
    ProbeReport {
        exit_code,
        cwd,
        env,
    }
}

fn split_first_line(bytes: &[u8]) -> (&[u8], &[u8], bool) {
    match memchr::memchr(b'\n', bytes) {
        Some(pos) => {
            let line = &bytes[..pos];
            (
                line.strip_suffix(b"\r").unwrap_or(line),
                &bytes[pos + 1..],
                true,
            )
        }
        None => (bytes, &[], false),
    }
}

fn parse_env_dump(bytes: &[u8]) -> Vec<(String, String)> {
    let mut out: Vec<(String, String)> = Vec::new();
    if memchr::memchr(0, bytes).is_some() {
        for entry in bytes.split(|b| *b == 0) {
            let text = super::capture::decode_segment(entry);
            let text = text.trim_start_matches(['\r', '\n']);
            if let Some((name, value)) = split_env_entry(text) {
                out.push((name.to_string(), value.to_string()));
            }
        }
        return out;
    }
    for raw in bytes.split(|b| *b == b'\n') {
        let decoded = super::capture::decode_segment(raw);
        let line = decoded.strip_suffix('\r').unwrap_or(&decoded);
        if line.starts_with('=') {
            continue;
        }
        match split_env_entry(line) {
            Some((name, value)) => out.push((name.to_string(), value.to_string())),
            None => {
                if let Some(last) = out.last_mut() {
                    last.1.push('\n');
                    last.1.push_str(line);
                }
            }
        }
    }
    for entry in &mut out {
        let trimmed_len = entry.1.trim_end_matches('\n').len();
        entry.1.truncate(trimmed_len);
    }
    out
}

fn split_env_entry(line: &str) -> Option<(&str, &str)> {
    let (name, value) = line.split_once('=')?;
    if name.is_empty()
        || name.len() > 512
        || name.chars().any(|c| c.is_whitespace() || c.is_control())
    {
        return None;
    }
    Some((name, value))
}

fn env_key(name: &str) -> String {
    if cfg!(windows) {
        name.to_ascii_uppercase()
    } else {
        name.to_string()
    }
}

fn is_volatile_env(name: &str) -> bool {
    let upper = name.to_ascii_uppercase();
    matches!(
        upper.as_str(),
        "PROMPT"
            | "PWD"
            | "OLDPWD"
            | "SHLVL"
            | "_"
            | "PS1"
            | "PS2"
            | "PS4"
            | "PSMODULEPATH"
            | "PSEXECUTIONPOLICYPREFERENCE"
            | "COLUMNS"
            | "LINES"
    ) || upper.starts_with("BASH_FUNC_")
        || upper.starts_with("__SEN")
}

fn compute_overlay(
    base: &[(String, String)],
    final_env: &[(String, String)],
) -> (BTreeMap<String, String>, BTreeSet<String>) {
    let base_map: HashMap<String, (&str, &str)> = base
        .iter()
        .map(|(k, v)| (env_key(k), (k.as_str(), v.as_str())))
        .collect();
    let final_map: HashMap<String, (&str, &str)> = final_env
        .iter()
        .map(|(k, v)| (env_key(k), (k.as_str(), v.as_str())))
        .collect();
    let mut set = BTreeMap::new();
    for (key, (name, value)) in &final_map {
        if is_volatile_env(name) {
            continue;
        }
        match base_map.get(key) {
            Some((_, base_value)) if base_value == value => {}
            _ => {
                set.insert((*name).to_string(), (*value).to_string());
            }
        }
    }
    let mut unset = BTreeSet::new();
    for (key, (name, _)) in &base_map {
        if is_volatile_env(name) {
            continue;
        }
        if !final_map.contains_key(key) {
            unset.insert((*name).to_string());
        }
    }
    (set, unset)
}

pub(crate) struct AbsorbResult {
    pub(crate) cwd: Option<PathBuf>,
    pub(crate) ended_in: Option<PathBuf>,
    pub(crate) rejected_cwd: Option<String>,
}

pub(crate) async fn absorb_probe(
    session_id: &str,
    previous: &ShellSessionState,
    report: &ProbeReport,
    base_env: &[(String, String)],
    started_in: &Path,
    explicit_dir: bool,
    security: &SecurityPolicy,
) -> AbsorbResult {
    let mut next = previous.clone();
    let mut rejected_cwd = None;
    let mut ended_in = None;
    if let Some(raw) = report.cwd.as_deref() {
        let candidate = PathBuf::from(raw);
        let accepted = match std::fs::canonicalize(&candidate) {
            Ok(canonical)
                if canonical.is_dir() && security.is_resolved_path_allowed(&canonical) =>
            {
                Some(crate::util::strip_verbatim_prefix(canonical))
            }
            _ => None,
        };
        match accepted {
            Some(path) => {
                let moved = !same_dir(&path, started_in);
                if !explicit_dir || moved {
                    next.cwd = Some(path.clone());
                }
                ended_in = Some(path);
            }
            None => rejected_cwd = Some(raw.to_string()),
        }
    }
    if let Some(final_env) = report.env.as_ref().filter(|env| !env.is_empty()) {
        let (set, unset) = compute_overlay(base_env, final_env);
        next.env = set;
        next.unset = unset;
    }
    if &next != previous {
        next.updated_at = std::time::SystemTime::now()
            .duration_since(std::time::UNIX_EPOCH)
            .map(|d| d.as_secs())
            .unwrap_or(0);
        save(session_id, next.clone()).await;
    }
    AbsorbResult {
        cwd: next.cwd,
        ended_in,
        rejected_cwd,
    }
}

pub(crate) fn same_dir(a: &Path, b: &Path) -> bool {
    let a = crate::util::strip_verbatim_prefix(a.to_path_buf());
    let b = crate::util::strip_verbatim_prefix(b.to_path_buf());
    if cfg!(windows) {
        a.to_string_lossy()
            .trim_end_matches(['\\', '/'])
            .to_lowercase()
            == b.to_string_lossy()
                .trim_end_matches(['\\', '/'])
                .to_lowercase()
    } else {
        a == b
    }
}

static CACHE: LazyLock<Mutex<HashMap<String, ShellSessionState>>> =
    LazyLock::new(|| Mutex::new(HashMap::new()));
static STATE_DIR: OnceLock<PathBuf> = OnceLock::new();
static PRUNED: AtomicBool = AtomicBool::new(false);

fn state_dir() -> PathBuf {
    STATE_DIR
        .get_or_init(|| crate::config::schema::resolved_sen_dir_sync().join("shell-sessions"))
        .clone()
}

fn state_file_name(session_id: &str) -> String {
    let safe: String = session_id
        .chars()
        .map(|c| {
            if c.is_ascii_alphanumeric() || c == '-' || c == '_' || c == '.' {
                c
            } else {
                '_'
            }
        })
        .collect();
    if safe == session_id && !safe.is_empty() && safe.len() <= 96 && !safe.starts_with('.') {
        return format!("{safe}.json");
    }
    use sha2::Digest;
    let digest = sha2::Sha256::digest(session_id.as_bytes());
    let prefix: String = safe.trim_start_matches('.').chars().take(48).collect();
    format!("{prefix}-{}.json", hex::encode(&digest[..8]))
}

fn state_path(session_id: &str) -> PathBuf {
    state_dir().join(state_file_name(session_id))
}

pub(crate) fn current_session_id() -> Option<String> {
    crate::session::current_session_context()
        .map(|ctx| ctx.session_id)
        .filter(|id| !id.trim().is_empty())
}

fn cache_insert(session_id: &str, state: ShellSessionState) {
    let mut cache = CACHE.lock();
    if cache.len() >= MAX_CACHED_SESSIONS && !cache.contains_key(session_id) {
        let mut by_age: Vec<(u64, String)> = cache
            .iter()
            .map(|(id, cached)| (cached.updated_at, id.clone()))
            .collect();
        by_age.sort_unstable();
        for (_, id) in by_age.into_iter().take(MAX_CACHED_SESSIONS / 4) {
            cache.remove(&id);
        }
    }
    cache.insert(session_id.to_string(), state);
}

pub(crate) fn load(session_id: &str) -> ShellSessionState {
    if let Some(state) = CACHE.lock().get(session_id) {
        return state.clone();
    }
    let path = state_path(session_id);
    let loaded = std::fs::read(&path)
        .ok()
        .and_then(|bytes| serde_json::from_slice::<ShellSessionState>(&bytes).ok())
        .unwrap_or_default();
    if loaded.holds_secret_env() {
        let scrubbed = serde_json::to_vec_pretty(&loaded.persistable())
            .map_err(std::io::Error::other)
            .and_then(|bytes| crate::util::atomic_write(&path, &bytes));
        if let Err(err) = scrubbed {
            tracing::warn!(error = %err, "failed to scrub secret variables from persisted shell session state");
        }
    }
    cache_insert(session_id, loaded.clone());
    loaded
}

async fn save(session_id: &str, state: ShellSessionState) {
    let persisted = state.persistable();
    cache_insert(session_id, state);
    let path = state_path(session_id);
    let written = tokio::task::spawn_blocking(move || -> std::io::Result<()> {
        if let Some(parent) = path.parent() {
            std::fs::create_dir_all(parent)?;
            #[cfg(unix)]
            {
                use std::os::unix::fs::PermissionsExt;
                std::fs::set_permissions(parent, std::fs::Permissions::from_mode(0o700))?;
            }
        }
        let bytes = serde_json::to_vec_pretty(&persisted).map_err(std::io::Error::other)?;
        crate::util::atomic_write(&path, &bytes)?;
        #[cfg(unix)]
        {
            use std::os::unix::fs::PermissionsExt;
            std::fs::set_permissions(&path, std::fs::Permissions::from_mode(0o600))?;
        }
        Ok(())
    })
    .await;
    match written {
        Ok(Ok(())) => {}
        Ok(Err(err)) => {
            tracing::warn!(error = %err, "failed to persist shell session state");
        }
        Err(err) => {
            tracing::warn!(error = %err, "shell session state persistence task failed");
        }
    }
    prune_stale_states_once();
}

fn prune_stale_states_once() {
    if PRUNED.swap(true, Ordering::AcqRel) {
        return;
    }
    let dir = state_dir();
    drop(tokio::task::spawn_blocking(move || {
        let Ok(entries) = std::fs::read_dir(&dir) else {
            return;
        };
        let now = std::time::SystemTime::now();
        for entry in entries.flatten() {
            let path = entry.path();
            if path.extension().and_then(|e| e.to_str()) != Some("json") {
                continue;
            }
            let stale = entry
                .metadata()
                .and_then(|m| m.modified())
                .ok()
                .and_then(|modified| now.duration_since(modified).ok())
                .is_some_and(|age| age > STATE_RETENTION);
            if stale {
                let _ = std::fs::remove_file(&path);
            }
        }
    }));
}

pub fn remove_session_state(session_id: &str) -> bool {
    if session_id.trim().is_empty() {
        return false;
    }
    let cached = CACHE.lock().remove(session_id).is_some();
    let path = state_path(session_id);
    let persisted = match std::fs::remove_file(&path) {
        Ok(()) => true,
        Err(err) => {
            if err.kind() != std::io::ErrorKind::NotFound {
                tracing::warn!(
                    path = %path.display(),
                    error = %err,
                    "failed to remove shell session state file"
                );
            }
            false
        }
    };
    cached || persisted
}
