// SPDX-License-Identifier: MIT
// Copyright (c) 2025-2026 SenWeaver
// Licensed under the MIT License.
use parking_lot::{Mutex, RwLock};
use schemars::JsonSchema;
use serde::{Deserialize, Serialize};
use std::path::{Path, PathBuf};
use std::sync::Arc;
use std::sync::atomic::{AtomicBool, Ordering};
use std::time::Instant;

#[derive(Debug, Clone, Copy, Default, PartialEq, Eq, Serialize, Deserialize, JsonSchema)]
#[serde(rename_all = "lowercase")]
pub enum AutonomyLevel {

    ReadOnly,

    #[default]
    Supervised,

    Full,
}

#[derive(Debug, Clone, Copy, PartialEq, Eq)]
pub enum CommandRiskLevel {
    Low,
    Medium,
    High,
}

impl CommandRiskLevel {
    #[must_use]
    pub fn as_str(&self) -> &'static str {
        match self {
            CommandRiskLevel::Low => "low",
            CommandRiskLevel::Medium => "medium",
            CommandRiskLevel::High => "high",
        }
    }
}

#[derive(Debug, Clone, Copy, PartialEq, Eq)]
pub enum ToolOperation {
    Read,
    Act,
}

#[derive(Debug)]
pub struct ActionTracker {

    actions: Mutex<Vec<Instant>>,
}

impl ActionTracker {
    pub fn new() -> Self {
        Self {
            actions: Mutex::new(Vec::new()),
        }
    }

    pub fn record(&self) -> usize {
        let mut actions = self.actions.lock();
        let cutoff = Instant::now()
            .checked_sub(std::time::Duration::from_secs(3600))
            .unwrap_or_else(Instant::now);
        actions.retain(|t| *t > cutoff);
        actions.push(Instant::now());
        actions.len()
    }

    pub fn count(&self) -> usize {
        let mut actions = self.actions.lock();
        let cutoff = Instant::now()
            .checked_sub(std::time::Duration::from_secs(3600))
            .unwrap_or_else(Instant::now);
        actions.retain(|t| *t > cutoff);
        actions.len()
    }
}

impl Clone for ActionTracker {
    fn clone(&self) -> Self {
        let actions = self.actions.lock();
        Self {
            actions: Mutex::new(actions.clone()),
        }
    }
}

#[derive(Debug, Clone)]
pub struct SecurityPolicy {
    pub autonomy: AutonomyLevel,
    workspace_root: Arc<RwLock<PathBuf>>,
    pub workspace_only: bool,
    pub allowed_commands: Vec<String>,
    pub forbidden_paths: Vec<String>,
    pub allowed_roots: Vec<PathBuf>,
    pub max_actions_per_hour: u32,
    pub max_cost_per_day_cents: u32,
    pub require_approval_for_medium_risk: bool,
    pub block_high_risk_commands: bool,
    pub shell_env_passthrough: Vec<String>,
    enable_command_policy: Arc<AtomicBool>,
    pub tracker: ActionTracker,
}

impl SecurityPolicy {
    #[inline]
    pub fn is_command_policy_enabled(&self) -> bool {
        self.enable_command_policy.load(Ordering::Acquire)
    }

    #[inline]
    pub fn set_command_policy_enabled(&self, value: bool) {
        self.enable_command_policy.store(value, Ordering::Release);
    }
}

#[cfg(not(target_os = "windows"))]
const DEFAULT_ALLOWED_COMMANDS: &[&str] = &[
    "git", "npm", "cargo", "ls", "cat", "grep", "find", "echo", "pwd", "cd", "wc", "head", "tail",
    "date", "df", "du", "uname", "uptime", "hostname", "python", "python3", "pip", "node",
];

#[cfg(target_os = "windows")]
const DEFAULT_ALLOWED_COMMANDS: &[&str] = &[
    "git", "npm", "cargo", "echo", "dir", "type", "findstr", "where", "more", "fc", "tree", "set",
    "cd", "chdir", "pushd", "popd", "date", "ls", "cat", "grep", "find", "pwd", "wc", "head",
    "tail", "df", "du", "uname", "uptime", "hostname", "python", "python3", "pip", "node",
];

pub fn default_allowed_commands() -> Vec<String> {
    #[allow(unused_mut)]
    let mut cmds: Vec<String> = DEFAULT_ALLOWED_COMMANDS
        .iter()
        .map(|c| (*c).to_string())
        .collect();
    #[cfg(target_os = "linux")]
    cmds.push("free".into());
    cmds
}

#[cfg(not(target_os = "windows"))]
const DEFAULT_BROAD_FORBIDDEN_ROOTS: &[&str] = &[
    "/etc", "/root", "/home", "/usr", "/bin", "/sbin", "/lib", "/opt", "/boot", "/dev", "/proc",
    "/sys", "/var", "/tmp", "~/.config",
];

#[cfg(target_os = "windows")]
const DEFAULT_BROAD_FORBIDDEN_ROOTS: &[&str] = &[
    "C:\\Windows",
    "C:\\Windows\\System32",
    "C:\\Program Files",
    "C:\\Program Files (x86)",
    "C:\\ProgramData",
    "~/.config",
];

const SENSITIVE_HOME_PATHS: &[&str] = &[
    "~/.ssh",
    "~/.gnupg",
    "~/.aws",
    "~/.azure",
    "~/.kube",
    "~/.docker",
    "~/.git-credentials",
    "~/.netrc",
];

pub fn default_forbidden_paths() -> Vec<String> {
    DEFAULT_BROAD_FORBIDDEN_ROOTS
        .iter()
        .chain(SENSITIVE_HOME_PATHS.iter())
        .map(|p| (*p).to_string())
        .collect()
}

fn normalize_forbidden_entry(entry: &str) -> String {
    let unified = strip_wrapping_quotes(entry)
        .trim()
        .replace('\\', "/");
    let trimmed = unified.trim_end_matches('/');
    if cfg!(target_os = "windows") {
        trimmed.to_ascii_lowercase()
    } else {
        trimmed.to_string()
    }
}

fn forbidden_entry_yields_to_grant(entry: &str) -> bool {
    let normalized = normalize_forbidden_entry(entry);
    !normalized.is_empty()
        && DEFAULT_BROAD_FORBIDDEN_ROOTS
            .iter()
            .any(|default| normalize_forbidden_entry(default) == normalized)
}

impl Default for SecurityPolicy {
    fn default() -> Self {
        Self {
            autonomy: AutonomyLevel::Supervised,
            workspace_root: Arc::new(RwLock::new(PathBuf::from("."))),
            workspace_only: true,
            allowed_commands: default_allowed_commands(),
            forbidden_paths: default_forbidden_paths(),
            allowed_roots: Vec::new(),
            max_actions_per_hour: 0,
            max_cost_per_day_cents: 500,
            require_approval_for_medium_risk: true,
            block_high_risk_commands: true,
            shell_env_passthrough: vec![],
            enable_command_policy: Arc::new(AtomicBool::new(true)),
            tracker: ActionTracker::new(),
        }
    }
}

fn home_dir() -> Option<PathBuf> {
    #[cfg(not(target_os = "windows"))]
    {
        std::env::var_os("HOME").map(PathBuf::from)
    }
    #[cfg(target_os = "windows")]
    {
        std::env::var_os("USERPROFILE")
            .or_else(|| std::env::var_os("HOME"))
            .map(PathBuf::from)
    }
}

#[must_use]
pub fn is_system_path(path: &Path) -> bool {
    #[cfg(target_os = "windows")]
    {
        let lower = path.to_string_lossy().to_ascii_lowercase().replace('/', "\\");
        for var in ["windir", "SystemRoot"] {
            if let Ok(root) = std::env::var(var) {
                let root = root.to_ascii_lowercase().replace('/', "\\");
                if !root.is_empty() && lower.starts_with(&root) {
                    return true;
                }
            }
        }
        lower.starts_with("c:\\windows")
            || lower.contains("\\system32")
            || lower.contains("\\syswow64")
            || lower.starts_with("c:\\program files")
    }
    #[cfg(not(target_os = "windows"))]
    {
        let s = path.to_string_lossy();
        s == "/"
            || s.starts_with("/bin")
            || s.starts_with("/sbin")
            || s.starts_with("/usr")
            || s.starts_with("/etc")
            || s.starts_with("/boot")
            || s.starts_with("/proc")
            || s.starts_with("/sys")
            || s.starts_with("/System/")
            || s.starts_with("/Library/")
    }
}

fn lexically_normalise(path: &Path) -> PathBuf {
    use std::path::Component;

    let mut out: Vec<Component<'_>> = Vec::new();
    for component in path.components() {
        match component {
            Component::CurDir => {}
            Component::ParentDir => {
                match out.last() {
                    Some(Component::Normal(_)) => {
                        out.pop();
                    }

                    Some(Component::RootDir) | Some(Component::Prefix(_)) => {}
                    _ => out.push(component),
                }
            }
            other => out.push(other),
        }
    }
    if out.is_empty() {
        PathBuf::from(".")
    } else {
        out.iter().collect()
    }
}

fn expand_user_path(path: &str) -> PathBuf {
    if path == "~" {
        if let Some(home) = home_dir() {
            return home;
        }
    }

    if let Some(stripped) = path.strip_prefix("~/") {
        if let Some(home) = home_dir() {
            return home.join(stripped);
        }
    }

    PathBuf::from(path)
}

fn rootless_path(path: &Path) -> Option<PathBuf> {
    let mut relative = PathBuf::new();

    for component in path.components() {
        match component {
            std::path::Component::Prefix(_)
            | std::path::Component::RootDir
            | std::path::Component::CurDir => {}
            std::path::Component::ParentDir => return None,
            std::path::Component::Normal(part) => relative.push(part),
        }
    }

    if relative.as_os_str().is_empty() {
        None
    } else {
        Some(relative)
    }
}

#[derive(Debug, Clone, Copy, PartialEq, Eq)]
enum ShellSyntax {
    Posix,
    Cmd,
}

impl ShellSyntax {
    fn native() -> Self {
        if cfg!(target_os = "windows") {
            Self::Cmd
        } else {
            Self::Posix
        }
    }
}

#[derive(Debug, Clone, Copy, PartialEq, Eq)]
enum CharRole {
    Syntax,
    Quoted(QuoteState),
    Marker,
    Escaped,
}

struct ShellLexer {
    syntax: ShellSyntax,
    quote: QuoteState,
    escaped: bool,
}

impl ShellLexer {
    fn new(syntax: ShellSyntax) -> Self {
        Self {
            syntax,
            quote: QuoteState::None,
            escaped: false,
        }
    }

    fn feed(&mut self, ch: char) -> CharRole {
        match self.quote {
            QuoteState::Single => {
                if ch == '\'' {
                    self.quote = QuoteState::None;
                    return CharRole::Marker;
                }
                CharRole::Quoted(QuoteState::Single)
            }
            QuoteState::Double => {
                if self.escaped {
                    self.escaped = false;
                    return CharRole::Escaped;
                }
                if self.syntax == ShellSyntax::Posix && ch == '\\' {
                    self.escaped = true;
                    return CharRole::Marker;
                }
                if ch == '"' {
                    self.quote = QuoteState::None;
                    return CharRole::Marker;
                }
                CharRole::Quoted(QuoteState::Double)
            }
            QuoteState::None => {
                if self.escaped {
                    self.escaped = false;
                    return CharRole::Escaped;
                }
                let escape = match self.syntax {
                    ShellSyntax::Posix => '\\',
                    ShellSyntax::Cmd => '^',
                };
                if ch == escape {
                    self.escaped = true;
                    return CharRole::Marker;
                }
                if ch == '"' {
                    self.quote = QuoteState::Double;
                    return CharRole::Marker;
                }
                if ch == '\'' && self.syntax == ShellSyntax::Posix {
                    self.quote = QuoteState::Single;
                    return CharRole::Marker;
                }
                CharRole::Syntax
            }
        }
    }
}

const CMD_BUILTIN_COMMANDS: &[&str] = &[
    "assoc", "break", "call", "cd", "chdir", "cls", "color", "copy", "date", "del", "dir",
    "dpath", "echo", "endlocal", "erase", "exit", "for", "ftype", "goto", "if", "keys", "md",
    "mkdir", "mklink", "move", "path", "pause", "popd", "prompt", "pushd", "rd", "rem", "ren",
    "rename", "rmdir", "set", "setlocal", "shift", "start", "time", "title", "type", "ver",
    "verify", "vol",
];

pub(super) fn cmd_builtin_prefix(token: &str) -> Option<&'static str> {
    let lead_len = token
        .chars()
        .take_while(char::is_ascii_alphabetic)
        .count();
    let terminator = token[lead_len..].chars().next()?;
    if lead_len == 0
        || !matches!(
            terminator,
            '.' | '\\' | '/' | ':' | '+' | '[' | ']' | '(' | ',' | ';' | '='
        )
    {
        return None;
    }
    let lead = token[..lead_len].to_ascii_lowercase();
    CMD_BUILTIN_COMMANDS
        .iter()
        .copied()
        .find(|builtin| *builtin == lead)
}

const COMMAND_WRAPPERS: &[&str] = &[
    "sudo", "doas", "env", "nohup", "nice", "ionice", "stdbuf", "time", "timeout", "xargs",
    "command", "exec", "eval", "setsid", "unbuffer",
];

fn is_command_wrapper(base: &str) -> bool {
    COMMAND_WRAPPERS.contains(&base)
        && !(base == "time" && ShellSyntax::native() == ShellSyntax::Cmd)
}

fn wrapped_command_offset(wrapper: &str, tokens: &[String]) -> usize {
    const VALUE_TAKING_FLAGS: &[&str] = &[
        "-u", "-g", "-h", "-p", "-r", "-t", "-a", "-c", "-n", "--user", "--group", "--host",
        "--prompt", "--role", "--type", "--chdir", "--login-class", "-i", "-o", "-e", "-d",
        "--delimiter", "--max-args", "--max-procs",
    ];
    let takes_value = matches!(
        wrapper,
        "sudo" | "doas" | "xargs" | "nice" | "ionice" | "stdbuf"
    );
    let mut idx = 0usize;
    while let Some(tok) = tokens.get(idx) {
        let is_flag = tok.starts_with('-');
        let is_env_assign = wrapper == "env" && tok.contains('=');
        let is_timeout_duration = wrapper == "timeout"
            && tok
                .trim_end_matches(['s', 'm', 'h', 'd'])
                .parse::<f64>()
                .is_ok();
        if is_flag {
            let consumes_next = takes_value
                && !tok.contains('=')
                && VALUE_TAKING_FLAGS.contains(&tok.as_str());
            idx += 1;
            if consumes_next && tokens.get(idx).is_some() {
                idx += 1;
            }
        } else if is_env_assign || is_timeout_duration {
            idx += 1;
        } else {
            break;
        }
    }
    idx
}

struct Invocation {
    executable: String,
    base: String,
    args: Vec<String>,
}

fn invocation_chain(cmd_part: &str) -> Vec<Invocation> {
    let (raw_executable, tail) = split_command_token(cmd_part);
    let mut executable = strip_wrapping_quotes(raw_executable).trim().to_string();
    if executable.is_empty() {
        return Vec::new();
    }
    let mut base = executable_base(raw_executable);
    let mut args: Vec<String> = tail
        .split_whitespace()
        .map(|w| w.to_ascii_lowercase())
        .collect();
    let mut chain = Vec::new();
    loop {
        let wrapped = is_command_wrapper(&base)
            .then(|| wrapped_command_offset(&base, &args))
            .filter(|offset| *offset < args.len())
            .map(|offset| (args[offset].clone(), args[offset + 1..].to_vec()));
        chain.push(Invocation {
            executable,
            base,
            args,
        });
        let Some((next_executable, next_args)) = wrapped else {
            return chain;
        };
        base = executable_base(&next_executable);
        executable = strip_wrapping_quotes(&next_executable).trim().to_string();
        args = next_args;
    }
}

fn is_cmd_control_keyword(base: &str) -> bool {
    ShellSyntax::native() == ShellSyntax::Cmd
        && matches!(base, "if" | "for" | "forfiles" | "call" | "start")
}

fn is_nested_shell_base(base: &str) -> bool {
    matches!(
        base,
        "sh" | "bash" | "zsh" | "dash" | "ksh" | "fish" | "cmd" | "%comspec%"
    )
}

fn executable_base(raw: &str) -> String {
    let syntax = ShellSyntax::native();
    let mut lexer = ShellLexer::new(syntax);
    let mut cleaned = String::with_capacity(raw.len());
    for ch in raw.chars() {
        match lexer.feed(ch) {
            CharRole::Marker => {}
            CharRole::Syntax if syntax == ShellSyntax::Cmd && matches!(ch, '@' | '(') => {
                if !cleaned.is_empty() {
                    cleaned.push(ch);
                }
            }
            CharRole::Syntax if syntax == ShellSyntax::Cmd && matches!(ch, ',' | '=' | ';') => {
                if !cleaned.is_empty() {
                    break;
                }
            }
            CharRole::Syntax if syntax == ShellSyntax::Posix && ch == '(' && cleaned.is_empty() => {}
            _ => cleaned.push(ch),
        }
    }
    let cleaned = cleaned.trim_end_matches(')');
    if syntax == ShellSyntax::Cmd {
        if let Some(builtin) = cmd_builtin_prefix(cleaned) {
            return builtin.to_string();
        }
    }
    let base = command_basename(cleaned).to_ascii_lowercase();
    strip_windows_exe_suffix(&base).to_string()
}

fn strip_leading_control_words(segment: &str) -> &str {
    const POSIX_KEYWORDS: &[&str] = &["if", "elif", "while", "until", "then", "else", "do"];
    let syntax = ShellSyntax::native();
    let mut rest = segment.trim_start();
    loop {
        let stripped = match syntax {
            ShellSyntax::Cmd => rest.strip_prefix(['(', '@']),
            ShellSyntax::Posix => rest.strip_prefix(['(', '{', '!']).or_else(|| {
                POSIX_KEYWORDS.iter().find_map(|keyword| {
                    rest.strip_prefix(keyword)
                        .filter(|tail| tail.starts_with(char::is_whitespace))
                })
            }),
        };
        match stripped {
            Some(tail) => rest = tail.trim_start(),
            None => return rest,
        }
    }
}

fn normalize_cmd_command_token(segment: &str) -> String {
    #[derive(PartialEq, Eq)]
    enum Stage {
        Leading,
        Token,
        Tail,
    }
    let mut lexer = ShellLexer::new(ShellSyntax::Cmd);
    let mut stage = Stage::Leading;
    let mut out = String::with_capacity(segment.len());
    for ch in segment.chars() {
        let unquoted = lexer.feed(ch) == CharRole::Syntax;
        if stage == Stage::Tail {
            out.push(ch);
            continue;
        }
        if unquoted && (ch.is_whitespace() || matches!(ch, ',' | '=')) {
            out.push(' ');
            if stage == Stage::Token {
                stage = Stage::Tail;
            }
            continue;
        }
        if !(stage == Stage::Leading && unquoted && matches!(ch, '(' | '@')) {
            stage = Stage::Token;
        }
        out.push(ch);
    }
    out
}

fn windows_switch_cluster_has(token: &str, switch: &str) -> bool {
    token.starts_with('/') && token.split('/').any(|part| part == switch)
}

fn is_windows_root_target(raw: &str) -> bool {
    const PROTECTED_VARIABLES: &[&str] = &[
        "%systemdrive%",
        "%homedrive%",
        "%userprofile%",
        "%homepath%",
        "%systemroot%",
        "%windir%",
        "%programfiles%",
        "%programdata%",
        "%appdata%",
        "%localappdata%",
    ];
    let trimmed = raw.trim_matches(|c| matches!(c, '"' | '\'' | ')'));
    let without_glob = trimmed
        .strip_suffix("*.*")
        .or_else(|| trimmed.strip_suffix('*'))
        .unwrap_or(trimmed);
    let stem = without_glob.trim_end_matches(['\\', '/']);
    if stem.is_empty() {
        return without_glob.starts_with('\\');
    }
    if PROTECTED_VARIABLES.contains(&stem) {
        return true;
    }
    let bytes = stem.as_bytes();
    let tail = if bytes.len() >= 2 && bytes[1] == b':' && bytes[0].is_ascii_alphabetic() {
        &stem[2..]
    } else {
        stem
    };
    if tail.is_empty() {
        return true;
    }
    tail.strip_prefix(['\\', '/'])
        .is_some_and(|rooted| matches!(rooted, "windows" | "users" | "programdata"))
}

fn cmd_variable_reference(inner: &str) -> bool {
    let name = inner.split(':').next().unwrap_or(inner);
    let mut chars = name.chars();
    matches!(chars.next(), Some(c) if c.is_ascii_alphabetic() || c == '_')
        && chars.all(|c| c.is_ascii_alphanumeric() || matches!(c, '_' | '(' | ')' | '.' | '-'))
}

pub(super) fn contains_cmd_variable_expansion(command: &str) -> bool {
    let chars: Vec<char> = command.chars().collect();
    for (start, c) in chars.iter().enumerate() {
        if *c != '%' {
            continue;
        }
        let rest = &chars[start + 1..];
        let Some(len) = rest
            .iter()
            .position(|ch| matches!(ch, '%' | '\n' | '\r'))
            .filter(|len| rest[*len] == '%')
        else {
            continue;
        };
        let inner: String = rest[..len].iter().collect();
        if cmd_variable_reference(&inner) {
            return true;
        }
    }
    false
}

fn split_command_token(segment: &str) -> (&str, &str) {
    let trimmed = segment.trim_start();
    let mut lexer = ShellLexer::new(ShellSyntax::native());
    for (idx, ch) in trimmed.char_indices() {
        if lexer.feed(ch) == CharRole::Syntax && ch.is_whitespace() {
            return (&trimmed[..idx], &trimmed[idx..]);
        }
    }
    (trimmed, "")
}

fn skip_env_assignments(s: &str) -> &str {
    if ShellSyntax::native() == ShellSyntax::Cmd {
        return s;
    }
    let mut rest = s.trim_start();
    loop {
        let (word, tail) = split_command_token(rest);
        let is_assignment = word.split_once('=').is_some_and(|(name, _)| {
            let mut chars = name.chars();
            matches!(chars.next(), Some(c) if c.is_ascii_alphabetic() || c == '_')
                && chars.all(|c| c.is_ascii_alphanumeric() || c == '_')
        });
        if !is_assignment {
            return rest;
        }
        rest = tail.trim_start();
    }
}

#[derive(Debug, Clone, Copy, PartialEq, Eq)]
enum QuoteState {
    None,
    Single,
    Double,
}

fn split_unquoted_segments(command: &str) -> Vec<String> {
    let syntax = ShellSyntax::native();
    let mut lexer = ShellLexer::new(syntax);
    let mut segments = Vec::new();
    let mut current = String::new();
    let chars: Vec<char> = command.chars().collect();

    let push_segment = |segments: &mut Vec<String>, current: &mut String| {
        let normalized = match syntax {
            ShellSyntax::Cmd => normalize_cmd_command_token(current),
            ShellSyntax::Posix => std::mem::take(current),
        };
        let trimmed = normalized.trim();
        if !trimmed.is_empty() {
            segments.push(trimmed.to_string());
        }
        current.clear();
    };

    let mut i = 0usize;
    while i < chars.len() {
        let ch = chars[i];
        i += 1;
        if lexer.feed(ch) != CharRole::Syntax {
            current.push(ch);
            continue;
        }
        let next = chars.get(i).copied();
        match ch {
            ';' | '\n' | '\r' => push_segment(&mut segments, &mut current),
            '|' => {
                if next == Some('|') {
                    i += 1;
                }
                push_segment(&mut segments, &mut current);
            }
            '&' => {
                if next == Some('&') {
                    i += 1;
                    push_segment(&mut segments, &mut current);
                } else if ampersand_is_redirection(&current, next, syntax) {
                    current.push(ch);
                } else {
                    push_segment(&mut segments, &mut current);
                }
            }
            _ => current.push(ch),
        }
    }

    push_segment(&mut segments, &mut current);
    segments
}

fn ampersand_is_redirection(before: &str, next: Option<char>, syntax: ShellSyntax) -> bool {
    before.trim_end().ends_with(['>', '<']) || (syntax == ShellSyntax::Posix && next == Some('>'))
}

fn contains_unquoted_single_ampersand(command: &str) -> bool {
    let syntax = ShellSyntax::native();
    let mut lexer = ShellLexer::new(syntax);
    let chars: Vec<char> = command.chars().collect();
    let mut before = String::new();
    let mut i = 0usize;
    while i < chars.len() {
        let ch = chars[i];
        i += 1;
        if lexer.feed(ch) == CharRole::Syntax && ch == '&' {
            let next = chars.get(i).copied();
            if next == Some('&') {
                i += 1;
                before.clear();
                continue;
            }
            if !ampersand_is_redirection(&before, next, syntax) {
                return true;
            }
        }
        before.push(ch);
    }
    false
}

fn contains_unquoted_shell_variable_expansion(command: &str) -> bool {
    if ShellSyntax::native() == ShellSyntax::Cmd {
        return contains_cmd_variable_expansion(command);
    }
    let mut lexer = ShellLexer::new(ShellSyntax::Posix);
    let chars: Vec<char> = command.chars().collect();
    for (i, ch) in chars.iter().copied().enumerate() {
        let role = lexer.feed(ch);
        if ch != '$' || !matches!(role, CharRole::Syntax | CharRole::Quoted(QuoteState::Double)) {
            continue;
        }
        let Some(next) = chars.get(i + 1).copied() else {
            continue;
        };
        if next.is_ascii_alphanumeric()
            || matches!(
                next,
                '_' | '{' | '(' | '#' | '?' | '!' | '$' | '*' | '@' | '-'
            )
        {
            return true;
        }
        if role == CharRole::Syntax && matches!(next, '\'' | '"') {
            return true;
        }
    }
    false
}

fn strip_wrapping_quotes(token: &str) -> &str {
    token.trim_matches(|c| c == '"' || c == '\'')
}

fn is_windows_switch(candidate: &str) -> bool {
    let Some(body) = candidate.strip_prefix('/') else {
        return false;
    };
    !body.is_empty()
        && body.len() <= 24
        && !body.contains(['/', '\\'])
        && body
            .chars()
            .next()
            .is_some_and(|c| c.is_ascii_alphanumeric() || c == '?')
}

fn looks_like_path(candidate: &str) -> bool {
    if cfg!(target_os = "windows") && is_windows_switch(candidate) {
        return false;
    }
    candidate.starts_with('/')
        || candidate.starts_with("./")
        || candidate.starts_with("../")
        || candidate.starts_with('~')
        || candidate == "."
        || candidate == ".."
        || candidate.contains('/')

        || (cfg!(target_os = "windows")
            && (candidate
                .get(1..3)
                .is_some_and(|s| s == ":\\" || s == ":/")
                || candidate.starts_with("\\\\")
                || candidate.starts_with(".\\")
                || candidate.starts_with("..\\")
                || candidate.contains("\\..\\")
                || candidate.ends_with("\\..")))
}

fn attached_short_option_value(token: &str) -> Option<&str> {

    let body = token.strip_prefix('-')?;
    if body.starts_with('-') || body.len() < 2 {
        return None;
    }
    let value = body[1..].trim_start_matches('=').trim();
    if value.is_empty() { None } else { Some(value) }
}

fn is_safe_shell_device_path(candidate: &str) -> bool {
    let trimmed = candidate.trim();
    if trimmed.is_empty() {
        return false;
    }
    matches!(
        trimmed,
        "/dev/null" | "/dev/stdout" | "/dev/stderr" | "NUL" | "nul"
    )
}

fn redirection_target(token: &str) -> Option<&str> {
    let marker_idx = token.find(['<', '>'])?;
    let mut rest = &token[marker_idx + 1..];
    rest = rest.trim_start_matches(['<', '>']);
    rest = rest.trim_start_matches('&');
    rest = rest.trim_start_matches(|c: char| c.is_ascii_digit());
    let trimmed = rest.trim();
    if trimmed.is_empty() {
        None
    } else {
        Some(trimmed)
    }
}

fn command_basename(raw: &str) -> &str {
    let after_fwd = raw.rsplit('/').next().unwrap_or(raw);
    after_fwd.rsplit('\\').next().unwrap_or(after_fwd)
}

fn is_high_risk_base(base: &str) -> bool {
    matches!(
        base,
        "rm" | "mkfs"
            | "dd"
            | "shutdown"
            | "reboot"
            | "halt"
            | "poweroff"
            | "sudo"
            | "su"
            | "eval"
            | "chown"
            | "chmod"
            | "useradd"
            | "userdel"
            | "usermod"
            | "passwd"
            | "mount"
            | "umount"
            | "iptables"
            | "ufw"
            | "firewall-cmd"
            | "curl"
            | "wget"
            | "nc"
            | "ncat"
            | "netcat"
            | "scp"
            | "ssh"
            | "ftp"
            | "telnet"
            | "del"
            | "erase"
            | "rmdir"
            | "rd"
            | "format"
            | "reg"
            | "net"
            | "runas"
            | "icacls"
            | "takeown"
            | "powershell"
            | "pwsh"
            | "wmic"
            | "sc"
            | "netsh"
    )
}

fn is_interpreter_base(base: &str) -> bool {
    matches!(base, "python" | "python3" | "python2" | "py" | "node" | "nodejs" | "deno" | "bun" | "ruby" | "perl" | "php")
        || base.starts_with("python3.")
}

fn strip_windows_exe_suffix(name: &str) -> &str {
    if cfg!(target_os = "windows") {
        name.strip_suffix(".exe")
            .or_else(|| name.strip_suffix(".cmd"))
            .or_else(|| name.strip_suffix(".bat"))
            .unwrap_or(name)
    } else {
        name
    }
}

fn is_allowlist_entry_match(allowed: &str, executable: &str, executable_base: &str) -> bool {
    let allowed = strip_wrapping_quotes(allowed).trim();
    if allowed.is_empty() {
        return false;
    }

    if allowed == "*" {
        return true;
    }

    if looks_like_path(allowed) {
        let allowed_path = expand_user_path(allowed);
        let executable_path = expand_user_path(executable);
        return executable_path == allowed_path;
    }

    if allowed == executable_base {
        return true;
    }

    #[cfg(target_os = "windows")]
    {
        let base_lower = executable_base.to_ascii_lowercase();
        let allowed_lower = allowed.to_ascii_lowercase();
        if base_lower == allowed_lower {
            return true;
        }
        for ext in &[".exe", ".cmd", ".bat"] {
            if base_lower == format!("{allowed_lower}{ext}") {
                return true;
            }
            if allowed_lower == format!("{base_lower}{ext}") {
                return true;
            }
        }
    }

    false
}

impl SecurityPolicy {

    #[must_use]
    pub fn workspace_dir(&self) -> PathBuf {
        self.workspace_root.read().clone()
    }

    #[must_use]
    pub fn safe_artifact_anchor(&self) -> PathBuf {
        let ws = self.workspace_dir();
        if ws.is_absolute() && !is_system_path(&ws) {
            return ws;
        }
        let root = crate::config::schema::resolved_sen_dir_sync();
        if root.is_absolute() && !is_system_path(&root) {
            return root.join("runtime");
        }
        let mut tmp = std::env::temp_dir();
        tmp.push("SenWork");
        tmp.push("runtime");
        tmp
    }

    #[must_use]
    pub fn workspace_root_handle(&self) -> Arc<RwLock<PathBuf>> {
        Arc::clone(&self.workspace_root)
    }

    pub fn retarget_session_workspace_root(&self, raw: impl AsRef<Path>) {
        let raw_pb = raw.as_ref().to_path_buf();
        if raw_pb.as_os_str().is_empty() {
            return;
        }
        let canon = std::fs::canonicalize(&raw_pb).unwrap_or(raw_pb);
        *self.workspace_root.write() = canon;
    }

    pub fn command_risk_level(&self, command: &str) -> CommandRiskLevel {
        let mut saw_medium = false;

        for segment in split_unquoted_segments(command) {
            let cmd_part = skip_env_assignments(strip_leading_control_words(&segment));
            let (base_raw, tail) = split_command_token(cmd_part);
            if base_raw.is_empty() {
                continue;
            }

            let mut level = Self::invocation_risk_level(cmd_part);
            if is_command_wrapper(&executable_base(base_raw)) {
                let mut wrapped = tail.trim_start();
                while !wrapped.is_empty() && level != CommandRiskLevel::High {
                    let nested = Self::invocation_risk_level(wrapped);
                    if ps_risk_rank(nested) > ps_risk_rank(level) {
                        level = nested;
                    }
                    wrapped = split_command_token(wrapped).1.trim_start();
                }
            }

            match level {
                CommandRiskLevel::High => return CommandRiskLevel::High,
                CommandRiskLevel::Medium => saw_medium = true,
                CommandRiskLevel::Low => {}
            }
        }

        if saw_medium {
            CommandRiskLevel::Medium
        } else {
            CommandRiskLevel::Low
        }
    }

    fn invocation_risk_level(cmd_part: &str) -> CommandRiskLevel {
        let (base_raw, tail) = split_command_token(cmd_part);
        if base_raw.is_empty() {
            return CommandRiskLevel::Low;
        }

        let base_owned = executable_base(base_raw);
        let base = base_owned.as_str();

        let args: Vec<String> = tail
            .split_whitespace()
            .map(|w| w.to_ascii_lowercase())
            .collect();
        let joined_segment = cmd_part.to_ascii_lowercase();

        if is_cmd_control_keyword(base) {
            let runs_high_risk = args.iter().any(|arg| {
                let nested = executable_base(arg);
                is_high_risk_base(&nested) || is_nested_shell_base(&nested)
            });
            return if runs_high_risk {
                CommandRiskLevel::High
            } else {
                CommandRiskLevel::Medium
            };
        }

        if is_high_risk_base(base) {
            return CommandRiskLevel::High;
        }

        if is_nested_shell_base(base)
            && args
                .iter()
                .any(|arg| matches!(arg.as_str(), "-c" | "/c" | "/k"))
        {
            return CommandRiskLevel::High;
        }

        if joined_segment.contains("rm -rf /")
            || joined_segment.contains("rm -fr /")
            || joined_segment.contains(":(){:|:&};:")
            || joined_segment.contains("del /s /q")
            || joined_segment.contains("rmdir /s /q")
            || joined_segment.contains("format c:")
        {
            return CommandRiskLevel::High;
        }

        if is_interpreter_base(base)
            && args.iter().any(|arg| {
                matches!(
                    arg.as_str(),
                    "-c" | "-e" | "--eval" | "-eval" | "--command" | "-command"
                        | "-encodedcommand" | "-enc" | "-"
                )
            })
        {
            return CommandRiskLevel::High;
        }

        let medium = match base {
            "git" => args.first().is_some_and(|verb| {
                matches!(
                    verb.as_str(),
                    "commit"
                        | "push"
                        | "reset"
                        | "clean"
                        | "rebase"
                        | "merge"
                        | "cherry-pick"
                        | "revert"
                        | "branch"
                        | "checkout"
                        | "switch"
                        | "tag"
                )
            }),
            "npm" | "pnpm" | "yarn" => args.first().is_some_and(|verb| {
                matches!(
                    verb.as_str(),
                    "install" | "add" | "remove" | "uninstall" | "update" | "publish"
                )
            }),
            "cargo" => args.first().is_some_and(|verb| {
                matches!(
                    verb.as_str(),
                    "add" | "remove" | "install" | "clean" | "publish"
                )
            }),
            "touch" | "mkdir" | "md" | "mv" | "cp" | "ln" | "copy" | "xcopy" | "robocopy"
            | "move" | "ren" | "rename" | "mklink" => true,
            _ => false,
        };

        if medium {
            CommandRiskLevel::Medium
        } else {
            CommandRiskLevel::Low
        }
    }

    pub fn is_catastrophic_command(command: &str) -> bool {
        Self::is_catastrophic_command_depth(command, 0)
    }

    fn is_catastrophic_command_depth(command: &str, depth: u8) -> bool {
        const MAX_UNWRAP_DEPTH: u8 = 4;
        if depth > MAX_UNWRAP_DEPTH {
            return false;
        }
        let compact: String = command
            .chars()
            .filter(|c| !c.is_whitespace())
            .collect::<String>()
            .to_ascii_lowercase();
        if compact.contains(":(){:|:&};:") {
            return true;
        }

        for segment in split_unquoted_segments(command) {
            let cmd_part = skip_env_assignments(strip_leading_control_words(&segment));
            let (executable, tail) = split_command_token(cmd_part);
            let tokens: Vec<String> = std::iter::once(executable)
                .chain(tail.split_whitespace())
                .filter(|w| !w.is_empty())
                .map(|w| strip_wrapping_quotes(w.trim_end_matches(')')).to_ascii_lowercase())
                .collect();
            if Self::tokens_are_catastrophic(&tokens, depth) {
                return true;
            }
        }

        false
    }

    fn tokens_are_catastrophic(tokens: &[String], depth: u8) -> bool {
        const SHELLS: &[&str] = &[
            "sh", "bash", "zsh", "dash", "ksh", "fish", "pwsh", "powershell", "cmd", "%comspec%",
        ];
        const COMMAND_FLAGS: &[&str] = &["-c", "/c", "/k", "-command"];

        let mut idx = 0usize;
        loop {
            let Some(base_raw) = tokens.get(idx) else {
                return false;
            };
            let base = executable_base(base_raw);

            if SHELLS.contains(&base.as_str()) {
                let Some(flag_offset) = tokens[idx + 1..]
                    .iter()
                    .position(|t| COMMAND_FLAGS.contains(&t.as_str()))
                else {
                    return false;
                };
                let payload = tokens[idx + flag_offset + 2..].join(" ");
                let payload = payload.trim_matches(|c| c == '"' || c == '\'');
                return !payload.is_empty()
                    && Self::is_catastrophic_command_depth(payload, depth + 1);
            }

            if is_cmd_control_keyword(&base) {
                return (idx + 1..tokens.len()).any(|start| {
                    Self::base_command_is_catastrophic(
                        &executable_base(&tokens[start]),
                        &tokens[start + 1..],
                    )
                });
            }

            if is_command_wrapper(&base) {
                idx += 1 + wrapped_command_offset(&base, &tokens[idx + 1..]);
                continue;
            }

            let rest = &tokens[(idx + 1).min(tokens.len())..];
            return Self::base_command_is_catastrophic(&base, rest);
        }
    }

    fn base_command_is_catastrophic(base: &str, rest: &[String]) -> bool {
        if base == "mkfs" || base.starts_with("mkfs.") {
            return true;
        }

        if base == "dd"
            && rest.iter().any(|a| {
                a.starts_with("of=/dev/")
                    || a.starts_with("of=\\\\.\\physicaldrive")
                    || a.starts_with("of=\\\\.\\")
            })
        {
            return true;
        }

        if base == "format"
            && rest
                .iter()
                .any(|a| a.len() == 2 && a.ends_with(':') && a.as_bytes()[0].is_ascii_alphabetic())
        {
            return true;
        }

        if matches!(base, "rd" | "rmdir" | "del" | "erase")
            && rest.iter().any(|a| windows_switch_cluster_has(a, "s"))
            && rest.iter().any(|a| is_windows_root_target(a))
        {
            return true;
        }

        if base == "rm" {
            let recursive_force = rest.iter().any(|a| {
                a.starts_with('-')
                    && !a.starts_with("--")
                    && a.contains('r')
                    && a.contains('f')
            }) || (rest
                .iter()
                .any(|a| a == "-r" || a == "-rf" || a == "--recursive")
                && rest.iter().any(|a| a == "-f" || a == "--force"));
            if recursive_force {
                if rest.iter().any(|a| a == "--no-preserve-root") {
                    return true;
                }
                for t in rest.iter().filter(|a| !a.starts_with('-')) {
                    if matches!(t.as_str(), "/" | "/*" | "~" | "~/" | "$home" | "$home/") {
                        return true;
                    }
                }
            }
        }

        false
    }

    pub fn validate_command_execution(
        &self,
        command: &str,
        approved: bool,
    ) -> Result<CommandRiskLevel, String> {
        if Self::is_catastrophic_command(command) {
            tracing::error!(
                "Security: refused irreversible/destructive command regardless of policy state"
            );
            return Err(
                "Command blocked: irreversible/destructive operation is never permitted".into(),
            );
        }
        if !self.is_command_policy_enabled() {
            if self.autonomy == AutonomyLevel::ReadOnly {
                return Err("Command blocked: autonomy level is ReadOnly".into());
            }
            return Ok(CommandRiskLevel::Low);
        }
        if let Some(reason) = self.command_denial_reason(command) {
            return Err(format!("Command not allowed by security policy: {reason}"));
        }

        let risk = self.command_risk_level(command);

        let has_wildcard = self.allowed_commands.iter().any(|c| c.trim() == "*");
        if has_wildcard && !self.block_high_risk_commands {
            tracing::warn!(
                "Security: allowed_commands=['*'] with block_high_risk_commands=false \
                 disables all command restrictions. This should only be used in \
                 trusted development environments."
            );
            return Ok(risk);
        }

        if risk == CommandRiskLevel::High {
            if self.block_high_risk_commands && !self.is_command_explicitly_allowed(command) {
                return Err(
                    "Command blocked: high-risk command is disallowed by policy. Use a dedicated tool instead (for example delete_path to delete files or directories), or ask the user to add the command to [autonomy].allowed_commands."
                        .into(),
                );
            }
            if self.autonomy == AutonomyLevel::Supervised && !approved {
                return Err(
                    "Command requires explicit approval (approved=true): high-risk operation"
                        .into(),
                );
            }
        }

        if risk == CommandRiskLevel::Medium
            && self.autonomy == AutonomyLevel::Supervised
            && self.require_approval_for_medium_risk
            && !approved
        {
            return Err(
                "Command requires explicit approval (approved=true): medium-risk operation".into(),
            );
        }

        Ok(risk)
    }

    fn is_command_explicitly_allowed(&self, command: &str) -> bool {
        let mut saw_command = false;
        for segment in split_unquoted_segments(command) {
            let cmd_part = skip_env_assignments(strip_leading_control_words(&segment));
            for invocation in invocation_chain(cmd_part) {
                if invocation.base.is_empty() {
                    return false;
                }
                saw_command = true;

                let explicitly_listed = self.allowed_commands.iter().any(|allowed| {
                    let allowed = strip_wrapping_quotes(allowed).trim();
                    if allowed.is_empty() || allowed == "*" {
                        return false;
                    }
                    is_allowlist_entry_match(allowed, &invocation.executable, &invocation.base)
                });

                if !explicitly_listed {
                    return false;
                }
            }
        }
        saw_command
    }

    pub fn is_command_allowed(&self, command: &str) -> bool {
        self.command_denial_reason(command).is_none()
    }

    fn command_denial_reason(&self, command: &str) -> Option<String> {
        if self.autonomy == AutonomyLevel::ReadOnly {
            return Some("autonomy level is ReadOnly, so no command may run".to_string());
        }

        if !self.is_command_policy_enabled() {
            return None;
        }

        if command.contains('`') || command.contains("<(") || command.contains(">(") {
            return Some(
                "backticks and process substitution (`<(...)`, `>(...)`) hide the command that actually runs; run that command as its own call instead"
                    .to_string(),
            );
        }

        if contains_unquoted_shell_variable_expansion(command) {
            return Some(match ShellSyntax::native() {
                ShellSyntax::Cmd => {
                    "variable expansion (`%NAME%`) cannot be validated before it runs; write the literal value instead, or use the powershell tool when the percent signs are literal text such as a format string"
                        .to_string()
                }
                ShellSyntax::Posix => {
                    "variable or command expansion (`$NAME`, `${NAME}` or `$(...)`) cannot be validated before it runs; write the literal value instead"
                        .to_string()
                }
            });
        }

        if contains_unquoted_single_ampersand(command) {
            return Some(match ShellSyntax::native() {
                ShellSyntax::Cmd => {
                    "a single `&` outside double quotes is not permitted (cmd.exe does not treat single quotes as quoting); wrap the argument in double quotes, chain commands with `&&`, or run them as separate calls"
                        .to_string()
                }
                ShellSyntax::Posix => {
                    "a single `&` is not permitted; chain commands with `&&` or run them as separate calls"
                        .to_string()
                }
            });
        }

        let mut saw_command = false;
        for segment in split_unquoted_segments(command) {
            let cmd_part = skip_env_assignments(strip_leading_control_words(&segment));
            let mut wrapper: Option<String> = None;
            for invocation in invocation_chain(cmd_part) {
                let base_cmd = invocation.base.as_str();
                if base_cmd.is_empty() {
                    return Some(format!(
                        "`{}` does not name an executable that can be validated",
                        invocation.executable
                    ));
                }
                saw_command = true;

                if base_cmd == "tee" {
                    return Some(
                        "`tee` writes files outside the tracked edit tools; use the file_write tool instead"
                            .to_string(),
                    );
                }

                let allowlisted = self.allowed_commands.iter().any(|allowed| {
                    is_allowlist_entry_match(allowed, &invocation.executable, base_cmd)
                });
                if !allowlisted {
                    let origin = wrapper
                        .as_deref()
                        .map(|outer| format!(" (run through `{outer}`)"))
                        .unwrap_or_default();
                    return Some(format!(
                        "`{base_cmd}`{origin} is not on the command allowlist ([autonomy].allowed_commands); use a dedicated tool for this step or ask the user to allow the command"
                    ));
                }

                if !self.is_args_safe(base_cmd, &invocation.args) {
                    return Some(format!(
                        "unsafe arguments for `{base_cmd}` (options that run other programs or rewrite its configuration)"
                    ));
                }
                wrapper = Some(invocation.base);
            }
        }

        if saw_command {
            None
        } else {
            Some("the command is empty".to_string())
        }
    }

    fn is_args_safe(&self, base: &str, args: &[String]) -> bool {
        let base = base.to_ascii_lowercase();
        match base.as_str() {
            "find" => {

                !args.iter().any(|arg| arg == "-exec" || arg == "-ok")
            }
            "git" => {

                !args.iter().any(|arg| {
                    arg == "config"
                        || arg.starts_with("config.")
                        || arg == "alias"
                        || arg.starts_with("alias.")
                        || arg == "-c"
                })
            }
            _ => true,
        }
    }

    pub fn forbidden_path_argument(&self, command: &str) -> Option<String> {
        self.forbidden_path_argument_in(command, &self.workspace_dir())
    }

    pub fn forbidden_path_argument_in(&self, command: &str, base: &Path) -> Option<String> {
        if !self.is_command_policy_enabled() {
            return None;
        }
        let forbidden_candidate = |raw: &str| {
            let candidate = strip_wrapping_quotes(raw).trim();
            if candidate.is_empty() || candidate.contains("://") {
                return None;
            }
            if looks_like_path(candidate) && !self.is_path_allowed_from(candidate, base) {
                Some(candidate.to_string())
            } else {
                None
            }
        };
        let redirect_target_candidate = |raw: &str| -> Option<String> {
            let candidate = strip_wrapping_quotes(raw).trim();
            if candidate.is_empty() {
                return None;
            }
            if is_safe_shell_device_path(candidate) {
                return None;
            }
            forbidden_candidate(candidate)
        };

        for segment in split_unquoted_segments(command) {
            let cmd_part = skip_env_assignments(strip_leading_control_words(&segment));
            let (executable, tail) = split_command_token(cmd_part);
            if executable.is_empty() {
                continue;
            }

            if let Some(target) = redirection_target(strip_wrapping_quotes(executable)) {
                if let Some(blocked) = redirect_target_candidate(target) {
                    return Some(blocked);
                }
            }

            for token in tail.split_whitespace() {
                let candidate = strip_wrapping_quotes(token).trim();
                if candidate.is_empty() || candidate.contains("://") {
                    continue;
                }

                if let Some(target) = redirection_target(candidate) {
                    if let Some(blocked) = redirect_target_candidate(target) {
                        return Some(blocked);
                    }
                    continue;
                }

                if candidate.starts_with('-') {
                    if let Some((_, value)) = candidate.split_once('=') {
                        if let Some(blocked) = forbidden_candidate(value) {
                            return Some(blocked);
                        }
                    }
                    if let Some(value) = attached_short_option_value(candidate) {
                        if let Some(blocked) = forbidden_candidate(value) {
                            return Some(blocked);
                        }
                    }
                    continue;
                }

                if let Some(blocked) = forbidden_candidate(candidate) {
                    return Some(blocked);
                }
            }
        }

        None
    }

    pub fn is_path_allowed(&self, path: &str) -> bool {
        self.is_path_allowed_from(path, &self.workspace_dir())
    }

    pub fn is_path_allowed_from(&self, path: &str, base: &Path) -> bool {
        if path.contains('\0') {
            return false;
        }

        let lower = path.to_lowercase();
        if lower.contains("..%2f") || lower.contains("%2f..") {
            return false;
        }

        if !self.is_command_policy_enabled() {
            return true;
        }

        if path.starts_with('~') && path != "~" && !path.starts_with("~/") {
            return false;
        }

        let expanded_path = expand_user_path(path);

        let absolute = if expanded_path.is_absolute() {
            expanded_path.clone()
        } else {
            base.join(&expanded_path)
        };
        let normalised = lexically_normalise(&absolute);

        let workspace = self.workspace_dir();
        let mut granting: Vec<PathBuf> = Vec::new();
        if crate::util::path_is_within(&normalised, &workspace) {
            granting.push(workspace);
        }
        granting.extend(
            self.allowed_roots
                .iter()
                .filter(|root| crate::util::path_is_within(&normalised, root))
                .cloned(),
        );

        if self.forbidden_path_blocks(&normalised, &granting) {
            return false;
        }

        if !granting.is_empty() {
            return true;
        }

        !self.workspace_only
    }

    pub fn is_resolved_path_allowed(&self, resolved: &Path) -> bool {
        if !self.is_command_policy_enabled() {
            return true;
        }

        let ws = self.workspace_dir();
        let workspace_root = ws.canonicalize().unwrap_or(ws);
        let mut granting: Vec<PathBuf> = Vec::new();
        if crate::util::path_is_within(resolved, &workspace_root) {
            granting.push(workspace_root);
        }
        for root in &self.allowed_roots {
            let canonical = root.canonicalize().unwrap_or_else(|_| root.clone());
            if crate::util::path_is_within(resolved, &canonical) {
                granting.push(canonical);
            }
        }

        if self.forbidden_path_blocks(resolved, &granting) {
            return false;
        }

        if !granting.is_empty() {
            return true;
        }

        !self.workspace_only
    }

    fn forbidden_path_blocks(&self, target: &Path, granting_roots: &[PathBuf]) -> bool {
        self.forbidden_paths.iter().any(|forbidden| {
            let forbidden_path = expand_user_path(forbidden);
            if !crate::util::path_is_within(target, &forbidden_path) {
                return false;
            }
            let yields = forbidden_entry_yields_to_grant(forbidden)
                && granting_roots
                    .iter()
                    .any(|root| crate::util::path_is_within(root, &forbidden_path));
            !yields
        })
    }

    fn runtime_config_dir(&self) -> Option<PathBuf> {
        let ws = self.workspace_dir();
        let parent = ws.parent()?.to_path_buf();
        Some(parent.canonicalize().unwrap_or(parent))
    }

    pub fn is_runtime_config_path(&self, resolved: &Path) -> bool {
        if !self.is_command_policy_enabled() {
            return false;
        }
        let Some(config_dir) = self.runtime_config_dir() else {
            return false;
        };
        if !resolved.starts_with(&config_dir) {
            return false;
        }
        if resolved.parent() != Some(config_dir.as_path()) {
            return false;
        }

        let Some(file_name) = resolved.file_name().and_then(|value| value.to_str()) else {
            return false;
        };

        file_name == "config.toml"
            || file_name == "config.toml.bak"
            || file_name == "active_workspace.toml"
            || file_name.starts_with(".config.toml.tmp-")
            || file_name.starts_with(".active_workspace.toml.tmp-")
    }

    pub fn runtime_config_violation_message(&self, resolved: &Path) -> String {
        format!(
            "Refusing to modify SenWork runtime config/state file: {}. Use dedicated config tools or edit it manually outside the agent loop.",
            resolved.display()
        )
    }

    pub fn resolved_path_violation_message(&self, resolved: &Path) -> String {
        let guidance = if self.allowed_roots.is_empty() {
            "Add the directory to [autonomy].allowed_roots (for example: allowed_roots = [\"/absolute/path\"]), or move the file into the workspace."
        } else {
            "Add a matching parent directory to [autonomy].allowed_roots, or move the file into the workspace."
        };

        format!(
            "Resolved path escapes workspace allowlist: {}. {}",
            resolved.display(),
            guidance
        )
    }

    pub fn can_act(&self) -> bool {

        if crate::util::get_runtime_var("SEN_READ_ONLY").as_deref() == Some("1") {
            return false;
        }

        if crate::util::get_runtime_var("SEN_DRY_RUN").as_deref() == Some("1") {
            return true;
        }
        self.autonomy != AutonomyLevel::ReadOnly
    }

    pub fn is_dry_run(&self) -> bool {
        crate::util::get_runtime_var("SEN_DRY_RUN").as_deref() == Some("1")
    }

    pub fn enforce_tool_operation(
        &self,
        operation: ToolOperation,
        operation_name: &str,
    ) -> Result<(), String> {
        match operation {
            ToolOperation::Read => Ok(()),
            ToolOperation::Act => {
                if !self.can_act() {
                    return Err(format!(
                        "Security policy: read-only mode, cannot perform '{operation_name}'"
                    ));
                }

                if !self.record_action() {
                    return Err("Rate limit exceeded: action budget exhausted".to_string());
                }

                Ok(())
            }
        }
    }

    pub fn record_action(&self) -> bool {
        if !self.is_command_policy_enabled() {
            return true;
        }
        if self.max_actions_per_hour == 0 {
            return true;
        }
        let count = self.tracker.record();
        count <= self.max_actions_per_hour as usize
    }

    pub fn is_rate_limited(&self) -> bool {
        if !self.is_command_policy_enabled() {
            return false;
        }
        if self.max_actions_per_hour == 0 {
            return false;
        }
        self.tracker.count() >= self.max_actions_per_hour as usize
    }

    pub fn should_filter_shell_env(&self) -> bool {
        self.is_command_policy_enabled()
    }

    pub fn resolve_tool_path(&self, path: &str) -> PathBuf {
        let expanded = expand_user_path(path);
        let base = self.workspace_dir();
        if expanded.is_absolute() {
            expanded
        } else if let Some(workspace_hint) = rootless_path(&base) {
            if let Ok(stripped) = expanded.strip_prefix(&workspace_hint) {
                let literal = base.join(&expanded);
                if literal.exists() {
                    literal
                } else if stripped.as_os_str().is_empty() {
                    base
                } else {
                    base.join(stripped)
                }
            } else {
                base.join(expanded)
            }
        } else {
            base.join(expanded)
        }
    }

    pub fn is_under_allowed_root(&self, path: &str) -> bool {
        let expanded = expand_user_path(path);
        if !expanded.is_absolute() {
            return false;
        }
        self.allowed_roots.iter().any(|root| {
            let canonical = root.canonicalize().unwrap_or_else(|_| root.clone());
            crate::util::path_is_within(&expanded, &canonical)
                || crate::util::path_is_within(&expanded, root)
        })
    }

    pub fn from_config(
        autonomy_config: &crate::config::AutonomyConfig,
        workspace_dir: &Path,
    ) -> Self {
        let initial = workspace_dir.to_path_buf();
        let canon_root = std::fs::canonicalize(workspace_dir).unwrap_or(initial.clone());
        Self {
            autonomy: autonomy_config.level,
            workspace_root: Arc::new(RwLock::new(canon_root)),
            workspace_only: autonomy_config.workspace_only,
            allowed_commands: autonomy_config.allowed_commands.clone(),
            forbidden_paths: autonomy_config.forbidden_paths.clone(),
            allowed_roots: autonomy_config
                .allowed_roots
                .iter()
                .map(|root| {
                    let expanded = expand_user_path(root);
                    if expanded.is_absolute() {
                        expanded
                    } else {
                        workspace_dir.join(expanded)
                    }
                })
                .collect(),
            max_actions_per_hour: autonomy_config.max_actions_per_hour,
            max_cost_per_day_cents: autonomy_config.max_cost_per_day_cents,
            require_approval_for_medium_risk: autonomy_config.require_approval_for_medium_risk,
            block_high_risk_commands: autonomy_config.block_high_risk_commands,
            shell_env_passthrough: autonomy_config.shell_env_passthrough.clone(),
            enable_command_policy: Arc::new(AtomicBool::new(autonomy_config.enable_command_policy)),
            tracker: ActionTracker::new(),
        }
    }

    pub fn prompt_summary(&self) -> String {
        use std::fmt::Write;

        let mut out = String::new();

        let _ = writeln!(out, "**Autonomy level**: {:?}", self.autonomy);

        if !self.is_command_policy_enabled() {
            let _ = writeln!(
                out,
                "**Command policy**: disabled. Per-tool execution approval is the only gate; \
                 there is no command allowlist, risk classification, output-redirection ban, \
                 forbidden-path list, or workspace boundary on shell commands or file paths."
            );
            return out;
        }

        if self.workspace_only {
            let _ = writeln!(
                out,
                "**Workspace boundary**: file operations are restricted to `{}`.",
                self.workspace_dir().display()
            );
        }

        if !self.allowed_roots.is_empty() {
            let roots: Vec<String> = self
                .allowed_roots
                .iter()
                .map(|p| format!("`{}`", p.display()))
                .collect();
            let _ = writeln!(out, "**Additional allowed paths**: {}", roots.join(", "));
        }

        if !self.allowed_commands.is_empty() {
            let cmds: Vec<String> = self
                .allowed_commands
                .iter()
                .map(|c| format!("`{c}`"))
                .collect();
            let _ = writeln!(
                out,
                "**Allowed shell commands**: {}. \
                 You may execute these commands freely.",
                cmds.join(", ")
            );
        }

        if !self.forbidden_paths.is_empty() {
            let paths: Vec<String> = self
                .forbidden_paths
                .iter()
                .map(|p| format!("`{p}`"))
                .collect();
            let _ = writeln!(
                out,
                "**Forbidden paths**: {}. \
                 Avoid accessing these paths.",
                paths.join(", ")
            );
        }

        if self.block_high_risk_commands {
            let _ = writeln!(
                out,
                "Exercise caution with destructive commands (rm, kill, reboot, etc.)."
            );
        }
        if self.require_approval_for_medium_risk {
            let _ = writeln!(
                out,
                "**Medium-risk commands** require user approval before execution."
            );
        }

        if self.max_actions_per_hour > 0 {
            let _ = writeln!(
                out,
                "**Rate limit**: max {} actions per hour.",
                self.max_actions_per_hour
            );
        }

        out
    }
}

const PS_MAX_NESTING: usize = 48;
const PS_GROUP: &str = "\u{1}group";

#[derive(Debug, Clone)]
struct PsWord {
    text: String,
    quoted: bool,
}

impl PsWord {
    fn group() -> Self {
        Self {
            text: PS_GROUP.to_string(),
            quoted: false,
        }
    }

    fn is_group(&self) -> bool {
        !self.quoted && self.text == PS_GROUP
    }

    fn lower(&self) -> String {
        self.text.to_ascii_lowercase()
    }

    fn is_flag(&self) -> bool {
        !self.quoted && self.text.len() > 1 && self.text.starts_with('-')
    }
}

#[derive(Debug, Clone)]
struct PsCommand {
    raw_name: String,
    written: String,
    name: String,
    args: Vec<PsWord>,
    dynamic: bool,
    native: bool,
    piped_targets: Vec<String>,
}

#[derive(Debug, Default)]
struct PsAnalysis {
    commands: Vec<PsCommand>,
    expressions: Vec<String>,
    redirect_targets: Vec<String>,
    functions: std::collections::HashSet<String>,
}

#[derive(Default)]
struct PsSegment {
    words: Vec<PsWord>,
    word: String,
    started: bool,
    quoted: bool,
    redirect: bool,
}

impl PsSegment {
    fn push_char(&mut self, c: char) {
        self.word.push(c);
        self.started = true;
    }

    fn flush(&mut self, out: &mut PsAnalysis) {
        if !self.started {
            return;
        }
        let text = std::mem::take(&mut self.word);
        if self.redirect {
            out.redirect_targets.push(text);
            self.redirect = false;
        } else {
            self.words.push(PsWord {
                text,
                quoted: self.quoted,
            });
        }
        self.started = false;
        self.quoted = false;
    }

    fn take_words(&mut self) -> Vec<PsWord> {
        self.redirect = false;
        std::mem::take(&mut self.words)
    }
}

struct PsParser {
    chars: Vec<char>,
    pos: usize,
    depth: usize,
    out: PsAnalysis,
    pipe_source: Option<Vec<String>>,
}

impl PsParser {
    fn analyze(script: &str) -> PsAnalysis {
        Self::analyze_at_depth(script, 0)
    }

    fn analyze_at_depth(script: &str, depth: usize) -> PsAnalysis {
        let mut parser = Self {
            chars: script.chars().collect(),
            pos: 0,
            depth,
            out: PsAnalysis::default(),
            pipe_source: None,
        };
        parser.parse_block(None, false);
        parser.out
    }

    fn absorb_payload(&mut self, payload: &str) {
        if payload.trim().is_empty() || self.depth >= PS_MAX_NESTING {
            return;
        }
        let inner = Self::analyze_at_depth(payload, self.depth + 1);
        self.out.commands.extend(inner.commands);
        self.out.expressions.extend(inner.expressions);
        self.out.redirect_targets.extend(inner.redirect_targets);
        self.out.functions.extend(inner.functions);
    }

    fn peek(&self) -> Option<char> {
        self.chars.get(self.pos).copied()
    }

    fn peek_at(&self, offset: usize) -> Option<char> {
        self.chars.get(self.pos + offset).copied()
    }

    fn parse_block(&mut self, terminator: Option<char>, hashtable: bool) {
        let mut seg = PsSegment::default();
        while let Some(c) = self.peek() {
            if Some(c) == terminator {
                self.pos += 1;
                break;
            }
            match c {
                ' ' | '\t' => {
                    self.pos += 1;
                    seg.flush(&mut self.out);
                }
                '\r' | '\n' | ';' => {
                    self.pos += 1;
                    seg.flush(&mut self.out);
                    self.finish(seg.take_words(), hashtable, false);
                }
                '|' => {
                    self.pos += 1;
                    let piped = self.peek() != Some('|');
                    if !piped {
                        self.pos += 1;
                    }
                    seg.flush(&mut self.out);
                    self.finish(seg.take_words(), hashtable, piped);
                }
                '&' => {
                    seg.flush(&mut self.out);
                    if self.peek_at(1) == Some('&') {
                        self.pos += 2;
                        self.finish(seg.take_words(), hashtable, false);
                    } else {
                        self.pos += 1;
                        seg.words.push(PsWord {
                            text: "&".to_string(),
                            quoted: false,
                        });
                    }
                }
                '#' if !seg.started => self.skip_line_comment(),
                '<' if !seg.started && self.peek_at(1) == Some('#') => self.skip_block_comment(),
                '`' => {
                    self.pos += 1;
                    match self.peek() {
                        Some('\r') => {
                            self.pos += 1;
                            if self.peek() == Some('\n') {
                                self.pos += 1;
                            }
                        }
                        Some('\n') => self.pos += 1,
                        Some(next) => {
                            seg.push_char(next);
                            self.pos += 1;
                        }
                        None => {}
                    }
                }
                '\'' => {
                    self.pos += 1;
                    self.read_single_quoted(&mut seg.word);
                    seg.started = true;
                    seg.quoted = true;
                }
                '"' => {
                    self.pos += 1;
                    self.read_double_quoted(&mut seg.word);
                    seg.started = true;
                    seg.quoted = true;
                }
                '@' if matches!(self.peek_at(1), Some('"') | Some('\'')) && self.at_here_string() => {
                    let double = self.peek_at(1) == Some('"');
                    self.read_here_string(double, &mut seg.word);
                    seg.started = true;
                    seg.quoted = true;
                }
                '@' if matches!(self.peek_at(1), Some('(') | Some('{')) => {
                    seg.flush(&mut self.out);
                    let is_table = self.peek_at(1) == Some('{');
                    self.pos += 2;
                    self.nested(if is_table { '}' } else { ')' }, is_table);
                    seg.words.push(PsWord::group());
                }
                '$' if self.peek_at(1) == Some('(') => {
                    seg.flush(&mut self.out);
                    self.pos += 2;
                    self.nested(')', false);
                    seg.words.push(PsWord::group());
                }
                '$' if self.peek_at(1) == Some('{') => {
                    self.read_braced_variable(&mut seg.word);
                    seg.started = true;
                }
                '(' => {
                    seg.flush(&mut self.out);
                    self.pos += 1;
                    self.nested(')', false);
                    seg.words.push(PsWord::group());
                }
                '{' => {
                    seg.flush(&mut self.out);
                    self.pos += 1;
                    self.nested('}', false);
                    seg.words.push(PsWord::group());
                }
                ')' | '}' => {
                    self.pos += 1;
                    seg.flush(&mut self.out);
                    self.finish(seg.take_words(), hashtable, false);
                }
                '>' => self.read_redirect(&mut seg),
                other => {
                    seg.push_char(other);
                    self.pos += 1;
                }
            }
        }
        seg.flush(&mut self.out);
        self.finish(seg.take_words(), hashtable, false);
    }

    fn nested(&mut self, close: char, hashtable: bool) {
        let saved_source = self.pipe_source.take();
        self.nested_block(close, hashtable);
        self.pipe_source = saved_source;
    }

    fn nested_block(&mut self, close: char, hashtable: bool) {
        if self.depth >= PS_MAX_NESTING {
            let mut depth = 1usize;
            while let Some(c) = self.peek() {
                self.pos += 1;
                if c == '(' || c == '{' {
                    depth += 1;
                } else if c == ')' || c == '}' {
                    depth -= 1;
                    if depth == 0 {
                        break;
                    }
                }
            }
            return;
        }
        self.depth += 1;
        self.parse_block(Some(close), hashtable);
        self.depth -= 1;
    }

    fn skip_line_comment(&mut self) {
        while let Some(c) = self.peek() {
            if c == '\n' || c == '\r' {
                break;
            }
            self.pos += 1;
        }
    }

    fn skip_block_comment(&mut self) {
        self.pos += 2;
        while let Some(c) = self.peek() {
            if c == '#' && self.peek_at(1) == Some('>') {
                self.pos += 2;
                return;
            }
            self.pos += 1;
        }
    }

    fn read_single_quoted(&mut self, word: &mut String) {
        while let Some(c) = self.peek() {
            self.pos += 1;
            if c == '\'' {
                if self.peek() == Some('\'') {
                    word.push('\'');
                    self.pos += 1;
                    continue;
                }
                return;
            }
            word.push(c);
        }
    }

    fn read_double_quoted(&mut self, word: &mut String) {
        while let Some(c) = self.peek() {
            self.pos += 1;
            match c {
                '"' => {
                    if self.peek() == Some('"') {
                        word.push('"');
                        self.pos += 1;
                        continue;
                    }
                    return;
                }
                '`' => {
                    if let Some(next) = self.peek() {
                        word.push(next);
                        self.pos += 1;
                    }
                }
                '$' if self.peek() == Some('(') => {
                    self.pos += 1;
                    self.nested(')', false);
                }
                other => word.push(other),
            }
        }
    }

    fn read_braced_variable(&mut self, word: &mut String) {
        while let Some(c) = self.peek() {
            self.pos += 1;
            word.push(c);
            if c == '}' {
                return;
            }
        }
    }

    fn at_here_string(&self) -> bool {
        let mut idx = self.pos + 2;
        while let Some(c) = self.chars.get(idx) {
            match c {
                ' ' | '\t' => idx += 1,
                '\r' | '\n' => return true,
                _ => return false,
            }
        }
        false
    }

    fn read_here_string(&mut self, double: bool, word: &mut String) {
        let close = if double { '"' } else { '\'' };
        self.pos += 2;
        while let Some(c) = self.peek() {
            self.pos += 1;
            if c == '\n' {
                break;
            }
        }
        let mut line_start = true;
        while let Some(c) = self.peek() {
            if line_start && c == close && self.peek_at(1) == Some('@') {
                self.pos += 2;
                return;
            }
            self.pos += 1;
            if double && c == '$' && self.peek() == Some('(') {
                self.pos += 1;
                self.nested(')', false);
                line_start = false;
                continue;
            }
            line_start = c == '\n';
            word.push(c);
        }
    }

    fn read_redirect(&mut self, seg: &mut PsSegment) {
        let stream_prefix = !seg.quoted
            && seg.started
            && matches!(seg.word.as_str(), "1" | "2" | "3" | "4" | "5" | "6" | "*");
        if stream_prefix {
            seg.word.clear();
            seg.started = false;
        } else {
            seg.flush(&mut self.out);
        }
        self.pos += 1;
        if self.peek() == Some('>') {
            self.pos += 1;
        }
        if self.peek() == Some('&') {
            self.pos += 1;
            while self.peek().is_some_and(|c| c.is_ascii_digit()) {
                self.pos += 1;
            }
        } else {
            seg.redirect = true;
        }
    }

    fn finish(&mut self, words: Vec<PsWord>, hashtable: bool, piped: bool) {
        let incoming = self.pipe_source.take();
        if words.is_empty() {
            return;
        }
        let before = self.out.commands.len();
        if hashtable && words.len() >= 2 && !words[1].quoted && words[1].text == "=" {
            self.classify(&words[2..]);
        } else if hashtable && !words[0].quoted && !words[0].text.starts_with('$') {
            match words[0].text.split_once('=') {
                Some((key, value)) if !key.is_empty() => {
                    let mut rebuilt: Vec<PsWord> = Vec::with_capacity(words.len());
                    if !value.is_empty() {
                        rebuilt.push(PsWord {
                            text: value.to_string(),
                            quoted: false,
                        });
                    }
                    rebuilt.extend_from_slice(&words[1..]);
                    self.classify(&rebuilt);
                }
                _ => self.classify(&words),
            }
        } else {
            self.classify(&words);
        }
        if self.out.commands.len() <= before {
            return;
        }
        let Some(last) = self.out.commands.last_mut() else {
            return;
        };
        if last.native {
            return;
        }
        if last.name == "remove-item" {
            if let Some(sources) = incoming {
                last.piped_targets = sources;
            }
        }
        if piped
            && matches!(
                last.name.as_str(),
                "get-childitem" | "get-item" | "resolve-path" | "get-location"
            )
        {
            self.pipe_source = Some(ps_listing_targets(&last.args));
        }
    }

    fn classify(&mut self, words: &[PsWord]) {
        let mut i = 0usize;
        while let Some(word) = words.get(i) {
            if word.quoted || word.is_group() {
                break;
            }
            let lower = word.lower();
            if lower.starts_with('$') || lower.starts_with('[') {
                if let Some(remainder) = ps_glued_assignment_value(&word.text) {
                    let mut rebuilt: Vec<PsWord> = Vec::with_capacity(words.len() - i);
                    if !remainder.is_empty() {
                        rebuilt.push(PsWord {
                            text: remainder.to_string(),
                            quoted: false,
                        });
                    }
                    rebuilt.extend_from_slice(&words[i + 1..]);
                    self.classify(&rebuilt);
                    return;
                }
            }
            if i == 0 && lower.starts_with(':') && lower.len() > 1 {
                i += 1;
                continue;
            }
            if lower == "foreach" && words.get(i + 1).is_some_and(PsWord::is_group) {
                i += 1;
                continue;
            }
            if lower != "foreach" && PS_KEYWORDS.contains(&lower.as_str()) {
                if matches!(
                    lower.as_str(),
                    "function" | "filter" | "workflow" | "configuration" | "class" | "enum"
                ) {
                    if let Some(name) = words.get(i + 1).filter(|w| !w.is_group()) {
                        self.out.functions.insert(name.lower());
                    }
                    i += 2;
                } else {
                    i += 1;
                }
                continue;
            }
            let assignment = words
                .get(i + 1)
                .is_some_and(|next| !next.quoted && ps_is_assignment_operator(&next.text));
            if (lower.starts_with('$') || lower.starts_with('[')) && assignment {
                i += 2;
                continue;
            }
            break;
        }
        let rest = &words[i.min(words.len())..];
        let Some(first) = rest.first() else {
            return;
        };

        let invoked = !first.quoted && (first.text == "&" || first.text == ".") && rest.len() > 1;
        let (name_word, args) = if invoked {
            (&rest[1], &rest[2..])
        } else {
            (first, &rest[1..])
        };

        let name_lower = name_word.lower();
        let expression_start = name_word.is_group()
            || name_lower.starts_with('$')
            || name_lower.starts_with('[')
            || name_lower.starts_with('-')
            || name_lower.starts_with('!')
            || name_lower.starts_with('@')
            || name_lower.starts_with('+')
            || name_lower.starts_with(',')
            || name_lower.chars().next().is_some_and(|c| c.is_ascii_digit())
            || (name_word.quoted && !invoked);

        if invoked && (name_word.is_group() || name_lower.starts_with('$')) {
            self.out.commands.push(PsCommand {
                raw_name: name_word.text.clone(),
                written: name_lower.clone(),
                name: name_lower,
                args: args.to_vec(),
                dynamic: true,
                native: false,
                piped_targets: Vec::new(),
            });
            return;
        }

        if expression_start {
            let text = rest
                .iter()
                .map(|w| if w.is_group() { "(...)".to_string() } else { w.lower() })
                .collect::<Vec<_>>()
                .join(" ");
            self.out.expressions.push(text);
            if let Some(offset) = rest
                .iter()
                .skip(1)
                .position(|w| !w.quoted && !w.is_group() && ps_is_cmdlet_name(&w.lower()))
            {
                self.classify(&rest[offset + 1..]);
            }
            return;
        }

        let written = name_lower;
        let (name, native) = match ps_resolve_alias(&written) {
            Some(canonical) => (canonical.to_string(), false),
            None => {
                let path_like = written.contains(['/', ':'])
                    || written.starts_with(['.', '~', '\\']);
                let bare = written.rsplit('\\').next().unwrap_or(&written).to_string();
                if !path_like && ps_is_cmdlet_name(&bare) {
                    (bare, false)
                } else {
                    (written.clone(), true)
                }
            }
        };
        let payloads: Vec<String> = if !native && name == "invoke-expression" {
            args.iter()
                .filter(|a| a.quoted && !a.text.contains('$'))
                .map(|a| a.text.clone())
                .collect()
        } else if native && matches!(ps_native_base(&written).as_str(), "powershell" | "pwsh") {
            args.iter()
                .position(|a| {
                    a.is_flag() && {
                        let lower = a.lower();
                        let flag = lower.split(':').next().unwrap_or(&lower).to_string();
                        flag == "-c" || (flag.len() >= 4 && "-command".starts_with(flag.as_str()))
                    }
                })
                .map(|pos| {
                    vec![
                        args[pos + 1..]
                            .iter()
                            .filter(|a| !a.is_group())
                            .map(|a| a.text.as_str())
                            .collect::<Vec<_>>()
                            .join(" "),
                    ]
                })
                .unwrap_or_default()
        } else {
            Vec::new()
        };
        self.out.commands.push(PsCommand {
            raw_name: name_word.text.clone(),
            written,
            name,
            args: args.to_vec(),
            dynamic: false,
            native,
            piped_targets: Vec::new(),
        });
        for payload in payloads {
            self.absorb_payload(&payload);
        }
    }
}

fn ps_glued_assignment_value(text: &str) -> Option<&str> {
    for (idx, ch) in text.char_indices() {
        match ch {
            '[' if idx > 0 => return None,
            '(' | '\'' | '"' | '{' => return None,
            '=' => {
                if idx == 0 || text[idx + 1..].starts_with('=') {
                    return None;
                }
                return Some(&text[idx + 1..]);
            }
            _ => {}
        }
    }
    None
}

fn ps_listing_targets(args: &[PsWord]) -> Vec<String> {
    let mut targets = ps_remove_targets(args);
    if targets.is_empty() {
        targets.push(".".to_string());
    }
    targets
}

const PS_KEYWORDS: &[&str] = &[
    "begin", "break", "catch", "class", "configuration", "continue", "data", "default", "do",
    "dynamicparam", "else", "elseif", "end", "enum", "exit", "filter", "finally", "for",
    "foreach", "function", "if", "in", "inlinescript", "parallel", "param", "process", "return",
    "sequence", "switch", "throw", "trap", "try", "until", "using", "while", "workflow",
];

const PS_APPROVED_VERBS: &[&str] = &[
    "add", "approve", "assert", "backup", "block", "build", "checkpoint", "clear", "close",
    "compare", "complete", "compress", "confirm", "connect", "convert", "convertfrom",
    "convertto", "copy", "debug", "deny", "deploy", "disable", "disconnect", "dismount", "edit",
    "enable", "enter", "exit", "expand", "export", "find", "foreach", "format", "get", "grant",
    "group", "hide", "import", "initialize", "install", "invoke", "join", "limit", "lock",
    "measure", "merge", "mount", "move", "new", "open", "optimize", "out", "ping", "pop",
    "protect", "publish", "push", "read", "receive", "redo", "register", "remove", "rename",
    "repair", "request", "reset", "resize", "resolve", "restart", "restore", "resume", "revoke",
    "save", "search", "select", "send", "set", "show", "skip", "sort", "split", "start", "step",
    "stop", "submit", "suspend", "switch", "sync", "tee", "test", "trace", "unblock", "undo",
    "uninstall", "unlock", "unprotect", "unpublish", "unregister", "update", "use", "wait",
    "watch", "where", "write",
];

const PS_LOW_VERBS: &[&str] = &[
    "assert", "compare", "confirm", "convert", "convertfrom", "convertto", "debug", "exit",
    "export", "find", "foreach", "format", "get", "group", "hide", "import", "join", "limit",
    "measure", "out", "ping", "pop", "push", "read", "receive", "resolve", "search", "select",
    "show", "skip", "sort", "split", "step", "switch", "tee", "test", "trace", "use", "wait",
    "watch", "where", "write",
];

const PS_HIGH_VERBS: &[&str] = &[
    "block", "checkpoint", "connect", "deny", "deploy", "disable", "disconnect", "dismount",
    "enable", "grant", "initialize", "install", "invoke", "mount", "optimize", "publish",
    "register", "reset", "resize", "restart", "restore", "revoke", "send", "uninstall",
    "unpublish", "unregister",
];

const PS_REGISTRY_PREFIXES: &[&str] = &[
    "hklm:",
    "hkcu:",
    "hkcr:",
    "hku:",
    "hkcc:",
    "registry::",
    "microsoft.powershell.core\\registry::",
];

const PS_SESSION_PROVIDER_PREFIXES: &[&str] =
    &["env:", "variable:", "function:", "alias:", "cert:", "wsman:"];

const PS_NETWORK_OBJECT_TYPES: &[&str] = &[
    "net.webclient",
    "net.http.httpclient",
    "net.sockets.",
    "net.webrequest",
    "-comobject",
];

const PS_HIGH_EXPRESSIONS: &[(&str, &str)] = &[
    ("net.webclient", "System.Net.WebClient network access"),
    (".downloadstring", "downloading remote content"),
    (".downloadfile", "downloading remote content"),
    (".downloaddata", "downloading remote content"),
    ("net.http.httpclient", "HttpClient network access"),
    ("net.webrequest", "WebRequest network access"),
    ("net.sockets.", "raw socket access"),
    ("microsoft.win32.registry", "Windows registry access"),
    ("diagnostics.process]::start", "starting a process through .NET"),
    ("[scriptblock]::create", "creating a script block from a string"),
    ("invokecommand.invokescript", "invoking a script from a string"),
    ("invokecommand.newscriptblock", "creating a script block from a string"),
    ("[powershell]::create", "creating a nested PowerShell pipeline"),
    ("reflection.assembly]::load", "loading an assembly"),
    ("interopservices.marshal", "unmanaged memory access"),
    ("io.directory]::delete", "deleting a directory through .NET"),
    ("io.file]::delete", "deleting a file through .NET"),
];

const PS_MEDIUM_EXPRESSIONS: &[(&str, &str)] = &[
    ("io.file]::write", "writing a file through .NET"),
    ("io.file]::append", "writing a file through .NET"),
    ("io.file]::copy", "copying a file through .NET"),
    ("io.file]::move", "moving a file through .NET"),
    ("io.file]::replace", "replacing a file through .NET"),
    ("io.file]::create", "creating a file through .NET"),
    ("io.directory]::move", "moving a directory through .NET"),
    ("io.directory]::createdirectory", "creating a directory through .NET"),
];

const PS_COMMON_VALUE_PARAMS: &[&str] = &[
    "erroraction", "ea", "warningaction", "wa", "informationaction", "infa", "errorvariable",
    "ev", "warningvariable", "wv", "informationvariable", "iv", "outvariable", "ov",
    "outbuffer", "ob", "pipelinevariable", "pv", "credential", "filter", "include", "exclude",
    "stream", "encoding", "value", "inputobject", "delimiter", "width", "variable", "name",
    "newname", "itemtype", "type", "destination", "destinationpath", "path", "literalpath",
    "lp", "pspath", "filepath", "compressionlevel", "argumentlist", "args", "workingdirectory",
    "verb", "windowstyle", "redirectstandardoutput", "redirectstandarderror",
    "redirectstandardinput", "depth", "header", "usequotes",
];

fn ps_is_assignment_operator(text: &str) -> bool {
    matches!(text, "=" | "+=" | "-=" | "*=" | "/=" | "%=" | "??=")
}

fn ps_is_cmdlet_name(name: &str) -> bool {
    let bare = name.rsplit('\\').next().unwrap_or(name);
    let Some((verb, noun)) = bare.split_once('-') else {
        return false;
    };
    PS_APPROVED_VERBS.contains(&verb)
        && !noun.is_empty()
        && noun
            .chars()
            .all(|c| c.is_ascii_alphanumeric() || c == '_' || c == '-')
}

fn ps_resolve_alias(name: &str) -> Option<&'static str> {
    let canonical = match name {
        "%" | "foreach" => "foreach-object",
        "?" | "where" => "where-object",
        "ac" => "add-content",
        "cat" | "gc" | "type" => "get-content",
        "cd" | "chdir" | "sl" | "cd.." | "cd\\" => "set-location",
        "clc" => "clear-content",
        "clear" | "cls" => "clear-host",
        "clhy" => "clear-history",
        "cli" => "clear-item",
        "clp" => "clear-itemproperty",
        "clv" => "clear-variable",
        "compare" | "diff" => "compare-object",
        "copy" | "cp" | "cpi" => "copy-item",
        "cpp" => "copy-itemproperty",
        "cvpa" => "convert-path",
        "del" | "erase" | "rd" | "ri" | "rm" | "rmdir" => "remove-item",
        "dir" | "gci" | "ls" => "get-childitem",
        "echo" | "write" => "write-output",
        "epal" => "export-alias",
        "epcsv" => "export-csv",
        "etsn" => "enter-pssession",
        "exsn" => "exit-pssession",
        "fc" => "format-custom",
        "fhx" => "format-hex",
        "fl" => "format-list",
        "ft" => "format-table",
        "fw" => "format-wide",
        "gal" => "get-alias",
        "gbp" => "get-psbreakpoint",
        "gcb" => "get-clipboard",
        "gcim" => "get-ciminstance",
        "gcm" => "get-command",
        "gcs" => "get-pscallstack",
        "gdr" => "get-psdrive",
        "ghy" | "h" | "history" => "get-history",
        "gi" => "get-item",
        "gin" => "get-computerinfo",
        "gjb" => "get-job",
        "gl" | "pwd" => "get-location",
        "gm" => "get-member",
        "gmo" => "get-module",
        "gp" => "get-itemproperty",
        "gps" | "ps" => "get-process",
        "group" => "group-object",
        "gsn" => "get-pssession",
        "gsv" => "get-service",
        "gtz" => "get-timezone",
        "gu" => "get-unique",
        "gv" => "get-variable",
        "gwmi" => "get-wmiobject",
        "help" | "man" => "get-help",
        "icm" => "invoke-command",
        "iex" => "invoke-expression",
        "ihy" | "r" => "invoke-history",
        "ii" => "invoke-item",
        "ipal" => "import-alias",
        "ipcsv" => "import-csv",
        "ipmo" => "import-module",
        "irm" => "invoke-restmethod",
        "iwmi" => "invoke-wmimethod",
        "iwr" | "curl" | "wget" => "invoke-webrequest",
        "kill" | "spps" => "stop-process",
        "lp" => "out-printer",
        "md" | "mkdir" | "ni" => "new-item",
        "measure" => "measure-object",
        "mi" | "move" | "mv" => "move-item",
        "more" | "oh" => "out-host",
        "mp" => "move-itemproperty",
        "nal" => "new-alias",
        "ndr" => "new-psdrive",
        "nmo" => "new-module",
        "nsn" => "new-pssession",
        "nv" => "new-variable",
        "ogv" => "out-gridview",
        "pause" => "read-host",
        "popd" => "pop-location",
        "pushd" => "push-location",
        "rcjb" => "receive-job",
        "rdr" => "remove-psdrive",
        "ren" | "rni" => "rename-item",
        "rjb" => "remove-job",
        "rmo" => "remove-module",
        "rnp" => "rename-itemproperty",
        "rp" => "remove-itemproperty",
        "rsn" => "remove-pssession",
        "rv" => "remove-variable",
        "rvpa" => "resolve-path",
        "rwmi" => "remove-wmiobject",
        "sajb" => "start-job",
        "sal" => "set-alias",
        "saps" | "start" => "start-process",
        "sasv" => "start-service",
        "sc" => "set-content",
        "scb" => "set-clipboard",
        "select" => "select-object",
        "set" | "sv" => "set-variable",
        "shcm" => "show-command",
        "si" => "set-item",
        "sleep" => "start-sleep",
        "sls" => "select-string",
        "sort" => "sort-object",
        "sp" => "set-itemproperty",
        "spjb" => "stop-job",
        "spsv" => "stop-service",
        "stz" => "set-timezone",
        "swmi" => "set-wmiinstance",
        "tee" => "tee-object",
        "trcm" => "trace-command",
        "wjb" => "wait-job",
        _ => return None,
    };
    Some(canonical)
}

fn ps_cmdlet_base_level(name: &str) -> CommandRiskLevel {
    match name {
        "set-location" | "push-location" | "pop-location" | "set-variable" | "new-variable"
        | "remove-variable" | "clear-variable" | "clear-host" | "start-sleep" | "stop-job"
        | "remove-job" | "wait-job" | "receive-job" | "set-strictmode" | "set-psdebug"
        | "new-object" | "add-member" | "set-content" | "add-content" | "clear-content"
        | "out-file" | "export-csv" | "export-clixml" | "tee-object" | "remove-module"
        | "new-psdrive" | "remove-psdrive" | "new-timespan" | "new-guid" | "new-temporaryfile"
        | "set-alias" | "new-alias" | "update-typedata" | "update-formatdata"
        | "start-transcript" | "stop-transcript" | "register-argumentcompleter"
        | "new-module" | "new-scheduledtaskaction" | "new-scheduledtasktrigger"
        | "invoke-history" | "new-pssessionoption" => CommandRiskLevel::Low,
        "new-item" | "copy-item" | "move-item" | "rename-item" | "set-item"
        | "set-itemproperty" | "new-itemproperty" | "remove-itemproperty"
        | "rename-itemproperty" | "copy-itemproperty" | "move-itemproperty" | "clear-item"
        | "clear-itemproperty" | "expand-archive" | "compress-archive" | "stop-process"
        | "start-process" | "start-job" | "invoke-item" | "import-module" | "unblock-file"
        | "set-clipboard" | "out-printer" | "set-itempropertyvalue" => CommandRiskLevel::Medium,
        "remove-item" | "invoke-expression" | "invoke-webrequest" | "invoke-restmethod"
        | "invoke-command" | "invoke-wmimethod" | "invoke-cimmethod" | "start-bitstransfer"
        | "stop-computer" | "restart-computer" | "set-executionpolicy" | "set-service"
        | "new-service" | "remove-service" | "stop-service" | "start-service"
        | "restart-service" | "suspend-service" | "resume-service" | "set-mppreference"
        | "add-mppreference" | "remove-mppreference" | "install-module" | "install-package"
        | "install-script" | "uninstall-module" | "uninstall-package" | "update-module"
        | "update-help" | "save-module" | "save-script" | "register-scheduledtask"
        | "unregister-scheduledtask" | "set-scheduledtask" | "enable-psremoting"
        | "disable-psremoting" | "enter-pssession" | "new-pssession" | "set-acl" | "add-type"
        | "set-date" | "set-timezone" | "new-localuser" | "remove-localuser" | "set-localuser"
        | "add-localgroupmember" | "remove-localgroupmember"
        | "enable-windowsoptionalfeature" | "disable-windowsoptionalfeature"
        | "clear-recyclebin" | "clear-eventlog" | "remove-eventlog" | "checkpoint-computer"
        | "restore-computer" | "send-mailmessage" | "remove-wmiobject" | "set-wmiinstance"
        | "remove-ciminstance" | "set-ciminstance" | "new-ciminstance" | "register-wmievent"
        | "set-netfirewallrule" | "new-netfirewallrule" | "remove-netfirewallrule"
        | "disable-netadapter" | "set-netipaddress" | "new-netipaddress"
        | "remove-netipaddress" | "set-dnsclientserveraddress" | "add-computer"
        | "remove-computer" | "rename-computer" | "set-processmitigation"
        | "format-volume" | "clear-disk" | "initialize-disk" | "remove-partition" => {
            CommandRiskLevel::High
        }
        other => {
            let verb = other.split('-').next().unwrap_or(other);
            if PS_LOW_VERBS.contains(&verb) {
                CommandRiskLevel::Low
            } else if PS_HIGH_VERBS.contains(&verb) {
                CommandRiskLevel::High
            } else {
                CommandRiskLevel::Medium
            }
        }
    }
}

fn ps_risk_rank(level: CommandRiskLevel) -> u8 {
    match level {
        CommandRiskLevel::Low => 0,
        CommandRiskLevel::Medium => 1,
        CommandRiskLevel::High => 2,
    }
}

fn ps_is_registry_path(value: &str) -> bool {
    let lower = value.to_ascii_lowercase();
    PS_REGISTRY_PREFIXES.iter().any(|p| lower.starts_with(p))
}

fn ps_is_provider_path(value: &str) -> bool {
    let lower = value.to_ascii_lowercase();
    ps_is_registry_path(&lower)
        || PS_SESSION_PROVIDER_PREFIXES
            .iter()
            .any(|p| lower.starts_with(p))
}

fn ps_param_name(word: &PsWord) -> Option<(String, Option<String>)> {
    if !word.is_flag() {
        return None;
    }
    let body = &word.text[1..];
    match body.split_once(':') {
        Some((name, value)) => Some((name.to_ascii_lowercase(), Some(value.to_string()))),
        None => Some((body.to_ascii_lowercase(), None)),
    }
}

fn ps_param_matches(given: &str, full: &str) -> bool {
    !given.is_empty() && (given == full || (given.len() >= 2 && full.starts_with(given)))
}

struct PsArguments {
    positionals: Vec<String>,
    named: Vec<(String, String)>,
}

impl PsArguments {
    fn parse(args: &[PsWord]) -> Self {
        let mut parsed = Self {
            positionals: Vec::new(),
            named: Vec::new(),
        };
        let mut i = 0usize;
        while i < args.len() {
            let word = &args[i];
            if word.is_group() {
                i += 1;
                continue;
            }
            if let Some((name, inline)) = ps_param_name(word) {
                let takes_value = PS_COMMON_VALUE_PARAMS
                    .iter()
                    .any(|full| ps_param_matches(&name, full));
                match inline {
                    Some(value) => parsed.named.push((name, value)),
                    None if takes_value => {
                        if let Some(next) = args.get(i + 1) {
                            if !next.is_group() && !next.is_flag() {
                                parsed.named.push((name, next.text.clone()));
                                i += 1;
                            }
                        }
                    }
                    None => {}
                }
                i += 1;
                continue;
            }
            parsed.positionals.push(word.text.clone());
            i += 1;
        }
        parsed
    }

    fn named(&self, fulls: &[&str]) -> Option<&str> {
        self.named
            .iter()
            .find(|(name, _)| fulls.iter().any(|full| ps_param_matches(name, full)))
            .map(|(_, value)| value.as_str())
    }
}

fn ps_split_list(value: &str) -> Vec<String> {
    value
        .split(',')
        .map(|piece| piece.trim().to_string())
        .filter(|piece| !piece.is_empty())
        .collect()
}

fn ps_has_recurse(args: &[PsWord]) -> bool {
    args.iter().filter(|w| w.is_flag()).any(|w| {
        let lower = w.lower();
        let name = lower.split(':').next().unwrap_or(&lower);
        (name.len() >= 2 && "-recurse".starts_with(name) && !lower.ends_with(":$false"))
            || name == "-rf"
            || name == "-fr"
    })
}

fn ps_remove_targets(args: &[PsWord]) -> Vec<String> {
    let parsed = PsArguments::parse(args);
    let mut out = Vec::new();
    for (name, value) in &parsed.named {
        if ["path", "literalpath", "lp", "pspath"]
            .iter()
            .any(|full| ps_param_matches(name, full))
        {
            out.extend(ps_split_list(value));
        }
    }
    for positional in &parsed.positionals {
        out.extend(ps_split_list(positional));
    }
    out
}

fn ps_expand_home(value: &str) -> String {
    if value == "~" {
        if let Some(home) = home_dir() {
            return home.to_string_lossy().into_owned();
        }
    }
    if let Some(rest) = value.strip_prefix("~/").or_else(|| value.strip_prefix("~\\")) {
        if let Some(home) = home_dir() {
            return home.join(rest).to_string_lossy().into_owned();
        }
    }
    value.to_string()
}

fn ps_expand_path(text: &str, cwd: &Path) -> Option<PathBuf> {
    let split = text.find(['\\', '/']).unwrap_or(text.len());
    let (head, rest) = text.split_at(split);
    let env_dir = |names: &[&str]| -> Option<PathBuf> {
        names
            .iter()
            .find_map(|name| std::env::var_os(name))
            .map(PathBuf::from)
    };
    let base = match head.to_ascii_lowercase().as_str() {
        "~" | "$home" | "${home}" | "$env:userprofile" | "${env:userprofile}" | "$env:home" => {
            home_dir()
        }
        "$pwd" | "$psscriptroot" => Some(cwd.to_path_buf()),
        "$env:systemroot" | "${env:systemroot}" | "$env:windir" | "${env:windir}" => {
            env_dir(&["SystemRoot", "windir"])
        }
        "$env:systemdrive" | "${env:systemdrive}" => {
            env_dir(&["SystemDrive"]).map(|d| PathBuf::from(format!("{}\\", d.display())))
        }
        "$env:programfiles" | "${env:programfiles}" => env_dir(&["ProgramFiles"]),
        "$env:programdata" | "${env:programdata}" => env_dir(&["ProgramData"]),
        "$env:appdata" | "${env:appdata}" => env_dir(&["APPDATA"]),
        "$env:localappdata" | "${env:localappdata}" => env_dir(&["LOCALAPPDATA"]),
        "$env:temp" | "${env:temp}" | "$env:tmp" | "${env:tmp}" => Some(std::env::temp_dir()),
        other if other.starts_with('$') => return None,
        _ => return Some(PathBuf::from(text)),
    }?;
    let tail = rest.trim_start_matches(['\\', '/']);
    Some(if tail.is_empty() { base } else { base.join(tail) })
}

fn ps_protected_system_dirs() -> Vec<PathBuf> {
    let mut dirs: Vec<PathBuf> = Vec::new();
    #[cfg(target_os = "windows")]
    {
        for var in ["SystemRoot", "windir", "ProgramFiles", "ProgramFiles(x86)", "ProgramData"] {
            if let Some(value) = std::env::var_os(var) {
                dirs.push(PathBuf::from(value));
            }
        }
        if let Some(root) = std::env::var_os("SystemRoot") {
            dirs.push(PathBuf::from(root).join("System32"));
        }
        if let Some(drive) = std::env::var_os("SystemDrive") {
            dirs.push(PathBuf::from(format!("{}\\Users", drive.to_string_lossy())));
        }
        for fallback in [
            "C:\\Windows",
            "C:\\Windows\\System32",
            "C:\\Program Files",
            "C:\\Program Files (x86)",
            "C:\\ProgramData",
            "C:\\Users",
        ] {
            dirs.push(PathBuf::from(fallback));
        }
    }
    #[cfg(not(target_os = "windows"))]
    {
        for dir in [
            "/bin", "/boot", "/dev", "/etc", "/home", "/lib", "/lib64", "/opt", "/proc", "/root",
            "/sbin", "/sys", "/usr", "/var", "/System", "/Library", "/Applications", "/Users",
        ] {
            dirs.push(PathBuf::from(dir));
        }
    }
    dirs
}

fn ps_native_segment(base: &str, args: &[PsWord]) -> String {
    let quote = match ShellSyntax::native() {
        ShellSyntax::Cmd => '"',
        ShellSyntax::Posix => '\'',
    };
    let mut segment = base.to_string();
    for arg in args {
        if arg.is_group() {
            continue;
        }
        segment.push(' ');
        let needs_quotes = arg.quoted
            || arg.text.chars().any(|c| {
                c.is_whitespace() || matches!(c, ';' | '|' | '&' | '<' | '>' | '`' | '^' | '"' | '\'')
            });
        if needs_quotes {
            segment.push(quote);
            segment.push_str(&arg.text.replace(quote, ""));
            segment.push(quote);
        } else {
            segment.push_str(&arg.text);
        }
    }
    segment
}

fn ps_native_base(raw_name: &str) -> String {
    let base_owned = command_basename(raw_name).to_ascii_lowercase();
    strip_windows_exe_suffix(&base_owned).to_string()
}

fn ps_expression_level(expression: &str) -> Option<(CommandRiskLevel, String)> {
    if let Some((_, what)) = PS_HIGH_EXPRESSIONS
        .iter()
        .find(|(needle, _)| expression.contains(needle))
    {
        return Some((CommandRiskLevel::High, (*what).to_string()));
    }
    if expression.contains("environment]::setenvironmentvariable")
        && (expression.contains("machine") || expression.contains("user"))
    {
        return Some((
            CommandRiskLevel::High,
            "persisting an environment variable for the user or machine".to_string(),
        ));
    }
    PS_MEDIUM_EXPRESSIONS
        .iter()
        .find(|(needle, _)| expression.contains(needle))
        .map(|(_, what)| (CommandRiskLevel::Medium, (*what).to_string()))
}

fn ps_cmdlet_write_targets(command: &PsCommand) -> Vec<String> {
    let parsed = PsArguments::parse(&command.args);
    let path_named = |parsed: &PsArguments| {
        parsed
            .named(&["path", "literalpath", "lp", "pspath", "filepath"])
            .map(str::to_string)
    };
    let first = parsed.positionals.first().cloned();
    let second = parsed.positionals.get(1).cloned();
    let mut out: Vec<String> = Vec::new();
    match command.name.as_str() {
        "set-content" | "add-content" | "out-file" | "export-csv" | "export-clixml"
        | "tee-object" | "clear-content" => {
            if command.name == "tee-object" && parsed.named(&["variable"]).is_some() {
                return out;
            }
            if let Some(target) = path_named(&parsed).or(first) {
                out.extend(ps_split_list(&target));
            }
        }
        "new-item" => {
            let base = path_named(&parsed).or(first);
            match (base, parsed.named(&["name"])) {
                (Some(dir), Some(name)) => {
                    out.push(Path::new(&dir).join(name).to_string_lossy().into_owned())
                }
                (None, Some(name)) => out.push(name.to_string()),
                (Some(path), None) => out.extend(ps_split_list(&path)),
                (None, None) => {}
            }
        }
        "copy-item" | "move-item" => {
            if let Some(dest) = parsed.named(&["destination"]).map(str::to_string).or(second) {
                out.push(dest);
            }
        }
        "rename-item" => {
            let source = path_named(&parsed).or(first);
            let new_name = parsed.named(&["newname"]).map(str::to_string).or(second);
            if let (Some(source), Some(new_name)) = (source, new_name) {
                let parent = Path::new(&source)
                    .parent()
                    .map(Path::to_path_buf)
                    .unwrap_or_default();
                out.push(parent.join(new_name).to_string_lossy().into_owned());
            }
        }
        "expand-archive" | "compress-archive" => {
            if let Some(dest) = parsed
                .named(&["destinationpath"])
                .map(str::to_string)
                .or(second)
            {
                out.push(dest);
            }
        }
        _ => {}
    }
    out
}

impl SecurityPolicy {
    fn ps_allowlisted_native(&self, raw_name: &str) -> bool {
        let base = ps_native_base(raw_name);
        self.allowed_commands
            .iter()
            .any(|allowed| is_allowlist_entry_match(allowed, raw_name, &base))
    }

    fn ps_explicitly_allowed(&self, command: &PsCommand) -> bool {
        if command.dynamic {
            return false;
        }
        self.allowed_commands.iter().any(|allowed| {
            let entry = strip_wrapping_quotes(allowed).trim();
            if entry.is_empty() || entry == "*" {
                return false;
            }
            if command.native {
                let base = ps_native_base(&command.raw_name);
                return is_allowlist_entry_match(entry, &command.raw_name, &base);
            }
            let lower = entry.to_ascii_lowercase();
            lower == command.name || lower == command.written
        })
    }

    fn ps_command_level(
        &self,
        command: &PsCommand,
        functions: &std::collections::HashSet<String>,
    ) -> Result<(CommandRiskLevel, String), String> {
        if command.dynamic {
            return Ok((
                CommandRiskLevel::High,
                format!(
                    "dynamic invocation `& {}` whose target cannot be validated",
                    command.raw_name
                ),
            ));
        }
        if functions.contains(&command.written) {
            return Ok((CommandRiskLevel::Low, format!("`{}`", command.raw_name)));
        }
        if command.native {
            return self.ps_native_level(command);
        }
        let label = format!("`{}`", command.raw_name);
        let args_lower: Vec<String> = command
            .args
            .iter()
            .filter(|w| !w.is_group())
            .map(PsWord::lower)
            .collect();
        let mut level = ps_cmdlet_base_level(&command.name);
        match command.name.as_str() {
            "set-item" | "new-item" | "remove-item" | "clear-item" | "rename-item"
            | "copy-item" | "move-item" | "set-itemproperty" | "new-itemproperty"
            | "remove-itemproperty" | "rename-itemproperty" | "copy-itemproperty"
            | "move-itemproperty" | "clear-itemproperty" | "set-itempropertyvalue" => {
                if args_lower.iter().any(|a| ps_is_registry_path(a)) {
                    return Ok((
                        CommandRiskLevel::High,
                        format!("{label} writing to the Windows registry"),
                    ));
                }
                let session_only = !args_lower.is_empty()
                    && args_lower
                        .iter()
                        .filter(|a| !a.starts_with('-'))
                        .take(1)
                        .all(|a| {
                            PS_SESSION_PROVIDER_PREFIXES
                                .iter()
                                .any(|p| a.starts_with(p))
                        });
                if session_only {
                    level = CommandRiskLevel::Low;
                }
            }
            "start-process" => {
                let parsed = PsArguments::parse(&command.args);
                let elevated = parsed
                    .named(&["verb"])
                    .is_some_and(|v| v.eq_ignore_ascii_case("runas"));
                if elevated {
                    return Ok((
                        CommandRiskLevel::High,
                        "Start-Process -Verb RunAs (elevation)".to_string(),
                    ));
                }
                let target = parsed
                    .named(&["filepath", "path"])
                    .map(str::to_string)
                    .or_else(|| parsed.positionals.first().cloned());
                match target {
                    Some(target) if !target.starts_with('$') => {
                        if !self.ps_allowlisted_native(&target) {
                            return Err(format!(
                                "Command not allowed by security policy: Start-Process target `{target}` is not on the command allowlist ([autonomy].allowed_commands)."
                            ));
                        }
                        let base = ps_native_base(&target);
                        let nested = self.command_risk_level(&base);
                        if ps_risk_rank(nested) > ps_risk_rank(level) {
                            level = nested;
                        }
                    }
                    _ => {
                        return Ok((
                            CommandRiskLevel::High,
                            "Start-Process with a target that cannot be validated".to_string(),
                        ));
                    }
                }
            }
            "new-object" => {
                let joined = args_lower.join(" ");
                if PS_NETWORK_OBJECT_TYPES.iter().any(|t| joined.contains(t)) {
                    return Ok((
                        CommandRiskLevel::High,
                        "New-Object creating a network client or COM automation object"
                            .to_string(),
                    ));
                }
            }
            _ => {}
        }
        Ok((level, label))
    }

    fn ps_native_level(&self, command: &PsCommand) -> Result<(CommandRiskLevel, String), String> {
        let base = ps_native_base(&command.raw_name);
        if !self.ps_allowlisted_native(&command.raw_name) {
            return Err(format!(
                "Command not allowed by security policy: `{}` is neither a PowerShell cmdlet nor on the command allowlist ([autonomy].allowed_commands).",
                command.raw_name
            ));
        }
        let args_lower: Vec<String> = command
            .args
            .iter()
            .filter(|w| !w.is_group())
            .map(PsWord::lower)
            .collect();
        if !self.is_args_safe(&base, &args_lower) {
            return Err(format!(
                "Command not allowed by security policy: unsafe arguments for `{base}`."
            ));
        }
        if matches!(base.as_str(), "powershell" | "pwsh")
            && args_lower.iter().any(|a| {
                let name = a.split(':').next().unwrap_or(a);
                name == "-e"
                    || name == "-ec"
                    || (name.len() >= 4 && "-encodedcommand".starts_with(name))
            })
        {
            return Ok((
                CommandRiskLevel::High,
                "nested -EncodedCommand, which hides the script from validation".to_string(),
            ));
        }
        let level = self.command_risk_level(&ps_native_segment(&base, &command.args));
        Ok((level, format!("`{base}`")))
    }

    fn ps_protected_target(&self, raw: &str, cwd: &Path) -> Option<&'static str> {
        let trimmed = raw.trim();
        let without_glob = trimmed.trim_end_matches('*');
        let stripped = without_glob.trim_end_matches(['\\', '/']);
        let absolute = if stripped.is_empty() {
            if without_glob.starts_with(['\\', '/']) {
                return Some("a drive or filesystem root");
            }
            cwd.to_path_buf()
        } else {
            let expanded = ps_expand_path(stripped, cwd)?;
            if expanded.is_absolute() {
                expanded
            } else {
                cwd.join(expanded)
            }
        };
        let normal = lexically_normalise(&absolute);
        if normal.parent().is_none() {
            return Some("a drive or filesystem root");
        }
        if let Some(home) = home_dir() {
            if crate::util::path_is_within(&home, &normal) {
                return Some("the user's home directory or one of its parents");
            }
        }
        if ps_protected_system_dirs()
            .iter()
            .any(|dir| crate::util::path_is_within(dir, &normal))
        {
            return Some("a system directory or one of its parents");
        }
        if crate::util::path_is_within(&self.workspace_dir(), &normal) {
            return Some("the workspace root or one of its parent directories");
        }
        let in_git_dir = normal.components().any(|component| {
            matches!(component, std::path::Component::Normal(part)
                if part.to_string_lossy().eq_ignore_ascii_case(".git"))
        });
        if in_git_dir {
            return Some("a .git directory");
        }
        None
    }

    fn powershell_catastrophic_reason(&self, analysis: &PsAnalysis, cwd: &Path) -> Option<String> {
        for command in &analysis.commands {
            if command.dynamic || analysis.functions.contains(&command.written) {
                continue;
            }
            if command.native {
                let segment = ps_native_segment(&ps_native_base(&command.raw_name), &command.args);
                if Self::is_catastrophic_command(&segment) {
                    return Some(format!(
                        "`{}` is an irreversible destructive command",
                        command.raw_name
                    ));
                }
                continue;
            }
            match command.name.as_str() {
                "format-volume" | "clear-disk" | "initialize-disk" | "remove-partition" => {
                    return Some(format!(
                        "`{}` destroys disk or volume data",
                        command.raw_name
                    ));
                }
                "remove-item" if ps_has_recurse(&command.args) => {
                    let mut targets = ps_remove_targets(&command.args);
                    if targets.is_empty() {
                        targets = command.piped_targets.clone();
                    }
                    for target in targets {
                        if let Some(what) = self.ps_protected_target(&target, cwd) {
                            return Some(format!(
                                "recursive deletion of {what} (`{target}`)"
                            ));
                        }
                    }
                }
                _ => {}
            }
        }
        None
    }

    pub fn validate_powershell_execution(
        &self,
        script: &str,
        approved: bool,
        cwd: &Path,
    ) -> Result<CommandRiskLevel, String> {
        let analysis = PsParser::analyze(script);
        if let Some(reason) = self.powershell_catastrophic_reason(&analysis, cwd) {
            tracing::error!(
                "Security: refused irreversible/destructive PowerShell operation regardless of policy state"
            );
            return Err(format!(
                "Command blocked: {reason}. This irreversible/destructive operation is never permitted."
            ));
        }
        if self.autonomy == AutonomyLevel::ReadOnly {
            return Err("Command blocked: autonomy level is ReadOnly".into());
        }
        if !self.is_command_policy_enabled() {
            return Ok(CommandRiskLevel::Low);
        }

        let mut risk = CommandRiskLevel::Low;
        let mut high_reasons: Vec<String> = Vec::new();
        let mut medium_reasons: Vec<String> = Vec::new();
        let mut high_all_explicit = true;
        for command in &analysis.commands {
            let (level, reason) = self.ps_command_level(command, &analysis.functions)?;
            match level {
                CommandRiskLevel::High => {
                    if !self.ps_explicitly_allowed(command) {
                        high_all_explicit = false;
                    }
                    high_reasons.push(reason);
                }
                CommandRiskLevel::Medium => medium_reasons.push(reason),
                CommandRiskLevel::Low => {}
            }
            if ps_risk_rank(level) > ps_risk_rank(risk) {
                risk = level;
            }
        }
        for expression in &analysis.expressions {
            if let Some((level, reason)) = ps_expression_level(expression) {
                match level {
                    CommandRiskLevel::High => {
                        high_all_explicit = false;
                        high_reasons.push(reason);
                    }
                    CommandRiskLevel::Medium => medium_reasons.push(reason),
                    CommandRiskLevel::Low => {}
                }
                if ps_risk_rank(level) > ps_risk_rank(risk) {
                    risk = level;
                }
            }
        }
        high_reasons.dedup();
        medium_reasons.dedup();

        let has_wildcard = self.allowed_commands.iter().any(|c| c.trim() == "*");
        if has_wildcard && !self.block_high_risk_commands {
            return Ok(risk);
        }

        if risk == CommandRiskLevel::High {
            if self.block_high_risk_commands && !high_all_explicit {
                return Err(format!(
                    "Command blocked: high-risk PowerShell operation ({}) is disallowed by policy. Use a dedicated tool instead (for example delete_path to delete files or directories), or ask the user to add the cmdlet to [autonomy].allowed_commands.",
                    high_reasons.join("; ")
                ));
            }
            if self.autonomy == AutonomyLevel::Supervised && !approved {
                return Err(format!(
                    "Command requires explicit approval (approved=true): high-risk operation ({})",
                    high_reasons.join("; ")
                ));
            }
        }

        if risk == CommandRiskLevel::Medium
            && self.autonomy == AutonomyLevel::Supervised
            && self.require_approval_for_medium_risk
            && !approved
        {
            return Err(format!(
                "Command requires explicit approval (approved=true): medium-risk operation ({})",
                medium_reasons.join("; ")
            ));
        }

        Ok(risk)
    }

    pub fn forbidden_path_argument_powershell(&self, script: &str, cwd: &Path) -> Option<String> {
        if !self.is_command_policy_enabled() {
            return None;
        }
        let analysis = PsParser::analyze(script);
        let check = |raw: &str| -> Option<String> {
            let value = raw.trim();
            if value.is_empty()
                || value.contains("://")
                || ps_is_provider_path(value)
                || is_safe_shell_device_path(value)
                || value.eq_ignore_ascii_case("$null")
            {
                return None;
            }
            let expanded = ps_expand_path(value, cwd)?;
            let text = expanded.to_string_lossy().into_owned();
            if !(expanded.is_absolute() || looks_like_path(&text)) {
                return None;
            }
            if self.is_path_allowed_from(&text, cwd) {
                None
            } else {
                Some(value.to_string())
            }
        };
        for target in &analysis.redirect_targets {
            if let Some(blocked) = check(target.as_str()) {
                return Some(blocked);
            }
        }
        for command in &analysis.commands {
            if command.native && looks_like_path(&command.raw_name) {
                if let Some(blocked) = check(command.raw_name.as_str()) {
                    return Some(blocked);
                }
            }
            for arg in &command.args {
                if arg.is_group() {
                    continue;
                }
                let candidate = if arg.is_flag() {
                    match arg.text.split_once(':') {
                        Some((_, value)) => value.to_string(),
                        None => continue,
                    }
                } else {
                    arg.text.clone()
                };
                let pieces = if arg.quoted {
                    vec![candidate]
                } else {
                    ps_split_list(&candidate)
                };
                for piece in pieces {
                    if let Some(blocked) = check(piece.as_str()) {
                        return Some(blocked);
                    }
                }
            }
        }
        None
    }

    pub fn powershell_write_targets(&self, script: &str) -> Vec<String> {
        let analysis = PsParser::analyze(script);
        let mut targets: Vec<String> = analysis.redirect_targets.clone();
        for command in &analysis.commands {
            if command.native || command.dynamic || analysis.functions.contains(&command.written) {
                continue;
            }
            targets.extend(ps_cmdlet_write_targets(command));
        }
        targets
            .into_iter()
            .map(|t| t.trim().to_string())
            .filter(|t| {
                !t.is_empty()
                    && !t.starts_with('$')
                    && !t.contains(PS_GROUP)
                    && !ps_is_provider_path(t)
                    && !is_safe_shell_device_path(t)
            })
            .map(|t| ps_expand_home(&t))
            .collect()
    }
}
