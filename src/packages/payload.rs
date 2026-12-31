// SPDX-License-Identifier: MIT
// Copyright (c) 2025-2026 SenWeaver
// Licensed under the MIT License.

use std::path::{Path, PathBuf};

use anyhow::{bail, Context};
use serde::{Deserialize, Serialize};

use super::format::{read_tree, safe_relative};
use super::{ConflictMode, InstallOutcome, PackageKind, PackageManifest};
use crate::skills::archive::SkillAudit;

const KNOWLEDGE_BASE_FILE: &str = "knowledge-base.json";
const COLLECTION_FILE: &str = "collection.json";

#[derive(Debug, Serialize, Deserialize)]
#[serde(rename_all = "camelCase", deny_unknown_fields)]
struct KnowledgeBasePayload {
    name: String,
    #[serde(default)]
    description: String,
    #[serde(default = "default_true")]
    vector_search: bool,
    #[serde(default)]
    documents: Vec<PayloadFile>,
}

#[derive(Debug, Serialize, Deserialize)]
#[serde(rename_all = "camelCase", deny_unknown_fields)]
struct PayloadFile {
    file: String,
    name: String,
}

#[derive(Debug, Serialize, Deserialize)]
#[serde(rename_all = "camelCase", deny_unknown_fields)]
struct CollectionPayload {
    name: String,
    #[serde(default)]
    description: String,
    #[serde(default)]
    items: Vec<CollectionEntry>,
}

#[derive(Debug, Serialize, Deserialize)]
#[serde(rename_all = "camelCase", deny_unknown_fields)]
struct CollectionEntry {
    file: String,
    title: String,
    #[serde(default)]
    tags: Vec<String>,
    #[serde(default)]
    favorite: bool,
}

fn default_true() -> bool {
    true
}

fn library() -> anyhow::Result<std::sync::Arc<crate::library::LibraryStore>> {
    crate::library::global().ok_or_else(|| anyhow::anyhow!("the library is unavailable"))
}

fn find_skill_dir(name: &str) -> anyhow::Result<PathBuf> {
    let svc = crate::services::try_get_services()
        .ok_or_else(|| anyhow::anyhow!("services are not initialised"))?;
    let config = svc.config();
    let skill = crate::skills::load_skills_with_config(&config.workspace_dir, &config)
        .into_iter()
        .find(|skill| skill.name == name)
        .ok_or_else(|| anyhow::anyhow!("skill `{name}` not found"))?;
    let location = skill
        .location
        .ok_or_else(|| anyhow::anyhow!("skill `{name}` has no folder"))?;
    let dir = if location.is_dir() {
        location
    } else {
        location
            .parent()
            .map(Path::to_path_buf)
            .ok_or_else(|| anyhow::anyhow!("skill `{name}` has no folder"))?
    };
    Ok(dir)
}

fn collect_expert(id: &str) -> anyhow::Result<(PackageManifest, Vec<(String, Vec<u8>)>)> {
    let store = crate::experts::global();
    let expert = store
        .get(id)
        .ok_or_else(|| anyhow::anyhow!("expert `{id}` not found"))?;
    let files = store.files(&expert)?;
    let mut manifest = PackageManifest::new(
        PackageKind::Expert,
        &expert.manifest.id,
        expert.manifest.name.primary(),
    );
    manifest.version = expert.manifest.version.clone();
    manifest.author = expert.manifest.author.clone();
    manifest.description = expert.manifest.description.primary().to_string();
    Ok((manifest, files))
}

fn collect_skill(name: &str) -> anyhow::Result<(PackageManifest, Vec<(String, Vec<u8>)>)> {
    let dir = find_skill_dir(name)?;
    let files: Vec<(String, Vec<u8>)> = read_tree(&dir)?
        .into_iter()
        .filter(|(rel, _)| !rel.split('/').any(|segment| segment == ".git"))
        .collect();
    let audit = crate::skills::archive::audit_dir(&dir, &dir);
    let mut manifest = PackageManifest::new(PackageKind::Skill, name, name);
    manifest.description = audit.description;
    Ok((manifest, files))
}

fn read_resource_file(path: &Path, total: &mut u64) -> anyhow::Result<Vec<u8>> {
    use std::io::Read;
    let meta = std::fs::symlink_metadata(path)?;
    let budget = super::format::MAX_UNPACKED_BYTES.saturating_sub(*total);
    if !meta.is_file() || meta.len() > budget {
        bail!("resource file is invalid or exceeds the package limit");
    }
    let mut bytes = Vec::new();
    std::fs::File::open(path)?.take(meta.len() + 1).read_to_end(&mut bytes)?;
    if bytes.len() as u64 != meta.len() {
        bail!("file changed during export");
    }
    *total += meta.len();
    Ok(bytes)
}

fn collect_knowledge_base(id: &str) -> anyhow::Result<(PackageManifest, Vec<(String, Vec<u8>)>)> {
    let manager = crate::knowledge_base::global();
    let meta = manager
        .meta(id)
        .ok_or_else(|| anyhow::anyhow!("knowledge base `{id}` not found"))?;
    let mut files: Vec<(String, Vec<u8>)> = Vec::new();
    let mut documents: Vec<PayloadFile> = Vec::new();
    let store = manager.store(id)?;
    let root = store.files_dir();
    if root.try_exists()? && !std::fs::symlink_metadata(&root)?.is_dir() {
        bail!("invalid knowledge base files directory");
    }
    let records = store.try_list_documents()?;
    if records.len() + 2 > super::format::MAX_ENTRIES {
        bail!("too many documents to export");
    }
    let mut total = 0;
    for (index, doc) in records.into_iter().enumerate() {
        if !crate::knowledge_base::manager::valid_id(&doc.id)
            || !std::fs::symlink_metadata(&doc.stored_path)?.is_file()
            || !std::fs::canonicalize(&doc.stored_path)?.starts_with(std::fs::canonicalize(&root)?)
        {
            bail!("knowledge base document is missing or not a regular file");
        }
        let bytes = read_resource_file(Path::new(&doc.stored_path), &mut total)
            .with_context(|| format!("cannot read document `{}`", doc.name))?;
        if super::format::sha256_hex(&bytes) != doc.sha256 {
            bail!("knowledge base document changed since import");
        }
        let file = format!(
            "documents/{:04}-{}",
            index + 1,
            crate::knowledge_base::manager::sanitize_file_name(&doc.name)
        );
        documents.push(PayloadFile {
            file: file.clone(),
            name: crate::knowledge_base::manager::sanitize_file_name(&doc.name),
        });
        files.push((file, bytes));
    }
    let payload = KnowledgeBasePayload {
        name: meta.name.clone(),
        description: meta.description.clone(),
        vector_search: meta.vector_search,
        documents,
    };
    files.push((KNOWLEDGE_BASE_FILE.to_string(), serde_json::to_vec_pretty(&payload)?));
    let mut manifest = PackageManifest::new(PackageKind::KnowledgeBase, &meta.id, &meta.name);
    manifest.description = meta.description;
    Ok((manifest, files))
}

fn collect_collection(id: &str) -> anyhow::Result<(PackageManifest, Vec<(String, Vec<u8>)>)> {
    let store = library()?;
    let collection = store
        .collection(id)
        .ok_or_else(|| anyhow::anyhow!("collection `{id}` not found"))?;
    let mut files: Vec<(String, Vec<u8>)> = Vec::new();
    let mut items: Vec<CollectionEntry> = Vec::new();
    let ids = store.try_collection_item_ids(id)?;
    if ids.len() as u64 != collection.item_count {
        bail!("collection changed during export; try again");
    }
    if ids.len() + 2 > super::format::MAX_ENTRIES {
        bail!("too many collection items to export");
    }
    let mut total = 0;
    for (index, item_id) in ids.into_iter().enumerate() {
        let item = store.get(&item_id).context("collection item not found")?;
        if !item.exists || !std::fs::symlink_metadata(&item.path)?.is_file() {
            bail!("collection file is missing or not a regular file");
        }
        let bytes = read_resource_file(Path::new(&item.path), &mut total)
            .with_context(|| format!("cannot read `{}`", item.file_name))?;
        let file = format!(
            "items/{:04}/{}",
            index + 1,
            crate::knowledge_base::manager::sanitize_file_name(&item.file_name)
        );
        items.push(CollectionEntry {
            file: file.clone(),
            title: item.title.clone(),
            tags: item.tags.clone(),
            favorite: item.favorite,
        });
        files.push((file, bytes));
    }
    let payload = CollectionPayload {
        name: collection.name.clone(),
        description: collection.description.clone(),
        items,
    };
    files.push((COLLECTION_FILE.to_string(), serde_json::to_vec_pretty(&payload)?));
    let mut manifest = PackageManifest::new(PackageKind::Collection, &collection.id, &collection.name);
    manifest.description = collection.description;
    Ok((manifest, files))
}

pub fn collect(
    kind: PackageKind,
    id: &str,
) -> anyhow::Result<(PackageManifest, Vec<(String, Vec<u8>)>)> {
    match kind {
        PackageKind::Expert => collect_expert(id),
        PackageKind::Skill => collect_skill(id),
        PackageKind::KnowledgeBase => collect_knowledge_base(id),
        PackageKind::Collection => collect_collection(id),
    }
}

pub fn existing(manifest: &PackageManifest) -> (bool, Option<String>) {
    match manifest.kind {
        PackageKind::Expert => match crate::experts::global().get(&manifest.id) {
            Some(expert) => (true, Some(expert.manifest.name.primary().to_string())),
            None => (false, None),
        },
        PackageKind::Skill => {
            let name = crate::skills::archive::sanitize_skill_name(&manifest.id)
                .unwrap_or_else(|| manifest.id.clone());
            let exists = crate::skills::archive::user_skills_root()
                .is_some_and(|root| root.join(&name).exists());
            (exists, exists.then_some(name))
        }
        PackageKind::KnowledgeBase => match crate::knowledge_base::global().meta(&manifest.id) {
            Some(meta) => (true, Some(meta.name)),
            None => (false, None),
        },
        PackageKind::Collection => match crate::library::global()
            .and_then(|store| store.collection(&manifest.id))
        {
            Some(collection) => (true, Some(collection.name)),
            None => (false, None),
        },
    }
}

pub fn audit(kind: PackageKind, payload_dir: &Path) -> Vec<SkillAudit> {
    match kind {
        PackageKind::Skill => crate::skills::archive::audit_tree(payload_dir),
        PackageKind::Expert => {
            let skills = payload_dir.join(crate::experts::types::SKILLS_DIR);
            if skills.is_dir() {
                crate::skills::archive::audit_tree(&skills)
            } else {
                Vec::new()
            }
        }
        PackageKind::KnowledgeBase | PackageKind::Collection => Vec::new(),
    }
}

fn payload_path(payload_dir: &Path, rel: &str) -> anyhow::Result<PathBuf> {
    let relative =
        safe_relative(rel).ok_or_else(|| anyhow::anyhow!("package references an unsafe path: {rel}"))?;
    let path = payload_dir.join(relative);
    if !path.is_file() {
        bail!("package is missing `{rel}`");
    }
    Ok(path)
}

pub(super) fn validate_resource(manifest: &PackageManifest, root: &Path) -> anyhow::Result<()> {
    use crate::knowledge_base::{manager::sanitize_file_name, parse};
    use std::collections::HashMap;

    let mut files: HashMap<_, _> = manifest.files.iter().map(|f| (f.path.as_str(), f.size)).collect();
    let metadata = match manifest.kind {
        PackageKind::KnowledgeBase => KNOWLEDGE_BASE_FILE,
        PackageKind::Collection => COLLECTION_FILE,
        _ => bail!("only knowledge bases and collections can be shared"),
    };
    if !crate::knowledge_base::manager::valid_id(&manifest.id)
        || manifest.name.trim().is_empty()
        || manifest.format_version != super::FORMAT_VERSION
        || files.remove(metadata).is_none_or(|size| size > 8 * 1024 * 1024)
    {
        bail!("invalid resource metadata");
    }
    let raw = std::fs::read(root.join(metadata))?;
    if manifest.kind == PackageKind::KnowledgeBase {
        let data: KnowledgeBasePayload = serde_json::from_slice(&raw)?;
        if data.name != manifest.name || data.description != manifest.description {
            bail!("knowledge base metadata mismatch");
        }
        for (i, doc) in data.documents.iter().enumerate() {
            if doc.name != sanitize_file_name(&doc.name)
                || doc.file != format!("documents/{:04}-{}", i + 1, doc.name)
                || !parse::supported_extension(Path::new(&doc.name))
                || files.remove(doc.file.as_str()).is_none_or(|size| size > parse::MAX_SOURCE_BYTES)
            {
                bail!("invalid or missing knowledge base document");
            }
        }
    } else {
        let data: CollectionPayload = serde_json::from_slice(&raw)?;
        if data.name != manifest.name || data.description != manifest.description {
            bail!("collection metadata mismatch");
        }
        for (i, item) in data.items.iter().enumerate() {
            let name = sanitize_file_name(&item.file);
            if item.file != format!("items/{:04}/{name}", i + 1)
                || files.remove(item.file.as_str()).is_none()
            {
                bail!("invalid or missing collection item");
            }
        }
    }
    if !files.is_empty() {
        bail!("resource package contains unrelated files");
    }
    Ok(())
}

fn install_knowledge_base(
    manifest: &PackageManifest,
    payload_dir: &Path,
    conflict: ConflictMode,
) -> anyhow::Result<InstallOutcome> {
    let raw = std::fs::read(payload_dir.join(KNOWLEDGE_BASE_FILE))
        .context("package has no knowledge-base.json")?;
    let payload: KnowledgeBasePayload = serde_json::from_slice(&raw)?;
    let manager = crate::knowledge_base::global();
    let id_ok = crate::knowledge_base::manager::valid_id(&manifest.id);
    let exists = id_ok && manager.meta(&manifest.id).is_some();
    let (meta, status) = match (exists, conflict) {
        (true, ConflictMode::Abort) => {
            bail!("knowledge base `{}` already exists", manifest.id)
        }
        (true, ConflictMode::Overwrite) => {
            manager.delete(&manifest.id)?;
            (
                manager.create_with_id(&manifest.id, &payload.name, &payload.description)?,
                "overwritten",
            )
        }
        (true, ConflictMode::Rename) => (
            manager.create(&payload.name, &payload.description)?,
            "renamed",
        ),
        (false, _) if id_ok => (
            manager.create_with_id(&manifest.id, &payload.name, &payload.description)?,
            "installed",
        ),
        (false, _) => (
            manager.create(&payload.name, &payload.description)?,
            "installed",
        ),
    };
    let result: anyhow::Result<()> = (|| {
        if !payload.vector_search {
            manager.update(
                &meta.id,
                crate::knowledge_base::KnowledgeBasePatch {
                    vector_search: Some(false),
                    ..Default::default()
                },
            )?;
        }
        for document in &payload.documents {
            let source = payload_path(payload_dir, &document.file)?;
            manager.add_bytes(&meta.id, &document.name, &std::fs::read(source)?)?;
        }
        Ok(())
    })();
    if let Err(error) = result {
        let _ = manager.delete(&meta.id);
        return Err(error);
    }
    Ok(InstallOutcome {
        kind: PackageKind::KnowledgeBase,
        id: meta.id,
        name: meta.name,
        status,
    })
}

fn install_collection(
    manifest: &PackageManifest,
    payload_dir: &Path,
    conflict: ConflictMode,
) -> anyhow::Result<InstallOutcome> {
    let raw = std::fs::read(payload_dir.join(COLLECTION_FILE)).context("package has no collection.json")?;
    let payload: CollectionPayload = serde_json::from_slice(&raw)?;
    let store = library()?;
    let id_ok = crate::library::store::valid_id(&manifest.id);
    let exists = id_ok && store.collection(&manifest.id).is_some();
    let (collection, status) = match (exists, conflict) {
        (true, ConflictMode::Abort) => bail!("collection `{}` already exists", manifest.id),
        (true, ConflictMode::Overwrite) => {
            store.delete_collection(&manifest.id)?;
            (
                store.create_collection_with_id(&manifest.id, &payload.name, &payload.description)?,
                "overwritten",
            )
        }
        (true, ConflictMode::Rename) => (
            store.create_collection(&payload.name, &payload.description)?,
            "renamed",
        ),
        (false, _) if id_ok => (
            store.create_collection_with_id(&manifest.id, &payload.name, &payload.description)?,
            "installed",
        ),
        (false, _) => (
            store.create_collection(&payload.name, &payload.description)?,
            "installed",
        ),
    };
    let result: anyhow::Result<()> = (|| {
        for entry in &payload.items {
            let source = payload_path(payload_dir, &entry.file)?;
            let (item, created) = store.import_file_with_status(
                &source,
                crate::library::ImportOptions {
                    title: Some(entry.title.clone()),
                    tags: entry.tags.clone(),
                    collection_id: Some(collection.id.clone()),
                    ..Default::default()
                },
            )?;
            if created && entry.favorite && !item.favorite {
                store.update(
                    &item.id,
                    crate::library::ItemPatch {
                        favorite: Some(true),
                        ..Default::default()
                    },
                )?;
            }
        }
        Ok(())
    })();
    if let Err(error) = result {
        let _ = store.delete_collection(&collection.id);
        return Err(error);
    }
    Ok(InstallOutcome {
        kind: PackageKind::Collection,
        id: collection.id,
        name: collection.name,
        status,
    })
}

pub fn install(
    manifest: &PackageManifest,
    payload_dir: &Path,
    conflict: ConflictMode,
) -> anyhow::Result<InstallOutcome> {
    match manifest.kind {
        PackageKind::Expert => {
            let store = crate::experts::global();
            let existed = store.get(&manifest.id).is_some();
            let files = read_tree(payload_dir)?;
            let expert = store.install_files(&files, conflict)?;
            let status = if !existed {
                "installed"
            } else if expert.manifest.id == manifest.id {
                "overwritten"
            } else {
                "renamed"
            };
            Ok(InstallOutcome {
                kind: PackageKind::Expert,
                id: expert.manifest.id.clone(),
                name: expert.manifest.name.primary().to_string(),
                status,
            })
        }
        PackageKind::Skill => {
            let installed = crate::skills::archive::install_dir(payload_dir, conflict)?;
            Ok(InstallOutcome {
                kind: PackageKind::Skill,
                id: installed.name.clone(),
                name: installed.name,
                status: installed.status,
            })
        }
        PackageKind::KnowledgeBase => install_knowledge_base(manifest, payload_dir, conflict),
        PackageKind::Collection => install_collection(manifest, payload_dir, conflict),
    }
}
