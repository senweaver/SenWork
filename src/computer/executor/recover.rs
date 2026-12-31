// SPDX-License-Identifier: MIT
// Copyright (c) 2025-2026 SenWeaver
// Licensed under the MIT License.

use super::act::{ApprovedAction, InputAction};
use super::engine::{step_decision, Executor, StepView, StopReason};
use crate::computer::decision::questions::{self, RecoverWindow};
use crate::computer::input::core::ScrollDirection;
use crate::computer::perception::accessibility;
use crate::computer::perception::element::WindowInfo;

const RECOVERY_SCROLL_AMOUNT: i32 = 5;
const RECOVERY_WAIT_MS: u64 = 1_000;
const WINDOW_SCAN_LIMIT: usize = 6;
const WINDOW_OPTION_LIMIT: usize = 4;

pub enum RecoverOutcome {
    Retry,
    Continue,
    AskUser,
    Stop(StopReason),
}

impl Executor {
    pub(super) async fn recover(&mut self, problem: &str, step: &str, allow_continue: bool) -> RecoverOutcome {
        let snapshot = match self.perceive(None).await {
            Ok(snapshot) => snapshot,
            Err(reason) => return RecoverOutcome::Stop(reason),
        };
        let current = snapshot.window.as_ref().map(|w| w.handle);
        let windows: Vec<WindowInfo> = accessibility::switchable_windows(WINDOW_SCAN_LIMIT)
            .await
            .into_iter()
            .filter(|w| Some(w.handle) != current)
            .take(WINDOW_OPTION_LIMIT)
            .collect();
        let options: Vec<RecoverWindow> = windows
            .iter()
            .enumerate()
            .map(|(i, w)| RecoverWindow {
                id: format!("{}{}", questions::RECOVER_SWITCH_PREFIX, i + 1),
                label: w.label(),
            })
            .collect();
        let question = questions::recover_question(problem, step, &options, allow_continue);
        let (outcome, effect) = match self
            .decide(&snapshot, step, vec![question.clone()], &[], true)
            .await
        {
            Ok(result) => result,
            Err(reason) => return RecoverOutcome::Stop(reason),
        };
        let Some(answer) = outcome.choice(questions::RECOVER) else {
            return RecoverOutcome::AskUser;
        };
        let choice = answer.choice.clone().unwrap_or_default();
        let decision = step_decision("recover", &question, answer, &outcome, effect);
        let (x, y) = snapshot.work_point();
        let action = match choice.as_str() {
            questions::RECOVER_SCROLL_DOWN => InputAction::Scroll {
                x,
                y,
                direction: ScrollDirection::Down,
                amount: RECOVERY_SCROLL_AMOUNT,
            },
            questions::RECOVER_SCROLL_UP => InputAction::Scroll {
                x,
                y,
                direction: ScrollDirection::Up,
                amount: RECOVERY_SCROLL_AMOUNT,
            },
            questions::RECOVER_DISMISS => InputAction::Key {
                combo: "esc".to_string(),
            },
            questions::RECOVER_WAIT => {
                return match self.pause(RECOVERY_WAIT_MS).await {
                    Ok(()) => RecoverOutcome::Retry,
                    Err(reason) => RecoverOutcome::Stop(reason),
                };
            }
            questions::RECOVER_CONTINUE => return RecoverOutcome::Continue,
            other => {
                let window = other
                    .strip_prefix(questions::RECOVER_SWITCH_PREFIX)
                    .and_then(|n| n.parse::<usize>().ok())
                    .and_then(|n| n.checked_sub(1))
                    .and_then(|i| windows.get(i));
                match window {
                    Some(window) => InputAction::ActivateWindow {
                        handle: window.handle,
                    },
                    None => return RecoverOutcome::AskUser,
                }
            }
        };
        let view = StepView {
            thought: format!("{step} · {problem}"),
            element_description: Some(decision.label.clone()),
            target_box: None,
            candidate_source: None,
        };
        let approved = ApprovedAction::new(action, decision);
        match self.execute(approved, &snapshot, view).await {
            Ok(()) => RecoverOutcome::Retry,
            Err(reason) => RecoverOutcome::Stop(reason),
        }
    }
}
