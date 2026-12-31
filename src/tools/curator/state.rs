// SPDX-License-Identifier: MIT
// Copyright (c) 2025-2026 SenWeaver
// Licensed under the MIT License.

use parking_lot::RwLock;
use serde::{Deserialize, Serialize};
use std::collections::{HashMap, HashSet};
use std::path::{Path, PathBuf};
use std::sync::{Arc, LazyLock};

#[derive(Debug, Clone, Copy, Serialize, Deserialize, PartialEq, Eq, Default)]
#[serde(rename_all = "snake_case")]
pub enum CuratorTemplateKind {
    #[default]
    PaperImrad,
    PaperApa,
    PaperMla,
    PaperChicago,
    PaperGb7714,
    SolutionFunctional,
    SolutionGb8567_2006,
    SolutionGb8567_1988,
    SolutionIeee830,
    SolutionIso29148,
    SolutionIso42010,
    SolutionIeee1016,
    SolutionIso12207,
    TechReport,
}

impl CuratorTemplateKind {
    pub fn from_str_loose(raw: &str) -> Self {
        let key = raw.trim().to_ascii_lowercase().replace('-', "_");
        match key.as_str() {
            "paper" | "paper_imrad" | "imrad" => Self::PaperImrad,
            "paper_apa" | "apa" | "apa7" | "apa_7" => Self::PaperApa,
            "paper_mla" | "mla" | "mla9" | "mla_9" => Self::PaperMla,
            "paper_chicago" | "chicago" | "cms" => Self::PaperChicago,
            "paper_gb7714" | "gb7714" | "gbt7714" | "gb_t_7714" | "guobiao" => {
                Self::PaperGb7714
            }
            "solution" | "solution_functional" | "functional" => Self::SolutionFunctional,
            "solution_gb8567_2006"
            | "gb8567_2006"
            | "gbt8567"
            | "gb_t_8567"
            | "gb_t_8567_2006" => Self::SolutionGb8567_2006,
            "solution_gb8567_1988" | "gb8567_1988" | "gb_t_8567_1988" => {
                Self::SolutionGb8567_1988
            }
            "solution_ieee830" | "ieee830" | "ieee_830" | "srs" => Self::SolutionIeee830,
            "solution_iso29148" | "iso29148" | "iso_29148" | "ieee_29148" => {
                Self::SolutionIso29148
            }
            "solution_iso42010" | "iso42010" | "iso_42010" | "ieee_42010" | "sad" => {
                Self::SolutionIso42010
            }
            "solution_ieee1016" | "ieee1016" | "ieee_1016" | "sdd" => Self::SolutionIeee1016,
            "solution_iso12207" | "iso12207" | "iso_12207" | "ieee_12207" | "lcm" => {
                Self::SolutionIso12207
            }
            "tech_report" | "techreport" | "report" | "tr" => Self::TechReport,
            _ => Self::PaperImrad,
        }
    }

    pub fn from_str_strict(raw: &str) -> Option<Self> {
        let key = raw.trim().to_ascii_lowercase().replace('-', "_");
        match key.as_str() {
            "paper" | "paper_imrad" | "imrad" => Some(Self::PaperImrad),
            "paper_apa" | "apa" | "apa7" | "apa_7" => Some(Self::PaperApa),
            "paper_mla" | "mla" | "mla9" | "mla_9" => Some(Self::PaperMla),
            "paper_chicago" | "chicago" | "cms" => Some(Self::PaperChicago),
            "paper_gb7714" | "gb7714" | "gbt7714" | "gb_t_7714" | "guobiao" => {
                Some(Self::PaperGb7714)
            }
            "solution" | "solution_functional" | "functional" => Some(Self::SolutionFunctional),
            "solution_gb8567_2006"
            | "gb8567_2006"
            | "gbt8567"
            | "gb_t_8567"
            | "gb_t_8567_2006" => Some(Self::SolutionGb8567_2006),
            "solution_gb8567_1988" | "gb8567_1988" | "gb_t_8567_1988" => {
                Some(Self::SolutionGb8567_1988)
            }
            "solution_ieee830" | "ieee830" | "ieee_830" | "srs" => Some(Self::SolutionIeee830),
            "solution_iso29148" | "iso29148" | "iso_29148" | "ieee_29148" => {
                Some(Self::SolutionIso29148)
            }
            "solution_iso42010" | "iso42010" | "iso_42010" | "ieee_42010" | "sad" => {
                Some(Self::SolutionIso42010)
            }
            "solution_ieee1016" | "ieee1016" | "ieee_1016" | "sdd" => Some(Self::SolutionIeee1016),
            "solution_iso12207" | "iso12207" | "iso_12207" | "ieee_12207" | "lcm" => {
                Some(Self::SolutionIso12207)
            }
            "tech_report" | "techreport" | "report" | "tr" => Some(Self::TechReport),
            _ => None,
        }
    }

    pub fn label(&self) -> &'static str {
        match self {
            Self::PaperImrad => "paper_imrad",
            Self::PaperApa => "paper_apa",
            Self::PaperMla => "paper_mla",
            Self::PaperChicago => "paper_chicago",
            Self::PaperGb7714 => "paper_gb7714",
            Self::SolutionFunctional => "solution_functional",
            Self::SolutionGb8567_2006 => "solution_gb8567_2006",
            Self::SolutionGb8567_1988 => "solution_gb8567_1988",
            Self::SolutionIeee830 => "solution_ieee830",
            Self::SolutionIso29148 => "solution_iso29148",
            Self::SolutionIso42010 => "solution_iso42010",
            Self::SolutionIeee1016 => "solution_ieee1016",
            Self::SolutionIso12207 => "solution_iso12207",
            Self::TechReport => "tech_report",
        }
    }

    pub fn is_paper(&self) -> bool {
        matches!(
            self,
            Self::PaperImrad
                | Self::PaperApa
                | Self::PaperMla
                | Self::PaperChicago
                | Self::PaperGb7714
        )
    }

    pub fn is_solution(&self) -> bool {
        matches!(
            self,
            Self::SolutionFunctional
                | Self::SolutionGb8567_2006
                | Self::SolutionGb8567_1988
                | Self::SolutionIeee830
                | Self::SolutionIso29148
                | Self::SolutionIso42010
                | Self::SolutionIeee1016
                | Self::SolutionIso12207
        )
    }

    pub fn enum_values() -> &'static [&'static str] {
        &[
            "paper_imrad",
            "paper_apa",
            "paper_mla",
            "paper_chicago",
            "paper_gb7714",
            "solution_functional",
            "solution_gb8567_2006",
            "solution_gb8567_1988",
            "solution_ieee830",
            "solution_iso29148",
            "solution_iso42010",
            "solution_ieee1016",
            "solution_iso12207",
            "tech_report",
            "paper",
            "solution",
        ]
    }
}

pub const SESSION_FILE: &str = "session.json";

#[derive(Debug, Clone, Serialize, Deserialize)]
pub struct CuratorActive {
    pub slug: String,
    pub intent: String,
    pub template: CuratorTemplateKind,
    #[serde(default)]
    pub template_id: String,
    #[serde(skip)]
    pub root_dir: PathBuf,
    pub started_at: String,
    #[serde(default)]
    pub session_id: String,
    #[serde(default)]
    pub draft_seed_hash: String,
    #[serde(default)]
    pub delivered_at: Option<String>,
    #[serde(default)]
    pub closed_at: Option<String>,
}

impl CuratorActive {
    pub fn is_delivered(&self) -> bool {
        self.delivered_at.is_some()
    }

    pub fn template_label(&self) -> &str {
        if self.template_id.trim().is_empty() {
            self.template.label()
        } else {
            self.template_id.as_str()
        }
    }

    pub fn persist(&self) -> std::io::Result<()> {
        let bytes = serde_json::to_vec_pretty(self).map_err(std::io::Error::other)?;
        crate::util::atomic_write(&self.root_dir.join(SESSION_FILE), &bytes)
    }

    pub fn load(root_dir: &Path) -> Option<Self> {
        let raw = std::fs::read(root_dir.join(SESSION_FILE)).ok()?;
        let mut session: Self = serde_json::from_slice(&raw).ok()?;
        session.root_dir = root_dir.to_path_buf();
        Some(session)
    }
}

pub fn session_key() -> String {
    crate::session::current_session_context()
        .map(|c| c.session_id)
        .filter(|id| !id.trim().is_empty())
        .unwrap_or_else(|| "default".to_string())
}

#[derive(Clone, Default)]
pub struct CuratorState {
    sessions: Arc<RwLock<HashMap<String, CuratorActive>>>,
    enforced: Arc<RwLock<HashSet<String>>>,
}

impl CuratorState {
    pub fn new() -> Self {
        Self::default()
    }

    pub fn get(&self) -> Option<CuratorActive> {
        self.sessions.read().get(&session_key()).cloned()
    }

    pub fn set(&self, active: CuratorActive) {
        let key = if active.session_id.trim().is_empty() {
            session_key()
        } else {
            active.session_id.clone()
        };
        self.sessions.write().insert(key, active);
    }

    pub fn clear(&self) {
        let key = session_key();
        self.sessions.write().remove(&key);
        self.enforced.write().remove(&key);
    }

    pub fn resolve(&self, key: &str, curators_base: &Path) -> Option<CuratorActive> {
        let cached = self.sessions.read().get(key).cloned();
        if let Some(session) = cached {
            if session.root_dir.is_dir() {
                return Some(session);
            }
            self.sessions.write().remove(key);
        }
        let restored = latest_session_on_disk(key, curators_base)?;
        self.sessions
            .write()
            .insert(key.to_string(), restored.clone());
        Some(restored)
    }

    pub fn enforcement_active(&self) -> bool {
        self.enforced.read().contains(&session_key())
    }

    pub fn set_enforcement(&self, on: bool) {
        let key = session_key();
        if on {
            self.enforced.write().insert(key);
        } else {
            self.enforced.write().remove(&key);
        }
    }

    pub fn release_session(&self, session_id: &str) {
        self.enforced.write().remove(session_id);
    }

    pub fn forget_session(&self, session_id: &str) {
        self.sessions.write().remove(session_id);
        self.enforced.write().remove(session_id);
    }
}

fn latest_session_on_disk(key: &str, curators_base: &Path) -> Option<CuratorActive> {
    let mut best: Option<(std::time::SystemTime, CuratorActive)> = None;
    for entry in std::fs::read_dir(curators_base).ok()?.flatten() {
        let dir = entry.path();
        if !dir.is_dir() {
            continue;
        }
        let Some(session) = CuratorActive::load(&dir) else {
            continue;
        };
        if session.session_id != key || session.closed_at.is_some() {
            continue;
        }
        let modified = std::fs::metadata(dir.join(SESSION_FILE))
            .and_then(|meta| meta.modified())
            .unwrap_or(std::time::UNIX_EPOCH);
        if best.as_ref().is_none_or(|(seen, _)| modified > *seen) {
            best = Some((modified, session));
        }
    }
    best.map(|(_, session)| session)
}

static SHARED_STATE: LazyLock<CuratorState> = LazyLock::new(CuratorState::new);

pub fn shared_curator_state() -> CuratorState {
    SHARED_STATE.clone()
}
