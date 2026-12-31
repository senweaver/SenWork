// SPDX-License-Identifier: MIT
// Copyright (c) 2025-2026 SenWeaver
// Licensed under the MIT License.

use std::collections::HashSet;
use std::path::{Component, Path, PathBuf};
use std::sync::OnceLock;

use anyhow::{bail, Context};
use include_dir::{include_dir, Dir};
use parking_lot::Mutex;

use super::types::{
    BundledSkill, Expert, ExpertInput, ExpertKind, ExpertManifest, ExpertSource, ExpertSummary,
    LocalizedText, MemberInput, MemberManifest, MemberPrompt, AGENTS_DIR, AVATAR_STEM,
    CATEGORIES, LEAD_PROMPT, MAIN_PROMPT, MANIFEST_FILE, MAX_MEMBERS, MAX_PROMPT_CHARS,
    SCHEMA_VERSION, SKILLS_DIR,
};
use crate::packages::ConflictMode;

static BUILTIN_EXPERTS: Dir<'static> = include_dir!("$CARGO_MANIFEST_DIR/assets/experts");

const MAX_AVATAR_BYTES: usize = 4 * 1024 * 1024;
const MAX_SKILL_BODY_CHARS: usize = 24_000;
const MAX_TAGS: usize = 3;
const MAX_QUICK_PROMPTS: usize = 3;

pub fn valid_id(id: &str) -> bool {
    (2..=64).contains(&id.len())
        && id
            .chars()
            .all(|c| c.is_ascii_lowercase() || c.is_ascii_digit() || c == '-')
        && !id.starts_with('-')
        && !id.ends_with('-')
}

fn valid_member_id(id: &str) -> bool {
    (1..=40).contains(&id.len())
        && id
            .chars()
            .all(|c| c.is_ascii_lowercase() || c.is_ascii_digit() || c == '-')
        && id != MAIN_PROMPT
        && id != LEAD_PROMPT
}

fn now_ms() -> i64 {
    chrono::Utc::now().timestamp_millis()
}

fn slugify(text: &str) -> String {
    let mut out = String::new();
    let mut dash = false;
    for c in text.trim().chars() {
        if c.is_ascii_alphanumeric() {
            out.push(c.to_ascii_lowercase());
            dash = false;
        } else if !dash && !out.is_empty() {
            out.push('-');
            dash = true;
        }
        if out.len() >= 40 {
            break;
        }
    }
    out.trim_matches('-').to_string()
}

fn clean_names(values: Vec<String>, max: usize) -> Vec<String> {
    let mut out: Vec<String> = Vec::new();
    for value in values {
        let trimmed = value.trim();
        if trimmed.is_empty()
            || trimmed.len() > 120
            || trimmed.contains(['/', '\\', '\0'])
            || out.iter().any(|existing| existing == trimmed)
        {
            continue;
        }
        out.push(trimmed.to_string());
        if out.len() >= max {
            break;
        }
    }
    out
}

fn clean_texts(values: Vec<LocalizedText>, max: usize, max_chars: usize) -> Vec<LocalizedText> {
    values
        .into_iter()
        .map(|value| value.normalized(max_chars))
        .filter(|value| !value.is_empty())
        .take(max)
        .collect()
}

fn clean_icon(raw: &str) -> String {
    let trimmed = raw.trim();
    if (1..=32).contains(&trimmed.len())
        && trimmed
            .chars()
            .all(|c| c.is_ascii_lowercase() || c.is_ascii_digit() || c == '-')
    {
        trimmed.to_string()
    } else {
        "sparkles".to_string()
    }
}

fn clean_color(raw: &str) -> String {
    let trimmed = raw.trim();
    let hex = trimmed.strip_prefix('#').unwrap_or("");
    if matches!(hex.len(), 3 | 6) && hex.chars().all(|c| c.is_ascii_hexdigit()) {
        trimmed.to_ascii_uppercase()
    } else {
        "#6366F1".to_string()
    }
}

fn clean_prompt(raw: &str) -> String {
    raw.replace("\r\n", "\n")
        .trim()
        .chars()
        .take(MAX_PROMPT_CHARS)
        .collect()
}

fn sanitize_manifest(mut manifest: ExpertManifest) -> ExpertManifest {
    manifest.schema_version = SCHEMA_VERSION;
    manifest.version = {
        let trimmed = manifest.version.trim();
        if trimmed.is_empty() || trimmed.len() > 32 {
            "1.0.0".to_string()
        } else {
            trimmed.to_string()
        }
    };
    manifest.author = manifest.author.trim().chars().take(80).collect();
    manifest.name = manifest.name.normalized(60);
    manifest.profession = manifest.profession.normalized(80);
    manifest.description = manifest.description.normalized(800);
    manifest.greeting = manifest.greeting.normalized(800);
    manifest.icon = clean_icon(&manifest.icon);
    manifest.color = clean_color(&manifest.color);
    if !CATEGORIES.contains(&manifest.category.as_str()) {
        manifest.category = "office".to_string();
    }
    manifest.tags = clean_texts(std::mem::take(&mut manifest.tags), MAX_TAGS, 24);
    manifest.quick_prompts = clean_texts(
        std::mem::take(&mut manifest.quick_prompts),
        MAX_QUICK_PROMPTS,
        400,
    );
    manifest.skills = clean_names(std::mem::take(&mut manifest.skills), 12);
    manifest.knowledge_base_ids = clean_names(std::mem::take(&mut manifest.knowledge_base_ids), 16)
        .into_iter()
        .filter(|id| crate::knowledge_base::manager::valid_id(id))
        .collect();
    manifest.model = manifest
        .model
        .map(|model| model.trim().to_string())
        .filter(|model| !model.is_empty() && model.len() <= 200);
    manifest.tools = clean_names(std::mem::take(&mut manifest.tools), 40);
    let mut scenes: Vec<String> = Vec::new();
    for scene in std::mem::take(&mut manifest.scenes) {
        if let Some(parsed) = crate::agent::scene::Scene::parse(&scene) {
            let id = parsed.as_str().to_string();
            if !scenes.contains(&id) {
                scenes.push(id);
            }
        }
    }
    manifest.scenes = scenes;
    let mut members: Vec<MemberManifest> = Vec::new();
    for member in std::mem::take(&mut manifest.members) {
        let id = member.id.trim().to_ascii_lowercase();
        if !valid_member_id(&id) || members.iter().any(|existing| existing.id == id) {
            continue;
        }
        members.push(MemberManifest {
            id,
            name: member.name.normalized(60),
            role: member.role.normalized(200),
        });
        if members.len() >= MAX_MEMBERS {
            break;
        }
    }
    manifest.members = members;
    if manifest.members.is_empty() {
        manifest.kind = ExpertKind::Single;
    }
    if manifest.kind == ExpertKind::Single {
        manifest.members.clear();
    }
    manifest
}

fn split_frontmatter(raw: &str) -> (Option<String>, Option<String>, String) {
    let normalized = raw.replace("\r\n", "\n");
    let Some(rest) = normalized.strip_prefix("---\n") else {
        return (None, None, normalized);
    };
    let Some(end) = rest.find("\n---") else {
        return (None, None, normalized);
    };
    let header = &rest[..end];
    let body = rest[end + 4..].trim_start_matches('\n').to_string();
    let field = |key: &str| -> Option<String> {
        header.lines().find_map(|line| {
            let (name, value) = line.split_once(':')?;
            (name.trim() == key).then(|| {
                value
                    .trim()
                    .trim_matches(|c| c == '"' || c == '\'')
                    .to_string()
            })
        })
    };
    (field("name"), field("description"), body)
}

fn bundled_skill(dir_name: &str, raw: &str) -> BundledSkill {
    let (name, description, body) = split_frontmatter(raw);
    BundledSkill {
        name: name
            .filter(|n| !n.trim().is_empty())
            .unwrap_or_else(|| dir_name.to_string()),
        description: description.unwrap_or_default(),
        body: body.chars().take(MAX_SKILL_BODY_CHARS).collect(),
    }
}

fn prompt_files(manifest: &ExpertManifest) -> Vec<String> {
    if manifest.kind == ExpertKind::Team {
        let mut files = vec![LEAD_PROMPT.to_string()];
        files.extend(manifest.members.iter().map(|member| member.id.clone()));
        files
    } else {
        vec![MAIN_PROMPT.to_string()]
    }
}

fn assemble(
    manifest: ExpertManifest,
    source: ExpertSource,
    dir: Option<PathBuf>,
    read_prompt: impl Fn(&str) -> Option<String>,
    bundled_skills: Vec<BundledSkill>,
) -> Expert {
    let lead_name = if manifest.kind == ExpertKind::Team {
        LEAD_PROMPT
    } else {
        MAIN_PROMPT
    };
    let prompt = read_prompt(lead_name)
        .map(|raw| clean_prompt(&raw))
        .unwrap_or_default();
    let member_prompts = manifest
        .members
        .iter()
        .map(|member| MemberPrompt {
            id: member.id.clone(),
            prompt: read_prompt(&member.id)
                .map(|raw| clean_prompt(&raw))
                .unwrap_or_default(),
        })
        .collect();
    Expert {
        manifest,
        source,
        dir,
        prompt,
        member_prompts,
        bundled_skills,
    }
}

fn load_builtin() -> Vec<Expert> {
    let mut out: Vec<Expert> = Vec::new();
    for dir in BUILTIN_EXPERTS.dirs() {
        let Some(id) = dir.path().file_name().and_then(|n| n.to_str()) else {
            continue;
        };
        let Some(raw) = BUILTIN_EXPERTS
            .get_file(Path::new(id).join(MANIFEST_FILE))
            .and_then(|file| file.contents_utf8())
        else {
            continue;
        };
        let Ok(parsed) = serde_json::from_str::<ExpertManifest>(raw) else {
            tracing::warn!(target: "experts", expert = id, "invalid built-in expert manifest");
            continue;
        };
        let mut manifest = sanitize_manifest(parsed);
        manifest.id = id.to_string();
        manifest.avatar = None;
        let mut skills: Vec<BundledSkill> = Vec::new();
        if let Some(skills_dir) = BUILTIN_EXPERTS.get_dir(Path::new(id).join(SKILLS_DIR)) {
            for skill_dir in skills_dir.dirs() {
                let Some(name) = skill_dir.path().file_name().and_then(|n| n.to_str()) else {
                    continue;
                };
                if let Some(body) = BUILTIN_EXPERTS
                    .get_file(skill_dir.path().join("SKILL.md"))
                    .and_then(|file| file.contents_utf8())
                {
                    skills.push(bundled_skill(name, body));
                }
            }
        }
        let expert_id = id.to_string();
        out.push(assemble(
            manifest,
            ExpertSource::Builtin,
            None,
            move |name| {
                BUILTIN_EXPERTS
                    .get_file(
                        Path::new(&expert_id)
                            .join(AGENTS_DIR)
                            .join(format!("{name}.md")),
                    )
                    .and_then(|file| file.contents_utf8())
                    .map(str::to_string)
            },
            skills,
        ));
    }
    out.sort_by(|a, b| a.manifest.id.cmp(&b.manifest.id));
    out
}

fn builtin() -> &'static [Expert] {
    static CACHE: OnceLock<Vec<Expert>> = OnceLock::new();
    CACHE.get_or_init(load_builtin).as_slice()
}

fn builtin_files(id: &str) -> Vec<(String, Vec<u8>)> {
    let mut out: Vec<(String, Vec<u8>)> = Vec::new();
    let Some(root) = BUILTIN_EXPERTS.get_dir(id) else {
        return out;
    };
    let mut stack = vec![root];
    while let Some(dir) = stack.pop() {
        for file in dir.files() {
            let Ok(relative) = file.path().strip_prefix(id) else {
                continue;
            };
            let rel = relative.to_string_lossy().replace('\\', "/");
            if rel == MANIFEST_FILE {
                continue;
            }
            out.push((rel, file.contents().to_vec()));
        }
        stack.extend(dir.dirs());
    }
    out
}

fn image_extension(bytes: &[u8]) -> Option<&'static str> {
    if bytes.starts_with(&[0x89, b'P', b'N', b'G']) {
        Some("png")
    } else if bytes.starts_with(&[0xFF, 0xD8, 0xFF]) {
        Some("jpg")
    } else if bytes.len() > 12 && &bytes[0..4] == b"RIFF" && &bytes[8..12] == b"WEBP" {
        Some("webp")
    } else if bytes.starts_with(b"GIF87a") || bytes.starts_with(b"GIF89a") {
        Some("gif")
    } else {
        None
    }
}

pub fn avatar_mime(path: &Path) -> &'static str {
    match path
        .extension()
        .and_then(|ext| ext.to_str())
        .map(str::to_ascii_lowercase)
        .as_deref()
    {
        Some("png") => "image/png",
        Some("jpg") | Some("jpeg") => "image/jpeg",
        Some("webp") => "image/webp",
        Some("gif") => "image/gif",
        _ => "application/octet-stream",
    }
}

fn safe_relative(rel: &str) -> Option<PathBuf> {
    let normalized = rel.replace('\\', "/");
    let path = PathBuf::from(normalized.trim_start_matches('/'));
    if normalized.is_empty()
        || path
            .components()
            .any(|component| !matches!(component, Component::Normal(_)))
    {
        return None;
    }
    Some(path)
}

fn default_prompt(manifest: &ExpertManifest) -> String {
    let name = manifest.name.bilingual();
    let profession = manifest.profession.primary();
    let description = manifest.description.primary();
    let mut out = format!("You are {name}");
    if !profession.is_empty() {
        out.push_str(&format!(", a {profession}"));
    }
    out.push('.');
    if !description.is_empty() {
        out.push_str(&format!("\n\n{description}"));
    }
    out.push_str(
        "\n\nWork like a seasoned professional in this field: clarify the goal when it is \
         ambiguous, apply the field's best practices, explain key decisions briefly and deliver \
         complete, ready-to-use results. Reply in the user's language.",
    );
    out
}

pub struct ExpertStore {
    root: PathBuf,
    lock: Mutex<()>,
}

impl ExpertStore {
    pub fn new(root: PathBuf) -> Self {
        Self {
            root,
            lock: Mutex::new(()),
        }
    }

    pub fn root(&self) -> &Path {
        &self.root
    }

    fn load_user(&self, dir: &Path) -> Option<Expert> {
        let id = dir.file_name()?.to_str()?.to_string();
        if !valid_id(&id) {
            return None;
        }
        let raw = std::fs::read_to_string(dir.join(MANIFEST_FILE)).ok()?;
        let parsed = match serde_json::from_str::<ExpertManifest>(&raw) {
            Ok(parsed) => parsed,
            Err(error) => {
                tracing::warn!(target: "experts", expert = %id, %error, "invalid expert manifest");
                return None;
            }
        };
        let mut manifest = sanitize_manifest(parsed);
        manifest.id = id;
        let mut skills: Vec<BundledSkill> = Vec::new();
        if let Ok(entries) = std::fs::read_dir(dir.join(SKILLS_DIR)) {
            for entry in entries.flatten() {
                let path = entry.path();
                let Some(name) = path.file_name().and_then(|n| n.to_str()).map(str::to_string)
                else {
                    continue;
                };
                if !path.is_dir() || name.starts_with('.') {
                    continue;
                }
                if let Ok(body) = std::fs::read_to_string(path.join("SKILL.md")) {
                    skills.push(bundled_skill(&name, &body));
                }
            }
        }
        skills.sort_by(|a, b| a.name.cmp(&b.name));
        let agents = dir.join(AGENTS_DIR);
        Some(assemble(
            manifest,
            ExpertSource::User,
            Some(dir.to_path_buf()),
            move |name| std::fs::read_to_string(agents.join(format!("{name}.md"))).ok(),
            skills,
        ))
    }

    fn user_experts(&self) -> Vec<Expert> {
        let Ok(entries) = std::fs::read_dir(&self.root) else {
            return Vec::new();
        };
        let mut out: Vec<Expert> = entries
            .flatten()
            .map(|entry| entry.path())
            .filter(|path| path.is_dir())
            .filter_map(|path| self.load_user(&path))
            .collect();
        out.sort_by(|a, b| b.manifest.updated_at.cmp(&a.manifest.updated_at));
        out
    }

    pub fn list(&self) -> Vec<Expert> {
        let builtin_ids: HashSet<&str> = builtin().iter().map(|e| e.manifest.id.as_str()).collect();
        let mut out: Vec<Expert> = self
            .user_experts()
            .into_iter()
            .filter(|expert| !builtin_ids.contains(expert.manifest.id.as_str()))
            .collect();
        out.extend(builtin().iter().cloned());
        out
    }

    pub fn summaries(&self) -> Vec<ExpertSummary> {
        self.list().iter().map(Expert::summary).collect()
    }

    pub fn get(&self, id: &str) -> Option<Expert> {
        if !valid_id(id) {
            return None;
        }
        if let Some(found) = builtin().iter().find(|expert| expert.manifest.id == id) {
            return Some(found.clone());
        }
        let dir = self.root.join(id);
        dir.is_dir().then(|| self.load_user(&dir)).flatten()
    }

    pub fn summary(&self, id: &str) -> Option<ExpertSummary> {
        self.get(id).map(|expert| expert.summary())
    }

    fn id_taken(&self, id: &str) -> bool {
        builtin().iter().any(|expert| expert.manifest.id == id) || self.root.join(id).exists()
    }

    fn unique_id(&self, base: &str) -> String {
        let base = if valid_id(base) {
            base.to_string()
        } else {
            let raw = uuid::Uuid::new_v4().simple().to_string();
            format!("expert-{}", &raw[..8])
        };
        if !self.id_taken(&base) {
            return base;
        }
        for index in 2..1000 {
            let candidate = format!("{}-{index}", base.chars().take(58).collect::<String>());
            if !self.id_taken(&candidate) {
                return candidate;
            }
        }
        let raw = uuid::Uuid::new_v4().simple().to_string();
        format!("expert-{}", &raw[..12])
    }

    fn write_expert(
        &self,
        dir: &Path,
        manifest: &ExpertManifest,
        prompt: &str,
        members: &[MemberPrompt],
    ) -> anyhow::Result<()> {
        let agents = dir.join(AGENTS_DIR);
        std::fs::create_dir_all(&agents)
            .with_context(|| format!("cannot create {}", agents.display()))?;
        let bytes = serde_json::to_vec_pretty(manifest)?;
        crate::util::atomic_write(&dir.join(MANIFEST_FILE), &bytes)
            .with_context(|| format!("cannot write {}", dir.join(MANIFEST_FILE).display()))?;
        let keep: Vec<String> = prompt_files(manifest);
        let lead = if manifest.kind == ExpertKind::Team {
            LEAD_PROMPT
        } else {
            MAIN_PROMPT
        };
        crate::util::atomic_write(&agents.join(format!("{lead}.md")), prompt.as_bytes())?;
        for member in members {
            if keep.contains(&member.id) {
                crate::util::atomic_write(
                    &agents.join(format!("{}.md", member.id)),
                    member.prompt.as_bytes(),
                )?;
            }
        }
        if let Ok(entries) = std::fs::read_dir(&agents) {
            for entry in entries.flatten() {
                let path = entry.path();
                let stem = path
                    .file_stem()
                    .and_then(|s| s.to_str())
                    .unwrap_or_default()
                    .to_string();
                let is_md = path
                    .extension()
                    .and_then(|e| e.to_str())
                    .is_some_and(|e| e.eq_ignore_ascii_case("md"));
                if is_md && !keep.contains(&stem) {
                    let _ = std::fs::remove_file(&path);
                }
            }
        }
        Ok(())
    }

    fn apply_input(
        manifest: &mut ExpertManifest,
        prompt: &mut String,
        members: &mut Vec<MemberPrompt>,
        input: ExpertInput,
    ) {
        if let Some(version) = input.version {
            manifest.version = version;
        }
        if let Some(author) = input.author {
            manifest.author = author;
        }
        if let Some(kind) = input.kind {
            manifest.kind = kind;
        }
        if let Some(name) = input.name {
            manifest.name = name;
        }
        if let Some(profession) = input.profession {
            manifest.profession = profession;
        }
        if let Some(description) = input.description {
            manifest.description = description;
        }
        if let Some(icon) = input.icon {
            manifest.icon = icon;
        }
        if let Some(color) = input.color {
            manifest.color = color;
        }
        if let Some(category) = input.category {
            manifest.category = category;
        }
        if let Some(tags) = input.tags {
            manifest.tags = tags;
        }
        if let Some(quick_prompts) = input.quick_prompts {
            manifest.quick_prompts = quick_prompts;
        }
        if let Some(greeting) = input.greeting {
            manifest.greeting = greeting;
        }
        if let Some(skills) = input.skills {
            manifest.skills = skills;
        }
        if let Some(ids) = input.knowledge_base_ids {
            manifest.knowledge_base_ids = ids;
        }
        if input.clear_model == Some(true) {
            manifest.model = None;
        } else if let Some(model) = input.model {
            manifest.model = Some(model);
        }
        if let Some(tools) = input.tools {
            manifest.tools = tools;
        }
        if let Some(scenes) = input.scenes {
            manifest.scenes = scenes;
        }
        if let Some(next) = input.prompt {
            *prompt = clean_prompt(&next);
        }
        if let Some(next_members) = input.members {
            let normalized: Vec<MemberInput> = next_members
                .into_iter()
                .map(|mut member| {
                    member.id = member.id.trim().to_ascii_lowercase();
                    member
                })
                .collect();
            manifest.members = normalized
                .iter()
                .map(|member| MemberManifest {
                    id: member.id.clone(),
                    name: member.name.clone(),
                    role: member.role.clone(),
                })
                .collect();
            *members = normalized
                .into_iter()
                .map(|member| MemberPrompt {
                    id: member.id,
                    prompt: clean_prompt(&member.prompt),
                })
                .collect();
        }
    }

    pub fn create(&self, input: ExpertInput) -> anyhow::Result<Expert> {
        let mut manifest = ExpertManifest::default();
        let mut prompt = String::new();
        let mut members: Vec<MemberPrompt> = Vec::new();
        let requested_id = input.id.clone();
        Self::apply_input(&mut manifest, &mut prompt, &mut members, input);
        manifest = sanitize_manifest(manifest);
        if manifest.name.is_empty() {
            bail!("expert name is required");
        }
        let _guard = self.lock.lock();
        let base = requested_id
            .map(|id| id.trim().to_ascii_lowercase())
            .filter(|id| valid_id(id))
            .unwrap_or_else(|| slugify(manifest.name.primary()));
        manifest.id = self.unique_id(&base);
        if prompt.trim().is_empty() {
            prompt = default_prompt(&manifest);
        }
        let now = now_ms();
        manifest.created_at = now;
        manifest.updated_at = now;
        let dir = self.root.join(&manifest.id);
        if let Err(error) = self.write_expert(&dir, &manifest, &prompt, &members) {
            let _ = std::fs::remove_dir_all(&dir);
            return Err(error);
        }
        self.load_user(&dir)
            .ok_or_else(|| anyhow::anyhow!("expert was written but could not be loaded"))
    }

    fn user_expert(&self, id: &str) -> anyhow::Result<Expert> {
        if builtin().iter().any(|expert| expert.manifest.id == id) {
            bail!("built-in experts are read-only; duplicate it to customize");
        }
        let dir = self.root.join(id);
        if !valid_id(id) || !dir.is_dir() {
            bail!("expert `{id}` not found");
        }
        self.load_user(&dir)
            .ok_or_else(|| anyhow::anyhow!("expert `{id}` could not be loaded"))
    }

    pub fn update(&self, id: &str, input: ExpertInput) -> anyhow::Result<Expert> {
        let _guard = self.lock.lock();
        let current = self.user_expert(id)?;
        let mut manifest = current.manifest.clone();
        let mut prompt = current.prompt.clone();
        let mut members = current.member_prompts.clone();
        Self::apply_input(&mut manifest, &mut prompt, &mut members, input);
        manifest = sanitize_manifest(manifest);
        manifest.id = id.to_string();
        if manifest.name.is_empty() {
            bail!("expert name is required");
        }
        if prompt.trim().is_empty() {
            prompt = default_prompt(&manifest);
        }
        manifest.updated_at = now_ms();
        let dir = self.root.join(id);
        self.write_expert(&dir, &manifest, &prompt, &members)?;
        self.load_user(&dir)
            .ok_or_else(|| anyhow::anyhow!("expert `{id}` could not be reloaded"))
    }

    pub fn delete(&self, id: &str) -> anyhow::Result<()> {
        let _guard = self.lock.lock();
        let expert = self.user_expert(id)?;
        if let Some(dir) = expert.dir {
            std::fs::remove_dir_all(&dir)
                .with_context(|| format!("cannot remove {}", dir.display()))?;
        }
        Ok(())
    }

    pub fn files(&self, expert: &Expert) -> anyhow::Result<Vec<(String, Vec<u8>)>> {
        let mut files: Vec<(String, Vec<u8>)> = Vec::new();
        let mut manifest = expert.manifest.clone();
        match expert.source {
            ExpertSource::Builtin => {
                files.extend(builtin_files(&manifest.id));
            }
            ExpertSource::User => {
                let dir = expert
                    .dir
                    .as_ref()
                    .ok_or_else(|| anyhow::anyhow!("expert has no directory"))?;
                for path in walk_files(dir)? {
                    let Ok(relative) = path.strip_prefix(dir) else {
                        continue;
                    };
                    let rel = relative.to_string_lossy().replace('\\', "/");
                    if rel == MANIFEST_FILE {
                        continue;
                    }
                    let bytes = std::fs::read(&path)
                        .with_context(|| format!("cannot read {}", path.display()))?;
                    files.push((rel, bytes));
                }
            }
        }
        if expert.avatar_path().is_none() {
            manifest.avatar = None;
        }
        files.push((MANIFEST_FILE.to_string(), serde_json::to_vec_pretty(&manifest)?));
        files.sort_by(|a, b| a.0.cmp(&b.0));
        Ok(files)
    }

    pub fn install_files(
        &self,
        files: &[(String, Vec<u8>)],
        conflict: ConflictMode,
    ) -> anyhow::Result<Expert> {
        let manifest_bytes = files
            .iter()
            .find(|(rel, _)| rel == MANIFEST_FILE)
            .map(|(_, bytes)| bytes)
            .ok_or_else(|| anyhow::anyhow!("package has no {MANIFEST_FILE}"))?;
        let parsed: ExpertManifest = serde_json::from_slice(manifest_bytes)
            .context("expert manifest is not valid JSON")?;
        let mut manifest = sanitize_manifest(parsed);
        if manifest.name.is_empty() {
            bail!("expert manifest has no name");
        }
        let _guard = self.lock.lock();
        let requested = manifest.id.trim().to_ascii_lowercase();
        let requested = if valid_id(&requested) {
            requested
        } else {
            slugify(manifest.name.primary())
        };
        let is_builtin = builtin().iter().any(|expert| expert.manifest.id == requested);
        let exists = self.id_taken(&requested);
        let target_id = match (exists, conflict) {
            (false, _) => requested,
            (true, ConflictMode::Abort) => {
                bail!("an expert with id `{requested}` already exists")
            }
            (true, ConflictMode::Overwrite) if !is_builtin => requested,
            (true, _) => self.unique_id(&requested),
        };
        let dir = self.root.join(&target_id);
        let staging = self.root.join(format!(".incoming-{}", uuid::Uuid::new_v4().simple()));
        std::fs::create_dir_all(&staging)?;
        let written = (|| -> anyhow::Result<()> {
            for (rel, bytes) in files {
                if rel == MANIFEST_FILE {
                    continue;
                }
                let Some(relative) = safe_relative(rel) else {
                    bail!("package contains an unsafe path: {rel}");
                };
                let target = staging.join(relative);
                if let Some(parent) = target.parent() {
                    std::fs::create_dir_all(parent)?;
                }
                std::fs::write(&target, bytes)?;
            }
            manifest.id = target_id.clone();
            let now = now_ms();
            if manifest.created_at <= 0 {
                manifest.created_at = now;
            }
            manifest.updated_at = now;
            if let Some(avatar) = manifest.avatar.as_deref() {
                if !staging.join(avatar).is_file() {
                    manifest.avatar = None;
                }
            }
            crate::util::atomic_write(
                &staging.join(MANIFEST_FILE),
                &serde_json::to_vec_pretty(&manifest)?,
            )?;
            Ok(())
        })();
        if let Err(error) = written {
            let _ = std::fs::remove_dir_all(&staging);
            return Err(error);
        }
        if dir.exists() {
            std::fs::remove_dir_all(&dir)
                .with_context(|| format!("cannot replace {}", dir.display()))?;
        }
        std::fs::rename(&staging, &dir)
            .with_context(|| format!("cannot move expert into {}", dir.display()))?;
        self.load_user(&dir)
            .ok_or_else(|| anyhow::anyhow!("imported expert could not be loaded"))
    }

    pub fn duplicate(&self, id: &str) -> anyhow::Result<Expert> {
        let source = self
            .get(id)
            .ok_or_else(|| anyhow::anyhow!("expert `{id}` not found"))?;
        let mut files = self.files(&source)?;
        if let Some((_, bytes)) = files.iter_mut().find(|(rel, _)| rel == MANIFEST_FILE) {
            let mut manifest: ExpertManifest = serde_json::from_slice(bytes)?;
            manifest.name = LocalizedText {
                zh: if manifest.name.zh.trim().is_empty() {
                    String::new()
                } else {
                    format!("{}（副本）", manifest.name.zh.trim())
                },
                en: if manifest.name.en.trim().is_empty() {
                    String::new()
                } else {
                    format!("{} (copy)", manifest.name.en.trim())
                },
            };
            manifest.id = format!("{}-copy", manifest.id);
            manifest.created_at = 0;
            *bytes = serde_json::to_vec_pretty(&manifest)?;
        }
        self.install_files(&files, ConflictMode::Rename)
    }

    pub fn set_avatar(&self, id: &str, bytes: &[u8]) -> anyhow::Result<Expert> {
        if bytes.len() > MAX_AVATAR_BYTES {
            bail!("avatar image must be smaller than 4 MB");
        }
        let extension = image_extension(bytes)
            .ok_or_else(|| anyhow::anyhow!("avatar must be a PNG, JPEG, WebP or GIF image"))?;
        let _guard = self.lock.lock();
        let expert = self.user_expert(id)?;
        let dir = expert
            .dir
            .clone()
            .ok_or_else(|| anyhow::anyhow!("expert has no directory"))?;
        for ext in ["png", "jpg", "webp", "gif"] {
            let _ = std::fs::remove_file(dir.join(format!("{AVATAR_STEM}.{ext}")));
        }
        let file = format!("{AVATAR_STEM}.{extension}");
        crate::util::atomic_write(&dir.join(&file), bytes)?;
        let mut manifest = expert.manifest.clone();
        manifest.avatar = Some(file);
        manifest.updated_at = now_ms();
        crate::util::atomic_write(&dir.join(MANIFEST_FILE), &serde_json::to_vec_pretty(&manifest)?)?;
        self.load_user(&dir)
            .ok_or_else(|| anyhow::anyhow!("expert `{id}` could not be reloaded"))
    }

    pub fn clear_avatar(&self, id: &str) -> anyhow::Result<Expert> {
        let _guard = self.lock.lock();
        let expert = self.user_expert(id)?;
        let dir = expert
            .dir
            .clone()
            .ok_or_else(|| anyhow::anyhow!("expert has no directory"))?;
        for ext in ["png", "jpg", "webp", "gif"] {
            let _ = std::fs::remove_file(dir.join(format!("{AVATAR_STEM}.{ext}")));
        }
        let mut manifest = expert.manifest.clone();
        manifest.avatar = None;
        manifest.updated_at = now_ms();
        crate::util::atomic_write(&dir.join(MANIFEST_FILE), &serde_json::to_vec_pretty(&manifest)?)?;
        self.load_user(&dir)
            .ok_or_else(|| anyhow::anyhow!("expert `{id}` could not be reloaded"))
    }
}

pub fn walk_files(root: &Path) -> anyhow::Result<Vec<PathBuf>> {
    let mut out: Vec<PathBuf> = Vec::new();
    let mut stack = vec![root.to_path_buf()];
    while let Some(dir) = stack.pop() {
        for entry in std::fs::read_dir(&dir).with_context(|| format!("cannot read {}", dir.display()))? {
            let entry = entry?;
            let file_type = entry.file_type()?;
            if file_type.is_symlink() {
                continue;
            }
            let path = entry.path();
            if file_type.is_dir() {
                stack.push(path);
            } else if file_type.is_file() {
                out.push(path);
            }
            if out.len() > 10_000 {
                bail!("too many files under {}", root.display());
            }
        }
    }
    out.sort();
    Ok(out)
}
