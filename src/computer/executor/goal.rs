// SPDX-License-Identifier: MIT
// Copyright (c) 2025-2026 SenWeaver
// Licensed under the MIT License.

use super::act::{ApprovedAction, InputAction};
use super::engine::{step_decision, Executor, StepOutcome, StepView, StopReason};
use super::recover::RecoverOutcome;
use crate::computer::decision::{questions, ChoiceOption};
use crate::computer::input::core::{ClickButton, ScrollDirection};
use crate::computer::perception::element::{clip, ScreenElement};
use crate::computer::perception::text;
use crate::computer::perception::{rank_elements, RankQuery};
use crate::computer::run::{ComputerEvent, RunStatus};

const GOAL_MAX_ITERATIONS: u32 = 15;
const GOAL_ELEMENT_OPTIONS: usize = 14;
const GOAL_VALUE_OPTIONS: usize = 3;
const GOAL_TEXT_LIMIT: usize = 60;
const GOAL_SCROLL_AMOUNT: i32 = 5;
const MAX_REPEATS: u32 = 3;
const MAX_HESITATIONS: u32 = 2;
const HESITATION_WAIT_MS: u64 = 700;

const KEY_ENTER: &str = "key_enter";
const KEY_TAB: &str = "key_tab";
const KEY_ESC: &str = "key_esc";
const SCROLL_DOWN: &str = "scroll_down";
const SCROLL_UP: &str = "scroll_up";
const CLICK_PREFIX: &str = "click_e";
const TYPE_PREFIX: &str = "type_v";

fn option_index(choice: &str, prefix: &str) -> Option<usize> {
    choice
        .strip_prefix(prefix)
        .and_then(|n| n.parse::<usize>().ok())
        .and_then(|n| n.checked_sub(1))
}

impl Executor {
    pub(super) async fn pursue_goal(&mut self, step: &str, goal: &str, values: &[String]) -> StepOutcome {
        let mut iterations = 0u32;
        let mut hesitations = 0u32;
        let mut repeats = 0u32;
        let mut last_choice: Option<String> = None;
        let text_available = crate::computer::sensitive::ocr::ocr_available();
        loop {
            if iterations >= GOAL_MAX_ITERATIONS {
                let answer = self
                    .ask_user(
                        "decision_goal_unfinished",
                        format!("the goal was not reached after {GOAL_MAX_ITERATIONS} actions: {goal}"),
                        Some(goal.to_string()),
                    )
                    .await;
                if let Some(outcome) = Self::answer_outcome(answer) {
                    return outcome;
                }
                iterations = 0;
            }
            let snapshot = match self.perceive(None).await {
                Ok(snapshot) => snapshot,
                Err(reason) => return StepOutcome::Stop(reason),
            };
            let query = RankQuery {
                text: goal,
                role: None,
                wants_editable: false,
                prior: None,
                recorded: None,
            };
            let mut elements: Vec<ScreenElement> =
                rank_elements(snapshot.elements.clone(), &query, GOAL_ELEMENT_OPTIONS)
                    .into_iter()
                    .map(|r| r.element)
                    .collect();
            if elements.is_empty() && text_available {
                let texts = snapshot
                    .without_own_pixels(text::text_elements(&snapshot.frame, "", GOAL_TEXT_LIMIT).await);
                elements = rank_elements(texts, &query, GOAL_ELEMENT_OPTIONS)
                    .into_iter()
                    .map(|r| r.element)
                    .collect();
            }
            let monitor = snapshot.monitor();
            let mut options: Vec<ChoiceOption> = elements
                .iter()
                .enumerate()
                .map(|(i, e)| {
                    ChoiceOption::new(
                        format!("{CLICK_PREFIX}{}", i + 1),
                        format!("click {}", e.option_label(&monitor)),
                    )
                })
                .collect();
            for (i, value) in values.iter().take(GOAL_VALUE_OPTIONS).enumerate() {
                options.push(ChoiceOption::new(
                    format!("{TYPE_PREFIX}{}", i + 1),
                    format!("type \"{}\" at the text cursor", clip(value, 40)),
                ));
            }
            options.push(ChoiceOption::new(KEY_ENTER, "press Enter"));
            options.push(ChoiceOption::new(KEY_TAB, "press Tab"));
            options.push(ChoiceOption::new(KEY_ESC, "press Esc to close a popup or menu"));
            options.push(ChoiceOption::new(SCROLL_DOWN, "scroll down"));
            options.push(ChoiceOption::new(SCROLL_UP, "scroll up"));
            options.push(ChoiceOption::new(
                questions::NEXT_DONE,
                "the goal is already achieved",
            ));
            options.push(ChoiceOption::new(
                questions::NEXT_ASK_USER,
                "stop and ask the user for help",
            ));
            let question = questions::next_question(goal, options);
            let (outcome, effect) = match self
                .decide(&snapshot, step, vec![question.clone()], &[], false)
                .await
            {
                Ok(result) => result,
                Err(reason) => return StepOutcome::Stop(reason),
            };
            let Some(answer) = outcome.choice(questions::NEXT) else {
                return StepOutcome::Stop(StopReason::Failed {
                    code: "decision_malformed",
                    message: "the decision service returned no next action".to_string(),
                    detail: None,
                });
            };
            let choice = answer.choice.clone().unwrap_or_default();
            if choice == questions::NEXT_DONE && self.accepted(answer) {
                self.emit(ComputerEvent::status_detail(
                    RunStatus::Running,
                    "decision_goal_done",
                    format!("goal reached: {goal}"),
                    Some(goal.to_string()),
                ));
                self.record_recent(format!("reached the goal \"{}\"", clip(goal, 60)));
                return StepOutcome::Done;
            }
            if choice == questions::NEXT_ASK_USER {
                let answer = self
                    .ask_user(
                        "decision_needs_user",
                        format!("the decision model asked for help with: {goal}"),
                        Some(goal.to_string()),
                    )
                    .await;
                if let Some(outcome) = Self::answer_outcome(answer) {
                    return outcome;
                }
                continue;
            }
            if !self.accepted(answer) {
                hesitations += 1;
                if hesitations > MAX_HESITATIONS {
                    hesitations = 0;
                    let answer = self
                        .ask_user(
                            "decision_goal_uncertain",
                            format!("the decision model is unsure how to continue: {goal}"),
                            Some(goal.to_string()),
                        )
                        .await;
                    if let Some(outcome) = Self::answer_outcome(answer) {
                        return outcome;
                    }
                } else if let Err(reason) = self.pause(HESITATION_WAIT_MS).await {
                    return StepOutcome::Stop(reason);
                }
                continue;
            }
            hesitations = 0;
            let ineffective = effect.is_some_and(|p| p < self.client.settings().effect_threshold);
            if last_choice.as_deref() == Some(choice.as_str()) && ineffective {
                repeats += 1;
            } else {
                repeats = 0;
            }
            last_choice = Some(choice.clone());
            if repeats >= MAX_REPEATS {
                repeats = 0;
                match self
                    .recover("the same action keeps having no visible effect", step, true)
                    .await
                {
                    RecoverOutcome::Retry | RecoverOutcome::Continue => {}
                    RecoverOutcome::AskUser => {
                        let answer = self
                            .ask_user(
                                "decision_goal_stuck",
                                format!("the automation is stuck on: {goal}"),
                                Some(goal.to_string()),
                            )
                            .await;
                        if let Some(outcome) = Self::answer_outcome(answer) {
                            return outcome;
                        }
                    }
                    RecoverOutcome::Stop(reason) => return StepOutcome::Stop(reason),
                }
                continue;
            }
            let (x, y) = snapshot.work_point();
            let mut element_label: Option<String> = None;
            let mut target_box: Option<[f64; 4]> = None;
            let mut candidate_source: Option<&'static str> = None;
            let action = if let Some(element) = option_index(&choice, CLICK_PREFIX).and_then(|i| elements.get(i)) {
                element_label = Some(element.short_label());
                target_box = Some(snapshot.normalize_rect(&element.rect));
                candidate_source = Some(element.source.as_str());
                let (cx, cy) = element.rect.center();
                InputAction::Click {
                    x: cx,
                    y: cy,
                    button: ClickButton::Left,
                    count: 1,
                }
            } else if let Some(value) = option_index(&choice, TYPE_PREFIX).and_then(|i| values.get(i)) {
                InputAction::TypeText {
                    text: value.clone(),
                    focus: None,
                    replace: false,
                }
            } else {
                match choice.as_str() {
                    KEY_ENTER => InputAction::Key {
                        combo: "enter".to_string(),
                    },
                    KEY_TAB => InputAction::Key {
                        combo: "tab".to_string(),
                    },
                    KEY_ESC => InputAction::Key {
                        combo: "esc".to_string(),
                    },
                    SCROLL_DOWN => InputAction::Scroll {
                        x,
                        y,
                        direction: ScrollDirection::Down,
                        amount: GOAL_SCROLL_AMOUNT,
                    },
                    SCROLL_UP => InputAction::Scroll {
                        x,
                        y,
                        direction: ScrollDirection::Up,
                        amount: GOAL_SCROLL_AMOUNT,
                    },
                    _ => {
                        let answer = self
                            .ask_user(
                                "decision_needs_user",
                                format!("the decision model chose an unknown action for: {goal}"),
                                Some(goal.to_string()),
                            )
                            .await;
                        if let Some(outcome) = Self::answer_outcome(answer) {
                            return outcome;
                        }
                        continue;
                    }
                }
            };
            let decision = step_decision("next", &question, answer, &outcome, effect);
            let view = StepView {
                thought: step.to_string(),
                element_description: element_label,
                target_box,
                candidate_source,
            };
            let approved = ApprovedAction::new(action, decision);
            if let Err(reason) = self.execute(approved, &snapshot, view).await {
                return StepOutcome::Stop(reason);
            }
            iterations += 1;
        }
    }
}
