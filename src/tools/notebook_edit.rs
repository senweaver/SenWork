// SPDX-License-Identifier: MIT
// Copyright (c) 2025-2026 SenWeaver
// Licensed under the MIT License.

use super::changeset::{
    self, CommitRequest, DiffBudget, FileChange, PathDisplay, tool_error, tool_success,
};
use super::traits::{Tool, ToolResult};
use crate::apply_model::{EditOrigin, NotebookCellOp, OpsApplier};
use crate::security::SecurityPolicy;
use async_trait::async_trait;
use serde::Serialize;
use serde_json::{Value, json};
use std::sync::Arc;

pub struct NotebookEditTool {
    security: Arc<SecurityPolicy>,
    ops_applier: Arc<OpsApplier>,
}

impl NotebookEditTool {
    pub fn new(security: Arc<SecurityPolicy>) -> Self {
        let ops_applier = Arc::new(
            OpsApplier::default_for_shared_workspace(security.workspace_root_handle())
                .with_allowed_roots(security.allowed_roots.clone()),
        );
        Self {
            security,
            ops_applier,
        }
    }

    #[must_use]
    pub fn with_ops_applier(mut self, ops_applier: Arc<OpsApplier>) -> Self {
        self.ops_applier = ops_applier;
        self
    }
}

#[derive(Clone, Copy, PartialEq, Eq)]
enum EditMode {
    Replace,
    Insert,
    Delete,
}

impl EditMode {
    fn parse(s: &str) -> Option<Self> {
        match s.trim().to_ascii_lowercase().as_str() {
            "replace" => Some(Self::Replace),
            "insert" => Some(Self::Insert),
            "delete" => Some(Self::Delete),
            _ => None,
        }
    }
}

struct NotebookStyle {
    indent: Option<String>,
    final_newline: bool,
    crlf: bool,
}

impl NotebookStyle {
    fn detect(raw: &str) -> Self {
        let body = raw.trim_start_matches('\u{feff}');
        let mut lines = body.lines();
        lines.next();
        let indent = lines
            .find(|line| !line.trim().is_empty())
            .map(|line| line.chars().take_while(|c| *c == ' ' || *c == '\t').collect());
        Self {
            indent,
            final_newline: raw.ends_with('\n'),
            crlf: raw.contains("\r\n"),
        }
    }

    fn render(&self, value: &Value) -> anyhow::Result<String> {
        let mut out = match &self.indent {
            None => serde_json::to_string(value)?,
            Some(indent) => {
                let mut buf = Vec::new();
                let formatter = serde_json::ser::PrettyFormatter::with_indent(indent.as_bytes());
                let mut ser = serde_json::Serializer::with_formatter(&mut buf, formatter);
                value.serialize(&mut ser)?;
                String::from_utf8(buf)?
            }
        };
        if self.final_newline {
            out.push('\n');
        }
        if self.crlf {
            out = out.replace('\n', "\r\n");
        }
        Ok(out)
    }
}

pub(crate) fn string_to_source_array(s: &str) -> Vec<Value> {
    if s.is_empty() {
        return vec![json!("")];
    }
    s.split_inclusive('\n').map(|piece| json!(piece)).collect()
}

fn source_text(cell: &Value) -> String {
    match cell.get("source") {
        Some(Value::String(text)) => text.clone(),
        Some(Value::Array(parts)) => parts.iter().filter_map(|p| p.as_str()).collect(),
        _ => String::new(),
    }
}

pub(crate) fn notebook_to_string_pretty_one_space(value: &Value) -> anyhow::Result<String> {
    NotebookStyle {
        indent: Some(" ".to_string()),
        final_newline: true,
        crlf: false,
    }
    .render(value)
}

pub(crate) fn apply_cell_type(cell: &mut Value, cell_type: &str) {
    cell["cell_type"] = json!(cell_type);
    match cell_type {
        "code" => {
            if cell.get("metadata").is_none() {
                cell["metadata"] = json!({});
            }
            cell["execution_count"] = Value::Null;
            cell["outputs"] = json!([]);
        }
        "markdown" | "raw" => {
            if let Some(m) = cell.as_object_mut() {
                m.remove("outputs");
                m.remove("execution_count");
            }
            if cell.get("metadata").is_none() {
                cell["metadata"] = json!({});
            }
        }
        _ => {}
    }
}

pub(crate) fn reset_code_execution_state(cell: &mut Value) {
    if cell.get("cell_type").and_then(|v| v.as_str()) == Some("code") {
        cell["execution_count"] = Value::Null;
        cell["outputs"] = json!([]);
    }
}

fn notebook_supports_cell_ids(nb: &Value) -> bool {
    let major = nb.get("nbformat").and_then(|v| v.as_u64()).unwrap_or(0);
    let minor = nb.get("nbformat_minor").and_then(|v| v.as_u64()).unwrap_or(0);
    let has_ids = nb
        .get("cells")
        .and_then(|c| c.as_array())
        .is_some_and(|cells| cells.iter().any(|cell| cell.get("id").is_some()));
    major > 4 || (major == 4 && minor >= 5) || has_ids
}

fn new_cell_id(cells: &[Value]) -> String {
    loop {
        let candidate = uuid::Uuid::new_v4().simple().to_string()[..8].to_string();
        let taken = cells
            .iter()
            .any(|cell| cell.get("id").and_then(|v| v.as_str()) == Some(candidate.as_str()));
        if !taken {
            return candidate;
        }
    }
}

fn insert_position(cell_index: usize, insert_before: bool, len: usize) -> usize {
    if insert_before {
        cell_index.min(len)
    } else if cell_index >= len {
        len
    } else {
        cell_index + 1
    }
}

pub(crate) fn apply_notebook_cell_op(
    nb: &mut Value,
    op: &crate::apply_model::NotebookCellOp,
) -> anyhow::Result<()> {
    let with_ids = notebook_supports_cell_ids(nb);
    let cells = nb
        .get_mut("cells")
        .and_then(|c| c.as_array_mut())
        .ok_or_else(|| anyhow::anyhow!("Invalid notebook: missing top-level \"cells\" array"))?;

    match op {
        crate::apply_model::NotebookCellOp::Replace {
            cell_index,
            new_source,
            cell_type,
        } => {
            if *cell_index >= cells.len() {
                anyhow::bail!(
                    "cell_index {cell_index} out of range (notebook has {} cells)",
                    cells.len()
                );
            }
            let cell = &mut cells[*cell_index];
            cell["source"] = Value::Array(string_to_source_array(new_source));
            if let Some(ct) = cell_type {
                apply_cell_type(cell, ct);
            } else {
                reset_code_execution_state(cell);
            }
        }
        crate::apply_model::NotebookCellOp::Insert {
            cell_index,
            new_source,
            cell_type,
            insert_before,
        } => {
            if *cell_index > cells.len() {
                anyhow::bail!(
                    "cell_index {cell_index} out of range for insert (notebook has {} cells)",
                    cells.len()
                );
            }
            let insert_pos = insert_position(*cell_index, *insert_before, cells.len());
            let mut new_cell = match cell_type.as_str() {
                "code" => json!({
                    "cell_type": "code",
                    "execution_count": null,
                    "metadata": {},
                    "outputs": [],
                    "source": string_to_source_array(new_source),
                }),
                "markdown" | "raw" => json!({
                    "cell_type": cell_type,
                    "metadata": {},
                    "source": string_to_source_array(new_source),
                }),
                other => anyhow::bail!(
                    "Invalid cell_type: {other} (expected code, markdown, or raw)"
                ),
            };
            if with_ids {
                new_cell["id"] = json!(new_cell_id(cells));
            }
            cells.insert(insert_pos, new_cell);
        }
        crate::apply_model::NotebookCellOp::Delete { cell_index } => {
            if *cell_index >= cells.len() {
                anyhow::bail!(
                    "cell_index {cell_index} out of range (notebook has {} cells)",
                    cells.len()
                );
            }
            cells.remove(*cell_index);
        }
    }

    Ok(())
}

fn validate_notebook(nb: &Value) -> Result<(), String> {
    let Some(root) = nb.as_object() else {
        return Err("the file is JSON but not a notebook object".to_string());
    };
    let Some(cells) = root.get("cells").and_then(|c| c.as_array()) else {
        return Err("the notebook has no top-level \"cells\" array".to_string());
    };
    for (idx, cell) in cells.iter().enumerate() {
        let cell_type = cell.get("cell_type").and_then(|v| v.as_str());
        if !matches!(cell_type, Some("code" | "markdown" | "raw")) {
            return Err(format!(
                "cell #{idx} has no valid \"cell_type\" (expected code, markdown or raw)"
            ));
        }
        match cell.get("source") {
            Some(Value::String(_)) => {}
            Some(Value::Array(parts)) if parts.iter().all(|p| p.is_string()) => {}
            _ => return Err(format!("cell #{idx} has no valid \"source\"")),
        }
    }
    Ok(())
}

fn cell_label(cells: &[Value], index: usize) -> String {
    cells
        .get(index)
        .and_then(|cell| cell.get("id"))
        .and_then(|v| v.as_str())
        .map(str::to_string)
        .unwrap_or_else(|| format!("#{index}"))
}

fn find_cell_by_id(cells: &[Value], id: &str) -> Result<usize, String> {
    if let Some(idx) = cells
        .iter()
        .position(|cell| cell.get("id").and_then(|v| v.as_str()) == Some(id))
    {
        return Ok(idx);
    }
    let known: Vec<String> = cells
        .iter()
        .enumerate()
        .filter_map(|(idx, cell)| {
            cell.get("id")
                .and_then(|v| v.as_str())
                .map(|cell_id| format!("{cell_id} (#{idx})"))
        })
        .take(20)
        .collect();
    if known.is_empty() {
        Err(format!(
            "no cell has id '{id}'; this notebook's cells have no ids (nbformat < 4.5), so address \
             cells with cell_index instead"
        ))
    } else {
        Err(format!(
            "no cell has id '{id}'; known ids: {}{}",
            known.join(", "),
            if cells.len() > known.len() { ", ..." } else { "" }
        ))
    }
}

#[async_trait]
impl Tool for NotebookEditTool {
    fn name(&self) -> &str {
        "notebook_edit"
    }

    fn description(&self) -> &str {
        "Edit one cell of a Jupyter notebook (.ipynb): replace its source, insert a new cell, or \
         delete a cell. Address cells by cell_id (the cell's \"id\" field; preferred) or by 0-based \
         cell_index. The notebook must have been read with file_read in this session. The JSON \
         layout (indentation, key order, trailing newline, line endings) is preserved, outputs of \
         an edited code cell are cleared, and the write is atomic and checkpointed. Output: \
         `Edited <path>: replaced cell <id>` (or inserted/deleted) plus a diff of the cell source."
    }

    fn parameters_schema(&self) -> serde_json::Value {
        json!({
            "type": "object",
            "properties": {
                "path": {
                    "type": "string",
                    "description": "Path to the .ipynb file. Relative paths resolve from the workspace; outside paths require the policy allowlist."
                },
                "cell_id": {
                    "type": "string",
                    "description": "Id of the target cell (preferred over cell_index). For insert it is the anchor cell."
                },
                "cell_index": {
                    "type": "integer",
                    "minimum": 0,
                    "description": "0-based index of the target cell when cell_id is not available. For insert with position=after it is the cell after which to insert; use the cell count to append; on an empty notebook use 0."
                },
                "new_source": {
                    "type": "string",
                    "description": "New cell source (required for replace and insert)."
                },
                "cell_type": {
                    "type": "string",
                    "enum": ["code", "markdown", "raw"],
                    "description": "Cell type (required for insert; optional for replace to change the type)."
                },
                "edit_mode": {
                    "type": "string",
                    "enum": ["replace", "insert", "delete"],
                    "default": "replace",
                    "description": "Edit operation (default: replace)."
                },
                "position": {
                    "type": "string",
                    "enum": ["after", "before"],
                    "default": "after",
                    "description": "For insert: place the new cell after (default) or before the anchor cell. With no anchor the cell is appended."
                }
            },
            "required": ["path"]
        })
    }

    fn effect(&self) -> crate::tools::ToolEffect {
        crate::tools::ToolEffect::WritesFiles
    }

    async fn execute(&self, args: serde_json::Value) -> anyhow::Result<ToolResult> {
        let Some(path) = changeset::path_arg(&args, &["notebook_path"]) else {
            return Ok(tool_error("Missing 'path' parameter"));
        };
        let edit_mode_str = args
            .get("edit_mode")
            .and_then(|v| v.as_str())
            .unwrap_or("replace");
        let Some(edit_mode) = EditMode::parse(edit_mode_str) else {
            return Ok(tool_error(format!(
                "Invalid edit_mode: {edit_mode_str} (expected replace, insert, or delete)"
            )));
        };
        let cell_id = args
            .get("cell_id")
            .and_then(|v| v.as_str())
            .map(str::trim)
            .filter(|s| !s.is_empty())
            .map(str::to_string);
        let cell_index = match args.get("cell_index") {
            None | Some(Value::Null) => None,
            Some(value) => match value.as_u64().and_then(|v| usize::try_from(v).ok()) {
                Some(index) => Some(index),
                None => {
                    return Ok(tool_error(
                        "cell_index must be a non-negative integer",
                    ));
                }
            },
        };
        let new_source = args.get("new_source").and_then(|v| v.as_str());
        let cell_type = args.get("cell_type").and_then(|v| v.as_str());
        let insert_before = args
            .get("position")
            .and_then(|v| v.as_str())
            .is_some_and(|p| p.eq_ignore_ascii_case("before"));

        if matches!(edit_mode, EditMode::Replace | EditMode::Insert) && new_source.is_none() {
            return Ok(tool_error(
                "new_source is required for replace and insert modes",
            ));
        }
        if edit_mode == EditMode::Insert && cell_type.is_none() {
            return Ok(tool_error("cell_type is required for insert mode"));
        }
        if let Some(ct) = cell_type
            && !matches!(ct, "code" | "markdown" | "raw")
        {
            return Ok(tool_error(format!(
                "Invalid cell_type: {ct} (expected code, markdown, or raw)"
            )));
        }
        if edit_mode != EditMode::Insert && cell_id.is_none() && cell_index.is_none() {
            return Ok(tool_error(
                "pass cell_id (preferred) or cell_index to choose the cell to edit",
            ));
        }

        if !self.security.can_act() {
            return Ok(tool_error("Action blocked: autonomy is read-only"));
        }
        if self.security.is_rate_limited() {
            return Ok(tool_error(
                "Rate limit exceeded: too many actions in the last hour",
            ));
        }
        let resolved = match changeset::resolve_write_target(&self.security, path) {
            Ok(resolved) => resolved,
            Err(e) => return Ok(tool_error(format!("notebook_edit refused '{path}': {e}"))),
        };
        let is_notebook = resolved
            .extension()
            .and_then(|e| e.to_str())
            .is_some_and(|e| e.eq_ignore_ascii_case("ipynb"));
        if !is_notebook {
            return Ok(tool_error("Only .ipynb notebook files are supported"));
        }
        let display = PathDisplay::new(&self.security);
        let shown = display.show(&resolved);
        if !resolved.is_file() {
            return Ok(tool_error(format!("Notebook not found: {shown}")));
        }
        if !self.security.record_action() {
            return Ok(tool_error("Rate limit exceeded: action budget exhausted"));
        }
        let _guard = match crate::session::acquire_file_write_guard(&resolved).await {
            Ok(guard) => guard,
            Err(e) => return Ok(tool_error(format!("{e}"))),
        };
        if let Err(e) = changeset::ensure_fresh(&resolved) {
            return Ok(tool_error(e));
        }
        if let Err(e) = changeset::ensure_read(&resolved, &shown) {
            return Ok(tool_error(e));
        }

        let read_path = resolved.clone();
        let original =
            match tokio::task::spawn_blocking(move || changeset::read_text_file(&read_path)).await {
                Ok(Ok(original)) => original,
                Ok(Err(e)) => return Ok(tool_error(format!("cannot edit {shown}: {e}"))),
                Err(e) => return Ok(tool_error(format!("notebook read task failed: {e}"))),
            };
        let mut notebook: Value = match serde_json::from_str(original.text.trim_start_matches('\u{feff}')) {
            Ok(value) => value,
            Err(e) => {
                return Ok(tool_error(format!(
                    "{shown} is not valid JSON ({e}); fix the file before editing cells"
                )));
            }
        };
        if let Err(e) = validate_notebook(&notebook) {
            return Ok(tool_error(format!("{shown}: invalid notebook: {e}")));
        }
        let cells: Vec<Value> = notebook
            .get("cells")
            .and_then(|c| c.as_array())
            .cloned()
            .unwrap_or_default();
        let target = match (&cell_id, cell_index) {
            (Some(id), _) => match find_cell_by_id(&cells, id) {
                Ok(idx) => Some(idx),
                Err(e) => return Ok(tool_error(format!("{shown}: {e}"))),
            },
            (None, Some(index)) => Some(index),
            (None, None) => None,
        };

        let new_source_owned = new_source.unwrap_or("").to_string();
        let (op, old_source, summary) = match edit_mode {
            EditMode::Replace | EditMode::Delete => {
                let Some(index) = target.filter(|idx| *idx < cells.len()) else {
                    return Ok(tool_error(format!(
                        "{shown}: cell_index {} is out of range (the notebook has {} cells)",
                        target.unwrap_or(0),
                        cells.len()
                    )));
                };
                let label = cell_label(&cells, index);
                let old_source = source_text(&cells[index]);
                if edit_mode == EditMode::Delete {
                    (
                        NotebookCellOp::Delete { cell_index: index },
                        old_source,
                        format!("deleted cell {label}"),
                    )
                } else {
                    let previous_type = cells[index]
                        .get("cell_type")
                        .and_then(|v| v.as_str())
                        .unwrap_or("");
                    let mut summary = format!("replaced cell {label}");
                    if let Some(ct) = cell_type
                        && ct != previous_type
                    {
                        summary.push_str(&format!(" and changed its type to {ct}"));
                    }
                    (
                        NotebookCellOp::Replace {
                            cell_index: index,
                            new_source: new_source_owned.clone(),
                            cell_type: cell_type.map(str::to_string),
                        },
                        old_source,
                        summary,
                    )
                }
            }
            EditMode::Insert => {
                let (anchor_index, anchor_text) = match target {
                    Some(index) if cell_id.is_some() => (index, format!("cell {}", cell_label(&cells, index))),
                    Some(index) => {
                        if index > cells.len() {
                            return Ok(tool_error(format!(
                                "{shown}: cell_index {index} is out of range for insert (the \
                                 notebook has {} cells)",
                                cells.len()
                            )));
                        }
                        (index, if index < cells.len() { format!("cell {}", cell_label(&cells, index)) } else { "the last cell".to_string() })
                    }
                    None => (cells.len(), "the last cell".to_string()),
                };
                let position = insert_position(anchor_index, insert_before, cells.len());
                let placement = if cells.is_empty() {
                    "into the empty notebook".to_string()
                } else if insert_before {
                    format!("before {anchor_text}")
                } else {
                    format!("after {anchor_text}")
                };
                (
                    NotebookCellOp::Insert {
                        cell_index: anchor_index,
                        new_source: new_source_owned.clone(),
                        cell_type: cell_type.unwrap_or("code").to_string(),
                        insert_before,
                    },
                    String::new(),
                    format!(
                        "inserted {} cell at position {position} {placement}",
                        cell_type.unwrap_or("code")
                    ),
                )
            }
        };

        if let Err(e) = apply_notebook_cell_op(&mut notebook, &op) {
            return Ok(tool_error(format!("{shown}: {e}")));
        }
        let mut summary = summary;
        if let NotebookCellOp::Insert {
            cell_index,
            insert_before,
            ..
        } = &op
        {
            let position = insert_position(*cell_index, *insert_before, cells.len());
            let new_cells = notebook
                .get("cells")
                .and_then(|c| c.as_array())
                .cloned()
                .unwrap_or_default();
            if new_cells.get(position).and_then(|c| c.get("id")).is_some() {
                summary.push_str(&format!(" (id {})", cell_label(&new_cells, position)));
            }
        }
        let rendered = match NotebookStyle::detect(&original.text).render(&notebook) {
            Ok(text) => text,
            Err(e) => return Ok(tool_error(format!("{shown}: could not serialize the notebook: {e}"))),
        };
        if rendered == original.text {
            return Ok(tool_success(format!(
                "No changes: {shown} already has that content"
            )));
        }

        let change = FileChange::modify(resolved.clone(), &original, rendered);
        if let Err(e) = changeset::commit_changes(
            CommitRequest {
                ops: &self.ops_applier,
                history: None,
                origin: EditOrigin::NotebookEditTool,
                tool_name: "notebook_edit",
                description: &summary,
            },
            std::slice::from_ref(&change),
        )
        .await
        {
            return Ok(tool_error(format!("notebook_edit failed for {shown}: {e}")));
        }

        let new_cell_source = match edit_mode {
            EditMode::Delete => String::new(),
            EditMode::Replace | EditMode::Insert => new_source_owned,
        };
        let (added, deleted) = changeset::line_changes(&old_source, &new_cell_source);
        let mut output = format!("Edited {shown}: {summary} (+{added} -{deleted})\n");
        let mut budget = DiffBudget::new(1, 32 * 1024);
        budget.append(&mut output, &format!("{shown}#cell"), &old_source, &new_cell_source);
        let cleared_outputs = match edit_mode {
            EditMode::Replace => {
                let final_type = cell_type.unwrap_or_else(|| {
                    target
                        .and_then(|idx| cells.get(idx))
                        .and_then(|cell| cell.get("cell_type"))
                        .and_then(|v| v.as_str())
                        .unwrap_or("")
                });
                final_type == "code"
            }
            _ => false,
        };
        if cleared_outputs {
            output.push_str("Note: the edited code cell's outputs and execution count were cleared\n");
        }
        Ok(tool_success(output))
    }
}
