use std::fs;
use std::io::Read;
use std::path::{Path, PathBuf};

use anyhow::{Context, ensure};
use serde::{Deserialize, Serialize};

use super::{ConflictMode, InspectReport, InstallOutcome, PackageKind, StagedState, format, payload};

pub(super) const ARCHIVE: &str = "snapshot.senpkg";
const RECORD: &str = "share.json";
static RECORDS: parking_lot::Mutex<()> = parking_lot::Mutex::new(());

#[derive(Debug, Serialize, Deserialize, PartialEq, Eq)]
#[serde(rename_all = "lowercase")]
enum Direction {
    Published,
    Received,
}

#[derive(Debug, Serialize, Deserialize)]
#[serde(rename_all = "camelCase")]
pub struct Share {
    id: String,
    kind: PackageKind,
    direction: Direction,
    name: String,
    created_at: i64,
    digest: String,
    local_id: Option<String>,
}

pub(super) fn supported(kind: PackageKind) -> bool {
    matches!(kind, PackageKind::KnowledgeBase | PackageKind::Collection)
}

fn root() -> PathBuf {
    crate::config::schema::resolved_sen_dir_sync().join("packages").join("shares")
}

fn directory(id: &str) -> anyhow::Result<PathBuf> {
    ensure!(super::valid_staging_id(id), "invalid share id");
    let base = root();
    ensure!(fs::symlink_metadata(&base).is_ok_and(|m| m.is_dir()), "share not found");
    let dir = base.join(id);
    ensure!(fs::symlink_metadata(&dir).is_ok_and(|m| m.is_dir()), "share not found");
    Ok(dir)
}

fn load(id: &str) -> anyhow::Result<Share> {
    let path = directory(id)?.join(RECORD);
    let meta = fs::symlink_metadata(&path)?;
    ensure!(meta.is_file() && meta.len() <= 8 * 1024 * 1024, "invalid share record");
    let share: Share = serde_json::from_slice(&fs::read(path)?)?;
    ensure!(share.id == id && supported(share.kind), "invalid share record");
    Ok(share)
}

fn read_archive(dir: &Path, digest: &str) -> anyhow::Result<Vec<u8>> {
    let path = dir.join(ARCHIVE);
    let meta = fs::symlink_metadata(&path)?;
    ensure!(meta.is_file() && meta.len() <= format::MAX_PACKAGE_BYTES, "invalid snapshot size");
    let mut bytes = Vec::new();
    fs::File::open(path)?.take(format::MAX_PACKAGE_BYTES + 1).read_to_end(&mut bytes)?;
    ensure!(bytes.len() as u64 == meta.len() && format::sha256_hex(&bytes) == digest, "snapshot digest mismatch");
    Ok(bytes)
}

fn save(bytes: &[u8], report: &InspectReport, direction: Direction) -> anyhow::Result<Share> {
    ensure!(supported(report.kind) && report.installable, "package is not shareable");
    let share = Share {
        id: uuid::Uuid::new_v4().simple().to_string(),
        kind: report.kind,
        local_id: (direction == Direction::Published).then(|| report.id.clone()),
        direction,
        name: report.name.clone(),
        created_at: chrono::Utc::now().timestamp_millis(),
        digest: format::sha256_hex(bytes),
    };
    let base = root();
    fs::create_dir_all(&base)?;
    ensure!(fs::symlink_metadata(&base)?.is_dir(), "invalid shares directory");
    let tmp = tempfile::Builder::new().prefix(".pending-").tempdir_in(&base)?;
    crate::util::atomic_write(&tmp.path().join(ARCHIVE), bytes)?;
    crate::util::atomic_write(&tmp.path().join(RECORD), &serde_json::to_vec(&share)?)?;
    fs::rename(tmp.path(), base.join(&share.id))?;
    Ok(share)
}

pub fn list() -> anyhow::Result<Vec<Share>> {
    let _guard = RECORDS.lock();
    let mut shares = Vec::new();
    let base = root();
    if !base.try_exists()? {
        return Ok(shares);
    }
    ensure!(fs::symlink_metadata(&base)?.is_dir(), "invalid shares directory");
    for entry in fs::read_dir(base)? {
        let entry = entry?;
        let id = entry.file_name();
        let id = id.to_string_lossy();
        if super::valid_staging_id(&id) && entry.file_type()?.is_dir() {
            shares.push(load(&id)?);
        }
    }
    shares.sort_by_key(|s| std::cmp::Reverse(s.created_at));
    Ok(shares)
}

pub fn publish(kind: PackageKind, id: &str) -> anyhow::Result<Share> {
    ensure!(supported(kind) && crate::knowledge_base::manager::valid_id(id), "invalid share kind or id");
    let (_, bytes) = super::export(kind, id)?;
    let report = super::inspect(&bytes)?;
    super::discard_staging(&report.staging_id);
    ensure!(report.kind == kind && report.id == id, "exported resource mismatch");
    save(&bytes, &report, Direction::Published)
}

fn staged(id: &str) -> anyhow::Result<(StagedState, Vec<u8>)> {
    let dir = super::staging_dir(id).context("package upload expired")?;
    let meta = fs::symlink_metadata(&dir)?;
    ensure!(meta.is_dir() && meta.modified()?.elapsed().unwrap_or_default() <= super::STAGING_TTL, "package upload expired");
    let state: StagedState = serde_json::from_slice(&fs::read(dir.join(super::STAGED_PACKAGE))?)?;
    ensure!(state.issues.is_empty() && supported(state.manifest.kind), "not a checked resource package");
    let digest = state.digest.as_deref().context("inspect the resource package again")?;
    let bytes = read_archive(&dir, digest)?;
    Ok((state, bytes))
}

pub fn receive(staging_id: &str) -> anyhow::Result<Share> {
    let _guard = RECORDS.lock();
    let (state, bytes) = staged(staging_id)?;
    ensure!(state.share_id.is_none(), "this snapshot is already recorded");
    let checked = super::inspect(&bytes)?;
    super::discard_staging(&checked.staging_id);
    ensure!(checked.kind == state.manifest.kind && checked.id == state.manifest.id, "checked package mismatch");
    let digest = format::sha256_hex(&bytes);
    let base = root();
    if base.try_exists()? {
        ensure!(fs::symlink_metadata(&base)?.is_dir(), "invalid shares directory");
        for entry in fs::read_dir(&base)? {
            let entry = entry?;
            let id = entry.file_name();
            let id = id.to_string_lossy();
            if !super::valid_staging_id(&id) || !entry.file_type()?.is_dir() {
                continue;
            }
            let existing = load(&id)?;
            if existing.direction == Direction::Received && existing.digest == digest {
                super::discard_staging(staging_id);
                return Ok(existing);
            }
        }
    }
    let share = save(&bytes, &checked, Direction::Received)?;
    super::discard_staging(staging_id);
    Ok(share)
}

pub fn download(id: &str) -> anyhow::Result<Vec<u8>> {
    let share = load(id)?;
    read_archive(&directory(id)?, &share.digest)
}

pub fn inspect(id: &str) -> anyhow::Result<InspectReport> {
    let bytes = download(id)?;
    let checked = super::inspect(&bytes)?;
    let result: anyhow::Result<()> = (|| {
        let dir = super::staging_dir(&checked.staging_id).context("package upload expired")?;
        let path = dir.join(super::STAGED_PACKAGE);
        let mut state: StagedState = serde_json::from_slice(&fs::read(&path)?)?;
        ensure!(checked.installable && supported(checked.kind), "invalid snapshot");
        state.share_id = Some(id.to_owned());
        crate::util::atomic_write(&path, &serde_json::to_vec(&state)?)?;
        Ok(())
    })();
    if let Err(error) = result {
        super::discard_staging(&checked.staging_id);
        return Err(error);
    }
    Ok(checked)
}

pub(super) fn install(staging_id: &str, conflict: ConflictMode) -> anyhow::Result<InstallOutcome> {
    let _guard = RECORDS.lock();
    let (state, mut bytes) = staged(staging_id)?;
    let mut share = state.share_id.as_deref().map(load).transpose()?;
    if let Some(record) = &share {
        ensure!(conflict != ConflictMode::Overwrite, "a share cannot overwrite a local resource");
        ensure!(Some(&record.digest) == state.digest.as_ref(), "share digest mismatch");
        ensure!(record.kind == state.manifest.kind, "share kind mismatch");
        drop(bytes);
        bytes = read_archive(&directory(&record.id)?, &record.digest)?;
    }
    let dir = super::staging_dir(staging_id).context("package upload expired")?;
    let tmp = tempfile::tempdir_in(dir)?;
    let package = format::extract_package(&bytes, tmp.path())?;
    ensure!(package.issues.is_empty() && supported(package.manifest.kind), "package integrity check failed");
    payload::validate_resource(&package.manifest, tmp.path())?;
    drop(bytes);
    let outcome = payload::install(&package.manifest, tmp.path(), conflict)?;
    drop(tmp);
    super::discard_staging(staging_id);
    if let Some(record) = share.as_mut() {
        record.local_id = Some(outcome.id.clone());
        crate::util::atomic_write(&directory(&record.id)?.join(RECORD), &serde_json::to_vec(record)?)?;
    }
    Ok(outcome)
}

pub fn delete(id: &str) -> anyhow::Result<()> {
    let _guard = RECORDS.lock();
    let dir = directory(id)?;
    let tombstone = tempfile::Builder::new().prefix(".deleted-").tempdir_in(root())?;
    fs::rename(dir, tombstone.path().join(id))?;
    tombstone.close()?;
    Ok(())
}
