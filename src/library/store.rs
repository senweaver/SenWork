// SPDX-License-Identifier: MIT
// Copyright (c) 2025-2026 SenWeaver
// Licensed under the MIT License.

use std::collections::HashMap;
use std::path::{Path, PathBuf};

use anyhow::Context;
use parking_lot::Mutex;
use rusqlite::{params, Connection, OptionalExtension};

use super::types::{
    mime_for_path, Collection, GeneratedSource, ImportOptions, ItemKind, ItemOrigin, ItemPatch,
    LibraryItem, ListQuery,
};
use crate::knowledge_base::text;

const EXCERPT_LIMIT: usize = 24_000;
const MAX_TAGS: usize = 12;

pub struct LibraryStore {
    root: PathBuf,
    conn: Mutex<Connection>,
}

fn now_ms() -> i64 {
    chrono::Utc::now().timestamp_millis()
}

fn new_id(prefix: &str) -> String {
    let raw = uuid::Uuid::new_v4().simple().to_string();
    format!("{prefix}{}", &raw[..16])
}

pub fn valid_id(id: &str) -> bool {
    !id.is_empty()
        && id.len() <= 64
        && id
            .chars()
            .all(|c| c.is_ascii_alphanumeric() || c == '-' || c == '_')
}

fn normalize_tags(tags: &[String]) -> Vec<String> {
    let mut out: Vec<String> = Vec::new();
    for tag in tags {
        let cleaned: String = tag.trim().chars().take(32).collect();
        if !cleaned.is_empty() && !out.iter().any(|t| t.eq_ignore_ascii_case(&cleaned)) {
            out.push(cleaned);
        }
        if out.len() >= MAX_TAGS {
            break;
        }
    }
    out
}

fn display_path(path: &Path) -> String {
    crate::util::strip_verbatim_prefix(path.to_path_buf())
        .to_string_lossy()
        .into_owned()
}

fn excerpt_for(path: &Path, kind: ItemKind) -> String {
    if !kind.indexes_text() {
        return String::new();
    }
    match crate::knowledge_base::parse::extract_text(path) {
        Ok(text) => text.chars().take(EXCERPT_LIMIT).collect(),
        Err(_) => String::new(),
    }
}

struct ItemRow {
    item: LibraryItem,
}

const ITEM_COLUMNS: &str = "id, kind, title, file_name, path, origin, tool, session_id, project_id, \
                            mime, size, deck_dir, prompt, favorite, created_at, updated_at";

fn row_to_item(row: &rusqlite::Row<'_>) -> rusqlite::Result<ItemRow> {
    let kind: String = row.get(1)?;
    let origin: String = row.get(5)?;
    let path: String = row.get(4)?;
    let exists = Path::new(&path).exists();
    Ok(ItemRow {
        item: LibraryItem {
            id: row.get(0)?,
            kind: ItemKind::parse(&kind).unwrap_or(ItemKind::Other),
            title: row.get(2)?,
            file_name: row.get(3)?,
            path,
            origin: ItemOrigin::parse(&origin).unwrap_or(ItemOrigin::Upload),
            tool: row.get(6)?,
            session_id: row.get(7)?,
            project_id: row.get(8)?,
            mime: row.get(9)?,
            size: row.get::<_, i64>(10)?.max(0) as u64,
            deck_dir: row.get(11)?,
            prompt: row.get(12)?,
            favorite: row.get::<_, i64>(13)? != 0,
            tags: Vec::new(),
            collection_ids: Vec::new(),
            exists,
            created_at: row.get(14)?,
            updated_at: row.get(15)?,
        },
    })
}

impl LibraryStore {
    pub fn open(root: &Path) -> anyhow::Result<Self> {
        std::fs::create_dir_all(root.join("files"))
            .with_context(|| format!("cannot create library dir {}", root.display()))?;
        let conn = Connection::open(root.join("library.sqlite"))
            .with_context(|| format!("cannot open library db in {}", root.display()))?;
        conn.execute_batch(
            "PRAGMA journal_mode = WAL;
             PRAGMA synchronous = NORMAL;
             PRAGMA busy_timeout = 5000;
             CREATE TABLE IF NOT EXISTS items (
                id          TEXT PRIMARY KEY,
                kind        TEXT NOT NULL,
                title       TEXT NOT NULL,
                file_name   TEXT NOT NULL,
                path        TEXT NOT NULL,
                origin      TEXT NOT NULL,
                tool        TEXT,
                session_id  TEXT,
                project_id  TEXT,
                mime        TEXT NOT NULL,
                size        INTEGER NOT NULL DEFAULT 0,
                sha256      TEXT,
                deck_dir    TEXT,
                prompt      TEXT,
                favorite    INTEGER NOT NULL DEFAULT 0,
                created_at  INTEGER NOT NULL,
                updated_at  INTEGER NOT NULL
             );
             CREATE UNIQUE INDEX IF NOT EXISTS idx_items_path ON items(path);
             CREATE INDEX IF NOT EXISTS idx_items_updated ON items(updated_at);
             CREATE TABLE IF NOT EXISTS item_tags (
                item_id TEXT NOT NULL,
                tag     TEXT NOT NULL,
                PRIMARY KEY (item_id, tag)
             );
             CREATE TABLE IF NOT EXISTS collections (
                id          TEXT PRIMARY KEY,
                name        TEXT NOT NULL,
                description TEXT NOT NULL DEFAULT '',
                created_at  INTEGER NOT NULL,
                updated_at  INTEGER NOT NULL
             );
             CREATE TABLE IF NOT EXISTS collection_items (
                collection_id TEXT NOT NULL,
                item_id       TEXT NOT NULL,
                added_at      INTEGER NOT NULL,
                PRIMARY KEY (collection_id, item_id)
             );
             CREATE TABLE IF NOT EXISTS item_text (
                item_id TEXT PRIMARY KEY,
                excerpt TEXT NOT NULL
             );
             CREATE VIRTUAL TABLE IF NOT EXISTS items_fts USING fts5(item_id UNINDEXED, terms);",
        )
        .context("cannot initialize library schema")?;
        Ok(Self {
            root: root.to_path_buf(),
            conn: Mutex::new(conn),
        })
    }

    pub fn root(&self) -> &Path {
        &self.root
    }

    pub fn files_dir(&self) -> PathBuf {
        self.root.join("files")
    }

    fn reindex(conn: &Connection, id: &str) -> rusqlite::Result<()> {
        let row: Option<(String, String, Option<String>)> = conn
            .query_row(
                "SELECT title, file_name, prompt FROM items WHERE id = ?1",
                params![id],
                |row| Ok((row.get(0)?, row.get(1)?, row.get(2)?)),
            )
            .optional()?;
        conn.execute("DELETE FROM items_fts WHERE item_id = ?1", params![id])?;
        let Some((title, file_name, prompt)) = row else {
            return Ok(());
        };
        let tags: Vec<String> = {
            let mut stmt = conn.prepare("SELECT tag FROM item_tags WHERE item_id = ?1")?;
            let rows = stmt.query_map(params![id], |row| row.get::<_, String>(0))?;
            rows.flatten().collect()
        };
        let excerpt: String = conn
            .query_row(
                "SELECT excerpt FROM item_text WHERE item_id = ?1",
                params![id],
                |row| row.get(0),
            )
            .optional()?
            .unwrap_or_default();
        let combined = format!(
            "{title}\n{file_name}\n{}\n{}\n{excerpt}",
            tags.join(" "),
            prompt.unwrap_or_default()
        );
        conn.execute(
            "INSERT INTO items_fts (item_id, terms) VALUES (?1, ?2)",
            params![id, text::index_terms(&combined)],
        )?;
        Ok(())
    }

    fn hydrate(&self, conn: &Connection, rows: Vec<ItemRow>) -> Vec<LibraryItem> {
        if rows.is_empty() {
            return Vec::new();
        }
        let ids: Vec<String> = rows.iter().map(|row| row.item.id.clone()).collect();
        let placeholders = vec!["?"; ids.len()].join(",");
        let mut tags: HashMap<String, Vec<String>> = HashMap::new();
        if let Ok(mut stmt) = conn.prepare(&format!(
            "SELECT item_id, tag FROM item_tags WHERE item_id IN ({placeholders}) ORDER BY tag"
        )) {
            if let Ok(found) = stmt.query_map(rusqlite::params_from_iter(ids.iter()), |row| {
                Ok((row.get::<_, String>(0)?, row.get::<_, String>(1)?))
            }) {
                for (id, tag) in found.flatten() {
                    tags.entry(id).or_default().push(tag);
                }
            }
        }
        let mut collections: HashMap<String, Vec<String>> = HashMap::new();
        if let Ok(mut stmt) = conn.prepare(&format!(
            "SELECT item_id, collection_id FROM collection_items WHERE item_id IN ({placeholders})"
        )) {
            if let Ok(found) = stmt.query_map(rusqlite::params_from_iter(ids.iter()), |row| {
                Ok((row.get::<_, String>(0)?, row.get::<_, String>(1)?))
            }) {
                for (id, collection) in found.flatten() {
                    collections.entry(id).or_default().push(collection);
                }
            }
        }
        rows.into_iter()
            .map(|row| {
                let mut item = row.item;
                item.tags = tags.remove(&item.id).unwrap_or_default();
                item.collection_ids = collections.remove(&item.id).unwrap_or_default();
                item
            })
            .collect()
    }

    pub fn get(&self, id: &str) -> Option<LibraryItem> {
        let conn = self.conn.lock();
        let row = conn
            .query_row(
                &format!("SELECT {ITEM_COLUMNS} FROM items WHERE id = ?1"),
                params![id],
                row_to_item,
            )
            .optional()
            .ok()
            .flatten()?;
        self.hydrate(&conn, vec![row]).into_iter().next()
    }

    pub fn find_by_path(&self, path: &Path) -> Option<LibraryItem> {
        let key = display_path(path);
        let conn = self.conn.lock();
        let row = conn
            .query_row(
                &format!("SELECT {ITEM_COLUMNS} FROM items WHERE path = ?1"),
                params![key],
                row_to_item,
            )
            .optional()
            .ok()
            .flatten()?;
        self.hydrate(&conn, vec![row]).into_iter().next()
    }

    pub fn excerpt(&self, id: &str) -> String {
        let conn = self.conn.lock();
        conn.query_row(
            "SELECT excerpt FROM item_text WHERE item_id = ?1",
            params![id],
            |row| row.get::<_, String>(0),
        )
        .optional()
        .ok()
        .flatten()
        .unwrap_or_default()
    }

    fn insert_item(
        &self,
        item: &LibraryItem,
        sha256: Option<&str>,
        excerpt: &str,
        collection_id: Option<&str>,
    ) -> anyhow::Result<()> {
        let mut conn = self.conn.lock();
        let tx = conn.transaction()?;
        tx.execute(
            "INSERT INTO items (id, kind, title, file_name, path, origin, tool, session_id, project_id,
                                mime, size, sha256, deck_dir, prompt, favorite, created_at, updated_at)
             VALUES (?1, ?2, ?3, ?4, ?5, ?6, ?7, ?8, ?9, ?10, ?11, ?12, ?13, ?14, ?15, ?16, ?17)",
            params![
                item.id,
                item.kind.as_str(),
                item.title,
                item.file_name,
                item.path,
                item.origin.as_str(),
                item.tool,
                item.session_id,
                item.project_id,
                item.mime,
                item.size as i64,
                sha256,
                item.deck_dir,
                item.prompt,
                i64::from(item.favorite),
                item.created_at,
                item.updated_at
            ],
        )?;
        for tag in &item.tags {
            tx.execute(
                "INSERT OR IGNORE INTO item_tags (item_id, tag) VALUES (?1, ?2)",
                params![item.id, tag],
            )?;
        }
        if let Some(collection) = collection_id {
            tx.execute(
                "INSERT OR IGNORE INTO collection_items (collection_id, item_id, added_at)
                 SELECT id, ?2, ?3 FROM collections WHERE id = ?1",
                params![collection, item.id, item.created_at],
            )?;
        }
        tx.execute(
            "INSERT OR REPLACE INTO item_text (item_id, excerpt) VALUES (?1, ?2)",
            params![item.id, excerpt],
        )?;
        Self::reindex(&tx, &item.id)?;
        tx.commit()?;
        Ok(())
    }

    pub fn import_file(&self, source: &Path, options: ImportOptions) -> anyhow::Result<LibraryItem> {
        self.import_file_with_status(source, options).map(|(item, _)| item)
    }

    pub(crate) fn import_file_with_status(
        &self,
        source: &Path,
        options: ImportOptions,
    ) -> anyhow::Result<(LibraryItem, bool)> {
        if !source.is_file() {
            anyhow::bail!("`{}` is not a file", source.display());
        }
        let name = crate::knowledge_base::manager::sanitize_file_name(
            source
                .file_name()
                .and_then(|n| n.to_str())
                .unwrap_or("file"),
        );
        let sha = crate::knowledge_base::manager::sha256_file(source)?;
        if let Some(existing) = self.find_upload_by_sha(&sha) {
            if let Some(collection) = options.collection_id.as_deref() {
                self.add_to_collection(collection, std::slice::from_ref(&existing.id))?;
            }
            return Ok((self.get(&existing.id).unwrap_or(existing), false));
        }
        let id = new_id("lib-");
        let dir = self.files_dir().join(&id);
        std::fs::create_dir_all(&dir)?;
        let target = dir.join(&name);
        std::fs::copy(source, &target)
            .with_context(|| format!("cannot copy {}", source.display()))?;
        self.finish_upload(id, name, target, sha, options).map(|item| (item, true))
    }

    pub fn import_bytes(
        &self,
        file_name: &str,
        bytes: &[u8],
        options: ImportOptions,
    ) -> anyhow::Result<LibraryItem> {
        use sha2::{Digest, Sha256};
        let name = crate::knowledge_base::manager::sanitize_file_name(file_name);
        let sha = hex::encode(Sha256::digest(bytes));
        if let Some(existing) = self.find_upload_by_sha(&sha) {
            if let Some(collection) = options.collection_id.as_deref() {
                self.add_to_collection(collection, std::slice::from_ref(&existing.id))?;
            }
            return Ok(self.get(&existing.id).unwrap_or(existing));
        }
        let id = new_id("lib-");
        let dir = self.files_dir().join(&id);
        std::fs::create_dir_all(&dir)?;
        let target = dir.join(&name);
        std::fs::write(&target, bytes)?;
        self.finish_upload(id, name, target, sha, options)
    }

    fn find_upload_by_sha(&self, sha: &str) -> Option<LibraryItem> {
        let conn = self.conn.lock();
        let row = conn
            .query_row(
                &format!(
                    "SELECT {ITEM_COLUMNS} FROM items WHERE sha256 = ?1 AND origin = 'upload' LIMIT 1"
                ),
                params![sha],
                row_to_item,
            )
            .optional()
            .ok()
            .flatten()?;
        if !row.item.exists {
            return None;
        }
        self.hydrate(&conn, vec![row]).into_iter().next()
    }

    fn finish_upload(
        &self,
        id: String,
        name: String,
        target: PathBuf,
        sha: String,
        options: ImportOptions,
    ) -> anyhow::Result<LibraryItem> {
        let kind = ItemKind::from_path(&target);
        let size = std::fs::metadata(&target).map(|m| m.len()).unwrap_or(0);
        let now = now_ms();
        let title = options
            .title
            .clone()
            .filter(|t| !t.trim().is_empty())
            .unwrap_or_else(|| {
                Path::new(&name)
                    .file_stem()
                    .and_then(|s| s.to_str())
                    .unwrap_or(&name)
                    .to_string()
            });
        let item = LibraryItem {
            id,
            kind,
            title,
            file_name: name,
            path: display_path(&target),
            origin: ItemOrigin::Upload,
            tool: None,
            session_id: options.session_id.clone(),
            project_id: options.project_id.clone(),
            mime: mime_for_path(&target).to_string(),
            size,
            deck_dir: None,
            prompt: None,
            favorite: false,
            tags: normalize_tags(&options.tags),
            collection_ids: options.collection_id.iter().cloned().collect(),
            exists: true,
            created_at: now,
            updated_at: now,
        };
        let excerpt = excerpt_for(&target, kind);
        self.insert_item(&item, Some(&sha), &excerpt, options.collection_id.as_deref())?;
        Ok(self.get(&item.id).unwrap_or(item))
    }

    pub fn register_generated(
        &self,
        path: &Path,
        source: &GeneratedSource,
    ) -> anyhow::Result<LibraryItem> {
        if !path.is_file() {
            anyhow::bail!("generated file `{}` does not exist", path.display());
        }
        let canonical = std::fs::canonicalize(path).unwrap_or_else(|_| path.to_path_buf());
        let key = display_path(&canonical);
        let kind = ItemKind::from_path(&canonical);
        let size = std::fs::metadata(&canonical).map(|m| m.len()).unwrap_or(0);
        let excerpt = excerpt_for(&canonical, kind);
        let now = now_ms();
        if let Some(existing) = self.find_by_path(&canonical) {
            let mut conn = self.conn.lock();
            let tx = conn.transaction()?;
            tx.execute(
                "UPDATE items SET size = ?2, updated_at = ?3,
                                  title = COALESCE(?4, title),
                                  deck_dir = COALESCE(?5, deck_dir),
                                  prompt = COALESCE(?6, prompt),
                                  session_id = COALESCE(session_id, ?7),
                                  project_id = COALESCE(project_id, ?8)
                 WHERE id = ?1",
                params![
                    existing.id,
                    size as i64,
                    now,
                    source.title,
                    source.deck_dir,
                    source.prompt,
                    source.session_id,
                    source.project_id
                ],
            )?;
            tx.execute(
                "INSERT OR REPLACE INTO item_text (item_id, excerpt) VALUES (?1, ?2)",
                params![existing.id, excerpt],
            )?;
            Self::reindex(&tx, &existing.id)?;
            tx.commit()?;
            drop(conn);
            return Ok(self.get(&existing.id).unwrap_or(existing));
        }
        let file_name = canonical
            .file_name()
            .and_then(|n| n.to_str())
            .unwrap_or("file")
            .to_string();
        let title = source.title.clone().unwrap_or_else(|| {
            canonical
                .file_stem()
                .and_then(|s| s.to_str())
                .unwrap_or(&file_name)
                .to_string()
        });
        let item = LibraryItem {
            id: new_id("lib-"),
            kind,
            title,
            file_name,
            path: key,
            origin: ItemOrigin::Generated,
            tool: Some(source.tool.clone()),
            session_id: source.session_id.clone(),
            project_id: source.project_id.clone(),
            mime: mime_for_path(&canonical).to_string(),
            size,
            deck_dir: source.deck_dir.clone(),
            prompt: source.prompt.clone(),
            favorite: false,
            tags: Vec::new(),
            collection_ids: Vec::new(),
            exists: true,
            created_at: now,
            updated_at: now,
        };
        self.insert_item(&item, None, &excerpt, None)?;
        Ok(self.get(&item.id).unwrap_or(item))
    }

    pub fn list(&self, query: &ListQuery) -> (Vec<LibraryItem>, u64) {
        let conn = self.conn.lock();
        let mut clauses: Vec<String> = Vec::new();
        let mut values: Vec<rusqlite::types::Value> = Vec::new();
        fn bind(
            clauses: &mut Vec<String>,
            values: &mut Vec<rusqlite::types::Value>,
            clause: &str,
            value: String,
        ) {
            values.push(value.into());
            clauses.push(clause.replace('?', &format!("?{}", values.len())));
        }
        if let Some(kind) = query.kind.as_deref().and_then(ItemKind::parse) {
            bind(&mut clauses, &mut values, "kind = ?", kind.as_str().to_string());
        }
        if let Some(origin) = query.origin.as_deref().and_then(ItemOrigin::parse) {
            bind(&mut clauses, &mut values, "origin = ?", origin.as_str().to_string());
        }
        if query.favorite == Some(true) {
            clauses.push("favorite = 1".to_string());
        }
        if let Some(collection) = query.collection_id.as_deref().filter(|c| !c.is_empty()) {
            bind(
                &mut clauses,
                &mut values,
                "id IN (SELECT item_id FROM collection_items WHERE collection_id = ?)",
                collection.to_string(),
            );
        }
        if let Some(tag) = query.tag.as_deref().filter(|t| !t.is_empty()) {
            bind(
                &mut clauses,
                &mut values,
                "id IN (SELECT item_id FROM item_tags WHERE tag = ?)",
                tag.to_string(),
            );
        }
        if let Some(session) = query.session_id.as_deref().filter(|s| !s.is_empty()) {
            bind(
                &mut clauses,
                &mut values,
                "session_id = ?",
                session.trim_start_matches("gw_").to_string(),
            );
        }
        if let Some(project) = query.project_id.as_deref().filter(|p| !p.is_empty()) {
            bind(&mut clauses, &mut values, "project_id = ?", project.to_string());
        }
        let ranked: Option<Vec<String>> = query
            .query
            .as_deref()
            .and_then(text::fts_match_expr)
            .map(|expr| {
                let Ok(mut stmt) = conn.prepare(
                    "SELECT item_id FROM items_fts WHERE items_fts MATCH ?1 ORDER BY bm25(items_fts) LIMIT 500",
                ) else {
                    return Vec::new();
                };
                stmt.query_map(params![expr], |row| row.get::<_, String>(0))
                    .map(|rows| rows.flatten().collect())
                    .unwrap_or_default()
            });
        if let Some(ids) = ranked.as_ref() {
            if ids.is_empty() {
                return (Vec::new(), 0);
            }
            let placeholders: Vec<String> = ids
                .iter()
                .map(|id| {
                    values.push(id.clone().into());
                    format!("?{}", values.len())
                })
                .collect();
            clauses.push(format!("id IN ({})", placeholders.join(",")));
        }
        let where_sql = if clauses.is_empty() {
            String::new()
        } else {
            format!("WHERE {}", clauses.join(" AND "))
        };
        let total: u64 = conn
            .query_row(
                &format!("SELECT COUNT(*) FROM items {where_sql}"),
                rusqlite::params_from_iter(values.iter()),
                |row| row.get::<_, i64>(0),
            )
            .map(|n| n.max(0) as u64)
            .unwrap_or(0);
        let order = match query.sort.as_deref() {
            Some("name") => "title COLLATE NOCASE ASC",
            Some("size") => "size DESC",
            Some("oldest") => "created_at ASC",
            _ => "updated_at DESC",
        };
        let limit = query.limit.unwrap_or(120).clamp(1, 500);
        let offset = query.offset.unwrap_or(0);
        let sql = format!(
            "SELECT {ITEM_COLUMNS} FROM items {where_sql} ORDER BY {order} LIMIT {limit} OFFSET {offset}"
        );
        let rows: Vec<ItemRow> = match conn.prepare(&sql) {
            Ok(mut stmt) => stmt
                .query_map(rusqlite::params_from_iter(values.iter()), row_to_item)
                .map(|rows| rows.flatten().collect())
                .unwrap_or_default(),
            Err(_) => Vec::new(),
        };
        let mut items = self.hydrate(&conn, rows);
        if let (Some(ids), None) = (ranked.as_ref(), query.sort.as_deref()) {
            let position: HashMap<&str, usize> =
                ids.iter().enumerate().map(|(i, id)| (id.as_str(), i)).collect();
            items.sort_by_key(|item| position.get(item.id.as_str()).copied().unwrap_or(usize::MAX));
        }
        (items, total)
    }

    pub fn update(&self, id: &str, patch: ItemPatch) -> anyhow::Result<LibraryItem> {
        {
            let mut conn = self.conn.lock();
            let tx = conn.transaction()?;
            let exists: bool = tx
                .query_row("SELECT 1 FROM items WHERE id = ?1", params![id], |_| Ok(true))
                .optional()?
                .unwrap_or(false);
            if !exists {
                anyhow::bail!("library item `{id}` not found");
            }
            if let Some(title) = patch.title.as_deref().map(str::trim).filter(|t| !t.is_empty()) {
                tx.execute(
                    "UPDATE items SET title = ?2 WHERE id = ?1",
                    params![id, title],
                )?;
            }
            if let Some(favorite) = patch.favorite {
                tx.execute(
                    "UPDATE items SET favorite = ?2 WHERE id = ?1",
                    params![id, i64::from(favorite)],
                )?;
            }
            if patch.clear_project == Some(true) {
                tx.execute("UPDATE items SET project_id = NULL WHERE id = ?1", params![id])?;
            } else if let Some(project) = patch.project_id.as_deref().filter(|p| !p.is_empty()) {
                tx.execute(
                    "UPDATE items SET project_id = ?2 WHERE id = ?1",
                    params![id, project],
                )?;
            }
            if let Some(tags) = patch.tags.as_ref() {
                tx.execute("DELETE FROM item_tags WHERE item_id = ?1", params![id])?;
                for tag in normalize_tags(tags) {
                    tx.execute(
                        "INSERT OR IGNORE INTO item_tags (item_id, tag) VALUES (?1, ?2)",
                        params![id, tag],
                    )?;
                }
            }
            tx.execute(
                "UPDATE items SET updated_at = ?2 WHERE id = ?1",
                params![id, now_ms()],
            )?;
            Self::reindex(&tx, id)?;
            tx.commit()?;
        }
        self.get(id)
            .ok_or_else(|| anyhow::anyhow!("library item `{id}` not found"))
    }

    pub fn delete(&self, id: &str, remove_generated_file: bool) -> anyhow::Result<()> {
        let item = self
            .get(id)
            .ok_or_else(|| anyhow::anyhow!("library item `{id}` not found"))?;
        {
            let mut conn = self.conn.lock();
            let tx = conn.transaction()?;
            tx.execute("DELETE FROM items_fts WHERE item_id = ?1", params![id])?;
            tx.execute("DELETE FROM item_text WHERE item_id = ?1", params![id])?;
            tx.execute("DELETE FROM item_tags WHERE item_id = ?1", params![id])?;
            tx.execute("DELETE FROM collection_items WHERE item_id = ?1", params![id])?;
            tx.execute("DELETE FROM items WHERE id = ?1", params![id])?;
            tx.commit()?;
        }
        let path = PathBuf::from(&item.path);
        match item.origin {
            ItemOrigin::Upload => {
                if let Some(parent) = path.parent() {
                    let files_dir = std::fs::canonicalize(self.files_dir())
                        .unwrap_or_else(|_| self.files_dir());
                    let parent_canonical =
                        std::fs::canonicalize(parent).unwrap_or_else(|_| parent.to_path_buf());
                    if parent_canonical.starts_with(&files_dir) && parent_canonical != files_dir {
                        let _ = std::fs::remove_dir_all(&parent_canonical);
                    }
                }
            }
            ItemOrigin::Generated => {
                if remove_generated_file && path.is_file() {
                    std::fs::remove_file(&path)
                        .with_context(|| format!("cannot delete {}", path.display()))?;
                }
            }
        }
        Ok(())
    }

    pub fn tags(&self) -> Vec<(String, u64)> {
        let conn = self.conn.lock();
        let Ok(mut stmt) = conn.prepare(
            "SELECT tag, COUNT(*) FROM item_tags GROUP BY tag ORDER BY COUNT(*) DESC, tag LIMIT 200",
        ) else {
            return Vec::new();
        };
        stmt.query_map([], |row| {
            Ok((row.get::<_, String>(0)?, row.get::<_, i64>(1)?.max(0) as u64))
        })
        .map(|rows| rows.flatten().collect())
        .unwrap_or_default()
    }

    pub fn kind_counts(&self) -> Vec<(String, u64)> {
        let conn = self.conn.lock();
        let Ok(mut stmt) = conn.prepare("SELECT kind, COUNT(*) FROM items GROUP BY kind") else {
            return Vec::new();
        };
        stmt.query_map([], |row| {
            Ok((row.get::<_, String>(0)?, row.get::<_, i64>(1)?.max(0) as u64))
        })
        .map(|rows| rows.flatten().collect())
        .unwrap_or_default()
    }

    pub fn collections(&self) -> Vec<Collection> {
        let conn = self.conn.lock();
        let Ok(mut stmt) = conn.prepare(
            "SELECT c.id, c.name, c.description, c.created_at, c.updated_at,
                    (SELECT COUNT(*) FROM collection_items ci WHERE ci.collection_id = c.id)
             FROM collections c ORDER BY c.updated_at DESC",
        ) else {
            return Vec::new();
        };
        stmt.query_map([], |row| {
            Ok(Collection {
                id: row.get(0)?,
                name: row.get(1)?,
                description: row.get(2)?,
                created_at: row.get(3)?,
                updated_at: row.get(4)?,
                item_count: row.get::<_, i64>(5)?.max(0) as u64,
            })
        })
        .map(|rows| rows.flatten().collect())
        .unwrap_or_default()
    }

    pub fn collection(&self, id: &str) -> Option<Collection> {
        self.collections().into_iter().find(|c| c.id == id)
    }

    pub fn create_collection(&self, name: &str, description: &str) -> anyhow::Result<Collection> {
        self.create_collection_with_id(&new_id("col-"), name, description)
    }

    pub fn create_collection_with_id(
        &self,
        id: &str,
        name: &str,
        description: &str,
    ) -> anyhow::Result<Collection> {
        let name = name.trim();
        if name.is_empty() {
            anyhow::bail!("collection name is required");
        }
        if !valid_id(id) {
            anyhow::bail!("invalid collection id `{id}`");
        }
        let now = now_ms();
        {
            let conn = self.conn.lock();
            conn.execute(
                "INSERT INTO collections (id, name, description, created_at, updated_at)
                 VALUES (?1, ?2, ?3, ?4, ?4)",
                params![id, name, description.trim(), now],
            )?;
        }
        self.collection(id)
            .ok_or_else(|| anyhow::anyhow!("collection `{id}` not found"))
    }

    pub fn update_collection(
        &self,
        id: &str,
        name: Option<&str>,
        description: Option<&str>,
    ) -> anyhow::Result<Collection> {
        {
            let conn = self.conn.lock();
            if let Some(name) = name.map(str::trim).filter(|n| !n.is_empty()) {
                conn.execute(
                    "UPDATE collections SET name = ?2 WHERE id = ?1",
                    params![id, name],
                )?;
            }
            if let Some(description) = description {
                conn.execute(
                    "UPDATE collections SET description = ?2 WHERE id = ?1",
                    params![id, description.trim()],
                )?;
            }
            conn.execute(
                "UPDATE collections SET updated_at = ?2 WHERE id = ?1",
                params![id, now_ms()],
            )?;
        }
        self.collection(id)
            .ok_or_else(|| anyhow::anyhow!("collection `{id}` not found"))
    }

    pub fn delete_collection(&self, id: &str) -> anyhow::Result<()> {
        let mut conn = self.conn.lock();
        let tx = conn.transaction()?;
        tx.execute(
            "DELETE FROM collection_items WHERE collection_id = ?1",
            params![id],
        )?;
        tx.execute("DELETE FROM collections WHERE id = ?1", params![id])?;
        tx.commit()?;
        Ok(())
    }

    pub fn add_to_collection(&self, collection_id: &str, item_ids: &[String]) -> anyhow::Result<()> {
        let mut conn = self.conn.lock();
        let tx = conn.transaction()?;
        let exists: bool = tx
            .query_row(
                "SELECT 1 FROM collections WHERE id = ?1",
                params![collection_id],
                |_| Ok(true),
            )
            .optional()?
            .unwrap_or(false);
        if !exists {
            anyhow::bail!("collection `{collection_id}` not found");
        }
        let now = now_ms();
        for item in item_ids {
            tx.execute(
                "INSERT OR IGNORE INTO collection_items (collection_id, item_id, added_at)
                 SELECT ?1, id, ?3 FROM items WHERE id = ?2",
                params![collection_id, item, now],
            )?;
        }
        tx.execute(
            "UPDATE collections SET updated_at = ?2 WHERE id = ?1",
            params![collection_id, now],
        )?;
        tx.commit()?;
        Ok(())
    }

    pub fn remove_from_collection(
        &self,
        collection_id: &str,
        item_ids: &[String],
    ) -> anyhow::Result<()> {
        let mut conn = self.conn.lock();
        let tx = conn.transaction()?;
        for item in item_ids {
            tx.execute(
                "DELETE FROM collection_items WHERE collection_id = ?1 AND item_id = ?2",
                params![collection_id, item],
            )?;
        }
        tx.commit()?;
        Ok(())
    }

    pub fn collection_item_ids(&self, collection_id: &str) -> Vec<String> {
        self.try_collection_item_ids(collection_id).unwrap_or_default()
    }

    pub(crate) fn try_collection_item_ids(&self, collection_id: &str) -> anyhow::Result<Vec<String>> {
        let conn = self.conn.lock();
        let mut stmt = conn.prepare(
            "SELECT item_id FROM collection_items WHERE collection_id = ?1 ORDER BY added_at",
        )?;
        let rows = stmt.query_map(params![collection_id], |row| row.get::<_, String>(0))?;
        Ok(rows.collect::<rusqlite::Result<_>>()?)
    }

    pub fn search(&self, query: &str, kind: Option<ItemKind>, limit: usize) -> Vec<(LibraryItem, String)> {
        let (items, _) = self.list(&ListQuery {
            kind: kind.map(|k| k.as_str().to_string()),
            query: Some(query.to_string()),
            limit: Some(limit.clamp(1, 50)),
            ..ListQuery::default()
        });
        items
            .into_iter()
            .map(|item| {
                let excerpt = self.excerpt(&item.id);
                let snippet = if excerpt.is_empty() {
                    item.prompt.clone().unwrap_or_default()
                } else {
                    text::excerpt_around(&excerpt, query, 320)
                };
                (item, snippet)
            })
            .collect()
    }
}
