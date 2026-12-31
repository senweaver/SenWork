// SPDX-License-Identifier: MIT
// Copyright (c) 2025-2026 SenWeaver
// Licensed under the MIT License.

use std::path::{Path, PathBuf};
use std::sync::OnceLock;

use anyhow::Context;
use parking_lot::Mutex;
use serde::{Deserialize, Serialize};

#[derive(Debug, Clone, Serialize, Deserialize)]
#[serde(rename_all = "camelCase")]
pub struct Project {
    pub id: String,
    pub name: String,
    #[serde(default)]
    pub description: String,
    pub work_dir: String,
    #[serde(default)]
    pub instructions: String,
    #[serde(default)]
    pub default_expert_id: Option<String>,
    #[serde(default)]
    pub knowledge_base_ids: Vec<String>,
    #[serde(default)]
    pub pinned_item_ids: Vec<String>,
    #[serde(default)]
    pub color: Option<String>,
    #[serde(default)]
    pub archived: bool,
    #[serde(default)]
    pub created_at: i64,
    #[serde(default)]
    pub updated_at: i64,
}

#[derive(Debug, Clone, Default, Deserialize)]
#[serde(rename_all = "camelCase", default)]
pub struct ProjectInput {
    pub name: Option<String>,
    pub description: Option<String>,
    pub work_dir: Option<String>,
    pub instructions: Option<String>,
    pub default_expert_id: Option<String>,
    pub clear_default_expert: Option<bool>,
    pub knowledge_base_ids: Option<Vec<String>>,
    pub pinned_item_ids: Option<Vec<String>>,
    pub color: Option<String>,
    pub archived: Option<bool>,
}

#[derive(Debug, Default, Serialize, Deserialize)]
struct ProjectFile {
    #[serde(default)]
    version: u32,
    #[serde(default)]
    projects: Vec<Project>,
}

pub struct ProjectRegistry {
    path: PathBuf,
    lock: Mutex<()>,
}

fn now_ms() -> i64 {
    chrono::Utc::now().timestamp_millis()
}

fn normalize_dir(raw: &str) -> anyhow::Result<PathBuf> {
    let trimmed = raw.trim();
    if trimmed.is_empty() {
        anyhow::bail!("project folder is required");
    }
    let path = PathBuf::from(trimmed);
    if !path.is_absolute() {
        anyhow::bail!("project folder must be an absolute path");
    }
    if !path.is_dir() {
        anyhow::bail!("`{trimmed}` is not an existing folder");
    }
    let canonical = std::fs::canonicalize(&path).unwrap_or(path);
    Ok(crate::util::strip_verbatim_prefix(canonical))
}

fn clean_ids(ids: &[String], limit: usize) -> Vec<String> {
    let mut out: Vec<String> = Vec::new();
    for id in ids {
        let trimmed = id.trim();
        if !trimmed.is_empty()
            && trimmed.len() <= 64
            && trimmed
                .chars()
                .all(|c| c.is_ascii_alphanumeric() || c == '-' || c == '_')
            && !out.iter().any(|existing| existing == trimmed)
        {
            out.push(trimmed.to_string());
        }
        if out.len() >= limit {
            break;
        }
    }
    out
}

impl ProjectRegistry {
    pub fn new(path: PathBuf) -> Self {
        Self {
            path,
            lock: Mutex::new(()),
        }
    }

    fn load(&self) -> ProjectFile {
        std::fs::read_to_string(&self.path)
            .ok()
            .and_then(|raw| serde_json::from_str(&raw).ok())
            .unwrap_or_default()
    }

    fn save(&self, file: &ProjectFile) -> anyhow::Result<()> {
        if let Some(parent) = self.path.parent() {
            std::fs::create_dir_all(parent)?;
        }
        let bytes = serde_json::to_vec_pretty(file)?;
        crate::util::atomic_write(&self.path, &bytes)
            .with_context(|| format!("cannot write {}", self.path.display()))?;
        Ok(())
    }

    pub fn list(&self) -> Vec<Project> {
        let _guard = self.lock.lock();
        let mut projects = self.load().projects;
        projects.sort_by(|a, b| b.updated_at.cmp(&a.updated_at));
        projects
    }

    pub fn get(&self, id: &str) -> Option<Project> {
        self.list().into_iter().find(|p| p.id == id)
    }

    pub fn create(&self, input: ProjectInput) -> anyhow::Result<Project> {
        let work_dir = normalize_dir(input.work_dir.as_deref().unwrap_or_default())?;
        let work_dir_text = work_dir.to_string_lossy().into_owned();
        let _guard = self.lock.lock();
        let mut file = self.load();
        if let Some(existing) = file
            .projects
            .iter()
            .find(|p| crate::util::path_is_within(Path::new(&p.work_dir), &work_dir) && crate::util::path_is_within(&work_dir, Path::new(&p.work_dir)))
        {
            anyhow::bail!("folder is already registered as project `{}`", existing.name);
        }
        let name = input
            .name
            .as_deref()
            .map(str::trim)
            .filter(|n| !n.is_empty())
            .map(str::to_string)
            .or_else(|| {
                work_dir
                    .file_name()
                    .and_then(|n| n.to_str())
                    .map(str::to_string)
            })
            .unwrap_or_else(|| "Project".to_string());
        let now = now_ms();
        let raw = uuid::Uuid::new_v4().simple().to_string();
        let project = Project {
            id: format!("prj-{}", &raw[..12]),
            name,
            description: input.description.unwrap_or_default().trim().to_string(),
            work_dir: work_dir_text,
            instructions: input.instructions.unwrap_or_default(),
            default_expert_id: input.default_expert_id.filter(|id| !id.trim().is_empty()),
            knowledge_base_ids: clean_ids(&input.knowledge_base_ids.unwrap_or_default(), 16),
            pinned_item_ids: clean_ids(&input.pinned_item_ids.unwrap_or_default(), 64),
            color: input.color.filter(|c| !c.trim().is_empty()),
            archived: false,
            created_at: now,
            updated_at: now,
        };
        file.version = 1;
        file.projects.push(project.clone());
        self.save(&file)?;
        Ok(project)
    }

    pub fn update(&self, id: &str, input: ProjectInput) -> anyhow::Result<Project> {
        let new_dir = match input.work_dir.as_deref() {
            Some(raw) => Some(normalize_dir(raw)?.to_string_lossy().into_owned()),
            None => None,
        };
        let _guard = self.lock.lock();
        let mut file = self.load();
        let project = file
            .projects
            .iter_mut()
            .find(|p| p.id == id)
            .ok_or_else(|| anyhow::anyhow!("project `{id}` not found"))?;
        if let Some(name) = input.name.as_deref().map(str::trim).filter(|n| !n.is_empty()) {
            project.name = name.to_string();
        }
        if let Some(description) = input.description {
            project.description = description.trim().to_string();
        }
        if let Some(dir) = new_dir {
            project.work_dir = dir;
        }
        if let Some(instructions) = input.instructions {
            project.instructions = instructions;
        }
        if input.clear_default_expert == Some(true) {
            project.default_expert_id = None;
        } else if let Some(expert) = input.default_expert_id.filter(|e| !e.trim().is_empty()) {
            project.default_expert_id = Some(expert);
        }
        if let Some(ids) = input.knowledge_base_ids {
            project.knowledge_base_ids = clean_ids(&ids, 16);
        }
        if let Some(ids) = input.pinned_item_ids {
            project.pinned_item_ids = clean_ids(&ids, 64);
        }
        if let Some(color) = input.color {
            project.color = Some(color).filter(|c| !c.trim().is_empty());
        }
        if let Some(archived) = input.archived {
            project.archived = archived;
        }
        project.updated_at = now_ms();
        let updated = project.clone();
        self.save(&file)?;
        Ok(updated)
    }

    pub fn delete(&self, id: &str) -> anyhow::Result<()> {
        let _guard = self.lock.lock();
        let mut file = self.load();
        let before = file.projects.len();
        file.projects.retain(|p| p.id != id);
        if file.projects.len() == before {
            anyhow::bail!("project `{id}` not found");
        }
        self.save(&file)
    }

    pub fn for_path(&self, path: &Path) -> Option<Project> {
        let target = std::fs::canonicalize(path).unwrap_or_else(|_| path.to_path_buf());
        self.list()
            .into_iter()
            .filter(|p| !p.archived && crate::util::path_is_within(&target, Path::new(&p.work_dir)))
            .max_by_key(|p| p.work_dir.len())
    }

    pub fn touch(&self, id: &str) {
        let _guard = self.lock.lock();
        let mut file = self.load();
        if let Some(project) = file.projects.iter_mut().find(|p| p.id == id) {
            project.updated_at = now_ms();
            let _ = self.save(&file);
        }
    }
}

pub fn registry() -> &'static ProjectRegistry {
    static REGISTRY: OnceLock<ProjectRegistry> = OnceLock::new();
    REGISTRY.get_or_init(|| {
        ProjectRegistry::new(crate::config::schema::resolved_sen_dir_sync().join("projects.json"))
    })
}
