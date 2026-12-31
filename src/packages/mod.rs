// SPDX-License-Identifier: MIT
// Copyright (c) 2025-2026 SenWeaver
// Licensed under the MIT License.

pub mod format;
pub mod payload;
pub mod shares;

use std::path::PathBuf;
use std::time::{Duration, SystemTime};

use anyhow::{bail, Context};
use serde::{Deserialize, Serialize};

pub const FORMAT_NAME: &str = "senpkg";
pub const FORMAT_VERSION: u32 = 1;
pub const FILE_EXTENSION: &str = "senpkg";
const STAGING_TTL: Duration = Duration::from_secs(60 * 60);
const STAGED_PACKAGE: &str = "package.senpkg.json";
const STAGED_PAYLOAD: &str = "payload";

#[derive(Debug, Clone, Copy, PartialEq, Eq, Hash, Serialize, Deserialize)]
#[serde(rename_all = "kebab-case")]
pub enum PackageKind {
    Expert,
    Skill,
    KnowledgeBase,
    Collection,
}

impl PackageKind {
    pub fn parse(raw: &str) -> Option<Self> {
        match raw.trim().to_ascii_lowercase().as_str() {
            "expert" => Some(Self::Expert),
            "skill" => Some(Self::Skill),
            "knowledge-base" | "knowledge_base" | "kb" => Some(Self::KnowledgeBase),
            "collection" => Some(Self::Collection),
            _ => None,
        }
    }

    pub fn as_str(self) -> &'static str {
        match self {
            Self::Expert => "expert",
            Self::Skill => "skill",
            Self::KnowledgeBase => "knowledge-base",
            Self::Collection => "collection",
        }
    }
}

#[derive(Debug, Clone, Copy, Default, PartialEq, Eq, Serialize, Deserialize)]
#[serde(rename_all = "lowercase")]
pub enum ConflictMode {
    #[default]
    Abort,
    Overwrite,
    Rename,
}

#[derive(Debug, Clone, Serialize, Deserialize)]
#[serde(rename_all = "camelCase")]
pub struct PackageFile {
    pub path: String,
    pub size: u64,
    pub sha256: String,
}

#[derive(Debug, Clone, Serialize, Deserialize)]
#[serde(rename_all = "camelCase")]
pub struct PackageManifest {
    #[serde(default)]
    pub format: String,
    #[serde(default)]
    pub format_version: u32,
    pub kind: PackageKind,
    pub id: String,
    pub name: String,
    #[serde(default)]
    pub version: String,
    #[serde(default)]
    pub author: String,
    #[serde(default)]
    pub description: String,
    #[serde(default)]
    pub app_version: String,
    #[serde(default)]
    pub created_at: String,
    #[serde(default)]
    pub files: Vec<PackageFile>,
}

impl PackageManifest {
    pub fn new(kind: PackageKind, id: &str, name: &str) -> Self {
        Self {
            format: FORMAT_NAME.to_string(),
            format_version: FORMAT_VERSION,
            kind,
            id: id.to_string(),
            name: name.to_string(),
            version: "1.0.0".to_string(),
            author: String::new(),
            description: String::new(),
            app_version: env!("CARGO_PKG_VERSION").to_string(),
            created_at: chrono::Utc::now().to_rfc3339(),
            files: Vec::new(),
        }
    }

    pub fn total_size(&self) -> u64 {
        self.files.iter().fold(0, |sum, file| sum.saturating_add(file.size))
    }
}

#[derive(Debug, Clone, Serialize)]
#[serde(rename_all = "camelCase")]
pub struct InspectReport {
    pub staging_id: String,
    pub kind: PackageKind,
    pub id: String,
    pub name: String,
    pub version: String,
    pub author: String,
    pub description: String,
    pub app_version: String,
    pub created_at: String,
    pub file_count: usize,
    pub total_size: u64,
    pub integrity_ok: bool,
    pub issues: Vec<String>,
    pub audits: Vec<crate::skills::archive::SkillAudit>,
    pub installable: bool,
    pub conflict: bool,
    pub existing_name: Option<String>,
}

#[derive(Debug, Clone, Serialize)]
#[serde(rename_all = "camelCase")]
pub struct InstallOutcome {
    pub kind: PackageKind,
    pub id: String,
    pub name: String,
    pub status: &'static str,
}

#[derive(Debug, Clone, Serialize, Deserialize)]
#[serde(rename_all = "camelCase")]
struct StagedState {
    manifest: PackageManifest,
    issues: Vec<String>,
    #[serde(default)]
    digest: Option<String>,
    #[serde(default)]
    share_id: Option<String>,
}

pub fn staging_root() -> PathBuf {
    crate::config::schema::resolved_sen_dir_sync()
        .join("packages")
        .join("staging")
}

fn valid_staging_id(id: &str) -> bool {
    id.len() == 32 && id.chars().all(|c| c.is_ascii_hexdigit())
}

fn prune_staging() {
    let Ok(entries) = std::fs::read_dir(staging_root()) else {
        return;
    };
    let now = SystemTime::now();
    for entry in entries.flatten() {
        let expired = entry
            .metadata()
            .and_then(|meta| meta.modified())
            .ok()
            .and_then(|modified| now.duration_since(modified).ok())
            .is_some_and(|age| age > STAGING_TTL);
        if expired {
            let _ = std::fs::remove_dir_all(entry.path());
        }
    }
}

pub fn new_staging() -> anyhow::Result<(String, PathBuf)> {
    prune_staging();
    let id = uuid::Uuid::new_v4().simple().to_string();
    let dir = staging_root().join(&id);
    std::fs::create_dir_all(&dir).with_context(|| format!("cannot create {}", dir.display()))?;
    Ok((id, dir))
}

pub fn staging_dir(id: &str) -> Option<PathBuf> {
    if !valid_staging_id(id) {
        return None;
    }
    let dir = staging_root().join(id);
    dir.is_dir().then_some(dir)
}

pub fn discard_staging(id: &str) {
    if let Some(dir) = staging_dir(id) {
        let _ = std::fs::remove_dir_all(dir);
    }
}

pub fn file_name_for(manifest: &PackageManifest) -> String {
    let stem: String = manifest
        .name
        .chars()
        .map(|c| match c {
            '<' | '>' | ':' | '"' | '/' | '\\' | '|' | '?' | '*' => '_',
            c if c.is_control() => '_',
            c => c,
        })
        .collect();
    let stem = stem.trim().trim_matches('.');
    let stem = if stem.is_empty() { manifest.id.as_str() } else { stem };
    format!("{stem}.{FILE_EXTENSION}")
}

pub fn export(kind: PackageKind, id: &str) -> anyhow::Result<(String, Vec<u8>)> {
    let (mut manifest, files) = payload::collect(kind, id)?;
    if files.is_empty() {
        bail!("nothing to export");
    }
    let bytes = format::write_package(&mut manifest, &files)?;
    Ok((file_name_for(&manifest), bytes))
}

fn report(staging_id: &str, state: &StagedState, payload_dir: &std::path::Path) -> InspectReport {
    let manifest = &state.manifest;
    let audits = payload::audit(manifest.kind, payload_dir);
    let (conflict, existing_name) = payload::existing(manifest);
    let integrity_ok = state.issues.is_empty();
    InspectReport {
        staging_id: staging_id.to_string(),
        kind: manifest.kind,
        id: manifest.id.clone(),
        name: manifest.name.clone(),
        version: manifest.version.clone(),
        author: manifest.author.clone(),
        description: manifest.description.clone(),
        app_version: manifest.app_version.clone(),
        created_at: manifest.created_at.clone(),
        file_count: manifest.files.len(),
        total_size: manifest.total_size(),
        integrity_ok,
        issues: state.issues.clone(),
        installable: integrity_ok && audits.iter().all(|audit| audit.clean),
        audits,
        conflict,
        existing_name,
    }
}

pub fn inspect(bytes: &[u8]) -> anyhow::Result<InspectReport> {
    let (staging_id, dir) = new_staging()?;
    let payload_dir = dir.join(STAGED_PAYLOAD);
    let extracted = match format::extract_package(bytes, &payload_dir) {
        Ok(extracted) => extracted,
        Err(error) => {
            let _ = std::fs::remove_dir_all(&dir);
            return Err(error);
        }
    };
    let result: anyhow::Result<InspectReport> = (|| {
        let mut state = StagedState {
            manifest: extracted.manifest,
            issues: extracted.issues,
            digest: None,
            share_id: None,
        };
        if shares::supported(state.manifest.kind) && state.issues.is_empty() {
            if let Err(error) = payload::validate_resource(&state.manifest, &payload_dir) {
                state.issues.push(error.to_string());
            } else {
                state.digest = Some(format::sha256_hex(bytes));
                std::fs::write(dir.join(shares::ARCHIVE), bytes)?;
                std::fs::remove_dir_all(&payload_dir)?;
            }
        }
        crate::util::atomic_write(&dir.join(STAGED_PACKAGE), &serde_json::to_vec(&state)?)?;
        Ok(report(&staging_id, &state, &payload_dir))
    })();
    if result.is_err() {
        discard_staging(&staging_id);
    }
    result
}

pub fn install(staging_id: &str, conflict: ConflictMode) -> anyhow::Result<InstallOutcome> {
    let dir = staging_dir(staging_id)
        .ok_or_else(|| anyhow::anyhow!("the package upload expired; import it again"))?;
    let raw = std::fs::read(dir.join(STAGED_PACKAGE)).context("staged package is incomplete")?;
    let state: StagedState = serde_json::from_slice(&raw)?;
    let payload_dir = dir.join(STAGED_PAYLOAD);
    let checked = report(staging_id, &state, &payload_dir);
    if !checked.integrity_ok {
        bail!("package integrity check failed: {}", checked.issues.join("; "));
    }
    if let Some(failed) = checked.audits.iter().find(|audit| !audit.clean) {
        bail!(
            "skill `{}` failed the security scan: {}",
            failed.name,
            failed.findings.join("; ")
        );
    }
    if shares::supported(state.manifest.kind) {
        return shares::install(staging_id, conflict);
    }
    let outcome = payload::install(&state.manifest, &payload_dir, conflict);
    let _ = std::fs::remove_dir_all(&dir);
    outcome
}
