// SPDX-License-Identifier: MIT
// Copyright (c) 2025-2026 SenWeaver
// Licensed under the MIT License.

pub mod store;
pub mod types;

use std::path::PathBuf;
use std::sync::OnceLock;

use regex::Regex;

pub use store::{avatar_mime, valid_id, walk_files, ExpertStore};
pub use types::{
    BundledSkill, Expert, ExpertDetail, ExpertInput, ExpertKind, ExpertManifest, ExpertSource,
    ExpertSummary, LocalizedText, MemberInput, MemberManifest, MemberPrompt, CATEGORIES,
};

const MAX_INLINE_SKILL_CHARS: usize = 36_000;
const MAX_MENTIONED_EXPERTS: usize = 2;

pub fn experts_root() -> PathBuf {
    crate::config::schema::resolved_sen_dir_sync().join("experts")
}

pub fn global() -> &'static ExpertStore {
    static STORE: OnceLock<ExpertStore> = OnceLock::new();
    STORE.get_or_init(|| ExpertStore::new(experts_root()))
}

pub fn session_expert() -> Option<Expert> {
    let id = crate::agent::scene::current_binding().expert_id.or_else(|| {
        crate::agent::scene::current_project().and_then(|project| project.default_expert_id)
    })?;
    global().get(&id)
}

pub fn prompt_section(expert: &Expert) -> String {
    let manifest = &expert.manifest;
    let mut out = format!("\n\n## Active expert: {}", manifest.name.bilingual());
    if !manifest.profession.is_empty() {
        out.push_str(&format!(" — {}", manifest.profession.bilingual()));
    }
    out.push_str(
        "\n\nThe user chose this expert for the conversation. Act as the expert described below \
         in every turn: follow its working method, quality bar and tone, and reply in the user's \
         language.\n\n",
    );
    out.push_str(expert.prompt.trim());
    if expert.is_team() {
        out.push_str(
            "\n\n### Your team\nYou lead this expert team. Split substantial requests into \
             sub-tasks for the right members and run them with `spawn_workers`: set \
             `expert_member` on each task to the member id so the worker takes on that member's \
             role, and use isolation \"shared\" unless members must edit code in parallel. Review \
             every result, resolve conflicts and deliver one integrated answer. Handle small \
             requests yourself without dispatching.\n",
        );
        for member in &manifest.members {
            out.push_str(&format!(
                "- `{}` {} — {}\n",
                member.id,
                member.name.bilingual(),
                member.role.bilingual()
            ));
        }
    }
    if !manifest.skills.is_empty() {
        out.push_str(&format!(
            "\n### Expert skills\nLoad these skills with `read_skill` before work that matches \
             them: {}.\n",
            manifest.skills.join(", ")
        ));
    }
    let mut budget = MAX_INLINE_SKILL_CHARS;
    for skill in &expert.bundled_skills {
        if skill.body.trim().is_empty() || budget == 0 {
            continue;
        }
        let body: String = skill.body.chars().take(budget).collect();
        budget = budget.saturating_sub(body.chars().count());
        out.push_str(&format!("\n### Skill: {}\n{}\n", skill.name, body.trim()));
    }
    if !manifest.tools.is_empty() {
        let tools: Vec<String> = manifest.tools.iter().map(|tool| format!("`{tool}`")).collect();
        out.push_str(&format!("\n### Preferred tools\n{}\n", tools.join(", ")));
    }
    out
}

pub fn member_context(member_id: &str) -> Option<(String, String)> {
    let expert = session_expert()?;
    if !expert.is_team() {
        return None;
    }
    let member_id = member_id.trim().to_ascii_lowercase();
    let member = expert
        .manifest
        .members
        .iter()
        .find(|member| member.id == member_id)?;
    let title = member.name.bilingual();
    let role = member.role.bilingual();
    let persona = expert.member_prompt(&member.id).unwrap_or_default().trim().to_string();
    let mut context = format!(
        "You are {title}, {role}, a member of the expert team \"{}\". Stay in this role, complete \
         the task the team lead assigned and return a self-contained result the lead can merge \
         directly. Reply in the user's language.",
        expert.manifest.name.bilingual()
    );
    if !persona.is_empty() {
        context.push_str("\n\n");
        context.push_str(&persona);
    }
    Some((title, context))
}

fn mention_pattern() -> &'static Regex {
    static PATTERN: OnceLock<Regex> = OnceLock::new();
    PATTERN.get_or_init(|| {
        Regex::new(r"@\[([^\]\n]{1,80})\]\(expert:([a-z0-9][a-z0-9-]{0,63})\)")
            .expect("expert mention regex must compile")
    })
}

pub fn mentioned_ids(text: &str) -> Vec<String> {
    let mut ids: Vec<String> = Vec::new();
    for captures in mention_pattern().captures_iter(text) {
        if let Some(id) = captures.get(2).map(|m| m.as_str().to_string()) {
            if !ids.contains(&id) {
                ids.push(id);
            }
        }
        if ids.len() >= MAX_MENTIONED_EXPERTS {
            break;
        }
    }
    ids
}

pub fn mention_context(user_message: &str) -> String {
    let active = session_expert().map(|expert| expert.manifest.id);
    let mut out = String::new();
    for id in mentioned_ids(user_message) {
        if active.as_deref() == Some(id.as_str()) {
            continue;
        }
        let Some(expert) = global().get(&id) else {
            continue;
        };
        out.push_str(&format!(
            "[MENTIONED EXPERT - the user called on {} for this request. Answer this turn from \
             that expert's perspective and expertise, label the part written as that expert, \
             then return to the conversation's normal role.]",
            expert.manifest.name.bilingual()
        ));
        out.push_str(&prompt_section(&expert));
        out.push_str("\n\n");
    }
    out.trim_end().to_string()
}
