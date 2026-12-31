// SPDX-License-Identifier: MIT
// Copyright (c) 2025-2026 SenWeaver
// Licensed under the MIT License.

use super::act::{ApprovedAction, InputAction};
use super::engine::{step_decision, Executor, StepOutcome, StepView, StopReason};
use super::resolve::TargetAction;
use crate::computer::decision::{questions, ChoiceOption};
use crate::computer::input::core::ClickButton;
use crate::computer::perception::accessibility;
use crate::computer::perception::element::{clip, WindowInfo};
use crate::computer::task::target_spec;

const WINDOW_SCAN_LIMIT: usize = 12;
const WINDOW_OPTION_PREFIX: &str = "w";

impl Executor {
    pub(super) async fn switch_window(&mut self, step: &str, target: &str) -> StepOutcome {
        let snapshot = match self.perceive(None).await {
            Ok(snapshot) => snapshot,
            Err(reason) => return StepOutcome::Stop(reason),
        };
        let current = snapshot.window.as_ref().map(|w| w.handle);
        let windows: Vec<WindowInfo> = accessibility::switchable_windows(WINDOW_SCAN_LIMIT).await;
        if !windows.is_empty() {
            let options: Vec<ChoiceOption> = windows
                .iter()
                .enumerate()
                .map(|(i, w)| {
                    let mut label = w.label();
                    if Some(w.handle) == current {
                        label.push_str(", already in front");
                    }
                    ChoiceOption::new(format!("{WINDOW_OPTION_PREFIX}{}", i + 1), label)
                })
                .collect();
            let question = questions::window_question(target, step, options);
            let (outcome, effect) = match self
                .decide(&snapshot, step, vec![question.clone()], &[], false)
                .await
            {
                Ok(result) => result,
                Err(reason) => return StepOutcome::Stop(reason),
            };
            let Some(answer) = outcome.choice(questions::WINDOW) else {
                return StepOutcome::Stop(StopReason::Failed {
                    code: "decision_malformed",
                    message: "the decision service returned no window answer".to_string(),
                    detail: None,
                });
            };
            let chosen = answer
                .choice
                .as_deref()
                .and_then(|c| c.strip_prefix(WINDOW_OPTION_PREFIX))
                .and_then(|n| n.parse::<usize>().ok())
                .and_then(|n| n.checked_sub(1))
                .and_then(|i| windows.get(i))
                .filter(|_| self.accepted(answer));
            if let Some(window) = chosen {
                let decision = step_decision("window", &question, answer, &outcome, effect);
                if Some(window.handle) == current {
                    self.observe(&snapshot, StepView::plain(step), "switch_window", Some(decision))
                        .await;
                    self.record_recent(format!("{} was already in front", clip(&window.label(), 60)));
                    return StepOutcome::Done;
                }
                let view = StepView {
                    thought: step.to_string(),
                    element_description: Some(window.label()),
                    target_box: None,
                    candidate_source: None,
                };
                let approved = ApprovedAction::new(
                    InputAction::ActivateWindow {
                        handle: window.handle,
                    },
                    decision,
                );
                return match self.execute(approved, &snapshot, view).await {
                    Ok(()) => StepOutcome::Done,
                    Err(reason) => StepOutcome::Stop(reason),
                };
            }
        }
        let spec = target_spec(target);
        let request = Self::target_request(step, format!("click {}", spec.describe()), &spec);
        self.target_action(
            request,
            TargetAction::Click {
                button: ClickButton::Left,
                count: 1,
            },
        )
        .await
    }
}
