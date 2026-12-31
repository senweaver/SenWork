// SPDX-License-Identifier: MIT
// Copyright (c) 2025-2026 SenWeaver
// Licensed under the MIT License.

use std::path::{Path, PathBuf};
use std::time::Duration;

use anyhow::{bail, Context};
use futures_util::StreamExt;
use serde::Serialize;

use super::audit::{audit_skill_directory_with_options, SkillAuditOptions};
use crate::packages::ConflictMode;

pub const MAX_ARCHIVE_BYTES: u64 = 50 * 1024 * 1024;
const MAX_DISCOVERY_DEPTH: usize = 3;
const DOWNLOAD_TIMEOUT: Duration = Duration::from_secs(120);

#[derive(Debug, Clone, Serialize)]
#[serde(rename_all = "camelCase")]
pub struct SkillAudit {
    pub name: String,
    pub description: String,
    pub relative_path: String,
    pub clean: bool,
    pub files_scanned: usize,
    pub findings: Vec<String>,
    pub exists: bool,
}

#[derive(Debug, Clone, Serialize)]
#[serde(rename_all = "camelCase")]
pub struct InstalledSkill {
    pub name: String,
    pub path: String,
    pub status: &'static str,
}

pub fn user_skills_root() -> Option<PathBuf> {
    Some(crate::config::schema::resolved_sen_dir_sync().join("skills"))
}

pub fn sanitize_skill_name(raw: &str) -> Option<String> {
    let mut out = String::new();
    let mut dash = false;
    for c in raw.trim().chars() {
        if c.is_ascii_alphanumeric() || c == '_' {
            out.push(c.to_ascii_lowercase());
            dash = false;
        } else if !dash && !out.is_empty() {
            out.push('-');
            dash = true;
        }
    }
    let trimmed: String = out.trim_matches('-').chars().take(100).collect();
    (!trimmed.is_empty()).then_some(trimmed)
}

fn frontmatter_field(raw: &str, key: &str) -> Option<String> {
    let normalized = raw.replace("\r\n", "\n");
    let rest = normalized.strip_prefix("---\n")?;
    let end = rest.find("\n---")?;
    rest[..end].lines().find_map(|line| {
        let (name, value) = line.split_once(':')?;
        (name.trim() == key)
            .then(|| value.trim().trim_matches(|c| c == '"' || c == '\'').to_string())
            .filter(|value| !value.is_empty())
    })
}

fn describe(dir: &Path) -> (String, String) {
    let fallback = dir
        .file_name()
        .and_then(|name| name.to_str())
        .unwrap_or("skill")
        .to_string();
    if let Ok(raw) = std::fs::read_to_string(dir.join("SKILL.md")) {
        let name = frontmatter_field(&raw, "name").unwrap_or_else(|| fallback.clone());
        let description = frontmatter_field(&raw, "description").unwrap_or_default();
        return (name, description);
    }
    if let Ok(raw) = std::fs::read_to_string(dir.join("SKILL.toml")) {
        if let Ok(value) = toml::from_str::<toml::Value>(&raw) {
            let skill = value.get("skill");
            let field = |key: &str| {
                skill
                    .and_then(|s| s.get(key))
                    .and_then(|v| v.as_str())
                    .map(str::to_string)
            };
            return (
                field("name").unwrap_or_else(|| fallback.clone()),
                field("description").unwrap_or_default(),
            );
        }
    }
    (fallback, String::new())
}

fn has_manifest(dir: &Path) -> bool {
    dir.join("SKILL.md").is_file() || dir.join("SKILL.toml").is_file()
}

pub fn find_skill_dirs(root: &Path) -> Vec<PathBuf> {
    let mut out: Vec<PathBuf> = Vec::new();
    let mut stack: Vec<(PathBuf, usize)> = vec![(root.to_path_buf(), 0)];
    while let Some((dir, depth)) = stack.pop() {
        if has_manifest(&dir) {
            out.push(dir);
            continue;
        }
        if depth >= MAX_DISCOVERY_DEPTH {
            continue;
        }
        let Ok(entries) = std::fs::read_dir(&dir) else {
            continue;
        };
        for entry in entries.flatten() {
            let name = entry.file_name().to_string_lossy().to_string();
            if name.starts_with('.') || name == "__MACOSX" {
                continue;
            }
            if entry.file_type().is_ok_and(|kind| kind.is_dir()) {
                stack.push((entry.path(), depth + 1));
            }
        }
    }
    out.sort();
    out
}

fn allow_scripts() -> bool {
    crate::services::try_get_services()
        .map(|svc| svc.config().skills.allow_scripts)
        .unwrap_or(false)
}

pub fn audit_dir(dir: &Path, base: &Path) -> SkillAudit {
    let (name, description) = describe(dir);
    let installed_name = sanitize_skill_name(&name).unwrap_or_else(|| name.clone());
    let exists = user_skills_root().is_some_and(|root| root.join(&installed_name).exists());
    let relative_path = crate::util::path_relative_to(dir, base)
        .map(|rel| rel.to_string_lossy().replace('\\', "/"))
        .unwrap_or_default();
    match audit_skill_directory_with_options(
        dir,
        SkillAuditOptions {
            allow_scripts: allow_scripts(),
        },
    ) {
        Ok(report) => SkillAudit {
            name: installed_name,
            description,
            relative_path,
            clean: report.is_clean(),
            files_scanned: report.files_scanned,
            findings: report.findings,
            exists,
        },
        Err(error) => SkillAudit {
            name: installed_name,
            description,
            relative_path,
            clean: false,
            files_scanned: 0,
            findings: vec![error.to_string()],
            exists,
        },
    }
}

pub fn audit_tree(root: &Path) -> Vec<SkillAudit> {
    find_skill_dirs(root)
        .iter()
        .map(|dir| audit_dir(dir, root))
        .collect()
}

fn copy_tree(src: &Path, dest: &Path) -> anyhow::Result<()> {
    std::fs::create_dir_all(dest).with_context(|| format!("cannot create {}", dest.display()))?;
    for entry in std::fs::read_dir(src).with_context(|| format!("cannot read {}", src.display()))? {
        let entry = entry?;
        let kind = entry.file_type()?;
        if kind.is_symlink() {
            bail!("skill contains a symbolic link: {}", entry.path().display());
        }
        let target = dest.join(entry.file_name());
        if kind.is_dir() {
            copy_tree(&entry.path(), &target)?;
        } else if kind.is_file() {
            std::fs::copy(entry.path(), &target)
                .with_context(|| format!("cannot copy {}", entry.path().display()))?;
        }
    }
    Ok(())
}

pub fn install_dir(src: &Path, conflict: ConflictMode) -> anyhow::Result<InstalledSkill> {
    let audit = audit_dir(src, src);
    if !audit.clean {
        bail!(
            "skill `{}` failed the security scan: {}",
            audit.name,
            audit.findings.join("; ")
        );
    }
    let root = user_skills_root().ok_or_else(|| anyhow::anyhow!("cannot resolve the home directory"))?;
    std::fs::create_dir_all(&root)?;
    let base = audit.name.clone();
    let mut target_name = base.clone();
    let mut status = "installed";
    if root.join(&target_name).exists() {
        match conflict {
            ConflictMode::Abort => bail!("skill `{base}` is already installed"),
            ConflictMode::Overwrite => status = "overwritten",
            ConflictMode::Rename => {
                let mut index = 2;
                while root.join(format!("{base}-{index}")).exists() {
                    index += 1;
                    if index > 999 {
                        bail!("no free name for skill `{base}`");
                    }
                }
                target_name = format!("{base}-{index}");
                status = "renamed";
            }
        }
    }
    let target = root.join(&target_name);
    let staging = root.join(format!(".incoming-{}", uuid::Uuid::new_v4().simple()));
    if let Err(error) = copy_tree(src, &staging) {
        let _ = std::fs::remove_dir_all(&staging);
        return Err(error);
    }
    if target.exists() {
        std::fs::remove_dir_all(&target)
            .with_context(|| format!("cannot replace {}", target.display()))?;
    }
    std::fs::rename(&staging, &target)
        .with_context(|| format!("cannot move skill into {}", target.display()))?;
    Ok(InstalledSkill {
        name: target_name,
        path: target.to_string_lossy().into_owned(),
        status,
    })
}

pub async fn download_archive(url: &str) -> anyhow::Result<Vec<u8>> {
    let parsed = reqwest::Url::parse(url.trim()).context("invalid URL")?;
    if !matches!(parsed.scheme(), "http" | "https") {
        bail!("only http and https URLs are supported");
    }
    let client = crate::services::try_get_services()
        .map(|svc| {
            svc.proxy_runtime()
                .build_client_with_timeouts("skills.install", 120, 15)
        })
        .unwrap_or_else(|| {
            reqwest::Client::builder()
                .timeout(DOWNLOAD_TIMEOUT)
                .build()
                .unwrap_or_default()
        });
    let response = client
        .get(parsed.clone())
        .send()
        .await
        .with_context(|| format!("cannot download {parsed}"))?;
    if !response.status().is_success() {
        bail!("download failed with HTTP {}", response.status());
    }
    if response.content_length().is_some_and(|len| len > MAX_ARCHIVE_BYTES) {
        bail!("archive is larger than {} MB", MAX_ARCHIVE_BYTES / (1024 * 1024));
    }
    let mut bytes: Vec<u8> = Vec::new();
    let mut stream = response.bytes_stream();
    while let Some(chunk) = stream.next().await {
        let chunk = chunk.context("download interrupted")?;
        bytes.extend_from_slice(&chunk);
        if bytes.len() as u64 > MAX_ARCHIVE_BYTES {
            bail!("archive is larger than {} MB", MAX_ARCHIVE_BYTES / (1024 * 1024));
        }
    }
    Ok(bytes)
}
