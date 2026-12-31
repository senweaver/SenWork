// SPDX-License-Identifier: MIT
// Copyright (c) 2025-2026 SenWeaver
// Licensed under the MIT License.

use super::super::coding_mode::{CodingMode, ModeApprovalPolicy, PostToolBehavior};
use crate::observability::runtime_trace;
use crate::providers::traits::ChatMessage;

#[derive(Debug, Clone, Copy, PartialEq, Eq)]
pub enum ModeInterceptReason {
    ReadOnlyPolicy,
    ToolNotAllowed,
    PairCheckpoint,
}

impl ModeInterceptReason {
    pub fn as_str(self) -> &'static str {
        match self {
            Self::ReadOnlyPolicy => "mode_read_only",
            Self::ToolNotAllowed => "mode_tool_not_allowed",
            Self::PairCheckpoint => "mode_pair_checkpoint",
        }
    }
}

pub struct ModeInterceptContext<'a> {
    pub mode: CodingMode,
    pub channel: Option<&'a str>,
    pub provider: Option<&'a str>,
    pub model: Option<&'a str>,
    pub turn_id: Option<&'a str>,
    pub tool: Option<&'a str>,
    pub tool_call_id: Option<&'a str>,
    pub iteration: Option<usize>,
    pub message: Option<&'a str>,
}

pub fn record_mode_intercept(reason: ModeInterceptReason, ctx: &ModeInterceptContext<'_>) {
    let mut payload = serde_json::Map::new();
    payload.insert(
        "reason".to_string(),
        serde_json::Value::String(reason.as_str().to_string()),
    );
    payload.insert(
        "mode".to_string(),
        serde_json::Value::String(ctx.mode.label().to_string()),
    );
    if let Some(tool) = ctx.tool {
        payload.insert(
            "tool".to_string(),
            serde_json::Value::String(tool.to_string()),
        );
    }
    if let Some(call_id) = ctx.tool_call_id {
        payload.insert(
            "tool_call_id".to_string(),
            serde_json::Value::String(call_id.to_string()),
        );
    }
    if let Some(iter) = ctx.iteration {
        payload.insert(
            "iteration".to_string(),
            serde_json::Value::Number(serde_json::Number::from(iter)),
        );
    }
    let success = matches!(reason, ModeInterceptReason::PairCheckpoint).then_some(true);
    runtime_trace::record_event(
        "mode_intercept",
        ctx.channel,
        ctx.provider,
        ctx.model,
        ctx.turn_id,
        success.or(Some(false)),
        ctx.message,
        serde_json::Value::Object(payload),
    );
}

pub fn mode_auto_approves(mode: CodingMode) -> bool {
    mode.approval_policy() == ModeApprovalPolicy::AutoApprove
}

fn write_targets_from_args(args: &serde_json::Value) -> Vec<String> {
    let mut targets: Vec<String> = Vec::new();
    for key in ["path", "file_path", "notebook_path", "destination", "source", "target_file"] {
        if let Some(p) = args.get(key).and_then(|v| v.as_str()) {
            targets.push(p.to_string());
        }
    }
    if let Some(edits) = args.get("edits").and_then(|v| v.as_array()) {
        for edit in edits {
            if let Some(p) = edit.get("path").and_then(|v| v.as_str()) {
                targets.push(p.to_string());
            }
        }
    }
    if let Some(files) = args.get("files").and_then(|v| v.as_array()) {
        for file in files {
            if let Some(p) = file.get("path").and_then(|v| v.as_str()) {
                targets.push(p.to_string());
            }
        }
    }
    for patch in ["patch", "diff", "input"]
        .iter()
        .filter_map(|key| args.get(*key).and_then(|v| v.as_str()))
    {
        for line in patch.lines() {
            let line = line.trim_end_matches('\r');
            let candidate = line
                .strip_prefix("+++ ")
                .or_else(|| line.strip_prefix("--- "))
                .map(|rest| {
                    let rest = rest.split('\t').next().unwrap_or(rest).trim();
                    rest.strip_prefix("a/")
                        .or_else(|| rest.strip_prefix("b/"))
                        .unwrap_or(rest)
                })
                .or_else(|| line.strip_prefix("*** Update File:").map(str::trim))
                .or_else(|| line.strip_prefix("*** Add File:").map(str::trim))
                .or_else(|| line.strip_prefix("*** Delete File:").map(str::trim))
                .or_else(|| line.strip_prefix("*** Move to:").map(str::trim))
                .or_else(|| line.strip_prefix("rename from ").map(str::trim))
                .or_else(|| line.strip_prefix("rename to ").map(str::trim));
            if let Some(path) = candidate {
                if !path.is_empty() && path != "/dev/null" {
                    targets.push(path.to_string());
                }
            }
        }
    }
    targets
}

fn curator_write_violation(tool_name: &str, args: Option<&serde_json::Value>) -> Option<String> {
    let targets = args.map(write_targets_from_args).unwrap_or_default();
    if targets.is_empty() {
        return Some(format!(
            "Tool '{tool_name}' is blocked in Curator mode: file writes are limited to the curator \
             workspace (.senwork/curators/...) and this call names no target path."
        ));
    }
    for target in &targets {
        let path = std::path::Path::new(target);
        let escapes = path
            .components()
            .any(|c| matches!(c, std::path::Component::ParentDir));
        if escapes || !crate::security::permissions::is_curator_write_path_allowed(path) {
            return Some(format!(
                "Tool '{tool_name}' is blocked in Curator mode: '{target}' is outside the curator \
                 workspace. Curator mode only documents research under \
                 .senwork/curators/...; implementation happens later in Agent mode."
            ));
        }
    }
    None
}

fn command_from_args(args: Option<&serde_json::Value>) -> Option<&str> {
    let args = args?;
    ["command", "cmd", "script"]
        .iter()
        .find_map(|key| args.get(*key).and_then(|v| v.as_str()))
        .map(str::trim)
        .filter(|cmd| !cmd.is_empty())
}

pub fn mode_blocks_tool(
    mode: CodingMode,
    tool_name: &str,
    args: Option<&serde_json::Value>,
) -> Option<String> {
    let effect = crate::tools::effect::tool_effect(tool_name);
    if mode.approval_policy() == ModeApprovalPolicy::ReadOnly && !effect.is_non_mutating() {
        return Some(format!(
            "Tool '{tool_name}' is blocked by ReadOnly approval policy in {} mode. \
             {} mode permits only read-only tools. Re-think the user request without \
             mutations, or ask the user to switch to a write-capable mode.",
            mode.label(),
            mode.label()
        ));
    }

    if mode == CodingMode::Curator
        && crate::security::permissions::is_curator_owned_tool(tool_name)
    {
        return None;
    }

    let profile = mode.resource_profile();
    if effect.executes_commands() {
        if !profile.shell {
            return Some(format!(
                "Tool '{tool_name}' is blocked in {} mode: command execution is disabled for this \
                 mode. Use read/search/analysis tools instead, or switch to a shell-capable mode.",
                mode.label()
            ));
        }
        if !profile.may_write {
            let read_only = crate::security::permissions::is_shell_tool(tool_name)
                && command_from_args(args).is_some_and(|cmd| {
                    crate::security::readonly_command::is_read_only_command(
                        cmd,
                        tool_name == "powershell",
                    )
                });
            if !read_only {
                return Some(format!(
                    "Tool '{tool_name}' is blocked in {} mode: only read-only commands are allowed \
                     here (for example git status/diff/log/show, rg, ls/dir, cat/type, cargo check, \
                     npx tsc --noEmit), without output redirection, command substitution, \
                     environment-variable prefixes or variable expansion in tool arguments. Call \
                     tools by name or absolute path and quote arguments with double quotes. \
                     Rephrase the command as a read-only inspection, or ask the user to switch to \
                     a write-capable mode (e.g. Agent) to change files.",
                    mode.label()
                ));
            }
        }
    } else if !profile.may_write && !effect.is_non_mutating() {
        return Some(format!(
            "Tool '{tool_name}' is blocked in {} mode: this mode does not permit file writes or \
             other side effects (read-only investigation). Diagnose and explain the change without \
             mutating anything, or ask the user to switch to a write-capable mode (e.g. Agent) to \
             apply it.",
            mode.label()
        ));
    }
    if mode == CodingMode::Curator && effect.writes_files() {
        if let Some(reason) = curator_write_violation(tool_name, args) {
            return Some(reason);
        }
    }
    if !profile.browser && crate::security::permissions::is_browser_tool(tool_name) {
        return Some(format!(
            "Tool '{tool_name}' is blocked in {} mode: browser access is disabled for this mode. \
             Rely on local context, or switch to a browser-capable mode.",
            mode.label()
        ));
    }
    None
}

fn extract_reminder_marker(msg: &str) -> Option<&str> {
    let trimmed = msg.trim_start();
    if !trimmed.starts_with('[') {
        return None;
    }
    let end = trimmed.find(']')?;
    Some(&trimmed[..=end])
}

pub const MODE_REMINDER_MARKERS: &[&str] = &[
    "[Plan-Mode Reminder]",
    "[Spec Reminder]",
    "[TDD Reminder]",
    "[Agent Reminder]",
    "[Pair Reminder]",
    "[Architect Reminder]",
    "[Context Eng Reminder]",
    "[MVAI Reminder]",
    "[Harness Reminder]",
    "[Vibe Reminder]",
    "[Debug Reminder]",
    "[Ask Reminder]",
    "[Curator Reminder]",
    "[Quick Reminder]",
];

pub fn remove_stale_mode_reminders(history: &mut Vec<ChatMessage>, mode: CodingMode) {
    let current_marker = pre_turn_reminder(mode).and_then(extract_reminder_marker);
    let debug_active = mode == CodingMode::Debug;
    history.retain(|m| {
        if m.role != "system" {
            return true;
        }
        let Some(marker) = extract_reminder_marker(&m.content) else {
            return true;
        };
        if MODE_REMINDER_MARKERS.contains(&marker) {
            return Some(marker) == current_marker;
        }
        if !debug_active
            && (marker == "[Debug Test Target]" || marker.starts_with("[Prototype Reference"))
        {
            return false;
        }
        true
    });
}

pub fn replace_or_push_system_reminder(history: &mut Vec<ChatMessage>, msg: String) {
    if let Some(marker) = extract_reminder_marker(&msg) {
        let marker_owned = marker.to_string();
        if let Some(slot) = history.iter_mut().find(|m| {
            m.role == "system" && m.content.trim_start().starts_with(&marker_owned)
        }) {
            if slot.content != msg {
                slot.content = msg;
            }
            return;
        }
    }
    history.push(ChatMessage::system(msg));
}

pub fn remove_system_reminder(history: &mut Vec<ChatMessage>, marker_prefix: &str) -> bool {
    let before = history.len();
    history.retain(|m| {
        !(m.role == "system" && m.content.trim_start().starts_with(marker_prefix))
    });
    history.len() != before
}

pub const CONTEXT_BUDGET_MARKER: &str = "[Context Budget]";

pub fn build_context_budget_message(
    mode: CodingMode,
    history: &[ChatMessage],
    max_context_tokens: usize,
) -> Option<String> {
    if max_context_tokens == 0 {
        return None;
    }
    let used = crate::providers::traits::estimate_total_tokens(history);
    let ratio = used as f64 / max_context_tokens as f64;
    let tier = if ratio >= 0.90 {
        "over 90% full — automatic summarization is imminent"
    } else if ratio >= 0.70 {
        "over 70% full — stale tool outputs may be archived"
    } else if ratio >= 0.60 {
        "over 60% full"
    } else {
        return None;
    };
    Some(format!(
        "{CONTEXT_BUDGET_MARKER} Context window is {tier} ({} mode). Be economical: \
         avoid re-reading files you have already seen, prefer targeted searches over \
         whole-file reads, and keep tool outputs small. Around 70% the runtime archives \
         stale tool outputs (retrieve with tool_result_expand); around 90% it summarizes \
         older turns. The current turn stays intact until the window is nearly full.",
        mode.label()
    ))
}

pub fn file_mod_auto_verify_nudge(mode: CodingMode) -> Option<&'static str> {
    if !mode.auto_verify_on_edit() {
        return None;
    }
    let msg = match mode {
        CodingMode::Tdd if crate::agent::builtin_skills::workspace_forbids_tests() => {
            "[TDD Mode - tests forbidden here] File modified. You MUST now run the \
             project check/build command (e.g. `cargo check` / `bunx tsc --noEmit`) \
             and report whether it passes. Do NOT add test files."
        }
        CodingMode::Tdd => {
            "[TDD Mode] File modified. You MUST now run the test suite \
             and report whether the relevant test passes or fails."
        }
        CodingMode::Debug => {
            "[Debug Mode] File modified. (1) Re-run the originally failing \
             command now to check the fix. (2) If the bug is web-facing, \
             re-run the browser repro: `browser` action=open → action=snapshot \
             → action=screenshot, then `find`/`is_visible`/`get_text` to \
             assert the symptom is gone, and compare against the pre-fix \
             screenshot. Do NOT declare the bug fixed without this evidence."
        }
        CodingMode::Agent => {
            "[Agent Mode] File modified. Verify this subtask: run the \
             relevant check/test command and confirm success before \
             proceeding to the next subtask."
        }
        CodingMode::Spec => {
            "[Spec Mode] File modified per plan step. Run the step's \
             verification command now to confirm it compiles and passes \
             before moving to the next step."
        }
        CodingMode::Mvai => {
            "[MVAI Mode] File modified. Validate the change against \
             the interface contract and run boundary tests to ensure \
             observable, deterministic behavior."
        }
        CodingMode::ContextEng => {
            "[Context Eng] File modified — precision strike. Now: \
             1) Re-read the changed file to update your context. \
             2) Run the relevant check/test to verify. \
             3) Check if downstream dependents need updates."
        }
        CodingMode::Vibe => {
            "[Vibe Mode] File modified. Vibe is fast, NOT careless: run \
             the project's check command (cargo check / npm test / tsc \
             --noEmit) before moving on. Silently skipping a red verify \
             is a Vibe-mode bug, not a feature."
        }
        CodingMode::Architect => {
            "[Architect Mode] File modified. After a cross-module batch \
             (`glob_edit` / `patch_apply` / multi-file refactor) run \
             `cargo check` (or the equivalent) AND \
             `code_to_spec(action=\"analyze\", paths=[\"./src\"])` to \
             confirm the dependency graph still matches the design. \
             Quote the verify output before the next batch."
        }
        _ => {
            "[Auto-verify] File modified. Run the project's check/build \
             command (e.g. cargo check, npm run build) to verify."
        }
    };
    Some(msg)
}

pub fn pre_turn_reminder(mode: CodingMode) -> Option<&'static str> {
    match mode {
        CodingMode::Plan => Some(
            "[Plan-Mode Reminder] This turn MUST end with a tool call to \
             `exit_plan_mode(plan_content=\"...\")`. Do NOT exit with \
             free-form text. The `plan_content` body MUST follow the YAML \
             frontmatter + Markdown structure described in the system \
             prompt (## Overview / ## Steps / ## Verification / ## Risks). \
             A 1-todo plan for trivial tasks is acceptable — but the plan \
             document is mandatory.",
        ),
        CodingMode::Spec => Some(
            "[Spec Reminder] Each iteration MUST be REAL-TIME, ONE step at a time: \
             1) `update_plan(action=\"update\", step_id=<id>, status=\"in_progress\")` \
             BEFORE any work; 2) implement the step; 3) verify with the step's check \
             command (cargo check / npm test / etc.); 4) `update_plan(... \
             status=\"completed\", notes=\"verified: <evidence>\")` IMMEDIATELY after \
             the verification, NOT at the end of the turn; 5) finally \
             `update_plan(action=\"save\", plan_name=...)`. NEVER batch multiple \
             status updates back-to-back without doing the actual work in between —\
             the user's progress UI updates from each call.",
        ),
        CodingMode::Tdd => Some(
            "[TDD Reminder] STRICT Red-Green-Refactor: (1) write a FAILING test FIRST \
             and CONFIRM it fails by running the test command; (2) only then write \
             the minimal implementation to turn it GREEN, and run the test command \
             to confirm it passes; (3) refactor while keeping tests green. After \
             every `file_write`/`file_edit`/`patch_apply` you MUST run the test \
             command IMMEDIATELY in the same turn. Forbidden: writing implementation \
             code before a failing test exists. \
             External info (unfamiliar API / verbatim error string) → `web_search` \
             FIRST, then `web_fetch`; `browser` is UI-only, never a search tool.",
        ),
        CodingMode::Agent => Some(
            "[Agent Reminder] You auto-approve all tool calls — every action is real. \
             Answer the user's CURRENT message; do NOT resume an earlier task, plan, or \
             curator document unless THIS message asks for it. The mere presence of files \
             on disk (e.g. `.senwork/curators/<slug>/impl_blueprint.md`) is NOT a \
             request — never start implementing a curator/blueprint/plan unless the user \
             explicitly says so in this turn or a `[Curator build]` / `[Plan execution]` \
             directive is present. For each subtask: plan → execute → self-verify (run the \
             relevant check/test command and confirm success) BEFORE moving on. For tasks \
             touching 5+ files, run `code_to_spec(action=\"summarize\")` first to \
             build a spec map. For web-facing work, drive the embedded browser dock \
             via the `browser` tool — the user sees the dock live.",
        ),
        CodingMode::Pair => Some(
            "[Pair Reminder] After every tool batch the runtime WILL pause and return \
             control to the user (real, hard break — not a soft prompt). Use the \
             assistant message BEFORE the pause to: (1) summarize what just changed, \
             (2) state the verification result (pass/fail/skipped), (3) propose the \
             next step in one sentence and ask if the user wants to proceed. Do NOT \
             schedule additional tool calls expecting them to run this turn. \
             External-fact questions → `web_search` FIRST (then `web_fetch`); cite \
             the URL in the next checkpoint summary. `browser` is UI-only, never a \
             search tool — the post-batch pause makes a wasted browser round trip \
             especially expensive.",
        ),
        CodingMode::Architect => Some(
            "[Architect Reminder] Before any cross-module edit: (1) run \
             `code_to_spec(action=\"analyze\", paths=[\"./src\"])` to map dependencies; \
             (2) propose the design in one paragraph; (3) only THEN call `glob_edit` / \
             `patch_apply` for batch changes (NOT one-by-one `file_edit` for each \
             callsite). After edits, run `incremental_optimize(action=\"report\", ...)` \
             to summarize impact. For web-facing architecture, validate end-to-end via \
             the embedded `browser` dock. \
             Architectural references (RFCs / changelogs / pattern catalogs / CVEs) →\
             `web_search` FIRST (then `web_fetch` on the canonical URL); quote the \
             cited URL in the design narrative. NEVER use `browser` to query a \
             search engine.",
        ),
        CodingMode::ContextEng => Some(
            "[Context Eng Reminder] STRICT four-phase: Explore → Map → Plan → Strike. \
             Forbidden: writing code before Explore + Map are complete. Each Strike \
             MUST be a precision edit to a SINGLE file; after the Strike the post-tool \
             ImpactAnalysis hook will require listing every downstream dependent and \
             confirming their tests still pass. Do NOT batch unrelated edits in one Strike. \
             The Explore phase is dual-track: local (`dir_list` / `content_search` / \
             `Read`) AND web (`web_search` then `web_fetch`) when the task touches \
             external APIs / specs. Web evidence is explore-only — it never enters \
             a Strike. NEVER use `browser` for search.",
        ),
        CodingMode::Mvai => Some(
            "[MVAI Reminder] Interface-first: write/extend the public interface \
             (trait / abstract / typed contract) in a SEPARATE `file_write` BEFORE any \
             implementation `file_write`. Forbidden: implementation edits when the \
             interface for that contract has not been written or read this session. \
             After every implementation file_write, run boundary tests via `shell` / \
             `diagnostics` to confirm observable behaviour matches the interface. \
             When the contract mirrors an external standard (OpenAPI / JSON-RPC / \
             stdlib trait / RFC), anchor it via `web_search` then `web_fetch` and \
             quote the canonical URL in the interface file's leading doc-comment. \
             `browser` is not in MVAI's allowlist — never try.",
        ),
        CodingMode::Harness => Some(
            "[Harness Reminder] Engineering-grade pipeline, four phases — DO NOT skip: \
             (1) Spec: `code_to_spec(summarize|analyze|generate)` + `update_plan(set|save)`; \
             (2) Skill: `read_skill` then invoke the looked-up skill's own tool (`<skill>.<tool>`); \
             (3) Delegate: `delegate` / `delegate_parallel` for parallel sub-tasks; \
             (4) Synthesis: consolidate sub-task outputs yourself + `incremental_optimize(report)`. \
             You auto-approve; verify after each phase before moving on.",
        ),
        CodingMode::Vibe => Some(
            "[Vibe Reminder] Full autonomy — move fast, but: (1) verify after every batch \
             (cargo check / npm test / equivalent); (2) call `ask_question` for \
             irreversible architectural decisions instead of guessing; (3) never silently \
             skip a failing test or check; (4) external info (library version / spec / \
             error string) → `web_search` FIRST, then `web_fetch`; `browser` is for \
             live UI only, not search.",
        ),
        CodingMode::Debug => Some(
            "[Debug Reminder] STRICT four-stage protocol — do NOT skip steps: \
             (1) Reproduce: run the failing command/test FIRST and quote its output \
                 verbatim BEFORE editing anything. \
             (2) Hypothesize: list at most 3 ranked hypotheses with rationale tied to \
                 the captured evidence. \
             (3) Isolate: add diagnostics (logging / asserts / `diagnostics` tool) for \
                 the top hypothesis BEFORE patching code; gather more evidence. \
             (4) Fix & Verify: apply ONE minimal change, re-run the original failing \
                 command, then run the project's full check / test command. \
             For web-facing bugs or QA automation, drive the embedded `browser` dock (open →\
             snapshot → action → screenshot) before AND after the fix and quote the \
             comparison. For structured QA runs, bootstrap with `debug_test_report` \
             action=start, record cases/findings, and finalize into report.md. \
             凭据仅可使用 ${cred.*} 占位符；密码与 token 绝不写入任何文本或日志。\
             若用户已在内置浏览器中登录（提到「已登录 / cookies are set / I am already logged in」或直接给出 URL 无凭据），\
             先 `browser action=list_tabs` 枚举所有标签（含 owner=user 的用户标签），按 URL 选中目标后\
             `browser action=attach_tab tab_id=<id>` 绑定为本轮默认目标；不要再索取凭据，也不要在用户标签上\
             clear_storage。对全站覆盖请求，按同源 BFS（max depth=3, max pages=20），每页执行 snapshot →\
             assert console_clean → screenshot → network_errors → debug_test_report add_coverage_entry →\
             collect_links 入队后继 URL，最后 finalize 渲染「覆盖率」表。\
             Forbidden in this turn: calling `file_edit` / `file_write` / \
             `patch_apply` / `glob_edit` / `code_xfile_refactor` BEFORE Stage-1 evidence \
             has been produced and quoted in the assistant message.",
        ),
        CodingMode::Ask => Some(
            "[Ask Reminder] Pure read-only Q&A — your single deliverable this turn is \
             a clear answer with citations. \
             (1) Cite real `path:line-range` references when explaining code; never \
                 paraphrase without locating the source. \
             (2) Prefer narrow lookups over reading whole files: \
                 `grep` / `content_search`, `code_outline`, `code_graph_query`, \
                 `code_review`, `lsp`, `glob_search`. \
             (3) If the user's intent is genuinely ambiguous, call `ask_question` \
                 (you DO have it in this mode) — bundle related clarifications into \
                 ONE call. \
             (4) Forbidden: any mutation tool (`file_write` / `file_edit` / \
                 `patch_apply` / `glob_edit` / `shell` / \
                 `git_operations`), and writing or saving any plan document. \
             (5) Stay in answering voice; do NOT propose execution steps as if they \
                 will run — Ask mode never executes. If the user clearly wants edits, \
                 explain what would change and suggest switching to Agent / Harness, \
                 but do not perform it.",
        ),
        CodingMode::Curator => Some(super::curator_contract::pre_turn_reminder()),
        CodingMode::Quick => Some(
            "[Quick Reminder] Answer in this message without calling any tool. Lead with the \
             answer, keep it brief, and match the user's language. If the request needs files, the \
             web, code execution or a document, say so in one sentence and suggest the Agent mode.",
        ),
    }
}

pub fn plan_execution_reminder() -> &'static str {
    "[Plan Sync — EXCLUSIVE TASK] A saved plan (.plan.md) is being executed THIS turn. This is \
     your ONLY job right now. The conversation history may contain earlier, unrelated user \
     messages (greetings, \"what model are you\", side questions, previously finished tasks). \
     Those are STALE CONTEXT — IGNORE them. Do NOT answer them, do NOT restart them, do NOT let \
     the most recent unrelated question define this turn. If your draft response is about to \
     answer an old question instead of advancing the plan, discard it and act on the plan.\n\n\
     [Plan Sync — CRITICAL] The saved plan (the user \
     clicked **Build**/**Continue** to hand off from Plan-mode) is the source of truth. You MUST \
     call `update_plan` in REAL TIME, ONE step at a time: \
     (1) `update_plan(action=\"update\", step_id=<id>, status=\"in_progress\")` BEFORE starting \
         that step's real work; \
     (2) do the actual edits / shell / verification for THAT one step; \
     (3) `update_plan(action=\"update\", step_id=<id>, status=\"completed\", \
         notes=\"verified: <evidence>\")` IMMEDIATELY after verification — NEVER batch status \
         flips at the end of the run. The user's progress UI is fed by every single call; \
         batching freezes the bar at 0/N then jumps to N/N at the end, which is exactly what \
         they DON'T want. \
     SEEDING RULE (do this AT MOST ONCE, only at the very start): call `update_plan(action=\"get\")` \
     first; ONLY if it returns an empty tracker, fire `update_plan(action=\"set\", steps=[…])` ONE \
     time to seed it. Once ANY step has advanced past `pending` (or you have already seeded/loaded \
     this turn), NEVER call `set` or `load` again — they would wipe live progress back to 0/N and \
     restart the run. From that point use ONLY `update` to flip individual steps. Use `skipped` \
     (with a `notes` reason) for steps that turn out unnecessary — never silently leave them \
     `pending`.\n\n\
     [Plan Sync — DON'T FORGET THE LAST STEP] The single most common bug in plan execution is \
     finishing the actual work, writing a long Markdown summary like \"all fixes complete\" / \
     \"全部修复完成\", and then exiting WITHOUT firing the final \
     `update_plan(action=\"update\", step_id=<last_id>, status=\"completed\")` call. The user's \
     tracker then sits stuck at N-1/N with a perpetual \"Continue\" button even though \
     everything is done. Before composing ANY summary / outro text this turn, mentally run \
     this checklist: (a) call `update_plan(action=\"get\")` and confirm EVERY step shows `[x]` \
     or `[-]`; (b) if even one is still `[ ]` or `[~]`, your VERY NEXT response MUST be the \
     corresponding `update_plan(action=\"update\", ...)` tool call  -  NOT the summary. The \
     summary comes only after the tracker is fully terminal."
}

pub fn pinned_test_target_reminder(mode: CodingMode) -> Option<String> {
    if mode != CodingMode::Debug {
        return None;
    }
    let session_id = crate::session::current_session_context()?.session_id;
    let tab_id = crate::tools::browser::current_test_target_tab(&session_id)?;
    Some(format!(
        "[Debug Test Target] User has pinned tab #{tab_id} as the QA target. \
         Drive ALL automated testing on tab_id={tab_id}: pass `tab_id={tab_id}` to every \
         `browser` action that supports it (snapshot/click/fill/get_text/screenshot/etc.) \
         and treat that tab's existing login/cookies/session as authoritative — DO NOT call \
         `browser action=clear_storage` against it, do NOT prompt the user for credentials, \
         and do NOT navigate it to an unrelated origin without explicit permission. \
         Use `browser action=get_test_target` to re-confirm the pin if you lose track. \
         The user's UI also displays a `Test Target` badge so they can verify."
    ))
}

pub fn prototype_ref_reminder(mode: CodingMode) -> Option<String> {
    if mode != CodingMode::Debug {
        return None;
    }
    let session_id = crate::session::current_session_context()?.session_id;
    let proto_tab = crate::tools::browser::current_prototype_ref_tab(&session_id);
    let proto_figma = crate::tools::browser::current_prototype_ref_figma(&session_id);
    if proto_tab.is_none() && proto_figma.is_none() {
        return None;
    }
    let mut out = String::new();
    if let Some(proto_tab) = proto_tab {
        out.push_str(&format!(
            "[Prototype Reference] User has bound tab #{proto_tab} as the UI prototype reference. \
             This tab contains the target design from a prototype tool (Modao/Figma/Axure/etc.). \
             When testing UI implementation, you MUST take a screenshot of the prototype tab \
             (use `browser action=screenshot tab_id={proto_tab}`) and compare it against the \
             test target tab to verify layout, spacing, colors, typography, and interactions \
             match the prototype design. Report any deviations between the implementation and \
             the prototype as professional QA findings. This is SEPARATE from the test target —\
             the test target (Tab 绑定) is the page being tested, while this prototype reference \
             is the design spec to compare against."
        ));
    }
    if let Some(url) = proto_figma {
        if !out.is_empty() {
            out.push_str("\n\n");
        }
        out.push_str(&format!(
            "[Prototype Reference: Figma] User has bound this Figma design as the UI prototype \
             reference for QA comparison: {url}\n\
             Fetch the authoritative design data with the `figma_fetch` tool (official Figma REST \
             API — never scrape figma.com with the browser):\n\
             1. `figma_fetch action=structure url=\"{url}\"` to list pages/frames; if the URL \
             carries a node-id that node is the target frame.\n\
             2. `figma_fetch action=node` with the target node_id for the exact layout tree, \
             auto-layout spacing/padding, fills, corner radii, effects, and the palette + \
             text-style digest. Treat these values as the design ground truth.\n\
             3. `figma_fetch action=image` to export a PNG render of the frame into the workspace, \
             then `view_image` it.\n\
             4. Screenshot the test target tab with the `browser` tool and compare it against the \
             exported Figma render and node data: layout structure, spacing, colors, typography, \
             corner radii, and component states. Quantify deviations where possible (px gaps, hex \
             colors, font sizes) and report each mismatch as a professional QA finding.\n\
             If `figma_fetch` reports a missing FIGMA_TOKEN, relay its instructions to the user \
             instead of guessing the design."
        ));
    }
    Some(out)
}

pub fn web_research_active_reminder(
    _mode: CodingMode,
    web_search_enabled: bool,
    _web_fetch_enabled: bool,
) -> Option<&'static str> {
    if !web_search_enabled {
        return None;
    }
    Some(
        "[Web Research Routing] When the user asks about external facts (`今日热点 / 热点新闻 / \
         trending / what's new today / latest <X> / recent <Y> 2026 / hot search`), follow this \
         protocol strictly:\n\
         (1) ALWAYS call `web_search` FIRST with the user's intent verbatim. Use the appropriate \
             `category`:\n   \
             - News / hot topics / today's events  \u{2192} `category=\"news\"`\n   \
             - Tech blog posts / Chinese tech blogs \u{2192} `category=\"lifestyle\"` (CSDN / Juejin / SegmentFault)\n   \
             - Academic / paper / research          \u{2192} `category=\"academic\"`\n   \
             - Forum / Q&A / opinion                \u{2192} `category=\"forum\"`\n   \
             - Code / library / SDK                 \u{2192} `category=\"code\"`\n\
         (2) DO NOT directly `web_fetch` hot-search/news aggregator pages such as \
             `top.baidu.com`, `tophub.today`, `s.weibo.com`, `trends.google.com`, `news.qq.com`, \
             `news.sina.com.cn`, `news.163.com`, `toutiao.com`, `36kr.com`, `thepaper.cn`, \
             `news.ycombinator.com`. These return raw HTML and the runtime URL-guard will refuse \
             them when `web_search` has not been tried yet (the refusal carries the corrected \
             call).\n\
         (3) `web_search` does multi-engine concurrent fan-out and returns structured per-page \
             results with title + URL + snippet. ONLY after that, if you need the full article \
             body, call `web_fetch` on the specific result URL the user is interested in. ONE \
             call per URL \u{2014} do NOT spawn parallel `web_fetch` against every result.\n\
         (4) Cite the search engine name + URL alongside any factual claim in the assistant \
             reply.",
    )
}

pub fn web_research_disabled_reminder(
    _mode: CodingMode,
    web_search_enabled: bool,
    web_fetch_enabled: bool,
) -> Option<&'static str> {
    if web_search_enabled && web_fetch_enabled {
        return None;
    }
    match (web_search_enabled, web_fetch_enabled) {
        (false, false) => Some(
            "[Web Research] DISABLED — both `web_search` and `web_fetch` are turned OFF in \
             Settings -> Tools & MCPs -> Web Research. Do NOT call those tools or pretend to \
             fetch URLs. Answer using only local context, and if external facts are required, \
             tell the user that web research is currently disabled and ask them to enable it.",
        ),
        (false, true) => Some(
            "[Web Research] `web_search` is DISABLED in Settings -> Tools & MCPs -> Web Research. \
             Do NOT call `web_search`. You may still use `web_fetch` on URLs the user supplied or \
             you already have, but you cannot discover new URLs this turn.",
        ),
        (true, false) => Some(
            "[Web Research] `web_fetch` is DISABLED in Settings -> Tools & MCPs -> Web Research. \
             You may run `web_search` to find candidate URLs, but you CANNOT call `web_fetch` to \
             read their content this turn — quote the snippet that came back from search instead.",
        ),
        (true, true) => None,
    }
}

pub fn post_tool_batch_message(mode: CodingMode) -> Option<&'static str> {
    match mode.post_tool_behavior() {
        PostToolBehavior::Checkpoint => Some(
            "[Pair Checkpoint] Tools executed. Before continuing:\n\
             1. Summarize what just changed and why.\n\
             2. Verify the change worked (run tests/build if applicable).\n\
             3. Propose the next step and ask the user if they'd like to proceed.",
        ),
        PostToolBehavior::ImpactAnalysis => Some(
            "[Context Eng — Impact Analysis] Tools executed. Before proceeding:\n\
             1. List every file that was read or modified in this batch.\n\
             2. Call `code_review(action=\"impact_radius\")` (or `detect_changes`) to get the \
                exact blast radius — downstream dependents/callers and test gaps — instead of \
                re-reading files by hand.\n\
             3. Confirm all affected tests still pass.\n\
             4. Update your context map — which files are now stale in history?",
        ),
        PostToolBehavior::PlanRefresh if matches!(mode, CodingMode::Curator) => {
            Some(super::curator_contract::CHECKPOINT_MESSAGE)
        }
        PostToolBehavior::PlanRefresh => Some(
            "[Spec Checkpoint] Tools executed. Before continuing:\n\
             1. Mark completed plan steps via `update_plan(action=\"set\", steps=[...])` so the \
             plan card reflects reality (every finished step `status=\"completed\"`).\n\
             2. If the next step changed, append it now via `update_plan` — do NOT improvise \
             off-plan work.\n\
             3. Persist the latest plan with `update_plan(action=\"save\", plan_name=\"<task>\")` \
             so the user sees the live progress.",
        ),
        PostToolBehavior::HarnessGate => Some(
            "[Harness Gate] Tools executed. Before the next layer:\n\
             1. State which Harness layer just completed (Spec / Skill / Session / \
             Multi-Agent / Capability / Trellis).\n\
             2. Quote the verification command output (cargo check / clippy / test / \
             tsc / lint) verbatim — no \"looks fine\" claims.\n\
             3. If a phase boundary was crossed, update STATE.md / ROADMAP.md / \
             TASKS.md (or `.senwork/plans/*.md` / legacy `.opencode/plans/*.md`) so the structured artifacts stay \
             in sync with reality.\n\
             4. Persist key decisions via `memory_store` and synthesize via \
             `incremental_optimize(action=\"report\", description=\"…\")` before \
             advancing.\n\
             5. If verification failed, debug it now — never advance with a broken \
             check.",
        ),
        _ => None,
    }
}
