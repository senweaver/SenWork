// SPDX-License-Identifier: MIT
// Copyright (c) 2025-2026 SenWeaver
// Licensed under the MIT License.

use crate::computer::input;
use crate::computer::input::core::{ClickButton, ScrollDirection};
use crate::computer::run::StepDecision;

const FOCUS_SETTLE_MS: u64 = 120;

#[derive(Debug, Clone)]
pub enum InputAction {
    Click {
        x: i32,
        y: i32,
        button: ClickButton,
        count: u32,
    },
    MoveTo {
        x: i32,
        y: i32,
    },
    TypeText {
        text: String,
        focus: Option<(i32, i32)>,
        replace: bool,
    },
    Key {
        combo: String,
    },
    Scroll {
        x: i32,
        y: i32,
        direction: ScrollDirection,
        amount: i32,
    },
    Drag {
        from: (i32, i32),
        to: (i32, i32),
    },
    ActivateWindow {
        handle: isize,
    },
}

impl InputAction {
    pub fn kind(&self) -> &'static str {
        match self {
            InputAction::Click {
                button: ClickButton::Right,
                ..
            } => "right_click",
            InputAction::Click { count, .. } if *count >= 2 => "double_click",
            InputAction::Click { .. } => "click",
            InputAction::MoveTo { .. } => "move_mouse",
            InputAction::TypeText { .. } => "type",
            InputAction::Key { .. } => "key_press",
            InputAction::Scroll { .. } => "scroll",
            InputAction::Drag { .. } => "drag",
            InputAction::ActivateWindow { .. } => "switch_window",
        }
    }

    pub fn value(&self) -> Option<String> {
        match self {
            InputAction::TypeText { text, .. } => Some(text.clone()),
            InputAction::Key { combo } => Some(combo.clone()),
            InputAction::Scroll { direction, .. } => Some(
                match direction {
                    ScrollDirection::Up => "up",
                    ScrollDirection::Down => "down",
                    ScrollDirection::Left => "left",
                    ScrollDirection::Right => "right",
                }
                .to_string(),
            ),
            _ => None,
        }
    }

    pub fn points(&self) -> (Option<(i32, i32)>, Option<(i32, i32)>) {
        match self {
            InputAction::Click { x, y, .. }
            | InputAction::MoveTo { x, y }
            | InputAction::Scroll { x, y, .. } => (Some((*x, *y)), None),
            InputAction::TypeText { focus, .. } => (*focus, None),
            InputAction::Drag { from, to } => (Some(*from), Some(*to)),
            InputAction::Key { .. } | InputAction::ActivateWindow { .. } => (None, None),
        }
    }
}

pub struct ApprovedAction {
    action: InputAction,
    decision: StepDecision,
}

impl ApprovedAction {
    pub(super) fn new(action: InputAction, decision: StepDecision) -> Self {
        Self { action, decision }
    }

    pub fn action(&self) -> &InputAction {
        &self.action
    }

    pub fn decision(&self) -> &StepDecision {
        &self.decision
    }
}

pub(super) async fn perform(approved: &ApprovedAction) -> anyhow::Result<()> {
    match &approved.action {
        InputAction::Click {
            x,
            y,
            button,
            count,
        } => input::core::click(*x, *y, *button, *count).await,
        InputAction::MoveTo { x, y } => input::core::move_to(*x, *y).await,
        InputAction::TypeText {
            text,
            focus,
            replace,
        } => {
            if let Some((x, y)) = focus {
                input::core::click(*x, *y, ClickButton::Left, 1).await?;
                tokio::time::sleep(std::time::Duration::from_millis(FOCUS_SETTLE_MS)).await;
            }
            if *replace {
                input::core::key_combo("ctrl+a".to_string()).await?;
            }
            input::core::type_text(text.clone()).await
        }
        InputAction::Key { combo } => input::core::key_combo(combo.clone()).await,
        InputAction::Scroll {
            x,
            y,
            direction,
            amount,
        } => input::core::scroll(*x, *y, *direction, *amount).await,
        InputAction::Drag { from, to } => input::core::drag(from.0, from.1, to.0, to.1).await,
        InputAction::ActivateWindow { handle } => {
            if crate::computer::perception::accessibility::activate_window(*handle).await {
                Ok(())
            } else {
                anyhow::bail!("the window could not be brought to the front")
            }
        }
    }
}
