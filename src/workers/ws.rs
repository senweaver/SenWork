// SPDX-License-Identifier: MIT
// Copyright (c) 2025-2026 SenWeaver
// Licensed under the MIT License.

use std::collections::{HashMap, HashSet};
use std::path::PathBuf;

use axum::{
    extract::{
        Path, RawQuery, WebSocketUpgrade,
        ws::{CloseFrame, Message, Utf8Bytes, WebSocket},
    },
    response::IntoResponse,
};
use futures_util::{SinkExt, StreamExt, stream::SplitSink};
use serde_json::{Value, json};

use crate::agent::TurnEvent;
use crate::gateway::ws::desktop::LiveOutputStream;
use crate::session::event::{SessionEvent, SessionEventKind};
use crate::workers::events::WorkerStatus;
use crate::workers::persistence::{WorkerEventRecord, read_meta, replay_worker_events};
use crate::workers::supervisor::global_supervisor;

pub const STREAM_COMPLETE_CLOSE_CODE: u16 = 4000;

type WorkerSink = SplitSink<WebSocket, Message>;

pub async fn handle_ws_worker(
    Path(worker_id): Path<String>,
    RawQuery(raw_query): RawQuery,
    headers: axum::http::HeaderMap,
    ws: WebSocketUpgrade,
) -> impl IntoResponse {
    if let Some(reject) = crate::gateway::cors::reject_ws_disallowed_origin(&headers, "/ws/worker")
    {
        return reject;
    }
    let resume_after =
        crate::gateway::ws::desktop::parse_resume_feed_seq(raw_query.as_deref()).unwrap_or(0);
    ws.on_upgrade(move |socket| run_worker_socket(socket, worker_id, resume_after))
        .into_response()
}

fn stamp_event_frames(mut frames: Vec<Value>, seq: u64) -> Vec<Value> {
    if seq > 0 {
        if let Some(Value::Object(last)) = frames.last_mut() {
            last.insert("feedSeq".to_string(), json!(seq));
        }
    }
    frames
}

async fn send_frames(sink: &mut WorkerSink, frames: impl IntoIterator<Item = Value>) -> bool {
    for frame in frames {
        if sink
            .send(Message::Text(frame.to_string().into()))
            .await
            .is_err()
        {
            return false;
        }
    }
    true
}

async fn close_completed_stream(sink: &mut WorkerSink) {
    let _ = sink
        .send(Message::Close(Some(CloseFrame {
            code: STREAM_COMPLETE_CLOSE_CODE,
            reason: Utf8Bytes::from_static("worker stream complete"),
        })))
        .await;
    let _ = sink.close().await;
}

async fn run_worker_socket(socket: WebSocket, worker_id: String, resume_after: u64) {
    let (mut sink, mut stream) = socket.split();

    if !send_frames(
        &mut sink,
        [json!({
            "type": "connected",
            "sessionId": worker_id,
        })],
    )
    .await
    {
        return;
    }

    let supervisor = global_supervisor();
    let workspace_root = supervisor
        .as_ref()
        .and_then(|s| s.get(&worker_id))
        .map(|h| h.workspace_root.clone())
        .or_else(|| {
            crate::workers::persistence::find_worker_root(
                &crate::workers::supervisor::candidate_worker_roots(),
                &worker_id,
            )
        })
        .or_else(|| {
            supervisor
                .as_ref()
                .map(|s| s.workspace_root().to_path_buf())
        })
        .or_else(|| crate::bootstrap::try_get_state().map(|st| st.read(|s| s.cwd.clone())))
        .unwrap_or_else(|| PathBuf::from("."));

    let mut wire = WorkerWire::new(worker_id.clone(), workspace_root.clone());

    let handle = match supervisor.as_ref().and_then(|s| s.get(&worker_id)) {
        Some(h) => h,
        None => {
            let mut terminal_sent = false;
            for record in load_worker_events(&workspace_root, &worker_id).await {
                terminal_sent |= session_event_is_terminal(&record.event);
                let frames = wire.record_frames(&record);
                if record.seq <= resume_after {
                    continue;
                }
                if !send_frames(&mut sink, stamp_event_frames(frames, record.seq)).await {
                    return;
                }
            }
            if !terminal_sent {
                let failure = recorded_failure(&workspace_root, &worker_id).await;
                let mut closing = vec![json!({
                    "type": "system_notification",
                    "subtype": "worker_replay_only",
                    "data": {
                        "workerId": worker_id,
                        "message": "Worker is no longer active; only historical events were sent."
                    }
                })];
                closing.extend(wire.outcome_frames(failure.as_deref()));
                let _ = send_frames(&mut sink, closing).await;
            }
            close_completed_stream(&mut sink).await;
            return;
        }
    };

    let mut rx = handle.subscribe();
    let handle_for_cancel = handle.clone();

    let mut highwater = 0_u64;
    let mut terminal_replayed = false;
    for record in load_worker_events(&workspace_root, &worker_id).await {
        highwater = highwater.max(record.seq);
        terminal_replayed |= session_event_is_terminal(&record.event);
        let frames = wire.record_frames(&record);
        if record.seq <= resume_after {
            continue;
        }
        if !send_frames(&mut sink, stamp_event_frames(frames, record.seq)).await {
            return;
        }
    }
    if terminal_replayed {
        close_completed_stream(&mut sink).await;
        return;
    }
    highwater = highwater.max(resume_after);

    if !send_frames(&mut sink, [wire.activity_status_frame()]).await {
        return;
    }

    let mut approval_rx = crate::gateway::ws::gateway_approval_bus().subscribe();
    let mut approval_bus_open = true;
    let mut surfaced_approvals: HashSet<String> = HashSet::new();
    if !send_frames(
        &mut sink,
        pending_approval_frames(&worker_id, &mut surfaced_approvals),
    )
    .await
    {
        return;
    }

    let mut live_outputs: HashMap<String, LiveOutputStream> = HashMap::new();
    let mut completed = false;
    loop {
        let flush_deadline = live_outputs
            .values()
            .filter_map(LiveOutputStream::next_deadline)
            .min();
        tokio::select! {
            () = async {
                match flush_deadline {
                    Some(deadline) => {
                        tokio::time::sleep_until(tokio::time::Instant::from_std(deadline)).await;
                    }
                    None => std::future::pending::<()>().await,
                }
            } => {
                let now = std::time::Instant::now();
                let mut frames = Vec::new();
                for (tool_use_id, live) in live_outputs.iter_mut() {
                    if live.flush_due(now) {
                        frames.extend(live.take_frames(tool_use_id, &worker_id, now, false));
                    }
                }
                if !send_frames(&mut sink, frames).await {
                    return;
                }
            }
            bus_event = approval_rx.recv(), if approval_bus_open => {
                let frames = match bus_event {
                    Ok(event) => approval_event_frames(
                        &worker_id,
                        &workspace_root,
                        &event,
                        &mut surfaced_approvals,
                    ),
                    Err(tokio::sync::broadcast::error::RecvError::Lagged(_)) => {
                        pending_approval_frames(&worker_id, &mut surfaced_approvals)
                    }
                    Err(tokio::sync::broadcast::error::RecvError::Closed) => {
                        approval_bus_open = false;
                        Vec::new()
                    }
                };
                if !send_frames(&mut sink, frames).await {
                    return;
                }
            }
            recv = rx.recv() => {
                match recv {
                    Ok(live) => {
                        let persisted = live.seq > 0;
                        if persisted {
                            if live.seq <= highwater {
                                continue;
                            }
                            highwater = live.seq;
                        }
                        match &live.event {
                            TurnEvent::ToolOutputDelta {
                                tool_call_id,
                                stream,
                                text,
                            } => {
                                if wire.is_open_tool_call(tool_call_id) {
                                    let now = std::time::Instant::now();
                                    let output = live_outputs
                                        .entry(tool_call_id.clone())
                                        .or_insert_with(|| LiveOutputStream::new(now));
                                    output.push(*stream, text);
                                    if output.flush_due(now) {
                                        let frames =
                                            output.take_frames(tool_call_id, &worker_id, now, false);
                                        if !send_frames(&mut sink, frames).await {
                                            return;
                                        }
                                    }
                                }
                                continue;
                            }
                            TurnEvent::PermissionRequest { request_id, .. } => {
                                surfaced_approvals.insert(request_id.clone());
                            }
                            TurnEvent::PermissionResolved { request_id, .. } => {
                                if !surfaced_approvals.remove(request_id) {
                                    continue;
                                }
                            }
                            _ => {}
                        }
                        let terminal = turn_event_is_terminal(&live.event);
                        let frames = wire.live_frames(&live.event);
                        if matches!(live.event, TurnEvent::ToolResult { .. }) {
                            let finished_id = frames
                                .first()
                                .and_then(|frame| frame.get("toolUseId"))
                                .and_then(|id| id.as_str());
                            if let Some(mut output) =
                                finished_id.and_then(|id| live_outputs.remove(id))
                            {
                                let tail = output.take_frames(
                                    finished_id.unwrap_or_default(),
                                    &worker_id,
                                    std::time::Instant::now(),
                                    true,
                                );
                                if !send_frames(&mut sink, tail).await {
                                    return;
                                }
                            }
                        }
                        let frames = if persisted {
                            stamp_event_frames(frames, live.seq)
                        } else {
                            frames
                        };
                        if !send_frames(&mut sink, frames).await {
                            return;
                        }
                        if terminal {
                            completed = true;
                            break;
                        }
                    }
                    Err(tokio::sync::broadcast::error::RecvError::Lagged(_)) => {
                        let mut terminal = false;
                        for record in load_worker_events(&workspace_root, &worker_id).await {
                            if record.seq <= highwater {
                                continue;
                            }
                            highwater = record.seq;
                            terminal |= session_event_is_terminal(&record.event);
                            if let SessionEventKind::ToolResult { tool_call_id, .. } =
                                &record.event.kind
                            {
                                live_outputs.remove(tool_call_id);
                            }
                            let frames = wire.record_frames(&record);
                            if !send_frames(&mut sink, stamp_event_frames(frames, record.seq)).await
                            {
                                return;
                            }
                        }
                        if terminal {
                            completed = true;
                            break;
                        }
                    }
                    Err(_) => break,
                }
            }
            incoming = stream.next() => {
                let Some(frame) = incoming else { break; };
                let Ok(Message::Text(text)) = frame else { continue; };
                let Ok(parsed) = serde_json::from_str::<Value>(text.as_str()) else { continue; };
                let msg_type = parsed
                    .get("type")
                    .and_then(|v| v.as_str())
                    .unwrap_or("");
                match msg_type {
                    "ping" => {
                        let _ = sink
                            .send(Message::Text(r#"{"type":"pong"}"#.to_string().into()))
                            .await;
                    }
                    "stop_generation" | "stop" | "cancel" => {
                        handle_for_cancel.cancel();
                        let _ = sink
                            .send(Message::Text(
                                json!({
                                    "type": "system_notification",
                                    "subtype": "worker_cancel_requested",
                                    "data": { "workerId": worker_id }
                                })
                                .to_string()
                                .into(),
                            ))
                            .await;
                    }
                    "permission_response" => {
                        if let Some(ack) = apply_worker_permission_response(&worker_id, &parsed) {
                            let _ = sink.send(Message::Text(ack.to_string().into())).await;
                        }
                    }
                    _ => {}
                }
            }
        }
    }

    if completed {
        close_completed_stream(&mut sink).await;
    } else {
        let _ = sink.close().await;
    }
}

async fn load_worker_events(
    workspace_root: &std::path::Path,
    worker_id: &str,
) -> Vec<WorkerEventRecord> {
    let root = workspace_root.to_path_buf();
    let id = worker_id.to_string();
    tokio::task::spawn_blocking(move || replay_worker_events(&root, &id).unwrap_or_default())
        .await
        .unwrap_or_default()
}

async fn recorded_failure(workspace_root: &std::path::Path, worker_id: &str) -> Option<String> {
    let root = workspace_root.to_path_buf();
    let id = worker_id.to_string();
    let meta = tokio::task::spawn_blocking(move || read_meta(&root, &id).ok().flatten())
        .await
        .ok()
        .flatten()?;
    if meta.status != WorkerStatus::Failed {
        return None;
    }
    meta.error.filter(|reason| !reason.trim().is_empty())
}

fn pending_approval_frames(worker_id: &str, surfaced: &mut HashSet<String>) -> Vec<Value> {
    crate::approval::pending_replays_for_session(worker_id)
        .into_iter()
        .filter(|frame| {
            frame
                .get("requestId")
                .and_then(|v| v.as_str())
                .is_some_and(|id| surfaced.insert(id.to_string()))
        })
        .collect()
}

fn approval_event_frames(
    worker_id: &str,
    workspace_root: &std::path::Path,
    event: &SessionEvent,
    surfaced: &mut HashSet<String>,
) -> Vec<Value> {
    match &event.kind {
        SessionEventKind::ApprovalRequested {
            id,
            tool_name,
            arguments,
            ..
        } => {
            let owned = crate::approval::pending_gateway_approval_session(id)
                .is_some_and(|owner| owner.as_deref() == Some(worker_id));
            if !owned || !surfaced.insert(id.clone()) {
                return Vec::new();
            }
            let mut frame = crate::approval::permission_request_frame_in(
                id,
                tool_name,
                arguments,
                Some(worker_id),
                Some(workspace_root),
            );
            if let Some(reason) = arguments.get("reason").and_then(|v| v.as_str()) {
                frame["description"] = Value::String(reason.to_string());
            }
            vec![frame]
        }
        SessionEventKind::ApprovalResponded { id, decision, .. } => {
            if !surfaced.remove(id) {
                return Vec::new();
            }
            vec![json!({
                "type": "permission_resolved",
                "requestId": id,
                "reason": crate::approval::approval_resolution_reason(decision),
                "sessionId": worker_id,
            })]
        }
        _ => Vec::new(),
    }
}

fn apply_worker_permission_response(worker_id: &str, parsed: &Value) -> Option<Value> {
    let request_id = parsed.get("requestId").and_then(|v| v.as_str())?;
    let response = crate::approval::PermissionResponse {
        request_id,
        session_id: worker_id,
        allowed: parsed
            .get("allowed")
            .and_then(|v| v.as_bool())
            .unwrap_or(false),
        rule: parsed.get("rule").and_then(|v| v.as_str()),
        pattern: parsed.get("pattern").and_then(|v| v.as_str()),
        feedback: parsed.get("feedback").and_then(|v| v.as_str()),
    };
    let outcome = crate::approval::apply_permission_response(&response)?;
    let updated_input = parsed
        .get("updatedInput")
        .or_else(|| parsed.get("updated_input"))
        .filter(|v| !v.is_null())
        .cloned();
    let _ = crate::gateway::ws::approval_sender_for_desktop().send(SessionEvent::new(
        SessionEventKind::ApprovalResponded {
            id: request_id.to_string(),
            decision: outcome.decision.to_string(),
            responder: Some("desktop".to_string()),
            updated_input,
        },
    ));
    if outcome.rules.is_empty() && outcome.rule_error.is_none() {
        return None;
    }
    Some(json!({
        "type": "approval_rules_updated",
        "sessionId": worker_id,
        "requestId": request_id,
        "decision": outcome.decision,
        "rules": outcome.rules,
        "error": outcome.rule_error,
    }))
}

struct WorkerWire {
    session_id: String,
    workspace_root: PathBuf,
    open_tool_calls: Vec<String>,
    tool_use_id_for_name: HashMap<String, String>,
    text_block_open: bool,
    thinking_forwarded: bool,
    error_reported: bool,
}

impl WorkerWire {
    fn new(session_id: String, workspace_root: PathBuf) -> Self {
        Self {
            session_id,
            workspace_root,
            open_tool_calls: Vec::new(),
            tool_use_id_for_name: HashMap::new(),
            text_block_open: false,
            thinking_forwarded: false,
            error_reported: false,
        }
    }

    fn is_open_tool_call(&self, tool_use_id: &str) -> bool {
        self.open_tool_calls.iter().any(|id| id == tool_use_id)
    }

    fn activity_status_frame(&self) -> Value {
        let state = if self.open_tool_calls.is_empty() {
            "thinking"
        } else {
            "tool_executing"
        };
        json!({
            "type": "status",
            "state": state,
        })
    }

    fn text_frames(&mut self, text: &str) -> Vec<Value> {
        if text.is_empty() {
            return Vec::new();
        }
        let mut frames = Vec::with_capacity(2);
        if !self.text_block_open {
            self.text_block_open = true;
            frames.push(json!({
                "type": "content_start",
                "blockType": "text",
            }));
        }
        frames.push(json!({
            "type": "content_delta",
            "text": text,
        }));
        frames
    }

    fn thinking_frames(&mut self, text: &str) -> Vec<Value> {
        if !self.thinking_forwarded && text.trim().is_empty() {
            return Vec::new();
        }
        self.thinking_forwarded = true;
        self.text_block_open = false;
        vec![json!({
            "type": "thinking",
            "text": text,
        })]
    }

    fn tool_call_frames(&mut self, name: &str, id: String, arguments: &Value) -> Vec<Value> {
        self.text_block_open = false;
        self.tool_use_id_for_name
            .insert(name.to_string(), id.clone());
        if !self.is_open_tool_call(&id) {
            self.open_tool_calls.push(id.clone());
        }
        let input = crate::services::governance::credential_vault::redact_args_optional(arguments);
        vec![
            json!({
                "type": "content_start",
                "blockType": "tool_use",
                "toolName": name,
                "toolUseId": id,
            }),
            json!({
                "type": "tool_use_complete",
                "toolName": name,
                "toolUseId": id,
                "input": input,
                "sessionId": self.session_id,
            }),
        ]
    }

    fn tool_result_frames(
        &mut self,
        id: String,
        output: &str,
        is_error: bool,
        meta: Option<Value>,
    ) -> Vec<Value> {
        self.open_tool_calls.retain(|open| *open != id);
        self.tool_use_id_for_name.retain(|_, mapped| *mapped != id);
        let mut frame = json!({
            "type": "tool_result",
            "toolUseId": id,
            "content": crate::services::governance::credential_vault::redact_for_audit_optional(output),
            "isError": is_error,
            "sessionId": self.session_id,
        });
        if let Some(meta) = meta {
            frame["meta"] = meta;
        }
        vec![frame]
    }

    fn resolve_tool_result_id(&self, name: &str, tool_call_id: &Option<String>) -> String {
        tool_call_id
            .clone()
            .filter(|id| !id.is_empty())
            .or_else(|| self.tool_use_id_for_name.get(name).cloned())
            .or_else(|| self.open_tool_calls.last().cloned())
            .unwrap_or_else(|| uuid::Uuid::new_v4().to_string())
    }

    fn settled_frames(&mut self) -> Vec<Value> {
        self.text_block_open = false;
        self.thinking_forwarded = false;
        self.error_reported = false;
        self.open_tool_calls.clear();
        self.tool_use_id_for_name.clear();
        vec![transcript_settled_frame()]
    }

    fn error_frames(&mut self, message: &str) -> Vec<Value> {
        self.settled_frames();
        self.error_reported = true;
        vec![error_frame(message)]
    }

    fn outcome_frames(&mut self, failure: Option<&str>) -> Vec<Value> {
        let already_reported = self.error_reported;
        let settled = self.settled_frames();
        match failure {
            Some(message) if !already_reported && !message.trim().is_empty() => {
                vec![error_frame(message)]
            }
            _ => settled,
        }
    }

    fn run_started_frames(
        &mut self,
        parent_tool_use_id: &str,
        worker_id: &str,
        title: &str,
        model: &str,
    ) -> Vec<Value> {
        let interrupted_run_left_open_state =
            self.text_block_open || self.thinking_forwarded || !self.open_tool_calls.is_empty();
        let mut frames = if interrupted_run_left_open_state {
            self.settled_frames()
        } else {
            Vec::new()
        };
        frames.push(worker_spawned_frame(
            parent_tool_use_id,
            worker_id,
            title,
            model,
        ));
        frames
    }

    fn record_frames(&mut self, record: &WorkerEventRecord) -> Vec<Value> {
        if record.draft_checkpoint {
            return vec![json!({ "type": "content_checkpoint" })];
        }
        match &record.event.kind {
            SessionEventKind::Delta { text } => self.text_frames(text),
            SessionEventKind::Thinking { text } => self.thinking_frames(text),
            SessionEventKind::StreamReset => vec![json!({ "type": "content_reset" })],
            SessionEventKind::FileEdit {
                path,
                additions,
                deletions,
            } => vec![file_edit_frame(path, *additions, *deletions, None, None)],
            SessionEventKind::ToolCall {
                tool_name,
                tool_call_id,
                arguments,
            } => self.tool_call_frames(tool_name, tool_call_id.clone(), arguments),
            SessionEventKind::ToolResult {
                tool_call_id,
                output,
                is_error,
            } => self.tool_result_frames(tool_call_id.clone(), output, *is_error, None),
            SessionEventKind::TurnFinished { .. } => self.settled_frames(),
            SessionEventKind::Error { message } => self.error_frames(message),
            SessionEventKind::ProviderRetry {
                attempt,
                max_attempts,
                wait_ms,
                class,
                provider,
                model,
                message,
            } => {
                let elapsed_ms = chrono::Utc::now()
                    .signed_duration_since(record.event.timestamp)
                    .num_milliseconds()
                    .max(0) as u64;
                vec![provider_retry_frame(
                    *attempt,
                    *max_attempts,
                    wait_ms.saturating_sub(elapsed_ms),
                    class,
                    provider,
                    model,
                    message,
                )]
            }
            SessionEventKind::ContextCompressed {
                tokens_before,
                tokens_after,
            } => vec![context_compressed_frame(
                &self.session_id,
                *tokens_before,
                *tokens_after,
            )],
            SessionEventKind::WorkerSpawned {
                parent_tool_use_id,
                worker_id,
                title,
                model,
            } => self.run_started_frames(parent_tool_use_id, worker_id, title, model),
            SessionEventKind::WorkerStatus {
                worker_id,
                status,
                detail,
            } => vec![json!({
                "type": "worker_status",
                "workerId": worker_id,
                "status": status,
                "detail": detail,
            })],
            SessionEventKind::WorkerProgress {
                worker_id,
                action,
                detail,
            } => vec![json!({
                "type": "worker_progress",
                "workerId": worker_id,
                "action": action,
                "detail": detail,
            })],
            SessionEventKind::WorkerCompleted {
                worker_id,
                success,
                summary,
            } => {
                let mut frames = vec![json!({
                    "type": "worker_completed",
                    "workerId": worker_id,
                    "success": success,
                    "summary": summary,
                })];
                frames.extend(self.outcome_frames((!*success).then_some(summary.as_str())));
                frames
            }
            SessionEventKind::WorkerStopped { worker_id, reason } => {
                let mut frames = vec![json!({
                    "type": "worker_stopped",
                    "workerId": worker_id,
                    "reason": reason,
                })];
                frames.extend(self.settled_frames());
                frames
            }
            SessionEventKind::TurnStarted { .. }
            | SessionEventKind::FirstToken { .. }
            | SessionEventKind::ModeChanged { .. }
            | SessionEventKind::WritePlanCreated { .. }
            | SessionEventKind::WriteStepStarted { .. }
            | SessionEventKind::WriteStepFinished { .. }
            | SessionEventKind::WriteVerify { .. }
            | SessionEventKind::DiffSessionApplied { .. }
            | SessionEventKind::DiffSessionRolledBack { .. }
            | SessionEventKind::ApprovalRequested { .. }
            | SessionEventKind::ApprovalResponded { .. }
            | SessionEventKind::CheckpointCreated { .. }
            | SessionEventKind::OpenFileMarked { .. }
            | SessionEventKind::ParentResumed { .. } => Vec::new(),
        }
    }

    fn live_frames(&mut self, event: &TurnEvent) -> Vec<Value> {
        match event {
            TurnEvent::Chunk { delta } => self.text_frames(delta),
            TurnEvent::StreamReset => vec![json!({ "type": "content_reset" })],
            TurnEvent::DraftCheckpoint => vec![json!({ "type": "content_checkpoint" })],
            TurnEvent::Thinking { delta } => self.thinking_frames(delta),
            TurnEvent::ToolCall {
                name,
                args,
                tool_call_id,
            } => {
                let id = tool_call_id
                    .clone()
                    .filter(|id| !id.is_empty())
                    .unwrap_or_else(|| uuid::Uuid::new_v4().to_string());
                self.tool_call_frames(name, id, args)
            }
            TurnEvent::ToolResult {
                name,
                output,
                success,
                tool_call_id,
                meta,
            } => {
                let id = self.resolve_tool_result_id(name, tool_call_id);
                let is_error = crate::agent::tool_handler::event_status::tool_result_is_error(
                    *success, output,
                );
                self.tool_result_frames(id, output, is_error, meta.as_ref().map(|m| m.to_json()))
            }
            TurnEvent::ToolOutputDelta { .. } | TurnEvent::ToolArgsDelta { .. } => Vec::new(),
            TurnEvent::ToolBlocked {
                name,
                tool_call_id,
                args,
                mode,
                reason_kind,
                detail,
            } => vec![json!({
                "type": "tool_blocked",
                "toolName": name,
                "toolUseId": tool_call_id,
                "input": crate::services::governance::credential_vault::redact_args_optional(args),
                "mode": mode,
                "reason": reason_kind.as_str(),
                "detail": detail,
                "sessionId": self.session_id,
            })],
            TurnEvent::PermissionResolved { request_id, reason } => vec![json!({
                "type": "permission_resolved",
                "requestId": request_id,
                "reason": reason.as_str(),
                "sessionId": self.session_id,
            })],
            TurnEvent::StatusUpdate { action, detail } => {
                let state = match action.as_str() {
                    "thinking"
                    | "compressing"
                    | "preparing"
                    | "waiting_model"
                    | "model_override" => "thinking",
                    _ => "tool_executing",
                };
                let mut frames = vec![json!({
                    "type": "status",
                    "state": state,
                    "verb": action,
                    "detail": detail,
                    "tokens": null,
                })];
                if !detail.is_empty() {
                    frames.push(json!({
                        "type": "system_notification",
                        "subtype": "status_detail",
                        "message": detail,
                    }));
                }
                frames
            }
            TurnEvent::Error { message } => self.error_frames(message),
            TurnEvent::FileEdit {
                path,
                additions,
                deletions,
                diff,
                edit_batch_id,
            } => vec![file_edit_frame(
                path,
                *additions,
                *deletions,
                diff.as_deref(),
                edit_batch_id.as_deref(),
            )],
            TurnEvent::SubagentChunk {
                task_id,
                agent_id,
                kind,
                delta,
            } => {
                let mut data = json!({
                    "taskId": task_id,
                    "agentId": agent_id,
                    "kind": format!("{kind:?}"),
                    "delta": delta,
                });
                if let Some(parent) = self.open_tool_calls.last() {
                    data["parentToolUseId"] = Value::String(parent.clone());
                }
                vec![json!({
                    "type": "system_notification",
                    "subtype": "subagent_chunk",
                    "data": data,
                })]
            }
            TurnEvent::ProgressTick {
                iteration,
                max_iterations: _,
                tokens_used,
            } => vec![json!({
                "type": "status",
                "state": "thinking",
                "verb": format!("iter {iteration}"),
                "tokens": tokens_used,
            })],
            TurnEvent::CommandPreview {
                tool_name,
                args,
                estimated_duration_ms: _,
            } => vec![json!({
                "type": "system_notification",
                "subtype": "command_preview",
                "data": {
                    "toolName": tool_name,
                    "input": args,
                }
            })],
            TurnEvent::Cancelling { reason } => vec![
                json!({
                    "type": "status",
                    "state": "idle",
                    "verb": "cancelling",
                }),
                json!({
                    "type": "system_notification",
                    "subtype": "cancelling",
                    "message": reason,
                }),
            ],
            TurnEvent::PermissionRequest {
                request_id,
                tool_name,
                input,
                description,
            } => {
                let tool_use_id = self
                    .tool_use_id_for_name
                    .get(tool_name)
                    .cloned()
                    .or_else(|| self.open_tool_calls.last().cloned());
                let mut frame = crate::approval::permission_request_frame_in(
                    request_id,
                    tool_name,
                    input,
                    Some(&self.session_id),
                    Some(self.workspace_root.as_path()),
                );
                if let Some(id) = tool_use_id {
                    frame["toolUseId"] = Value::String(id);
                }
                if let Some(desc) = description {
                    frame["description"] = Value::String(desc.clone());
                }
                vec![frame]
            }
            TurnEvent::ProviderRetry {
                attempt,
                max_attempts,
                wait_ms,
                class,
                provider,
                model,
                message,
            } => vec![provider_retry_frame(
                *attempt,
                *max_attempts,
                *wait_ms,
                class,
                provider,
                model,
                message,
            )],
            TurnEvent::WorkerSpawned {
                parent_tool_use_id,
                worker_id,
                title,
                model,
            } => self.run_started_frames(parent_tool_use_id, worker_id, title, model),
            TurnEvent::WorkerStatus {
                worker_id,
                status,
                detail,
            } => vec![json!({
                "type": "worker_status",
                "workerId": worker_id,
                "status": status,
                "detail": detail,
            })],
            TurnEvent::WorkerProgress {
                worker_id,
                action,
                detail,
            } => vec![json!({
                "type": "worker_progress",
                "workerId": worker_id,
                "action": action,
                "detail": detail,
            })],
            TurnEvent::WorkerCompleted {
                worker_id,
                success,
                summary,
            } => {
                let mut frames = vec![json!({
                    "type": "worker_completed",
                    "workerId": worker_id,
                    "success": success,
                    "summary": summary,
                })];
                frames.extend(self.outcome_frames((!*success).then_some(summary.as_str())));
                frames
            }
            TurnEvent::WorkerStopped { worker_id, reason } => {
                let mut frames = vec![json!({
                    "type": "worker_stopped",
                    "workerId": worker_id,
                    "reason": reason,
                })];
                frames.extend(self.settled_frames());
                frames
            }
            TurnEvent::ParentResumed { reason } => vec![json!({
                "type": "parent_resumed",
                "reason": reason,
            })],
            TurnEvent::ContextCompressed {
                tokens_before,
                tokens_after,
            } => vec![context_compressed_frame(
                &self.session_id,
                *tokens_before,
                *tokens_after,
            )],
            TurnEvent::PlanProgressCommitted {
                plan_path,
                title,
                todos_json,
            } => vec![json!({
                "type": "plan_progress",
                "planPath": plan_path,
                "title": title,
                "todos": serde_json::from_str::<Value>(todos_json).unwrap_or(Value::Null),
                "timestampMs": chrono::Utc::now().timestamp_millis(),
            })],
            TurnEvent::PiiSanitized { .. } => Vec::new(),
        }
    }
}

fn transcript_settled_frame() -> Value {
    json!({
        "type": "message_complete",
        "usage": { "input_tokens": 0, "output_tokens": 0 },
    })
}

fn error_frame(message: &str) -> Value {
    crate::agent::error_classify::user_facing_error_json(
        message,
        crate::agent::error_classify::classify_turn_error_code(message),
    )
}

fn file_edit_frame(
    path: &str,
    additions: i32,
    deletions: i32,
    diff: Option<&str>,
    edit_batch_id: Option<&str>,
) -> Value {
    json!({
        "type": "system_notification",
        "subtype": "file_edit",
        "data": {
            "path": path,
            "additions": additions,
            "deletions": deletions,
            "diff": diff,
            "editBatchId": edit_batch_id,
        }
    })
}

fn provider_retry_frame(
    attempt: u32,
    max_attempts: u32,
    wait_ms: u64,
    class: &str,
    provider: &str,
    model: &str,
    message: &str,
) -> Value {
    json!({
        "type": "provider_retry",
        "attempt": attempt,
        "maxAttempts": max_attempts,
        "waitMs": wait_ms,
        "class": class,
        "provider": provider,
        "model": model,
        "message": message,
        "discardPendingThinking": true,
    })
}

fn context_compressed_frame(session_id: &str, tokens_before: usize, tokens_after: usize) -> Value {
    json!({
        "type": "context_compressed",
        "tokens_before": tokens_before,
        "tokens_after": tokens_after,
        "sessionId": session_id,
    })
}

fn worker_spawned_frame(
    parent_tool_use_id: &str,
    worker_id: &str,
    title: &str,
    model: &str,
) -> Value {
    json!({
        "type": "worker_spawned",
        "parentToolUseId": parent_tool_use_id,
        "workerId": worker_id,
        "title": title,
        "model": model,
    })
}

fn session_event_is_terminal(event: &SessionEvent) -> bool {
    matches!(
        &event.kind,
        SessionEventKind::WorkerCompleted { .. } | SessionEventKind::WorkerStopped { .. }
    )
}

fn turn_event_is_terminal(event: &TurnEvent) -> bool {
    matches!(
        event,
        TurnEvent::WorkerCompleted { .. } | TurnEvent::WorkerStopped { .. }
    )
}
