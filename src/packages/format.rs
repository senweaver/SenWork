// SPDX-License-Identifier: MIT
// Copyright (c) 2025-2026 SenWeaver
// Licensed under the MIT License.

use std::collections::BTreeMap;
use std::io::{Cursor, Read, Write};
use std::path::{Component, Path, PathBuf};

use anyhow::{bail, Context};
use sha2::{Digest, Sha256};

use super::{PackageFile, PackageManifest, FORMAT_NAME, FORMAT_VERSION};

pub const MANIFEST_NAME: &str = "manifest.json";
pub const PAYLOAD_PREFIX: &str = "payload/";
pub const MAX_PACKAGE_BYTES: u64 = 512 * 1024 * 1024;
pub(super) const MAX_ENTRIES: usize = 20_000;
pub(super) const MAX_UNPACKED_BYTES: u64 = 2 * 1024 * 1024 * 1024;
const MAX_MANIFEST_BYTES: u64 = 8 * 1024 * 1024;

pub fn sha256_hex(bytes: &[u8]) -> String {
    hex::encode(Sha256::digest(bytes))
}

pub fn safe_relative(raw: &str) -> Option<PathBuf> {
    let normalized = raw.replace('\\', "/");
    let trimmed = normalized.trim_start_matches('/');
    if trimmed.is_empty() || trimmed.contains(':') || trimmed.contains('\0') {
        return None;
    }
    let path = PathBuf::from(trimmed);
    path.components()
        .all(|component| matches!(component, Component::Normal(_)))
        .then_some(path)
}

fn portable_component(part: &str) -> bool {
    let stem = part.split('.').next().unwrap_or_default().trim_end().to_ascii_uppercase();
    !part.is_empty()
        && !part.ends_with(['.', ' '])
        && !part.chars().any(|c| c.is_control() || matches!(c, '<' | '>' | ':' | '"' | '|' | '?' | '*'))
        && !matches!(stem.as_str(), "CON" | "PRN" | "AUX" | "NUL" | "CONIN$" | "CONOUT$")
        && !["COM", "LPT"].iter().any(|prefix| {
            stem.strip_prefix(*prefix).is_some_and(|suffix| {
                matches!(suffix, "1" | "2" | "3" | "4" | "5" | "6" | "7" | "8" | "9" | "¹" | "²" | "³")
            })
        })
}

fn options() -> zip::write::SimpleFileOptions {
    zip::write::SimpleFileOptions::default().compression_method(zip::CompressionMethod::Deflated)
}

pub fn write_package(
    manifest: &mut PackageManifest,
    files: &[(String, Vec<u8>)],
) -> anyhow::Result<Vec<u8>> {
    manifest.format = FORMAT_NAME.to_string();
    manifest.format_version = FORMAT_VERSION;
    manifest.files = files
        .iter()
        .map(|(path, bytes)| PackageFile {
            path: path.clone(),
            size: bytes.len() as u64,
            sha256: sha256_hex(bytes),
        })
        .collect();
    let mut writer = zip::ZipWriter::new(Cursor::new(Vec::new()));
    writer
        .start_file(MANIFEST_NAME, options())
        .context("cannot write package manifest")?;
    writer.write_all(&serde_json::to_vec_pretty(manifest)?)?;
    for (path, bytes) in files {
        if safe_relative(path).is_none() || !path.split('/').all(portable_component) {
            bail!("refusing to package unsafe path `{path}`");
        }
        writer
            .start_file(format!("{PAYLOAD_PREFIX}{path}"), options())
            .with_context(|| format!("cannot add `{path}` to the package"))?;
        writer.write_all(bytes)?;
    }
    let cursor = writer.finish().context("cannot finish package archive")?;
    Ok(cursor.into_inner())
}

pub struct ExtractedPackage {
    pub manifest: PackageManifest,
    pub issues: Vec<String>,
}

pub fn extract_package(bytes: &[u8], target: &Path) -> anyhow::Result<ExtractedPackage> {
    if bytes.len() as u64 > MAX_PACKAGE_BYTES {
        bail!("package is larger than {} MB", MAX_PACKAGE_BYTES / (1024 * 1024));
    }
    let mut archive =
        zip::ZipArchive::new(Cursor::new(bytes)).context("the file is not a valid .senpkg archive")?;
    if archive.len() > MAX_ENTRIES {
        bail!("package has too many entries ({})", archive.len());
    }
    std::fs::create_dir_all(target)?;
    let mut manifest_raw: Option<Vec<u8>> = None;
    let mut found: BTreeMap<String, (u64, String)> = BTreeMap::new();
    let mut issues: Vec<String> = Vec::new();
    let mut total: u64 = 0;
    for index in 0..archive.len() {
        let mut entry = archive.by_index(index)?;
        if entry.is_dir() {
            if safe_relative(entry.name().trim_end_matches('/')).is_none()
                || entry.name().starts_with(['/', '\\']) || entry.size() != 0
            {
                bail!("invalid package directory entry");
            }
            continue;
        }
        let name = entry.name().replace('\\', "/");
        if name == MANIFEST_NAME {
            if manifest_raw.is_some() {
                bail!("duplicate package manifest");
            }
            let mut raw = Vec::new();
            (&mut entry)
                .take(MAX_MANIFEST_BYTES + 1)
                .read_to_end(&mut raw)?;
            if raw.len() as u64 > MAX_MANIFEST_BYTES {
                bail!("package manifest is too large");
            }
            manifest_raw = Some(raw);
            continue;
        }
        let Some(rel) = name.strip_prefix(PAYLOAD_PREFIX) else {
            issues.push(format!("unexpected entry outside the payload: {name}"));
            continue;
        };
        let Some(relative) = safe_relative(rel) else {
            bail!("package contains an unsafe path: {name}");
        };
        if !rel.split('/').all(portable_component) {
            bail!("non-canonical package path");
        }
        let out_path = target.join(&relative);
        if let Some(parent) = out_path.parent() {
            std::fs::create_dir_all(parent)?;
        }
        let mut file = std::fs::File::create_new(&out_path)
            .with_context(|| format!("cannot create {}", out_path.display()))?;
        let mut hasher = Sha256::new();
        let mut buffer = vec![0u8; 64 * 1024];
        let mut written: u64 = 0;
        loop {
            let read = entry.read(&mut buffer)?;
            if read == 0 {
                break;
            }
            written += read as u64;
            total += read as u64;
            if total > MAX_UNPACKED_BYTES {
                bail!("package expands beyond the size limit");
            }
            hasher.update(&buffer[..read]);
            file.write_all(&buffer[..read])?;
        }
        found.insert(
            rel.trim_start_matches('/').to_string(),
            (written, hex::encode(hasher.finalize())),
        );
    }
    let raw = manifest_raw.ok_or_else(|| anyhow::anyhow!("package has no {MANIFEST_NAME}"))?;
    let manifest: PackageManifest =
        serde_json::from_slice(&raw).context("package manifest is not valid JSON")?;
    if manifest.format != FORMAT_NAME {
        bail!("not a .senpkg package (format `{}`)", manifest.format);
    }
    if manifest.format_version > FORMAT_VERSION {
        bail!(
            "package format version {} is newer than this app supports ({FORMAT_VERSION})",
            manifest.format_version
        );
    }
    if matches!(manifest.kind, super::PackageKind::Collection | super::PackageKind::KnowledgeBase)
        && serde_json::from_slice::<serde_json::Value>(&raw)? != serde_json::to_value(&manifest)?
    {
        issues.push("unexpected or incomplete resource manifest fields".to_string());
    }
    for listed in &manifest.files {
        match found.remove(&listed.path) {
            None => issues.push(format!("missing file: {}", listed.path)),
            Some((size, sha)) => {
                if size != listed.size {
                    issues.push(format!("size mismatch: {}", listed.path));
                } else if !sha.eq_ignore_ascii_case(&listed.sha256) {
                    issues.push(format!("checksum mismatch: {}", listed.path));
                }
            }
        }
    }
    for extra in found.keys() {
        issues.push(format!("file not listed in the manifest: {extra}"));
    }
    Ok(ExtractedPackage { manifest, issues })
}

pub fn extract_zip(bytes: &[u8], target: &Path, max_unpacked: u64) -> anyhow::Result<usize> {
    let mut archive = zip::ZipArchive::new(Cursor::new(bytes)).context("the file is not a valid zip archive")?;
    if archive.len() > MAX_ENTRIES {
        bail!("archive has too many entries ({})", archive.len());
    }
    std::fs::create_dir_all(target)?;
    let mut total: u64 = 0;
    let mut written_files = 0usize;
    for index in 0..archive.len() {
        let mut entry = archive.by_index(index)?;
        let name = entry.name().replace('\\', "/");
        if name.starts_with("__MACOSX/") || name.split('/').any(|segment| segment == ".DS_Store") {
            continue;
        }
        let Some(relative) = safe_relative(&name) else {
            bail!("archive contains an unsafe path: {name}");
        };
        let out_path = target.join(relative);
        if entry.is_dir() {
            std::fs::create_dir_all(&out_path)?;
            continue;
        }
        if let Some(parent) = out_path.parent() {
            std::fs::create_dir_all(parent)?;
        }
        let mut file = std::fs::File::create(&out_path)
            .with_context(|| format!("cannot create {}", out_path.display()))?;
        let budget = max_unpacked.saturating_sub(total);
        let copied = std::io::copy(&mut (&mut entry).take(budget.saturating_add(1)), &mut file)?;
        total += copied;
        if total > max_unpacked {
            bail!("archive expands beyond {} MB", max_unpacked / (1024 * 1024));
        }
        written_files += 1;
    }
    Ok(written_files)
}

pub fn read_tree(root: &Path) -> anyhow::Result<Vec<(String, Vec<u8>)>> {
    let mut out: Vec<(String, Vec<u8>)> = Vec::new();
    for path in crate::experts::walk_files(root)? {
        let Ok(relative) = path.strip_prefix(root) else {
            continue;
        };
        let rel = relative.to_string_lossy().replace('\\', "/");
        out.push((rel, std::fs::read(&path)?));
    }
    Ok(out)
}
