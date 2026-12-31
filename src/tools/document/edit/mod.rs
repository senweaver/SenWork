// SPDX-License-Identifier: MIT
// Copyright (c) 2025-2026 SenWeaver
// Licensed under the MIT License.

pub mod docx;
pub mod package;
pub mod pptx;
pub mod xlsx;

use std::path::{Path, PathBuf};
use std::sync::Arc;

use async_trait::async_trait;
use serde::de::DeserializeOwned;
use serde_json::{json, Value};

use super::super::traits::{Tool, ToolResult};
use super::common;
use crate::security::SecurityPolicy;
use package::OoxmlPackage;

#[derive(Clone, Copy, PartialEq, Eq)]
enum OfficeFormat {
    Word,
    Excel,
    PowerPoint,
}

impl OfficeFormat {
    fn tool_name(self) -> &'static str {
        match self {
            Self::Word => "docx_edit",
            Self::Excel => "xlsx_edit",
            Self::PowerPoint => "pptx_edit",
        }
    }

    fn extension(self) -> &'static str {
        match self {
            Self::Word => "docx",
            Self::Excel => "xlsx",
            Self::PowerPoint => "pptx",
        }
    }
}

fn failure(message: impl Into<String>) -> ToolResult {
    ToolResult {
        success: false,
        output: String::new(),
        error: Some(message.into()),
    }
}

fn parse_operations<T: DeserializeOwned>(args: &Value) -> Result<Vec<T>, String> {
    let raw = args
        .get("operations")
        .cloned()
        .ok_or_else(|| "Missing required parameter: 'operations'".to_string())?;
    let operations: Vec<T> =
        serde_json::from_value(raw).map_err(|error| format!("Invalid operations: {error}"))?;
    if operations.is_empty() {
        return Err("`operations` must contain at least one operation".to_string());
    }
    Ok(operations)
}

fn has_extension(path: &Path, extension: &str) -> bool {
    path.extension()
        .and_then(|ext| ext.to_str())
        .is_some_and(|ext| ext.eq_ignore_ascii_case(extension))
}

async fn write_document(tool: &str, target: &Path, bytes: Vec<u8>) -> Result<(), String> {
    let _guard = crate::session::acquire_file_write_guard(target)
        .await
        .map_err(|error| format!("cannot lock {}: {error}", target.display()))?;
    let before = tokio::fs::read(target).await.ok();
    if let Some(parent) = target.parent() {
        tokio::fs::create_dir_all(parent)
            .await
            .map_err(|error| format!("cannot create {}: {error}", parent.display()))?;
    }
    tokio::fs::write(target, &bytes)
        .await
        .map_err(|error| format!("cannot write {}: {error}", target.display()))?;
    crate::session::record_write_for_current_session(target);
    crate::agent::file_edit_emitter::emit_file_edit(target, before.as_deref(), Some(&bytes), None).await;
    crate::library::register_tool_output(target, tool, None, None);
    Ok(())
}

pub struct OfficeEditTool {
    security: Arc<SecurityPolicy>,
    format: OfficeFormat,
}

impl OfficeEditTool {
    pub fn docx(security: Arc<SecurityPolicy>) -> Self {
        Self {
            security,
            format: OfficeFormat::Word,
        }
    }

    pub fn xlsx(security: Arc<SecurityPolicy>) -> Self {
        Self {
            security,
            format: OfficeFormat::Excel,
        }
    }

    pub fn pptx(security: Arc<SecurityPolicy>) -> Self {
        Self {
            security,
            format: OfficeFormat::PowerPoint,
        }
    }

    fn read_only(&self, args: &Value) -> bool {
        args.get("operations")
            .and_then(Value::as_array)
            .is_some_and(|ops| {
                ops.iter()
                    .all(|op| op.get("op").and_then(Value::as_str) == Some("inspect"))
            })
    }

    async fn run(&self, args: Value) -> Result<String, String> {
        let path_arg = args
            .get("path")
            .and_then(Value::as_str)
            .map(str::trim)
            .filter(|path| !path.is_empty())
            .ok_or("Missing required parameter: 'path'")?
            .to_string();
        let output_arg = args
            .get("output")
            .and_then(Value::as_str)
            .map(str::trim)
            .filter(|path| !path.is_empty())
            .map(str::to_string);
        let extension = self.format.extension();
        let read_only = self.read_only(&args);
        let full = self.security.resolve_tool_path(&path_arg);
        let exists = full.is_file();
        let source: Option<PathBuf> = if exists {
            Some(common::resolve_read_source(&self.security, &path_arg)?)
        } else {
            None
        };
        if !exists && self.format != OfficeFormat::Excel {
            return Err(format!(
                "`{path_arg}` does not exist. Create a new {} with {} first, then edit it.",
                extension,
                if self.format == OfficeFormat::Word {
                    "document_convert (target_format=docx)"
                } else {
                    "deck_compile or presentation_create"
                }
            ));
        }
        if !exists && read_only {
            return Err(format!("`{path_arg}` does not exist"));
        }
        let target_arg = output_arg.clone().unwrap_or_else(|| path_arg.clone());
        let target_path = self.security.resolve_tool_path(&target_arg);
        if !has_extension(&target_path, extension) {
            return Err(format!("the output file must have the .{extension} extension"));
        }
        let format = self.format;
        let operations_value = args.clone();
        let outcome = tokio::task::spawn_blocking(move || -> Result<(Vec<String>, bool, Option<Vec<u8>>), String> {
            let (mut package, created_sheet) = match source.as_ref() {
                Some(path) => (OoxmlPackage::open(path).map_err(|e| format!("{e:#}"))?, None),
                None => {
                    let operations: Vec<xlsx::XlsxOperation> = parse_operations(&operations_value)?;
                    let sheet = xlsx::initial_sheet_name(&operations);
                    let bytes = xlsx::new_workbook(&sheet).map_err(|e| format!("{e:#}"))?;
                    (OoxmlPackage::from_bytes(&bytes).map_err(|e| format!("{e:#}"))?, Some(sheet))
                }
            };
            let (report, changed) = match format {
                OfficeFormat::Word => docx::apply(&mut package, parse_operations(&operations_value)?),
                OfficeFormat::Excel => xlsx::apply(
                    &mut package,
                    parse_operations(&operations_value)?,
                    created_sheet.as_deref(),
                ),
                OfficeFormat::PowerPoint => pptx::apply(&mut package, parse_operations(&operations_value)?),
            }
            .map_err(|e| format!("{e:#}"))?;
            let created = created_sheet.is_some();
            let bytes = if changed || created {
                Some(package.to_bytes().map_err(|e| format!("{e:#}"))?)
            } else {
                None
            };
            Ok((report, changed || created, bytes))
        })
        .await
        .map_err(|error| format!("{} task failed: {error}", format.tool_name()))??;
        let (report, changed, bytes) = outcome;
        let mut output = report.join("\n");
        if let (true, Some(bytes)) = (changed, bytes) {
            let target = common::resolve_write_target(&self.security, &target_arg)?;
            write_document(format.tool_name(), &target, bytes).await?;
            output.push_str(&format!("\nSaved {}", target.display()));
        } else if !read_only {
            output.push_str("\nNo changes were needed; the file was not modified.");
        }
        Ok(output)
    }
}

#[async_trait]
impl Tool for OfficeEditTool {
    fn name(&self) -> &str {
        self.format.tool_name()
    }

    fn effect(&self) -> crate::tools::ToolEffect {
        crate::tools::ToolEffect::WritesFiles
    }

    fn description(&self) -> &str {
        match self.format {
            OfficeFormat::Word => {
                "Edit an existing Word .docx in place by patching its XML, keeping all formatting, \
                 styles, headers and images. Operations run in order: `inspect` (outline of \
                 paragraphs with styles and tables), `replace_text` (also inside headers/footers, \
                 even when the text spans several runs), `append_paragraphs` (styled paragraphs: \
                 style Heading 1-6, Title, Quote, List Bullet…; insert at the end or `after`/`before` \
                 a paragraph containing an anchor text), `delete_paragraphs` (by contained text), \
                 `insert_table`, `set_table_cell`, `append_table_rows`, `delete_table` (tables are \
                 numbered from 1 in document order). Use `output` to save a copy instead of \
                 overwriting. To create a new document use document_convert."
            }
            OfficeFormat::Excel => {
                "Create or edit an Excel .xlsx workbook by patching its XML, keeping existing \
                 formatting, other sheets and charts. Operations run in order: `inspect` (sheets \
                 with the first rows), `set_cells` (map of A1 references to values; strings starting \
                 with '=' become formulas, null clears a cell), `append_rows` (after the last used \
                 row), `add_sheet` (optionally with rows), `rename_sheet`, `delete_sheet`, \
                 `set_column_widths` (map of column letters to widths). A missing file is created. \
                 Formulas are recalculated when the workbook is opened in Excel/WPS."
            }
            OfficeFormat::PowerPoint => {
                "Edit an existing PowerPoint .pptx by patching its XML, keeping themes, layouts and \
                 media. Operations run in order: `inspect` (slide titles and text), `replace_text` \
                 (all slides or one `slide`), `add_slide` (title + bullets using the deck's \
                 title-and-content layout, optional 1-based `position`), `duplicate_slide`, \
                 `move_slide`, `delete_slide`. Slides are numbered from 1. For a brand-new designed \
                 deck use deck_compile instead."
            }
        }
    }

    fn parameters_schema(&self) -> Value {
        let operation_schema = match self.format {
            OfficeFormat::Word => json!({
                "type": "object",
                "required": ["op"],
                "properties": {
                    "op": { "type": "string", "enum": ["inspect", "replace_text", "append_paragraphs", "delete_paragraphs", "insert_table", "set_table_cell", "append_table_rows", "delete_table"] },
                    "find": { "type": "string" },
                    "replace": { "type": "string" },
                    "all": { "type": "boolean", "description": "replace_text: replace every occurrence (default true)" },
                    "paragraphs": {
                        "type": "array",
                        "items": {
                            "type": "object",
                            "required": ["text"],
                            "properties": {
                                "text": { "type": "string" },
                                "style": { "type": "string", "description": "Heading 1-6, Title, Subtitle, Quote, List Bullet, List Number, Normal or a style id" },
                                "bold": { "type": "boolean" },
                                "italic": { "type": "boolean" },
                                "align": { "type": "string", "enum": ["left", "center", "right", "justify"] }
                            }
                        }
                    },
                    "after": { "type": "string", "description": "insert after the first paragraph containing this text" },
                    "before": { "type": "string", "description": "insert before the first paragraph containing this text" },
                    "containing": { "type": "string" },
                    "rows": { "type": "array", "items": { "type": "array" } },
                    "header": { "type": "boolean" },
                    "table": { "type": "integer", "minimum": 1 },
                    "row": { "type": "integer", "minimum": 1 },
                    "column": { "type": "integer", "minimum": 1 },
                    "text": { "type": "string" }
                }
            }),
            OfficeFormat::Excel => json!({
                "type": "object",
                "required": ["op"],
                "properties": {
                    "op": { "type": "string", "enum": ["inspect", "set_cells", "append_rows", "add_sheet", "rename_sheet", "delete_sheet", "set_column_widths"] },
                    "sheet": { "type": "string", "description": "sheet name (defaults to the first sheet)" },
                    "cells": { "type": "object", "description": "e.g. {\"A1\": \"Region\", \"B2\": 1200, \"C10\": \"=SUM(C2:C9)\"}" },
                    "rows": { "type": "array", "items": { "type": "array" } },
                    "name": { "type": "string", "description": "new sheet name (add_sheet, rename_sheet)" },
                    "widths": { "type": "object", "description": "e.g. {\"A\": 18, \"B\": 12}" }
                }
            }),
            OfficeFormat::PowerPoint => json!({
                "type": "object",
                "required": ["op"],
                "properties": {
                    "op": { "type": "string", "enum": ["inspect", "replace_text", "add_slide", "duplicate_slide", "move_slide", "delete_slide"] },
                    "find": { "type": "string" },
                    "replace": { "type": "string" },
                    "all": { "type": "boolean" },
                    "slide": { "type": "integer", "minimum": 1 },
                    "title": { "type": "string" },
                    "bullets": {
                        "type": "array",
                        "items": {
                            "anyOf": [
                                { "type": "string" },
                                { "type": "object", "required": ["text"], "properties": { "text": { "type": "string" }, "level": { "type": "integer", "minimum": 0, "maximum": 8 } } }
                            ]
                        }
                    },
                    "position": { "type": "integer", "minimum": 1 },
                    "to": { "type": "integer", "minimum": 1 }
                }
            }),
        };
        json!({
            "type": "object",
            "required": ["path", "operations"],
            "properties": {
                "path": { "type": "string", "description": format!("Workspace path of the .{} file", self.format.extension()) },
                "output": { "type": "string", "description": "Optional path to save the edited copy (defaults to overwriting `path`)" },
                "operations": { "type": "array", "minItems": 1, "items": operation_schema }
            }
        })
    }

    async fn execute(&self, args: Value) -> anyhow::Result<ToolResult> {
        Ok(match self.run(args).await {
            Ok(output) => ToolResult {
                success: true,
                output,
                error: None,
            },
            Err(error) => failure(error),
        })
    }
}
