// SPDX-License-Identifier: MIT
// Copyright (c) 2025-2026 SenWeaver
// Licensed under the MIT License.

use serde::Serialize;

use crate::computer::input::core::ScrollDirection;

#[derive(Debug, Clone, Copy, PartialEq, Eq, Serialize)]
#[serde(rename_all = "snake_case")]
pub enum ScrollDir {
    Up,
    Down,
    Left,
    Right,
}

impl ScrollDir {
    pub fn as_str(self) -> &'static str {
        match self {
            ScrollDir::Up => "up",
            ScrollDir::Down => "down",
            ScrollDir::Left => "left",
            ScrollDir::Right => "right",
        }
    }

    pub fn to_input(self) -> ScrollDirection {
        match self {
            ScrollDir::Up => ScrollDirection::Up,
            ScrollDir::Down => ScrollDirection::Down,
            ScrollDir::Left => ScrollDirection::Left,
            ScrollDir::Right => ScrollDirection::Right,
        }
    }
}

#[derive(Debug, Clone, PartialEq, Serialize)]
#[serde(rename_all = "camelCase")]
pub struct TargetSpec {
    pub text: String,
    #[serde(skip_serializing_if = "Option::is_none")]
    pub role: Option<String>,
}

impl TargetSpec {
    pub fn describe(&self) -> String {
        match self.role.as_deref() {
            Some(role) if !self.text.is_empty() => format!("the {role} \"{}\"", self.text),
            Some(role) => format!("the {role}"),
            None if !self.text.is_empty() => format!("\"{}\"", self.text),
            None => "the target".to_string(),
        }
    }
}

#[derive(Debug, Clone, PartialEq, Serialize)]
#[serde(tag = "kind", rename_all = "snake_case")]
pub enum StepAction {
    Launch {
        app: String,
    },
    OpenUrl {
        url: String,
    },
    SwitchWindow {
        target: String,
    },
    Click {
        target: TargetSpec,
    },
    DoubleClick {
        target: TargetSpec,
    },
    RightClick {
        target: TargetSpec,
    },
    Type {
        text: String,
        #[serde(skip_serializing_if = "Option::is_none")]
        target: Option<TargetSpec>,
    },
    Key {
        combo: String,
    },
    Scroll {
        direction: ScrollDir,
        amount: i32,
        #[serde(skip_serializing_if = "Option::is_none")]
        target: Option<TargetSpec>,
    },
    Drag {
        from: TargetSpec,
        to: TargetSpec,
    },
    Wait {
        ms: u64,
    },
    WaitFor {
        target: TargetSpec,
        timeout_ms: u64,
    },
    Goal {
        text: String,
        values: Vec<String>,
    },
}

#[derive(Debug, Clone, Serialize)]
#[serde(rename_all = "camelCase")]
pub struct TaskStep {
    pub raw: String,
    pub action: StepAction,
}

#[derive(Debug, Clone, Serialize)]
#[serde(rename_all = "camelCase")]
pub struct TaskPlan {
    pub goal: String,
    pub steps: Vec<TaskStep>,
}
