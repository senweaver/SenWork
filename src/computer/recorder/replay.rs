// SPDX-License-Identifier: MIT
// Copyright (c) 2025-2026 SenWeaver
// Licensed under the MIT License.

use std::collections::{BTreeMap, VecDeque};
use std::path::{Path, PathBuf};
use std::sync::Arc;
use tokio::sync::mpsc::{UnboundedReceiver, UnboundedSender};
use tokio_util::sync::CancellationToken;

use super::skillgen::{prefers_chinese, step_line};
use super::template_match;
use super::types::{RecordedStep, RecordingManifest};
use crate::computer::capture;
use crate::computer::coordinates::MonitorRect;
use crate::computer::decision::{questions, DecisionClient};
use crate::computer::executor::settle;
use crate::computer::executor::{
    CandidateMode, Executor, ExecutorOptions, InputAction, StepOutcome, StepView, StopReason,
    TargetAction, TargetRequest,
};
use crate::computer::input::core::{ClickButton, ScrollDirection};
use crate::computer::perception::element::clip;
use crate::computer::run::{ComputerEvent, RunStatus, UserMessage};
use crate::computer::task::TaskStep;
use crate::config::Config;

const MAX_STEP_DELAY_MS: u64 = 10_000;
const DEFAULT_SCROLL_AMOUNT: i32 = 3;
const DEFAULT_WAIT_MS: u64 = 800;
const REPLAY_INITIAL_SETTLE_MS: u64 = 800;
const MAX_REPEAT_COUNT: u32 = 100;
const MAX_REPEAT_INTERVAL_MS: u64 = 3_600_000;
const REFERENCE_CROP_PX: u32 = 480;
const ACTIONS_PER_STEP: u32 = 6;
const MIN_ACTION_BUDGET: u32 = 40;
const MAX_ACTION_BUDGET: u32 = 20_000;

#[derive(Debug, Clone, Copy)]
pub struct ReplayRepeat {
    pub count: u32,
    pub interval_ms: u64,
}

impl Default for ReplayRepeat {
    fn default() -> Self {
        Self {
            count: 1,
            interval_ms: 0,
        }
    }
}

impl ReplayRepeat {
    pub fn clamped(self) -> Self {
        Self {
            count: self.count.clamp(1, MAX_REPEAT_COUNT),
            interval_ms: self.interval_ms.min(MAX_REPEAT_INTERVAL_MS),
        }
    }
}

#[derive(Debug, Clone, Copy, PartialEq, Eq)]
pub enum ReplayMode {
    Exact,
    Smart,
}

pub struct ReplayRequest {
    pub manifest: RecordingManifest,
    pub recording_dir: PathBuf,
    pub mode: ReplayMode,
    pub values: BTreeMap<String, String>,
    pub repeat: ReplayRepeat,
}

struct ReplayContext<'a> {
    recording_dir: &'a Path,
    mode: ReplayMode,
    values: &'a BTreeMap<String, String>,
    monitors: &'a [MonitorRect],
    total: usize,
}

async fn load_step_template(
    recording_dir: &Path,
    step: &RecordedStep,
) -> Option<Arc<template_match::ReferenceTemplate>> {
    let dir = recording_dir.to_path_buf();
    let step = step.clone();
    tokio::task::spawn_blocking(move || template_match::load_reference_template(&dir, &step))
        .await
        .ok()
        .flatten()
        .map(Arc::new)
}

async fn load_reference_crop(recording_dir: &Path, step: &RecordedStep) -> Option<String> {
    let file = step.screenshot_file.clone()?;
    let x_norm = step.x_norm?;
    let y_norm = step.y_norm?;
    let path = recording_dir.join(file);
    tokio::task::spawn_blocking(move || {
        let img = image::open(&path).ok()?.to_rgba8();
        let (w, h) = img.dimensions();
        if w == 0 || h == 0 {
            return None;
        }
        let cx = (x_norm / 1000.0 * f64::from(w)).round() as i64;
        let cy = (y_norm / 1000.0 * f64::from(h)).round() as i64;
        let half = i64::from(REFERENCE_CROP_PX / 2);
        let x0 = (cx - half).clamp(0, i64::from(w).saturating_sub(1));
        let y0 = (cy - half).clamp(0, i64::from(h).saturating_sub(1));
        let x1 = (cx + half).clamp(x0 + 1, i64::from(w));
        let y1 = (cy + half).clamp(y0 + 1, i64::from(h));
        let crop = image::imageops::crop_imm(
            &img,
            x0 as u32,
            y0 as u32,
            (x1 - x0) as u32,
            (y1 - y0) as u32,
        )
        .to_image();
        let b64 = capture::encode_preview_jpeg_base64(&crop).ok()?;
        Some(format!("data:image/jpeg;base64,{b64}"))
    })
    .await
    .ok()
    .flatten()
}

fn current_monitor(step: &RecordedStep, monitors: &[MonitorRect]) -> Option<MonitorRect> {
    let recorded = step.monitor;
    recorded
        .and_then(|m| monitors.iter().find(|c| c.id == m.id).copied())
        .or_else(|| monitors.iter().find(|m| m.x == 0 && m.y == 0).copied())
        .or_else(|| monitors.first().copied())
        .or(recorded)
}

fn map_point(
    step: &RecordedStep,
    monitors: &[MonitorRect],
    abs: Option<(i32, i32)>,
    norm: Option<(f64, f64)>,
) -> Option<(i32, i32)> {
    if let (Some(point), Some(recorded)) = (abs, step.monitor) {
        if monitors.contains(&recorded) {
            return Some(point);
        }
    }
    match (norm, current_monitor(step, monitors)) {
        (Some((xn, yn)), Some(monitor)) => Some(monitor.denormalize(xn, yn)),
        _ => abs,
    }
}

fn source_point(step: &RecordedStep, monitors: &[MonitorRect]) -> Option<(i32, i32)> {
    map_point(
        step,
        monitors,
        step.x_abs.zip(step.y_abs),
        step.x_norm.zip(step.y_norm),
    )
}

fn destination_point(step: &RecordedStep, monitors: &[MonitorRect]) -> Option<(i32, i32)> {
    map_point(
        step,
        monitors,
        step.to_x_abs.zip(step.to_y_abs),
        step.to_x_norm.zip(step.to_y_norm),
    )
}

fn recorded_value(step: &RecordedStep, values: &BTreeMap<String, String>) -> Option<String> {
    if let Some(id) = step.parameter.as_deref() {
        if let Some(value) = values.get(id).filter(|v| !v.is_empty()) {
            return Some(value.clone());
        }
    }
    step.value.clone()
}

fn display_label(
    step: &RecordedStep,
    total: usize,
    chinese: bool,
    values: &BTreeMap<String, String>,
) -> String {
    let mut shown = step.clone();
    shown.value = recorded_value(step, values);
    shown.parameter = None;
    let line = step_line(&shown, chinese, &[]);
    if chinese {
        format!("第 {}/{total} 步 · {line}", step.index + 1)
    } else {
        format!("Step {}/{total} · {line}", step.index + 1)
    }
}

fn recorded_target_label(step: &RecordedStep) -> String {
    step.element_description
        .clone()
        .or_else(|| step.target.as_ref().map(|t| t.describe()))
        .unwrap_or_else(|| "the recorded element".to_string())
}

fn scroll_direction(value: Option<&str>) -> ScrollDirection {
    match value {
        Some("up") => ScrollDirection::Up,
        Some("left") => ScrollDirection::Left,
        Some("right") => ScrollDirection::Right,
        _ => ScrollDirection::Down,
    }
}

async fn run_inserted(executor: &mut Executor, steps: Vec<TaskStep>) -> Result<(), StopReason> {
    let mut queue: VecDeque<TaskStep> = steps.into_iter().collect();
    executor.run_steps(&mut queue).await
}

async fn replay_step(
    executor: &mut Executor,
    context: &ReplayContext<'_>,
    step: &RecordedStep,
) -> StepOutcome {
    let label = recorded_target_label(step);
    let thought = format!(
        "recorded step {}/{}: {} {}",
        step.index + 1,
        context.total,
        step.action_type.replace('_', " "),
        clip(&label, 60)
    );
    let monitor_hint = current_monitor(step, context.monitors).map(|m| m.id);
    let point = source_point(step, context.monitors);
    let exact = context.mode == ReplayMode::Exact;

    let target_request = |phrase: String,
                          point: (i32, i32),
                          template: Option<Arc<template_match::ReferenceTemplate>>,
                          crop: Option<String>|
     -> TargetRequest {
        TargetRequest {
        step: thought.clone(),
        question_id: questions::TARGET,
        action_phrase: phrase,
        target_label: label.clone(),
        query_text: step
            .target
            .as_ref()
            .map(|t| t.name.clone())
            .filter(|n| !n.trim().is_empty())
            .unwrap_or_else(|| step.element_description.clone().unwrap_or_default()),
        role: step.target.as_ref().map(|t| t.role.clone()),
        wants_editable: false,
        editable_only: false,
        prior: Some(point),
        recorded: step.target.clone(),
        template,
        reference_crop: crop,
        monitor_hint,
        mode: if exact {
            CandidateMode::RecordedPoint {
                x: point.0,
                y: point.1,
            }
        } else {
            CandidateMode::Screen
        },
        recover: !exact,
        }
    };

    match step.action_type.as_str() {
        "click" | "double_click" | "right_click" | "move_mouse" => {
            let Some(point) = point else {
                return StepOutcome::Stop(StopReason::Failed {
                    code: "replay_step_failed",
                    message: format!("recorded step {} has no position", step.index + 1),
                    detail: Some(label.clone()),
                });
            };
            let template = load_step_template(context.recording_dir, step).await;
            let crop = if executor.uses_images() {
                load_reference_crop(context.recording_dir, step).await
            } else {
                None
            };
            let (phrase, action) = match step.action_type.as_str() {
                "double_click" => (
                    "double-click the recorded element".to_string(),
                    TargetAction::Click {
                        button: ClickButton::Left,
                        count: 2,
                    },
                ),
                "right_click" => (
                    "right-click the recorded element".to_string(),
                    TargetAction::Click {
                        button: ClickButton::Right,
                        count: 1,
                    },
                ),
                "move_mouse" => (
                    "move the mouse onto the recorded element".to_string(),
                    TargetAction::Move,
                ),
                _ => (
                    "click the recorded element".to_string(),
                    TargetAction::Click {
                        button: ClickButton::Left,
                        count: 1,
                    },
                ),
            };
            executor
                .target_action(target_request(phrase, point, template, crop), action)
                .await
        }
        "drag" => {
            let (Some(from), Some(to)) = (point, destination_point(step, context.monitors)) else {
                return StepOutcome::Stop(StopReason::Failed {
                    code: "replay_step_failed",
                    message: format!("recorded drag {} has no positions", step.index + 1),
                    detail: Some(label.clone()),
                });
            };
            let template = load_step_template(context.recording_dir, step).await;
            let crop = if executor.uses_images() {
                load_reference_crop(context.recording_dir, step).await
            } else {
                None
            };
            executor
                .target_action(
                    target_request(
                        "start dragging from the recorded element".to_string(),
                        from,
                        template,
                        crop,
                    ),
                    TargetAction::DragBy {
                        dx: to.0 - from.0,
                        dy: to.1 - from.1,
                    },
                )
                .await
        }
        "type" => {
            let Some(text) = recorded_value(step, context.values) else {
                return StepOutcome::Stop(StopReason::Failed {
                    code: "replay_step_failed",
                    message: format!("recorded typing step {} has no text", step.index + 1),
                    detail: Some(label.clone()),
                });
            };
            match (exact, point, step.target.as_ref()) {
                (true, Some(point), Some(_)) => {
                    let mut request = target_request(
                        format!("type \"{}\" into the recorded field", clip(&text, 40)),
                        point,
                        None,
                        None,
                    );
                    request.wants_editable = true;
                    executor
                        .target_action(request, TargetAction::TypeInto { text, replace: false })
                        .await
                }
                _ => {
                    executor
                        .type_into(
                            &thought,
                            &text,
                            None,
                            point,
                            step.target.as_ref(),
                            monitor_hint,
                            false,
                        )
                        .await
                }
            }
        }
        "key_press" => {
            let Some(combo) = step.value.clone().filter(|c| !c.trim().is_empty()) else {
                return StepOutcome::Stop(StopReason::Failed {
                    code: "replay_step_failed",
                    message: format!("recorded key step {} has no keys", step.index + 1),
                    detail: Some(label.clone()),
                });
            };
            executor
                .gated(
                    &thought,
                    &format!("press {combo}"),
                    InputAction::Key { combo },
                    StepView::plain(thought.clone()),
                    monitor_hint,
                )
                .await
        }
        "scroll" => {
            let direction = scroll_direction(step.value.as_deref());
            let amount = step.amount.unwrap_or(DEFAULT_SCROLL_AMOUNT).max(1);
            let (x, y) = match point {
                Some(point) => point,
                None => match current_monitor(step, context.monitors) {
                    Some(monitor) => monitor.denormalize(500.0, 500.0),
                    None => (0, 0),
                },
            };
            executor
                .gated(
                    &thought,
                    &format!("scroll {} at the recorded position", step.value.as_deref().unwrap_or("down")),
                    InputAction::Scroll {
                        x,
                        y,
                        direction,
                        amount,
                    },
                    StepView::plain(thought.clone()),
                    monitor_hint,
                )
                .await
        }
        "wait" => {
            let ms = step
                .amount
                .map(|n| (n.max(0) as u64).min(MAX_STEP_DELAY_MS))
                .unwrap_or(DEFAULT_WAIT_MS);
            match executor.pause(ms).await {
                Ok(()) => StepOutcome::Done,
                Err(reason) => StepOutcome::Stop(reason),
            }
        }
        other => StepOutcome::Stop(StopReason::Failed {
            code: "replay_step_failed",
            message: format!("recorded step {} uses an unsupported action: {other}", step.index + 1),
            detail: Some(other.to_string()),
        }),
    }
}

pub async fn replay_recording(
    request: ReplayRequest,
    config: Config,
    cancel: CancellationToken,
    event_tx: UnboundedSender<ComputerEvent>,
    user_rx: Option<UnboundedReceiver<UserMessage>>,
) {
    let emit = |event: ComputerEvent| {
        let _ = event_tx.send(event);
    };

    if request.manifest.steps.is_empty() {
        emit(ComputerEvent::status_code(
            RunStatus::Error,
            "recording_empty",
            "recording contains no steps",
        ));
        return;
    }

    let _input_lease = match crate::computer::input::lock::try_acquire(
        crate::computer::input::lock::InputActivity::Replay,
    ) {
        Ok(lease) => lease,
        Err(message) => {
            emit(ComputerEvent::error_code("busy", message));
            emit(ComputerEvent::status(RunStatus::Error, None));
            return;
        }
    };

    let client = DecisionClient::from_config(&config);
    if let Err(err) = client.ensure_available().await {
        emit(ComputerEvent::error_code(err.code(), err.to_string()));
        emit(ComputerEvent::status_code(RunStatus::Error, err.code(), err.to_string()));
        return;
    }

    let repeat = request.repeat.clamped();
    let total = request.manifest.steps.len();
    let budget = (total as u32)
        .saturating_mul(ACTIONS_PER_STEP)
        .saturating_mul(repeat.count)
        .clamp(MIN_ACTION_BUDGET, MAX_ACTION_BUDGET);
    let task = if request.manifest.task.trim().is_empty() {
        format!("replay the recording \"{}\"", request.manifest.rec_id)
    } else {
        request.manifest.task.clone()
    };
    let mut executor = Executor::new(
        client,
        event_tx.clone(),
        cancel.clone(),
        user_rx,
        ExecutorOptions {
            task,
            step_delay_ms: 0,
            max_actions: budget,
            reference_images: Vec::new(),
        },
    );
    let monitors = capture::list_monitors().await;
    let context = ReplayContext {
        recording_dir: &request.recording_dir,
        mode: request.mode,
        values: &request.values,
        monitors: &monitors,
        total,
    };
    let (start_code, done_code) = match request.mode {
        ReplayMode::Exact => ("replaying_steps", "replay_completed"),
        ReplayMode::Smart => ("smart_replaying_steps", "smart_replay_completed"),
    };
    let chinese = prefers_chinese(&request.manifest);

    for iteration in 0..repeat.count {
        if repeat.count > 1 {
            emit(ComputerEvent::status_code(
                RunStatus::Running,
                "replay_iteration",
                format!("replay run {}/{}", iteration + 1, repeat.count),
            ));
        }
        emit(ComputerEvent::status_code(
            RunStatus::Running,
            start_code,
            format!("replaying {total} recorded steps"),
        ));
        settle::sleep_or_cancel(&cancel, REPLAY_INITIAL_SETTLE_MS).await;
        let mut index = 0usize;
        while index < total {
            if executor.is_cancelled() {
                executor.report_stop(&StopReason::Cancelled);
                return;
            }
            let injected = executor.take_user_steps();
            if !injected.is_empty() {
                if let Err(reason) = run_inserted(&mut executor, injected).await {
                    executor.report_stop(&reason);
                    return;
                }
                continue;
            }
            let step = &request.manifest.steps[index];
            let monitor_hint = current_monitor(step, &monitors).map(|m| m.id);
            settle::wait_for_settle(
                &cancel,
                monitor_hint,
                settle::settle_cap(step.delay_ms.min(MAX_STEP_DELAY_MS)),
            )
            .await;
            executor.set_display_label(Some(display_label(step, total, chinese, &request.values)));
            let outcome = replay_step(&mut executor, &context, step).await;
            executor.set_display_label(None);
            match outcome {
                StepOutcome::Done | StepOutcome::Skipped => index += 1,
                StepOutcome::Retry => {}
                StepOutcome::Insert(steps) => {
                    if let Err(reason) = run_inserted(&mut executor, steps).await {
                        executor.report_stop(&reason);
                        return;
                    }
                }
                StepOutcome::Stop(reason) => {
                    executor.report_stop(&reason);
                    return;
                }
            }
        }
        if iteration + 1 < repeat.count && repeat.interval_ms > 0 {
            settle::sleep_or_cancel(&cancel, repeat.interval_ms).await;
            if cancel.is_cancelled() {
                executor.report_stop(&StopReason::Cancelled);
                return;
            }
        }
    }

    executor
        .finish(done_code, "replay completed".to_string())
        .await;
}
