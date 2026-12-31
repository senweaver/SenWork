// SPDX-License-Identifier: MIT
// Copyright (c) 2025-2026 SenWeaver
// Licensed under the MIT License.

use crate::agent::agent::TurnEvent;
use crate::agent::coding_mode::CodingMode;
use crate::channels::session::backend::SessionBackend;
use crate::channels::session::sqlite::SqliteSessionBackend;
use crate::config::Config;
use crate::cron::CronJob;
use crate::providers::ChatMessage;
use anyhow::{Context, Result};
use serde_json::json;
use std::path::{Path, PathBuf};
use std::sync::Arc;
use tokio::sync::mpsc;

const GW_SESSION_PREFIX: &str = "gw_";
const CRON_SESSION_WINDOW: usize = 400;

pub struct CronAgentSession {
    pub session_id: String,
    session_key: String,
    backend: Arc<dyn SessionBackend>,
}

fn shared_session_backend(config: &Config) -> Result<Arc<dyn SessionBackend>> {
    if let Some(backend) = crate::channels::session::global_session_backend() {
        return Ok(backend);
    }
    let workspace_dir = config.workspace_dir.clone();
    let backend = SqliteSessionBackend::new(&workspace_dir)
        .context("failed to initialize cron session backend")?;
    Ok(Arc::new(backend) as Arc<dyn SessionBackend>)
}

fn resolved_workspace_dir(config: &Config, job: &CronJob) -> PathBuf {
    let Some(raw) = job
        .folder_path
        .as_deref()
        .map(str::trim)
        .filter(|value| !value.is_empty())
    else {
        return config.workspace_dir.clone();
    };
    let path = PathBuf::from(raw);
    if path.is_absolute() {
        path
    } else {
        config.workspace_dir.join(path)
    }
}

impl CronAgentSession {
    pub async fn create(config: &Config, job: &CronJob) -> Result<Self> {
        let backend = shared_session_backend(config)?;
        let session_id = uuid::Uuid::new_v4().to_string();
        let session_key = format!("{GW_SESSION_PREFIX}{session_id}");
        let title = job
            .name
            .clone()
            .filter(|value| !value.trim().is_empty())
            .unwrap_or_else(|| "Scheduled task".to_string());
        let work_dir = resolved_workspace_dir(config, job).to_string_lossy().into_owned();
        let coding_mode = job
            .coding_mode
            .clone()
            .map(|value| value.trim().to_string())
            .filter(|value| !value.is_empty());
        let backend_for_init = Arc::clone(&backend);
        let key_for_init = session_key.clone();
        tokio::task::spawn_blocking(move || -> std::io::Result<()> {
            let bootstrap = ChatMessage {
                role: "system".to_string(),
                content: String::new(),
                metadata: Default::default(),
            };
            backend_for_init.append(&key_for_init, &bootstrap)?;
            let _ = backend_for_init.set_session_name(&key_for_init, &title);
            let _ = backend_for_init.set_session_work_dir(&key_for_init, &work_dir);
            if let Some(mode) = coding_mode {
                let auto = mode.eq_ignore_ascii_case("auto");
                let record = crate::channels::session::backend::SessionCodingModeRecord {
                    mode: Some(if auto { "Auto".to_string() } else { mode }),
                    auto,
                    selections: None,
                };
                let _ = backend_for_init.set_session_coding_mode(&key_for_init, &record);
            }
            Ok(())
        })
        .await
        .context("cron session initialization task failed")??;
        Ok(Self {
            session_id,
            session_key,
            backend,
        })
    }

    pub async fn update_workspace(&self, workspace_dir: &Path) {
        let backend = Arc::clone(&self.backend);
        let key = self.session_key.clone();
        let dir = workspace_dir.to_string_lossy().into_owned();
        let _ = tokio::task::spawn_blocking(move || {
            let _ = backend.set_session_work_dir(&key, &dir);
        })
        .await;
    }

    async fn append_rows(&self, rows: Vec<ChatMessage>) {
        if rows.is_empty() {
            return;
        }
        let backend = Arc::clone(&self.backend);
        let key = self.session_key.clone();
        let result = tokio::task::spawn_blocking(move || -> std::io::Result<()> {
            for row in rows {
                backend.append(&key, &row)?;
            }
            Ok(())
        })
        .await;
        if let Ok(Err(err)) = result {
            tracing::warn!(
                target: "cron.session",
                session_id = %self.session_id,
                error = %err,
                "failed to append cron session messages"
            );
        }
    }

    pub async fn load_history(&self) -> Vec<ChatMessage> {
        let backend = Arc::clone(&self.backend);
        let key = self.session_key.clone();
        tokio::task::spawn_blocking(move || backend.load_tail(&key, CRON_SESSION_WINDOW))
            .await
            .unwrap_or_default()
    }

    pub async fn record_error(&self, message: &str) {
        let safe = crate::providers::sanitize_api_error(message);
        let block = json!({
            "type": "error",
            "message": safe,
            "code": "CRON_JOB_ERROR",
            "timestamp_ms": wallclock_ms_unix(),
        });
        if let Ok(content) = serde_json::to_string(&vec![block]) {
            self.append_rows(vec![ChatMessage::assistant(content)]).await;
        }
    }

    pub async fn run_turn(
        &self,
        config: &Config,
        job: &CronJob,
        display_prompt: &str,
        agent_prompt: &str,
        coding_mode: Option<CodingMode>,
        workspace_dir: &Path,
    ) -> Result<String> {
        let _ = crate::services::init_services(
            crate::services::container::ServiceContainerConfig::default(),
        );
        let history = self.load_history().await;
        let session_key = self.session_key.clone();
        let backend = Arc::clone(&self.backend);
        let user_message = ChatMessage::user(display_prompt);
        let user_key = session_key.clone();
        let _ = tokio::task::spawn_blocking(move || backend.append(&user_key, &user_message)).await;

        let live_config = crate::config::live::LiveConfig::new(config.clone());
        let mut agent = match crate::agent::Agent::from_config(config, None, Some(live_config)).await {
            Ok(agent) => agent,
            Err(err) => {
                let message = format!("agent init failed: {err}");
                self.record_error(&message).await;
                return Err(anyhow::anyhow!(message));
            }
        };
        agent.set_memory_session_id(Some(self.session_id.clone()));
        agent.set_allowed_tools(job.allowed_tools.clone());
        if let Some(mode) = coding_mode {
            agent.set_coding_mode(mode);
        }
        crate::security::sandbox::register_workspace_root_for_session(
            &self.session_id,
            workspace_dir,
        );

        if !history.is_empty() {
            agent.seed_history(&history);
        }

        let ctx = crate::session::SessionContext {
            session_id: self.session_id.clone(),
            workspace_key: crate::session::workspace_key_from_path(
                workspace_dir,
                &self.session_id,
            ),
            title: job
                .name
                .clone()
                .filter(|value| !value.trim().is_empty())
                .unwrap_or_else(|| "Scheduled task".to_string()),
            workspace_dir: workspace_dir.to_string_lossy().into_owned(),
            connection_id: None,
        };

        let (event_tx, mut event_rx) = mpsc::channel::<TurnEvent>(1024);
        let mut recorder = CronTurnRecorder::default();

        let turn = crate::session::scope_session_context(ctx, async {
            agent.turn_streamed(agent_prompt, event_tx).await
        });
        let mut turn = std::pin::pin!(turn);
        let result = loop {
            tokio::select! {
                outcome = &mut turn => break outcome,
                event = event_rx.recv() => {
                    if let Some(event) = event {
                        recorder.on_event(event);
                    } else {
                        break turn.await;
                    }
                }
            }
        };
        while let Ok(event) = event_rx.try_recv() {
            recorder.on_event(event);
        }

        match result {
            Ok(final_text) => {
                let rows = recorder.finish(Some(&final_text));
                self.append_rows(rows).await;
                Ok(final_text)
            }
            Err(err) => {
                let message = err.to_string();
                let code = crate::agent::error_classify::classify_turn_error_code(&message);
                let rows = recorder.finish_error(&message, code);
                self.append_rows(rows).await;
                Err(anyhow::anyhow!(message))
            }
        }
    }
}

fn wallclock_ms_unix() -> u64 {
    std::time::SystemTime::now()
        .duration_since(std::time::UNIX_EPOCH)
        .map(|d| d.as_millis() as u64)
        .unwrap_or(0)
}

#[derive(Default)]
struct CronTurnRecorder {
    text_buf: String,
    thinking_buf: String,
    assistant_segment: Vec<serde_json::Value>,
    out: Vec<ChatMessage>,
    open_tools: std::collections::HashMap<String, std::collections::VecDeque<String>>,
    saw_visible_text: bool,
}

impl CronTurnRecorder {
    fn absorb_text_into_segment(&mut self) {
        if !self.thinking_buf.trim().is_empty() {
            self.assistant_segment.push(json!({
                "type": "thinking",
                "thinking": self.thinking_buf.trim_end(),
                "completed_at_ms": wallclock_ms_unix(),
            }));
            self.thinking_buf.clear();
        }
        if !self.text_buf.trim().is_empty() {
            let text = self.text_buf.trim_end().to_string();
            self.saw_visible_text = true;
            self.assistant_segment.push(json!({ "type": "text", "text": text }));
            self.text_buf.clear();
        }
    }

    fn flush_assistant(&mut self) {
        self.absorb_text_into_segment();
        if self.assistant_segment.is_empty() {
            return;
        }
        let blocks = std::mem::take(&mut self.assistant_segment);
        if let Ok(serialized) = serde_json::to_string(&blocks) {
            self.out.push(ChatMessage::assistant(serialized));
        }
    }

    fn on_event(&mut self, event: TurnEvent) {
        match event {
            TurnEvent::Chunk { delta } => {
                self.text_buf.push_str(&delta);
            }
            TurnEvent::StreamReset => {
                self.thinking_buf.clear();
                self.text_buf.clear();
            }
            TurnEvent::DraftCheckpoint => {}
            TurnEvent::Thinking { delta } => {
                if !self.thinking_buf.is_empty() || !delta.trim().is_empty() {
                    if self.thinking_buf.is_empty() && !self.text_buf.trim().is_empty() {
                        let text = self.text_buf.trim_end().to_string();
                        self.saw_visible_text = true;
                        self.assistant_segment
                            .push(json!({ "type": "text", "text": text }));
                        self.text_buf.clear();
                    }
                    self.thinking_buf.push_str(&delta);
                }
            }
            TurnEvent::ToolCall {
                name,
                args,
                tool_call_id,
            } => {
                self.absorb_text_into_segment();
                let id = tool_call_id
                    .filter(|value| !value.is_empty())
                    .unwrap_or_else(|| format!("cron-tool-{}", uuid::Uuid::new_v4()));
                self.open_tools.entry(name.clone()).or_default().push_back(id.clone());
                self.assistant_segment.push(json!({
                    "type": "tool_use",
                    "name": name,
                    "id": id,
                    "input": crate::services::governance::credential_vault::redact_args_optional(&args),
                }));
            }
            TurnEvent::ToolResult {
                name,
                output,
                success,
                tool_call_id,
                meta,
            } => {
                let explicit_id = tool_call_id.filter(|value| !value.is_empty());
                let id = match explicit_id {
                    Some(id) => {
                        if let Some(queue) = self.open_tools.get_mut(&name) {
                            queue.retain(|item| item != &id);
                        }
                        id
                    }
                    None => self
                        .open_tools
                        .get_mut(&name)
                        .and_then(|queue| queue.pop_front())
                        .unwrap_or_else(|| format!("cron-tool-{}", uuid::Uuid::new_v4())),
                };
                self.flush_assistant();
                let safe_output =
                    crate::services::governance::credential_vault::redact_for_audit_optional(&output);
                let mut block = json!({
                    "type": "tool_result",
                    "tool_use_id": id,
                    "content": safe_output,
                    "is_error": !success,
                });
                if let Some(meta) = meta.as_ref() {
                    block["meta"] = meta.to_json();
                }
                if let Ok(serialized) = serde_json::to_string(&vec![block]) {
                    self.out.push(ChatMessage::tool(serialized));
                }
            }
            TurnEvent::ToolBlocked {
                name,
                tool_call_id,
                args,
                mode,
                detail,
                ..
            } => {
                self.absorb_text_into_segment();
                self.assistant_segment.push(json!({
                    "type": "tool_blocked",
                    "tool_name": name,
                    "tool_use_id": tool_call_id,
                    "input": crate::services::governance::credential_vault::redact_args_optional(&args),
                    "mode": mode,
                    "detail": detail,
                    "timestamp_ms": wallclock_ms_unix(),
                }));
            }
            TurnEvent::FileEdit {
                path,
                additions,
                deletions,
                diff,
                edit_batch_id,
            } => {
                self.absorb_text_into_segment();
                let mut block = json!({
                    "type": "file_edit",
                    "path": path,
                    "additions": additions,
                    "deletions": deletions,
                    "timestamp_ms": wallclock_ms_unix(),
                });
                if let Some(diff) = diff.as_deref() {
                    block["diff"] = json!(diff);
                }
                if let Some(batch) = edit_batch_id.as_deref() {
                    block["edit_batch_id"] = json!(batch);
                }
                self.assistant_segment.push(block);
            }
            TurnEvent::Error { message } => {
                self.absorb_text_into_segment();
                self.assistant_segment.push(json!({
                    "type": "error",
                    "message": message,
                    "code": "TURN_ERROR",
                    "timestamp_ms": wallclock_ms_unix(),
                }));
            }
            TurnEvent::PlanProgressCommitted {
                plan_path,
                title,
                todos_json,
            } => {
                self.absorb_text_into_segment();
                let todos = serde_json::from_str::<serde_json::Value>(&todos_json).unwrap_or(json!([]));
                self.assistant_segment.push(json!({
                    "type": "plan_progress",
                    "plan_path": plan_path,
                    "title": title,
                    "todos": todos,
                    "timestamp_ms": wallclock_ms_unix(),
                }));
            }
            TurnEvent::PermissionRequest { .. }
            | TurnEvent::Cancelling { .. }
            | TurnEvent::ContextCompressed { .. }
            | TurnEvent::PiiSanitized { .. }
            | TurnEvent::ProviderRetry { .. }
            | TurnEvent::ProgressTick { .. }
            | TurnEvent::StatusUpdate { .. }
            | TurnEvent::CommandPreview { .. }
            | TurnEvent::ToolArgsDelta { .. }
            | TurnEvent::ToolOutputDelta { .. }
            | TurnEvent::PermissionResolved { .. }
            | TurnEvent::SubagentChunk { .. }
            | TurnEvent::WorkerSpawned { .. }
            | TurnEvent::WorkerStatus { .. }
            | TurnEvent::WorkerProgress { .. }
            | TurnEvent::WorkerCompleted { .. }
            | TurnEvent::WorkerStopped { .. }
            | TurnEvent::ParentResumed { .. } => {}
        }
    }

    fn finish(mut self, final_text: Option<&str>) -> Vec<ChatMessage> {
        self.flush_assistant();
        if let Some(text) = final_text.map(str::trim).filter(|value| !value.is_empty()) {
            if !self.saw_visible_text {
                self.out.push(ChatMessage::assistant(
                    serde_json::to_string(&vec![json!({ "type": "text", "text": text })])
                        .unwrap_or_else(|_| text.to_string()),
                ));
            }
        }
        self.out
    }

    fn finish_error(mut self, message: &str, code: &str) -> Vec<ChatMessage> {
        self.flush_assistant();
        let safe = crate::providers::sanitize_api_error(message);
        let block = json!({
            "type": "error",
            "message": safe,
            "code": code,
            "timestamp_ms": wallclock_ms_unix(),
        });
        if let Ok(serialized) = serde_json::to_string(&vec![block]) {
            self.out.push(ChatMessage::assistant(serialized));
        }
        self.out
    }
}
