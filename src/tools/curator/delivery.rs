// SPDX-License-Identifier: MIT
// Copyright (c) 2025-2026 SenWeaver
// Licensed under the MIT License.

use serde::{Deserialize, Serialize};
use std::path::Path;

pub const RECORD_FILE: &str = "delivery.json";

#[derive(Debug, Clone, Default, Serialize, Deserialize, PartialEq, Eq)]
pub struct DocxRecord {
    pub final_md_sha256: String,
    pub docx_sha256: String,
    pub with_diagrams: bool,
}

#[derive(Debug, Clone, Copy, PartialEq, Eq)]
pub enum DocxFreshness {
    Missing,
    Current,
    Stale,
    Edited,
    Unknown,
}

impl DocxFreshness {
    pub fn label(self) -> &'static str {
        match self {
            Self::Missing => "missing",
            Self::Current => "current",
            Self::Stale => "stale",
            Self::Edited => "edited",
            Self::Unknown => "unknown",
        }
    }
}

fn file_sha256(path: &Path) -> std::io::Result<String> {
    use sha2::Digest;
    let mut file = std::fs::File::open(path)?;
    let mut hasher = sha2::Sha256::new();
    std::io::copy(&mut file, &mut hasher)?;
    Ok(hex::encode(hasher.finalize()))
}

pub fn record_docx(document_dir: &Path, with_diagrams: bool) -> std::io::Result<()> {
    let record = DocxRecord {
        final_md_sha256: file_sha256(&document_dir.join("final.md"))?,
        docx_sha256: file_sha256(&document_dir.join("final.docx"))?,
        with_diagrams,
    };
    let bytes = serde_json::to_vec_pretty(&record).map_err(std::io::Error::other)?;
    crate::util::atomic_write(&document_dir.join(RECORD_FILE), &bytes)
}

pub fn docx_freshness(document_dir: &Path) -> DocxFreshness {
    let docx_path = document_dir.join("final.docx");
    if !docx_path.is_file() {
        return DocxFreshness::Missing;
    }
    let record = std::fs::read(document_dir.join(RECORD_FILE))
        .ok()
        .and_then(|raw| serde_json::from_slice::<DocxRecord>(&raw).ok());
    let Some(record) = record else {
        return DocxFreshness::Unknown;
    };
    match file_sha256(&docx_path) {
        Ok(hash) if hash == record.docx_sha256 => {}
        Ok(_) => return DocxFreshness::Edited,
        Err(_) => return DocxFreshness::Unknown,
    }
    let final_unchanged = file_sha256(&document_dir.join("final.md"))
        .is_ok_and(|hash| hash == record.final_md_sha256);
    if final_unchanged && record.with_diagrams {
        DocxFreshness::Current
    } else {
        DocxFreshness::Stale
    }
}
