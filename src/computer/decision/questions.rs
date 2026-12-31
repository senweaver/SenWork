// SPDX-License-Identifier: MIT
// Copyright (c) 2025-2026 SenWeaver
// Licensed under the MIT License.

use super::protocol::{ChoiceOption, Question};
use crate::computer::perception::element::clip;

pub const TARGET: &str = "target";
pub const DROP_TARGET: &str = "drop_target";
pub const GATE: &str = "gate";
pub const EFFECT: &str = "effect";
pub const NEXT: &str = "next";
pub const RECOVER: &str = "recover";
pub const PRESENT: &str = "present";
pub const WINDOW: &str = "window";

pub const ABSENT: &str = "absent";

pub const GATE_PROCEED: &str = "proceed";
pub const GATE_WAIT: &str = "wait";
pub const GATE_DISMISS: &str = "dismiss";
pub const GATE_SKIP: &str = "skip";
pub const GATE_ASK_USER: &str = "ask_user";

pub const RECOVER_SCROLL_DOWN: &str = "scroll_down";
pub const RECOVER_SCROLL_UP: &str = "scroll_up";
pub const RECOVER_DISMISS: &str = "dismiss";
pub const RECOVER_WAIT: &str = "wait";
pub const RECOVER_CONTINUE: &str = "continue";
pub const RECOVER_ASK_USER: &str = "ask_user";
pub const RECOVER_SWITCH_PREFIX: &str = "window_";

pub const NEXT_DONE: &str = "done";
pub const NEXT_ASK_USER: &str = "ask_user";

const STATE_TEXT_LIMIT: usize = 300;
const STEP_TEXT_LIMIT: usize = 200;
const RECENT_LIMIT: usize = 5;

pub struct ScreenState<'a> {
    pub task: &'a str,
    pub step: &'a str,
    pub window: Option<&'a str>,
    pub app: Option<&'a str>,
    pub focused: Option<&'a str>,
    pub recent: &'a [String],
}

impl ScreenState<'_> {
    pub fn to_value(&self) -> serde_json::Value {
        let mut map = serde_json::Map::new();
        map.insert("task".into(), serde_json::json!(clip(self.task, STATE_TEXT_LIMIT)));
        map.insert("current_step".into(), serde_json::json!(clip(self.step, STEP_TEXT_LIMIT)));
        if let Some(window) = self.window.filter(|w| !w.trim().is_empty()) {
            map.insert("active_window".into(), serde_json::json!(clip(window, 120)));
        }
        if let Some(app) = self.app.filter(|a| !a.trim().is_empty()) {
            map.insert("application".into(), serde_json::json!(clip(app, 60)));
        }
        if let Some(focused) = self.focused.filter(|f| !f.trim().is_empty()) {
            map.insert("focused_element".into(), serde_json::json!(clip(focused, 100)));
        }
        let start = self.recent.len().saturating_sub(RECENT_LIMIT);
        if start < self.recent.len() {
            let recent: Vec<String> = self.recent[start..]
                .iter()
                .map(|r| clip(r, 120))
                .collect();
            map.insert("recent_actions".into(), serde_json::json!(recent));
        }
        serde_json::Value::Object(map)
    }
}

pub fn target_question(
    id: &str,
    action: &str,
    step: &str,
    mut options: Vec<ChoiceOption>,
) -> Question {
    options.push(ChoiceOption::new(
        ABSENT,
        "None of the listed elements is the right target, or it is not visible right now",
    ));
    Question::choice(
        id,
        format!(
            "The automation must {action}. Current step: \"{}\". Which listed on-screen element \
             is the correct target? Choose \"{ABSENT}\" if none of them fits.",
            clip(step, STEP_TEXT_LIMIT)
        ),
        options,
    )
}

pub fn window_question(target: &str, step: &str, mut options: Vec<ChoiceOption>) -> Question {
    options.push(ChoiceOption::new(
        ABSENT,
        "None of the listed windows is the one the step asks for",
    ));
    Question::choice(
        WINDOW,
        format!(
            "The automation must bring \"{}\" to the front. Current step: \"{}\". Which listed \
             window is it? Choose \"{ABSENT}\" if none of them matches.",
            clip(target, 80),
            clip(step, STEP_TEXT_LIMIT)
        ),
        options,
    )
}

pub fn gate_question(action: &str, step: &str) -> Question {
    Question::choice(
        GATE,
        format!(
            "The automation is about to {action}. Current step: \"{}\". Should it perform this \
             action on the current screen right now?",
            clip(step, STEP_TEXT_LIMIT)
        ),
        vec![
            ChoiceOption::new(GATE_PROCEED, "Yes, perform the action now"),
            ChoiceOption::new(GATE_WAIT, "Not yet, the screen is still loading or changing"),
            ChoiceOption::new(
                GATE_DISMISS,
                "Not yet, a popup, menu or dialog is in the way and must be closed first",
            ),
            ChoiceOption::new(GATE_SKIP, "No, the step is already done and should be skipped"),
            ChoiceOption::new(
                GATE_ASK_USER,
                "No, the user has to help before the automation can continue",
            ),
        ],
    )
}

pub fn effect_question(previous_action: &str) -> Question {
    Question::yes_no(
        EFFECT,
        format!(
            "The previous automated action was: {}. Judging from the current screen, did that \
             action take effect as intended?",
            clip(previous_action, 160)
        ),
    )
}

pub fn present_question(target: &str) -> Question {
    Question::yes_no(
        PRESENT,
        format!(
            "Is {} visible on the screen right now?",
            clip(target, 160)
        ),
    )
}

pub fn next_question(goal: &str, options: Vec<ChoiceOption>) -> Question {
    Question::choice(
        NEXT,
        format!(
            "Goal: \"{}\". Which single action should the automation take next to make progress \
             toward the goal?",
            clip(goal, STEP_TEXT_LIMIT)
        ),
        options,
    )
}

pub struct RecoverWindow {
    pub id: String,
    pub label: String,
}

pub fn recover_question(
    problem: &str,
    step: &str,
    windows: &[RecoverWindow],
    allow_continue: bool,
) -> Question {
    let mut options = vec![
        ChoiceOption::new(RECOVER_SCROLL_DOWN, "Scroll down to reveal more content"),
        ChoiceOption::new(RECOVER_SCROLL_UP, "Scroll up to reveal earlier content"),
        ChoiceOption::new(
            RECOVER_DISMISS,
            "Press Esc to close a popup, menu or dialog that is in the way",
        ),
    ];
    for window in windows {
        options.push(ChoiceOption::new(
            window.id.clone(),
            format!("Switch to the window {}", clip(&window.label, 90)),
        ));
    }
    options.push(ChoiceOption::new(
        RECOVER_WAIT,
        "Wait for the screen to finish loading",
    ));
    if allow_continue {
        options.push(ChoiceOption::new(
            RECOVER_CONTINUE,
            "Nothing needs fixing, continue with the step",
        ));
    }
    options.push(ChoiceOption::new(
        RECOVER_ASK_USER,
        "Stop and ask the user for help",
    ));
    Question::choice(
        RECOVER,
        format!(
            "The automation is stuck: {}. Current step: \"{}\". Which recovery action should it \
             try?",
            clip(problem, 160),
            clip(step, STEP_TEXT_LIMIT)
        ),
        options,
    )
}

pub fn variable_question(id: &str, value: &str, context: &str) -> Question {
    Question::yes_no(
        id,
        format!(
            "While recording a desktop task the user typed \"{}\" {}. Would this text most likely \
             change each time the task is run (for example a name, date, amount, search term or \
             message), rather than stay a fixed input?",
            clip(value, 120),
            clip(context, 120)
        ),
    )
}
