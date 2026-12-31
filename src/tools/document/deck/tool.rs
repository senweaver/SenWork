// SPDX-License-Identifier: MIT
// Copyright (c) 2025-2026 SenWeaver
// Licensed under the MIT License.

use std::path::{Path, PathBuf};
use std::time::SystemTime;

use async_trait::async_trait;
use serde_json::{json, Value};

use super::super::super::traits::{Tool, ToolResult};
use super::compile;

pub const DECK_ROOT: &str = ".senwork/decks";
const MAX_DISCOVERY_DEPTH: usize = 3;
const MAX_LISTED_DECKS: usize = 5;

struct DeckCandidate {
    dir: PathBuf,
    modified: SystemTime,
}

struct Selection {
    deck_dir: PathBuf,
    note: String,
}

fn canonical(path: &Path) -> PathBuf {
    crate::util::strip_verbatim_prefix(
        std::fs::canonicalize(path).unwrap_or_else(|_| path.to_path_buf()),
    )
}

fn display_rel(path: &Path, workspace: &Path) -> String {
    let absolute = canonical(path);
    match absolute.strip_prefix(canonical(workspace)) {
        Ok(rel) => rel.to_string_lossy().replace('\\', "/"),
        Err(_) => absolute.to_string_lossy().replace('\\', "/"),
    }
}

fn spec_modified(deck_dir: &Path) -> Option<SystemTime> {
    let mut newest = std::fs::metadata(deck_dir.join(compile::MANIFEST_FILE))
        .ok()?
        .modified()
        .ok()?;
    if let Ok(entries) = std::fs::read_dir(deck_dir.join(compile::SLIDES_DIR)) {
        for entry in entries.flatten() {
            let is_json = entry
                .path()
                .extension()
                .and_then(|ext| ext.to_str())
                .is_some_and(|ext| ext.eq_ignore_ascii_case("json"));
            if !is_json {
                continue;
            }
            if let Some(modified) = entry.metadata().ok().and_then(|meta| meta.modified().ok()) {
                newest = newest.max(modified);
            }
        }
    }
    Some(newest)
}

fn collect_decks(dir: &Path, depth: usize, out: &mut Vec<DeckCandidate>) {
    if dir.join(compile::MANIFEST_FILE).is_file() {
        if let Some(modified) = spec_modified(dir) {
            out.push(DeckCandidate {
                dir: dir.to_path_buf(),
                modified,
            });
        }
        return;
    }
    if depth == 0 {
        return;
    }
    let Ok(entries) = std::fs::read_dir(dir) else {
        return;
    };
    for entry in entries.flatten() {
        let hidden = entry.file_name().to_string_lossy().starts_with('.');
        let path = entry.path();
        if !hidden && path.is_dir() {
            collect_decks(&path, depth - 1, out);
        }
    }
}

fn decks_under(dir: &Path) -> Vec<DeckCandidate> {
    let mut decks = Vec::new();
    collect_decks(dir, MAX_DISCOVERY_DEPTH, &mut decks);
    decks.sort_by(|a, b| {
        b.modified
            .cmp(&a.modified)
            .then_with(|| b.dir.cmp(&a.dir))
    });
    decks
}

fn list_decks(decks: &[DeckCandidate], workspace: &Path) -> String {
    let mut listed: Vec<String> = decks
        .iter()
        .take(MAX_LISTED_DECKS)
        .map(|deck| format!("`{}`", display_rel(&deck.dir, workspace)))
        .collect();
    if decks.len() > MAX_LISTED_DECKS {
        listed.push(format!("… {} more", decks.len() - MAX_LISTED_DECKS));
    }
    listed.join(", ")
}

fn select_current(workspace: &Path) -> Result<Selection, String> {
    let decks = decks_under(&workspace.join(DECK_ROOT));
    let Some(newest) = decks.first() else {
        return Err(format!(
            "No deck found under `{DECK_ROOT}/` — write `{DECK_ROOT}/<deck-id>/{}` first (read the `slide-deck` skill for the spec format), or pass `dir`.",
            compile::MANIFEST_FILE
        ));
    };
    let chosen = display_rel(&newest.dir, workspace);
    let note = if decks.len() == 1 {
        format!("Deck directory (the only deck in this workspace): `{chosen}`.")
    } else {
        format!(
            "Deck directory (auto-selected: most recently modified spec among {} decks): `{chosen}`. Not compiled: {}. Pass `dir` to compile a different deck.",
            decks.len(),
            list_decks(&decks[1..], workspace)
        )
    };
    Ok(Selection {
        deck_dir: newest.dir.clone(),
        note,
    })
}

fn requested_target(workspace: &Path, normalized: &str) -> PathBuf {
    let given = Path::new(normalized);
    if given.is_absolute() {
        return given.to_path_buf();
    }
    let relative = normalized
        .trim_start_matches("./")
        .trim_start_matches('/');
    let direct = workspace.join(relative);
    if direct.exists() {
        return direct;
    }
    let under_root = workspace.join(DECK_ROOT).join(relative);
    if under_root.exists() {
        under_root
    } else {
        direct
    }
}

fn deck_dir_at(target: &Path) -> Option<PathBuf> {
    let has_manifest = |dir: &Path| dir.join(compile::MANIFEST_FILE).is_file();
    if target.is_file() {
        return compile::deck_dir_for_spec_path(target).or_else(|| {
            target
                .parent()
                .filter(|parent| has_manifest(parent))
                .map(Path::to_path_buf)
        });
    }
    if has_manifest(target) {
        return Some(target.to_path_buf());
    }
    let leaf = target.file_name()?.to_str()?;
    let parent = target.parent()?;
    let inner = leaf.eq_ignore_ascii_case(compile::SLIDES_DIR) || leaf.eq_ignore_ascii_case("assets");
    (inner && has_manifest(parent)).then(|| parent.to_path_buf())
}

fn select_requested(workspace: &Path, requested: &str) -> Result<Selection, String> {
    let normalized = requested.replace('\\', "/");
    if normalized.split('/').any(|segment| segment == "..") {
        return Err("Path traversal (`..`) is not allowed in `dir`.".to_string());
    }
    let target = requested_target(workspace, &normalized);
    if target.exists() && !canonical(&target).starts_with(canonical(workspace)) {
        return Err(format!(
            "`dir` must point inside the session workspace — `{normalized}` does not."
        ));
    }
    if let Some(deck_dir) = deck_dir_at(&target) {
        let note = format!("Deck directory: `{}`.", display_rel(&deck_dir, workspace));
        return Ok(Selection { deck_dir, note });
    }
    let nested = if target.is_dir() {
        decks_under(&target)
    } else {
        Vec::new()
    };
    if let Some(newest) = nested.first() {
        let note = format!(
            "`{normalized}` has no `{}` of its own; compiled the deck with the most recently modified spec inside it ({} found): `{}`.",
            compile::MANIFEST_FILE,
            nested.len(),
            display_rel(&newest.dir, workspace)
        );
        return Ok(Selection {
            deck_dir: newest.dir.clone(),
            note,
        });
    }
    let known = decks_under(&workspace.join(DECK_ROOT));
    let hint = if known.is_empty() {
        format!(
            "write `{DECK_ROOT}/<deck-id>/{}` first (read the `slide-deck` skill for the spec format)",
            compile::MANIFEST_FILE
        )
    } else {
        format!("decks in this workspace: {}", list_decks(&known, workspace))
    };
    Err(format!(
        "No `{}` found at `{normalized}` — {hint}.",
        compile::MANIFEST_FILE
    ))
}

fn failure(message: impl Into<String>) -> ToolResult {
    ToolResult {
        success: false,
        output: String::new(),
        error: Some(message.into()),
    }
}

pub struct DeckCompileTool;

impl DeckCompileTool {
    pub fn new() -> Self {
        Self
    }
}

impl Default for DeckCompileTool {
    fn default() -> Self {
        Self::new()
    }
}

#[async_trait]
impl Tool for DeckCompileTool {
    fn name(&self) -> &str {
        "deck_compile"
    }

    fn effect(&self) -> crate::tools::ToolEffect {
        crate::tools::ToolEffect::WritesFiles
    }

    fn description(&self) -> &str {
        "Validate a slide deck spec and compile it into an editable PPTX (text stays text, shapes \
         stay shapes). Reads `deck.json` + `slides/*.json` from the deck directory — decks live \
         under `.senwork/decks/<deck-id>/` in the workspace; read the `slide-deck` skill \
         for the full spec format — validates structure, content and budgets, writes `render.json` \
         (the slide preview model) and `deck.pptx`, and returns P0/P1/P2 findings with the file \
         and JSON path of each problem plus any slide files still missing. `dir` is optional: when \
         omitted, the deck whose spec files were modified most recently is compiled and the result \
         names the directory that was compiled. The finished presentation is added to the user's \
         library. The call fails when a blocking problem prevents `render.json` from being \
         produced. Run after every batch of slide writes and fix every P0 before finishing."
    }

    fn parameters_schema(&self) -> Value {
        json!({
            "type": "object",
            "properties": {
                "dir": {
                    "type": "string",
                    "description": "Workspace-relative path of the deck directory (the one containing deck.json), or a deck id under `.senwork/decks/`. Optional: defaults to the deck whose spec files were modified most recently."
                }
            }
        })
    }

    async fn execute(&self, args: Value) -> anyhow::Result<ToolResult> {
        let Some(session) = crate::session::current_session_context() else {
            return Ok(failure("No active session workspace."));
        };
        let workspace = PathBuf::from(&session.workspace_dir);
        let requested = args
            .get("dir")
            .and_then(Value::as_str)
            .map(str::trim)
            .filter(|dir| !dir.is_empty())
            .map(str::to_string);
        let compiled = tokio::task::spawn_blocking(move || {
            let selection = match requested.as_deref() {
                Some(dir) => select_requested(&workspace, dir),
                None => select_current(&workspace),
            }?;
            let outcome = compile::compile_deck(&selection.deck_dir, &workspace);
            let rel = display_rel(&selection.deck_dir, &workspace);
            Ok::<_, String>((selection.note, rel, selection.deck_dir, outcome))
        })
        .await
        .map_err(|e| anyhow::anyhow!("deck compile task failed: {e}"))?;
        let (note, rel, deck_dir, outcome) = match compiled {
            Ok(done) => done,
            Err(message) => return Ok(failure(message)),
        };
        let output = format!("{note}\n{}", outcome.format_report(&rel));
        if outcome.blocked {
            return Ok(ToolResult {
                success: false,
                output,
                error: Some(format!(
                    "Deck compile blocked for `{rel}`: no `{}` could be produced, so no preview exists for this deck. Fix the P0 findings listed below and run `deck_compile` again.",
                    compile::RENDER_FILE
                )),
            });
        }
        if let Some(pptx) = outcome.pptx_path.as_ref().filter(|_| outcome.pptx_written) {
            crate::library::register_generated_file(
                pptx,
                crate::library::GeneratedSource::tool("deck_compile")
                    .with_session(&session.session_id)
                    .with_title(deck_title(&deck_dir))
                    .with_deck_dir(&deck_dir),
            );
        }
        Ok(ToolResult {
            success: true,
            output,
            error: None,
        })
    }
}

fn deck_title(deck_dir: &Path) -> Option<String> {
    let raw = std::fs::read_to_string(deck_dir.join(compile::MANIFEST_FILE)).ok()?;
    let manifest: Value = serde_json::from_str(&raw).ok()?;
    manifest
        .get("title")
        .and_then(Value::as_str)
        .map(str::trim)
        .filter(|title| !title.is_empty())
        .map(str::to_string)
}
