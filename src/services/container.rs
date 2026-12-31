// SPDX-License-Identifier: MIT
// Copyright (c) 2025-2026 SenWeaver
// Licensed under the MIT License.
use std::path::PathBuf;
use std::sync::atomic::{AtomicUsize, Ordering};
use std::sync::{Arc, OnceLock};

use super::agent_summary::AgentSummaryService;
use super::assist::analytics::AnalyticsService;
use super::compact::CompactService;
use super::memory::extract::ExtractionConfig;
use super::lsp::LspService;
use super::mcp_manager::McpManager;
use super::assist::notifier::Notifier;
use super::oauth::OAuthService;
use super::plugin_service::PluginService;
use super::governance::policy_limits::{PolicyLimitsService, PolicyRule};
use super::prompt_suggestion::PromptSuggestionService;
use super::memory::session::SessionMemoryService;
use super::settings_sync::{ConflictStrategy, SettingsSyncService};
use super::memory::team_sync::TeamMemorySyncService;
use super::assist::tips::TipManager;
use super::token_estimation::TokenEstimator;
use super::tool_telemetry::activation_store::ToolActivationStore;
use super::tool_telemetry::use_summary::ToolUseSummaryService;

use crate::agent::coding_mode::{CodingMode, CodingModeHandle};
use crate::commands::registry::CommandRegistry;
use crate::tools::todo_write::TodoStore;

const MAX_RESTORED_CODING_SESSIONS: usize = 4096;

pub struct RuntimeFlags {
    pub effort: parking_lot::RwLock<String>,
    pub vim_mode: parking_lot::RwLock<String>,
    pub color_mode: parking_lot::RwLock<String>,
}

impl Default for RuntimeFlags {
    fn default() -> Self {
        Self {
            effort: parking_lot::RwLock::new(
                std::env::var("SEN_EFFORT").unwrap_or_else(|_| "medium".into()),
            ),
            vim_mode: parking_lot::RwLock::new(
                std::env::var("SEN_VIM_MODE").unwrap_or_else(|_| "off".into()),
            ),
            color_mode: parking_lot::RwLock::new(
                std::env::var("SEN_COLOR").unwrap_or_else(|_| "auto".into()),
            ),
        }
    }
}

impl RuntimeFlags {
    pub fn get_effort(&self) -> String {
        self.effort.read().clone()
    }
    pub fn set_effort(&self, val: &str) {
        *self.effort.write() = val.to_string();
    }
    pub fn get_vim_mode(&self) -> String {
        self.vim_mode.read().clone()
    }
    pub fn set_vim_mode(&self, val: &str) {
        *self.vim_mode.write() = val.to_string();
    }
    pub fn get_color_mode(&self) -> String {
        self.color_mode.read().clone()
    }
    pub fn set_color_mode(&self, val: &str) {
        *self.color_mode.write() = val.to_string();
    }
}

pub struct ServiceContainer {

    pub analytics: AnalyticsService,
    pub compact: CompactService,
    pub lsp: LspService,
    pub mcp: McpManager,

    pub session_memory: SessionMemoryService,

    pub token_estimator: TokenEstimator,

    pub notifier: Notifier,

    pub oauth: OAuthService,

    pub agent_summary: AgentSummaryService,

    pub extraction_config: ExtractionConfig,

    pub plugin_service: PluginService,
    pub policy_limits: PolicyLimitsService,

    pub prompt_suggestion: PromptSuggestionService,

    pub settings_sync: SettingsSyncService,

    pub team_memory_sync: TeamMemorySyncService,

    pub tool_use_summary: Arc<parking_lot::Mutex<ToolUseSummaryService>>,

    pub command_registry: CommandRegistry,

    pub coding_mode: CodingModeHandle,

    session_modes: parking_lot::Mutex<std::collections::HashMap<String, SessionModeState>>,

    global_auto_coding_mode: Arc<std::sync::atomic::AtomicBool>,

    session_pending_plans:
        Arc<parking_lot::RwLock<std::collections::HashMap<String, String>>>,

    #[cfg(feature = "tool-curator")]
    pub curator_state: crate::tools::curator::state::CuratorState,

    pub todo_store: TodoStore,

    pub max_context_tokens: AtomicUsize,

    pub runtime_flags: Arc<RuntimeFlags>,

    pub shared_config: Arc<crate::config::hot_reload::SharedConfig>,

    pub agent_metrics: Arc<crate::observability::agent_metrics::AgentMetrics>,

    pub blackboard: Arc<crate::memory::blackboard::Blackboard>,

    pub health_broadcaster: crate::agent::health_signal::HealthBroadcaster,

    pub deferred_builtin_names: Arc<
        parking_lot::RwLock<
            std::collections::HashMap<String, std::collections::HashSet<String>>,
        >,
    >,

    pub tool_activation_store: Arc<ToolActivationStore>,

    pub template_library: super::template_library::TemplateLibraryStore,

    pub tool_search_invocations_total: Arc<std::sync::atomic::AtomicU64>,
    pub tool_search_activations_total: Arc<std::sync::atomic::AtomicU64>,
    pub tool_search_high_risk_blocked_total: Arc<std::sync::atomic::AtomicU64>,
    pub tool_search_total_latency_ms: Arc<std::sync::atomic::AtomicU64>,
    pub tool_search_latency_samples: Arc<std::sync::atomic::AtomicU64>,

    pub proxy_runtime: Arc<crate::services::proxy::runtime::ProxyRuntime>,

    pub remote_sessions: crate::remote::manager::RemoteSessionManager,

    pub tips: parking_lot::Mutex<TipManager>,
}

#[derive(Debug, Clone, Default, PartialEq, Eq, serde::Serialize, serde::Deserialize)]
#[serde(rename_all = "camelCase", default)]
pub struct SessionContextBinding {
    pub scene: Option<String>,
    pub interaction: Option<String>,
    pub expert_id: Option<String>,
    pub knowledge_base_ids: Vec<String>,
    #[serde(skip_serializing_if = "Option::is_none")]
    pub mcp_servers: Option<Vec<String>>,
    #[serde(skip_serializing_if = "Option::is_none")]
    pub coding_preference: Option<String>,
    #[serde(skip_serializing_if = "Option::is_none")]
    pub coding_auto: Option<bool>,
    #[serde(skip_serializing_if = "Option::is_none")]
    pub coding_permission: Option<String>,
}

impl SessionContextBinding {
    pub fn is_empty(&self) -> bool {
        self.scene.is_none()
            && self.interaction.is_none()
            && self.expert_id.is_none()
            && self.knowledge_base_ids.is_empty()
            && self.mcp_servers.is_none()
            && self.coding_preference.is_none()
            && self.coding_auto.is_none()
            && self.coding_permission.is_none()
    }
}

#[derive(Debug, Clone, serde::Serialize, serde::Deserialize)]
pub struct DebugSelection {
    pub submode_id: String,
    pub params: serde_json::Value,
}

#[derive(Debug, Clone, Default, serde::Serialize, serde::Deserialize)]
struct SessionModeSelections {
    #[serde(default, skip_serializing_if = "Option::is_none")]
    debug: Option<DebugSelection>,
    #[serde(default, skip_serializing_if = "Option::is_none")]
    context: Option<SessionContextBinding>,
    #[serde(default, skip_serializing_if = "Option::is_none")]
    permission: Option<String>,
    #[serde(default, skip_serializing_if = "Option::is_none")]
    scene_permission_snapshot: Option<bool>,
}

#[derive(Debug, Clone, Default)]
struct SessionModeState {
    mode: Option<CodingMode>,
    auto: bool,
    selections: SessionModeSelections,
}

#[derive(Debug, Clone, Copy, Default, serde::Serialize, serde::Deserialize)]
pub struct ToolSearchMetricsSnapshot {
    pub invocations: u64,
    pub activations: u64,
    pub high_risk_blocked: u64,
    pub avg_latency_ms: u64,
}

pub struct ServiceContainerConfig {
    pub data_dir: PathBuf,
    pub team_sync_enabled: bool,
    pub policy_rules: Vec<PolicyRule>,
    pub conflict_strategy: ConflictStrategy,

    pub shared_config: Option<Arc<crate::config::hot_reload::SharedConfig>>,
}

impl Default for ServiceContainerConfig {
    fn default() -> Self {
        Self {
            data_dir: crate::config::schema::resolved_sen_dir_sync(),
            team_sync_enabled: false,
            policy_rules: Vec::new(),
            conflict_strategy: ConflictStrategy::LastWriterWins,
            shared_config: None,
        }
    }
}

impl ServiceContainer {

    pub fn new(cfg: ServiceContainerConfig) -> Self {
        let sync_file = cfg.data_dir.join("settings_sync.json");

        let command_registry = register_all_commands();

        let shared_config = cfg.shared_config.unwrap_or_else(|| {
            Arc::new(crate::config::hot_reload::SharedConfig::new(
                crate::config::schema::Config::default(),
            ))
        });

        Self {
            analytics: AnalyticsService::new_with_persistence(
                true,
                Some(cfg.data_dir.join("analytics")),
            ),
            compact: CompactService,
            lsp: LspService::new(),
            mcp: McpManager::new(),
            notifier: Notifier::new(),
            oauth: OAuthService::new(),
            session_memory: SessionMemoryService::new(),
            token_estimator: TokenEstimator::new(4.0),

            agent_summary: AgentSummaryService,
            extraction_config: ExtractionConfig::default(),
            plugin_service: PluginService::new(),
            policy_limits: PolicyLimitsService::new(cfg.policy_rules),
            prompt_suggestion: PromptSuggestionService,
            settings_sync: SettingsSyncService::new(sync_file, cfg.conflict_strategy),
            team_memory_sync: TeamMemorySyncService::new(cfg.team_sync_enabled),
            tool_use_summary: Arc::new(parking_lot::Mutex::new(ToolUseSummaryService::new())),

            command_registry,
            coding_mode: {
                let raw = crate::util::get_runtime_var("SEN_CODING_MODE");
                let is_auto = raw
                    .as_deref()
                    .is_some_and(|s| s.eq_ignore_ascii_case("auto"));
                crate::agent::coding_mode::coding_mode_handle_with(
                    raw.as_deref()
                        .filter(|_| !is_auto)
                        .and_then(CodingMode::from_str_loose)
                        .unwrap_or_default(),
                )
            },
            session_modes: parking_lot::Mutex::new(std::collections::HashMap::new()),
            global_auto_coding_mode: Arc::new(std::sync::atomic::AtomicBool::new(
                crate::util::get_runtime_var("SEN_CODING_MODE")
                    .as_deref()
                    .is_some_and(|s| s.eq_ignore_ascii_case("auto")),
            )),
            session_pending_plans: Arc::new(parking_lot::RwLock::new(
                std::collections::HashMap::new(),
            )),
            #[cfg(feature = "tool-curator")]
            curator_state: crate::tools::curator::state::shared_curator_state(),
            todo_store: crate::tools::todo_write::new_todo_store(),
            max_context_tokens: AtomicUsize::new(128_000),
            runtime_flags: Arc::new(RuntimeFlags::default()),
            shared_config,
            agent_metrics: Arc::new(crate::observability::agent_metrics::AgentMetrics::new()),
            blackboard: Arc::new(crate::memory::blackboard::Blackboard::new()),
            health_broadcaster: crate::agent::health_signal::HealthBroadcaster::new(),
            deferred_builtin_names: Arc::new(parking_lot::RwLock::new(
                std::collections::HashMap::new(),
            )),
            tool_activation_store: Arc::new(ToolActivationStore::new(
                cfg.data_dir.join("tool_activations"),
            )),
            template_library: super::template_library::TemplateLibraryStore::new(&cfg.data_dir),
            tool_search_invocations_total: Arc::new(std::sync::atomic::AtomicU64::new(0)),
            tool_search_activations_total: Arc::new(std::sync::atomic::AtomicU64::new(0)),
            tool_search_high_risk_blocked_total: Arc::new(std::sync::atomic::AtomicU64::new(0)),
            tool_search_total_latency_ms: Arc::new(std::sync::atomic::AtomicU64::new(0)),
            tool_search_latency_samples: Arc::new(std::sync::atomic::AtomicU64::new(0)),

            proxy_runtime: crate::services::proxy::runtime::ProxyRuntime::global(),
            remote_sessions: crate::remote::manager::RemoteSessionManager::new(),
            tips: parking_lot::Mutex::new(TipManager::new(2)),
        }
    }

    pub fn proxy_runtime(&self) -> &crate::services::proxy::runtime::ProxyRuntime {
        &self.proxy_runtime
    }

    pub fn record_tool_search_invocation(&self, latency_ms: u64) {
        use std::sync::atomic::Ordering;
        self.tool_search_invocations_total
            .fetch_add(1, Ordering::Relaxed);
        self.tool_search_total_latency_ms
            .fetch_add(latency_ms, Ordering::Relaxed);
        self.tool_search_latency_samples
            .fetch_add(1, Ordering::Relaxed);
    }

    pub fn record_tool_search_activations(&self, count: u64) {
        use std::sync::atomic::Ordering;
        if count > 0 {
            self.tool_search_activations_total
                .fetch_add(count, Ordering::Relaxed);
        }
    }

    pub fn record_tool_search_high_risk_blocked(&self) {
        use std::sync::atomic::Ordering;
        self.tool_search_high_risk_blocked_total
            .fetch_add(1, Ordering::Relaxed);
    }

    pub fn tool_search_metrics_snapshot(&self) -> ToolSearchMetricsSnapshot {
        use std::sync::atomic::Ordering;
        let invocations = self.tool_search_invocations_total.load(Ordering::Relaxed);
        let activations = self.tool_search_activations_total.load(Ordering::Relaxed);
        let blocked = self
            .tool_search_high_risk_blocked_total
            .load(Ordering::Relaxed);
        let total = self.tool_search_total_latency_ms.load(Ordering::Relaxed);
        let samples = self.tool_search_latency_samples.load(Ordering::Relaxed);
        let avg = if samples > 0 { total / samples } else { 0 };
        ToolSearchMetricsSnapshot {
            invocations,
            activations,
            high_risk_blocked: blocked,
            avg_latency_ms: avg,
        }
    }

    pub fn set_max_context_tokens(&self, tokens: usize) {
        self.max_context_tokens.store(tokens, Ordering::Relaxed);
    }

    pub fn get_max_context_tokens(&self) -> usize {
        self.max_context_tokens.load(Ordering::Relaxed)
    }

    pub fn has_command(&self, name: &str) -> bool {
        self.command_registry.find(name).is_some()
    }

    pub fn check_tool_policy(&self, tool_name: &str) -> bool {
        self.policy_limits.check_tool(tool_name).allowed
    }

    pub fn check_model_policy(&self, model_id: &str) -> bool {
        self.policy_limits.check_model(model_id).allowed
    }

    pub fn check_spending_policy(&self, current_cents: u64) -> bool {
        self.policy_limits.check_spending(current_cents).allowed
    }

    pub fn check_write_path_policy(&self, path: &str) -> bool {
        self.policy_limits.check_write_path(path).allowed
    }

    pub fn config(&self) -> Arc<crate::config::schema::Config> {
        self.shared_config.load()
    }

    pub fn config_subscribe(
        &self,
    ) -> tokio::sync::broadcast::Receiver<crate::config::ConfigChangedEvent> {
        self.shared_config.subscribe()
    }

    pub fn update_config(&self, new_config: crate::config::schema::Config) {
        self.shared_config
            .store(new_config, vec!["service_container.update".into()]);
    }

    pub fn config_subscribe_filtered(
        &self,
        prefixes: Vec<String>,
        callback: impl FnMut(Arc<crate::config::schema::Config>) + Send + 'static,
    ) -> crate::runtime::TaskHandle {
        self.shared_config
            .clone()
            .subscribe_filtered(prefixes, callback)
    }

    fn load_session_mode_state(
        states: &mut std::collections::HashMap<String, SessionModeState>,
        session_key: &str,
    ) -> std::io::Result<SessionModeState> {
        if let Some(state) = states.get(session_key) {
            return Ok(state.clone());
        }
        let Some(backend) = crate::channels::session::global_session_backend() else {
            return Ok(SessionModeState::default());
        };
        let state = match backend.get_session_coding_mode(session_key)? {
            Some(record) => {
                let mut selections: SessionModeSelections = record.selections.as_deref()
                    .map(serde_json::from_str)
                    .transpose().map_err(std::io::Error::other)?
                    .unwrap_or_default();
                selections.permission = selections.permission.map(|permission| {
                    crate::config::normalize_desktop_permission_mode(&permission)
                        .unwrap_or("plan").to_string()
                });
                if let Some(context) = selections.context.as_mut() {
                    context.coding_permission = context.coding_permission.take().map(|permission| {
                        crate::config::normalize_desktop_permission_mode(&permission)
                            .unwrap_or("plan").to_string()
                    });
                    if selections.scene_permission_snapshot != Some(true)
                        && matches!(context.coding_permission.as_deref(), Some("bypassPermissions" | "dontAsk"))
                    {
                        context.coding_permission = Some("askEveryTime".to_string());
                    }
                }
                let mut mode = record.mode.as_deref().map(|mode| {
                    CodingMode::from_str_loose(mode).unwrap_or(CodingMode::Plan)
                });
                let mut auto = record.auto;
                if selections.scene_permission_snapshot != Some(true) {
                    if let Some(context) = selections.context.as_ref() {
                        use crate::agent::scene::{Interaction, Scene};
                        if matches!(context.scene.as_deref().and_then(Scene::parse), Some(Scene::Work | Scene::Create)) {
                            let expected = context.interaction.as_deref().and_then(Interaction::parse)
                                .unwrap_or(Interaction::Agent).coding_mode();
                            if auto || mode != Some(expected) {
                                mode = Some(expected);
                                auto = false;
                                selections.permission = Some("plan".to_string());
                            }
                            selections.scene_permission_snapshot = Some(true);
                        }
                    }
                }
                SessionModeState { mode, auto, selections }
            }
            None => SessionModeState::default(),
        };
        if states.len() >= MAX_RESTORED_CODING_SESSIONS {
            states.clear();
        }
        states.insert(session_key.to_string(), state.clone());
        Ok(state)
    }

    fn session_mode_state(&self, session_key: &str) -> SessionModeState {
        let mut states = self.session_modes.lock();
        Self::load_session_mode_state(&mut states, session_key).unwrap_or_else(|error| {
            tracing::warn!(target: "coding_mode", session_key, %error, "failed to restore session mode state");
            SessionModeState {
                mode: Some(CodingMode::Plan),
                auto: false,
                selections: SessionModeSelections {
                    permission: Some("plan".to_string()),
                    ..Default::default()
                },
            }
        })
    }

    fn update_session_mode_state<T>(
        &self,
        session_key: &str,
        update: impl FnOnce(&mut SessionModeState) -> T,
    ) -> std::io::Result<T> {
        let mut states = self.session_modes.lock();
        let backend = crate::channels::session::global_session_backend();
        let mut state = Self::load_session_mode_state(&mut states, session_key)?;
        let result = update(&mut state);
        if let Some(backend) = backend {
            let selections = &state.selections;
            let record = crate::channels::session::backend::SessionCodingModeRecord {
                mode: state.mode.map(|mode| mode.display_name().to_string()),
                auto: state.auto,
                selections: if selections.debug.is_some() || selections.context.is_some() || selections.permission.is_some() {
                    Some(serde_json::to_string(selections).map_err(std::io::Error::other)?)
                } else {
                    None
                },
            };
            backend.set_session_coding_mode(session_key, &record)?;
        }
        states.insert(session_key.to_string(), state);
        Ok(result)
    }

    pub fn session_coding_mode(&self, session_key: &str) -> Option<CodingMode> {
        self.session_mode_state(session_key).mode
    }

    pub fn session_mode_selection(&self, session_key: &str) -> (Option<CodingMode>, bool, Option<String>) {
        let state = self.session_mode_state(session_key);
        (state.mode, state.auto, state.selections.permission)
    }

    pub fn set_session_mode_selection(&self, session_key: &str, mode: Option<CodingMode>, auto: bool) -> std::io::Result<Option<String>> {
        self.update_session_mode_state(session_key, |state| {
            state.mode = if auto { state.mode } else { mode };
            state.auto = auto;
            state.selections.permission.clone()
        })
    }

    pub fn is_session_auto_coding_mode(&self, session_key: &str) -> bool {
        self.session_mode_state(session_key).auto
    }

    pub fn set_session_permission_mode(&self, session_key: &str, mode: &str) -> std::io::Result<()> {
        let mode = crate::config::normalize_desktop_permission_mode(mode)
            .ok_or_else(|| std::io::Error::new(std::io::ErrorKind::InvalidInput, "invalid permission mode"))?;
        self.update_session_mode_state(session_key, |state| {
            state.selections.permission = Some(mode.to_string());
        })
    }

    pub fn is_global_auto_coding_mode(&self) -> bool {
        self.global_auto_coding_mode.load(std::sync::atomic::Ordering::Relaxed)
    }

    pub fn set_global_auto_coding_mode(&self, enabled: bool) {
        self.global_auto_coding_mode
            .store(enabled, std::sync::atomic::Ordering::Relaxed);
    }

    pub fn session_context(&self, session_key: &str) -> SessionContextBinding {
        self.session_mode_state(session_key).selections.context.unwrap_or_default()
    }

    pub fn set_session_context(&self, session_key: &str, mut binding: SessionContextBinding) -> std::io::Result<SessionContextBinding> {
        use crate::agent::scene::{Interaction, Scene};
        self.update_session_mode_state(session_key, |state| {
            let current = state.selections.context.clone().unwrap_or_default();
            let previous_scene = current.scene.as_deref().and_then(Scene::parse);
            let next_scene = binding.scene.as_deref().and_then(Scene::parse);
            let was_interaction = matches!(previous_scene, Some(Scene::Work | Scene::Create));
            let is_interaction = matches!(next_scene, Some(Scene::Work | Scene::Create));
            binding.mcp_servers = current.mcp_servers;
            binding.coding_preference = current.coding_preference;
            binding.coding_auto = current.coding_auto;
            binding.coding_permission = current.coding_permission;
            if is_interaction {
                let interaction = binding.interaction.as_deref().and_then(Interaction::parse)
                    .unwrap_or(Interaction::Agent);
                binding.interaction = Some(interaction.as_str().to_string());
                if !was_interaction {
                    binding.coding_preference = state.mode.map(|mode| mode.display_name().to_string());
                    binding.coding_auto = Some(state.auto);
                    binding.coding_permission = state.selections.permission.take();
                }
                if previous_scene != next_scene || current.interaction != binding.interaction {
                    state.mode = Some(interaction.coding_mode());
                    state.auto = false;
                    state.selections.permission = None;
                }
            } else if was_interaction {
                state.mode = binding.coding_preference.take().as_deref().map(|mode| {
                    CodingMode::from_str_loose(mode).unwrap_or(CodingMode::Plan)
                });
                state.auto = binding.coding_auto.take().unwrap_or(false);
                state.selections.permission = binding.coding_permission.take();
            }
            state.selections.scene_permission_snapshot = is_interaction.then_some(true);
            state.selections.context = (!binding.is_empty()).then(|| binding.clone());
            binding
        })
    }

    pub fn set_session_connectors(&self, session_key: &str, servers: Option<Vec<String>>) -> std::io::Result<()> {
        self.update_session_mode_state(session_key, |state| {
            let mut binding = state.selections.context.take().unwrap_or_default();
            binding.mcp_servers = servers;
            state.selections.context = (!binding.is_empty()).then_some(binding);
        })
    }

    pub fn evict_session_mode_selections(&self, session_key: &str) {
        if crate::channels::session::global_session_backend().is_some() {
            self.session_modes.lock().remove(session_key);
        }
    }

    pub fn forget_session_mode_selections(&self, session_key: &str) {
        self.session_modes.lock().remove(session_key);
    }

    pub fn session_debug(&self, session_key: &str) -> Option<DebugSelection> {
        self.session_mode_state(session_key).selections.debug
    }

    pub fn set_session_debug(
        &self,
        session_key: &str,
        submode_id: String,
        params: serde_json::Value,
    ) -> std::io::Result<()> {
        self.update_session_mode_state(session_key, |state| {
            state.selections.debug = Some(DebugSelection { submode_id, params });
        })
    }

    pub fn resolve_coding_mode_for(&self, session_key: Option<&str>) -> CodingMode {
        session_key.and_then(|key| self.session_coding_mode(key))
            .unwrap_or_else(|| *self.coding_mode.read())
    }

    fn pending_plan_key() -> String {
        crate::session::current_session_context()
            .map(|c| c.session_id)
            .unwrap_or_else(|| "default".to_string())
    }

    pub fn set_pending_plan(&self, plan: String) {
        self.session_pending_plans
            .write()
            .insert(Self::pending_plan_key(), plan);
    }

    pub fn take_pending_plan(&self) -> Option<String> {
        self.session_pending_plans
            .write()
            .remove(&Self::pending_plan_key())
    }

    fn deferred_builtin_key() -> String {
        crate::session::current_session_context()
            .map(|c| c.session_id)
            .unwrap_or_else(|| "default".to_string())
    }

    pub fn set_deferred_builtin_names(&self, names: std::collections::HashSet<String>) {
        self.deferred_builtin_names
            .write()
            .insert(Self::deferred_builtin_key(), names);
    }

    pub fn deferred_builtin_names_snapshot(&self) -> std::collections::HashSet<String> {
        self.deferred_builtin_names
            .read()
            .get(&Self::deferred_builtin_key())
            .cloned()
            .unwrap_or_default()
    }

    pub fn deferred_builtin_total(&self) -> usize {
        self.deferred_builtin_names
            .read()
            .values()
            .map(|s| s.len())
            .sum()
    }
}

static GLOBAL_SERVICES: OnceLock<ServiceContainer> = OnceLock::new();
static FALLBACK_INITIALIZED: std::sync::atomic::AtomicBool =
    std::sync::atomic::AtomicBool::new(false);

pub fn init_services(cfg: ServiceContainerConfig) -> &'static ServiceContainer {
    if GLOBAL_SERVICES.get().is_some() {
        if FALLBACK_INITIALIZED.load(Ordering::Relaxed) {
            tracing::error!(
                data_dir = %cfg.data_dir.display(),
                shared_config_provided = cfg.shared_config.is_some(),
                "init_services called after require_services already initialized the global \
                 ServiceContainer with fallback defaults; the real configuration passed here is \
                 DISCARDED (data_dir and shared_config remain at fallback values). Fix the \
                 startup order so init_services runs before any require_services caller."
            );
        } else {
            tracing::warn!(
                "init_services called after the global ServiceContainer was already initialized; \
                 the new configuration is ignored. Initialize services once at startup before any \
                 component reads them."
            );
        }
        return GLOBAL_SERVICES.get().expect("just checked is_some");
    }
    let services = GLOBAL_SERVICES.get_or_init(|| ServiceContainer::new(cfg));
    services.analytics.start_persistence_loop();
    services
}

pub fn get_services() -> Option<&'static ServiceContainer> {
    GLOBAL_SERVICES.get()
}

pub fn require_services() -> &'static ServiceContainer {
    if let Some(services) = GLOBAL_SERVICES.get() {
        return services;
    }
    tracing::error!(
        "require_services called before init_services; initializing a fallback \
         ServiceContainer with default configuration (resolved sen dir, empty shared config). \
         Any configuration later passed to init_services will be discarded. Call \
         init_services() during startup before this code path runs."
    );
    let mut initialized_here = false;
    let services = GLOBAL_SERVICES.get_or_init(|| {
        initialized_here = true;
        FALLBACK_INITIALIZED.store(true, Ordering::Relaxed);
        ServiceContainer::new(ServiceContainerConfig::default())
    });
    if initialized_here {
        services.analytics.start_persistence_loop();
    }
    services
}

pub fn try_get_services() -> Option<&'static ServiceContainer> {
    get_services()
}

pub fn register_all_commands() -> CommandRegistry {
    CommandRegistry::from_inventory()
}
