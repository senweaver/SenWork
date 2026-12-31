// SPDX-License-Identifier: MIT
// Copyright (c) 2025-2026 SenWeaver
// Licensed under the MIT License.

use super::docx::render_docx;
use super::state::{session_key, CuratorActive, CuratorState};
use super::templates::{
    list_summary, resolved_all, resolved_for, resolved_or_default, ResolvedCuratorTemplate,
};
use crate::agent::mode::curator_contract as contract;
use crate::security::SecurityPolicy;
use crate::tools::plan_mode::enter::PlanModeFlag;
use crate::tools::traits::{Tool, ToolResult};
use crate::tools::web::fetch::WebFetchTool;
use crate::tools::web::search::tool::WebSearchTool;
use async_trait::async_trait;
use futures_util::StreamExt;
use parking_lot::RwLock;
use regex::Regex;
use serde_json::json;
use std::path::{Path, PathBuf};
use std::sync::{Arc, LazyLock};

pub const ENVELOPE_BEGIN: &str = "===CURATOR_MARKDOWN_BEGIN===";
pub const ENVELOPE_END: &str = "===CURATOR_MARKDOWN_END===";

const FINAL_PLACEHOLDER: &str =
    "# (final.md  -  write the finished document here, then call exit_curator_mode)\n";

const CURATOR_BUILTIN_TEMPLATE_IDS: &[&str] = &[
    "paper_imrad",
    "paper_apa",
    "paper_mla",
    "paper_chicago",
    "paper_gb7714",
    "solution_functional",
    "solution_gb8567_2006",
    "solution_gb8567_1988",
    "solution_ieee830",
    "solution_iso29148",
    "solution_iso42010",
    "solution_ieee1016",
    "solution_iso12207",
    "tech_report",
    "paper",
    "solution",
];

fn curator_template_ids() -> Vec<String> {
    let mut ids: Vec<String> = CURATOR_BUILTIN_TEMPLATE_IDS
        .iter()
        .map(|s| (*s).to_string())
        .collect();
    for tpl in resolved_all() {
        if !ids.iter().any(|id| id == &tpl.id) {
            ids.push(tpl.id.clone());
        }
    }
    ids
}

fn curator_template_enum() -> Vec<serde_json::Value> {
    curator_template_ids()
        .into_iter()
        .map(serde_json::Value::from)
        .collect()
}

fn unknown_template_message(tool: &str, requested: &str) -> String {
    format!(
        "{tool}: unknown template `{requested}`. Valid ids: {}. Call curator_template_list for their descriptions.",
        curator_template_ids().join(", ")
    )
}

pub(super) fn rejected(message: impl Into<String>) -> ToolResult {
    ToolResult {
        success: false,
        output: String::new(),
        error: Some(message.into()),
    }
}

fn str_arg<'a>(args: &'a serde_json::Value, key: &str) -> Option<&'a str> {
    args.get(key)
        .and_then(|v| v.as_str())
        .map(str::trim)
        .filter(|s| !s.is_empty())
}

fn bool_arg(args: &serde_json::Value, key: &str) -> bool {
    args.get(key).and_then(|v| v.as_bool()).unwrap_or(false)
}

fn timestamp_now() -> String {
    chrono::Utc::now().format("%Y-%m-%dT%H:%M:%SZ").to_string()
}

static SOURCE_ID_RE: LazyLock<Regex> =
    LazyLock::new(|| Regex::new(r"\[S(\d+)\]").expect("source id regex"));

static REF_ID_RE: LazyLock<Regex> =
    LazyLock::new(|| Regex::new(r"\[([SGL])(\d+)\]").expect("ref id regex"));

static PATH_LINE_RE: LazyLock<Regex> = LazyLock::new(|| {
    Regex::new(
        r"(?:[A-Za-z0-9_.\-]+[/\\])+[A-Za-z0-9_.\-]+\.(?:go|java|kt|py|rs|c|cpp|cc|h|hpp|cs|js|jsx|ts|tsx|swift|rb|php|scala|m|mm|dart|lua|hs|ex|exs|erl)`?(?::L?\d+|#L\d+)(?:\s*[-–]\s*L?\d+)?",
    )
    .expect("path:line regex")
});

static FUNC_SIGNATURE_RE: LazyLock<Regex> = LazyLock::new(|| {
    Regex::new(
        r"^\s*(?:func\s+\w+\s*\(|def\s+\w+\s*\(|fn\s+\w+\s*\(|public\s+(?:static\s+)?\w[\w<>\[\]]*\s+\w+\s*\(|class\s+\w+\s*[\(:{])",
    )
    .expect("function signature regex")
});

static UNFILLED_PLACEHOLDER_RE: LazyLock<Regex> =
    LazyLock::new(|| Regex::new(r"<\s*(?:…|\.\.\.)\s*>").expect("placeholder regex"));

pub(super) async fn open_session(
    state: &CuratorState,
    security: &SecurityPolicy,
    tool: &str,
) -> anyhow::Result<CuratorActive> {
    let key = session_key();
    let base = curators_base_dir(&crate::util::strip_verbatim_prefix(security.workspace_dir()));
    let lookup = state.clone();
    let resolved = tokio::task::spawn_blocking(move || lookup.resolve(&key, &base))
        .await
        .map_err(|e| anyhow::anyhow!("{tool} internal task error: {e}"))?;
    let Some(session) = resolved else {
        state.set_enforcement(false);
        anyhow::bail!(
            "{tool} requires an open Curator document. Call enter_curator_mode(intent=...) to start one, or enter_curator_mode(intent=..., slug=<existing slug>) to reopen an earlier document."
        );
    };
    if let Err(e) = ensure_inside_curator(&session.root_dir, security) {
        state.clear();
        anyhow::bail!("{tool}: {e}");
    }
    Ok(session)
}

pub(super) async fn writable_session(
    state: &CuratorState,
    security: &SecurityPolicy,
    tool: &str,
) -> anyhow::Result<CuratorActive> {
    let mut session = open_session(state, security, tool).await?;
    if session.is_delivered() {
        session.delivered_at = None;
        let reopened = session.clone();
        tokio::task::spawn_blocking(move || reopened.persist())
            .await
            .map_err(|e| anyhow::anyhow!("{tool} internal task error: {e}"))?
            .map_err(|e| anyhow::anyhow!("{tool}: failed to update the document record: {e}"))?;
        state.set(session.clone());
    }
    state.set_enforcement(true);
    Ok(session)
}

pub struct EnterCuratorModeTool {
    state: CuratorState,
    workspace_root: Arc<RwLock<PathBuf>>,
}

impl EnterCuratorModeTool {
    pub fn new(state: CuratorState, workspace_root: Arc<RwLock<PathBuf>>) -> Self {
        Self {
            state,
            workspace_root,
        }
    }
}

#[async_trait]
impl Tool for EnterCuratorModeTool {
    fn name(&self) -> &str {
        "enter_curator_mode"
    }

    fn effect(&self) -> crate::tools::ToolEffect {
        crate::tools::ToolEffect::WritesFiles
    }

    fn description(&self) -> &str {
        "Open a Curator document: creates `<workspace>/.senwork/curators/<slug>/` with \
         research_notes.md, sources.md, draft.md, final.md and impl_blueprint.md. When a document \
         is already open in this chat the call returns it with its progress instead of starting \
         over; pass `slug` to reopen an earlier document. Must be called before `curator_collect` \
         / `curator_template_apply` / `exit_curator_mode`."
    }

    fn parameters_schema(&self) -> serde_json::Value {
        json!({
            "type": "object",
            "properties": {
                "intent": { "type": "string", "description": "Concise restatement of the user's goal (1–3 sentences)." },
                "template": {
                    "type": "string",
                    "enum": curator_template_enum(),
                    "description": "Target document template (default `paper_imrad`). Aliases: `paper` → paper_imrad, `solution` → solution_functional. Custom templates from the user template library are also included; call `curator_template_list` to discover their ids."
                },
                "slug": { "type": "string", "description": "Optional slug for the `.senwork/curators/<slug>/` directory. Passing the slug of an existing directory reopens that document with everything already collected. Without it the slug is derived from the intent; when that directory is taken by another document a numeric suffix is appended (`my-doc-2`)." },
                "new_document": { "type": "boolean", "description": "Start a separate document even though one is already open in this chat (default false: the open document is returned instead)." }
            },
            "required": ["intent"]
        })
    }

    async fn execute(&self, args: serde_json::Value) -> anyhow::Result<ToolResult> {
        let Some(intent) = str_arg(&args, "intent").map(str::to_string) else {
            return Ok(rejected("enter_curator_mode requires a non-empty 'intent'."));
        };
        let requested_template = match str_arg(&args, "template") {
            Some(id) => match resolved_for(id) {
                Some(template) => Some(template),
                None => return Ok(rejected(unknown_template_message("enter_curator_mode", id))),
            },
            None => None,
        };
        let explicit_slug = str_arg(&args, "slug").map(slugify);
        let new_document = bool_arg(&args, "new_document");
        let workspace = self.workspace_root.read().clone();
        let workspace = if workspace.as_os_str().is_empty() {
            std::env::current_dir()?
        } else {
            workspace
        };
        let request = OpenRequest {
            state: self.state.clone(),
            key: session_key(),
            workspace: crate::util::strip_verbatim_prefix(workspace),
            intent,
            requested_template,
            explicit_slug,
            new_document,
            now: timestamp_now(),
        };
        let opened = tokio::task::spawn_blocking(move || open_document(request))
            .await
            .map_err(|e| anyhow::anyhow!("enter_curator_mode internal task error: {e}"))??;

        for (path, bytes) in &opened.created {
            crate::session::record_write_for_current_session(path);
            crate::agent::file_edit_emitter::emit_file_create(path, bytes, None).await;
        }

        self.state.set(opened.session);
        self.state.set_enforcement(true);

        Ok(ToolResult {
            success: true,
            output: opened.report,
            error: None,
        })
    }
}

pub struct CuratorCollectTool {
    state: CuratorState,
    security: Arc<SecurityPolicy>,
}

impl CuratorCollectTool {
    pub fn new(state: CuratorState, security: Arc<SecurityPolicy>) -> Self {
        Self { state, security }
    }
}

#[async_trait]
impl Tool for CuratorCollectTool {
    fn name(&self) -> &str {
        "curator_collect"
    }

    fn effect(&self) -> crate::tools::ToolEffect {
        crate::tools::ToolEffect::WritesFiles
    }

    fn description(&self) -> &str {
        "Append a research note or external source to the active Curator session. \
         For external sources set kind=\"source\" with title/url/note. For workspace notes set \
         kind=\"note\" with path/lines/excerpt/commentary."
    }

    fn parameters_schema(&self) -> serde_json::Value {
        json!({
            "type": "object",
            "properties": {
                "kind": {
                    "type": "string",
                    "enum": ["source", "note"],
                    "description": "`source` appends to sources.md; `note` appends to research_notes.md."
                },
                "title": { "type": "string", "description": "Source title (for kind=source)." },
                "url": { "type": "string", "description": "Source URL (for kind=source)." },
                "author": { "type": "string" },
                "published_at": { "type": "string" },
                "note": { "type": "string", "description": "Free-form commentary." },
                "path": { "type": "string", "description": "Workspace path (for kind=note)." },
                "lines": { "type": "string", "description": "Line range, e.g. 12-45 (for kind=note)." },
                "excerpt": { "type": "string", "description": "Verbatim excerpt (for kind=note)." },
                "commentary": { "type": "string", "description": "Why this excerpt matters (for kind=note)." },
                "tags": { "type": "array", "items": { "type": "string" } }
            },
            "required": ["kind"]
        })
    }

    async fn execute(&self, args: serde_json::Value) -> anyhow::Result<ToolResult> {
        let kind = args
            .get("kind")
            .and_then(|v| v.as_str())
            .map(str::to_ascii_lowercase)
            .unwrap_or_default();
        if !matches!(kind.as_str(), "source" | "note") {
            return Ok(rejected(format!(
                "curator_collect: unknown kind '{kind}'. Use kind=\"source\" (title + url, registers an [Sn] reference) or kind=\"note\" (path / excerpt / commentary, appended to research_notes.md)."
            )));
        }
        let source_fields = (str_arg(&args, "title"), str_arg(&args, "url"));
        if kind == "source" && (source_fields.0.is_none() || source_fields.1.is_none()) {
            return Ok(rejected(
                "curator_collect kind=source requires non-empty 'title' and 'url'.",
            ));
        }
        if kind == "note"
            && ["path", "excerpt", "commentary", "note"]
                .iter()
                .all(|key| str_arg(&args, key).is_none())
        {
            return Ok(rejected(
                "curator_collect kind=note requires at least one of 'path', 'excerpt', 'commentary' or 'note'.",
            ));
        }
        let active = match writable_session(&self.state, &self.security, "curator_collect").await {
            Ok(session) => session,
            Err(e) => return Ok(rejected(e.to_string())),
        };
        let timestamp = timestamp_now();
        let tags = collect_str_array(args.get("tags"));
        let (target_file, payload, receipt) = if kind == "source" {
            let (title, url) = (
                source_fields.0.unwrap_or_default(),
                source_fields.1.unwrap_or_default(),
            );
            let (known, id) = {
                let root = active.root_dir.clone();
                let key = normalize_source_url(url);
                tokio::task::spawn_blocking(move || -> anyhow::Result<(Option<String>, String)> {
                    Ok((
                        registered_sources(&root).remove(&key),
                        next_source_id(&root)?,
                    ))
                })
                .await
                .map_err(|e| anyhow::anyhow!("curator_collect internal task error: {e}"))??
            };
            if let Some(existing) = known {
                return Ok(ToolResult {
                    success: true,
                    output: format!(
                        "`{url}` is already registered as {existing} in sources.md; nothing was added. Cite it as {existing}."
                    ),
                    error: None,
                });
            }
            let mut payload = format!("## {id}  -  {title}\n- URL: <{url}>\n");
            for (label, key) in [("Author", "author"), ("Published", "published_at")] {
                if let Some(value) = str_arg(&args, key) {
                    payload.push_str(&format!("- {label}: {value}\n"));
                }
            }
            if let Some(tags) = tags.as_ref() {
                payload.push_str(&format!("- Tags: {}\n", tags.join(", ")));
            }
            if let Some(note) = str_arg(&args, "note") {
                payload.push_str(&format!("- Note: {note}\n"));
            }
            payload.push_str(&format!("- Captured: {timestamp}\n\n"));
            (
                active.root_dir.join("sources.md"),
                payload,
                format!("Registered {id} in sources.md. Cite it as {id}."),
            )
        } else {
            let header = match (str_arg(&args, "path"), str_arg(&args, "lines")) {
                (Some(path), Some(lines)) => format!("## `{path}` (lines {lines})"),
                (Some(path), None) => format!("## `{path}`"),
                _ => format!("## Research note @ {timestamp}"),
            };
            let mut payload = format!("{header}\n");
            if let Some(commentary) = str_arg(&args, "commentary") {
                payload.push_str(&format!("- Commentary: {commentary}\n"));
            }
            if let Some(tags) = tags.as_ref() {
                payload.push_str(&format!("- Tags: {}\n", tags.join(", ")));
            }
            if let Some(excerpt) = str_arg(&args, "excerpt") {
                let fence = if excerpt.contains("```") { "````" } else { "```" };
                payload.push_str(&format!("\n{fence}text\n{excerpt}\n{fence}\n"));
            }
            if let Some(extra) = str_arg(&args, "note") {
                payload.push_str(&format!("\n{extra}\n"));
            }
            payload.push('\n');
            let receipt = format!(
                "Appended a research note ({} characters) to research_notes.md.",
                payload.chars().count()
            );
            (active.root_dir.join("research_notes.md"), payload, receipt)
        };
        let (before_bytes, after_bytes) = {
            let target = target_file.clone();
            tokio::task::spawn_blocking(
                move || -> anyhow::Result<(Option<Vec<u8>>, Option<Vec<u8>>)> {
                    let before = std::fs::read(&target).ok();
                    append_file(&target, &payload)?;
                    let after = std::fs::read(&target).ok();
                    Ok((before, after))
                },
            )
            .await
            .map_err(|e| anyhow::anyhow!("curator_collect internal task error: {e}"))??
        };
        crate::session::record_write_for_current_session(&target_file);
        if let Some(after) = after_bytes.as_deref() {
            crate::agent::file_edit_emitter::emit_file_edit(
                &target_file,
                before_bytes.as_deref(),
                Some(after),
                None,
            )
            .await;
        }
        Ok(ToolResult {
            success: true,
            output: format!("{receipt} File: `{}`", display_path(&target_file)),
            error: None,
        })
    }
}

pub struct CuratorDeepCollectTool {
    state: CuratorState,
    security: Arc<SecurityPolicy>,
    web_search: Arc<WebSearchTool>,
    web_fetch: Arc<WebFetchTool>,
}

impl CuratorDeepCollectTool {
    pub fn new(
        state: CuratorState,
        security: Arc<SecurityPolicy>,
        web_search: Arc<WebSearchTool>,
        web_fetch: Arc<WebFetchTool>,
    ) -> Self {
        Self {
            state,
            security,
            web_search,
            web_fetch,
        }
    }
}

#[async_trait]
impl Tool for CuratorDeepCollectTool {
    fn name(&self) -> &str {
        "curator_deep_collect"
    }

    fn effect(&self) -> crate::tools::ToolEffect {
        crate::tools::ToolEffect::WritesFiles
    }

    fn description(&self) -> &str {
        "Curator-only deep research pipeline: runs web_search with multi-engine fan-out, picks the \
         top N (default 5) URLs, fetches each page through web_fetch (with Jina/Firecrawl \
         fallback for JS-heavy sites), appends a long excerpt of each page to research_notes.md \
         and registers a [Sn] entry in sources.md. Use this as the primary collection action \
         instead of issuing search + fetch + curator_collect manually for every URL."
    }

    fn parameters_schema(&self) -> serde_json::Value {
        json!({
            "type": "object",
            "properties": {
                "query": { "type": "string", "description": "Search query (required)." },
                "category": {
                    "type": "string",
                    "enum": ["web", "academic", "code", "cn", "news", "social"],
                    "description": "Search category routed to web_search."
                },
                "time_range": {
                    "type": "string",
                    "enum": ["day", "week", "month", "year"],
                    "description": "Freshness filter for engines that support it."
                },
                "locale": { "type": "string", "description": "Optional locale hint." },
                "max_sources": {
                    "type": "integer",
                    "minimum": 1,
                    "maximum": 12,
                    "description": "Top URLs to fetch and append (default 5)."
                },
                "max_results": {
                    "type": "integer",
                    "minimum": 1,
                    "maximum": 30,
                    "description": "Search-side result cap (default 12)."
                },
                "snippet_chars": {
                    "type": "integer",
                    "minimum": 400,
                    "maximum": 12000,
                    "description": "How much body text to keep per page in research_notes.md (default 3500)."
                },
                "tags": { "type": "array", "items": { "type": "string" } }
            },
            "required": ["query"]
        })
    }

    async fn execute(&self, args: serde_json::Value) -> anyhow::Result<ToolResult> {
        let Some(query) = str_arg(&args, "query").map(str::to_string) else {
            return Ok(rejected("curator_deep_collect requires a non-empty 'query'."));
        };
        let active =
            match writable_session(&self.state, &self.security, "curator_deep_collect").await {
                Ok(session) => session,
                Err(e) => return Ok(rejected(e.to_string())),
            };

        let max_sources = args
            .get("max_sources")
            .and_then(|v| v.as_u64())
            .map(|n| n as usize)
            .unwrap_or(5)
            .clamp(1, 12);
        let max_results = args
            .get("max_results")
            .and_then(|v| v.as_u64())
            .map(|n| n as usize)
            .unwrap_or(12)
            .clamp(max_sources, 30);
        let snippet_chars = args
            .get("snippet_chars")
            .and_then(|v| v.as_u64())
            .map(|n| n as usize)
            .unwrap_or(3500)
            .clamp(400, 12000);
        let tags = collect_str_array(args.get("tags"));

        let mut search_args = json!({
            "query": query,
            "multi": true,
            "max_results": max_results,
        });
        if let Some(category) = args.get("category").and_then(|v| v.as_str()) {
            search_args["category"] = json!(category);
        }
        if let Some(time_range) = args.get("time_range").and_then(|v| v.as_str()) {
            search_args["time_range"] = json!(time_range);
        }
        if let Some(locale) = args.get("locale").and_then(|v| v.as_str()) {
            search_args["locale"] = json!(locale);
        }

        let hits = match self.web_search.search_hits(search_args).await {
            Ok(hits) => hits,
            Err(e) => {
                return Ok(rejected(format!(
                    "curator_deep_collect: the web search for '{query}' failed: {e}. Retry with another query, or register known pages with curator_collect(kind=\"source\", title=..., url=...)."
                )));
            }
        };

        if hits.is_empty() {
            return Ok(rejected(format!(
                "curator_deep_collect: the web search returned no results for '{query}'. Try a different query or category."
            )));
        }

        let known_sources = {
            let root = active.root_dir.clone();
            tokio::task::spawn_blocking(move || registered_sources(&root))
                .await
                .map_err(|e| anyhow::anyhow!("curator_deep_collect internal task error: {e}"))?
        };
        let mut seen_urls = std::collections::HashSet::new();
        let mut selected: Vec<_> = Vec::new();
        let mut already_registered: Vec<String> = Vec::new();
        for hit in hits.iter() {
            if hit.url.trim().is_empty() {
                continue;
            }
            let key = normalize_source_url(&hit.url);
            if !seen_urls.insert(key.clone()) {
                continue;
            }
            if let Some(existing) = known_sources.get(&key) {
                already_registered.push(format!("{existing} {}", hit.url));
                continue;
            }
            selected.push(hit.clone());
            if selected.len() >= max_sources {
                break;
            }
        }
        if selected.is_empty() {
            if !already_registered.is_empty() {
                return Ok(ToolResult {
                    success: true,
                    output: format!(
                        "curator_deep_collect query=`{query}`: every result is already registered in sources.md, nothing was added.\n  - {}\nUse a different query angle to find new sources.",
                        already_registered.join("\n  - ")
                    ),
                    error: None,
                });
            }
            return Ok(rejected(format!(
                "curator_deep_collect: the search results for '{query}' contain no usable URLs. Try a different query or category."
            )));
        }

        let timestamp = timestamp_now();
        let mut summary_lines: Vec<String> = Vec::new();
        let mut total_appended: usize = 0;
        let mut failures: Vec<String> = Vec::new();

        let notes_path = active.root_dir.join("research_notes.md");
        let sources_path = active.root_dir.join("sources.md");
        let session_header = format!(
            "\n\n## Deep collect @ {timestamp}  -  query `{query}`\n- max_sources: {max_sources}\n- search hits: {}\n\n",
            hits.len()
        );
        let (notes_before, notes_after_header) = {
            let notes_path = notes_path.clone();
            let session_header = session_header.clone();
            tokio::task::spawn_blocking(
                move || -> anyhow::Result<(Option<Vec<u8>>, Option<Vec<u8>>)> {
                    let before = std::fs::read(&notes_path).ok();
                    append_file(&notes_path, &session_header)?;
                    let after = std::fs::read(&notes_path).ok();
                    Ok((before, after))
                },
            )
            .await
            .map_err(|e| anyhow::anyhow!("curator_deep_collect internal task error: {e}"))??
        };
        if let Some(after) = notes_after_header.as_deref() {
            crate::session::record_write_for_current_session(&notes_path);
            crate::agent::file_edit_emitter::emit_file_edit(
                &notes_path,
                notes_before.as_deref(),
                Some(after),
                None,
            )
            .await;
        }
        total_appended += session_header.len();

        let tool_timeout_secs = crate::services::try_get_services()
            .and_then(|svc| svc.config().pacing.tool_timeout_secs)
            .filter(|s| *s > 0)
            .unwrap_or(600);
        let fetch_budget = std::time::Duration::from_secs(
            tool_timeout_secs
                .saturating_mul(3)
                .saturating_div(4)
                .clamp(60, 480),
        );
        let deadline = tokio::time::Instant::now() + fetch_budget;
        const PER_FETCH_TIMEOUT: std::time::Duration = std::time::Duration::from_secs(75);
        const FETCH_CONCURRENCY: usize = 3;

        enum FetchOutcome {
            Body(String),
            Failed(String),
            Skipped,
        }

        let fetch_inputs: Vec<(usize, String, String)> = selected
            .iter()
            .enumerate()
            .map(|(idx, hit)| {
                let label = if hit.engine.is_empty() {
                    "search".to_string()
                } else {
                    hit.engine.clone()
                };
                (idx, hit.url.clone(), label)
            })
            .collect();
        let web_fetch = self.web_fetch.clone();
        let mut fetched: Vec<(usize, FetchOutcome)> = futures_util::stream::iter(
            fetch_inputs.into_iter().map(|(idx, url, label)| {
                let web_fetch = web_fetch.clone();
                let position = idx + 1;
                async move {
                    let now = tokio::time::Instant::now();
                    if now >= deadline {
                        tracing::warn!(
                            target: "tools.curator_deep_collect",
                            position,
                            url = %url,
                            "skipping fetch: deep-collect time budget exhausted"
                        );
                        return (idx, FetchOutcome::Skipped);
                    }
                    tracing::info!(
                        target: "tools.curator_deep_collect",
                        position,
                        engine = %label,
                        url = %url,
                        "fetching"
                    );
                    let remaining = deadline.saturating_duration_since(now);
                    let this_timeout = PER_FETCH_TIMEOUT.min(remaining);
                    let fetch_args = json!({ "url": url });
                    let exec = crate::agent::loop_::execute_tool_panic_safe(
                        web_fetch.as_ref(),
                        "web_fetch",
                        fetch_args,
                    );
                    let outcome = match tokio::time::timeout(this_timeout, exec).await {
                        Ok(Ok(r)) => {
                            if r.success {
                                let body = r.output.trim().to_string();
                                if body.is_empty() {
                                    FetchOutcome::Failed("empty body".to_string())
                                } else {
                                    FetchOutcome::Body(body)
                                }
                            } else {
                                FetchOutcome::Failed(
                                    r.error.unwrap_or_else(|| "unknown error".to_string()),
                                )
                            }
                        }
                        Ok(Err(e)) => FetchOutcome::Failed(format!("web_fetch threw: {e}")),
                        Err(_) => {
                            tracing::warn!(
                                target: "tools.curator_deep_collect",
                                position,
                                url = %url,
                                timeout_secs = this_timeout.as_secs(),
                                "fetch exceeded per-source timeout; moving on"
                            );
                            FetchOutcome::Failed(format!(
                                "fetch timed out after {}s",
                                this_timeout.as_secs()
                            ))
                        }
                    };
                    (idx, outcome)
                }
            }),
        )
        .buffer_unordered(FETCH_CONCURRENCY)
        .collect()
        .await;
        fetched.sort_by_key(|(idx, _)| *idx);

        let mut skipped = 0usize;
        let mut succeeded = 0usize;
        for (idx, outcome) in fetched {
            let hit = &selected[idx];
            let position = idx + 1;
            let label = if hit.engine.is_empty() { "search" } else { hit.engine.as_str() };

            let body = match outcome {
                FetchOutcome::Body(b) => b,
                FetchOutcome::Skipped => {
                    skipped += 1;
                    summary_lines.push(format!(
                        "  {position}. ⏭ [{label}] {}  -  skipped (time budget reached)",
                        hit.title
                    ));
                    continue;
                }
                FetchOutcome::Failed(reason) => {
                    failures.push(format!("{} ({}): {reason}", hit.title, hit.url));
                    summary_lines.push(format!(
                        "  {position}. ✗ [{label}] {}  -  fetch failed: {reason}",
                        hit.title
                    ));
                    continue;
                }
            };

            let persist = {
                let root_dir = active.root_dir.clone();
                let sources_path = sources_path.clone();
                let notes_path = notes_path.clone();
                let title = hit.title.clone();
                let url = hit.url.clone();
                let label = label.to_string();
                let description = hit.description.clone();
                let tags = tags.clone();
                let query = query.clone();
                let timestamp = timestamp.clone();
                let body_owned = body.to_string();
                tokio::task::spawn_blocking(move || -> anyhow::Result<DeepHitPersist> {
                    let trimmed: String = body_owned.chars().take(snippet_chars).collect();
                    let truncated = body_owned.chars().count() > snippet_chars;

                    let source_id = next_source_id(&root_dir)?;
                    let mut source_entry = String::new();
                    source_entry.push_str(&format!("## {source_id}  -  {title}\n"));
                    source_entry.push_str(&format!("- URL: <{url}>\n"));
                    source_entry.push_str(&format!("- Engine: {label}\n"));
                    if !description.trim().is_empty() {
                        source_entry.push_str(&format!("- Search snippet: {}\n", description.trim()));
                    }
                    if let Some(tag_list) = tags.as_ref() {
                        source_entry.push_str(&format!("- Tags: {}\n", tag_list.join(", ")));
                    }
                    source_entry.push_str(&format!("- Captured: {timestamp}\n"));
                    source_entry.push_str(&format!(
                        "- Captured via: curator_deep_collect (query=`{query}`)\n\n"
                    ));
                    let sources_before = std::fs::read(&sources_path).ok();
                    append_file(&sources_path, &source_entry)?;
                    let sources_after = std::fs::read(&sources_path).ok();

                    let mut note_block = String::new();
                    note_block.push_str(&format!("### {source_id}  -  {title}\n"));
                    note_block.push_str(&format!("- URL: <{url}>\n"));
                    note_block.push_str(&format!("- Engine: {label}\n"));
                    if truncated {
                        note_block.push_str(&format!(
                            "- Excerpt ({} of {} chars):\n",
                            trimmed.chars().count(),
                            body_owned.chars().count()
                        ));
                    } else {
                        note_block.push_str(&format!(
                            "- Excerpt ({} chars):\n",
                            trimmed.chars().count()
                        ));
                    }
                    note_block.push_str("\n```text\n");
                    note_block.push_str(&trimmed);
                    if !trimmed.ends_with('\n') {
                        note_block.push('\n');
                    }
                    if truncated {
                        note_block.push_str(
                            "... [truncated; fetch the URL again to read the rest] ...\n",
                        );
                    }
                    note_block.push_str("```\n\n");
                    let notes_before = std::fs::read(&notes_path).ok();
                    append_file(&notes_path, &note_block)?;
                    let notes_after = std::fs::read(&notes_path).ok();

                    let summary_line = format!(
                        "  {position}. ✓ [{label}] {title}  -  {} chars (id={source_id})",
                        trimmed.chars().count()
                    );
                    Ok(DeepHitPersist {
                        sources_before,
                        sources_after,
                        notes_before,
                        notes_after,
                        appended: note_block.len() + source_entry.len(),
                        summary_line,
                    })
                })
                .await
                .map_err(|e| anyhow::anyhow!("curator_deep_collect internal task error: {e}"))??
            };

            if let Some(after) = persist.sources_after.as_deref() {
                crate::session::record_write_for_current_session(&sources_path);
                crate::agent::file_edit_emitter::emit_file_edit(
                    &sources_path,
                    persist.sources_before.as_deref(),
                    Some(after),
                    None,
                )
                .await;
            }
            if let Some(after) = persist.notes_after.as_deref() {
                crate::session::record_write_for_current_session(&notes_path);
                crate::agent::file_edit_emitter::emit_file_edit(
                    &notes_path,
                    persist.notes_before.as_deref(),
                    Some(after),
                    None,
                )
                .await;
            }
            total_appended += persist.appended;
            succeeded += 1;
            summary_lines.push(persist.summary_line);
        }

        let mut output = format!(
            "curator_deep_collect query=`{query}` fetched {succeeded}/{} sources ({} bytes appended).\n",
            selected.len(),
            total_appended
        );
        if skipped > 0 {
            output.push_str(&format!(
                "Note: {skipped} source(s) skipped to stay within the deep-collect time budget; re-run curator_deep_collect (or web_fetch) for the remaining URLs if needed.\n"
            ));
        }
        if !summary_lines.is_empty() {
            output.push_str("Sources:\n");
            output.push_str(&summary_lines.join("\n"));
            output.push('\n');
        }
        if !already_registered.is_empty() {
            output.push_str(&format!(
                "\nAlready registered, not fetched again ({}):\n  - {}\n",
                already_registered.len(),
                already_registered.join("\n  - ")
            ));
        }
        if !failures.is_empty() {
            output.push_str(&format!(
                "\nFailures ({}):\n  - {}\n",
                failures.len(),
                failures.join("\n  - ")
            ));
        }
        let success = succeeded > 0;
        Ok(ToolResult {
            success,
            output,
            error: if success {
                None
            } else {
                Some(format!(
                    "curator_deep_collect: none of the {} candidate URLs returned usable content.",
                    selected.len()
                ))
            },
        })
    }
}

pub struct CuratorTemplateListTool;

impl Default for CuratorTemplateListTool {
    fn default() -> Self {
        Self
    }
}

impl CuratorTemplateListTool {
    pub fn new() -> Self {
        Self
    }
}

#[async_trait]
impl Tool for CuratorTemplateListTool {
    fn name(&self) -> &str {
        "curator_template_list"
    }

    fn effect(&self) -> crate::tools::ToolEffect {
        crate::tools::ToolEffect::ReadOnly
    }

    fn description(&self) -> &str {
        "List all Curator document templates  -  5 academic paper styles (IMRaD / APA 7 / MLA 9 / Chicago 17-18 / GB/T 7714), 8 software solution standards (Functional / GB/T 8567-2006 / 1988 / IEEE 830 / ISO 29148 / ISO 42010 / IEEE 1016 / ISO 12207), 1 technical report, plus any custom templates added through the user template library."
    }

    fn parameters_schema(&self) -> serde_json::Value {
        json!({"type": "object", "properties": {}, "required": []})
    }

    async fn execute(&self, _args: serde_json::Value) -> anyhow::Result<ToolResult> {
        Ok(ToolResult {
            success: true,
            output: list_summary(),
            error: None,
        })
    }
}

pub struct CuratorTemplateApplyTool {
    state: CuratorState,
    security: Arc<SecurityPolicy>,
}

impl CuratorTemplateApplyTool {
    pub fn new(state: CuratorState, security: Arc<SecurityPolicy>) -> Self {
        Self { state, security }
    }
}

#[async_trait]
impl Tool for CuratorTemplateApplyTool {
    fn name(&self) -> &str {
        "curator_template_apply"
    }

    fn effect(&self) -> crate::tools::ToolEffect {
        crate::tools::ToolEffect::WritesFiles
    }

    fn description(&self) -> &str {
        "Reset the open Curator document's draft.md (and optionally impl_blueprint.md) to a bundled template. Use this when switching the document type during research."
    }

    fn parameters_schema(&self) -> serde_json::Value {
        json!({
            "type": "object",
            "properties": {
                "template": {
                    "type": "string",
                    "enum": curator_template_enum(),
                    "description": "Template id to apply. Aliases: `paper` → paper_imrad, `solution` → solution_functional. Custom templates from the user template library are also included; call `curator_template_list` to discover their ids."
                },
                "include_blueprint": { "type": "boolean", "description": "Also reset impl_blueprint.md (default true)." },
                "force": { "type": "boolean", "description": "Overwrite draft.md even though it was edited after the last template was applied (default false). An untouched template skeleton is replaced without it." }
            },
            "required": ["template"]
        })
    }

    async fn execute(&self, args: serde_json::Value) -> anyhow::Result<ToolResult> {
        let Some(template_id) = str_arg(&args, "template") else {
            return Ok(rejected("curator_template_apply requires a 'template' id."));
        };
        let Some(resolved) = resolved_for(template_id) else {
            return Ok(rejected(unknown_template_message(
                "curator_template_apply",
                template_id,
            )));
        };
        let include_blueprint = args
            .get("include_blueprint")
            .and_then(|v| v.as_bool())
            .unwrap_or(true);
        let force = bool_arg(&args, "force");
        let mut active =
            match writable_session(&self.state, &self.security, "curator_template_apply").await {
                Ok(session) => session,
                Err(e) => return Ok(rejected(e.to_string())),
            };

        let draft_bytes = compose_draft_with_banner(&resolved.draft_markdown).into_bytes();
        let blueprint_bytes = resolved.blueprint_markdown.as_bytes().to_vec();
        let seed_hash = active.draft_seed_hash.clone();
        let previous_template = active.template_label().to_string();
        active.template = resolved.base_kind;
        active.template_id = resolved.id.clone();
        active.draft_seed_hash = content_hash(&draft_bytes);
        let record = active.clone();
        let prep = tokio::task::spawn_blocking(move || -> anyhow::Result<TemplateApplyPrep> {
            let draft_path = record.root_dir.join("draft.md");
            let draft_before = std::fs::read(&draft_path).ok();
            let untouched = match draft_before.as_deref() {
                None => true,
                Some(bytes) => {
                    bytes.iter().all(u8::is_ascii_whitespace)
                        || (!seed_hash.is_empty() && content_hash(bytes) == seed_hash)
                        || (seed_hash.is_empty() && is_template_seed(bytes, &previous_template))
                }
            };
            if !untouched && !force {
                return Ok(TemplateApplyPrep::AlreadyEdited);
            }
            crate::util::atomic_write(&draft_path, &draft_bytes)?;
            let blueprint = if include_blueprint {
                let blueprint_path = record.root_dir.join("impl_blueprint.md");
                let blueprint_before = std::fs::read(&blueprint_path).ok();
                crate::util::atomic_write(&blueprint_path, &blueprint_bytes)?;
                Some((blueprint_path, blueprint_before, blueprint_bytes))
            } else {
                None
            };
            record.persist()?;
            Ok(TemplateApplyPrep::Applied {
                draft_path,
                draft_before,
                draft_bytes,
                blueprint,
            })
        })
        .await
        .map_err(|e| anyhow::anyhow!("curator_template_apply internal task error: {e}"))??;

        let applied = match prep {
            TemplateApplyPrep::AlreadyEdited => {
                return Ok(rejected(format!(
                    "curator_template_apply: draft.md was edited after the last template was applied. Pass force=true to replace it with the `{}` skeleton (the current draft is lost), or keep the draft and restructure it by hand.",
                    resolved.id
                )));
            }
            TemplateApplyPrep::Applied {
                draft_path,
                draft_before,
                draft_bytes,
                blueprint,
            } => {
                crate::session::record_write_for_current_session(&draft_path);
                crate::agent::file_edit_emitter::emit_file_edit(
                    &draft_path,
                    draft_before.as_deref(),
                    Some(&draft_bytes),
                    None,
                )
                .await;
                let mut applied = vec!["draft.md".to_string()];
                if let Some((blueprint_path, blueprint_before, blueprint_bytes)) = blueprint {
                    crate::session::record_write_for_current_session(&blueprint_path);
                    crate::agent::file_edit_emitter::emit_file_edit(
                        &blueprint_path,
                        blueprint_before.as_deref(),
                        Some(&blueprint_bytes),
                        None,
                    )
                    .await;
                    applied.push("impl_blueprint.md".to_string());
                }
                applied
            }
        };

        self.state.set(active);
        Ok(ToolResult {
            success: true,
            output: format!(
                "Applied template `{}` to: {}",
                resolved.id,
                applied.join(", ")
            ),
            error: None,
        })
    }
}

enum TemplateApplyPrep {
    AlreadyEdited,
    Applied {
        draft_path: PathBuf,
        draft_before: Option<Vec<u8>>,
        draft_bytes: Vec<u8>,
        blueprint: Option<(PathBuf, Option<Vec<u8>>, Vec<u8>)>,
    },
}

pub struct ExitCuratorModeTool {
    plan_flag: PlanModeFlag,
    state: CuratorState,
    security: Arc<SecurityPolicy>,
}

impl ExitCuratorModeTool {
    pub fn new(plan_flag: PlanModeFlag, state: CuratorState, security: Arc<SecurityPolicy>) -> Self {
        Self {
            plan_flag,
            state,
            security,
        }
    }

    async fn abandon(&self, mut active: CuratorActive) -> anyhow::Result<ToolResult> {
        active.closed_at = Some(timestamp_now());
        let record = active.clone();
        let persisted = tokio::task::spawn_blocking(move || record.persist())
            .await
            .map_err(|e| anyhow::anyhow!("exit_curator_mode internal task error: {e}"))?;
        if let Err(e) = persisted {
            return Ok(rejected(format!(
                "exit_curator_mode: failed to update the document record in `{}`: {e}",
                display_path(&active.root_dir)
            )));
        }
        self.state.clear();
        Ok(ToolResult {
            success: true,
            output: format!(
                "Curator document `{slug}` closed without a deliverable. Everything collected so far stays in `{root}`; reopen it later with enter_curator_mode(intent=..., slug=\"{slug}\").",
                slug = active.slug,
                root = display_path(&active.root_dir)
            ),
            error: None,
        })
    }
}

#[async_trait]
impl Tool for ExitCuratorModeTool {
    fn name(&self) -> &str {
        "exit_curator_mode"
    }

    fn effect(&self) -> crate::tools::ToolEffect {
        crate::tools::ToolEffect::WritesFiles
    }

    fn description(&self) -> &str {
        "Deliver the open Curator document: validates the exit gates, saves final.md / impl_blueprint.md, renders final.docx with the document's template and returns a receipt for the IDE's Build → Switch-to-Agent flow. Call it with no arguments after writing final.md and impl_blueprint.md into the document directory, or pass the bodies as arguments. `abandon=true` closes the document without delivering it."
    }

    fn parameters_schema(&self) -> serde_json::Value {
        json!({
            "type": "object",
            "properties": {
                "final_content": {
                    "type": "string",
                    "description": format!(
                        "Polished Markdown body for final.md. Optional: when omitted, the current `final.md` in the document directory is delivered (write it with file_write first). Gate: ≥{} chars, ≥{} top-level `## ` sections and a closing References section listing the `[Sn]/[Gn]/[Ln]` entries of sources.md.",
                        contract::MIN_FINAL_CHARS,
                        contract::MIN_FINAL_SECTIONS
                    )
                },
                "impl_blueprint": {
                    "type": "string",
                    "description": format!(
                        "Polished Markdown body for impl_blueprint.md. Optional: when omitted, the current `impl_blueprint.md` in the document directory is used. Gate: ≥{} chars, ≥{} `## ` sections and at least one fenced command block (bash / sh / powershell / cmd).",
                        contract::MIN_BLUEPRINT_CHARS,
                        contract::MIN_BLUEPRINT_SECTIONS
                    )
                },
                "summary": {
                    "type": "string",
                    "description": "Optional one-paragraph executive summary shown on the document card."
                },
                "slug": {
                    "type": "string",
                    "description": "Optional slug of the document being delivered. It must match the open document; omit it in the normal case."
                },
                "template": {
                    "type": "string",
                    "enum": curator_template_enum(),
                    "description": "Optional template id to typeset final.docx with. Defaults to the template the document was opened with."
                },
                "allow_docx_skip": {
                    "type": "boolean",
                    "description": "Deliver Markdown only and skip the DOCX rendering. Use it only when the user asked for a Markdown-only deliverable."
                },
                "abandon": {
                    "type": "boolean",
                    "description": "Close the open document without delivering it because the user asked to stop. The collected files stay on disk and no document card is shown."
                }
            },
            "required": []
        })
    }

    async fn execute(&self, args: serde_json::Value) -> anyhow::Result<ToolResult> {
        let mut active =
            match open_session(&self.state, &self.security, "exit_curator_mode").await {
                Ok(session) => session,
                Err(e) => return Ok(rejected(e.to_string())),
            };
        if let Some(slug) = str_arg(&args, "slug") {
            if slugify(slug) != active.slug {
                return Ok(rejected(format!(
                    "exit_curator_mode: slug `{slug}` does not match the open document `{}`. Omit `slug`, or call enter_curator_mode(intent=..., slug=\"{slug}\") first to switch documents.",
                    active.slug
                )));
            }
        }
        if bool_arg(&args, "abandon") {
            return self.abandon(active).await;
        }
        if let Some(id) = str_arg(&args, "template") {
            let Some(template) = resolved_for(id) else {
                return Ok(rejected(unknown_template_message("exit_curator_mode", id)));
            };
            active.template = template.base_kind;
            active.template_id = template.id;
        }
        let summary = str_arg(&args, "summary").map(single_line);
        let skip_docx = bool_arg(&args, "allow_docx_skip");
        let final_arg = str_arg(&args, "final_content").map(str::to_string);
        let blueprint_arg = str_arg(&args, "impl_blueprint").map(str::to_string);
        let naming_terms = crate::services::try_get_services()
            .map(|svc| svc.config().curator.neutral_naming_terms.clone())
            .unwrap_or_else(crate::config::domain::curator::default_neutral_naming_terms);

        let checked = {
            let root = active.root_dir.clone();
            tokio::task::spawn_blocking(move || -> Result<Deliverables, String> {
                let deliverables = load_deliverables(&root, final_arg, blueprint_arg)?;
                let gates = GateReport {
                    structure: structure_gaps(&deliverables.final_md, &deliverables.blueprint),
                    content: content_rule_violations(&deliverables.final_md, &naming_terms),
                    evidence: evidence_gaps(&root),
                };
                match gates.into_rejection() {
                    Some(reason) => Err(reason),
                    None => Ok(deliverables),
                }
            })
            .await
            .map_err(|e| anyhow::anyhow!("exit_curator_mode internal task error: {e}"))?
        };
        let deliverables = match checked {
            Ok(deliverables) => deliverables,
            Err(reason) => return Ok(rejected(reason)),
        };

        let final_path = active.root_dir.join("final.md");
        let blueprint_path = active.root_dir.join("impl_blueprint.md");
        let docx_path = active.root_dir.join("final.docx");

        active.delivered_at = Some(timestamp_now());
        let prep = {
            let record = active.clone();
            let final_md = deliverables.final_md.clone();
            let blueprint = deliverables.blueprint.clone();
            tokio::task::spawn_blocking(move || {
                persist_deliverables(&record, &final_md, &blueprint, skip_docx)
            })
            .await
            .map_err(|e| anyhow::anyhow!("exit_curator_mode internal task error: {e}"))?
        };
        let (final_before, blueprint_before, docx_before_len, docx) = match prep {
            ExitPrep::WriteFailed(message) => return Ok(rejected(message)),
            ExitPrep::Done {
                final_before,
                blueprint_before,
                docx_before_len,
                docx,
            } => (final_before, blueprint_before, docx_before_len, docx),
        };

        if let DocxOutcome::Failed(detail) = &docx {
            tracing::warn!(
                target: "agent.curator_mode",
                detail = %detail,
                "exit_curator_mode: DOCX export failed; delivering the Markdown documents without it"
            );
        }

        crate::session::record_write_for_current_session(&final_path);
        if final_before.as_deref() != Some(deliverables.final_md.as_bytes()) {
            crate::agent::file_edit_emitter::emit_file_edit(
                &final_path,
                final_before.as_deref(),
                Some(deliverables.final_md.as_bytes()),
                None,
            )
            .await;
        }
        crate::session::record_write_for_current_session(&blueprint_path);
        if blueprint_before.as_deref() != Some(deliverables.blueprint.as_bytes()) {
            crate::agent::file_edit_emitter::emit_file_edit(
                &blueprint_path,
                blueprint_before.as_deref(),
                Some(deliverables.blueprint.as_bytes()),
                None,
            )
            .await;
        }
        if let DocxOutcome::Ready(len) = &docx {
            crate::session::record_write_for_current_session(&docx_path);
            crate::agent::file_edit_emitter::emit_file_edit_opaque(
                &docx_path,
                docx_before_len,
                Some(*len),
                crate::agent::file_edit_emitter::OpaqueContent::Binary,
                None,
            )
            .await;
            crate::library::register_tool_output(&docx_path, "curator", None, None);
        }

        self.plan_flag.set(false);
        self.state.set(active.clone());
        self.state.set_enforcement(false);

        let title = document_title(&deliverables.final_md).unwrap_or_else(|| active.slug.clone());
        let docx_line = match &docx {
            DocxOutcome::Ready(_) => format!("final.docx: `{}`", display_path(&docx_path)),
            DocxOutcome::Skipped => {
                "final.docx: skipped on request (Markdown-only deliverable)".to_string()
            }
            DocxOutcome::Failed(detail) => format!(
                "final.docx: not generated ({detail}); final.md and impl_blueprint.md were saved"
            ),
        };
        let lead_line = if matches!(docx, DocxOutcome::Ready(_)) {
            "Curator document delivered: final.md, impl_blueprint.md and final.docx are saved."
        } else {
            "Curator document delivered: final.md and impl_blueprint.md are saved (no DOCX, see below)."
        };
        let mut envelope = format!(
            "{ENVELOPE_BEGIN}\nslug: {}\ntemplate: {}\ntemplate_id: {}\ntitle: {}\nfinal_md_path: {}\nimpl_blueprint_path: {}\n",
            active.slug,
            active.template.label(),
            active.template_label(),
            single_line(&title),
            display_path(&final_path),
            display_path(&blueprint_path),
        );
        if matches!(docx, DocxOutcome::Ready(_)) {
            envelope.push_str(&format!("docx_path: {}\n", display_path(&docx_path)));
        }
        envelope.push_str(&format!(
            "final_chars: {}\n",
            deliverables.final_md.chars().count()
        ));
        if let Some(summary) = summary.as_deref() {
            envelope.push_str(&format!("summary: {summary}\n"));
        }
        envelope.push_str(ENVELOPE_END);

        let output = format!(
            "{lead_line}\n\
             final.md: `{}`\n\
             impl_blueprint.md: `{}`\n\
             {docx_line}\n\
             Slug: `{}`  |  Template: `{}`\n\n\
             The turn ends here. The user clicks Build → Switch on the document card to start the \
             engineering implementation in Agent mode, which must mirror impl_blueprint.md. To \
             revise the document later, edit the files in the document directory and call \
             exit_curator_mode() again.\n\n{envelope}",
            display_path(&final_path),
            display_path(&blueprint_path),
            active.slug,
            active.template_label(),
        );
        Ok(ToolResult {
            success: true,
            output,
            error: None,
        })
    }
}

struct Deliverables {
    final_md: String,
    blueprint: String,
}

fn is_final_placeholder(text: &str) -> bool {
    let trimmed = text.trim();
    trimmed.is_empty() || (trimmed.starts_with("# (final.md") && !trimmed.contains('\n'))
}

fn load_deliverables(
    root: &Path,
    final_arg: Option<String>,
    blueprint_arg: Option<String>,
) -> Result<Deliverables, String> {
    let final_source = match final_arg {
        Some(text) => text,
        None => std::fs::read_to_string(root.join("final.md")).unwrap_or_default(),
    };
    let final_md = strip_decorative_separators(strip_content_banner(&final_source));
    if is_final_placeholder(&final_md) {
        return Err(
            "exit_curator_mode REJECTED  -  `final.md` has not been written yet. Write the complete document to `final.md` in the document directory with file_write (or pass it as `final_content`), then call exit_curator_mode again."
                .to_string(),
        );
    }
    let blueprint = match blueprint_arg {
        Some(text) => text,
        None => std::fs::read_to_string(root.join("impl_blueprint.md")).unwrap_or_default(),
    };
    let blueprint = blueprint.trim().to_string();
    let is_skeleton = resolved_all()
        .iter()
        .any(|template| template.blueprint_markdown.trim() == blueprint);
    if blueprint.is_empty() || is_skeleton {
        return Err(
            "exit_curator_mode REJECTED  -  `impl_blueprint.md` is still the template skeleton. Write the implementation contract to `impl_blueprint.md` in the document directory with file_write (or pass it as `impl_blueprint`), then call exit_curator_mode again."
                .to_string(),
        );
    }
    Ok(Deliverables {
        final_md,
        blueprint,
    })
}

struct GateReport {
    structure: Vec<String>,
    content: Vec<String>,
    evidence: Vec<String>,
}

impl GateReport {
    fn into_rejection(self) -> Option<String> {
        let sections = [
            ("Document structure", self.structure),
            (
                "Content rules (describe design, mechanism and decisions in prose instead of pasting implementation source)",
                self.content,
            ),
            ("Research evidence", self.evidence),
        ];
        if sections.iter().all(|(_, items)| items.is_empty()) {
            return None;
        }
        let mut out = String::from(
            "exit_curator_mode REJECTED  -  nothing was delivered and no file was changed. Fix every item below, then call exit_curator_mode again.\n",
        );
        for (title, items) in sections {
            if items.is_empty() {
                continue;
            }
            out.push_str(&format!("\n{title}:\n{}\n", bullet_list(&items)));
        }
        Some(out.trim_end().to_string())
    }
}

enum DocxOutcome {
    Ready(u64),
    Skipped,
    Failed(String),
}

enum ExitPrep {
    WriteFailed(String),
    Done {
        final_before: Option<Vec<u8>>,
        blueprint_before: Option<Vec<u8>>,
        docx_before_len: Option<u64>,
        docx: DocxOutcome,
    },
}

fn persist_deliverables(
    record: &CuratorActive,
    final_md: &str,
    blueprint: &str,
    skip_docx: bool,
) -> ExitPrep {
    let root = &record.root_dir;
    let final_path = root.join("final.md");
    let blueprint_path = root.join("impl_blueprint.md");
    let docx_path = root.join("final.docx");
    let final_before = std::fs::read(&final_path).ok();
    let blueprint_before = std::fs::read(&blueprint_path).ok();
    if let Err(e) = crate::util::atomic_write(&final_path, final_md.as_bytes()) {
        return ExitPrep::WriteFailed(format!(
            "exit_curator_mode REJECTED  -  failed to save final.md at `{}`: {e}\n\nFix the IO error (permissions / disk space) and retry.",
            display_path(&final_path)
        ));
    }
    if let Err(e) = crate::util::atomic_write(&blueprint_path, blueprint.as_bytes()) {
        match final_before.as_deref() {
            Some(previous) => {
                let _ = crate::util::atomic_write(&final_path, previous);
            }
            None => {
                let _ = std::fs::remove_file(&final_path);
            }
        }
        return ExitPrep::WriteFailed(format!(
            "exit_curator_mode REJECTED  -  failed to save impl_blueprint.md at `{}`: {e}\n\nfinal.md was restored to its previous content. Fix the IO error and retry.",
            display_path(&blueprint_path)
        ));
    }

    let docx_before_len = std::fs::metadata(&docx_path).ok().map(|meta| meta.len());
    let docx = if skip_docx {
        DocxOutcome::Skipped
    } else {
        let rendered = render_docx(final_md, record.template, &docx_path)
            .map_err(|e| format!("the DOCX renderer returned an error: {e}"))
            .and_then(|()| verify_docx_artifact(&docx_path))
            .and_then(|()| {
                std::fs::metadata(&docx_path)
                    .map(|meta| meta.len())
                    .map_err(|e| format!("could not read the rendered DOCX: {e}"))
            });
        match rendered {
            Ok(len) => {
                if let Err(e) = super::delivery::record_docx(root, false) {
                    tracing::warn!(
                        target: "agent.curator_mode",
                        error = %e,
                        "exit_curator_mode: failed to write the DOCX delivery record"
                    );
                }
                DocxOutcome::Ready(len)
            }
            Err(detail) => {
                let _ = std::fs::remove_file(&docx_path);
                DocxOutcome::Failed(detail)
            }
        }
    };

    if let Err(e) = record.persist() {
        tracing::warn!(
            target: "agent.curator_mode",
            error = %e,
            "exit_curator_mode: failed to record the delivery in session.json"
        );
    }

    ExitPrep::Done {
        final_before,
        blueprint_before,
        docx_before_len,
        docx,
    }
}

struct DeepHitPersist {
    sources_before: Option<Vec<u8>>,
    sources_after: Option<Vec<u8>>,
    notes_before: Option<Vec<u8>>,
    notes_after: Option<Vec<u8>>,
    appended: usize,
    summary_line: String,
}

fn verify_docx_artifact(path: &Path) -> Result<(), String> {
    let metadata = std::fs::metadata(path)
        .map_err(|e| format!("metadata read failed: {e}"))?;
    if !metadata.is_file() {
        return Err("not a regular file".to_string());
    }
    let size = metadata.len();
    if size < 256 {
        return Err(format!(
            "file size {size} bytes is below the minimum DOCX threshold (256). The renderer likely produced an empty or truncated archive."
        ));
    }
    let mut header = [0u8; 4];
    use std::io::Read;
    let mut f = std::fs::File::open(path)
        .map_err(|e| format!("open for header check failed: {e}"))?;
    f.read_exact(&mut header)
        .map_err(|e| format!("could not read first 4 bytes: {e}"))?;
    if &header != b"PK\x03\x04" {
        return Err(format!(
            "header is {:02X?}; expected `PK\\x03\\x04` (ZIP/DOCX magic). The renderer wrote a non-DOCX payload.",
            header
        ));
    }
    Ok(())
}

struct OpenRequest {
    state: CuratorState,
    key: String,
    workspace: PathBuf,
    intent: String,
    requested_template: Option<ResolvedCuratorTemplate>,
    explicit_slug: Option<String>,
    new_document: bool,
    now: String,
}

struct OpenedDocument {
    session: CuratorActive,
    created: Vec<(PathBuf, Vec<u8>)>,
    report: String,
}

fn open_document(request: OpenRequest) -> anyhow::Result<OpenedDocument> {
    let base = curators_base_dir(&request.workspace);
    if !request.new_document {
        let open = request
            .state
            .resolve(&request.key, &base)
            .filter(|session| !session.is_delivered());
        if let Some(session) = open {
            let same_document = request
                .explicit_slug
                .as_deref()
                .is_none_or(|slug| slug == session.slug);
            if same_document {
                let mut report = progress_report(&session, &request.workspace, "already open");
                report.push_str(&kept_template_note(&session, &request));
                return Ok(OpenedDocument {
                    session,
                    created: Vec::new(),
                    report,
                });
            }
        }
    }
    let target_slug = request
        .explicit_slug
        .clone()
        .unwrap_or_else(|| slugify(&request.intent));
    let existing = base.join(&target_slug);
    if request.explicit_slug.is_some() && !request.new_document && existing.is_dir() {
        return reopen_document(existing, target_slug, &request);
    }
    create_document(&base, target_slug, &request)
}

fn kept_template_note(session: &CuratorActive, request: &OpenRequest) -> String {
    match request.requested_template.as_ref() {
        Some(requested) if requested.id != session.template_label() => format!(
            "\n\nThe document keeps its template `{}`; the requested `{}` was not applied. Call curator_template_apply(template=\"{}\") to switch templates.",
            session.template_label(),
            requested.id,
            requested.id
        ),
        _ => String::new(),
    }
}

fn reopen_document(
    dir: PathBuf,
    slug: String,
    request: &OpenRequest,
) -> anyhow::Result<OpenedDocument> {
    let mut session = CuratorActive::load(&dir).unwrap_or_else(|| {
        let template = request
            .requested_template
            .clone()
            .unwrap_or_else(|| resolved_or_default(""));
        CuratorActive {
            slug: slug.clone(),
            intent: request.intent.clone(),
            template: template.base_kind,
            template_id: template.id,
            root_dir: dir.clone(),
            started_at: request.now.clone(),
            session_id: String::new(),
            draft_seed_hash: String::new(),
            delivered_at: None,
            closed_at: None,
        }
    });
    session.slug = slug;
    session.root_dir = dir.clone();
    session.session_id = request.key.clone();
    session.delivered_at = None;
    session.closed_at = None;
    let template =
        resolved_for(session.template_label()).unwrap_or_else(|| resolved_or_default(""));
    let created = ensure_document_files(&dir, &template, &session.intent, &request.now)?;
    session.persist()?;
    let mut report = progress_report(&session, &request.workspace, "reopened");
    report.push_str(&kept_template_note(&session, request));
    Ok(OpenedDocument {
        session,
        created,
        report,
    })
}

fn create_document(
    base: &Path,
    slug: String,
    request: &OpenRequest,
) -> anyhow::Result<OpenedDocument> {
    let slug = uniquify_slug(base, slug);
    let dir = base.join(&slug);
    std::fs::create_dir_all(&dir)?;
    let template = request
        .requested_template
        .clone()
        .unwrap_or_else(|| resolved_or_default(""));
    let created = ensure_document_files(&dir, &template, &request.intent, &request.now)?;
    let draft_seed_hash = created
        .iter()
        .find(|(path, _)| path.file_name().is_some_and(|name| name == "draft.md"))
        .map(|(_, bytes)| content_hash(bytes))
        .unwrap_or_default();
    let session = CuratorActive {
        slug: slug.clone(),
        intent: request.intent.clone(),
        template: template.base_kind,
        template_id: template.id.clone(),
        root_dir: dir.clone(),
        started_at: request.now.clone(),
        session_id: request.key.clone(),
        draft_seed_hash,
        delivered_at: None,
        closed_at: None,
    };
    session.persist()?;
    let rel = relative_display(&dir, &request.workspace);
    let report = format!(
        "Curator document opened. slug=`{slug}` template={} root=`{}` (relative `{rel}`).\n\n\
         Files initialised:\n\
         - {rel}/research_notes.md\n\
         - {rel}/sources.md\n\
         - {rel}/draft.md\n\
         - {rel}/final.md\n\
         - {rel}/impl_blueprint.md\n\n\
         Workflow: collect evidence with the Curator collectors → organize it in draft.md → write \
         final.md and impl_blueprint.md into this directory → `exit_curator_mode()`.\n\n\
         Exit gates:\n{}",
        template.id,
        display_path(&dir),
        contract::gate_summary()
    );
    Ok(OpenedDocument {
        session,
        created,
        report,
    })
}

fn ensure_document_files(
    root: &Path,
    template: &ResolvedCuratorTemplate,
    intent: &str,
    now: &str,
) -> anyhow::Result<Vec<(PathBuf, Vec<u8>)>> {
    let seeds: [(&str, String); 5] = [
        ("research_notes.md", research_seed(intent, now)),
        ("sources.md", sources_seed(intent, now)),
        (
            "draft.md",
            compose_draft_with_banner(&template.draft_markdown),
        ),
        ("final.md", FINAL_PLACEHOLDER.to_string()),
        ("impl_blueprint.md", template.blueprint_markdown.clone()),
    ];
    let mut created = Vec::new();
    for (name, body) in seeds {
        let path = root.join(name);
        if path.exists() {
            continue;
        }
        std::fs::write(&path, &body)?;
        created.push((path, body.into_bytes()));
    }
    Ok(created)
}

fn progress_report(session: &CuratorActive, workspace: &Path, state_label: &str) -> String {
    let root = &session.root_dir;
    let evidence = evidence_counts(root);
    let draft_state = match std::fs::read(root.join("draft.md")) {
        Ok(bytes)
            if !session.draft_seed_hash.is_empty()
                && content_hash(&bytes) == session.draft_seed_hash =>
        {
            "still the template skeleton"
        }
        Ok(bytes) if bytes.iter().all(u8::is_ascii_whitespace) => "empty",
        Ok(_) => "edited",
        Err(_) => "missing",
    };
    let final_state = match std::fs::read_to_string(root.join("final.md")) {
        Ok(text) if is_final_placeholder(&text) => "not written yet".to_string(),
        Ok(text) => format!("{} characters", text.chars().count()),
        Err(_) => "missing".to_string(),
    };
    format!(
        "Curator document {state_label}. slug=`{}` template={} root=`{}` (relative `{}`). Nothing was reset.\n\n\
         Progress:\n\
         - references in sources.md: {} (web [Sn]: {}, git [Gn]: {}, local [Ln]: {}; gate ≥ {})\n\
         - research_notes.md: {} characters (gate ≥ {})\n\
         - draft.md: {draft_state}\n\
         - final.md: {final_state}\n\n\
         Continue from here and call `exit_curator_mode()` once the gates are met. To start a \
         separate document instead, call enter_curator_mode(intent=..., new_document=true).\n\n\
         Exit gates:\n{}",
        session.slug,
        session.template_label(),
        display_path(root),
        relative_display(root, workspace),
        evidence.total(),
        evidence.web,
        evidence.git,
        evidence.local,
        contract::MIN_REFERENCES,
        evidence.notes_chars,
        contract::MIN_NOTES_CHARS,
        contract::gate_summary()
    )
}

fn content_hash(bytes: &[u8]) -> String {
    use sha2::Digest;
    hex::encode(sha2::Sha256::digest(bytes))
}

fn is_template_seed(bytes: &[u8], template_id: &str) -> bool {
    resolved_for(template_id).is_some_and(|template| {
        compose_draft_with_banner(&template.draft_markdown).as_bytes() == bytes
    })
}

const CONTENT_BANNER_MARKER: &str = "> **Curator 内容硬约束";

fn content_banner() -> String {
    format!(
        "{CONTENT_BANNER_MARKER}（对 final.md 全文生效）**  \n\
> 1. 全文以**散文 + 表格 + 图示**为主，每个 `###` 子节正文 ≥2 段实质性描述（不允许只用 bullet 点拼凑）。  \n\
> 2. **禁止**任何 ```go```/```java```/```python```/```rust```/```c```/```cpp```/```csharp```/```js```/```ts```/```jsx```/```tsx```/```swift```/```ruby```/```php```/```scala```/```perl```/```dart```/```lua```/```haskell```/```elixir```/```erlang``` 等实现语言的源码块；如需逻辑示意，**至多 {max_plain} 行 `text` 伪代码 或 Mermaid 图**。  \n\
> 3. **禁止** `目录/文件.ext:行号` 形式的源码引用，引用一律写 `[Sn]`/`[Gn]`/`[Ln]` 编号；**禁止**裸贴 `func Foo(`/`def bar(`/`fn baz(`/`class Quux:` 等函数签名。  \n\
> 4. 中性命名清单内的产品（默认为 One-API / LiteLLM / OpenRouter / Portkey / vLLM / LangChain / llama.cpp / Ollama 等 LLM 网关与推理项目）在正文叙述里**至多出现 {max_named} 次**，其余位置改用「某 Go 语言的 LLM 网关开源项目」这类中性描述；对比表格、参考文献、链接和代码中的出现不计数。  \n\
> 5. **允许**的代码块：```bash```/```sh```/```powershell```/```cmd```（部署/验收命令）、```yaml```/```toml```/```json```/```ini```/```nginx```/```dockerfile```（配置样本）、```mermaid```（图示）、```text```（≤{max_plain} 行伪代码/Schema/EBNF）。  \n\
> 6. 写作重心：**功能描述（输入/输出/边界） · 技术原理（算法/协议/数据结构/关键参数） · 量化关键指标（带测试方法） · 数据与 API Schema · 实现要点（依赖类别/失败模式/重试/限流/可观测埋点） · 部署拓扑与运维**。  \n\
> 7. **禁止**手写任何水平分隔线或装饰性分隔符（`---` / `***` / `___` / `— — —` 等整行破折号）：章节切分、留白与分页全部由排版器依据 `#`/`##`/`###` 标题层级自动完成；正文里出现这类符号只会被当作噪声删除。  \n\
> 8. 交付前删除本提示块和所有 `<…>` 占位说明。\n\n",
        max_plain = contract::MAX_PLAIN_BLOCK_LINES,
        max_named = contract::MAX_NAMED_PRODUCT_MENTIONS,
    )
}

fn compose_draft_with_banner(draft_body: &str) -> String {
    let mut out = content_banner();
    out.push_str(draft_body);
    out
}

fn strip_content_banner(markdown: &str) -> &str {
    let trimmed = markdown.trim_start();
    if !trimmed.starts_with(CONTENT_BANNER_MARKER) {
        return markdown;
    }
    let mut rest = trimmed;
    while rest.starts_with('>') {
        match rest.find('\n') {
            Some(line_end) => rest = &rest[line_end + 1..],
            None => return "",
        }
    }
    rest.trim_start()
}

fn is_decorative_separator_line(trimmed: &str) -> bool {
    if trimmed.is_empty() {
        return false;
    }
    if trimmed.contains('|') {
        return false;
    }
    let mut rule_glyphs = 0usize;
    for ch in trimmed.chars() {
        match ch {
            '-' | '*' | '_' | '\u{2014}' | '\u{2013}' | '\u{2500}' | '\u{2015}' => {
                rule_glyphs += 1;
            }
            ' ' | '\t' => {}
            _ => return false,
        }
    }
    rule_glyphs >= 3
}

fn strip_decorative_separators(markdown: &str) -> String {
    let mut out_lines: Vec<&str> = Vec::new();
    let mut in_code_fence = false;
    for line in markdown.lines() {
        let trimmed = line.trim();
        if trimmed.starts_with("```") {
            in_code_fence = !in_code_fence;
            out_lines.push(line);
            continue;
        }
        if in_code_fence {
            out_lines.push(line);
            continue;
        }
        if is_decorative_separator_line(trimmed) {
            continue;
        }
        if trimmed.is_empty()
            && out_lines
                .last()
                .map(|prev| prev.trim().is_empty())
                .unwrap_or(false)
        {
            continue;
        }
        out_lines.push(line);
    }
    let start = out_lines
        .iter()
        .position(|l| !l.trim().is_empty())
        .unwrap_or(0);
    let end = out_lines
        .iter()
        .rposition(|l| !l.trim().is_empty())
        .map(|idx| idx + 1)
        .unwrap_or(0);
    if start >= end {
        return String::new();
    }
    out_lines[start..end].join("\n")
}

fn append_file(path: &Path, payload: &str) -> anyhow::Result<()> {
    use std::io::Write;
    let mut file = std::fs::OpenOptions::new()
        .create(true)
        .append(true)
        .open(path)?;
    file.write_all(payload.as_bytes())?;
    Ok(())
}

const MAX_SLUG_CHARS: usize = 60;

const RESERVED_DEVICE_NAMES: &[&str] = &[
    "con", "prn", "aux", "nul", "com1", "com2", "com3", "com4", "com5", "com6", "com7", "com8",
    "com9", "lpt1", "lpt2", "lpt3", "lpt4", "lpt5", "lpt6", "lpt7", "lpt8", "lpt9",
];

pub(super) fn slugify(raw: &str) -> String {
    let mut out = String::with_capacity(raw.len());
    let mut prev_dash = true;
    for ch in raw.chars() {
        if ch.is_alphanumeric() {
            out.extend(ch.to_lowercase());
            prev_dash = false;
        } else if !prev_dash {
            out.push('-');
            prev_dash = true;
        }
    }
    let limited: String = out.chars().take(MAX_SLUG_CHARS).collect();
    let limited = limited.trim_matches('-');
    if limited.is_empty() {
        return "curator".to_string();
    }
    if RESERVED_DEVICE_NAMES.contains(&limited) {
        return format!("{limited}-doc");
    }
    limited.to_string()
}

pub fn curators_base_dir(workspace: &Path) -> PathBuf {
    workspace.join(".senwork").join("curators")
}

fn uniquify_slug(base: &Path, slug: String) -> String {
    if !base.join(&slug).exists() {
        return slug;
    }
    for i in 2..200 {
        let candidate = format!("{slug}-{i}");
        if !base.join(&candidate).exists() {
            return candidate;
        }
    }
    let stamp = std::time::SystemTime::now()
        .duration_since(std::time::UNIX_EPOCH)
        .map(|d| d.as_secs() as u32)
        .unwrap_or(0);
    format!("{slug}-{stamp:x}")
}

pub(super) fn display_path(path: &Path) -> String {
    crate::util::strip_verbatim_prefix(path.to_path_buf())
        .to_string_lossy()
        .into_owned()
}

fn relative_display(target: &Path, base: &Path) -> String {
    target
        .strip_prefix(base)
        .map(|p| p.to_string_lossy().replace('\\', "/"))
        .unwrap_or_else(|_| display_path(target))
}

fn comparable_path(path: &Path) -> PathBuf {
    crate::util::strip_verbatim_prefix(
        std::fs::canonicalize(path).unwrap_or_else(|_| path.to_path_buf()),
    )
}

pub(super) fn ensure_inside_curator(
    root_dir: &Path,
    security: &SecurityPolicy,
) -> anyhow::Result<()> {
    if !root_dir.is_dir() {
        anyhow::bail!(
            "the Curator document directory `{}` no longer exists. Call enter_curator_mode(intent=...) to start a new document.",
            display_path(root_dir)
        );
    }
    let abs = comparable_path(root_dir);
    let workspace_abs = comparable_path(&security.workspace_dir());
    if !crate::util::path_is_within(&abs, &workspace_abs) {
        anyhow::bail!(
            "the Curator document `{}` belongs to another workspace (current workspace: `{}`). Call enter_curator_mode(intent=...) to open a document in the current workspace.",
            abs.display(),
            workspace_abs.display()
        );
    }
    if !path_is_under_curators_dir(&abs) {
        anyhow::bail!(
            "Curator documents must live inside `.senwork/curators/<slug>/` (got `{}`). Call enter_curator_mode(intent=...) to open a valid document.",
            abs.display()
        );
    }
    Ok(())
}

pub fn path_is_under_curators_dir(path: &Path) -> bool {
    let comps: Vec<_> = path.components().collect();
    let target_root = std::ffi::OsStr::new(".senwork");
    let target_dir = std::ffi::OsStr::new("curators");
    for window in comps.windows(2) {
        if let [std::path::Component::Normal(a), std::path::Component::Normal(b)] = window {
            if a.eq_ignore_ascii_case(target_root) && b.eq_ignore_ascii_case(target_dir) {
                return true;
            }
        }
    }
    false
}

fn research_seed(intent: &str, ts: &str) -> String {
    format!(
        "# Research Notes\n\n> Intent: {intent}\n> Started: {ts}\n\n## Open Questions\n- <…>\n\n## Working Hypotheses\n- <…>\n\n## Findings\n",
    )
}

fn sources_seed(intent: &str, ts: &str) -> String {
    format!(
        "# Sources\n\n> Intent: {intent}\n> Started: {ts}\n\n_Curator will append sources here. Each entry uses an `[Sn]` / `[Gn]` / `[Ln]` id._\n\n",
    )
}

fn next_source_id(root: &Path) -> anyhow::Result<String> {
    let path = root.join("sources.md");
    let text = std::fs::read_to_string(&path).unwrap_or_default();
    let mut max_id = 0usize;
    for cap in SOURCE_ID_RE.captures_iter(&text) {
        if let Some(num) = cap.get(1).and_then(|m| m.as_str().parse::<usize>().ok()) {
            if num > max_id {
                max_id = num;
            }
        }
    }
    Ok(format!("[S{}]", max_id + 1))
}

fn normalize_source_url(url: &str) -> String {
    let trimmed = url.trim();
    let without_fragment = trimmed.split('#').next().unwrap_or(trimmed);
    without_fragment.trim_end_matches('/').to_string()
}

fn registered_sources(root: &Path) -> std::collections::HashMap<String, String> {
    let text = std::fs::read_to_string(root.join("sources.md")).unwrap_or_default();
    let mut out = std::collections::HashMap::new();
    let mut current: Option<String> = None;
    for line in text.lines() {
        if let Some(rest) = line.strip_prefix("## ") {
            current = SOURCE_ID_RE
                .find(rest)
                .filter(|found| found.start() == 0)
                .map(|found| found.as_str().to_string());
            continue;
        }
        let url = line
            .strip_prefix("- URL: <")
            .and_then(|rest| rest.strip_suffix('>'));
        if let (Some(id), Some(url)) = (current.as_ref(), url) {
            out.entry(normalize_source_url(url))
                .or_insert_with(|| id.clone());
        }
    }
    out
}

fn collect_str_array(value: Option<&serde_json::Value>) -> Option<Vec<String>> {
    let arr = value?.as_array()?;
    let cleaned: Vec<String> = arr
        .iter()
        .filter_map(|v| v.as_str())
        .filter(|s| !s.trim().is_empty())
        .map(|s| s.trim().to_string())
        .collect();
    if cleaned.is_empty() {
        None
    } else {
        Some(cleaned)
    }
}

fn single_line(text: &str) -> String {
    text.split_whitespace().collect::<Vec<_>>().join(" ")
}

fn excerpt(line: &str) -> String {
    let flat = single_line(line);
    if flat.chars().count() <= 80 {
        return flat;
    }
    let head: String = flat.chars().take(80).collect();
    format!("{head}…")
}

fn plain_inline(text: &str) -> String {
    let mut out = String::with_capacity(text.len());
    let mut chars = text.trim().trim_end_matches('#').chars().peekable();
    while let Some(ch) = chars.next() {
        match ch {
            '*' | '`' | '[' => {}
            ']' => {
                if chars.peek() == Some(&'(') {
                    for inner in chars.by_ref() {
                        if inner == ')' {
                            break;
                        }
                    }
                }
            }
            other => out.push(other),
        }
    }
    single_line(&out)
}

fn heading_level(line: &str) -> Option<usize> {
    let trimmed = line.trim_start();
    let hashes = trimmed.chars().take_while(|c| *c == '#').count();
    ((1..=6).contains(&hashes) && trimmed[hashes..].starts_with(' ')).then_some(hashes)
}

fn prose_lines(markdown: &str) -> Vec<(usize, &str)> {
    let mut out = Vec::new();
    let mut in_fence = false;
    for (index, line) in markdown.lines().enumerate() {
        if line.trim_start().starts_with("```") {
            in_fence = !in_fence;
            continue;
        }
        if !in_fence {
            out.push((index + 1, line));
        }
    }
    out
}

fn document_title(markdown: &str) -> Option<String> {
    prose_lines(markdown)
        .into_iter()
        .filter(|(_, line)| heading_level(line) == Some(1))
        .map(|(_, line)| plain_inline(line.trim_start().trim_start_matches('#')))
        .find(|title| !title.is_empty())
}

struct EvidenceCounts {
    web: usize,
    git: usize,
    local: usize,
    notes_chars: usize,
}

impl EvidenceCounts {
    fn total(&self) -> usize {
        self.web + self.git + self.local
    }
}

fn evidence_counts(root: &Path) -> EvidenceCounts {
    let sources_text = std::fs::read_to_string(root.join("sources.md")).unwrap_or_default();
    let notes_text = std::fs::read_to_string(root.join("research_notes.md")).unwrap_or_default();
    let mut web: std::collections::HashSet<&str> = std::collections::HashSet::new();
    let mut git: std::collections::HashSet<&str> = std::collections::HashSet::new();
    let mut local: std::collections::HashSet<&str> = std::collections::HashSet::new();
    for cap in REF_ID_RE.captures_iter(&sources_text) {
        let (Some(full), Some(prefix)) = (cap.get(0), cap.get(1)) else {
            continue;
        };
        match prefix.as_str() {
            "S" => web.insert(full.as_str()),
            "G" => git.insert(full.as_str()),
            _ => local.insert(full.as_str()),
        };
    }
    EvidenceCounts {
        web: web.len(),
        git: git.len(),
        local: local.len(),
        notes_chars: notes_text.chars().count(),
    }
}

fn bullet_list(items: &[String]) -> String {
    items
        .iter()
        .map(|item| format!("  - {item}"))
        .collect::<Vec<_>>()
        .join("\n")
}

fn evidence_gaps(root: &Path) -> Vec<String> {
    let evidence = evidence_counts(root);
    let mut missing: Vec<String> = Vec::new();
    if evidence.total() < contract::MIN_REFERENCES {
        let web_collectors = if contract::deep_collect_available() {
            "`curator_deep_collect` or `curator_collect(kind=\"source\", title=..., url=...)`"
        } else {
            "`curator_collect(kind=\"source\", title=..., url=...)`"
        };
        missing.push(format!(
            "sources.md registers {} reference(s) (≥ {} required): {} web `[Sn]`, {} git `[Gn]`, {} local `[Ln]`. Add references with {web_collectors} for web pages, `curator_git_reference` for repositories and `curator_local_reference` for directories inside the workspace. `curator_collect(kind=\"note\")` does not create a reference id.",
            evidence.total(),
            contract::MIN_REFERENCES,
            evidence.web,
            evidence.git,
            evidence.local
        ));
    }
    if evidence.notes_chars < contract::MIN_NOTES_CHARS {
        missing.push(format!(
            "research_notes.md holds {} characters (≥ {} required). Capture more excerpts with the collectors above, or with `workspace_deep_search` + `curator_collect(kind=\"note\", path=..., excerpt=..., commentary=...)`.",
            evidence.notes_chars,
            contract::MIN_NOTES_CHARS
        ));
    }
    missing
}

fn neutral_naming_regex(terms: &[String]) -> Option<Regex> {
    let is_word = |ch: char| ch.is_ascii_alphanumeric() || ch == '_';
    let alternatives: Vec<String> = terms
        .iter()
        .filter_map(|term| {
            let term = term.trim();
            let pattern = term
                .split(|c: char| c.is_whitespace() || c == '-')
                .filter(|part| !part.is_empty())
                .map(regex::escape)
                .collect::<Vec<_>>()
                .join(r"[-\s]?");
            if pattern.is_empty() {
                return None;
            }
            let lead = if term.chars().next().is_some_and(is_word) {
                r"(?-u:\b)"
            } else {
                ""
            };
            let trail = if term.chars().next_back().is_some_and(is_word) {
                r"(?-u:\b)"
            } else {
                ""
            };
            Some(format!("{lead}{pattern}{trail}"))
        })
        .collect();
    if alternatives.is_empty() {
        return None;
    }
    Regex::new(&format!("(?i)(?:{})", alternatives.join("|"))).ok()
}

fn prose_only(line: &str) -> String {
    let mut out = String::with_capacity(line.len());
    let mut chars = line.chars().peekable();
    let mut in_code = false;
    while let Some(ch) = chars.next() {
        if ch == '`' {
            in_code = !in_code;
            out.push(' ');
            continue;
        }
        if in_code {
            continue;
        }
        if ch == ']' && chars.peek() == Some(&'(') {
            for inner in chars.by_ref() {
                if inner == ')' {
                    break;
                }
            }
            out.push(' ');
            continue;
        }
        out.push(ch);
    }
    out.split_whitespace()
        .filter(|token| !token.contains("://"))
        .collect::<Vec<_>>()
        .join(" ")
}

fn is_reference_heading(line: &str) -> bool {
    let title = line
        .trim_start()
        .trim_start_matches('#')
        .trim()
        .to_ascii_lowercase();
    title.contains("references")
        || title.contains("bibliography")
        || title.contains("works cited")
        || title.contains("参考文献")
        || title.contains("参考资料")
}

fn path_line_citations(line: &str) -> Vec<String> {
    PATH_LINE_RE
        .find_iter(line)
        .filter(|found| {
            let token_start = line[..found.start()]
                .char_indices()
                .rev()
                .find(|(_, ch)| ch.is_whitespace())
                .map_or(0, |(idx, ch)| idx + ch.len_utf8());
            !line[token_start..found.end()].contains("://")
        })
        .map(|found| found.as_str().to_string())
        .collect()
}

const DIAGRAM_OPENERS: &[&str] = &[
    "graph",
    "flowchart",
    "sequencediagram",
    "classdiagram",
    "statediagram",
    "erdiagram",
    "gantt",
    "mindmap",
    "pie",
    "journey",
    "timeline",
];

const FORBIDDEN_CODE_LANGS: &[&str] = &[
    "go", "golang", "java", "kotlin", "kt", "python", "py", "rust", "rs", "c", "cpp", "c++",
    "cxx", "csharp", "cs", "c#", "javascript", "js", "jsx", "typescript", "ts", "tsx", "swift",
    "ruby", "rb", "php", "scala", "perl", "objective-c", "objc", "dart", "lua", "haskell", "hs",
    "elixir", "ex", "exs", "erlang", "erl",
];

struct OpenFence {
    tag: String,
    start_line: usize,
    body_lines: usize,
    diagram: bool,
}

fn examples(items: &[String]) -> String {
    let shown: Vec<&str> = items.iter().take(3).map(String::as_str).collect();
    let more = items.len().saturating_sub(shown.len());
    if more > 0 {
        format!("{} (+{more} more)", shown.join("; "))
    } else {
        shown.join("; ")
    }
}

fn content_rule_violations(final_md: &str, naming_terms: &[String]) -> Vec<String> {
    let naming = neutral_naming_regex(naming_terms);
    let mut forbidden_blocks: Vec<String> = Vec::new();
    let mut forbidden_lines = 0usize;
    let mut oversized_blocks: Vec<String> = Vec::new();
    let mut citations: Vec<String> = Vec::new();
    let mut signatures: Vec<String> = Vec::new();
    let mut named_mentions = 0usize;
    let mut named_lines: Vec<String> = Vec::new();
    let mut fence: Option<OpenFence> = None;
    let mut reference_level: Option<usize> = None;

    for (index, line) in final_md.lines().enumerate() {
        let line_no = index + 1;
        let trimmed = line.trim_start();
        if let Some(rest) = trimmed.strip_prefix("```") {
            match fence.take() {
                None => {
                    fence = Some(OpenFence {
                        tag: rest
                            .split_whitespace()
                            .next()
                            .unwrap_or("")
                            .to_ascii_lowercase(),
                        start_line: line_no,
                        body_lines: 0,
                        diagram: false,
                    });
                }
                Some(block) => {
                    if FORBIDDEN_CODE_LANGS.contains(&block.tag.as_str()) {
                        forbidden_lines += block.body_lines;
                        forbidden_blocks.push(format!(
                            "line {}: ```{} ({} lines)",
                            block.start_line, block.tag, block.body_lines
                        ));
                    } else if matches!(block.tag.as_str(), "" | "text" | "plaintext" | "pseudocode")
                        && !block.diagram
                        && block.body_lines > contract::MAX_PLAIN_BLOCK_LINES
                    {
                        oversized_blocks.push(format!(
                            "line {}: {} lines",
                            block.start_line, block.body_lines
                        ));
                    }
                }
            }
            continue;
        }
        if let Some(block) = fence.as_mut() {
            if block.body_lines == 0 {
                let opener = trimmed
                    .split_whitespace()
                    .next()
                    .unwrap_or("")
                    .trim_end_matches([':', ';'])
                    .to_ascii_lowercase();
                block.diagram = DIAGRAM_OPENERS
                    .iter()
                    .any(|known| opener == *known || opener.starts_with(&format!("{known}-")));
            }
            block.body_lines += 1;
            continue;
        }
        if let Some(level) = heading_level(line) {
            if is_reference_heading(line) {
                reference_level = Some(level);
            } else if reference_level.is_some_and(|open| level <= open) {
                reference_level = None;
            }
        }
        if FUNC_SIGNATURE_RE.is_match(line) {
            signatures.push(format!("line {line_no}: {}", excerpt(line)));
        }
        for found in path_line_citations(line) {
            citations.push(format!("line {line_no}: {found}"));
        }
        if reference_level.is_none() && !trimmed.starts_with('|') {
            if let Some(regex) = naming.as_ref() {
                let prose = prose_only(line);
                let hits = regex.find_iter(&prose).count();
                if hits > 0 {
                    named_mentions += hits;
                    named_lines.push(format!("line {line_no}: {}", excerpt(&prose)));
                }
            }
        }
    }

    let mut violations: Vec<String> = Vec::new();
    if !forbidden_blocks.is_empty() {
        violations.push(format!(
            "{} source code block(s) tagged with an implementation language, {forbidden_lines} lines in total ({}). Replace each one with prose that explains the principle, a Mermaid diagram, or pseudocode of at most {} lines in a ```text``` block.",
            forbidden_blocks.len(),
            examples(&forbidden_blocks),
            contract::MAX_PLAIN_BLOCK_LINES
        ));
    }
    if !oversized_blocks.is_empty() {
        violations.push(format!(
            "{} plain / ```text``` block(s) longer than {} lines ({}). Shorten the pseudocode or schema sketch, or express it as a Mermaid diagram or a table.",
            oversized_blocks.len(),
            contract::MAX_PLAIN_BLOCK_LINES,
            examples(&oversized_blocks)
        ));
    }
    if !citations.is_empty() {
        violations.push(format!(
            "{} file-and-line citation(s) ({}). Describe the behavior in prose and cite the `[Sn]` / `[Gn]` / `[Ln]` id instead of a source location.",
            citations.len(),
            examples(&citations)
        ));
    }
    if signatures.len() > 1 {
        violations.push(format!(
            "{} function / class signature line(s) outside fenced blocks ({}). Describe the behavior in prose instead of pasting signatures.",
            signatures.len(),
            examples(&signatures)
        ));
    }
    if named_mentions > contract::MAX_NAMED_PRODUCT_MENTIONS {
        violations.push(format!(
            "{named_mentions} mention(s) of products on the neutral-naming list in running prose (at most {} allowed; {}). Use a generic description there (for example \"a Go-based LLM gateway open-source project\"); mentions inside comparison tables, the References section, links and code are not counted.",
            contract::MAX_NAMED_PRODUCT_MENTIONS,
            examples(&named_lines)
        ));
    }
    violations
}

fn structure_gaps(final_md: &str, blueprint_md: &str) -> Vec<String> {
    let final_chars = final_md.chars().count();
    let blueprint_chars = blueprint_md.chars().count();
    let final_lines = prose_lines(final_md);
    let blueprint_lines = prose_lines(blueprint_md);
    let mut missing: Vec<String> = Vec::new();
    if final_chars < contract::MIN_FINAL_CHARS {
        missing.push(format!(
            "final.md is too short ({final_chars} chars; ≥ {} required). Flesh out each section with substantive prose.",
            contract::MIN_FINAL_CHARS
        ));
    }
    let final_top_sections = final_lines
        .iter()
        .filter(|(_, line)| heading_level(line) == Some(2))
        .count();
    if final_top_sections < contract::MIN_FINAL_SECTIONS {
        missing.push(format!(
            "final.md has {final_top_sections} top-level `## ` section(s) (≥ {} required), for example Background / Approach / Design / Evaluation / References.",
            contract::MIN_FINAL_SECTIONS
        ));
    }
    let has_reference_section = final_lines
        .iter()
        .any(|(_, line)| heading_level(line).is_some() && is_reference_heading(line));
    if !has_reference_section {
        missing.push(
            "final.md has no References section. Close the document with a References / 参考文献 / Bibliography / Works Cited heading that lists the `[Sn]` / `[Gn]` / `[Ln]` sources from sources.md."
                .to_string(),
        );
    }
    let unfilled: Vec<String> = final_lines
        .iter()
        .filter(|(_, line)| UNFILLED_PLACEHOLDER_RE.is_match(line))
        .map(|(line_no, _)| format!("line {line_no}"))
        .collect();
    if !unfilled.is_empty() {
        missing.push(format!(
            "final.md still contains {} unfilled template placeholder(s) `<…>` ({}). Replace them with real content or delete the rows.",
            unfilled.len(),
            examples(&unfilled)
        ));
    }
    if blueprint_chars < contract::MIN_BLUEPRINT_CHARS {
        missing.push(format!(
            "impl_blueprint.md is too short ({blueprint_chars} chars; ≥ {} required). It is the contract Agent mode follows: include modules, build / run commands and acceptance criteria.",
            contract::MIN_BLUEPRINT_CHARS
        ));
    }
    let blueprint_sections = blueprint_lines
        .iter()
        .filter(|(_, line)| heading_level(line) == Some(2))
        .count();
    if blueprint_sections < contract::MIN_BLUEPRINT_SECTIONS {
        missing.push(format!(
            "impl_blueprint.md has {blueprint_sections} `## ` section(s) (≥ {} required), for example Scope / Decomposition / Verification.",
            contract::MIN_BLUEPRINT_SECTIONS
        ));
    }
    let has_command_block = blueprint_md.lines().any(|line| {
        line.trim_start().strip_prefix("```").is_some_and(|rest| {
            let tag = rest
                .split_whitespace()
                .next()
                .unwrap_or("")
                .to_ascii_lowercase();
            contract::COMMAND_FENCE_LANGS.contains(&tag.as_str())
        })
    });
    if !has_command_block {
        missing.push(
            "impl_blueprint.md has no fenced command block. Write the build / verification commands in a ```bash```, ```sh```, ```powershell``` or ```cmd``` block."
                .to_string(),
        );
    }
    missing
}
