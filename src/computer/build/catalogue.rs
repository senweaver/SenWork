// SPDX-License-Identifier: MIT
// Copyright (c) 2025-2026 SenWeaver
// Licensed under the MIT License.

use serde::Serialize;

#[derive(Debug, Clone, Copy, PartialEq, Eq)]
pub enum Architecture {
    SenAgent,
    Generic,
}

impl Architecture {
    pub fn parse(id: &str) -> Option<Self> {
        match id {
            "sen-agent" => Some(Architecture::SenAgent),
            "generic" | "agent-skill" => Some(Architecture::Generic),
            _ => None,
        }
    }

    pub fn id(self) -> &'static str {
        match self {
            Architecture::SenAgent => "sen-agent",
            Architecture::Generic => "generic",
        }
    }

    pub fn label(self) -> &'static str {
        match self {
            Architecture::SenAgent => "Sen agent",
            Architecture::Generic => "Portable agent skill",
        }
    }

    pub fn supports_automation(self) -> bool {
        matches!(self, Architecture::SenAgent)
    }
}

#[derive(Debug, Clone, Serialize)]
pub struct ArchitectureTarget {
    pub architecture: String,
    pub label: String,
    pub kind: String,
    pub placements: Vec<String>,
}

pub fn build_targets() -> Vec<ArchitectureTarget> {
    vec![
        ArchitectureTarget {
            architecture: "sen-agent".to_string(),
            label: "Sen skill".to_string(),
            kind: "skill".to_string(),
            placements: vec!["install".to_string(), "export".to_string()],
        },
        ArchitectureTarget {
            architecture: "sen-agent".to_string(),
            label: "Sen automation".to_string(),
            kind: "automation".to_string(),
            placements: vec!["install".to_string(), "export".to_string()],
        },
        ArchitectureTarget {
            architecture: "generic".to_string(),
            label: "Portable skill".to_string(),
            kind: "skill".to_string(),
            placements: vec!["export".to_string()],
        },
    ]
}
