// SPDX-License-Identifier: MIT
// Copyright (c) 2025-2026 SenWeaver
// Licensed under the MIT License.

use std::collections::{BTreeMap, VecDeque};
use std::time::{Duration, Instant};
use tokio::sync::mpsc::{UnboundedReceiver, UnboundedSender};
use tokio_util::sync::CancellationToken;

use super::act::{perform, ApprovedAction, InputAction};
use super::resolve::{CandidateMode, Resolution, TargetAction, TargetRequest};
use super::settle;
use crate::computer::capture;
use crate::computer::decision::questions::{self, ScreenState};
use crate::computer::decision::{ChoiceAnswer, DecisionClient, DecisionOutcome, DecisionRequest, Question};
use crate::computer::input::core::ClickButton;
use crate::computer::perception::element::{clip, ElementDescriptor};
use crate::computer::perception::{self, ScreenSnapshot};
use crate::computer::run::{
    ComputerEvent, ComputerStepEvent, DecisionAlternative, RunStatus, StepDecision, UserMessage,
};
use crate::computer::task::{parse_task, StepAction, TargetSpec, TaskStep};

const ELEMENT_LIMIT: usize = 400;
const STATE_ELEMENT_LIMIT: usize = 15;
const MAX_CAPTURE_FAILURES: u32 = 3;
const MAX_ACTION_FAILURES: u32 = 3;
const MAX_INEFFECTIVE_STREAK: u32 = 3;
const MAX_GATE_WAITS: u32 = 6;
const GATE_WAIT_MS: u64 = 800;
const ACTION_SETTLE_CAP_MS: u64 = 1_500;
const MAX_REFERENCE_IMAGES: usize = 2;
const DECISION_IMAGE_DIM: u32 = 1_024;
const WAIT_FOR_POLL_MS: u64 = 800;
const START_MENU_SETTLE_MS: u64 = 700;
const SEARCH_RESULTS_SETTLE_MS: u64 = 1_200;
const RUN_DIALOG_SETTLE_MS: u64 = 600;
const RECENT_LIMIT: usize = 12;
const PRESENT_THRESHOLD: f64 = 0.5;

pub struct ExecutorOptions {
    pub task: String,
    pub step_delay_ms: u64,
    pub max_actions: u32,
    pub reference_images: Vec<String>,
}

#[derive(Debug, Clone)]
pub enum StopReason {
    Cancelled,
    UserStopped,
    StepLimit,
    Failed {
        code: &'static str,
        message: String,
        detail: Option<String>,
    },
}

pub enum StepOutcome {
    Done,
    Skipped,
    Retry,
    Insert(Vec<TaskStep>),
    Stop(StopReason),
}

pub enum UserAnswer {
    Retry,
    Skip,
    Instructions(String),
}

enum ReplyWait {
    Message(UserMessage),
    Cancelled,
    Closed,
}

pub struct StepView {
    pub thought: String,
    pub element_description: Option<String>,
    pub target_box: Option<[f64; 4]>,
    pub candidate_source: Option<&'static str>,
}

impl StepView {
    pub fn plain(thought: impl Into<String>) -> Self {
        Self {
            thought: thought.into(),
            element_description: None,
            target_box: None,
            candidate_source: None,
        }
    }
}

pub struct Executor {
    pub(super) client: DecisionClient,
    pub(super) event_tx: UnboundedSender<ComputerEvent>,
    pub(super) cancel: CancellationToken,
    pub(super) user_rx: Option<UnboundedReceiver<UserMessage>>,
    pub(super) inbox: VecDeque<UserMessage>,
    pub(super) options: ExecutorOptions,
    pub(super) ui_index: u32,
    pub(super) recent: Vec<String>,
    pub(super) pending_effect: Option<String>,
    pub(super) ineffective_streak: u32,
    pub(super) action_failures: u32,
    pub(super) actions: u32,
    pub(super) use_images: bool,
    pub(super) display_label: Option<String>,
}

async fn next_message(rx: &mut Option<UnboundedReceiver<UserMessage>>) -> UserMessage {
    match rx {
        Some(receiver) => match receiver.recv().await {
            Some(message) => message,
            None => std::future::pending().await,
        },
        None => std::future::pending().await,
    }
}

fn classify_reply(text: &str) -> Option<UserAnswer> {
    let normalized: String = text
        .trim()
        .trim_matches(|c: char| c.is_ascii_punctuation() || "。，！？、".contains(c))
        .to_lowercase();
    match normalized.as_str() {
        "" | "重试" | "再试" | "再试一次" | "retry" | "try again" | "继续" | "continue" | "go on"
        | "ok" | "好" | "好的" | "可以了" | "已处理" | "done" | "resume" => Some(UserAnswer::Retry),
        "跳过" | "skip" | "下一步" | "next" | "忽略" => Some(UserAnswer::Skip),
        "停止" | "stop" | "取消" | "cancel" | "结束" | "终止" | "abort" | "quit" => None,
        _ => Some(UserAnswer::Instructions(text.trim().to_string())),
    }
}

pub(super) fn step_decision(
    kind: &'static str,
    question: &Question,
    answer: &ChoiceAnswer,
    outcome: &DecisionOutcome,
    effect: Option<f64>,
) -> StepDecision {
    let choice = answer
        .choice
        .clone()
        .unwrap_or_else(|| questions::ABSENT.to_string());
    let label = question
        .option_description(&choice)
        .unwrap_or(choice.as_str())
        .to_string();
    let alternatives = answer
        .ranked()
        .into_iter()
        .take(3)
        .map(|(id, probability)| DecisionAlternative {
            label: question
                .option_description(&id)
                .unwrap_or(id.as_str())
                .to_string(),
            probability,
        })
        .collect();
    StepDecision {
        kind,
        choice,
        label,
        confidence: Some(answer.confidence),
        none_probability: answer.none_probability,
        latency_ms: outcome.latency_ms,
        model: outcome.model.clone(),
        alternatives,
        effect_previous: effect,
    }
}

fn presence_decision(target: &str, probability: f64, outcome: &DecisionOutcome, effect: Option<f64>) -> StepDecision {
    StepDecision {
        kind: "present",
        choice: "yes".to_string(),
        label: target.to_string(),
        confidence: Some(probability),
        none_probability: None,
        latency_ms: outcome.latency_ms,
        model: outcome.model.clone(),
        alternatives: Vec::new(),
        effect_previous: effect,
    }
}

pub(super) fn target_detail(text: &str, fallback: &str) -> String {
    let text = text.trim();
    if text.is_empty() {
        fallback.to_string()
    } else {
        format!("\"{}\"", clip(text, 60))
    }
}

fn action_summary(action: &InputAction, view: &StepView) -> String {
    let subject = view
        .element_description
        .clone()
        .or_else(|| action.value().map(|v| format!("\"{}\"", clip(&v, 40))))
        .unwrap_or_default();
    let kind = action.kind().replace('_', " ");
    if subject.is_empty() {
        kind
    } else {
        format!("{kind} {subject}")
    }
}

impl Executor {
    pub fn new(
        client: DecisionClient,
        event_tx: UnboundedSender<ComputerEvent>,
        cancel: CancellationToken,
        user_rx: Option<UnboundedReceiver<UserMessage>>,
        mut options: ExecutorOptions,
    ) -> Self {
        let use_images = client.wants_images();
        if options.reference_images.len() > MAX_REFERENCE_IMAGES {
            let start = options.reference_images.len() - MAX_REFERENCE_IMAGES;
            options.reference_images.drain(..start);
        }
        Self {
            client,
            event_tx,
            cancel,
            user_rx,
            inbox: VecDeque::new(),
            options,
            ui_index: 0,
            recent: Vec::new(),
            pending_effect: None,
            ineffective_streak: 0,
            action_failures: 0,
            actions: 0,
            use_images,
            display_label: None,
        }
    }

    pub fn emit(&self, event: ComputerEvent) {
        let _ = self.event_tx.send(event);
    }

    pub fn set_display_label(&mut self, label: Option<String>) {
        self.display_label = label;
    }

    pub(super) fn step_detail(&self, step: &str) -> String {
        self.display_label.clone().unwrap_or_else(|| step.to_string())
    }

    pub fn is_cancelled(&self) -> bool {
        self.cancel.is_cancelled()
    }

    pub fn uses_images(&self) -> bool {
        self.use_images
    }

    pub(super) fn record_recent(&mut self, text: String) {
        self.recent.push(text);
        if self.recent.len() > RECENT_LIMIT {
            let excess = self.recent.len() - RECENT_LIMIT;
            self.recent.drain(..excess);
        }
    }

    pub fn take_user_steps(&mut self) -> Vec<TaskStep> {
        if let Some(rx) = self.user_rx.as_mut() {
            while let Ok(message) = rx.try_recv() {
                self.inbox.push_back(message);
            }
        }
        let mut steps = Vec::new();
        while let Some(message) = self.inbox.pop_front() {
            self.options.reference_images.extend(message.image_data_uris);
            if self.options.reference_images.len() > MAX_REFERENCE_IMAGES {
                let start = self.options.reference_images.len() - MAX_REFERENCE_IMAGES;
                self.options.reference_images.drain(..start);
            }
            let text = message.text.trim().to_string();
            if text.is_empty() {
                continue;
            }
            self.emit(ComputerEvent::UserUpdate {
                index: self.ui_index,
                text: text.clone(),
            });
            steps.extend(parse_task(&text, &BTreeMap::new()).steps);
        }
        steps
    }

    pub async fn pause(&mut self, ms: u64) -> Result<(), StopReason> {
        if ms == 0 {
            return if self.cancel.is_cancelled() {
                Err(StopReason::Cancelled)
            } else {
                Ok(())
            };
        }
        let sleep = tokio::time::sleep(Duration::from_millis(ms));
        tokio::pin!(sleep);
        tokio::select! {
            () = self.cancel.cancelled() => Err(StopReason::Cancelled),
            () = &mut sleep => Ok(()),
            message = next_message(&mut self.user_rx) => {
                self.inbox.push_back(message);
                Ok(())
            }
        }
    }

    pub async fn ask_user(
        &mut self,
        code: &'static str,
        message: String,
        detail: Option<String>,
    ) -> Result<UserAnswer, StopReason> {
        if self.user_rx.is_none() && self.inbox.is_empty() {
            return Err(StopReason::Failed { code, message, detail });
        }
        self.emit(ComputerEvent::status_detail(
            RunStatus::CallUser,
            code,
            message.clone(),
            detail.clone(),
        ));
        let reply = match self.inbox.pop_front() {
            Some(reply) => reply,
            None => {
                let waited = match self.user_rx.as_mut() {
                    Some(rx) => tokio::select! {
                        () = self.cancel.cancelled() => ReplyWait::Cancelled,
                        reply = rx.recv() => match reply {
                            Some(reply) => ReplyWait::Message(reply),
                            None => ReplyWait::Closed,
                        },
                    },
                    None => ReplyWait::Closed,
                };
                match waited {
                    ReplyWait::Message(reply) => reply,
                    ReplyWait::Cancelled => return Err(StopReason::Cancelled),
                    ReplyWait::Closed => {
                        self.user_rx = None;
                        return Err(StopReason::Failed { code, message, detail });
                    }
                }
            }
        };
        self.options.reference_images.extend(reply.image_data_uris);
        if self.options.reference_images.len() > MAX_REFERENCE_IMAGES {
            let start = self.options.reference_images.len() - MAX_REFERENCE_IMAGES;
            self.options.reference_images.drain(..start);
        }
        let text = reply.text.trim().to_string();
        if !text.is_empty() {
            self.emit(ComputerEvent::UserUpdate {
                index: self.ui_index,
                text: text.clone(),
            });
        }
        match classify_reply(&text) {
            Some(answer) => {
                self.emit(ComputerEvent::status(RunStatus::Running, None));
                Ok(answer)
            }
            None => Err(StopReason::UserStopped),
        }
    }

    pub(super) fn answer_outcome(answer: Result<UserAnswer, StopReason>) -> Option<StepOutcome> {
        match answer {
            Ok(UserAnswer::Retry) => None,
            Ok(UserAnswer::Skip) => Some(StepOutcome::Skipped),
            Ok(UserAnswer::Instructions(text)) => {
                Some(StepOutcome::Insert(parse_task(&text, &BTreeMap::new()).steps))
            }
            Err(reason) => Some(StepOutcome::Stop(reason)),
        }
    }

    pub(super) async fn perceive(&mut self, monitor_hint: Option<u32>) -> Result<ScreenSnapshot, StopReason> {
        let mut failures = 0u32;
        loop {
            if self.cancel.is_cancelled() {
                return Err(StopReason::Cancelled);
            }
            match perception::capture_snapshot(ELEMENT_LIMIT, monitor_hint).await {
                Ok(snapshot) => return Ok(snapshot),
                Err(err) => {
                    failures += 1;
                    self.emit(ComputerEvent::error_code(
                        "capture_failed",
                        format!("screen capture failed: {err}"),
                    ));
                    if failures >= MAX_CAPTURE_FAILURES {
                        return Err(StopReason::Failed {
                            code: "capture_failed_repeated",
                            message: "aborted after repeated capture failures".to_string(),
                            detail: None,
                        });
                    }
                    self.pause(600 * u64::from(failures)).await?;
                }
            }
        }
    }

    fn state_value(&self, snapshot: &ScreenSnapshot, step: &str, include_elements: bool) -> serde_json::Value {
        let focused = snapshot.focused().map(|e| e.short_label());
        let app = snapshot.app_name();
        let mut value = ScreenState {
            task: &self.options.task,
            step,
            window: snapshot.window_title(),
            app: app.as_deref(),
            focused: focused.as_deref(),
            recent: &self.recent,
        }
        .to_value();
        if include_elements {
            let labels: Vec<String> = snapshot
                .elements
                .iter()
                .filter(|e| !e.name.is_empty())
                .take(STATE_ELEMENT_LIMIT)
                .map(|e| e.short_label())
                .collect();
            if !labels.is_empty() {
                value["visible_elements"] = serde_json::json!(labels);
            }
        }
        value
    }

    async fn decision_images(&self, snapshot: &ScreenSnapshot, extra: &[String]) -> Vec<String> {
        if !self.use_images {
            return Vec::new();
        }
        let mut images = Vec::new();
        if let Ok(uri) = capture::encode_frame_decision_jpeg(&snapshot.frame, DECISION_IMAGE_DIM).await {
            images.push(uri);
        }
        images.extend(extra.iter().take(1).cloned());
        images.extend(self.options.reference_images.iter().cloned());
        images
    }

    pub(super) fn accepted(&self, answer: &ChoiceAnswer) -> bool {
        let settings = self.client.settings();
        match answer.choice.as_deref() {
            None | Some(questions::ABSENT) => false,
            Some(_) => {
                answer.confidence >= settings.min_confidence
                    && answer
                        .none_probability
                        .is_none_or(|p| p < settings.none_threshold)
            }
        }
    }

    pub(super) async fn decide(
        &mut self,
        snapshot: &ScreenSnapshot,
        step: &str,
        mut questions_list: Vec<Question>,
        extra_images: &[String],
        include_elements: bool,
    ) -> Result<(DecisionOutcome, Option<f64>), StopReason> {
        let asked_effect = match &self.pending_effect {
            Some(previous) => {
                questions_list.push(questions::effect_question(previous));
                true
            }
            None => false,
        };
        let request = DecisionRequest {
            state: self.state_value(snapshot, step, include_elements),
            questions: questions_list,
            images: self.decision_images(snapshot, extra_images).await,
        };
        loop {
            self.emit(ComputerEvent::status(RunStatus::Thinking, None));
            let result = tokio::select! {
                () = self.cancel.cancelled() => return Err(StopReason::Cancelled),
                result = self.client.decide(&request) => result,
            };
            match result {
                Ok(outcome) => {
                    self.emit(ComputerEvent::status(RunStatus::Running, None));
                    let effect = if asked_effect {
                        self.pending_effect = None;
                        outcome.yes(questions::EFFECT)
                    } else {
                        None
                    };
                    if let Some(probability) = effect {
                        self.observe_effect(probability).await?;
                    }
                    return Ok((outcome, effect));
                }
                Err(err) => {
                    let code = err.code();
                    match self.ask_user(code, err.to_string(), None).await {
                        Ok(UserAnswer::Instructions(text)) => {
                            self.inbox.push_back(UserMessage {
                                text,
                                image_data_uris: Vec::new(),
                                spoken: false,
                            });
                        }
                        Ok(_) => {}
                        Err(reason) => return Err(reason),
                    }
                    let _ = self.client.health().await;
                    self.use_images = self.client.wants_images();
                }
            }
        }
    }

    async fn observe_effect(&mut self, probability: f64) -> Result<(), StopReason> {
        if probability >= self.client.settings().effect_threshold {
            self.ineffective_streak = 0;
            return Ok(());
        }
        self.ineffective_streak += 1;
        self.emit(ComputerEvent::status_code(
            RunStatus::Running,
            "decision_effect_low",
            format!("the previous action may not have taken effect ({probability:.2})"),
        ));
        if self.ineffective_streak < MAX_INEFFECTIVE_STREAK {
            return Ok(());
        }
        self.ineffective_streak = 0;
        match self
            .ask_user(
                "decision_effect_repeated",
                format!("{MAX_INEFFECTIVE_STREAK} actions in a row did not seem to take effect"),
                None,
            )
            .await
        {
            Ok(UserAnswer::Instructions(text)) => {
                self.inbox.push_back(UserMessage {
                    text,
                    image_data_uris: Vec::new(),
                    spoken: false,
                });
                Ok(())
            }
            Ok(_) => Ok(()),
            Err(reason) => Err(reason),
        }
    }

    pub(super) async fn execute(
        &mut self,
        approved: ApprovedAction,
        snapshot: &ScreenSnapshot,
        view: StepView,
    ) -> Result<(), StopReason> {
        if self.actions >= self.options.max_actions {
            return Err(StopReason::StepLimit);
        }
        if self.cancel.is_cancelled() {
            return Err(StopReason::Cancelled);
        }
        let index = self.ui_index;
        self.ui_index += 1;
        let monitor = snapshot.monitor();
        let (primary, secondary) = approved.action().points();
        let target = primary.map(|(x, y)| monitor.normalize(x, y));
        let destination = secondary.map(|(x, y)| monitor.normalize(x, y));
        let screenshot = capture::encode_frame_display_jpeg(&snapshot.frame)
            .await
            .unwrap_or_default();
        let decision = approved.decision().clone();
        let summary = action_summary(approved.action(), &view);
        self.emit(ComputerEvent::Step {
            step: Box::new(ComputerStepEvent {
                index,
                thought: self.display_label.clone().unwrap_or(view.thought),
                action_type: approved.action().kind().to_string(),
                element_description: view.element_description,
                value: approved.action().value(),
                screenshot_base64: screenshot,
                screenshot_mime: "image/jpeg",
                target_x_norm: target.map(|t| t.0),
                target_y_norm: target.map(|t| t.1),
                to_x_norm: destination.map(|t| t.0),
                to_y_norm: destination.map(|t| t.1),
                confidence: decision.confidence.map(|c| (c * 100.0).round()),
                decision: Some(decision),
                target_box: view.target_box,
                candidate_source: view.candidate_source,
            }),
        });
        match perform(&approved).await {
            Ok(()) => {
                self.emit(ComputerEvent::ActionResult {
                    index,
                    success: true,
                    message: None,
                });
                self.action_failures = 0;
                self.actions += 1;
                self.record_recent(summary.clone());
                self.pending_effect = Some(summary);
            }
            Err(err) => {
                self.emit(ComputerEvent::ActionResult {
                    index,
                    success: false,
                    message: Some(err.to_string()),
                });
                self.action_failures += 1;
                self.record_recent(format!("failed to {summary}: {err}"));
                if self.action_failures >= MAX_ACTION_FAILURES {
                    return Err(StopReason::Failed {
                        code: "action_failed_repeated",
                        message: format!("aborted after repeated input failures: {err}"),
                        detail: Some(err.to_string()),
                    });
                }
            }
        }
        settle::wait_for_settle(&self.cancel, Some(monitor.id), ACTION_SETTLE_CAP_MS).await;
        let delay = self.options.step_delay_ms;
        self.pause(delay).await
    }

    pub(super) async fn observe(
        &mut self,
        snapshot: &ScreenSnapshot,
        view: StepView,
        action_type: &str,
        decision: Option<StepDecision>,
    ) {
        let index = self.ui_index;
        self.ui_index += 1;
        let screenshot = capture::encode_frame_display_jpeg(&snapshot.frame)
            .await
            .unwrap_or_default();
        self.emit(ComputerEvent::Step {
            step: Box::new(ComputerStepEvent {
                index,
                thought: self.display_label.clone().unwrap_or(view.thought),
                action_type: action_type.to_string(),
                element_description: view.element_description,
                value: None,
                screenshot_base64: screenshot,
                screenshot_mime: "image/jpeg",
                target_x_norm: None,
                target_y_norm: None,
                to_x_norm: None,
                to_y_norm: None,
                confidence: decision
                    .as_ref()
                    .and_then(|d| d.confidence)
                    .map(|c| (c * 100.0).round()),
                decision,
                target_box: view.target_box,
                candidate_source: view.candidate_source,
            }),
        });
        self.emit(ComputerEvent::ActionResult {
            index,
            success: true,
            message: None,
        });
    }

    pub async fn gated(
        &mut self,
        step: &str,
        phrase: &str,
        action: InputAction,
        view: StepView,
        monitor_hint: Option<u32>,
    ) -> StepOutcome {
        let mut waits = 0u32;
        let mut hesitated = false;
        loop {
            let snapshot = match self.perceive(monitor_hint).await {
                Ok(snapshot) => snapshot,
                Err(reason) => return StepOutcome::Stop(reason),
            };
            let question = questions::gate_question(phrase, step);
            let (outcome, effect) = match self
                .decide(&snapshot, step, vec![question.clone()], &[], true)
                .await
            {
                Ok(result) => result,
                Err(reason) => return StepOutcome::Stop(reason),
            };
            let Some(answer) = outcome.choice(questions::GATE) else {
                return StepOutcome::Stop(StopReason::Failed {
                    code: "decision_malformed",
                    message: "the decision service returned no gate answer".to_string(),
                    detail: None,
                });
            };
            let choice = answer.choice.clone().unwrap_or_default();
            let decision = step_decision("gate", &question, answer, &outcome, effect);
            match choice.as_str() {
                questions::GATE_PROCEED => {
                    if answer.confidence < self.client.settings().min_confidence && !hesitated {
                        hesitated = true;
                        if let Err(reason) = self.pause(GATE_WAIT_MS).await {
                            return StepOutcome::Stop(reason);
                        }
                        continue;
                    }
                    let approved = ApprovedAction::new(action.clone(), decision);
                    let view = StepView {
                        thought: view.thought.clone(),
                        element_description: view.element_description.clone(),
                        target_box: view.target_box,
                        candidate_source: view.candidate_source,
                    };
                    return match self.execute(approved, &snapshot, view).await {
                        Ok(()) => StepOutcome::Done,
                        Err(reason) => StepOutcome::Stop(reason),
                    };
                }
                questions::GATE_WAIT => {
                    waits += 1;
                    if waits > MAX_GATE_WAITS {
                        waits = 0;
                        let answer = self
                            .ask_user(
                                "decision_gate_waiting",
                                format!("the screen never became ready for: {step}"),
                                Some(self.step_detail(step)),
                            )
                            .await;
                        if let Some(outcome) = Self::answer_outcome(answer) {
                            return outcome;
                        }
                        continue;
                    }
                    if let Err(reason) = self.pause(GATE_WAIT_MS).await {
                        return StepOutcome::Stop(reason);
                    }
                }
                questions::GATE_DISMISS => {
                    let approved = ApprovedAction::new(
                        InputAction::Key {
                            combo: "esc".to_string(),
                        },
                        decision,
                    );
                    if let Err(reason) = self
                        .execute(approved, &snapshot, StepView::plain(format!("{step} · close what is in the way")))
                        .await
                    {
                        return StepOutcome::Stop(reason);
                    }
                }
                questions::GATE_SKIP => {
                    self.emit(ComputerEvent::status_detail(
                        RunStatus::Running,
                        "decision_step_skipped",
                        format!("skipped because it is already done: {step}"),
                        Some(self.step_detail(step)),
                    ));
                    self.record_recent(format!("skipped \"{}\" (already done)", clip(step, 60)));
                    return StepOutcome::Skipped;
                }
                _ => {
                    let answer = self
                        .ask_user(
                            "decision_needs_user",
                            format!("the decision model asked for help with: {step}"),
                            Some(self.step_detail(step)),
                        )
                        .await;
                    if let Some(outcome) = Self::answer_outcome(answer) {
                        return outcome;
                    }
                }
            }
        }
    }

    #[allow(clippy::too_many_arguments)]
    pub async fn type_into(
        &mut self,
        step: &str,
        text: &str,
        target: Option<&TargetSpec>,
        prior: Option<(i32, i32)>,
        recorded: Option<&ElementDescriptor>,
        monitor_hint: Option<u32>,
        replace: bool,
    ) -> StepOutcome {
        let query = target
            .map(|t| t.text.clone())
            .or_else(|| recorded.map(|r| r.name.clone()))
            .unwrap_or_default();
        let request = TargetRequest {
            step: step.to_string(),
            question_id: questions::TARGET,
            action_phrase: format!("type \"{}\" into a text field", clip(text, 40)),
            target_label: target
                .map(TargetSpec::describe)
                .unwrap_or_else(|| "a text field".to_string()),
            query_text: query,
            role: Some("edit".to_string()),
            wants_editable: true,
            editable_only: true,
            prior,
            recorded: recorded.cloned(),
            template: None,
            reference_crop: None,
            monitor_hint,
            mode: CandidateMode::Screen,
            recover: true,
        };
        match self.resolve_target(&request).await {
            Resolution::Found(resolved) => {
                let resolved = *resolved;
                let focus = if resolved.element.focused {
                    None
                } else {
                    Some(resolved.element.rect.center())
                };
                let replace = replace && resolved.element.role != "document";
                let action = InputAction::TypeText {
                    text: text.to_string(),
                    focus,
                    replace,
                };
                let view = StepView {
                    thought: step.to_string(),
                    element_description: Some(resolved.element.short_label()),
                    target_box: Some(resolved.snapshot.normalize_rect(&resolved.element.rect)),
                    candidate_source: Some(resolved.element.source.as_str()),
                };
                let approved = ApprovedAction::new(action, resolved.decision);
                match self.execute(approved, &resolved.snapshot, view).await {
                    Ok(()) => StepOutcome::Done,
                    Err(reason) => StepOutcome::Stop(reason),
                }
            }
            Resolution::NoCandidates => {
                self.gated(
                    step,
                    &format!("type \"{}\" at the current text cursor", clip(text, 40)),
                    InputAction::TypeText {
                        text: text.to_string(),
                        focus: None,
                        replace: false,
                    },
                    StepView::plain(step),
                    monitor_hint,
                )
                .await
            }
            Resolution::Outcome(outcome) => outcome,
        }
    }

    pub fn target_request(step: &str, phrase: String, target: &TargetSpec) -> TargetRequest {
        TargetRequest {
            step: step.to_string(),
            question_id: questions::TARGET,
            action_phrase: phrase,
            target_label: target.describe(),
            query_text: target.text.clone(),
            role: target.role.clone(),
            wants_editable: false,
            editable_only: false,
            prior: None,
            recorded: None,
            template: None,
            reference_crop: None,
            monitor_hint: None,
            mode: CandidateMode::Screen,
            recover: true,
        }
    }

    async fn launch(&mut self, step: &str, app: &str) -> StepOutcome {
        match self
            .gated(
                step,
                "press the Windows key to open the Start menu",
                InputAction::Key {
                    combo: "win".to_string(),
                },
                StepView::plain(step),
                None,
            )
            .await
        {
            StepOutcome::Done | StepOutcome::Skipped => {}
            other => return other,
        }
        if let Err(reason) = self.pause(START_MENU_SETTLE_MS).await {
            return StepOutcome::Stop(reason);
        }
        let search = TargetSpec {
            text: "search 搜索".to_string(),
            role: Some("edit".to_string()),
        };
        match self
            .type_into(step, app, Some(&search), None, None, None, true)
            .await
        {
            StepOutcome::Done | StepOutcome::Skipped => {}
            other => return other,
        }
        if let Err(reason) = self.pause(SEARCH_RESULTS_SETTLE_MS).await {
            return StepOutcome::Stop(reason);
        }
        let result_target = TargetSpec {
            text: app.to_string(),
            role: Some("list item".to_string()),
        };
        let request = Self::target_request(
            step,
            format!("open the application \"{}\" from the search results", clip(app, 40)),
            &result_target,
        );
        let outcome = self
            .target_action(
                request,
                TargetAction::Click {
                    button: ClickButton::Left,
                    count: 1,
                },
            )
            .await;
        if matches!(outcome, StepOutcome::Done) {
            self.pending_effect = Some(format!("opened the application \"{}\"", clip(app, 40)));
        }
        outcome
    }

    async fn open_url(&mut self, step: &str, url: &str) -> StepOutcome {
        match self
            .gated(
                step,
                "press Win+R to open the Run dialog",
                InputAction::Key {
                    combo: "win+r".to_string(),
                },
                StepView::plain(step),
                None,
            )
            .await
        {
            StepOutcome::Done | StepOutcome::Skipped => {}
            other => return other,
        }
        if let Err(reason) = self.pause(RUN_DIALOG_SETTLE_MS).await {
            return StepOutcome::Stop(reason);
        }
        let field = TargetSpec {
            text: "open 打开".to_string(),
            role: Some("edit".to_string()),
        };
        match self
            .type_into(step, url, Some(&field), None, None, None, true)
            .await
        {
            StepOutcome::Done | StepOutcome::Skipped => {}
            other => return other,
        }
        let outcome = self
            .gated(
                step,
                "press Enter to open the address in the default browser",
                InputAction::Key {
                    combo: "enter".to_string(),
                },
                StepView::plain(step),
                None,
            )
            .await;
        if matches!(outcome, StepOutcome::Done) {
            self.pending_effect = Some(format!("opened {} in the browser", clip(url, 60)));
        }
        outcome
    }

    async fn wait_for(&mut self, step: &str, target: &TargetSpec, timeout_ms: u64) -> StepOutcome {
        let mut started = Instant::now();
        let described = target.describe();
        loop {
            let snapshot = match self.perceive(None).await {
                Ok(snapshot) => snapshot,
                Err(reason) => return StepOutcome::Stop(reason),
            };
            let question = questions::present_question(&described);
            let (outcome, effect) = match self.decide(&snapshot, step, vec![question], &[], true).await {
                Ok(result) => result,
                Err(reason) => return StepOutcome::Stop(reason),
            };
            let probability = outcome.yes(questions::PRESENT).unwrap_or(0.0);
            if probability >= PRESENT_THRESHOLD {
                let decision = presence_decision(&described, probability, &outcome, effect);
                self.observe(&snapshot, StepView::plain(step), "wait", Some(decision))
                    .await;
                self.record_recent(format!("waited until {described} appeared"));
                return StepOutcome::Done;
            }
            if started.elapsed() >= Duration::from_millis(timeout_ms) {
                let answer = self
                    .ask_user(
                        "decision_wait_timeout",
                        format!("{described} did not appear within {}s", timeout_ms / 1000),
                        Some(target_detail(&target.text, &described)),
                    )
                    .await;
                if let Some(outcome) = Self::answer_outcome(answer) {
                    return outcome;
                }
                started = Instant::now();
                continue;
            }
            if let Err(reason) = self.pause(WAIT_FOR_POLL_MS).await {
                return StepOutcome::Stop(reason);
            }
        }
    }

    async fn drag(&mut self, step: &str, from: &TargetSpec, to: &TargetSpec) -> StepOutcome {
        let mut destination = Self::target_request(
            step,
            format!("drop the dragged item onto {}", to.describe()),
            to,
        );
        destination.question_id = questions::DROP_TARGET;
        let request = Self::target_request(
            step,
            format!("drag {} to {}", from.describe(), to.describe()),
            from,
        );
        self.target_action(
            request,
            TargetAction::DragTo {
                destination: Box::new(destination),
            },
        )
        .await
    }

    pub async fn run_task_step(&mut self, step: &TaskStep) -> StepOutcome {
        if self.cancel.is_cancelled() {
            return StepOutcome::Stop(StopReason::Cancelled);
        }
        let raw = step.raw.as_str();
        match &step.action {
            StepAction::Launch { app } => self.launch(raw, app).await,
            StepAction::OpenUrl { url } => self.open_url(raw, url).await,
            StepAction::SwitchWindow { target } => self.switch_window(raw, target).await,
            StepAction::Click { target } => {
                let request = Self::target_request(raw, format!("click {}", target.describe()), target);
                self.target_action(
                    request,
                    TargetAction::Click {
                        button: ClickButton::Left,
                        count: 1,
                    },
                )
                .await
            }
            StepAction::DoubleClick { target } => {
                let request =
                    Self::target_request(raw, format!("double-click {}", target.describe()), target);
                self.target_action(
                    request,
                    TargetAction::Click {
                        button: ClickButton::Left,
                        count: 2,
                    },
                )
                .await
            }
            StepAction::RightClick { target } => {
                let request =
                    Self::target_request(raw, format!("right-click {}", target.describe()), target);
                self.target_action(
                    request,
                    TargetAction::Click {
                        button: ClickButton::Right,
                        count: 1,
                    },
                )
                .await
            }
            StepAction::Type { text, target } => {
                self.type_into(raw, text, target.as_ref(), None, None, None, target.is_some())
                    .await
            }
            StepAction::Key { combo } => {
                self.gated(
                    raw,
                    &format!("press {combo}"),
                    InputAction::Key {
                        combo: combo.clone(),
                    },
                    StepView::plain(raw),
                    None,
                )
                .await
            }
            StepAction::Scroll {
                direction,
                amount,
                target,
            } => match target {
                Some(target) => {
                    let request = Self::target_request(
                        raw,
                        format!("scroll {} inside {}", direction.as_str(), target.describe()),
                        target,
                    );
                    self.target_action(
                        request,
                        TargetAction::ScrollAt {
                            direction: direction.to_input(),
                            amount: *amount,
                        },
                    )
                    .await
                }
                None => {
                    let snapshot = match self.perceive(None).await {
                        Ok(snapshot) => snapshot,
                        Err(reason) => return StepOutcome::Stop(reason),
                    };
                    let (x, y) = snapshot.work_point();
                    self.gated(
                        raw,
                        &format!("scroll {} in the active window", direction.as_str()),
                        InputAction::Scroll {
                            x,
                            y,
                            direction: direction.to_input(),
                            amount: *amount,
                        },
                        StepView::plain(raw),
                        Some(snapshot.monitor().id),
                    )
                    .await
                }
            },
            StepAction::Drag { from, to } => self.drag(raw, from, to).await,
            StepAction::Wait { ms } => {
                self.record_recent(format!("waited {ms}ms"));
                match self.pause(*ms).await {
                    Ok(()) => StepOutcome::Done,
                    Err(reason) => StepOutcome::Stop(reason),
                }
            }
            StepAction::WaitFor { target, timeout_ms } => self.wait_for(raw, target, *timeout_ms).await,
            StepAction::Goal { text, values } => self.pursue_goal(raw, text, values).await,
        }
    }

    pub async fn run_steps(&mut self, queue: &mut VecDeque<TaskStep>) -> Result<(), StopReason> {
        while let Some(step) = queue.pop_front() {
            let injected = self.take_user_steps();
            if !injected.is_empty() {
                queue.push_front(step);
                for item in injected.into_iter().rev() {
                    queue.push_front(item);
                }
                continue;
            }
            match self.run_task_step(&step).await {
                StepOutcome::Done | StepOutcome::Skipped => {}
                StepOutcome::Retry => queue.push_front(step),
                StepOutcome::Insert(steps) => {
                    queue.push_front(step);
                    for item in steps.into_iter().rev() {
                        queue.push_front(item);
                    }
                }
                StepOutcome::Stop(reason) => return Err(reason),
            }
        }
        Ok(())
    }

    pub async fn verify_last_action(&mut self) -> Result<Option<f64>, StopReason> {
        if self.pending_effect.is_none() {
            return Ok(None);
        }
        let snapshot = self.perceive(None).await?;
        let (_, effect) = self
            .decide(&snapshot, "verify the result of the last action", Vec::new(), &[], true)
            .await?;
        Ok(effect)
    }

    pub fn report_stop(&self, reason: &StopReason) {
        match reason {
            StopReason::Cancelled => self.emit(ComputerEvent::status(RunStatus::Stopped, None)),
            StopReason::UserStopped => self.emit(ComputerEvent::status_code(
                RunStatus::Stopped,
                "user_stopped",
                "stopped by the user",
            )),
            StopReason::StepLimit => self.emit(ComputerEvent::status_code(
                RunStatus::Finished,
                "step_limit_reached",
                format!("reached the action limit ({})", self.options.max_actions),
            )),
            StopReason::Failed { code, message, detail } => {
                self.emit(ComputerEvent::error_detail(code, message.clone(), detail.clone()));
                self.emit(ComputerEvent::status_detail(
                    RunStatus::Error,
                    code,
                    message.clone(),
                    detail.clone(),
                ));
            }
        }
    }

    pub async fn finish(&mut self, code: &'static str, message: String) {
        match self.verify_last_action().await {
            Ok(Some(probability)) if probability < self.client.settings().effect_threshold => {
                self.emit(ComputerEvent::status_code(
                    RunStatus::Finished,
                    "decision_finished_unverified",
                    format!("{message}; the last action may not have taken effect ({probability:.2})"),
                ));
            }
            Ok(_) => self.emit(ComputerEvent::status_code(RunStatus::Finished, code, message)),
            Err(reason) => self.report_stop(&reason),
        }
    }
}
