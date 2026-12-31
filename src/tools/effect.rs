// SPDX-License-Identifier: MIT
// Copyright (c) 2025-2026 SenWeaver
// Licensed under the MIT License.

use std::collections::HashMap;
use std::sync::LazyLock;

use parking_lot::RwLock;
use serde::{Deserialize, Serialize};

use super::traits::Tool;

#[derive(Debug, Clone, Copy, PartialEq, Eq, Hash, Serialize, Deserialize)]
#[serde(rename_all = "snake_case")]
pub enum ToolEffect {
    ReadOnly,
    ReadsLiveState,
    UpdatesSession,
    External,
    RunsAgents,
    WritesFiles,
    ExecutesCommands,
}

impl ToolEffect {
    pub fn is_read_only(self) -> bool {
        matches!(self, Self::ReadOnly | Self::ReadsLiveState)
    }

    pub fn is_repeatable_read(self) -> bool {
        matches!(self, Self::ReadOnly)
    }

    pub fn reads_live_state(self) -> bool {
        matches!(self, Self::ReadsLiveState)
    }

    pub fn updates_session(self) -> bool {
        matches!(self, Self::UpdatesSession)
    }

    pub fn is_non_mutating(self) -> bool {
        matches!(
            self,
            Self::ReadOnly | Self::ReadsLiveState | Self::UpdatesSession
        )
    }

    pub fn writes_files(self) -> bool {
        matches!(self, Self::WritesFiles)
    }

    pub fn executes_commands(self) -> bool {
        matches!(self, Self::ExecutesCommands)
    }

    pub fn runs_agents(self) -> bool {
        matches!(self, Self::RunsAgents)
    }

    pub fn mutates_workspace(self) -> bool {
        matches!(self, Self::WritesFiles | Self::ExecutesCommands)
    }

    pub fn may_change_workspace(self) -> bool {
        matches!(
            self,
            Self::WritesFiles | Self::ExecutesCommands | Self::RunsAgents
        )
    }

    pub fn as_str(self) -> &'static str {
        match self {
            Self::ReadOnly => "read_only",
            Self::ReadsLiveState => "reads_live_state",
            Self::UpdatesSession => "updates_session",
            Self::External => "external",
            Self::RunsAgents => "runs_agents",
            Self::WritesFiles => "writes_files",
            Self::ExecutesCommands => "executes_commands",
        }
    }

    fn rank(self) -> u8 {
        match self {
            Self::ReadOnly => 0,
            Self::ReadsLiveState => 1,
            Self::UpdatesSession => 2,
            Self::External => 3,
            Self::RunsAgents => 4,
            Self::WritesFiles => 5,
            Self::ExecutesCommands => 6,
        }
    }
}

static REGISTRY: LazyLock<RwLock<HashMap<String, ToolEffect>>> =
    LazyLock::new(|| RwLock::new(HashMap::new()));

pub fn record_tool_effect(name: &str, effect: ToolEffect) {
    if name.is_empty() {
        return;
    }
    {
        let map = REGISTRY.read();
        if let Some(existing) = map.get(name) {
            if existing.rank() >= effect.rank() {
                return;
            }
        }
    }
    let mut map = REGISTRY.write();
    let slot = map.entry(name.to_string()).or_insert(effect);
    if slot.rank() < effect.rank() {
        *slot = effect;
    }
}

pub fn record_tool_effects<'a, I>(tools: I)
where
    I: IntoIterator<Item = &'a dyn Tool>,
{
    for tool in tools {
        record_tool_effect(tool.name(), tool.effect());
    }
}

pub fn tool_effect(name: &str) -> ToolEffect {
    let canonical = crate::agent::tool_authorizer::canonical_tool_name(name);
    let map = REGISTRY.read();
    map.get(canonical)
        .or_else(|| map.get(name))
        .copied()
        .unwrap_or(ToolEffect::External)
}

pub fn is_registered(name: &str) -> bool {
    let canonical = crate::agent::tool_authorizer::canonical_tool_name(name);
    let map = REGISTRY.read();
    map.contains_key(canonical) || map.contains_key(name)
}

pub fn is_read_only_tool(name: &str) -> bool {
    tool_effect(name).is_read_only()
}

pub fn is_repeatable_read(name: &str) -> bool {
    tool_effect(name).is_repeatable_read()
}

pub fn reads_live_state(name: &str) -> bool {
    tool_effect(name).reads_live_state()
}

pub fn is_non_mutating(name: &str) -> bool {
    tool_effect(name).is_non_mutating()
}

pub fn writes_files(name: &str) -> bool {
    tool_effect(name).writes_files()
}

pub fn executes_commands(name: &str) -> bool {
    tool_effect(name).executes_commands()
}

pub fn mutates_workspace(name: &str) -> bool {
    tool_effect(name).mutates_workspace()
}

pub fn may_change_workspace(name: &str) -> bool {
    tool_effect(name).may_change_workspace()
}
