// SPDX-License-Identifier: MIT
// Copyright (c) 2025-2026 SenWeaver
// Licensed under the MIT License.

use serde::Serialize;
use std::collections::{BTreeMap, VecDeque};
use tokio::sync::mpsc::{UnboundedReceiver, UnboundedSender};
use tokio_util::sync::CancellationToken;

use super::decision::DecisionClient;
use super::executor::{Executor, ExecutorOptions};
use super::task::{parse_task, TaskStep};
use crate::config::Config;

#[derive(Debug, Clone, Default)]
pub struct UserMessage {
    pub text: String,
    pub image_data_uris: Vec<String>,
    pub spoken: bool,
}

#[derive(Debug, Clone, Copy, PartialEq, Eq, Serialize)]
#[serde(rename_all = "snake_case")]
pub enum RunStatus {
    Running,
    Thinking,
    Finished,
    CallUser,
    Error,
    Stopped,
}

#[derive(Debug, Clone, Serialize)]
pub struct DecisionAlternative {
    pub label: String,
    pub probability: f64,
}

#[derive(Debug, Clone, Serialize)]
pub struct StepDecision {
    pub kind: &'static str,
    pub choice: String,
    pub label: String,
    #[serde(skip_serializing_if = "Option::is_none")]
    pub confidence: Option<f64>,
    #[serde(skip_serializing_if = "Option::is_none")]
    pub none_probability: Option<f64>,
    pub latency_ms: u64,
    #[serde(skip_serializing_if = "Option::is_none")]
    pub model: Option<String>,
    pub alternatives: Vec<DecisionAlternative>,
    #[serde(skip_serializing_if = "Option::is_none")]
    pub effect_previous: Option<f64>,
}

#[derive(Debug, Clone, Serialize)]
pub struct ComputerStepEvent {
    pub index: u32,
    pub thought: String,
    pub action_type: String,
    pub element_description: Option<String>,
    pub value: Option<String>,
    pub screenshot_base64: String,
    pub screenshot_mime: &'static str,
    pub target_x_norm: Option<f64>,
    pub target_y_norm: Option<f64>,
    pub to_x_norm: Option<f64>,
    pub to_y_norm: Option<f64>,
    pub confidence: Option<f64>,
    #[serde(skip_serializing_if = "Option::is_none")]
    pub decision: Option<StepDecision>,
    #[serde(skip_serializing_if = "Option::is_none")]
    pub target_box: Option<[f64; 4]>,
    #[serde(skip_serializing_if = "Option::is_none")]
    pub candidate_source: Option<&'static str>,
}

#[derive(Debug, Clone, Serialize)]
#[serde(tag = "type", rename_all = "snake_case")]
pub enum ComputerEvent {
    Status {
        status: RunStatus,
        #[serde(skip_serializing_if = "Option::is_none")]
        message: Option<String>,
        #[serde(skip_serializing_if = "Option::is_none")]
        code: Option<String>,
        #[serde(skip_serializing_if = "Option::is_none")]
        detail: Option<String>,
    },
    Step {
        #[serde(flatten)]
        step: Box<ComputerStepEvent>,
    },
    ActionResult {
        index: u32,
        success: bool,
        #[serde(skip_serializing_if = "Option::is_none")]
        message: Option<String>,
    },
    UserUpdate {
        index: u32,
        text: String,
    },
    Error {
        message: String,
        #[serde(skip_serializing_if = "Option::is_none")]
        code: Option<String>,
        #[serde(skip_serializing_if = "Option::is_none")]
        detail: Option<String>,
    },
}

impl ComputerEvent {
    pub fn status(status: RunStatus, message: Option<String>) -> Self {
        ComputerEvent::Status {
            status,
            message,
            code: None,
            detail: None,
        }
    }

    pub fn status_code(status: RunStatus, code: &str, message: impl Into<String>) -> Self {
        Self::status_detail(status, code, message, None)
    }

    pub fn status_detail(
        status: RunStatus,
        code: &str,
        message: impl Into<String>,
        detail: Option<String>,
    ) -> Self {
        ComputerEvent::Status {
            status,
            message: Some(message.into()),
            code: Some(code.to_string()),
            detail,
        }
    }

    pub fn error_code(code: &str, message: impl Into<String>) -> Self {
        Self::error_detail(code, message, None)
    }

    pub fn error_detail(code: &str, message: impl Into<String>, detail: Option<String>) -> Self {
        ComputerEvent::Error {
            message: message.into(),
            code: Some(code.to_string()),
            detail,
        }
    }
}

#[derive(Debug, Clone)]
pub struct RunParams {
    pub run_id: String,
    pub task: String,
    pub values: BTreeMap<String, String>,
    pub max_steps: u32,
    pub step_delay_ms: u64,
    pub reference_images: Vec<String>,
}

pub async fn run_loop(
    params: RunParams,
    config: Config,
    cancel: CancellationToken,
    event_tx: UnboundedSender<ComputerEvent>,
    user_rx: UnboundedReceiver<UserMessage>,
) {
    let emit = |event: ComputerEvent| {
        let _ = event_tx.send(event);
    };

    let _input_lease = match super::input::lock::try_acquire(super::input::lock::InputActivity::Agent)
    {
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

    let plan = parse_task(&params.task, &params.values);
    if plan.steps.is_empty() {
        emit(ComputerEvent::status_code(
            RunStatus::Error,
            "task_empty",
            "the task contains no executable steps",
        ));
        return;
    }
    emit(ComputerEvent::status_code(
        RunStatus::Running,
        "task_parsed",
        format!("parsed {} steps", plan.steps.len()),
    ));

    let mut executor = Executor::new(
        client,
        event_tx.clone(),
        cancel,
        Some(user_rx),
        ExecutorOptions {
            task: plan.goal.clone(),
            step_delay_ms: params.step_delay_ms,
            max_actions: params.max_steps,
            reference_images: params.reference_images,
        },
    );
    let mut queue: VecDeque<TaskStep> = plan.steps.into_iter().collect();
    match executor.run_steps(&mut queue).await {
        Ok(()) => {
            executor
                .finish("task_completed", "all steps completed".to_string())
                .await;
        }
        Err(reason) => executor.report_stop(&reason),
    }
}
