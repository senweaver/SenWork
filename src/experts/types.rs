// SPDX-License-Identifier: MIT
// Copyright (c) 2025-2026 SenWeaver
// Licensed under the MIT License.

use std::path::PathBuf;

use serde::{Deserialize, Serialize};

pub const SCHEMA_VERSION: u32 = 1;
pub const MANIFEST_FILE: &str = "expert.json";
pub const AGENTS_DIR: &str = "agents";
pub const SKILLS_DIR: &str = "skills";
pub const MAIN_PROMPT: &str = "main";
pub const LEAD_PROMPT: &str = "lead";
pub const AVATAR_STEM: &str = "avatar";
pub const MAX_PROMPT_CHARS: usize = 60_000;
pub const MAX_MEMBERS: usize = 8;

pub const CATEGORIES: [&str; 8] = [
    "office",
    "writing",
    "data",
    "coding",
    "marketing",
    "education",
    "finance",
    "design",
];

#[derive(Debug, Clone, Default, PartialEq, Eq, Serialize, Deserialize)]
#[serde(default)]
pub struct LocalizedText {
    pub zh: String,
    pub en: String,
}

impl LocalizedText {
    pub fn is_empty(&self) -> bool {
        self.zh.trim().is_empty() && self.en.trim().is_empty()
    }

    pub fn primary(&self) -> &str {
        if self.en.trim().is_empty() {
            self.zh.trim()
        } else {
            self.en.trim()
        }
    }

    pub fn bilingual(&self) -> String {
        let en = self.en.trim();
        let zh = self.zh.trim();
        match (en.is_empty(), zh.is_empty()) {
            (false, false) if en != zh => format!("{en} / {zh}"),
            (false, _) => en.to_string(),
            (true, false) => zh.to_string(),
            (true, true) => String::new(),
        }
    }

    pub fn normalized(self, max_chars: usize) -> Self {
        let clip = |value: &str| -> String { value.trim().chars().take(max_chars).collect() };
        Self {
            zh: clip(&self.zh),
            en: clip(&self.en),
        }
    }
}

#[derive(Debug, Clone, Copy, Default, PartialEq, Eq, Serialize, Deserialize)]
#[serde(rename_all = "lowercase")]
pub enum ExpertKind {
    #[default]
    Single,
    Team,
}

#[derive(Debug, Clone, Default, Serialize, Deserialize)]
#[serde(rename_all = "camelCase", default)]
pub struct MemberManifest {
    pub id: String,
    pub name: LocalizedText,
    pub role: LocalizedText,
}

#[derive(Debug, Clone, Serialize, Deserialize)]
#[serde(rename_all = "camelCase", default)]
pub struct ExpertManifest {
    pub schema_version: u32,
    pub id: String,
    pub version: String,
    pub author: String,
    pub kind: ExpertKind,
    pub name: LocalizedText,
    pub profession: LocalizedText,
    pub description: LocalizedText,
    pub avatar: Option<String>,
    pub icon: String,
    pub color: String,
    pub category: String,
    pub tags: Vec<LocalizedText>,
    pub quick_prompts: Vec<LocalizedText>,
    pub greeting: LocalizedText,
    pub skills: Vec<String>,
    pub knowledge_base_ids: Vec<String>,
    pub model: Option<String>,
    pub tools: Vec<String>,
    pub scenes: Vec<String>,
    pub members: Vec<MemberManifest>,
    pub created_at: i64,
    pub updated_at: i64,
}

impl Default for ExpertManifest {
    fn default() -> Self {
        Self {
            schema_version: SCHEMA_VERSION,
            id: String::new(),
            version: "1.0.0".to_string(),
            author: String::new(),
            kind: ExpertKind::Single,
            name: LocalizedText::default(),
            profession: LocalizedText::default(),
            description: LocalizedText::default(),
            avatar: None,
            icon: "sparkles".to_string(),
            color: "#6366F1".to_string(),
            category: "office".to_string(),
            tags: Vec::new(),
            quick_prompts: Vec::new(),
            greeting: LocalizedText::default(),
            skills: Vec::new(),
            knowledge_base_ids: Vec::new(),
            model: None,
            tools: Vec::new(),
            scenes: Vec::new(),
            members: Vec::new(),
            created_at: 0,
            updated_at: 0,
        }
    }
}

#[derive(Debug, Clone, Copy, PartialEq, Eq, Serialize, Deserialize)]
#[serde(rename_all = "lowercase")]
pub enum ExpertSource {
    Builtin,
    User,
}

#[derive(Debug, Clone, Serialize)]
#[serde(rename_all = "camelCase")]
pub struct BundledSkill {
    pub name: String,
    pub description: String,
    #[serde(skip)]
    pub body: String,
}

#[derive(Debug, Clone, Serialize)]
#[serde(rename_all = "camelCase")]
pub struct MemberPrompt {
    pub id: String,
    pub prompt: String,
}

#[derive(Debug, Clone)]
pub struct Expert {
    pub manifest: ExpertManifest,
    pub source: ExpertSource,
    pub dir: Option<PathBuf>,
    pub prompt: String,
    pub member_prompts: Vec<MemberPrompt>,
    pub bundled_skills: Vec<BundledSkill>,
}

impl Expert {
    pub fn is_team(&self) -> bool {
        self.manifest.kind == ExpertKind::Team && !self.manifest.members.is_empty()
    }

    pub fn member_prompt(&self, member_id: &str) -> Option<&str> {
        self.member_prompts
            .iter()
            .find(|member| member.id == member_id)
            .map(|member| member.prompt.as_str())
    }

    pub fn avatar_path(&self) -> Option<PathBuf> {
        let dir = self.dir.as_ref()?;
        let file = self.manifest.avatar.as_deref()?;
        let path = dir.join(file);
        path.is_file().then_some(path)
    }

    pub fn summary(&self) -> ExpertSummary {
        ExpertSummary {
            manifest: self.manifest.clone(),
            source: self.source,
            editable: self.source == ExpertSource::User,
            has_avatar: self.avatar_path().is_some(),
            bundled_skills: self.bundled_skills.clone(),
        }
    }

    pub fn detail(&self) -> ExpertDetail {
        ExpertDetail {
            summary: self.summary(),
            prompt: self.prompt.clone(),
            member_prompts: self.member_prompts.clone(),
        }
    }
}

#[derive(Debug, Clone, Serialize)]
#[serde(rename_all = "camelCase")]
pub struct ExpertSummary {
    #[serde(flatten)]
    pub manifest: ExpertManifest,
    pub source: ExpertSource,
    pub editable: bool,
    pub has_avatar: bool,
    pub bundled_skills: Vec<BundledSkill>,
}

#[derive(Debug, Clone, Serialize)]
#[serde(rename_all = "camelCase")]
pub struct ExpertDetail {
    #[serde(flatten)]
    pub summary: ExpertSummary,
    pub prompt: String,
    pub member_prompts: Vec<MemberPrompt>,
}

#[derive(Debug, Clone, Default, Deserialize)]
#[serde(rename_all = "camelCase", default)]
pub struct MemberInput {
    pub id: String,
    pub name: LocalizedText,
    pub role: LocalizedText,
    pub prompt: String,
}

#[derive(Debug, Clone, Default, Deserialize)]
#[serde(rename_all = "camelCase", default)]
pub struct ExpertInput {
    pub id: Option<String>,
    pub version: Option<String>,
    pub author: Option<String>,
    pub kind: Option<ExpertKind>,
    pub name: Option<LocalizedText>,
    pub profession: Option<LocalizedText>,
    pub description: Option<LocalizedText>,
    pub icon: Option<String>,
    pub color: Option<String>,
    pub category: Option<String>,
    pub tags: Option<Vec<LocalizedText>>,
    pub quick_prompts: Option<Vec<LocalizedText>>,
    pub greeting: Option<LocalizedText>,
    pub skills: Option<Vec<String>>,
    pub knowledge_base_ids: Option<Vec<String>>,
    pub model: Option<String>,
    pub clear_model: Option<bool>,
    pub tools: Option<Vec<String>>,
    pub scenes: Option<Vec<String>>,
    pub prompt: Option<String>,
    pub members: Option<Vec<MemberInput>>,
}
