// SPDX-License-Identifier: MIT
// Copyright (c) 2025-2026 SenWeaver
// Licensed under the MIT License.

pub mod activity;
pub mod build;
pub mod capture;
pub mod coordinates;
pub mod decision;
pub mod describe;
pub mod dpi;
pub mod executor;
pub mod frames;
pub mod input;
pub mod narration;
pub mod perception;
pub mod recorder;
pub mod run;
pub mod sensitive;
pub mod session;
pub mod task;
pub mod timeline;
pub mod voice;

pub use run::{ComputerEvent, ComputerStepEvent, RunParams, RunStatus, UserMessage};
pub use session::{ComputerRunRegistry, run_registry};
