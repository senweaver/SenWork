// SPDX-License-Identifier: MIT
// Copyright (c) 2025-2026 SenWeaver
// Licensed under the MIT License.

mod command;
pub mod rules;
mod store;
mod targets;

use crate::config::AutonomyConfig;
use crate::security::AutonomyLevel;
use crate::security::permissions::is_shell_tool;
use chrono::Utc;
use parking_lot::Mutex;
use serde::{Deserialize, Serialize};
use std::collections::{HashMap, HashSet};
use std::io::{self, Write};
use std::path::PathBuf;
use std::sync::OnceLock;
use std::sync::atomic::{AtomicU64, Ordering};
use std::time::{Duration, Instant};
use tokio_util::sync::CancellationToken;

pub const SESSION_APPROVAL_TIMEOUT_MS: u64 = 300_000;

const PENDING_APPROVAL_TTL_SECS: u64 = 30 * 60;

const PENDING_APPROVAL_SWEEP_INTERVAL_SECS: u64 = 5 * 60;

const PENDING_APPROVAL_MAX_ENTRIES: usize = 1_000;

const GATEWAY_SESSION_PREFIX: &str = "gw_";

#[derive(Debug, Clone)]
struct PendingRequest {
    tool_name: String,
    arguments: serde_json::Value,
    workspace: Option<PathBuf>,
}

struct PendingGatewayEntry {
    created: Instant,
    session_id: Option<String>,
    replay: Option<serde_json::Value>,
    request: Option<PendingRequest>,
}

struct ClaimedApproval {
    session_id: Option<String>,
    request: Option<PendingRequest>,
}

struct PendingGatewayApprovals {
    entries: HashMap<String, PendingGatewayEntry>,
    last_sweep: Instant,
}

impl PendingGatewayApprovals {
    fn new() -> Self {
        Self {
            entries: HashMap::new(),
            last_sweep: Instant::now(),
        }
    }

    fn sweep_locked(&mut self, now: Instant) {
        let ttl = Duration::from_secs(PENDING_APPROVAL_TTL_SECS);
        self.entries
            .retain(|_, entry| now.duration_since(entry.created) < ttl);
        self.last_sweep = now;
    }

    fn maybe_sweep(&mut self, now: Instant) {
        if now.duration_since(self.last_sweep).as_secs() >= PENDING_APPROVAL_SWEEP_INTERVAL_SECS
            || self.entries.len() >= PENDING_APPROVAL_MAX_ENTRIES
        {
            self.sweep_locked(now);
        }
    }

    fn insert(
        &mut self,
        id: String,
        session_id: Option<String>,
        replay: Option<serde_json::Value>,
        request: Option<PendingRequest>,
    ) {
        let now = Instant::now();
        self.maybe_sweep(now);

        if self.entries.len() >= PENDING_APPROVAL_MAX_ENTRIES {
            self.sweep_locked(now);
            if self.entries.len() >= PENDING_APPROVAL_MAX_ENTRIES {
                if let Some(lru) = self
                    .entries
                    .iter()
                    .min_by_key(|(_, entry)| entry.created)
                    .map(|(k, _)| k.clone())
                {
                    self.entries.remove(&lru);
                    tracing::warn!(
                        "pending_gateway_approvals at capacity; evicted oldest pending entry"
                    );
                }
            }
        }

        self.entries.insert(
            id,
            PendingGatewayEntry {
                created: now,
                session_id,
                replay,
                request,
            },
        );
    }

    fn claim_details(&mut self, id: &str, session_id: Option<&str>) -> Option<ClaimedApproval> {
        let now = Instant::now();
        self.maybe_sweep(now);
        let entry = self.entries.get(id)?;
        if now.duration_since(entry.created).as_secs() >= PENDING_APPROVAL_TTL_SECS {
            self.entries.remove(id);
            return None;
        }
        let session_matches = match (entry.session_id.as_deref(), session_id) {
            (Some(expected), Some(actual)) => expected == actual,
            (None, None) => true,
            _ => false,
        };
        if !session_matches {
            return None;
        }
        self.entries.remove(id).map(|entry| ClaimedApproval {
            session_id: entry.session_id,
            request: entry.request,
        })
    }

    fn claim(&mut self, id: &str, session_id: Option<&str>) -> bool {
        self.claim_details(id, session_id).is_some()
    }

    fn drop_entry(&mut self, id: &str) -> bool {
        let now = Instant::now();
        self.maybe_sweep(now);
        self.entries.remove(id).is_some()
    }
}

static PENDING_GATEWAY_APPROVALS: OnceLock<Mutex<PendingGatewayApprovals>> = OnceLock::new();

fn pending_gateway_approvals() -> &'static Mutex<PendingGatewayApprovals> {
    PENDING_GATEWAY_APPROVALS.get_or_init(|| Mutex::new(PendingGatewayApprovals::new()))
}

fn approval_session_id() -> Option<String> {
    crate::session::current_session_context().map(|ctx| ctx.session_id.clone())
}

fn pending_request_from_replay(replay: &serde_json::Value) -> Option<PendingRequest> {
    let tool_name = replay.get("toolName").and_then(|v| v.as_str())?.to_string();
    let input = replay.get("input").cloned().unwrap_or(serde_json::Value::Null);
    let arguments = if input.get("kind").and_then(|v| v.as_str()) == Some("guardrail_approval") {
        input.get("input").cloned().unwrap_or(serde_json::Value::Null)
    } else {
        input
    };
    Some(PendingRequest {
        tool_name,
        arguments,
        workspace: rules::current_workspace(),
    })
}

pub fn register_pending_gateway_approval(id: String) {
    pending_gateway_approvals()
        .lock()
        .insert(id, approval_session_id(), None, None);
}

pub fn register_pending_gateway_approval_for_session(id: String, session_id: Option<String>) {
    pending_gateway_approvals()
        .lock()
        .insert(id, session_id, None, None);
}

pub fn register_pending_gateway_approval_with_replay(
    id: String,
    replay: serde_json::Value,
) {
    let session_id = approval_session_id();
    let mut replay = replay;
    if let (Some(frame), Some(session)) = (replay.as_object_mut(), session_id.as_ref()) {
        frame
            .entry("sessionId")
            .or_insert_with(|| serde_json::Value::String(session.clone()));
    }
    let request = pending_request_from_replay(&replay);
    pending_gateway_approvals()
        .lock()
        .insert(id, session_id, Some(replay), request);
}

pub fn pending_replays_for_session(session_id: &str) -> Vec<serde_json::Value> {
    let guard = pending_gateway_approvals().lock();
    let mut hits: Vec<(&Instant, &serde_json::Value)> = guard
        .entries
        .values()
        .filter(|e| e.session_id.as_deref() == Some(session_id))
        .filter_map(|e| e.replay.as_ref().map(|r| (&e.created, r)))
        .collect();
    hits.sort_by_key(|(created, _)| **created);
    hits.into_iter().map(|(_, r)| r.clone()).collect()
}

pub fn claim_pending_gateway_approval(id: &str) -> bool {
    claim_pending_gateway_approval_for_session(id, approval_session_id().as_deref())
}

pub fn claim_pending_gateway_approval_for_session(id: &str, session_id: Option<&str>) -> bool {
    pending_gateway_approvals()
        .lock()
        .claim(id, session_id)
}

pub fn drop_pending_gateway_approval(id: &str) -> bool {
    pending_gateway_approvals().lock().drop_entry(id)
}

pub fn pending_gateway_approval_session(id: &str) -> Option<Option<String>> {
    pending_gateway_approvals()
        .lock()
        .entries
        .get(id)
        .map(|entry| entry.session_id.clone())
}

pub struct PendingApprovalInfo {
    pub session_id: Option<String>,
    pub tool_name: String,
    pub arguments: serde_json::Value,
    pub workspace: Option<PathBuf>,
}

pub fn pending_approval_info(id: &str) -> Option<PendingApprovalInfo> {
    let guard = pending_gateway_approvals().lock();
    let entry = guard.entries.get(id)?;
    let request = entry.request.as_ref()?;
    Some(PendingApprovalInfo {
        session_id: entry.session_id.clone(),
        tool_name: request.tool_name.clone(),
        arguments: request.arguments.clone(),
        workspace: request.workspace.clone(),
    })
}

pub fn permission_request_frame(
    request_id: &str,
    tool_name: &str,
    input: &serde_json::Value,
    session_id: Option<&str>,
) -> serde_json::Value {
    let workspace = rules::current_workspace();
    permission_request_frame_in(request_id, tool_name, input, session_id, workspace.as_deref())
}

pub fn permission_request_frame_in(
    request_id: &str,
    tool_name: &str,
    input: &serde_json::Value,
    session_id: Option<&str>,
    workspace: Option<&std::path::Path>,
) -> serde_json::Value {
    let mut frame = serde_json::json!({
        "type": "permission_request",
        "requestId": request_id,
        "toolName": tool_name,
        "input": input,
        "suggestedRules": rules::suggest_rules(tool_name, input, workspace),
    });
    if let Some(session_id) = session_id {
        frame["sessionId"] = serde_json::Value::String(session_id.to_string());
    }
    frame
}

pub struct PermissionResponse<'a> {
    pub request_id: &'a str,
    pub session_id: &'a str,
    pub allowed: bool,
    pub rule: Option<&'a str>,
    pub pattern: Option<&'a str>,
    pub feedback: Option<&'a str>,
}

pub struct PermissionResponseOutcome {
    pub decision: &'static str,
    pub rules: Vec<rules::RuleView>,
    pub rule_error: Option<String>,
}

fn response_scope(rule: Option<&str>) -> Option<rules::RuleScope> {
    let raw = rule.map(str::trim).filter(|r| !r.is_empty())?;
    if matches!(raw.to_ascii_lowercase().as_str(), "once" | "yes" | "allow_once") {
        return None;
    }
    rules::RuleScope::parse(raw)
}

fn session_workspace(scope_key: &str) -> Option<PathBuf> {
    let backend = crate::channels::session::global_session_backend()?;
    backend
        .get_session_work_dir(&format!("{GATEWAY_SESSION_PREFIX}{scope_key}"))
        .ok()
        .flatten()
        .map(PathBuf::from)
}

pub fn apply_permission_response(response: &PermissionResponse<'_>) -> Option<PermissionResponseOutcome> {
    let claimed = pending_gateway_approvals()
        .lock()
        .claim_details(response.request_id, Some(response.session_id))?;
    let scope_key = claimed
        .session_id
        .clone()
        .unwrap_or_else(|| response.session_id.to_string());
    let mut outcome = PermissionResponseOutcome {
        decision: "no",
        rules: Vec::new(),
        rule_error: None,
    };
    if response.allowed {
        outcome.decision = "yes";
        if let Some(scope) = response_scope(response.rule) {
            outcome.decision = "always";
            if let Some(request) = claimed
                .request
                .as_ref()
                .filter(|request| rules::is_rule_eligible(&request.tool_name))
            {
                let workspace = request
                    .workspace
                    .clone()
                    .or_else(|| session_workspace(&scope_key));
                let grant = rules::grant_from_response(
                    &scope_key,
                    workspace.as_deref(),
                    &request.tool_name,
                    &request.arguments,
                    scope,
                    response.pattern,
                );
                if grant.granted {
                    rules::mark_response_rules(&scope_key, &request.tool_name, &request.arguments);
                } else {
                    outcome.decision = "yes";
                }
                outcome.rules = grant.rules;
                outcome.rule_error = grant.error;
            }
        }
    } else if let (Some(request), Some(message)) = (
        claimed.request.as_ref(),
        response.feedback.and_then(rules::user_denial_message),
    ) {
        rules::note_denial(&scope_key, &request.tool_name, &request.arguments, message);
    }
    record_session_decision_delivery(response.request_id, outcome.decision);
    Some(outcome)
}

static DELIVERED_DECISIONS: OnceLock<Mutex<HashMap<String, (ApprovalResponse, Instant)>>> =
    OnceLock::new();

fn delivered_decisions() -> &'static Mutex<HashMap<String, (ApprovalResponse, Instant)>> {
    DELIVERED_DECISIONS.get_or_init(|| Mutex::new(HashMap::new()))
}

pub fn record_session_decision_delivery(id: &str, decision: &str) {
    let response = match decision.to_ascii_lowercase().as_str() {
        "yes" | "y" => ApprovalResponse::Yes,
        "always" | "a" => ApprovalResponse::Always,
        _ => ApprovalResponse::No,
    };
    let mut guard = delivered_decisions().lock();
    let now = Instant::now();
    if guard.len() >= PENDING_APPROVAL_MAX_ENTRIES {
        let ttl = Duration::from_secs(PENDING_APPROVAL_TTL_SECS);
        guard.retain(|_, (_, ts)| now.duration_since(*ts) < ttl);
    }
    guard.insert(id.to_string(), (response, now));
}

fn take_delivered_decision(id: &str) -> Option<ApprovalResponse> {
    delivered_decisions().lock().remove(id).map(|(r, _)| r)
}

#[derive(Debug, Clone, Copy, PartialEq, Eq)]
pub enum SessionApprovalVerdict {
    Decision(ApprovalResponse),
    Cancelled,
    TimedOut,
}

pub fn announce_unanswered_approval(
    sink: &crate::session::SessionEventSink,
    request_id: &str,
    outcome: &str,
) {
    sink.emit_kind(crate::session::SessionEventKind::ApprovalResponded {
        id: request_id.to_string(),
        decision: outcome.to_string(),
        responder: None,
        updated_input: None,
    });
}

pub fn approval_resolution_reason(decision: &str) -> &'static str {
    match decision.trim().to_ascii_lowercase().as_str() {
        "yes" | "y" | "always" | "a" | "allow" | "approve" | "approved" => "approved",
        "timeout" | "timed_out" => "timeout",
        "cancelled" | "canceled" => "cancelled",
        _ => "denied",
    }
}

static SESSION_SURFACE_APPROVAL_MANAGER: OnceLock<ApprovalManager> = OnceLock::new();

pub fn install_session_surface_approval_manager(
    config: &AutonomyConfig,
    audit_log_path: Option<PathBuf>,
) {
    let _ = SESSION_SURFACE_APPROVAL_MANAGER.get_or_init(|| {
        let mgr = ApprovalManager::from_config(config)
            .with_session_sink(crate::gateway::ws::gateway_approval_sink_handle());
        mgr.set_audit_log_path(audit_log_path);
        mgr
    });
}

pub fn session_surface_approval_manager() -> Option<&'static ApprovalManager> {
    if let Some(manager) = SESSION_SURFACE_APPROVAL_MANAGER.get() {
        return Some(manager);
    }
    if !crate::gateway::lifecycle::is_running() {
        return None;
    }
    let services = crate::services::try_get_services()?;
    let config = services.config();
    Some(SESSION_SURFACE_APPROVAL_MANAGER.get_or_init(|| {
        let manager = ApprovalManager::for_session_surface(&config.autonomy)
            .with_session_sink(crate::gateway::ws::gateway_approval_sink_handle());
        manager.set_audit_log_path(
            config
                .config_path
                .parent()
                .map(|p| p.join("approval_audit.jsonl")),
        );
        manager
    }))
}

pub async fn wait_for_session_decision(
    request_id: &str,
    rx: &mut tokio::sync::broadcast::Receiver<crate::session::SessionEvent>,
    cancellation_token: Option<&CancellationToken>,
) -> SessionApprovalVerdict {
    let deadline = tokio::time::Instant::now()
        + Duration::from_millis(SESSION_APPROVAL_TIMEOUT_MS);
    let mut mailbox_poll = tokio::time::interval(Duration::from_millis(250));
    mailbox_poll.set_missed_tick_behavior(tokio::time::MissedTickBehavior::Delay);
    loop {
        if let Some(response) = take_delivered_decision(request_id) {
            return SessionApprovalVerdict::Decision(response);
        }
        let recv_with_deadline = tokio::time::timeout_at(deadline, rx.recv());
        let received = if let Some(token) = cancellation_token {
            tokio::select! {
                () = token.cancelled() => return SessionApprovalVerdict::Cancelled,
                _ = mailbox_poll.tick() => continue,
                outcome = recv_with_deadline => outcome,
            }
        } else {
            tokio::select! {
                _ = mailbox_poll.tick() => continue,
                outcome = recv_with_deadline => outcome,
            }
        };
        match received {
            Ok(Ok(event)) => {
                if let crate::session::SessionEventKind::ApprovalResponded {
                    id, decision, ..
                } = &event.kind
                {
                    if id == request_id {
                        let response = match decision.to_ascii_lowercase().as_str() {
                            "yes" | "y" => ApprovalResponse::Yes,
                            "always" | "a" => ApprovalResponse::Always,
                            _ => ApprovalResponse::No,
                        };
                        return SessionApprovalVerdict::Decision(response);
                    }
                }
            }
            Ok(Err(tokio::sync::broadcast::error::RecvError::Lagged(_))) => {
                if let Some(response) = take_delivered_decision(request_id) {
                    return SessionApprovalVerdict::Decision(response);
                }
                continue;
            }
            Ok(Err(tokio::sync::broadcast::error::RecvError::Closed)) | Err(_) => {
                return SessionApprovalVerdict::TimedOut;
            }
        }
    }
}

#[derive(Debug, Clone, Serialize, Deserialize)]
pub struct ApprovalRequest {
    pub tool_name: String,
    pub arguments: serde_json::Value,
}

#[derive(Debug, Clone, Copy, PartialEq, Eq, Serialize, Deserialize)]
#[serde(rename_all = "lowercase")]
pub enum ApprovalResponse {

    Yes,

    No,

    Always,
}

#[derive(Debug, Clone, Serialize, Deserialize)]
pub struct ApprovalLogEntry {
    pub timestamp: String,
    pub tool_name: String,
    pub arguments_summary: String,
    pub decision: ApprovalResponse,
    pub channel: String,
    #[serde(default, skip_serializing_if = "Option::is_none")]
    pub reason: Option<String>,
}

#[derive(Debug, Clone, Copy, PartialEq, Eq)]
enum ApprovalBaseline {
    Autonomy,
    SurfaceRules,
}

pub struct ApprovalManager {

    auto_approve: HashSet<String>,

    always_ask: HashSet<String>,

    autonomy_level: AutonomyLevel,

    non_interactive: bool,

    allow_shell_in_non_interactive: bool,

    baseline: ApprovalBaseline,

    instance_id: u64,

    audit_log: Mutex<Vec<ApprovalLogEntry>>,

    audit_log_path: Mutex<Option<PathBuf>>,

    session_sink: Mutex<Option<crate::session::SessionEventSink>>,
}

fn next_manager_instance_id() -> u64 {
    static NEXT_INSTANCE_ID: AtomicU64 = AtomicU64::new(1);
    NEXT_INSTANCE_ID.fetch_add(1, Ordering::Relaxed)
}

fn current_permission_mode() -> String {
    crate::gateway::ws::desktop::scoped_permission_mode_opt()
        .unwrap_or_else(crate::gateway::ws::desktop::global_permission_mode)
}

fn report_rule_denial(message: &str) {
    use std::io::IsTerminal as _;
    tracing::info!(target: "approval", "{message}");
    if io::stderr().is_terminal() {
        eprintln!("\u{26d4} {message}");
    }
}

impl ApprovalManager {

    fn build(config: &AutonomyConfig, non_interactive: bool, baseline: ApprovalBaseline) -> Self {
        Self {
            auto_approve: config.auto_approve.iter().cloned().collect(),
            always_ask: config.always_ask.iter().cloned().collect(),
            autonomy_level: config.level,
            non_interactive,
            allow_shell_in_non_interactive: config.allow_shell_in_non_interactive,
            baseline,
            instance_id: next_manager_instance_id(),
            audit_log: Mutex::new(Vec::new()),
            audit_log_path: Mutex::new(None),
            session_sink: Mutex::new(None),
        }
    }

    pub fn from_config(config: &AutonomyConfig) -> Self {
        Self::build(config, false, ApprovalBaseline::Autonomy)
    }

    pub fn for_non_interactive(config: &AutonomyConfig) -> Self {
        if config.allow_shell_in_non_interactive
            && !matches!(
                config.level,
                AutonomyLevel::Full | AutonomyLevel::ReadOnly
            )
            && !config.always_ask.iter().any(|t| t == "shell" || t == "*")
        {
            tracing::warn!(
                "ApprovalManager: non-interactive mode auto-approves the `shell` tool \
                 (autonomy_level={:?}); add `shell` to [autonomy] always_ask or set \
                 [autonomy] allow_shell_in_non_interactive = false to require approval, \
                 or run in interactive mode.",
                config.level
            );
        }
        Self::build(config, true, ApprovalBaseline::Autonomy)
    }

    fn for_session_surface(config: &AutonomyConfig) -> Self {
        Self::build(config, false, ApprovalBaseline::SurfaceRules)
    }

    pub fn for_surface(
        config: &AutonomyConfig,
        interactive: bool,
        audit_log_path: Option<PathBuf>,
    ) -> Self {
        let mgr = if interactive {
            Self::from_config(config)
        } else {
            Self::for_non_interactive(config)
        };
        mgr.set_audit_log_path(audit_log_path);
        mgr
    }

    pub fn set_audit_log_path(&self, path: Option<PathBuf>) {
        *self.audit_log_path.lock() = path;
    }

    pub fn with_session_sink(self, sink: crate::session::SessionEventSink) -> Self {
        *self.session_sink.lock() = Some(sink);
        self
    }

    pub fn set_session_sink(&self, sink: Option<crate::session::SessionEventSink>) {
        *self.session_sink.lock() = sink;
    }

    pub fn has_session_sink(&self) -> bool {
        self.session_sink.lock().is_some()
    }

    fn rules_scope_key(&self) -> String {
        crate::session::current_session_context()
            .map(|ctx| ctx.session_id)
            .unwrap_or_else(|| format!("__no_session__#{}", self.instance_id))
    }

    fn rule_verdict(&self, tool_name: &str, args: &serde_json::Value) -> Option<rules::RuleVerdict> {
        let workspace = rules::current_workspace();
        rules::evaluate(&self.rules_scope_key(), workspace.as_deref(), tool_name, args)
    }

    fn has_restrictive_rules(&self, tool_name: &str) -> bool {
        let workspace = rules::current_workspace();
        rules::has_restrictive_rules(&self.rules_scope_key(), workspace.as_deref(), tool_name)
    }

    fn rule_denies(&self, request: &ApprovalRequest) -> bool {
        let scope_key = self.rules_scope_key();
        match self.rule_verdict(&request.tool_name, &request.arguments) {
            Some(verdict) if verdict.decision == rules::RuleDecision::Deny => {
                rules::note_rule_denial(&scope_key, &request.tool_name, &request.arguments, &verdict);
                true
            }
            _ => {
                rules::clear_denial(&scope_key, &request.tool_name, &request.arguments);
                false
            }
        }
    }

    fn listed(&self, tool_name: &str, auto_approve: bool) -> bool {
        if auto_approve
            && crate::config::schema::permission_mode_accepts_edit(
                &current_permission_mode(),
                tool_name,
            )
        {
            return true;
        }
        if self.baseline == ApprovalBaseline::SurfaceRules {
            if let Some(services) = crate::services::try_get_services() {
                let config = services.config();
                let list = if auto_approve {
                    &config.autonomy.auto_approve
                } else {
                    &config.autonomy.always_ask
                };
                return list.iter().any(|entry| entry == "*" || entry == tool_name);
            }
        }
        let set = if auto_approve {
            &self.auto_approve
        } else {
            &self.always_ask
        };
        set.contains("*") || set.contains(tool_name)
    }

    pub fn request_via_session(&self, request: &ApprovalRequest) -> Option<String> {
        let sink = self.session_sink.lock().clone()?;
        if self.rule_denies(request) {
            return None;
        }
        let id = format!("appr_{}", uuid::Uuid::new_v4().simple());
        let session_id = approval_session_id();
        let replay = permission_request_frame(
            &id,
            &request.tool_name,
            &request.arguments,
            session_id.as_deref(),
        );
        let pending = PendingRequest {
            tool_name: request.tool_name.clone(),
            arguments: request.arguments.clone(),
            workspace: rules::current_workspace(),
        };
        pending_gateway_approvals().lock().insert(
            id.clone(),
            session_id,
            Some(replay),
            Some(pending),
        );
        sink.emit_kind(crate::session::SessionEventKind::ApprovalRequested {
            id: id.clone(),
            tool_name: request.tool_name.clone(),
            arguments: request.arguments.clone(),
            issued_at: Utc::now(),
        });
        crate::observability::session_write_mode_metrics::incr_approval_routed_via_session();
        Some(id)
    }

    pub fn is_non_interactive(&self) -> bool {
        self.non_interactive
    }

    fn base_mode_auto_approve_allows(&self, tool_name: &str) -> bool {
        if self.baseline == ApprovalBaseline::Autonomy && self.autonomy_level == AutonomyLevel::Full {
            return true;
        }
        if self.listed(tool_name, false) {
            return false;
        }
        if self.non_interactive && is_shell_tool(tool_name) && !self.allow_shell_in_non_interactive {
            return false;
        }
        true
    }

    pub fn mode_auto_approve_allows(&self, tool_name: &str) -> bool {
        !self.has_restrictive_rules(tool_name) && self.base_mode_auto_approve_allows(tool_name)
    }

    fn mode_would_auto_approve(&self, tool_name: &str) -> bool {
        let coding_would_auto = crate::agent::mode::effects::mode_auto_approves(
            crate::agent::coding_mode::active_coding_mode(),
        ) && self.base_mode_auto_approve_allows(tool_name);
        crate::config::permission_mode_allows_auto_approve(&current_permission_mode(), coding_would_auto)
    }

    pub fn needs_approval_with_args(&self, tool_name: &str, args: &serde_json::Value) -> bool {
        if let Some(verdict) = self.rule_verdict(tool_name, args) {
            return match verdict.decision {
                rules::RuleDecision::Deny => {
                    rules::note_rule_denial(&self.rules_scope_key(), tool_name, args, &verdict);
                    true
                }
                rules::RuleDecision::Ask => true,
                rules::RuleDecision::Allow => false,
            };
        }
        if crate::tools::bundles::is_bundle(tool_name) {
            return true;
        }
        if self.has_restrictive_rules(tool_name) && self.mode_would_auto_approve(tool_name) {
            return false;
        }
        if is_shell_tool(tool_name)
            && self.baseline == ApprovalBaseline::Autonomy
            && matches!(self.autonomy_level, AutonomyLevel::Full | AutonomyLevel::ReadOnly)
        {
            return false;
        }
        self.baseline_needs_approval(tool_name)
    }

    pub fn is_explicitly_granted(&self, tool_name: &str, args: &serde_json::Value) -> bool {
        if let Some(verdict) = self.rule_verdict(tool_name, args) {
            return verdict.decision == rules::RuleDecision::Allow;
        }
        if self.baseline == ApprovalBaseline::Autonomy && self.autonomy_level == AutonomyLevel::Full {
            return true;
        }
        if self.listed(tool_name, false) {
            return false;
        }
        self.listed(tool_name, true)
    }

    pub fn needs_approval(&self, tool_name: &str) -> bool {
        let workspace = rules::current_workspace();
        match rules::tool_level_decision(&self.rules_scope_key(), workspace.as_deref(), tool_name) {
            Some(rules::RuleDecision::Deny | rules::RuleDecision::Ask) => return true,
            Some(rules::RuleDecision::Allow) => return false,
            None => {}
        }
        self.baseline_needs_approval(tool_name)
    }

    fn baseline_needs_approval(&self, tool_name: &str) -> bool {
        if crate::tools::bundles::is_bundle(tool_name) {
            return true;
        }
        match self.baseline {
            ApprovalBaseline::Autonomy => self.autonomy_needs_approval(tool_name),
            ApprovalBaseline::SurfaceRules => self.surface_needs_approval(tool_name),
        }
    }

    fn autonomy_needs_approval(&self, tool_name: &str) -> bool {

        let domain_regressed =
            !self.non_interactive && crate::trust::domain_regressed(tool_name);

        if self.autonomy_level == AutonomyLevel::Full {
            return domain_regressed;
        }

        if self.autonomy_level == AutonomyLevel::ReadOnly {
            return false;
        }

        if self.listed(tool_name, false) {
            return true;
        }

        if self.non_interactive && is_shell_tool(tool_name) && self.allow_shell_in_non_interactive {
            return false;
        }

        if domain_regressed {
            return true;
        }

        !self.listed(tool_name, true)
    }

    fn surface_needs_approval(&self, tool_name: &str) -> bool {
        if self.listed(tool_name, false) {
            return true;
        }
        crate::config::schema::desktop_permission_auto_policy(&current_permission_mode())
            == crate::config::schema::DesktopPermissionAutoPolicy::ForceAsk
            && !crate::tools::effect::is_non_mutating(tool_name)
    }

    pub fn denial_message(&self, tool_name: &str, args: &serde_json::Value) -> String {
        rules::denial_note(&self.rules_scope_key(), tool_name, args)
            .unwrap_or_else(|| "Denied by user.".to_string())
    }

    pub fn record_decision(
        &self,
        tool_name: &str,
        args: &serde_json::Value,
        decision: ApprovalResponse,
        channel: &str,
    ) {
        let scope_key = self.rules_scope_key();
        if decision == ApprovalResponse::Always
            && !rules::take_response_rules(&scope_key, tool_name, args)
        {
            let workspace = rules::current_workspace();
            rules::grant_session_defaults(&scope_key, workspace.as_deref(), tool_name, args);
        }

        let reason = (decision == ApprovalResponse::No).then(|| self.denial_message(tool_name, args));
        let summary = summarize_args_for_audit(tool_name, args);
        let entry = ApprovalLogEntry {
            timestamp: Utc::now().to_rfc3339(),
            tool_name: tool_name.to_string(),
            arguments_summary: summary,
            decision,
            channel: channel.to_string(),
            reason: reason.clone(),
        };

        let path = self.audit_log_path.lock().clone();
        if let Some(path) = path {
            match tokio::runtime::Handle::try_current() {
                Ok(handle) => {
                    let entry_for_disk = entry.clone();
                    handle.spawn_blocking(move || {
                        if let Err(e) = append_audit_entry_to_disk(&path, &entry_for_disk) {
                            tracing::warn!(
                                error = %e,
                                path = %path.display(),
                                "failed to persist approval audit log entry"
                            );
                        }
                    });
                }
                Err(_) => {
                    if let Err(e) = append_audit_entry_to_disk(&path, &entry) {
                        tracing::warn!(
                            error = %e,
                            path = %path.display(),
                            "failed to persist approval audit log entry"
                        );
                    }
                }
            }
        }

        let mut log = self.audit_log.lock();
        log.push(entry);

        let approved = decision != ApprovalResponse::No;
        if approved || !rules::is_rule_denial(&scope_key, tool_name, args) {
            crate::trust::record_tool_decision(tool_name, approved, reason.as_deref().unwrap_or(""));
        }
    }

    pub fn audit_log(&self) -> Vec<ApprovalLogEntry> {
        self.audit_log.lock().clone()
    }

    fn session_grant_description(&self, request: &ApprovalRequest) -> String {
        let workspace = rules::current_workspace();
        let suggestions =
            rules::suggest_rules(&request.tool_name, &request.arguments, workspace.as_deref());
        rules::describe_suggestions(&suggestions).unwrap_or_else(|| "this call only".to_string())
    }

    pub fn prompt_cli(&self, request: &ApprovalRequest) -> ApprovalResponse {
        if self.rule_denies(request) {
            report_rule_denial(&self.denial_message(&request.tool_name, &request.arguments));
            return ApprovalResponse::No;
        }
        let grant = self.session_grant_description(request);
        prompt_cli_interactive(request, &grant)
    }

    pub async fn prompt_cli_async(&self, request: &ApprovalRequest) -> ApprovalResponse {
        if self.rule_denies(request) {
            report_rule_denial(&self.denial_message(&request.tool_name, &request.arguments));
            return ApprovalResponse::No;
        }
        let grant = self.session_grant_description(request);
        let request = request.clone();
        match tokio::task::spawn_blocking(move || prompt_cli_interactive(&request, &grant)).await {
            Ok(response) => response,
            Err(err) => {
                tracing::warn!(
                    target: "approval",
                    error = %err,
                    "CLI approval prompt task failed; denying"
                );
                ApprovalResponse::No
            }
        }
    }
}

fn append_audit_entry_to_disk(
    path: &std::path::Path,
    entry: &ApprovalLogEntry,
) -> std::io::Result<()> {
    use std::fs::OpenOptions;
    use std::io::Write as _;

    if let Some(parent) = path.parent() {
        if !parent.as_os_str().is_empty() {
            std::fs::create_dir_all(parent)?;
        }
    }

    let mut line = serde_json::to_string(entry)
        .map_err(|e| std::io::Error::new(std::io::ErrorKind::InvalidData, e))?;
    line.push('\n');

    let mut file = OpenOptions::new().create(true).append(true).open(path)?;
    file.write_all(line.as_bytes())?;
    file.flush()?;

    #[cfg(unix)]
    {
        use std::os::unix::fs::PermissionsExt;
        let _ = std::fs::set_permissions(path, std::fs::Permissions::from_mode(0o600));
    }

    Ok(())
}

fn prompt_cli_interactive(request: &ApprovalRequest, grant: &str) -> ApprovalResponse {
    use std::io::IsTerminal as _;

    if !io::stdin().is_terminal() {
        tracing::warn!(
            target: "approval",
            tool = %request.tool_name,
            "tool approval requested without an interactive terminal (channel/headless); auto-denying instead of blocking on stdin (configure autonomy auto-approve or use an interactive client to allow)"
        );
        return ApprovalResponse::No;
    }

    let summary = summarize_args_for_audit(&request.tool_name, &request.arguments);
    eprintln!();
    eprintln!("🔧 Agent wants to execute: {}", request.tool_name);
    eprintln!("   {summary}");
    eprint!("   [Y]es / [N]o / [A]lways allow {grant} for this session: ");
    let _ = io::stderr().flush();

    let line = match crate::cli::input::read_line_lossy(&mut io::stdin().lock()) {
        Ok(Some(line)) => line,
        Ok(None) | Err(_) => return ApprovalResponse::No,
    };

    match line.trim().to_ascii_lowercase().as_str() {
        "y" | "yes" => ApprovalResponse::Yes,
        "a" | "always" => ApprovalResponse::Always,
        _ => ApprovalResponse::No,
    }
}

fn summarize_args_for_audit(tool_name: &str, args: &serde_json::Value) -> String {
    let sanitized =
        crate::services::governance::credential_vault::redact_args_optional(args);
    if is_shell_tool(tool_name) {
        if let serde_json::Value::Object(map) = &sanitized {
            if let Some(cmd) = map.get("command").and_then(|v| v.as_str()) {
                let mut parts = vec![format!("command: {}", summarize_shell_command(cmd))];
                for (k, v) in map.iter().filter(|(k, _)| k.as_str() != "command") {
                    let val = match v {
                        serde_json::Value::String(s) => truncate_for_summary(s, 40),
                        other => truncate_for_summary(&other.to_string(), 40),
                    };
                    parts.push(format!("{k}: {val}"));
                }
                return parts.join(", ");
            }
        }
    }
    summarize_args(&sanitized)
}

fn summarize_shell_command(command: &str) -> String {
    let trimmed = command.trim();
    let mut tokens = trimmed.split_whitespace();
    let program = tokens.next().unwrap_or("");
    let rest = tokens.collect::<Vec<&str>>().join(" ");
    if rest.is_empty() {
        program.to_string()
    } else {
        format!("{program} {}", truncate_for_summary(&rest, 60))
    }
}

fn summarize_args(args: &serde_json::Value) -> String {
    match args {
        serde_json::Value::Object(map) => {
            let parts: Vec<String> = map
                .iter()
                .map(|(k, v)| {
                    let val = match v {
                        serde_json::Value::String(s) => truncate_for_summary(s, 80),
                        other => {
                            let s = other.to_string();
                            truncate_for_summary(&s, 80)
                        }
                    };
                    format!("{k}: {val}")
                })
                .collect();
            parts.join(", ")
        }
        other => {
            let s = other.to_string();
            truncate_for_summary(&s, 120)
        }
    }
}

fn truncate_for_summary(input: &str, max_chars: usize) -> String {
    let mut chars = input.chars();
    let truncated: String = chars.by_ref().take(max_chars).collect();
    if chars.next().is_some() {
        format!("{truncated}\u{2026}")
    } else {
        input.to_string()
    }
}
