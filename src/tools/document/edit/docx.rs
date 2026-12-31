// SPDX-License-Identifier: MIT
// Copyright (c) 2025-2026 SenWeaver
// Licensed under the MIT License.

use anyhow::{bail, Context};
use serde::Deserialize;
use serde_json::Value;

use super::package::{
    apply_replacements, attribute, elements, escape, head, inner_range, paragraph_text,
    replace_in_paragraph, OoxmlPackage, Replacement,
};

const DOCUMENT_PART: &str = "word/document.xml";
const STYLES_PART: &str = "word/styles.xml";
const TABLE_WIDTH_TWIPS: u32 = 9_000;
const MAX_OUTLINE_ITEMS: usize = 400;

#[derive(Debug, Deserialize)]
#[serde(tag = "op", rename_all = "snake_case")]
pub enum DocxOperation {
    Inspect,
    ReplaceText {
        find: String,
        replace: String,
        #[serde(default = "default_true")]
        all: bool,
    },
    AppendParagraphs {
        paragraphs: Vec<ParagraphSpec>,
        #[serde(default)]
        after: Option<String>,
        #[serde(default)]
        before: Option<String>,
    },
    DeleteParagraphs {
        containing: String,
    },
    InsertTable {
        rows: Vec<Vec<Value>>,
        #[serde(default = "default_true")]
        header: bool,
        #[serde(default)]
        after: Option<String>,
        #[serde(default)]
        before: Option<String>,
    },
    SetTableCell {
        table: usize,
        row: usize,
        column: usize,
        text: String,
    },
    AppendTableRows {
        table: usize,
        rows: Vec<Vec<Value>>,
    },
    DeleteTable {
        table: usize,
    },
}

#[derive(Debug, Deserialize)]
pub struct ParagraphSpec {
    pub text: String,
    #[serde(default)]
    pub style: Option<String>,
    #[serde(default)]
    pub bold: bool,
    #[serde(default)]
    pub italic: bool,
    #[serde(default)]
    pub align: Option<String>,
}

fn default_true() -> bool {
    true
}

fn cell_text(value: &Value) -> String {
    match value {
        Value::Null => String::new(),
        Value::String(text) => text.clone(),
        other => other.to_string(),
    }
}

fn body_range(xml: &str) -> anyhow::Result<(usize, usize)> {
    let body = elements(xml, "w:body", 0, xml.len())
        .into_iter()
        .next()
        .ok_or_else(|| anyhow::anyhow!("word/document.xml has no body"))?;
    inner_range(xml, body).ok_or_else(|| anyhow::anyhow!("the document body is empty"))
}

#[derive(Clone, Copy, PartialEq, Eq)]
enum BlockKind {
    Paragraph,
    Table,
    Section,
    Other,
}

fn body_blocks(xml: &str) -> anyhow::Result<Vec<(BlockKind, (usize, usize))>> {
    let (start, end) = body_range(xml)?;
    let mut blocks = Vec::new();
    let mut cursor = start;
    while cursor < end {
        let Some(offset) = xml[cursor..end].find('<') else {
            break;
        };
        let at = cursor + offset;
        let rest = &xml[at..end];
        let (kind, tag) = if rest.starts_with("<w:p>") || rest.starts_with("<w:p ") || rest.starts_with("<w:p/") {
            (BlockKind::Paragraph, "w:p")
        } else if rest.starts_with("<w:tbl>") || rest.starts_with("<w:tbl ") {
            (BlockKind::Table, "w:tbl")
        } else if rest.starts_with("<w:sectPr") {
            (BlockKind::Section, "w:sectPr")
        } else {
            let name_end = rest[1..]
                .find([' ', '>', '/'])
                .map(|i| i + 1)
                .unwrap_or(rest.len());
            let name = rest[1..name_end].to_string();
            match elements(xml, &name, at, end).into_iter().next() {
                Some(element) if element.0 == at => {
                    blocks.push((BlockKind::Other, element));
                    cursor = element.1;
                }
                _ => cursor = at + 1,
            }
            continue;
        };
        match elements(xml, tag, at, end).into_iter().next() {
            Some(element) if element.0 == at => {
                blocks.push((kind, element));
                cursor = element.1;
            }
            _ => cursor = at + 1,
        }
    }
    Ok(blocks)
}

fn style_of(xml: &str, paragraph: (usize, usize)) -> Option<String> {
    let style = elements(xml, "w:pStyle", paragraph.0, paragraph.1).into_iter().next()?;
    attribute(head(xml, style), "w:val")
}

fn resolve_style(styles: Option<&str>, requested: &str) -> Option<String> {
    let requested = requested.trim();
    if requested.is_empty() {
        return None;
    }
    let styles = styles?;
    let defined = elements(styles, "w:style", 0, styles.len());
    for style in &defined {
        if attribute(head(styles, *style), "w:styleId").as_deref() == Some(requested) {
            return Some(requested.to_string());
        }
    }
    let compact = requested.to_ascii_lowercase().replace([' ', '_', '-'], "");
    let wanted = match compact.as_str() {
        "title" => "title".to_string(),
        "subtitle" => "subtitle".to_string(),
        "quote" => "quote".to_string(),
        "listbullet" => "list bullet".to_string(),
        "listnumber" => "list number".to_string(),
        "normal" | "body" => "normal".to_string(),
        other => match other.strip_prefix("heading") {
            Some(level) if level.chars().all(|c| c.is_ascii_digit()) && !level.is_empty() => {
                format!("heading {level}")
            }
            _ => requested.to_ascii_lowercase(),
        },
    };
    for style in defined {
        let Some(name) = elements(styles, "w:name", style.0, style.1).into_iter().next() else {
            continue;
        };
        if attribute(head(styles, name), "w:val")
            .is_some_and(|value| value.eq_ignore_ascii_case(&wanted))
        {
            return attribute(head(styles, style), "w:styleId");
        }
    }
    None
}

fn heading_level(requested: &str) -> Option<u32> {
    let compact = requested.to_ascii_lowercase().replace([' ', '_', '-'], "");
    if compact == "title" {
        return Some(0);
    }
    compact.strip_prefix("heading")?.parse::<u32>().ok()
}

fn runs_xml(text: &str, bold: bool, italic: bool, size_half_points: Option<u32>) -> String {
    let mut rpr = String::new();
    if bold {
        rpr.push_str("<w:b/><w:bCs/>");
    }
    if italic {
        rpr.push_str("<w:i/><w:iCs/>");
    }
    if let Some(size) = size_half_points {
        rpr.push_str(&format!("<w:sz w:val=\"{size}\"/><w:szCs w:val=\"{size}\"/>"));
    }
    let rpr = if rpr.is_empty() {
        String::new()
    } else {
        format!("<w:rPr>{rpr}</w:rPr>")
    };
    let mut out = String::new();
    for (index, line) in text.replace("\r\n", "\n").split('\n').enumerate() {
        out.push_str("<w:r>");
        out.push_str(&rpr);
        if index > 0 {
            out.push_str("<w:br/>");
        }
        out.push_str(&format!("<w:t xml:space=\"preserve\">{}</w:t>", escape(line)));
        out.push_str("</w:r>");
    }
    out
}

fn paragraph_xml(spec: &ParagraphSpec, styles: Option<&str>) -> String {
    let requested = spec.style.as_deref().unwrap_or_default();
    let style_id = resolve_style(styles, requested);
    let mut ppr = String::new();
    if let Some(id) = style_id.as_deref() {
        ppr.push_str(&format!("<w:pStyle w:val=\"{}\"/>", escape(id)));
    }
    if let Some(align) = spec.align.as_deref() {
        let value = match align.to_ascii_lowercase().as_str() {
            "center" => Some("center"),
            "right" => Some("right"),
            "justify" | "both" => Some("both"),
            "left" => Some("left"),
            _ => None,
        };
        if let Some(value) = value {
            ppr.push_str(&format!("<w:jc w:val=\"{value}\"/>"));
        }
    }
    let fallback = if style_id.is_none() {
        heading_level(requested)
    } else {
        None
    };
    let (bold, size) = match fallback {
        Some(0) => (true, Some(44)),
        Some(1) => (true, Some(36)),
        Some(2) => (true, Some(30)),
        Some(3) => (true, Some(26)),
        Some(_) => (true, Some(24)),
        None => (spec.bold, None),
    };
    if fallback.is_some() {
        ppr.push_str("<w:keepNext/><w:spacing w:before=\"240\" w:after=\"120\"/>");
        if let Some(level) = fallback.filter(|level| *level > 0) {
            ppr.push_str(&format!("<w:outlineLvl w:val=\"{}\"/>", level - 1));
        }
    }
    let ppr = if ppr.is_empty() {
        String::new()
    } else {
        format!("<w:pPr>{ppr}</w:pPr>")
    };
    format!("<w:p>{ppr}{}</w:p>", runs_xml(&spec.text, bold, spec.italic, size))
}

fn cell_xml(text: &str, width: u32, header: bool) -> String {
    let shading = if header {
        "<w:shd w:val=\"clear\" w:color=\"auto\" w:fill=\"D9E2F3\"/>"
    } else {
        ""
    };
    format!(
        "<w:tc><w:tcPr><w:tcW w:w=\"{width}\" w:type=\"dxa\"/>{shading}</w:tcPr><w:p>{}</w:p></w:tc>",
        runs_xml(text, header, false, None)
    )
}

fn row_xml(cells: &[Value], columns: usize, width: u32, header: bool) -> String {
    let mut out = String::from("<w:tr>");
    if header {
        out.push_str("<w:trPr><w:tblHeader/></w:trPr>");
    }
    for index in 0..columns {
        let text = cells.get(index).map(cell_text).unwrap_or_default();
        out.push_str(&cell_xml(&text, width, header));
    }
    out.push_str("</w:tr>");
    out
}

fn table_xml(rows: &[Vec<Value>], header: bool) -> anyhow::Result<String> {
    let columns = rows.iter().map(Vec::len).max().unwrap_or(0);
    if rows.is_empty() || columns == 0 {
        bail!("insert_table needs at least one row with one cell");
    }
    let width = TABLE_WIDTH_TWIPS / columns as u32;
    let border = "w:val=\"single\" w:sz=\"4\" w:space=\"0\" w:color=\"808080\"";
    let mut out = format!(
        "<w:tbl><w:tblPr><w:tblW w:w=\"0\" w:type=\"auto\"/><w:tblBorders><w:top {border}/><w:left {border}/><w:bottom {border}/><w:right {border}/><w:insideH {border}/><w:insideV {border}/></w:tblBorders><w:tblLayout w:type=\"autofit\"/><w:tblLook w:val=\"04A0\" w:firstRow=\"1\" w:lastRow=\"0\" w:firstColumn=\"1\" w:lastColumn=\"0\" w:noHBand=\"0\" w:noVBand=\"1\"/></w:tblPr><w:tblGrid>"
    );
    for _ in 0..columns {
        out.push_str(&format!("<w:gridCol w:w=\"{width}\"/>"));
    }
    out.push_str("</w:tblGrid>");
    for (index, row) in rows.iter().enumerate() {
        out.push_str(&row_xml(row, columns, width, header && index == 0));
    }
    out.push_str("</w:tbl>");
    Ok(out)
}

fn insertion_point(
    xml: &str,
    after: Option<&str>,
    before: Option<&str>,
) -> anyhow::Result<(usize, bool)> {
    let blocks = body_blocks(xml)?;
    if let Some(anchor) = after.map(str::trim).filter(|a| !a.is_empty()) {
        let found = blocks
            .iter()
            .find(|(kind, range)| *kind == BlockKind::Paragraph && paragraph_text(xml, *range, "w:t").contains(anchor))
            .ok_or_else(|| anyhow::anyhow!("no paragraph contains the anchor text `{anchor}`"))?;
        return Ok((found.1 .1, false));
    }
    if let Some(anchor) = before.map(str::trim).filter(|a| !a.is_empty()) {
        let found = blocks
            .iter()
            .find(|(kind, range)| *kind == BlockKind::Paragraph && paragraph_text(xml, *range, "w:t").contains(anchor))
            .ok_or_else(|| anyhow::anyhow!("no paragraph contains the anchor text `{anchor}`"))?;
        return Ok((found.1 .0, false));
    }
    let section = blocks
        .iter()
        .rev()
        .find(|(kind, _)| *kind == BlockKind::Section)
        .map(|(_, range)| range.0);
    let (_, body_end) = body_range(xml)?;
    Ok((section.unwrap_or(body_end), true))
}

fn tables(xml: &str) -> anyhow::Result<Vec<(usize, usize)>> {
    Ok(body_blocks(xml)?
        .into_iter()
        .filter(|(kind, _)| *kind == BlockKind::Table)
        .map(|(_, range)| range)
        .collect())
}

fn table_at(xml: &str, index: usize) -> anyhow::Result<(usize, usize)> {
    let all = tables(xml)?;
    if index == 0 || index > all.len() {
        bail!("table {index} does not exist (the document has {} tables)", all.len());
    }
    Ok(all[index - 1])
}

fn direct_children(xml: &str, parent: (usize, usize), tag: &str) -> Vec<(usize, usize)> {
    let Some((start, end)) = inner_range(xml, parent) else {
        return Vec::new();
    };
    elements(xml, tag, start, end)
}

fn outline(xml: &str) -> anyhow::Result<String> {
    let mut lines: Vec<String> = Vec::new();
    let mut paragraph_index = 0usize;
    let mut table_index = 0usize;
    for (kind, range) in body_blocks(xml)? {
        if lines.len() >= MAX_OUTLINE_ITEMS {
            lines.push("… (outline truncated)".to_string());
            break;
        }
        match kind {
            BlockKind::Paragraph => {
                paragraph_index += 1;
                let text = paragraph_text(xml, range, "w:t");
                if text.trim().is_empty() {
                    continue;
                }
                let style = style_of(xml, range).map(|s| format!(" [{s}]")).unwrap_or_default();
                let excerpt: String = text.chars().take(160).collect();
                lines.push(format!("P{paragraph_index}{style}: {excerpt}"));
            }
            BlockKind::Table => {
                table_index += 1;
                let rows = direct_children(xml, range, "w:tr");
                let columns = rows
                    .first()
                    .map(|row| direct_children(xml, *row, "w:tc").len())
                    .unwrap_or(0);
                let first: Vec<String> = rows
                    .first()
                    .map(|row| {
                        direct_children(xml, *row, "w:tc")
                            .into_iter()
                            .map(|cell| paragraph_text(xml, cell, "w:t"))
                            .collect()
                    })
                    .unwrap_or_default();
                lines.push(format!(
                    "Table {table_index}: {} rows x {columns} columns; first row: {}",
                    rows.len(),
                    first.join(" | ")
                ));
            }
            BlockKind::Section | BlockKind::Other => {}
        }
    }
    Ok(lines.join("\n"))
}

fn replace_everywhere(
    package: &mut OoxmlPackage,
    find: &str,
    replace: &str,
    all: bool,
) -> anyhow::Result<usize> {
    if find.is_empty() {
        bail!("replace_text needs a non-empty `find`");
    }
    let mut parts: Vec<String> = vec![DOCUMENT_PART.to_string()];
    parts.extend(
        package
            .names()
            .filter(|name| {
                (name.starts_with("word/header") || name.starts_with("word/footer"))
                    && name.ends_with(".xml")
            })
            .cloned(),
    );
    let mut total = 0usize;
    for part in parts {
        let xml = package.text(&part)?;
        let mut replacements: Vec<Replacement> = Vec::new();
        for paragraph in elements(&xml, "w:p", 0, xml.len()) {
            if !all && total > 0 {
                break;
            }
            let (found, count) = replace_in_paragraph(
                &xml,
                paragraph,
                "w:t",
                find,
                replace,
                all,
                Some("xml:space=\"preserve\""),
            );
            total += count;
            replacements.extend(found);
        }
        if !replacements.is_empty() {
            package.put_text(&part, apply_replacements(&xml, replacements));
        }
        if !all && total > 0 {
            break;
        }
    }
    Ok(total)
}

pub fn apply(package: &mut OoxmlPackage, operations: Vec<DocxOperation>) -> anyhow::Result<(Vec<String>, bool)> {
    if !package.has(DOCUMENT_PART) {
        bail!("this is not a Word document (word/document.xml is missing)");
    }
    let styles = package.has(STYLES_PART).then(|| package.text(STYLES_PART)).transpose()?;
    let mut report: Vec<String> = Vec::new();
    let mut changed = false;
    for (index, operation) in operations.into_iter().enumerate() {
        let step = index + 1;
        match operation {
            DocxOperation::Inspect => {
                let xml = package.text(DOCUMENT_PART)?;
                report.push(format!("{step}. outline:\n{}", outline(&xml)?));
            }
            DocxOperation::ReplaceText { find, replace, all } => {
                let count = replace_everywhere(package, &find, &replace, all)?;
                if count == 0 {
                    report.push(format!("{step}. replace_text: `{find}` was not found"));
                } else {
                    changed = true;
                    report.push(format!("{step}. replace_text: {count} replacement(s)"));
                }
            }
            DocxOperation::AppendParagraphs {
                paragraphs,
                after,
                before,
            } => {
                if paragraphs.is_empty() {
                    bail!("step {step}: append_paragraphs needs at least one paragraph");
                }
                let mut xml = package.text(DOCUMENT_PART)?;
                let (at, _) = insertion_point(&xml, after.as_deref(), before.as_deref())
                    .with_context(|| format!("step {step}"))?;
                let block: String = paragraphs
                    .iter()
                    .map(|spec| paragraph_xml(spec, styles.as_deref()))
                    .collect();
                xml.insert_str(at, &block);
                package.put_text(DOCUMENT_PART, xml);
                changed = true;
                report.push(format!("{step}. append_paragraphs: {} paragraph(s)", paragraphs.len()));
            }
            DocxOperation::DeleteParagraphs { containing } => {
                if containing.trim().is_empty() {
                    bail!("step {step}: delete_paragraphs needs `containing`");
                }
                let xml = package.text(DOCUMENT_PART)?;
                let targets: Vec<Replacement> = body_blocks(&xml)?
                    .into_iter()
                    .filter(|(kind, range)| {
                        *kind == BlockKind::Paragraph
                            && paragraph_text(&xml, *range, "w:t").contains(containing.as_str())
                    })
                    .map(|(_, range)| Replacement {
                        range,
                        with: String::new(),
                    })
                    .collect();
                let count = targets.len();
                if count > 0 {
                    package.put_text(DOCUMENT_PART, apply_replacements(&xml, targets));
                    changed = true;
                }
                report.push(format!("{step}. delete_paragraphs: {count} removed"));
            }
            DocxOperation::InsertTable {
                rows,
                header,
                after,
                before,
            } => {
                let mut xml = package.text(DOCUMENT_PART)?;
                let (at, at_end) = insertion_point(&xml, after.as_deref(), before.as_deref())
                    .with_context(|| format!("step {step}"))?;
                let mut block = table_xml(&rows, header)?;
                if at_end {
                    block.push_str("<w:p/>");
                }
                xml.insert_str(at, &block);
                package.put_text(DOCUMENT_PART, xml);
                changed = true;
                report.push(format!("{step}. insert_table: {} row(s)", rows.len()));
            }
            DocxOperation::SetTableCell {
                table,
                row,
                column,
                text,
            } => {
                let xml = package.text(DOCUMENT_PART)?;
                let target = table_at(&xml, table).with_context(|| format!("step {step}"))?;
                let rows = direct_children(&xml, target, "w:tr");
                let row_range = *rows
                    .get(row.wrapping_sub(1))
                    .ok_or_else(|| anyhow::anyhow!("step {step}: table {table} has no row {row}"))?;
                let cells = direct_children(&xml, row_range, "w:tc");
                let cell = *cells.get(column.wrapping_sub(1)).ok_or_else(|| {
                    anyhow::anyhow!("step {step}: row {row} of table {table} has no column {column}")
                })?;
                let (inner_start, inner_end) = inner_range(&xml, cell)
                    .ok_or_else(|| anyhow::anyhow!("step {step}: the cell is empty"))?;
                let tc_pr = elements(&xml, "w:tcPr", inner_start, inner_end)
                    .into_iter()
                    .next()
                    .map(|range| xml[range.0..range.1].to_string())
                    .unwrap_or_default();
                let first_paragraph = elements(&xml, "w:p", inner_start, inner_end).into_iter().next();
                let p_pr = first_paragraph
                    .and_then(|p| elements(&xml, "w:pPr", p.0, p.1).into_iter().next())
                    .map(|range| xml[range.0..range.1].to_string())
                    .unwrap_or_default();
                let r_pr = first_paragraph
                    .and_then(|p| elements(&xml, "w:rPr", p.0, p.1).into_iter().next())
                    .map(|range| xml[range.0..range.1].to_string())
                    .unwrap_or_default();
                let mut runs = String::new();
                for (line_index, line) in text.replace("\r\n", "\n").split('\n').enumerate() {
                    runs.push_str("<w:r>");
                    runs.push_str(&r_pr);
                    if line_index > 0 {
                        runs.push_str("<w:br/>");
                    }
                    runs.push_str(&format!("<w:t xml:space=\"preserve\">{}</w:t></w:r>", escape(line)));
                }
                let content = format!("{tc_pr}<w:p>{p_pr}{runs}</w:p>");
                let updated = apply_replacements(
                    &xml,
                    vec![Replacement {
                        range: (inner_start, inner_end),
                        with: content,
                    }],
                );
                package.put_text(DOCUMENT_PART, updated);
                changed = true;
                report.push(format!("{step}. set_table_cell: table {table} row {row} column {column}"));
            }
            DocxOperation::AppendTableRows { table, rows } => {
                if rows.is_empty() {
                    bail!("step {step}: append_table_rows needs rows");
                }
                let xml = package.text(DOCUMENT_PART)?;
                let target = table_at(&xml, table).with_context(|| format!("step {step}"))?;
                let existing = direct_children(&xml, target, "w:tr");
                let template = existing.last().copied();
                let columns = template
                    .map(|row| direct_children(&xml, row, "w:tc").len())
                    .unwrap_or(0)
                    .max(rows.iter().map(Vec::len).max().unwrap_or(0));
                let width = TABLE_WIDTH_TWIPS / columns.max(1) as u32;
                let block: String = rows
                    .iter()
                    .map(|row| row_xml(row, columns, width, false))
                    .collect();
                let insert_at = target.1 - "</w:tbl>".len();
                let mut updated = xml.clone();
                updated.insert_str(insert_at, &block);
                package.put_text(DOCUMENT_PART, updated);
                changed = true;
                report.push(format!("{step}. append_table_rows: {} row(s) added to table {table}", rows.len()));
            }
            DocxOperation::DeleteTable { table } => {
                let xml = package.text(DOCUMENT_PART)?;
                let target = table_at(&xml, table).with_context(|| format!("step {step}"))?;
                package.put_text(
                    DOCUMENT_PART,
                    apply_replacements(
                        &xml,
                        vec![Replacement {
                            range: target,
                            with: String::new(),
                        }],
                    ),
                );
                changed = true;
                report.push(format!("{step}. delete_table: table {table} removed"));
            }
        }
    }
    Ok((report, changed))
}
