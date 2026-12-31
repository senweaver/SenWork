// SPDX-License-Identifier: MIT
// Copyright (c) 2025-2026 SenWeaver
// Licensed under the MIT License.

use std::path::{Path, PathBuf};

use anyhow::Context;
use parking_lot::Mutex;
use rusqlite::{params, Connection, OptionalExtension};

use super::text;
use super::types::{DocStatus, DocumentRecord, KnowledgeBaseStats};

pub const DB_FILE: &str = "kb.sqlite";

pub struct ChunkInput {
    pub heading: Option<String>,
    pub text: String,
    pub embedding: Option<Vec<f32>>,
}

#[derive(Debug, Clone)]
pub struct ChunkRow {
    pub rowid: i64,
    pub doc_id: String,
    pub ord: u64,
    pub heading: Option<String>,
    pub text: String,
}

pub struct KbStore {
    conn: Mutex<Connection>,
    dir: PathBuf,
}

fn now_ms() -> i64 {
    chrono::Utc::now().timestamp_millis()
}

pub fn encode_vector(vector: &[f32]) -> Vec<u8> {
    let mut out = Vec::with_capacity(vector.len() * 4);
    for value in vector {
        out.extend_from_slice(&value.to_le_bytes());
    }
    out
}

pub fn decode_vector(bytes: &[u8]) -> Vec<f32> {
    bytes
        .chunks_exact(4)
        .map(|chunk| f32::from_le_bytes([chunk[0], chunk[1], chunk[2], chunk[3]]))
        .collect()
}

fn row_to_document(row: &rusqlite::Row<'_>) -> rusqlite::Result<DocumentRecord> {
    let status: String = row.get(7)?;
    Ok(DocumentRecord {
        id: row.get(0)?,
        name: row.get(1)?,
        source_path: row.get(2)?,
        source_url: row.get(3)?,
        stored_path: row.get(4)?,
        size: row.get::<_, i64>(5)?.max(0) as u64,
        sha256: row.get(6)?,
        status: DocStatus::parse(&status),
        error: row.get(8)?,
        chunk_count: row.get::<_, i64>(9)?.max(0) as u64,
        embedded: row.get::<_, i64>(10)? != 0,
        created_at: row.get(11)?,
        updated_at: row.get(12)?,
    })
}

const DOC_COLUMNS: &str = "id, name, source_path, source_url, stored_path, size, sha256, status, \
                           error, chunk_count, embedded, created_at, updated_at";

impl KbStore {
    pub fn open(dir: &Path) -> anyhow::Result<Self> {
        std::fs::create_dir_all(dir)
            .with_context(|| format!("cannot create knowledge base dir {}", dir.display()))?;
        let conn = Connection::open(dir.join(DB_FILE))
            .with_context(|| format!("cannot open knowledge base db in {}", dir.display()))?;
        conn.execute_batch(
            "PRAGMA journal_mode = WAL;
             PRAGMA synchronous = NORMAL;
             PRAGMA busy_timeout = 5000;
             CREATE TABLE IF NOT EXISTS documents (
                id          TEXT PRIMARY KEY,
                name        TEXT NOT NULL,
                source_path TEXT,
                source_url  TEXT,
                stored_path TEXT NOT NULL,
                size        INTEGER NOT NULL DEFAULT 0,
                sha256      TEXT NOT NULL,
                status      TEXT NOT NULL,
                error       TEXT,
                chunk_count INTEGER NOT NULL DEFAULT 0,
                embedded    INTEGER NOT NULL DEFAULT 0,
                created_at  INTEGER NOT NULL,
                updated_at  INTEGER NOT NULL
             );
             CREATE INDEX IF NOT EXISTS idx_documents_sha ON documents(sha256);
             CREATE TABLE IF NOT EXISTS chunks (
                rowid     INTEGER PRIMARY KEY AUTOINCREMENT,
                doc_id    TEXT NOT NULL,
                ord       INTEGER NOT NULL,
                heading   TEXT,
                text      TEXT NOT NULL,
                embedding BLOB
             );
             CREATE INDEX IF NOT EXISTS idx_chunks_doc ON chunks(doc_id, ord);
             CREATE VIRTUAL TABLE IF NOT EXISTS chunks_fts USING fts5(heading, terms);
             CREATE TABLE IF NOT EXISTS meta (
                key   TEXT PRIMARY KEY,
                value TEXT NOT NULL
             );",
        )
        .context("cannot initialize knowledge base schema")?;
        let has_source_url = {
            let mut stmt = conn.prepare("PRAGMA table_info(documents)")?;
            let columns = stmt.query_map([], |row| row.get::<_, String>(1))?;
            columns.flatten().any(|name| name == "source_url")
        };
        if !has_source_url {
            conn.execute("ALTER TABLE documents ADD COLUMN source_url TEXT", [])?;
        }
        let fts_has_heading = {
            let mut stmt = conn.prepare("PRAGMA table_info(chunks_fts)")?;
            let columns = stmt.query_map([], |row| row.get::<_, String>(1))?;
            columns.flatten().any(|name| name == "heading")
        };
        if !fts_has_heading {
            conn.execute_batch(
                "DROP TABLE IF EXISTS chunks_fts;
                 CREATE VIRTUAL TABLE chunks_fts USING fts5(heading, terms);",
            )?;
            let rows: Vec<(i64, Option<String>, String)> = {
                let mut stmt = conn.prepare("SELECT rowid, heading, text FROM chunks")?;
                let mapped =
                    stmt.query_map([], |row| Ok((row.get(0)?, row.get(1)?, row.get(2)?)))?;
                mapped.collect::<rusqlite::Result<Vec<_>>>()?
            };
            let mut insert = conn.prepare(
                "INSERT INTO chunks_fts(rowid, heading, terms) VALUES (?1, ?2, ?3)",
            )?;
            for (rowid, heading, body) in rows {
                insert.execute(params![
                    rowid,
                    text::index_terms(heading.as_deref().unwrap_or("")),
                    text::index_terms(&body)
                ])?;
            }
        }
        Ok(Self {
            conn: Mutex::new(conn),
            dir: dir.to_path_buf(),
        })
    }

    pub fn dir(&self) -> &Path {
        &self.dir
    }

    pub fn files_dir(&self) -> PathBuf {
        self.dir.join("files")
    }

    fn bump_version(conn: &Connection) -> rusqlite::Result<()> {
        conn.execute(
            "INSERT INTO meta(key, value) VALUES('version', '1')
             ON CONFLICT(key) DO UPDATE SET value = CAST(CAST(value AS INTEGER) + 1 AS TEXT)",
            [],
        )?;
        Ok(())
    }

    pub fn version(&self) -> i64 {
        let conn = self.conn.lock();
        conn.query_row("SELECT value FROM meta WHERE key = 'version'", [], |row| {
            row.get::<_, String>(0)
        })
        .optional()
        .ok()
        .flatten()
        .and_then(|raw| raw.parse::<i64>().ok())
        .unwrap_or(0)
    }

    pub fn insert_document(&self, doc: &DocumentRecord) -> anyhow::Result<()> {
        let conn = self.conn.lock();
        conn.execute(
            "INSERT INTO documents (id, name, source_path, source_url, stored_path, size, sha256,
                                    status, error, chunk_count, embedded, created_at, updated_at)
             VALUES (?1, ?2, ?3, ?4, ?5, ?6, ?7, ?8, ?9, ?10, ?11, ?12, ?13)",
            params![
                doc.id,
                doc.name,
                doc.source_path,
                doc.source_url,
                doc.stored_path,
                doc.size as i64,
                doc.sha256,
                doc.status.as_str(),
                doc.error,
                doc.chunk_count as i64,
                i64::from(doc.embedded),
                doc.created_at,
                doc.updated_at
            ],
        )?;
        Ok(())
    }

    pub fn find_by_sha(&self, sha256: &str) -> Option<DocumentRecord> {
        let conn = self.conn.lock();
        conn.query_row(
            &format!("SELECT {DOC_COLUMNS} FROM documents WHERE sha256 = ?1 LIMIT 1"),
            params![sha256],
            row_to_document,
        )
        .optional()
        .ok()
        .flatten()
    }

    pub fn get_document(&self, id: &str) -> Option<DocumentRecord> {
        let conn = self.conn.lock();
        conn.query_row(
            &format!("SELECT {DOC_COLUMNS} FROM documents WHERE id = ?1"),
            params![id],
            row_to_document,
        )
        .optional()
        .ok()
        .flatten()
    }

    pub fn list_documents(&self) -> Vec<DocumentRecord> {
        self.try_list_documents().unwrap_or_default()
    }

    pub(crate) fn try_list_documents(&self) -> anyhow::Result<Vec<DocumentRecord>> {
        let conn = self.conn.lock();
        let mut stmt = conn.prepare(&format!(
            "SELECT {DOC_COLUMNS} FROM documents ORDER BY created_at DESC"
        ))?;
        let rows = stmt.query_map([], row_to_document)?;
        Ok(rows.collect::<rusqlite::Result<_>>()?)
    }

    pub fn documents_with_status(&self, statuses: &[DocStatus]) -> Vec<String> {
        self.list_documents()
            .into_iter()
            .filter(|doc| statuses.contains(&doc.status))
            .map(|doc| doc.id)
            .collect()
    }

    pub fn set_status(&self, id: &str, status: DocStatus, error: Option<&str>) {
        let conn = self.conn.lock();
        let _ = conn.execute(
            "UPDATE documents SET status = ?2, error = ?3, updated_at = ?4 WHERE id = ?1",
            params![id, status.as_str(), error, now_ms()],
        );
    }

    pub fn replace_chunks(&self, doc_id: &str, chunks: &[ChunkInput]) -> anyhow::Result<()> {
        let mut conn = self.conn.lock();
        let tx = conn.transaction()?;
        tx.execute(
            "DELETE FROM chunks_fts WHERE rowid IN (SELECT rowid FROM chunks WHERE doc_id = ?1)",
            params![doc_id],
        )?;
        tx.execute("DELETE FROM chunks WHERE doc_id = ?1", params![doc_id])?;
        let mut embedded = !chunks.is_empty();
        {
            let mut insert_chunk = tx.prepare(
                "INSERT INTO chunks (doc_id, ord, heading, text, embedding) VALUES (?1, ?2, ?3, ?4, ?5)",
            )?;
            let mut insert_fts = tx.prepare(
                "INSERT INTO chunks_fts (rowid, heading, terms) VALUES (?1, ?2, ?3)",
            )?;
            for (ord, chunk) in chunks.iter().enumerate() {
                let blob = chunk.embedding.as_deref().map(encode_vector);
                if blob.is_none() {
                    embedded = false;
                }
                insert_chunk.execute(params![
                    doc_id,
                    ord as i64,
                    chunk.heading,
                    chunk.text,
                    blob
                ])?;
                let rowid = tx.last_insert_rowid();
                insert_fts.execute(params![
                    rowid,
                    text::index_terms(chunk.heading.as_deref().unwrap_or("")),
                    text::index_terms(&chunk.text)
                ])?;
            }
        }
        tx.execute(
            "UPDATE documents SET status = 'ready', error = NULL, chunk_count = ?2, embedded = ?3,
                                  updated_at = ?4 WHERE id = ?1",
            params![doc_id, chunks.len() as i64, i64::from(embedded), now_ms()],
        )?;
        Self::bump_version(&tx)?;
        tx.commit()?;
        Ok(())
    }

    pub fn delete_document(&self, doc_id: &str) -> anyhow::Result<Option<DocumentRecord>> {
        let existing = self.get_document(doc_id);
        let mut conn = self.conn.lock();
        let tx = conn.transaction()?;
        tx.execute(
            "DELETE FROM chunks_fts WHERE rowid IN (SELECT rowid FROM chunks WHERE doc_id = ?1)",
            params![doc_id],
        )?;
        tx.execute("DELETE FROM chunks WHERE doc_id = ?1", params![doc_id])?;
        tx.execute("DELETE FROM documents WHERE id = ?1", params![doc_id])?;
        Self::bump_version(&tx)?;
        tx.commit()?;
        Ok(existing)
    }

    pub fn stats(&self) -> KnowledgeBaseStats {
        let conn = self.conn.lock();
        let docs = conn
            .query_row(
                "SELECT COUNT(*), COALESCE(SUM(size), 0),
                        COALESCE(SUM(CASE WHEN status IN ('pending', 'indexing') THEN 1 ELSE 0 END), 0),
                        COALESCE(SUM(CASE WHEN status = 'failed' THEN 1 ELSE 0 END), 0)
                 FROM documents",
                [],
                |row| {
                    Ok((
                        row.get::<_, i64>(0)?,
                        row.get::<_, i64>(1)?,
                        row.get::<_, i64>(2)?,
                        row.get::<_, i64>(3)?,
                    ))
                },
            )
            .unwrap_or((0, 0, 0, 0));
        let chunks = conn
            .query_row("SELECT COUNT(*) FROM chunks", [], |row| row.get::<_, i64>(0))
            .unwrap_or(0);
        KnowledgeBaseStats {
            document_count: docs.0.max(0) as u64,
            total_bytes: docs.1.max(0) as u64,
            pending_count: docs.2.max(0) as u64,
            failed_count: docs.3.max(0) as u64,
            chunk_count: chunks.max(0) as u64,
        }
    }

    pub fn all_embedded(&self) -> bool {
        let conn = self.conn.lock();
        conn.query_row(
            "SELECT COUNT(*) FROM documents WHERE status = 'ready' AND embedded = 0 AND chunk_count > 0",
            [],
            |row| row.get::<_, i64>(0),
        )
        .map(|missing| missing == 0)
        .unwrap_or(false)
    }

    pub fn keyword_search(&self, match_expr: &str, limit: usize) -> Vec<(ChunkRow, f64)> {
        let conn = self.conn.lock();
        let Ok(mut stmt) = conn.prepare(
            "SELECT c.rowid, c.doc_id, c.ord, c.heading, c.text, bm25(chunks_fts, 2.5, 1.0) AS score
             FROM chunks_fts JOIN chunks c ON c.rowid = chunks_fts.rowid
             WHERE chunks_fts MATCH ?1
             ORDER BY score
             LIMIT ?2",
        ) else {
            return Vec::new();
        };
        stmt.query_map(params![match_expr, limit as i64], |row| {
            Ok((
                ChunkRow {
                    rowid: row.get(0)?,
                    doc_id: row.get(1)?,
                    ord: row.get::<_, i64>(2)?.max(0) as u64,
                    heading: row.get(3)?,
                    text: row.get(4)?,
                },
                row.get::<_, f64>(5)?,
            ))
        })
        .map(|rows| rows.flatten().collect())
        .unwrap_or_default()
    }

    pub fn all_embeddings(&self) -> Vec<(i64, Vec<f32>)> {
        let conn = self.conn.lock();
        let Ok(mut stmt) =
            conn.prepare("SELECT rowid, embedding FROM chunks WHERE embedding IS NOT NULL")
        else {
            return Vec::new();
        };
        stmt.query_map([], |row| {
            Ok((row.get::<_, i64>(0)?, row.get::<_, Vec<u8>>(1)?))
        })
        .map(|rows| {
            rows.flatten()
                .map(|(rowid, blob)| (rowid, decode_vector(&blob)))
                .collect()
        })
        .unwrap_or_default()
    }

    pub fn chunks_by_rowids(&self, rowids: &[i64]) -> Vec<ChunkRow> {
        if rowids.is_empty() {
            return Vec::new();
        }
        let conn = self.conn.lock();
        let placeholders = vec!["?"; rowids.len()].join(",");
        let Ok(mut stmt) = conn.prepare(&format!(
            "SELECT rowid, doc_id, ord, heading, text FROM chunks WHERE rowid IN ({placeholders})"
        )) else {
            return Vec::new();
        };
        stmt.query_map(rusqlite::params_from_iter(rowids.iter()), |row| {
            Ok(ChunkRow {
                rowid: row.get(0)?,
                doc_id: row.get(1)?,
                ord: row.get::<_, i64>(2)?.max(0) as u64,
                heading: row.get(3)?,
                text: row.get(4)?,
            })
        })
        .map(|rows| rows.flatten().collect())
        .unwrap_or_default()
    }

    pub fn document_chunks(&self, doc_id: &str, limit: usize) -> Vec<ChunkRow> {
        let conn = self.conn.lock();
        let Ok(mut stmt) = conn.prepare(
            "SELECT rowid, doc_id, ord, heading, text FROM chunks WHERE doc_id = ?1 ORDER BY ord LIMIT ?2",
        ) else {
            return Vec::new();
        };
        stmt.query_map(params![doc_id, limit as i64], |row| {
            Ok(ChunkRow {
                rowid: row.get(0)?,
                doc_id: row.get(1)?,
                ord: row.get::<_, i64>(2)?.max(0) as u64,
                heading: row.get(3)?,
                text: row.get(4)?,
            })
        })
        .map(|rows| rows.flatten().collect())
        .unwrap_or_default()
    }
}
