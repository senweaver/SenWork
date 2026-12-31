// SPDX-License-Identifier: MIT
// Copyright (c) 2025-2026 SenWeaver
// Licensed under the MIT License.

use std::sync::LazyLock;

pub const MAX_CURATOR_NUDGES: usize = 4;

pub const HARD_CURATOR_NUDGE_LIMIT: usize = 12;

static NUDGE_MESSAGE: LazyLock<String> = LazyLock::new(|| {
    format!(
        "[Curator-Mode Enforcement] You ended the response while the Curator document is still \
         open and undelivered. Your next message must do one of the following:\n\
         (a) continue the work with Curator tools (the collectors, `workspace_deep_search`, \
         `file_read` / `file_write` inside the document directory);\n\
         (b) deliver: write the complete `final.md` and `impl_blueprint.md` into the document \
         directory, then call `exit_curator_mode()`;\n\
         (c) call `ask_question` when a decision from the user is required to continue;\n\
         (d) call `exit_curator_mode(abandon=true)` when the user asked to stop or drop the \
         document.\n\n\
         Exit gates checked by `exit_curator_mode`:\n{}",
        crate::agent::mode::curator_contract::gate_summary()
    )
});

const NUDGE_STRONG: &str = "[Curator-Mode Enforcement  -  final reminder] The Curator document is \
still open after several reminders. If `final.md` and `impl_blueprint.md` are written, call \
`exit_curator_mode()` now; a rejected call lists exactly what is missing. If the document should \
be dropped, call `exit_curator_mode(abandon=true)`. Do not answer with free-form text only.";

#[derive(Debug, Default, Clone, Copy)]
pub struct CuratorModeNudgeState {
    pub exit_curator_mode_called: bool,
    pub nudge_count: usize,
    pub stop_without_exit: usize,
}

impl CuratorModeNudgeState {
    pub fn new() -> Self {
        Self::default()
    }

    pub fn note_exit_curator_mode_success(&mut self) {
        self.exit_curator_mode_called = true;
    }

    pub fn note_stop_without_exit(&mut self) {
        self.stop_without_exit = self.stop_without_exit.saturating_add(1);
        self.nudge_count = self.nudge_count.saturating_add(1);
    }
}

pub fn detect_curator_mode_active(document_open: bool) -> bool {
    document_open
        && matches!(
            crate::agent::coding_mode::active_coding_mode(),
            crate::agent::coding_mode::CodingMode::Curator
        )
}

#[derive(Debug, Clone, Copy, PartialEq, Eq)]
pub enum CuratorModeExitDecision {
    Allow,
    InjectNudge,
}

pub fn evaluate_curator_mode_exit(
    in_curator_mode: bool,
    state: &CuratorModeNudgeState,
    awaiting_user_input: bool,
) -> CuratorModeExitDecision {
    if awaiting_user_input {
        return CuratorModeExitDecision::Allow;
    }
    if !in_curator_mode || state.exit_curator_mode_called {
        return CuratorModeExitDecision::Allow;
    }
    if state.stop_without_exit >= HARD_CURATOR_NUDGE_LIMIT {
        tracing::error!(
            target: "agent.curator_mode",
            nudge_count = state.nudge_count,
            stop_without_exit = state.stop_without_exit,
            "Curator mode: model ended its turn without exit_curator_mode past the hard \
             live-lock limit; stopping nudges (provider/model is not honoring exit_curator_mode)"
        );
        return CuratorModeExitDecision::Allow;
    }
    if state.nudge_count >= MAX_CURATOR_NUDGES {
        tracing::warn!(
            target: "agent.curator_mode",
            nudge_count = state.nudge_count,
            "Curator mode still nudging beyond soft cap; check provider/model conformance"
        );
    }
    CuratorModeExitDecision::InjectNudge
}

pub fn nudge_message(state: &CuratorModeNudgeState) -> &'static str {
    if state.nudge_count >= MAX_CURATOR_NUDGES {
        NUDGE_STRONG
    } else {
        NUDGE_MESSAGE.as_str()
    }
}
