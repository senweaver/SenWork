// SPDX-License-Identifier: MIT
// Copyright (c) 2025-2026 SenWeaver
// Licensed under the MIT License.

pub mod preview;
pub mod store;
pub mod types;

use std::path::{Path, PathBuf};
use std::sync::{Arc, OnceLock};

pub use store::LibraryStore;
pub use types::{
    Collection, GeneratedSource, ImportOptions, ItemKind, ItemOrigin, ItemPatch, LibraryItem,
    ListQuery,
};

pub fn library_root() -> PathBuf {
    crate::config::schema::resolved_sen_dir_sync().join("library")
}

pub fn global() -> Option<Arc<LibraryStore>> {
    static STORE: OnceLock<Option<Arc<LibraryStore>>> = OnceLock::new();
    STORE
        .get_or_init(|| match LibraryStore::open(&library_root()) {
            Ok(store) => Some(Arc::new(store)),
            Err(error) => {
                tracing::warn!(target: "library", %error, "library store unavailable");
                None
            }
        })
        .clone()
}

fn register_now(path: &Path, source: &GeneratedSource) {
    let Some(store) = global() else {
        return;
    };
    let mut source = source.clone();
    if source.project_id.is_none() {
        source.project_id = crate::projects::project_for_path(path).map(|project| project.id);
    }
    if let Err(error) = store.register_generated(path, &source) {
        tracing::warn!(
            target: "library",
            path = %path.display(),
            %error,
            "failed to register generated file in the library"
        );
    }
}

pub fn register_generated_file(path: &Path, source: GeneratedSource) {
    let path = path.to_path_buf();
    match tokio::runtime::Handle::try_current() {
        Ok(handle) => {
            handle.spawn_blocking(move || register_now(&path, &source));
        }
        Err(_) => register_now(&path, &source),
    }
}

pub fn register_tool_output(path: &Path, tool: &str, title: Option<String>, prompt: Option<&str>) {
    let mut source = GeneratedSource::tool(tool).with_title(title);
    if let Some(prompt) = prompt {
        source = source.with_prompt(prompt);
    }
    if let Some(session) = crate::session::current_session_context() {
        source = source.with_session(&session.session_id);
    }
    register_generated_file(path, source);
}
