// SPDX-License-Identifier: MIT
// Copyright (c) 2025-2026 SenWeaver
// Licensed under the MIT License.

use std::collections::HashMap;
use std::io::Read;
use std::path::{Path, PathBuf};
use std::sync::atomic::{AtomicBool, AtomicU64, Ordering};
use std::sync::{Arc, OnceLock};

use anyhow::Context;
use parking_lot::Mutex;
use serde::Serialize;
use sha2::{Digest, Sha256};

use super::embedding::{self, EmbeddingOption, EmbeddingPreference, ResolvedEmbedding};
use super::parse;
use super::store::{ChunkInput, ChunkRow, KbStore};
use super::text;
use super::types::{
    DocStatus, DocumentRecord, KnowledgeBaseMeta, KnowledgeBasePatch, KnowledgeBaseSummary,
    SearchHit,
};
use crate::memory::embeddings::EmbeddingProvider;
use crate::memory::vector::index::VectorIndex;

pub const META_FILE: &str = "kb.json";
const HNSW_THRESHOLD: usize = 4000;
const EMBED_BATCH: usize = 16;
const RRF_K: f32 = 60.0;
const MAX_FILE_NAME: usize = 120;

enum VectorSet {
    Flat(Vec<(i64, Vec<f32>, f32)>),
    Graph(crate::memory::hnsw::HnswMemIndex),
}

fn norm(vector: &[f32]) -> f32 {
    vector.iter().map(|v| v * v).sum::<f32>().sqrt()
}

impl VectorSet {
    fn build(rows: Vec<(i64, Vec<f32>)>) -> Self {
        if rows.len() > HNSW_THRESHOLD {
            let mut index = crate::memory::hnsw::HnswMemIndex::new();
            for (rowid, vector) in &rows {
                index.upsert(&rowid.to_string(), vector);
            }
            Self::Graph(index)
        } else {
            Self::Flat(
                rows.into_iter()
                    .map(|(rowid, vector)| {
                        let n = norm(&vector);
                        (rowid, vector, n)
                    })
                    .collect(),
            )
        }
    }

    fn search(&self, query: &[f32], limit: usize) -> Vec<(i64, f32)> {
        match self {
            Self::Graph(index) => index
                .search(query, limit)
                .into_iter()
                .filter_map(|(id, score)| id.parse::<i64>().ok().map(|rowid| (rowid, score)))
                .collect(),
            Self::Flat(rows) => {
                let qn = norm(query);
                if qn == 0.0 {
                    return Vec::new();
                }
                let mut scored: Vec<(i64, f32)> = rows
                    .iter()
                    .filter(|(_, vector, n)| vector.len() == query.len() && *n > 0.0)
                    .map(|(rowid, vector, n)| {
                        let dot: f32 = vector.iter().zip(query).map(|(a, b)| a * b).sum();
                        (*rowid, dot / (n * qn))
                    })
                    .collect();
                scored.sort_by(|a, b| b.1.partial_cmp(&a.1).unwrap_or(std::cmp::Ordering::Equal));
                scored.truncate(limit);
                scored
            }
        }
    }
}

struct IndexJob {
    kb_id: String,
    doc_id: String,
}

struct EmbedderCache {
    config_ptr: usize,
    generation: u64,
    embedder: Option<Arc<dyn EmbeddingProvider>>,
    resolved: Option<ResolvedEmbedding>,
    error: Option<String>,
    auto: bool,
}

#[derive(Debug, Clone, Serialize)]
#[serde(rename_all = "camelCase")]
pub struct EmbeddingStatus {
    pub enabled: bool,
    pub provider: String,
    pub provider_id: Option<String>,
    pub model: String,
    pub dimensions: usize,
    pub fingerprint: Option<String>,
    pub source: String,
    pub auto: bool,
    pub error: Option<String>,
}

#[derive(Debug, Clone, Serialize)]
#[serde(rename_all = "camelCase")]
pub struct EmbeddingTestResult {
    pub provider: String,
    pub model: String,
    pub dimensions: usize,
    pub latency_ms: u64,
}

pub struct KnowledgeBaseManager {
    root: PathBuf,
    stores: Mutex<HashMap<String, Arc<KbStore>>>,
    vectors: Mutex<HashMap<String, (i64, Arc<VectorSet>)>>,
    embedder: Mutex<Option<EmbedderCache>>,
    embedding_generation: AtomicU64,
    last_dimensions: Mutex<Option<usize>>,
    auto_reindex_marks: Mutex<HashMap<String, String>>,
    queue: Mutex<Option<tokio::sync::mpsc::UnboundedSender<IndexJob>>>,
    meta_lock: Mutex<()>,
    resumed: AtomicBool,
}

pub fn knowledge_root() -> PathBuf {
    crate::config::schema::resolved_sen_dir_sync().join("knowledge-bases")
}

pub fn global() -> &'static KnowledgeBaseManager {
    static MANAGER: OnceLock<KnowledgeBaseManager> = OnceLock::new();
    MANAGER.get_or_init(|| KnowledgeBaseManager::new(knowledge_root()))
}

pub fn valid_id(id: &str) -> bool {
    !id.is_empty()
        && id.len() <= 64
        && id
            .chars()
            .all(|c| c.is_ascii_alphanumeric() || c == '-' || c == '_')
}

fn now_ms() -> i64 {
    chrono::Utc::now().timestamp_millis()
}

pub fn new_id(prefix: &str) -> String {
    let raw = uuid::Uuid::new_v4().simple().to_string();
    format!("{prefix}{}", &raw[..12])
}

pub fn sanitize_file_name(raw: &str) -> String {
    let base = raw
        .rsplit(['/', '\\'])
        .next()
        .unwrap_or(raw)
        .trim()
        .trim_start_matches('.');
    let cleaned: String = base
        .chars()
        .map(|c| match c {
            '<' | '>' | ':' | '"' | '/' | '\\' | '|' | '?' | '*' => '_',
            c if c.is_control() => '_',
            c => c,
        })
        .collect();
    let cleaned = cleaned.trim_end_matches(['.', ' ']).to_string();
    let cleaned = if cleaned.is_empty() {
        "document".to_string()
    } else {
        cleaned
    };
    if cleaned.chars().count() <= MAX_FILE_NAME {
        return cleaned;
    }
    let ext = Path::new(&cleaned)
        .extension()
        .and_then(|e| e.to_str())
        .map(|e| format!(".{e}"))
        .unwrap_or_default();
    let stem: String = cleaned
        .chars()
        .take(MAX_FILE_NAME.saturating_sub(ext.chars().count()))
        .collect();
    format!("{stem}{ext}")
}

pub fn sha256_file(path: &Path) -> anyhow::Result<String> {
    let mut file = std::fs::File::open(path)
        .with_context(|| format!("cannot open {}", path.display()))?;
    let mut hasher = Sha256::new();
    let mut buf = vec![0u8; 64 * 1024];
    loop {
        let read = file.read(&mut buf)?;
        if read == 0 {
            break;
        }
        hasher.update(&buf[..read]);
    }
    Ok(hex::encode(hasher.finalize()))
}

impl KnowledgeBaseManager {
    pub fn new(root: PathBuf) -> Self {
        Self {
            root,
            stores: Mutex::new(HashMap::new()),
            vectors: Mutex::new(HashMap::new()),
            embedder: Mutex::new(None),
            embedding_generation: AtomicU64::new(0),
            last_dimensions: Mutex::new(None),
            auto_reindex_marks: Mutex::new(HashMap::new()),
            queue: Mutex::new(None),
            meta_lock: Mutex::new(()),
            resumed: AtomicBool::new(false),
        }
    }

    pub fn root(&self) -> &Path {
        &self.root
    }

    pub fn kb_dir(&self, id: &str) -> anyhow::Result<PathBuf> {
        if !valid_id(id) {
            anyhow::bail!("invalid knowledge base id `{id}`");
        }
        Ok(self.root.join(id))
    }

    fn read_meta(dir: &Path) -> Option<KnowledgeBaseMeta> {
        let raw = std::fs::read_to_string(dir.join(META_FILE)).ok()?;
        serde_json::from_str(&raw).ok()
    }

    fn write_meta(dir: &Path, meta: &KnowledgeBaseMeta) -> anyhow::Result<()> {
        std::fs::create_dir_all(dir)?;
        let bytes = serde_json::to_vec_pretty(meta)?;
        crate::util::atomic_write(&dir.join(META_FILE), &bytes)?;
        Ok(())
    }

    pub fn meta(&self, id: &str) -> Option<KnowledgeBaseMeta> {
        let dir = self.kb_dir(id).ok()?;
        Self::read_meta(&dir)
    }

    fn mutate_meta(
        &self,
        id: &str,
        change: impl FnOnce(&mut KnowledgeBaseMeta),
    ) -> anyhow::Result<KnowledgeBaseMeta> {
        let _guard = self.meta_lock.lock();
        let dir = self.kb_dir(id)?;
        let mut meta =
            Self::read_meta(&dir).ok_or_else(|| anyhow::anyhow!("knowledge base `{id}` not found"))?;
        change(&mut meta);
        meta.updated_at = now_ms();
        Self::write_meta(&dir, &meta)?;
        Ok(meta)
    }

    pub fn store(&self, id: &str) -> anyhow::Result<Arc<KbStore>> {
        if let Some(store) = self.stores.lock().get(id) {
            return Ok(Arc::clone(store));
        }
        let dir = self.kb_dir(id)?;
        if !dir.join(META_FILE).is_file() {
            anyhow::bail!("knowledge base `{id}` not found");
        }
        let store = Arc::new(KbStore::open(&dir)?);
        self.stores
            .lock()
            .insert(id.to_string(), Arc::clone(&store));
        Ok(store)
    }

    pub fn ids(&self) -> Vec<String> {
        let Ok(entries) = std::fs::read_dir(&self.root) else {
            return Vec::new();
        };
        let mut ids: Vec<String> = entries
            .flatten()
            .filter(|entry| entry.path().join(META_FILE).is_file())
            .filter_map(|entry| entry.file_name().to_str().map(str::to_string))
            .filter(|id| valid_id(id))
            .collect();
        ids.sort();
        ids
    }

    pub fn summary(&self, id: &str) -> Option<KnowledgeBaseSummary> {
        let meta = self.meta(id)?;
        let store = self.store(id).ok()?;
        let stats = store.stats();
        let fingerprint = self.embedder().map(|e| e.fingerprint());
        let vector_ready = meta.vector_search
            && fingerprint.is_some()
            && meta.embedding_fingerprint == fingerprint
            && stats.chunk_count > 0
            && store.all_embedded();
        let needs_reindex = meta.vector_search
            && fingerprint.is_some()
            && stats.chunk_count > 0
            && stats.pending_count == 0
            && !vector_ready;
        Some(KnowledgeBaseSummary {
            meta,
            stats,
            vector_ready,
            needs_reindex,
        })
    }

    pub fn list(&self) -> Vec<KnowledgeBaseSummary> {
        self.resume_pending();
        self.sync_vector_indexes();
        let mut out: Vec<KnowledgeBaseSummary> =
            self.ids().iter().filter_map(|id| self.summary(id)).collect();
        out.sort_by(|a, b| b.meta.updated_at.cmp(&a.meta.updated_at));
        out
    }

    pub fn sync_vector_indexes(&self) {
        let Some(embedder) = self.embedder() else {
            return;
        };
        let fingerprint = embedder.fingerprint();
        let mut reindexed = 0usize;
        for id in self.ids() {
            if self
                .auto_reindex_marks
                .lock()
                .get(&id)
                .is_some_and(|mark| mark == &fingerprint)
            {
                continue;
            }
            let Some(summary) = self.summary(&id) else {
                continue;
            };
            if summary.needs_reindex && summary.stats.pending_count == 0 && summary.meta.vector_search {
                self.auto_reindex_marks
                    .lock()
                    .insert(id.clone(), fingerprint.clone());
                if self.reindex_all(&id).is_ok() {
                    reindexed += 1;
                }
            }
        }
        if reindexed > 0 {
            tracing::info!(
                target: "knowledge_base",
                bases = reindexed,
                "queued knowledge base vector reindex after embedding model change"
            );
        }
    }

    pub fn embedding_preference(&self) -> EmbeddingPreference {
        embedding::read_preference(&self.root)
    }

    pub fn set_embedding_preference(&self, preference: EmbeddingPreference) -> anyhow::Result<()> {
        embedding::write_preference(&self.root, &preference.normalized())?;
        self.embedding_generation.fetch_add(1, Ordering::SeqCst);
        self.embedder.lock().take();
        self.vectors.lock().clear();
        *self.last_dimensions.lock() = None;
        self.auto_reindex_marks.lock().clear();
        self.sync_vector_indexes();
        Ok(())
    }

    pub fn embedding_options(&self) -> Vec<EmbeddingOption> {
        crate::services::try_get_services()
            .map(|services| embedding::collect_options(&services.config()))
            .unwrap_or_default()
    }

    pub fn create(&self, name: &str, description: &str) -> anyhow::Result<KnowledgeBaseMeta> {
        self.create_with_id(&new_id("kb-"), name, description)
    }

    pub fn create_with_id(
        &self,
        id: &str,
        name: &str,
        description: &str,
    ) -> anyhow::Result<KnowledgeBaseMeta> {
        let name = name.trim();
        if name.is_empty() {
            anyhow::bail!("knowledge base name is required");
        }
        let dir = self.kb_dir(id)?;
        if dir.join(META_FILE).exists() {
            anyhow::bail!("knowledge base `{id}` already exists");
        }
        let now = now_ms();
        let meta = KnowledgeBaseMeta {
            id: id.to_string(),
            name: name.to_string(),
            description: description.trim().to_string(),
            vector_search: true,
            embedding_fingerprint: None,
            chunk_tokens: 384,
            created_at: now,
            updated_at: now,
        };
        Self::write_meta(&dir, &meta)?;
        self.store(id)?;
        Ok(meta)
    }

    pub fn update(&self, id: &str, patch: KnowledgeBasePatch) -> anyhow::Result<KnowledgeBaseMeta> {
        if let Some(name) = patch.name.as_deref() {
            if name.trim().is_empty() {
                anyhow::bail!("knowledge base name is required");
            }
        }
        let meta = self.mutate_meta(id, |meta| {
            if let Some(name) = patch.name {
                meta.name = name.trim().to_string();
            }
            if let Some(description) = patch.description {
                meta.description = description.trim().to_string();
            }
            if let Some(vector_search) = patch.vector_search {
                meta.vector_search = vector_search;
            }
        })?;
        self.vectors.lock().remove(id);
        Ok(meta)
    }

    pub fn delete(&self, id: &str) -> anyhow::Result<()> {
        let dir = self.kb_dir(id)?;
        self.stores.lock().remove(id);
        self.vectors.lock().remove(id);
        if dir.exists() {
            std::fs::remove_dir_all(&dir)
                .with_context(|| format!("cannot remove {}", dir.display()))?;
        }
        Ok(())
    }

    pub fn documents(&self, id: &str) -> anyhow::Result<Vec<DocumentRecord>> {
        Ok(self.store(id)?.list_documents())
    }

    pub fn add_file(&self, id: &str, source: &Path) -> anyhow::Result<DocumentRecord> {
        if !source.is_file() {
            anyhow::bail!("`{}` is not a file", source.display());
        }
        if !parse::supported_extension(source) {
            anyhow::bail!(
                "`{}` is not a supported document type",
                source.file_name().and_then(|n| n.to_str()).unwrap_or("file")
            );
        }
        let size = std::fs::metadata(source)?.len();
        if size > parse::MAX_SOURCE_BYTES {
            anyhow::bail!("`{}` exceeds the size limit", source.display());
        }
        let store = self.store(id)?;
        let sha = sha256_file(source)?;
        if let Some(existing) = store.find_by_sha(&sha) {
            return Ok(existing);
        }
        let doc_id = new_id("doc-");
        let name = sanitize_file_name(
            source
                .file_name()
                .and_then(|n| n.to_str())
                .unwrap_or("document"),
        );
        let target_dir = store.files_dir().join(&doc_id);
        std::fs::create_dir_all(&target_dir)?;
        let target = target_dir.join(&name);
        std::fs::copy(source, &target)
            .with_context(|| format!("cannot copy {}", source.display()))?;
        let now = now_ms();
        let record = DocumentRecord {
            id: doc_id,
            name,
            source_path: Some(source.to_string_lossy().into_owned()),
            source_url: None,
            stored_path: target.to_string_lossy().into_owned(),
            size,
            sha256: sha,
            status: DocStatus::Pending,
            error: None,
            chunk_count: 0,
            embedded: false,
            created_at: now,
            updated_at: now,
        };
        store.insert_document(&record)?;
        self.touch(id);
        self.enqueue(id, &record.id);
        Ok(record)
    }

    pub fn add_bytes(&self, id: &str, file_name: &str, bytes: &[u8]) -> anyhow::Result<DocumentRecord> {
        self.add_bytes_with_source(id, file_name, bytes, None)
    }

    pub fn add_web_page(
        &self,
        id: &str,
        url: &str,
        title: &str,
        text: &str,
    ) -> anyhow::Result<DocumentRecord> {
        let url = url.trim();
        if url.is_empty() {
            anyhow::bail!("web page URL is required");
        }
        let text = text.trim();
        if text.is_empty() {
            anyhow::bail!("web page has no text content");
        }
        let collapsed = title.split_whitespace().collect::<Vec<_>>().join(" ");
        let title = if collapsed.is_empty() {
            url.to_string()
        } else {
            collapsed
        };
        let body = format!("# {title}\n\nSource: {url}\n\n{text}\n");
        let file_name = format!("{title}.md");
        self.add_bytes_with_source(
            id,
            &file_name,
            body.as_bytes(),
            Some(url.to_string()),
        )
    }

    fn add_bytes_with_source(
        &self,
        id: &str,
        file_name: &str,
        bytes: &[u8],
        source_url: Option<String>,
    ) -> anyhow::Result<DocumentRecord> {
        let name = sanitize_file_name(file_name);
        if !parse::supported_extension(Path::new(&name)) {
            anyhow::bail!("`{name}` is not a supported document type");
        }
        if bytes.len() as u64 > parse::MAX_SOURCE_BYTES {
            anyhow::bail!("`{name}` exceeds the size limit");
        }
        let store = self.store(id)?;
        let sha = hex::encode(Sha256::digest(bytes));
        if let Some(existing) = store.find_by_sha(&sha) {
            return Ok(existing);
        }
        let doc_id = new_id("doc-");
        let target_dir = store.files_dir().join(&doc_id);
        std::fs::create_dir_all(&target_dir)?;
        let target = target_dir.join(&name);
        std::fs::write(&target, bytes)?;
        let now = now_ms();
        let record = DocumentRecord {
            id: doc_id,
            name,
            source_path: None,
            source_url,
            stored_path: target.to_string_lossy().into_owned(),
            size: bytes.len() as u64,
            sha256: sha,
            status: DocStatus::Pending,
            error: None,
            chunk_count: 0,
            embedded: false,
            created_at: now,
            updated_at: now,
        };
        store.insert_document(&record)?;
        self.touch(id);
        self.enqueue(id, &record.id);
        Ok(record)
    }

    fn touch(&self, id: &str) {
        let _ = self.mutate_meta(id, |_| {});
    }

    pub fn remove_document(&self, id: &str, doc_id: &str) -> anyhow::Result<()> {
        let store = self.store(id)?;
        if let Some(doc) = store.delete_document(doc_id)? {
            let stored = PathBuf::from(&doc.stored_path);
            if let Some(parent) = stored.parent() {
                if parent.starts_with(store.files_dir()) {
                    let _ = std::fs::remove_dir_all(parent);
                }
            }
        }
        self.vectors.lock().remove(id);
        self.touch(id);
        Ok(())
    }

    pub fn reindex_document(&self, id: &str, doc_id: &str) -> anyhow::Result<()> {
        let store = self.store(id)?;
        if store.get_document(doc_id).is_none() {
            anyhow::bail!("document `{doc_id}` not found");
        }
        store.set_status(doc_id, DocStatus::Pending, None);
        self.enqueue(id, doc_id);
        Ok(())
    }

    pub fn reindex_all(&self, id: &str) -> anyhow::Result<usize> {
        let store = self.store(id)?;
        self.mutate_meta(id, |meta| meta.embedding_fingerprint = None)?;
        self.vectors.lock().remove(id);
        let docs = store.list_documents();
        for doc in &docs {
            store.set_status(&doc.id, DocStatus::Pending, None);
            self.enqueue(id, &doc.id);
        }
        Ok(docs.len())
    }

    pub fn resume_pending(&self) {
        if self.resumed.swap(true, Ordering::SeqCst) {
            return;
        }
        for id in self.ids() {
            let Ok(store) = self.store(&id) else {
                continue;
            };
            for doc_id in store.documents_with_status(&[DocStatus::Pending, DocStatus::Indexing]) {
                store.set_status(&doc_id, DocStatus::Pending, None);
                self.enqueue(&id, &doc_id);
            }
        }
    }

    fn enqueue(&self, kb_id: &str, doc_id: &str) {
        let job = IndexJob {
            kb_id: kb_id.to_string(),
            doc_id: doc_id.to_string(),
        };
        let mut guard = self.queue.lock();
        if let Some(tx) = guard.as_ref() {
            match tx.send(job) {
                Ok(()) => return,
                Err(tokio::sync::mpsc::error::SendError(job)) => {
                    *guard = None;
                    return self.spawn_worker(&mut guard, job);
                }
            }
        }
        self.spawn_worker(&mut guard, job);
    }

    fn spawn_worker(
        &self,
        guard: &mut Option<tokio::sync::mpsc::UnboundedSender<IndexJob>>,
        first: IndexJob,
    ) {
        let Ok(handle) = tokio::runtime::Handle::try_current() else {
            tracing::warn!(
                target: "knowledge_base",
                kb = %first.kb_id,
                doc = %first.doc_id,
                "no async runtime available; document indexing deferred until the next launch"
            );
            return;
        };
        let (tx, mut rx) = tokio::sync::mpsc::unbounded_channel::<IndexJob>();
        let _ = tx.send(first);
        *guard = Some(tx);
        handle.spawn(async move {
            while let Some(job) = rx.recv().await {
                let manager = global();
                if let Err(error) = manager.process(&job).await {
                    tracing::warn!(
                        target: "knowledge_base",
                        kb = %job.kb_id,
                        doc = %job.doc_id,
                        %error,
                        "document indexing failed"
                    );
                    if let Ok(store) = manager.store(&job.kb_id) {
                        store.set_status(&job.doc_id, DocStatus::Failed, Some(&format!("{error:#}")));
                    }
                }
            }
        });
    }

    async fn process(&self, job: &IndexJob) -> anyhow::Result<()> {
        let store = self.store(&job.kb_id)?;
        let Some(doc) = store.get_document(&job.doc_id) else {
            return Ok(());
        };
        let meta = self
            .meta(&job.kb_id)
            .ok_or_else(|| anyhow::anyhow!("knowledge base `{}` not found", job.kb_id))?;
        store.set_status(&doc.id, DocStatus::Indexing, None);
        let path = PathBuf::from(&doc.stored_path);
        let chunk_tokens = meta.chunk_tokens.clamp(64, 2048);
        let pieces = tokio::task::spawn_blocking(move || -> anyhow::Result<Vec<(Option<String>, String)>> {
            let text = parse::extract_text(&path)?;
            let chunks = crate::memory::chunker::chunk_markdown(&text, chunk_tokens);
            Ok(chunks
                .into_iter()
                .map(|chunk| (chunk.heading.map(|h| h.to_string()), chunk.content))
                .collect())
        })
        .await
        .map_err(|e| anyhow::anyhow!("parser task failed: {e}"))??;
        if pieces.is_empty() {
            anyhow::bail!("no extractable text was found in this document");
        }

        let mut embeddings: Vec<Option<Vec<f32>>> = vec![None; pieces.len()];
        let mut embed_error: Option<String> = None;
        let embedder = if meta.vector_search { self.embedder() } else { None };
        if let Some(embedder) = embedder.as_ref() {
            let fingerprint = embedder.fingerprint();
            let compatible = meta
                .embedding_fingerprint
                .as_deref()
                .is_none_or(|existing| existing == fingerprint);
            if compatible {
                let embed_inputs: Vec<String> = pieces
                    .iter()
                    .map(|(heading, text)| contextual_embed_text(&doc.name, heading.as_deref(), text))
                    .collect();
                for (batch_index, batch) in embed_inputs.chunks(EMBED_BATCH).enumerate() {
                    let texts: Vec<&str> = batch.iter().map(String::as_str).collect();
                    match embedder.embed(&texts).await {
                        Ok(vectors) if vectors.len() == batch.len() => {
                            for (offset, vector) in vectors.into_iter().enumerate() {
                                if !vector.is_empty() {
                                    embeddings[batch_index * EMBED_BATCH + offset] = Some(vector);
                                }
                            }
                        }
                        Ok(vectors) => {
                            embed_error = Some(format!(
                                "embedding provider returned {} vectors for {} chunks",
                                vectors.len(),
                                batch.len()
                            ));
                            break;
                        }
                        Err(error) => {
                            embed_error = Some(format!("{error:#}"));
                            break;
                        }
                    }
                }
                if embed_error.is_none() {
                    if let Some(vector) = embeddings.iter().flatten().next() {
                        self.remember_dimensions(vector.len());
                    }
                }
                if embed_error.is_none() && meta.embedding_fingerprint.as_deref() != Some(fingerprint.as_str()) {
                    let _ = self.mutate_meta(&job.kb_id, |meta| {
                        meta.embedding_fingerprint = Some(fingerprint.clone());
                    });
                }
            }
        }
        if embed_error.is_some() {
            for slot in embeddings.iter_mut() {
                *slot = None;
            }
        }

        let inputs: Vec<ChunkInput> = pieces
            .into_iter()
            .zip(embeddings)
            .map(|((heading, text), embedding)| ChunkInput {
                heading,
                text,
                embedding,
            })
            .collect();
        let writer = Arc::clone(&store);
        let doc_id = doc.id.clone();
        tokio::task::spawn_blocking(move || writer.replace_chunks(&doc_id, &inputs))
            .await
            .map_err(|e| anyhow::anyhow!("index writer task failed: {e}"))??;
        if let Some(error) = embed_error {
            store.set_status(
                &doc.id,
                DocStatus::Ready,
                Some(&format!("vector embedding skipped: {error}")),
            );
        }
        self.vectors.lock().remove(&job.kb_id);
        self.touch(&job.kb_id);
        Ok(())
    }

    fn remember_dimensions(&self, dimensions: usize) {
        if dimensions > 0 {
            *self.last_dimensions.lock() = Some(dimensions);
        }
    }

    fn refresh_embedder(
        &self,
    ) -> (
        Option<Arc<dyn EmbeddingProvider>>,
        Option<ResolvedEmbedding>,
        Option<String>,
        bool,
    ) {
        let Some(services) = crate::services::try_get_services() else {
            let preference = embedding::read_preference(&self.root);
            let auto = preference.is_auto();
            let error = Some("service container is unavailable; cannot resolve embedding provider".to_string());
            *self.embedder.lock() = Some(EmbedderCache {
                config_ptr: 0,
                generation: self.embedding_generation.load(Ordering::SeqCst),
                embedder: None,
                resolved: None,
                error: error.clone(),
                auto,
            });
            return (None, None, error, auto);
        };
        let config = services.config();
        let ptr = Arc::as_ptr(&config) as usize;
        let generation = self.embedding_generation.load(Ordering::SeqCst);
        let mut guard = self.embedder.lock();
        if let Some(cache) = guard.as_ref() {
            if cache.config_ptr == ptr && cache.generation == generation {
                return (
                    cache.embedder.clone(),
                    cache.resolved.clone(),
                    cache.error.clone(),
                    cache.auto,
                );
            }
            self.auto_reindex_marks.lock().clear();
        }
        let preference = embedding::read_preference(&self.root);
        let auto = preference.is_auto();
        let (embedder, resolved, error) = match embedding::resolve(&config, &preference) {
            Ok(Some(resolved)) => {
                let provider: Arc<dyn EmbeddingProvider> =
                    Arc::from(embedding::build_provider(&resolved));
                (Some(provider), Some(resolved), None)
            }
            Ok(None) => (None, None, None),
            Err(error) => (None, None, Some(error)),
        };
        *guard = Some(EmbedderCache {
            config_ptr: ptr,
            generation,
            embedder: embedder.clone(),
            resolved: resolved.clone(),
            error: error.clone(),
            auto,
        });
        (embedder, resolved, error, auto)
    }

    pub fn embedder(&self) -> Option<Arc<dyn EmbeddingProvider>> {
        self.refresh_embedder().0
    }

    pub fn embedding_status(&self) -> EmbeddingStatus {
        let (embedder, resolved, error, auto) = self.refresh_embedder();
        let last_dimensions = *self.last_dimensions.lock();
        match resolved {
            Some(resolved) => {
                let expected = if resolved.expected_dimensions > 0 {
                    resolved.expected_dimensions
                } else {
                    last_dimensions.unwrap_or(0)
                };
                EmbeddingStatus {
                    enabled: embedder.is_some(),
                    provider: resolved.provider_name.clone(),
                    provider_id: resolved.provider_id.clone(),
                    model: resolved.model.clone(),
                    dimensions: last_dimensions.unwrap_or(expected),
                    fingerprint: embedder.map(|value| value.fingerprint()),
                    source: embedding::extract_source_label(&resolved, auto).to_string(),
                    auto,
                    error,
                }
            }
            None => EmbeddingStatus {
                enabled: false,
                provider: String::new(),
                provider_id: None,
                model: String::new(),
                dimensions: 0,
                fingerprint: None,
                source: if error.is_some() { "error" } else { "none" }.to_string(),
                auto,
                error,
            },
        }
    }

    pub async fn test_embedding(
        &self,
        preference: Option<EmbeddingPreference>,
    ) -> anyhow::Result<EmbeddingTestResult> {
        let remember = preference.is_none();
        let (embedder, resolved, error) = match preference {
            Some(preference) => {
                let services = crate::services::try_get_services().ok_or_else(|| {
                    anyhow::anyhow!("service container is unavailable")
                })?;
                let config = services.config();
                match embedding::resolve(&config, &preference) {
                    Ok(Some(resolved)) => {
                        let provider: Arc<dyn EmbeddingProvider> =
                            Arc::from(embedding::build_provider(&resolved));
                        (Some(provider), Some(resolved), None)
                    }
                    Ok(None) => (
                        None,
                        None,
                        Some(
                            "no embedding model is configured; add an embedding model under Settings -> Providers"
                                .to_string(),
                        ),
                    ),
                    Err(error) => (None, None, Some(error)),
                }
            }
            None => {
                let (embedder, resolved, error, _) = self.refresh_embedder();
                (embedder, resolved, error)
            }
        };
        let Some(resolved) = resolved else {
            anyhow::bail!(
                "{}",
                error.unwrap_or_else(|| {
                    "no embedding model is configured; add an embedding model under Settings -> Providers"
                        .to_string()
                })
            );
        };
        let Some(embedder) = embedder else {
            anyhow::bail!(
                "{}",
                error.unwrap_or_else(|| "embedding provider is unavailable".to_string())
            );
        };
        let started = std::time::Instant::now();
        let vector = embedder
            .embed_one("knowledge base embedding connection test")
            .await?;
        if vector.is_empty() {
            anyhow::bail!("embedding provider returned an empty vector");
        }
        if remember {
            self.remember_dimensions(vector.len());
        }
        Ok(EmbeddingTestResult {
            provider: resolved.provider_name,
            model: resolved.model,
            dimensions: vector.len(),
            latency_ms: started.elapsed().as_millis() as u64,
        })
    }

    fn vector_set(&self, kb_id: &str, store: &KbStore) -> Arc<VectorSet> {
        let version = store.version();
        if let Some((cached_version, set)) = self.vectors.lock().get(kb_id) {
            if *cached_version == version {
                return Arc::clone(set);
            }
        }
        let set = Arc::new(VectorSet::build(store.all_embeddings()));
        self.vectors
            .lock()
            .insert(kb_id.to_string(), (version, Arc::clone(&set)));
        set
    }

    pub async fn search(&self, ids: &[String], query: &str, limit: usize) -> Vec<SearchHit> {
        let query = query.trim();
        if query.is_empty() {
            return Vec::new();
        }
        let limit = limit.clamp(1, 50);
        let targets: Vec<String> = if ids.is_empty() {
            self.ids()
        } else {
            ids.iter().filter(|id| valid_id(id)).cloned().collect()
        };
        let embedder = self.embedder();
        let fingerprint = embedder.as_ref().map(|e| e.fingerprint());
        let wants_vectors = embedder.is_some()
            && targets.iter().any(|id| {
                self.meta(id).is_some_and(|meta| {
                    meta.vector_search && meta.embedding_fingerprint == fingerprint
                })
            });
        let query_vector = match (wants_vectors, embedder.as_ref()) {
            (true, Some(embedder)) => match embedder.embed_one(query).await {
                Ok(vector) if !vector.is_empty() => {
                    self.remember_dimensions(vector.len());
                    Some(vector)
                }
                Ok(_) => None,
                Err(error) => {
                    tracing::warn!(
                        target: "knowledge_base",
                        %error,
                        "query embedding failed; falling back to keyword retrieval"
                    );
                    None
                }
            },
            _ => None,
        };

        let mut hits: Vec<SearchHit> = Vec::new();
        for id in targets {
            let Some(meta) = self.meta(&id) else {
                continue;
            };
            let Ok(store) = self.store(&id) else {
                continue;
            };
            let vector_set = match &query_vector {
                Some(_) if meta.vector_search && meta.embedding_fingerprint == fingerprint => {
                    Some(self.vector_set(&id, &store))
                }
                _ => None,
            };
            let query_owned = query.to_string();
            let query_vector = query_vector.clone();
            let per_kb = tokio::task::spawn_blocking(move || {
                search_one(&meta, &store, &query_owned, query_vector.as_deref(), vector_set, limit)
            })
            .await
            .unwrap_or_default();
            hits.extend(per_kb);
        }
        hits.sort_by(|a, b| b.score.partial_cmp(&a.score).unwrap_or(std::cmp::Ordering::Equal));
        hits.truncate(limit);
        hits
    }
}

fn contextual_embed_text(doc_name: &str, heading: Option<&str>, text: &str) -> String {
    let mut out = String::with_capacity(doc_name.len() + text.len() + 48);
    out.push_str("Document: ");
    out.push_str(doc_name);
    if let Some(heading) = heading {
        let trimmed = heading.trim();
        if !trimmed.is_empty() {
            out.push_str("\nSection: ");
            out.push_str(trimmed);
        }
    }
    out.push('\n');
    out.push_str(text);
    out
}

fn jaccard_similarity(left: &std::collections::HashSet<String>, right: &std::collections::HashSet<String>) -> f32 {
    if left.is_empty() || right.is_empty() {
        return 0.0;
    }
    let intersection = left.iter().filter(|term| right.contains(*term)).count();
    let union = left.len() + right.len() - intersection;
    if union == 0 {
        0.0
    } else {
        intersection as f32 / union as f32
    }
}

fn search_one(
    meta: &KnowledgeBaseMeta,
    store: &KbStore,
    query: &str,
    query_vector: Option<&[f32]>,
    vector_set: Option<Arc<VectorSet>>,
    limit: usize,
) -> Vec<SearchHit> {
    let pool = (limit * 6).max(24);
    let mut ranks: HashMap<i64, (Option<usize>, Option<usize>, Option<f32>)> = HashMap::new();
    let mut rows: HashMap<i64, ChunkRow> = HashMap::new();
    if let Some(expr) = text::fts_match_expr(query) {
        for (rank, (row, _)) in store.keyword_search(&expr, pool).into_iter().enumerate() {
            ranks.entry(row.rowid).or_default().0 = Some(rank);
            rows.insert(row.rowid, row);
        }
    }
    if let (Some(set), Some(vector)) = (vector_set, query_vector) {
        let found = set.search(vector, pool);
        let missing: Vec<i64> = found
            .iter()
            .map(|(rowid, _)| *rowid)
            .filter(|rowid| !rows.contains_key(rowid))
            .collect();
        for row in store.chunks_by_rowids(&missing) {
            rows.insert(row.rowid, row);
        }
        for (rank, (rowid, similarity)) in found.into_iter().enumerate() {
            let entry = ranks.entry(rowid).or_default();
            entry.1 = Some(rank);
            entry.2 = Some(similarity);
        }
    }
    struct Candidate {
        row: ChunkRow,
        keyword_rank: Option<usize>,
        vector_rank: Option<usize>,
        vector_score: Option<f32>,
        rrf: f32,
        lexical: f32,
    }
    let mut candidates: Vec<Candidate> = Vec::with_capacity(ranks.len());
    for (rowid, (keyword_rank, vector_rank, vector_score)) in ranks {
        let Some(row) = rows.remove(&rowid) else {
            continue;
        };
        let rrf = keyword_rank.map_or(0.0, |r| 1.0 / (RRF_K + r as f32 + 1.0))
            + vector_rank.map_or(0.0, |r| 1.0 / (RRF_K + r as f32 + 1.0));
        let lexical = text::lexical_relevance(query, row.heading.as_deref(), &row.text);
        candidates.push(Candidate {
            row,
            keyword_rank,
            vector_rank,
            vector_score,
            rrf,
            lexical,
        });
    }
    let max_rrf = candidates
        .iter()
        .map(|candidate| candidate.rrf)
        .fold(0.0f32, f32::max);
    let has_vectors = candidates
        .iter()
        .any(|candidate| candidate.vector_rank.is_some());
    let mut names: HashMap<String, String> = HashMap::new();
    let mut scored: Vec<(SearchHit, std::collections::HashSet<String>)> = Vec::with_capacity(candidates.len());
    for candidate in candidates {
        let norm_rrf = if max_rrf > 0.0 {
            candidate.rrf / max_rrf
        } else {
            0.0
        };
        let similarity = candidate
            .vector_score
            .unwrap_or(0.0)
            .clamp(0.0, 1.0);
        let score = if has_vectors {
            0.55 * norm_rrf + 0.25 * similarity + 0.20 * candidate.lexical
        } else {
            0.75 * norm_rrf + 0.25 * candidate.lexical
        };
        let document_name = names
            .entry(candidate.row.doc_id.clone())
            .or_insert_with(|| {
                store
                    .get_document(&candidate.row.doc_id)
                    .map(|doc| doc.name)
                    .unwrap_or_else(|| candidate.row.doc_id.clone())
            })
            .clone();
        let terms = text::token_set(&candidate.row.text);
        scored.push((
            SearchHit {
                knowledge_base_id: meta.id.clone(),
                knowledge_base_name: meta.name.clone(),
                document_id: candidate.row.doc_id,
                document_name,
                chunk_index: candidate.row.ord,
                heading: candidate.row.heading,
                text: candidate.row.text,
                score,
                keyword_rank: candidate.keyword_rank,
                vector_rank: candidate.vector_rank,
            },
            terms,
        ));
    }
    scored.sort_by(|a, b| b.0.score.partial_cmp(&a.0.score).unwrap_or(std::cmp::Ordering::Equal));
    let mut out: Vec<SearchHit> = Vec::with_capacity(limit);
    let mut seen: Vec<std::collections::HashSet<String>> = Vec::new();
    for (hit, terms) in scored {
        if out.len() >= limit {
            break;
        }
        if !terms.is_empty() && seen.iter().any(|previous| jaccard_similarity(previous, &terms) >= 0.88) {
            continue;
        }
        seen.push(terms);
        out.push(hit);
    }
    out
}
