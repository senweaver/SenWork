// SPDX-License-Identifier: MIT
// Copyright (c) 2025-2026 SenWeaver
// Licensed under the MIT License.

use super::command::{self, Dialect, ShellPattern};
use super::store;
use super::targets::{self, ArgPattern, FileTarget, PathPattern};
use chrono::{DateTime, Utc};
use parking_lot::Mutex;
use serde::Serialize;
use serde_json::Value;
use sha2::{Digest, Sha256};
use std::collections::{BTreeSet, HashMap};
use std::path::{Path, PathBuf};
use std::sync::{Arc, OnceLock};
use std::time::{Duration, Instant};

const SESSION_KEY_PREFIX: &str = "gw_";
const MAX_SESSION_SCOPES: usize = 512;
const MAX_RULES_PER_SESSION: usize = 512;
const MAX_TOOL_NAME_CHARS: usize = 200;
const MAX_PATTERN_CHARS: usize = 4096;
const MAX_FEEDBACK_CHARS: usize = 2000;
const NOTE_TTL: Duration = Duration::from_secs(30 * 60);
const MAX_NOTES: usize = 1024;

const KNOWN_FILE_TOOLS: &[&str] = &[
    "file_write",
    "file_edit",
    "patch_apply",
    "notebook_edit",
    "apply_edit",
    "glob_edit",
    "lsp_rename",
    "lsp_format",
    "code_xfile_refactor",
    "copy_path",
    "move_path",
    "delete_path",
    "create_directory",
    "restore_file",
];

const ASK_TOOLS: &[&str] = &["ask_question", "ask_user", "AskQuestion", "AskUserQuestion"];

#[derive(Debug, Clone, Copy, PartialEq, Eq, Hash, Serialize)]
#[serde(rename_all = "lowercase")]
pub enum RuleDecision {
    Allow,
    Deny,
    Ask,
}

impl RuleDecision {
    pub fn parse(raw: &str) -> Option<Self> {
        match raw.trim().to_ascii_lowercase().as_str() {
            "allow" => Some(Self::Allow),
            "deny" => Some(Self::Deny),
            "ask" => Some(Self::Ask),
            _ => None,
        }
    }

    fn as_str(self) -> &'static str {
        match self {
            Self::Allow => "allow",
            Self::Deny => "deny",
            Self::Ask => "ask",
        }
    }
}

#[derive(Debug, Clone, Copy, PartialEq, Eq, Hash, Serialize)]
#[serde(rename_all = "lowercase")]
pub enum RuleScope {
    Session,
    Project,
    Global,
}

impl RuleScope {
    pub fn parse(raw: &str) -> Option<Self> {
        match raw.trim().to_ascii_lowercase().as_str() {
            "session" | "always" => Some(Self::Session),
            "project" | "workspace" => Some(Self::Project),
            "global" | "user" => Some(Self::Global),
            _ => None,
        }
    }

    fn as_str(self) -> &'static str {
        match self {
            Self::Session => "session",
            Self::Project => "project",
            Self::Global => "global",
        }
    }
}

#[derive(Debug, Clone, PartialEq, Serialize)]
#[serde(rename_all = "camelCase")]
pub struct ApprovalRule {
    pub id: String,
    pub tool: String,
    pub pattern: Option<String>,
    pub decision: RuleDecision,
    pub scope: RuleScope,
    pub created_at: DateTime<Utc>,
}

impl ApprovalRule {
    fn new(tool: String, pattern: Option<String>, decision: RuleDecision, scope: RuleScope) -> Self {
        Self {
            id: format!("r_{}", uuid::Uuid::new_v4().simple()),
            tool,
            pattern,
            decision,
            scope,
            created_at: Utc::now(),
        }
    }

    fn describe(&self) -> String {
        describe_tool_pattern(&self.tool, self.pattern.as_deref())
    }

    fn same_as(&self, other: &ApprovalRule) -> bool {
        self.tool == other.tool && self.pattern == other.pattern && self.decision == other.decision
    }
}

#[derive(Debug, Clone, Serialize)]
#[serde(rename_all = "camelCase")]
pub struct RuleView {
    #[serde(flatten)]
    rule: ApprovalRule,
    active: bool,
    #[serde(skip_serializing_if = "Option::is_none")]
    session_key: Option<String>,
}

impl RuleView {
    fn new(rule: ApprovalRule, active: bool, session_key: Option<String>) -> Self {
        Self {
            rule,
            active,
            session_key,
        }
    }
}

#[derive(Debug, Serialize)]
#[serde(rename_all = "camelCase")]
pub struct RuleListing {
    rules: Vec<RuleView>,
    project_path: Option<String>,
    global_path: Option<String>,
    project_trusted: bool,
}

#[derive(Debug, Clone, PartialEq, Eq, Serialize)]
#[serde(rename_all = "camelCase")]
pub struct SuggestedRule {
    tool: String,
    pattern: Option<String>,
}

impl SuggestedRule {
    fn describe(&self) -> String {
        describe_tool_pattern(&self.tool, self.pattern.as_deref())
    }
}

#[derive(Debug, Serialize)]
#[serde(rename_all = "camelCase")]
pub struct CallSuggestion {
    tool_name: String,
    kind: &'static str,
    suggestions: Vec<SuggestedRule>,
}

#[derive(Debug)]
pub enum RuleError {
    Invalid(String),
    NotFound,
    Unavailable(String),
    Io(String),
}

impl RuleError {
    pub fn status_code(&self) -> u16 {
        match self {
            Self::Invalid(_) => 400,
            Self::NotFound => 404,
            Self::Unavailable(_) => 503,
            Self::Io(_) => 500,
        }
    }

    pub fn code(&self) -> &'static str {
        match self {
            Self::Invalid(_) => "invalid_rule",
            Self::NotFound => "rule_not_found",
            Self::Unavailable(_) => "rules_unavailable",
            Self::Io(_) => "rules_io_error",
        }
    }
}

impl std::fmt::Display for RuleError {
    fn fmt(&self, f: &mut std::fmt::Formatter<'_>) -> std::fmt::Result {
        match self {
            Self::Invalid(message) | Self::Unavailable(message) | Self::Io(message) => f.write_str(message),
            Self::NotFound => f.write_str("no approval rule with that id"),
        }
    }
}

fn io_error(error: std::io::Error) -> RuleError {
    RuleError::Io(format!("failed to write approval rules: {error}"))
}

pub struct NewRule<'a> {
    pub tool: &'a str,
    pub pattern: Option<&'a str>,
    pub decision: RuleDecision,
    pub scope: RuleScope,
    pub workspace: Option<&'a Path>,
    pub session_key: Option<&'a str>,
}

pub struct RuleUpdate<'a> {
    pub pattern: Option<Option<&'a str>>,
    pub decision: Option<RuleDecision>,
}

#[derive(Debug, Clone, Copy, PartialEq, Eq)]
enum ToolKind {
    Shell(Dialect),
    Files,
    Generic,
}

impl ToolKind {
    fn label(self) -> &'static str {
        match self {
            Self::Shell(_) => "shell",
            Self::Files => "file",
            Self::Generic => "tool",
        }
    }
}

fn canonical_tool(tool: &str) -> &str {
    crate::agent::tool_authorizer::canonical_tool_name(tool.trim())
}

fn tool_kind(tool: &str) -> ToolKind {
    if tool.contains('*') {
        return ToolKind::Generic;
    }
    let canonical = canonical_tool(tool);
    if crate::security::permissions::is_shell_tool(canonical) {
        ToolKind::Shell(Dialect::for_tool(canonical))
    } else if KNOWN_FILE_TOOLS.contains(&canonical) || crate::tools::effect::writes_files(canonical) {
        ToolKind::Files
    } else {
        ToolKind::Generic
    }
}

fn tool_matches(rule_tool: &str, call_tool: &str) -> bool {
    let rule_tool = rule_tool.trim();
    if rule_tool == "*" {
        return true;
    }
    if let Some(prefix) = rule_tool.strip_suffix('*') {
        return !prefix.is_empty()
            && call_tool.starts_with(prefix)
            && crate::security::permissions::is_mcp_tool_name(call_tool);
    }
    canonical_tool(rule_tool) == canonical_tool(call_tool)
}

fn describe_tool_pattern(tool: &str, pattern: Option<&str>) -> String {
    match pattern {
        Some(pattern) => format!("{tool}({pattern})"),
        None => tool.to_string(),
    }
}

enum Matcher {
    All,
    Shell(ShellPattern),
    Path(PathPattern),
    Args(ArgPattern),
}

fn compile_matcher(kind: ToolKind, pattern: Option<&str>) -> Result<Matcher, String> {
    let Some(pattern) = pattern.map(str::trim).filter(|p| !p.is_empty()) else {
        return Ok(Matcher::All);
    };
    match kind {
        ToolKind::Shell(_) => ShellPattern::parse(pattern).map(Matcher::Shell),
        ToolKind::Files => PathPattern::compile(pattern).map(Matcher::Path),
        ToolKind::Generic => ArgPattern::compile(pattern).map(Matcher::Args),
    }
}

fn validate_rule(tool: &str, pattern: Option<&str>, decision: RuleDecision) -> Result<(String, Option<String>), String> {
    let tool = tool.trim();
    if tool.is_empty() {
        return Err("tool must not be empty".to_string());
    }
    if tool.chars().count() > MAX_TOOL_NAME_CHARS {
        return Err(format!("tool must be at most {MAX_TOOL_NAME_CHARS} characters"));
    }
    if tool.chars().any(|c| c.is_whitespace() || c.is_control()) {
        return Err("tool must not contain whitespace".to_string());
    }
    let pattern = pattern.map(str::trim).filter(|p| !p.is_empty());
    if let Some(p) = pattern {
        if p.chars().count() > MAX_PATTERN_CHARS {
            return Err(format!("pattern must be at most {MAX_PATTERN_CHARS} characters"));
        }
        if p.chars().any(char::is_control) {
            return Err("pattern must be a single line".to_string());
        }
    }
    let stored_tool = if tool == "*" {
        if decision != RuleDecision::Deny {
            return Err("the `*` tool wildcard is only allowed in deny rules".to_string());
        }
        if pattern.is_some() {
            return Err("rules for every tool (`*`) cannot have a pattern".to_string());
        }
        tool.to_string()
    } else if let Some(prefix) = tool.strip_suffix('*') {
        let server_prefix = prefix.contains("__") || prefix.starts_with("mcp_");
        if prefix.is_empty() || prefix.contains('*') || !server_prefix {
            return Err(
                "tool wildcards are only supported as MCP server prefixes such as `github__*`".to_string(),
            );
        }
        tool.to_string()
    } else if tool.contains('*') {
        return Err("`*` is only allowed at the end of an MCP server prefix".to_string());
    } else {
        canonical_tool(tool).to_string()
    };
    compile_matcher(tool_kind(&stored_tool), pattern)?;
    Ok((stored_tool, pattern.map(str::to_string)))
}

fn sha256_hex(text: &str) -> String {
    hex::encode(Sha256::digest(text.as_bytes()))
}

fn trust_fingerprint(rule: &ApprovalRule) -> String {
    let digest = sha256_hex(&format!(
        "{}\u{0}{}\u{0}{}",
        rule.tool,
        rule.pattern.as_deref().unwrap_or(""),
        rule.decision.as_str()
    ));
    digest[..32].to_string()
}

pub(super) fn rule_from_json(
    value: &Value,
    scope: RuleScope,
    fallback_time: DateTime<Utc>,
) -> Result<ApprovalRule, String> {
    let obj = value.as_object().ok_or("rule must be a JSON object")?;
    let tool = obj
        .get("tool")
        .and_then(Value::as_str)
        .ok_or("rule is missing `tool`")?;
    let decision = obj
        .get("decision")
        .and_then(Value::as_str)
        .and_then(RuleDecision::parse)
        .ok_or("rule has a missing or invalid `decision` (allow, deny or ask)")?;
    let pattern = match obj.get("pattern") {
        None | Some(Value::Null) => None,
        Some(Value::String(s)) => Some(s.as_str()),
        Some(_) => return Err("`pattern` must be a string".to_string()),
    };
    let (tool, pattern) = validate_rule(tool, pattern, decision)?;
    let created_at = obj
        .get("createdAt")
        .or_else(|| obj.get("created_at"))
        .and_then(Value::as_str)
        .and_then(|s| DateTime::parse_from_rfc3339(s).ok())
        .map(|dt| dt.with_timezone(&Utc))
        .unwrap_or(fallback_time);
    let id = obj
        .get("id")
        .and_then(Value::as_str)
        .map(str::trim)
        .filter(|s| !s.is_empty() && s.len() <= 128)
        .map(str::to_string)
        .unwrap_or_else(|| {
            let digest = sha256_hex(&format!(
                "{}\u{0}{}\u{0}{}\u{0}{}",
                scope.as_str(),
                tool,
                pattern.as_deref().unwrap_or(""),
                decision.as_str()
            ));
            format!("r_{}", &digest[..16])
        });
    Ok(ApprovalRule {
        id,
        tool,
        pattern,
        decision,
        scope,
        created_at,
    })
}

pub(super) fn rule_to_json(rule: &ApprovalRule) -> Value {
    serde_json::json!({
        "id": rule.id,
        "tool": rule.tool,
        "pattern": rule.pattern,
        "decision": rule.decision,
        "createdAt": rule.created_at.to_rfc3339(),
    })
}

struct SessionRules {
    rules: Vec<ApprovalRule>,
    touched: Instant,
}

fn session_book() -> &'static Mutex<HashMap<String, SessionRules>> {
    static BOOK: OnceLock<Mutex<HashMap<String, SessionRules>>> = OnceLock::new();
    BOOK.get_or_init(|| Mutex::new(HashMap::new()))
}

fn session_rules(scope_key: &str) -> Vec<ApprovalRule> {
    let mut book = session_book().lock();
    match book.get_mut(scope_key) {
        Some(entry) => {
            entry.touched = Instant::now();
            entry.rules.clone()
        }
        None => Vec::new(),
    }
}

fn insert_session_rule(scope_key: &str, rule: ApprovalRule) -> ApprovalRule {
    let mut book = session_book().lock();
    if !book.contains_key(scope_key) && book.len() >= MAX_SESSION_SCOPES {
        if let Some(oldest) = book
            .iter()
            .min_by_key(|(_, entry)| entry.touched)
            .map(|(key, _)| key.clone())
        {
            book.remove(&oldest);
        }
    }
    let entry = book.entry(scope_key.to_string()).or_insert_with(|| SessionRules {
        rules: Vec::new(),
        touched: Instant::now(),
    });
    entry.touched = Instant::now();
    if let Some(existing) = entry.rules.iter().find(|existing| existing.same_as(&rule)) {
        return existing.clone();
    }
    if entry.rules.len() >= MAX_RULES_PER_SESSION {
        entry.rules.remove(0);
    }
    entry.rules.push(rule.clone());
    rule
}

fn normalize_session_key(raw: &str) -> String {
    let trimmed = raw.trim();
    trimmed
        .strip_prefix(SESSION_KEY_PREFIX)
        .unwrap_or(trimmed)
        .to_string()
}

struct Snapshot {
    session: Vec<ApprovalRule>,
    project: Option<Arc<store::RuleFile>>,
    trusted: BTreeSet<String>,
    global: Option<Arc<store::RuleFile>>,
}

impl Snapshot {
    fn load(scope_key: Option<&str>, workspace: Option<&Path>) -> Self {
        let session = scope_key.map(session_rules).unwrap_or_default();
        let global_path = store::global_rules_path();
        let global = global_path
            .as_deref()
            .map(|path| store::load(path, RuleScope::Global));
        let project = workspace
            .map(store::project_rules_path)
            .filter(|path| {
                global_path
                    .as_deref()
                    .is_none_or(|global| !targets::same_path(path, global))
            })
            .map(|path| store::load(&path, RuleScope::Project));
        let needs_trust = project
            .as_ref()
            .is_some_and(|file| file.rules.iter().any(|rule| rule.decision == RuleDecision::Allow));
        let trusted = match (workspace, global.as_ref()) {
            (Some(ws), Some(global)) if needs_trust => global
                .trusted_project_rules
                .get(&store::workspace_key(ws))
                .cloned()
                .unwrap_or_default(),
            _ => BTreeSet::new(),
        };
        Self {
            session,
            project,
            trusted,
            global,
        }
    }

    fn is_active(&self, rule: &ApprovalRule) -> bool {
        rule.scope != RuleScope::Project
            || rule.decision != RuleDecision::Allow
            || self.trusted.contains(&trust_fingerprint(rule))
    }

    fn active_rules(&self) -> Vec<&ApprovalRule> {
        self.session
            .iter()
            .chain(self.project.iter().flat_map(|file| file.rules.iter()))
            .chain(self.global.iter().flat_map(|file| file.rules.iter()))
            .filter(|rule| self.is_active(rule))
            .collect()
    }
}

#[derive(Debug, Clone)]
pub(super) struct RuleVerdict {
    pub(super) decision: RuleDecision,
    pub(super) rule: ApprovalRule,
}

enum Subject<'a> {
    Shell {
        analysis: Option<command::ShellAnalysis>,
        case_insensitive: bool,
    },
    Files(Vec<FileTarget>),
    Generic(&'a Value),
}

fn command_text(args: &Value) -> Option<&str> {
    ["command", "cmd", "script"]
        .iter()
        .find_map(|key| args.get(*key).and_then(Value::as_str))
        .filter(|cmd| !cmd.trim().is_empty())
}

fn build_subject<'a>(tool: &str, args: &'a Value, workspace: Option<&Path>) -> Subject<'a> {
    match tool_kind(tool) {
        ToolKind::Shell(dialect) => Subject::Shell {
            analysis: command_text(args).map(|cmd| command::analyze(cmd, dialect)),
            case_insensitive: dialect.case_insensitive(),
        },
        ToolKind::Files => Subject::Files(targets::file_targets(args, workspace)),
        ToolKind::Generic => Subject::Generic(args),
    }
}

pub(super) fn evaluate(scope_key: &str, workspace: Option<&Path>, tool: &str, args: &Value) -> Option<RuleVerdict> {
    let snapshot = Snapshot::load(Some(scope_key), workspace);
    let canonical = canonical_tool(tool);
    let candidates: Vec<(&ApprovalRule, Matcher)> = snapshot
        .active_rules()
        .into_iter()
        .filter(|rule| tool_matches(&rule.tool, canonical))
        .filter_map(|rule| {
            compile_matcher(tool_kind(&rule.tool), rule.pattern.as_deref())
                .ok()
                .map(|matcher| (rule, matcher))
        })
        .collect();
    if candidates.is_empty() {
        return None;
    }
    let subject = build_subject(canonical, args, workspace);
    [RuleDecision::Deny, RuleDecision::Allow, RuleDecision::Ask]
        .into_iter()
        .find_map(|decision| {
            match_decision(&candidates, decision, &subject).map(|rule| RuleVerdict {
                decision,
                rule: rule.clone(),
            })
        })
}

fn match_decision<'r>(
    candidates: &[(&'r ApprovalRule, Matcher)],
    decision: RuleDecision,
    subject: &Subject<'_>,
) -> Option<&'r ApprovalRule> {
    let mut scoped: Vec<(&'r ApprovalRule, &Matcher)> = Vec::new();
    for (rule, matcher) in candidates {
        if rule.decision != decision {
            continue;
        }
        if matches!(matcher, Matcher::All) {
            return Some(*rule);
        }
        scoped.push((*rule, matcher));
    }
    if scoped.is_empty() {
        return None;
    }
    let allow = decision == RuleDecision::Allow;
    match subject {
        Subject::Shell {
            analysis,
            case_insensitive,
        } => {
            let analysis = analysis.as_ref()?;
            let ci = *case_insensitive;
            if allow {
                let mut first: Option<&'r ApprovalRule> = None;
                for segment in analysis.segments.iter().filter(|segment| !segment.is_neutral()) {
                    let hit = scoped.iter().find(|(_, matcher)| {
                        matches!(matcher, Matcher::Shell(pattern) if pattern.matches_segment(segment, ci))
                    })?;
                    if first.is_none() {
                        first = Some(hit.0);
                    }
                }
                first
            } else {
                scoped
                    .iter()
                    .find(|(_, matcher)| {
                        matches!(matcher, Matcher::Shell(pattern)
                            if analysis.scan_texts.iter().any(|text| pattern.matches(text, ci)))
                    })
                    .map(|(rule, _)| *rule)
            }
        }
        Subject::Files(found) => {
            if allow {
                let mut first: Option<&'r ApprovalRule> = None;
                for target in found {
                    let hit = scoped.iter().find(|(_, matcher)| {
                        matches!(matcher, Matcher::Path(pattern) if pattern.matches(target))
                    })?;
                    if first.is_none() {
                        first = Some(hit.0);
                    }
                }
                first
            } else {
                scoped
                    .iter()
                    .find(|(_, matcher)| {
                        matches!(matcher, Matcher::Path(pattern) if found.iter().any(|t| pattern.matches(t)))
                    })
                    .map(|(rule, _)| *rule)
            }
        }
        Subject::Generic(args) => scoped
            .iter()
            .find(|(_, matcher)| matches!(matcher, Matcher::Args(pattern) if pattern.matches(args, allow)))
            .map(|(rule, _)| *rule),
    }
}

pub(super) fn has_restrictive_rules(scope_key: &str, workspace: Option<&Path>, tool: &str) -> bool {
    let snapshot = Snapshot::load(Some(scope_key), workspace);
    let canonical = canonical_tool(tool);
    snapshot
        .active_rules()
        .into_iter()
        .any(|rule| rule.decision != RuleDecision::Allow && tool_matches(&rule.tool, canonical))
}

pub(super) fn tool_level_decision(scope_key: &str, workspace: Option<&Path>, tool: &str) -> Option<RuleDecision> {
    let snapshot = Snapshot::load(Some(scope_key), workspace);
    let canonical = canonical_tool(tool);
    let decisions: Vec<RuleDecision> = snapshot
        .active_rules()
        .into_iter()
        .filter(|rule| rule.pattern.is_none() && tool_matches(&rule.tool, canonical))
        .map(|rule| rule.decision)
        .collect();
    [RuleDecision::Deny, RuleDecision::Allow, RuleDecision::Ask]
        .into_iter()
        .find(|decision| decisions.contains(decision))
}

pub(super) fn current_workspace() -> Option<PathBuf> {
    crate::session::current_session_context()
        .map(|ctx| ctx.workspace_dir)
        .filter(|dir| !dir.trim().is_empty())
        .map(PathBuf::from)
        .or_else(|| std::env::current_dir().ok())
}

pub(super) fn is_rule_eligible(tool: &str) -> bool {
    let tool = tool.trim();
    !tool.is_empty()
        && !tool.contains(['/', ':', '*'])
        && !tool.chars().any(char::is_whitespace)
        && !ASK_TOOLS.contains(&tool)
}

fn push_suggestion(out: &mut Vec<SuggestedRule>, tool: &str, pattern: Option<String>) {
    let suggestion = SuggestedRule {
        tool: tool.to_string(),
        pattern,
    };
    if !out.contains(&suggestion) {
        out.push(suggestion);
    }
}

pub(super) fn suggest_rules(tool: &str, args: &Value, workspace: Option<&Path>) -> Vec<SuggestedRule> {
    let canonical = canonical_tool(tool).to_string();
    let mut out = Vec::new();
    if !is_rule_eligible(&canonical) {
        return out;
    }
    match tool_kind(&canonical) {
        ToolKind::Shell(dialect) => {
            if let Some(cmd) = command_text(args) {
                for segment in &command::analyze(cmd, dialect).segments {
                    if let Some(pattern) = segment.derive_pattern() {
                        push_suggestion(&mut out, &canonical, Some(pattern));
                    }
                }
            }
        }
        ToolKind::Files => {
            let found = targets::file_targets(args, workspace);
            if found.is_empty() {
                push_suggestion(&mut out, &canonical, None);
            }
            for target in found {
                push_suggestion(&mut out, &canonical, Some(targets::escape_glob(&target.display)));
            }
        }
        ToolKind::Generic => push_suggestion(&mut out, &canonical, None),
    }
    out
}

pub(super) fn describe_suggestions(suggestions: &[SuggestedRule]) -> Option<String> {
    (!suggestions.is_empty()).then(|| {
        suggestions
            .iter()
            .map(SuggestedRule::describe)
            .collect::<Vec<_>>()
            .join(", ")
    })
}

pub fn suggest_for_call(tool: &str, args: &Value, workspace: Option<&Path>) -> CallSuggestion {
    let canonical = canonical_tool(tool).to_string();
    CallSuggestion {
        kind: tool_kind(&canonical).label(),
        suggestions: suggest_rules(&canonical, args, workspace),
        tool_name: canonical,
    }
}

pub(super) fn grant_session_defaults(scope_key: &str, workspace: Option<&Path>, tool: &str, args: &Value) {
    for suggestion in suggest_rules(tool, args, workspace) {
        if let Ok((tool, pattern)) =
            validate_rule(&suggestion.tool, suggestion.pattern.as_deref(), RuleDecision::Allow)
        {
            insert_session_rule(
                scope_key,
                ApprovalRule::new(tool, pattern, RuleDecision::Allow, RuleScope::Session),
            );
        }
    }
}

pub(super) struct GrantOutcome {
    pub(super) rules: Vec<RuleView>,
    pub(super) error: Option<String>,
    pub(super) granted: bool,
}

pub(super) fn grant_from_response(
    scope_key: &str,
    workspace: Option<&Path>,
    tool: &str,
    args: &Value,
    scope: RuleScope,
    custom_pattern: Option<&str>,
) -> GrantOutcome {
    let canonical = canonical_tool(tool).to_string();
    let mut validated: Vec<(String, Option<String>)> = Vec::new();
    match custom_pattern.map(str::trim).filter(|p| !p.is_empty()) {
        Some(pattern) => match validate_rule(&canonical, Some(pattern), RuleDecision::Allow) {
            Ok(entry) => validated.push(entry),
            Err(message) => {
                return GrantOutcome {
                    rules: Vec::new(),
                    error: Some(format!("The rule was not saved: {message}. The call was approved once.")),
                    granted: false,
                };
            }
        },
        None => {
            for suggestion in suggest_rules(&canonical, args, workspace) {
                if let Ok(entry) =
                    validate_rule(&suggestion.tool, suggestion.pattern.as_deref(), RuleDecision::Allow)
                {
                    if !validated.contains(&entry) {
                        validated.push(entry);
                    }
                }
            }
        }
    }
    let build = |target_scope: RuleScope| -> Vec<ApprovalRule> {
        validated
            .iter()
            .map(|(tool, pattern)| ApprovalRule::new(tool.clone(), pattern.clone(), RuleDecision::Allow, target_scope))
            .collect()
    };
    let session_fallback = |reason: String| -> GrantOutcome {
        let rules = build(RuleScope::Session)
            .into_iter()
            .map(|rule| RuleView::new(insert_session_rule(scope_key, rule), true, Some(scope_key.to_string())))
            .collect();
        GrantOutcome {
            rules,
            error: Some(reason),
            granted: true,
        }
    };
    if validated.is_empty() {
        return GrantOutcome {
            rules: Vec::new(),
            error: None,
            granted: true,
        };
    }
    match scope {
        RuleScope::Session => GrantOutcome {
            rules: build(RuleScope::Session)
                .into_iter()
                .map(|rule| RuleView::new(insert_session_rule(scope_key, rule), true, Some(scope_key.to_string())))
                .collect(),
            error: None,
            granted: true,
        },
        RuleScope::Project | RuleScope::Global => {
            let file_workspace = if scope == RuleScope::Project { workspace } else { None };
            if scope == RuleScope::Project && file_workspace.is_none() {
                return session_fallback(
                    "No workspace is associated with this session, so the rule was saved for this session only."
                        .to_string(),
                );
            }
            match add_file_rules(scope, file_workspace, build(scope)) {
                Ok(rules) => GrantOutcome {
                    rules,
                    error: None,
                    granted: true,
                },
                Err(error) => session_fallback(format!(
                    "The {} rule could not be saved ({error}); it was saved for this session only.",
                    scope.as_str()
                )),
            }
        }
    }
}

struct RuleFileLocation {
    path: PathBuf,
    workspace_key: Option<String>,
}

fn locate(scope: RuleScope, workspace: Option<&Path>) -> Result<RuleFileLocation, RuleError> {
    let global = store::global_rules_path();
    match scope {
        RuleScope::Global => global
            .map(|path| RuleFileLocation {
                path,
                workspace_key: None,
            })
            .ok_or_else(|| RuleError::Unavailable("the home directory could not be resolved".to_string())),
        RuleScope::Project => {
            let workspace = workspace
                .ok_or_else(|| RuleError::Invalid("a workspace is required for project rules".to_string()))?;
            let path = store::project_rules_path(workspace);
            if global.as_deref().is_some_and(|global| targets::same_path(&path, global)) {
                return Err(RuleError::Invalid(
                    "this workspace is the home directory; use the global scope instead".to_string(),
                ));
            }
            Ok(RuleFileLocation {
                path,
                workspace_key: Some(store::workspace_key(workspace)),
            })
        }
        RuleScope::Session => Err(RuleError::Invalid(
            "session rules are kept in memory and have no file".to_string(),
        )),
    }
}

fn change_trust(workspace_key: &str, add: &[String], remove: &[String], replace: bool) -> Result<(), RuleError> {
    let path = store::global_rules_path()
        .ok_or_else(|| RuleError::Unavailable("the home directory could not be resolved".to_string()))?;
    let current = store::load_fresh(&path, RuleScope::Global);
    let mut trusted = current.trusted_project_rules.clone();
    let entry = trusted.entry(workspace_key.to_string()).or_default();
    if replace {
        entry.clear();
    }
    for fingerprint in remove {
        entry.remove(fingerprint);
    }
    for fingerprint in add {
        entry.insert(fingerprint.clone());
    }
    store::save(&path, &current.rules, &trusted).map_err(io_error)?;
    Ok(())
}

fn persist_file(
    scope: RuleScope,
    location: &RuleFileLocation,
    rules: &[ApprovalRule],
    trust_add: &[String],
    trust_remove: &[String],
) -> Result<(), RuleError> {
    match scope {
        RuleScope::Global => {
            let current = store::load_fresh(&location.path, RuleScope::Global);
            store::save(&location.path, rules, &current.trusted_project_rules).map_err(io_error)?;
        }
        RuleScope::Project => {
            store::save(&location.path, rules, &Default::default()).map_err(io_error)?;
            if let Some(key) = &location.workspace_key {
                if !trust_add.is_empty() || !trust_remove.is_empty() {
                    change_trust(key, trust_add, trust_remove, false)?;
                }
            }
        }
        RuleScope::Session => {}
    }
    Ok(())
}

fn allow_fingerprints<'a>(rules: impl IntoIterator<Item = &'a ApprovalRule>) -> Vec<String> {
    rules
        .into_iter()
        .filter(|rule| rule.decision == RuleDecision::Allow)
        .map(trust_fingerprint)
        .collect()
}

fn add_file_rules(
    scope: RuleScope,
    workspace: Option<&Path>,
    additions: Vec<ApprovalRule>,
) -> Result<Vec<RuleView>, RuleError> {
    let location = locate(scope, workspace)?;
    let _guard = store::lock_writes();
    let current = store::load_fresh(&location.path, scope);
    let mut rules = current.rules.clone();
    let mut saved = Vec::with_capacity(additions.len());
    for rule in additions {
        match rules.iter().find(|existing| existing.same_as(&rule)) {
            Some(existing) => saved.push(existing.clone()),
            None => {
                rules.push(rule.clone());
                saved.push(rule);
            }
        }
    }
    let trust_add = if scope == RuleScope::Project {
        allow_fingerprints(saved.iter())
    } else {
        Vec::new()
    };
    persist_file(scope, &location, &rules, &trust_add, &[])?;
    Ok(saved.into_iter().map(|rule| RuleView::new(rule, true, None)).collect())
}

pub fn parse_workspace(raw: Option<&str>) -> Result<Option<PathBuf>, RuleError> {
    let Some(raw) = raw.map(str::trim).filter(|s| !s.is_empty()) else {
        return Ok(None);
    };
    let path = PathBuf::from(raw);
    if !path.is_absolute() {
        return Err(RuleError::Invalid("workspace must be an absolute path".to_string()));
    }
    if !path.is_dir() {
        return Err(RuleError::Invalid("workspace directory does not exist".to_string()));
    }
    Ok(Some(path))
}

pub fn list_rules(workspace: Option<&Path>, session_key: Option<&str>) -> RuleListing {
    let session_filter = session_key
        .map(normalize_session_key)
        .filter(|key| !key.is_empty());
    let mut views = Vec::new();
    {
        let book = session_book().lock();
        let mut keys: Vec<&String> = book.keys().collect();
        keys.sort();
        for key in keys {
            if session_filter.as_deref().is_some_and(|filter| filter != key.as_str()) {
                continue;
            }
            for rule in &book[key].rules {
                views.push(RuleView::new(rule.clone(), true, Some(key.clone())));
            }
        }
    }
    let snapshot = Snapshot::load(None, workspace);
    let mut project_trusted = true;
    if let Some(project) = &snapshot.project {
        for rule in &project.rules {
            let active = snapshot.is_active(rule);
            project_trusted &= active;
            views.push(RuleView::new(rule.clone(), active, None));
        }
    }
    if let Some(global) = &snapshot.global {
        for rule in &global.rules {
            views.push(RuleView::new(rule.clone(), true, None));
        }
    }
    RuleListing {
        rules: views,
        project_path: snapshot
            .project
            .as_ref()
            .and(workspace)
            .map(|ws| store::project_rules_path(ws).display().to_string()),
        global_path: store::global_rules_path().map(|path| path.display().to_string()),
        project_trusted,
    }
}

pub fn create_rule(input: NewRule<'_>) -> Result<RuleView, RuleError> {
    let (tool, pattern) =
        validate_rule(input.tool, input.pattern, input.decision).map_err(RuleError::Invalid)?;
    match input.scope {
        RuleScope::Session => {
            let key = input
                .session_key
                .map(normalize_session_key)
                .filter(|key| !key.is_empty())
                .ok_or_else(|| RuleError::Invalid("sessionKey is required for session rules".to_string()))?;
            let rule = insert_session_rule(
                &key,
                ApprovalRule::new(tool, pattern, input.decision, RuleScope::Session),
            );
            Ok(RuleView::new(rule, true, Some(key)))
        }
        scope => {
            let workspace = if scope == RuleScope::Project { input.workspace } else { None };
            add_file_rules(
                scope,
                workspace,
                vec![ApprovalRule::new(tool, pattern, input.decision, scope)],
            )?
            .into_iter()
            .next()
            .ok_or_else(|| RuleError::Io("the rule was not saved".to_string()))
        }
    }
}

fn apply_update(rule: &ApprovalRule, update: &RuleUpdate<'_>) -> Result<ApprovalRule, RuleError> {
    let decision = update.decision.unwrap_or(rule.decision);
    let pattern = match update.pattern {
        Some(pattern) => pattern,
        None => rule.pattern.as_deref(),
    };
    let (tool, pattern) = validate_rule(&rule.tool, pattern, decision).map_err(RuleError::Invalid)?;
    Ok(ApprovalRule {
        tool,
        pattern,
        decision,
        ..rule.clone()
    })
}

pub fn update_rule(id: &str, update: RuleUpdate<'_>, workspace: Option<&Path>) -> Result<RuleView, RuleError> {
    let id = id.trim();
    {
        let mut book = session_book().lock();
        for (key, entry) in book.iter_mut() {
            if let Some(rule) = entry.rules.iter_mut().find(|rule| rule.id == id) {
                *rule = apply_update(rule, &update)?;
                return Ok(RuleView::new(rule.clone(), true, Some(key.clone())));
            }
        }
    }
    for scope in [RuleScope::Project, RuleScope::Global] {
        if scope == RuleScope::Project && workspace.is_none() {
            continue;
        }
        let Ok(location) = locate(scope, workspace) else {
            continue;
        };
        let _guard = store::lock_writes();
        let current = store::load_fresh(&location.path, scope);
        let Some(index) = current.rules.iter().position(|rule| rule.id == id) else {
            continue;
        };
        let mut rules = current.rules.clone();
        let previous = rules[index].clone();
        let updated = apply_update(&previous, &update)?;
        rules[index] = updated.clone();
        let (trust_add, trust_remove) = if scope == RuleScope::Project {
            let still_present = rules.iter().any(|rule| rule.same_as(&previous));
            let remove = if still_present {
                Vec::new()
            } else {
                allow_fingerprints([&previous])
            };
            (allow_fingerprints([&updated]), remove)
        } else {
            (Vec::new(), Vec::new())
        };
        persist_file(scope, &location, &rules, &trust_add, &trust_remove)?;
        return Ok(RuleView::new(updated, true, None));
    }
    Err(RuleError::NotFound)
}

pub fn delete_rule(id: &str, workspace: Option<&Path>) -> Result<(), RuleError> {
    let id = id.trim();
    {
        let mut book = session_book().lock();
        for entry in book.values_mut() {
            if let Some(position) = entry.rules.iter().position(|rule| rule.id == id) {
                entry.rules.remove(position);
                return Ok(());
            }
        }
    }
    for scope in [RuleScope::Project, RuleScope::Global] {
        if scope == RuleScope::Project && workspace.is_none() {
            continue;
        }
        let Ok(location) = locate(scope, workspace) else {
            continue;
        };
        let _guard = store::lock_writes();
        let current = store::load_fresh(&location.path, scope);
        let Some(index) = current.rules.iter().position(|rule| rule.id == id) else {
            continue;
        };
        let mut rules = current.rules.clone();
        let removed = rules.remove(index);
        let trust_remove = if scope == RuleScope::Project && !rules.iter().any(|rule| rule.same_as(&removed)) {
            allow_fingerprints([&removed])
        } else {
            Vec::new()
        };
        persist_file(scope, &location, &rules, &[], &trust_remove)?;
        return Ok(());
    }
    Err(RuleError::NotFound)
}

pub fn trust_project(workspace: &Path) -> Result<usize, RuleError> {
    let location = locate(RuleScope::Project, Some(workspace))?;
    let _guard = store::lock_writes();
    let current = store::load_fresh(&location.path, RuleScope::Project);
    let fingerprints = allow_fingerprints(current.rules.iter());
    if let Some(key) = &location.workspace_key {
        change_trust(key, &fingerprints, &[], true)?;
    }
    Ok(fingerprints.len())
}

struct DenialNote {
    message: String,
    at: Instant,
    by_rule: bool,
}

#[derive(Default)]
struct Notes {
    applied: HashMap<String, Instant>,
    denials: HashMap<String, DenialNote>,
}

impl Notes {
    fn prune(&mut self, now: Instant) {
        if self.applied.len() + self.denials.len() < MAX_NOTES {
            return;
        }
        self.applied.retain(|_, at| now.duration_since(*at) < NOTE_TTL);
        self.denials.retain(|_, note| now.duration_since(note.at) < NOTE_TTL);
        if self.applied.len() + self.denials.len() >= MAX_NOTES {
            self.applied.clear();
            self.denials.clear();
        }
    }

    fn insert_denial(&mut self, fingerprint: String, message: String, by_rule: bool) {
        let now = Instant::now();
        self.prune(now);
        self.denials.insert(
            fingerprint,
            DenialNote {
                message,
                at: now,
                by_rule,
            },
        );
    }

    fn live_denial(&self, fingerprint: &str) -> Option<&DenialNote> {
        self.denials
            .get(fingerprint)
            .filter(|note| note.at.elapsed() < NOTE_TTL)
    }
}

fn notes() -> &'static Mutex<Notes> {
    static NOTES: OnceLock<Mutex<Notes>> = OnceLock::new();
    NOTES.get_or_init(|| Mutex::new(Notes::default()))
}

fn call_fingerprint(scope_key: &str, tool: &str, args: &Value) -> String {
    let mut hasher = Sha256::new();
    hasher.update(scope_key.as_bytes());
    hasher.update([0u8]);
    hasher.update(canonical_tool(tool).as_bytes());
    hasher.update([0u8]);
    hasher.update(args.to_string().as_bytes());
    hex::encode(hasher.finalize())
}

pub(super) fn mark_response_rules(scope_key: &str, tool: &str, args: &Value) {
    let now = Instant::now();
    let mut guard = notes().lock();
    guard.prune(now);
    guard.applied.insert(call_fingerprint(scope_key, tool, args), now);
}

pub(super) fn take_response_rules(scope_key: &str, tool: &str, args: &Value) -> bool {
    let mut guard = notes().lock();
    guard
        .applied
        .remove(&call_fingerprint(scope_key, tool, args))
        .is_some_and(|at| at.elapsed() < NOTE_TTL)
}

pub(super) fn note_denial(scope_key: &str, tool: &str, args: &Value, message: String) {
    notes()
        .lock()
        .insert_denial(call_fingerprint(scope_key, tool, args), message, false);
}

pub(super) fn note_rule_denial(scope_key: &str, tool: &str, args: &Value, verdict: &RuleVerdict) {
    let message = format!(
        "Denied by approval rule `{}` ({} scope). Do not retry this call; choose a different approach, \
         or ask the user to change the rule in Settings.",
        verdict.rule.describe(),
        verdict.rule.scope.as_str()
    );
    notes()
        .lock()
        .insert_denial(call_fingerprint(scope_key, tool, args), message, true);
}

pub(super) fn clear_denial(scope_key: &str, tool: &str, args: &Value) {
    notes()
        .lock()
        .denials
        .remove(&call_fingerprint(scope_key, tool, args));
}

pub(super) fn denial_note(scope_key: &str, tool: &str, args: &Value) -> Option<String> {
    notes()
        .lock()
        .live_denial(&call_fingerprint(scope_key, tool, args))
        .map(|note| note.message.clone())
}

pub(super) fn is_rule_denial(scope_key: &str, tool: &str, args: &Value) -> bool {
    notes()
        .lock()
        .live_denial(&call_fingerprint(scope_key, tool, args))
        .is_some_and(|note| note.by_rule)
}

pub(super) fn user_denial_message(feedback: &str) -> Option<String> {
    let trimmed = feedback.trim();
    if trimmed.is_empty() {
        return None;
    }
    let clipped: String = trimmed.chars().take(MAX_FEEDBACK_CHARS).collect();
    Some(format!("Denied by user: {clipped}"))
}
