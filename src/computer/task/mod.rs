// SPDX-License-Identifier: MIT
// Copyright (c) 2025-2026 SenWeaver
// Licensed under the MIT License.

pub mod attachments;
pub mod parse;
pub mod step;

pub use attachments::{parse_attachments, NormalizedAttachments};
pub use parse::{parse_clause, parse_key_phrase, parse_task, substitute_values, target_spec};
pub use step::{ScrollDir, StepAction, TargetSpec, TaskPlan, TaskStep};
