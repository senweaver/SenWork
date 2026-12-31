// SPDX-License-Identifier: MIT
// Copyright (c) 2025-2026 SenWeaver
// Licensed under the MIT License.

pub mod client;
pub mod protocol;
pub mod questions;
pub mod settings;

pub use client::{DecisionClient, DecisionError, DecisionOutcome, ServiceHealth};
pub use protocol::{Answer, ChoiceAnswer, ChoiceOption, DecisionRequest, Question, QuestionKind};
pub use settings::{load_settings, save_settings, DecisionSettings, ScreenshotMode};
