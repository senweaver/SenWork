// SPDX-License-Identifier: MIT
// Copyright (c) 2025-2026 SenWeaver
// Licensed under the MIT License.

use std::collections::BTreeMap;
use std::io::Cursor;

use anyhow::{bail, Context};
use serde::Deserialize;
use serde_json::Value;

use super::package::{
    add_relationship, attribute, elements, escape, head, inner_range, next_relationship_id,
    relationships, remove_relationship, resolve_target, OoxmlPackage,
};

const WORKBOOK_PART: &str = "xl/workbook.xml";
const WORKBOOK_RELS: &str = "xl/_rels/workbook.xml.rels";
const WORKSHEET_REL: &str =
    "http://schemas.openxmlformats.org/officeDocument/2006/relationships/worksheet";
const WORKSHEET_TYPE: &str = "application/vnd.openxmlformats-officedocument.spreadsheetml.worksheet+xml";
const MAX_INSPECT_ROWS: usize = 25;
const MAX_INSPECT_COLS: usize = 20;
const MAX_ROW: u32 = 1_048_576;
const MAX_COL: u32 = 16_384;

#[derive(Debug, Deserialize)]
#[serde(tag = "op", rename_all = "snake_case")]
pub enum XlsxOperation {
    Inspect,
    SetCells {
        sheet: Option<String>,
        cells: BTreeMap<String, Value>,
    },
    AppendRows {
        sheet: Option<String>,
        rows: Vec<Vec<Value>>,
    },
    AddSheet {
        name: String,
        #[serde(default)]
        rows: Vec<Vec<Value>>,
    },
    RenameSheet {
        sheet: String,
        name: String,
    },
    DeleteSheet {
        sheet: String,
    },
    SetColumnWidths {
        sheet: Option<String>,
        widths: BTreeMap<String, f64>,
    },
}

pub fn column_index(letters: &str) -> Option<u32> {
    let mut value: u32 = 0;
    for c in letters.chars() {
        if !c.is_ascii_alphabetic() {
            return None;
        }
        value = value.checked_mul(26)? + (c.to_ascii_uppercase() as u32 - 'A' as u32 + 1);
    }
    (1..=MAX_COL).contains(&value).then_some(value)
}

pub fn column_letters(mut index: u32) -> String {
    let mut out = Vec::new();
    while index > 0 {
        let rem = (index - 1) % 26;
        out.push((b'A' + rem as u8) as char);
        index = (index - 1) / 26;
    }
    out.iter().rev().collect()
}

pub fn parse_reference(reference: &str) -> Option<(u32, u32)> {
    let trimmed = reference.trim().replace('$', "");
    let split = trimmed.find(|c: char| c.is_ascii_digit())?;
    let column = column_index(&trimmed[..split])?;
    let row: u32 = trimmed[split..].parse().ok()?;
    (1..=MAX_ROW).contains(&row).then_some((row, column))
}

struct Row {
    attrs: String,
    cells: BTreeMap<u32, String>,
}

struct SheetModel {
    rows: BTreeMap<u32, Row>,
}

fn strip_attr(head: &str, name: &str) -> String {
    let pattern = format!(" {name}=\"");
    let Some(start) = head.find(&pattern) else {
        return head.to_string();
    };
    let value_start = start + pattern.len();
    let Some(end) = head[value_start..].find('"') else {
        return head.to_string();
    };
    format!("{}{}", &head[..start], &head[value_start + end + 1..])
}

fn row_attrs(row_head: &str) -> String {
    let without_r = strip_attr(row_head, "r");
    let without_spans = strip_attr(&without_r, "spans");
    without_spans
        .trim_start_matches("<row")
        .trim_end_matches('>')
        .trim_end_matches('/')
        .to_string()
}

fn parse_sheet(xml: &str) -> anyhow::Result<SheetModel> {
    let mut rows = BTreeMap::new();
    let Some(sheet_data) = elements(xml, "sheetData", 0, xml.len()).into_iter().next() else {
        bail!("the worksheet has no sheetData");
    };
    let Some((start, end)) = inner_range(xml, sheet_data) else {
        return Ok(SheetModel { rows });
    };
    let mut next_row = 1u32;
    for row in elements(xml, "row", start, end) {
        let row_head = head(xml, row);
        let number = attribute(row_head, "r")
            .and_then(|r| r.parse::<u32>().ok())
            .unwrap_or(next_row);
        next_row = number + 1;
        let mut cells = BTreeMap::new();
        if let Some((cell_start, cell_end)) = inner_range(xml, row) {
            let mut next_column = 1u32;
            for cell in elements(xml, "c", cell_start, cell_end) {
                let column = attribute(head(xml, cell), "r")
                    .and_then(|r| parse_reference(&r))
                    .map(|(_, column)| column)
                    .unwrap_or(next_column);
                next_column = column + 1;
                cells.insert(column, xml[cell.0..cell.1].to_string());
            }
        }
        rows.insert(
            number,
            Row {
                attrs: row_attrs(row_head),
                cells,
            },
        );
    }
    Ok(SheetModel { rows })
}

fn render_sheet(xml: &str, model: &SheetModel) -> anyhow::Result<String> {
    let Some(sheet_data) = elements(xml, "sheetData", 0, xml.len()).into_iter().next() else {
        bail!("the worksheet has no sheetData");
    };
    let mut body = String::from("<sheetData>");
    let mut bounds: Option<(u32, u32, u32, u32)> = None;
    for (number, row) in &model.rows {
        body.push_str(&format!("<row r=\"{number}\"{}>", row.attrs));
        for (column, cell) in &row.cells {
            body.push_str(cell);
            bounds = Some(match bounds {
                None => (*number, *column, *number, *column),
                Some((r1, c1, r2, c2)) => (r1.min(*number), c1.min(*column), r2.max(*number), c2.max(*column)),
            });
        }
        body.push_str("</row>");
    }
    body.push_str("</sheetData>");
    let mut out = String::with_capacity(xml.len() + body.len());
    out.push_str(&xml[..sheet_data.0]);
    out.push_str(&body);
    out.push_str(&xml[sheet_data.1..]);
    let reference = match bounds {
        Some((r1, c1, r2, c2)) if (r1, c1) == (r2, c2) => format!("{}{r1}", column_letters(c1)),
        Some((r1, c1, r2, c2)) => format!("{}{r1}:{}{r2}", column_letters(c1), column_letters(c2)),
        None => "A1".to_string(),
    };
    if let Some(dimension) = elements(&out, "dimension", 0, out.len()).into_iter().next() {
        out.replace_range(dimension.0..dimension.1, &format!("<dimension ref=\"{reference}\"/>"));
    }
    Ok(out)
}

fn existing_style(cell_xml: &str) -> Option<String> {
    let cell_head_end = cell_xml.find('>')?;
    attribute(&cell_xml[..=cell_head_end], "s")
}

fn cell_xml(reference: &str, value: &Value, style: Option<&str>) -> Option<String> {
    let style = style
        .map(|s| format!(" s=\"{}\"", escape(s)))
        .unwrap_or_default();
    match value {
        Value::Null => None,
        Value::Bool(flag) => Some(format!(
            "<c r=\"{reference}\" t=\"b\"{style}><v>{}</v></c>",
            u8::from(*flag)
        )),
        Value::Number(number) => Some(format!("<c r=\"{reference}\"{style}><v>{number}</v></c>")),
        Value::String(text) if text.len() > 1 && text.starts_with('=') => Some(format!(
            "<c r=\"{reference}\"{style}><f>{}</f></c>",
            escape(&text[1..])
        )),
        Value::String(text) => Some(format!(
            "<c r=\"{reference}\" t=\"inlineStr\"{style}><is><t xml:space=\"preserve\">{}</t></is></c>",
            escape(text)
        )),
        other => Some(format!(
            "<c r=\"{reference}\" t=\"inlineStr\"{style}><is><t xml:space=\"preserve\">{}</t></is></c>",
            escape(&other.to_string())
        )),
    }
}

fn set_cell(model: &mut SheetModel, row: u32, column: u32, value: &Value) {
    let reference = format!("{}{row}", column_letters(column));
    let entry = model.rows.entry(row).or_insert_with(|| Row {
        attrs: String::new(),
        cells: BTreeMap::new(),
    });
    let style = entry.cells.get(&column).and_then(|xml| existing_style(xml));
    match cell_xml(&reference, value, style.as_deref()) {
        Some(xml) => {
            entry.cells.insert(column, xml);
        }
        None => {
            entry.cells.remove(&column);
        }
    }
}

struct SheetInfo {
    name: String,
    rel_id: String,
    part: String,
}

fn sheets(package: &OoxmlPackage) -> anyhow::Result<Vec<SheetInfo>> {
    let workbook = package.text(WORKBOOK_PART)?;
    let rels = package.text(WORKBOOK_RELS)?;
    let targets = relationships(&rels);
    let mut out = Vec::new();
    for sheet in elements(&workbook, "sheet", 0, workbook.len()) {
        let sheet_head = head(&workbook, sheet);
        let Some(name) = attribute(sheet_head, "name") else {
            continue;
        };
        let Some(rel_id) = attribute(sheet_head, "r:id") else {
            continue;
        };
        let Some((_, _, target)) = targets.iter().find(|(id, _, _)| *id == rel_id) else {
            continue;
        };
        out.push(SheetInfo {
            name,
            rel_id,
            part: resolve_target(WORKBOOK_PART, target),
        });
    }
    Ok(out)
}

fn find_sheet(package: &OoxmlPackage, requested: Option<&str>) -> anyhow::Result<SheetInfo> {
    let all = sheets(package)?;
    let wanted = requested.map(str::trim).filter(|name| !name.is_empty());
    let found = match wanted {
        None => all.into_iter().next(),
        Some(name) => all
            .into_iter()
            .find(|sheet| sheet.name.eq_ignore_ascii_case(name)),
    };
    found.ok_or_else(|| match wanted {
        Some(name) => anyhow::anyhow!("sheet `{name}` does not exist"),
        None => anyhow::anyhow!("the workbook has no sheets"),
    })
}

fn valid_sheet_name(name: &str) -> anyhow::Result<String> {
    let trimmed = name.trim();
    if trimmed.is_empty() || trimmed.chars().count() > 31 {
        bail!("sheet names must be 1-31 characters");
    }
    if trimmed.contains(['\\', '/', '?', '*', '[', ']', ':']) {
        bail!("sheet names cannot contain \\ / ? * [ ] :");
    }
    Ok(trimmed.to_string())
}

fn edit_sheet(
    package: &mut OoxmlPackage,
    sheet: &SheetInfo,
    change: impl FnOnce(&mut SheetModel) -> anyhow::Result<usize>,
) -> anyhow::Result<usize> {
    let xml = package.text(&sheet.part)?;
    let mut model = parse_sheet(&xml)?;
    let count = change(&mut model)?;
    package.put_text(&sheet.part, render_sheet(&xml, &model)?);
    Ok(count)
}

fn add_sheet(package: &mut OoxmlPackage, name: &str) -> anyhow::Result<SheetInfo> {
    let name = valid_sheet_name(name)?;
    if sheets(package)?
        .iter()
        .any(|sheet| sheet.name.eq_ignore_ascii_case(&name))
    {
        bail!("sheet `{name}` already exists");
    }
    let mut index = 1;
    while package.has(&format!("xl/worksheets/sheet{index}.xml")) {
        index += 1;
    }
    let part = format!("xl/worksheets/sheet{index}.xml");
    package.put_text(
        &part,
        "<?xml version=\"1.0\" encoding=\"UTF-8\" standalone=\"yes\"?>\n<worksheet xmlns=\"http://schemas.openxmlformats.org/spreadsheetml/2006/main\" xmlns:r=\"http://schemas.openxmlformats.org/officeDocument/2006/relationships\"><dimension ref=\"A1\"/><sheetViews><sheetView workbookViewId=\"0\"/></sheetViews><sheetFormatPr defaultRowHeight=\"15\"/><sheetData/><pageMargins left=\"0.7\" right=\"0.7\" top=\"0.75\" bottom=\"0.75\" header=\"0.3\" footer=\"0.3\"/></worksheet>".to_string(),
    );
    package.add_override(&part, WORKSHEET_TYPE)?;
    let rels = package.text(WORKBOOK_RELS)?;
    let rel_id = next_relationship_id(&rels);
    package.put_text(
        WORKBOOK_RELS,
        add_relationship(&rels, &rel_id, WORKSHEET_REL, &format!("worksheets/sheet{index}.xml"))?,
    );
    let mut workbook = package.text(WORKBOOK_PART)?;
    let mut max_id = 0u32;
    for sheet in elements(&workbook, "sheet", 0, workbook.len()) {
        if let Some(id) = attribute(head(&workbook, sheet), "sheetId").and_then(|v| v.parse::<u32>().ok()) {
            max_id = max_id.max(id);
        }
    }
    let entry = format!(
        "<sheet name=\"{}\" sheetId=\"{}\" r:id=\"{rel_id}\"/>",
        escape(&name),
        max_id + 1
    );
    if let Some(close) = workbook.find("</sheets>") {
        workbook.insert_str(close, &entry);
    } else if let Some(empty) = workbook.find("<sheets/>") {
        workbook.replace_range(empty..empty + "<sheets/>".len(), &format!("<sheets>{entry}</sheets>"));
    } else {
        bail!("xl/workbook.xml has no sheets element");
    }
    package.put_text(WORKBOOK_PART, workbook);
    Ok(SheetInfo { name, rel_id, part })
}

fn delete_sheet(package: &mut OoxmlPackage, name: &str) -> anyhow::Result<()> {
    let all = sheets(package)?;
    if all.len() <= 1 {
        bail!("a workbook must keep at least one sheet");
    }
    let target = find_sheet(package, Some(name))?;
    let mut workbook = package.text(WORKBOOK_PART)?;
    for sheet in elements(&workbook, "sheet", 0, workbook.len()).into_iter().rev() {
        if attribute(head(&workbook, sheet), "r:id").as_deref() == Some(target.rel_id.as_str()) {
            workbook.replace_range(sheet.0..sheet.1, "");
        }
    }
    if let Some(view) = elements(&workbook, "workbookView", 0, workbook.len()).into_iter().next() {
        let view_head = head(&workbook, view).to_string();
        let pattern = " activeTab=\"";
        if let Some(at) = view_head.find(pattern) {
            let value_start = view.0 + at + pattern.len();
            if let Some(len) = workbook[value_start..].find('"') {
                workbook.replace_range(value_start..value_start + len, "0");
            }
        }
    }
    package.put_text(WORKBOOK_PART, workbook);
    let rels = package.text(WORKBOOK_RELS)?;
    package.put_text(WORKBOOK_RELS, remove_relationship(&rels, &target.rel_id));
    package.remove(&target.part);
    package.remove(&super::package::rels_path(&target.part));
    package.remove_override(&target.part)?;
    Ok(())
}

fn rename_sheet(package: &mut OoxmlPackage, from: &str, to: &str) -> anyhow::Result<()> {
    let to = valid_sheet_name(to)?;
    let target = find_sheet(package, Some(from))?;
    if sheets(package)?
        .iter()
        .any(|sheet| sheet.rel_id != target.rel_id && sheet.name.eq_ignore_ascii_case(&to))
    {
        bail!("sheet `{to}` already exists");
    }
    let mut workbook = package.text(WORKBOOK_PART)?;
    for sheet in elements(&workbook, "sheet", 0, workbook.len()).into_iter().rev() {
        let sheet_head = head(&workbook, sheet).to_string();
        if attribute(&sheet_head, "r:id").as_deref() == Some(target.rel_id.as_str()) {
            let renamed = format!(
                "<sheet name=\"{}\"{}",
                escape(&to),
                strip_attr(&sheet_head, "name").trim_start_matches("<sheet")
            );
            workbook.replace_range(sheet.0..sheet.0 + sheet_head.len(), &renamed);
        }
    }
    package.put_text(WORKBOOK_PART, workbook);
    Ok(())
}

fn set_column_widths(package: &mut OoxmlPackage, sheet: &SheetInfo, widths: &BTreeMap<String, f64>) -> anyhow::Result<usize> {
    let mut xml = package.text(&sheet.part)?;
    let mut ranges: Vec<(u32, u32, String)> = Vec::new();
    let cols = elements(&xml, "cols", 0, xml.len()).into_iter().next();
    if let Some(cols) = cols {
        if let Some((start, end)) = inner_range(&xml, cols) {
            for col in elements(&xml, "col", start, end) {
                let col_head = head(&xml, col);
                let min = attribute(col_head, "min").and_then(|v| v.parse().ok()).unwrap_or(1);
                let max = attribute(col_head, "max").and_then(|v| v.parse().ok()).unwrap_or(min);
                let rest = strip_attr(&strip_attr(col_head, "min"), "max")
                    .trim_start_matches("<col")
                    .trim_end_matches("/>")
                    .trim_end_matches('>')
                    .to_string();
                ranges.push((min, max, rest));
            }
        }
    }
    let mut applied = 0usize;
    for (letters, width) in widths {
        let Some(column) = column_index(letters.trim()) else {
            bail!("`{letters}` is not a column letter");
        };
        if !(0.0..=255.0).contains(width) {
            bail!("column width must be between 0 and 255");
        }
        let mut next: Vec<(u32, u32, String)> = Vec::new();
        for (min, max, rest) in ranges.drain(..) {
            if column < min || column > max {
                next.push((min, max, rest));
                continue;
            }
            if min < column {
                next.push((min, column - 1, rest.clone()));
            }
            if column < max {
                next.push((column + 1, max, rest));
            }
        }
        next.push((column, column, format!(" width=\"{width}\" customWidth=\"1\"")));
        ranges = next;
        applied += 1;
    }
    ranges.sort_by_key(|(min, _, _)| *min);
    let mut block = String::from("<cols>");
    for (min, max, rest) in &ranges {
        block.push_str(&format!("<col min=\"{min}\" max=\"{max}\"{rest}/>"));
    }
    block.push_str("</cols>");
    match cols {
        Some(range) => xml.replace_range(range.0..range.1, &block),
        None => {
            let sheet_data = elements(&xml, "sheetData", 0, xml.len())
                .into_iter()
                .next()
                .ok_or_else(|| anyhow::anyhow!("the worksheet has no sheetData"))?;
            xml.insert_str(sheet_data.0, &block);
        }
    }
    package.put_text(&sheet.part, xml);
    Ok(applied)
}

fn mark_recalculation(package: &mut OoxmlPackage) -> anyhow::Result<()> {
    let mut workbook = package.text(WORKBOOK_PART)?;
    if let Some(calc) = elements(&workbook, "calcPr", 0, workbook.len()).into_iter().next() {
        let calc_head = head(&workbook, calc).to_string();
        if !calc_head.contains("fullCalcOnLoad") {
            let insert_at = calc.0 + "<calcPr".len();
            workbook.insert_str(insert_at, " fullCalcOnLoad=\"1\"");
        }
    } else {
        let anchor = workbook
            .find("</definedNames>")
            .map(|at| at + "</definedNames>".len())
            .or_else(|| workbook.find("</sheets>").map(|at| at + "</sheets>".len()));
        if let Some(at) = anchor {
            workbook.insert_str(at, "<calcPr calcId=\"0\" fullCalcOnLoad=\"1\"/>");
        }
    }
    package.put_text(WORKBOOK_PART, workbook);
    let rels = package.text(WORKBOOK_RELS)?;
    let calc_chain: Vec<String> = relationships(&rels)
        .into_iter()
        .filter(|(_, kind, _)| kind.ends_with("/calcChain"))
        .map(|(id, _, _)| id)
        .collect();
    if !calc_chain.is_empty() {
        let mut updated = rels;
        for id in calc_chain {
            updated = remove_relationship(&updated, &id);
        }
        package.put_text(WORKBOOK_RELS, updated);
        package.remove("xl/calcChain.xml");
        package.remove_override("xl/calcChain.xml")?;
    }
    Ok(())
}

fn inspect(package: &OoxmlPackage) -> anyhow::Result<String> {
    use calamine::{open_workbook_auto_from_rs, Data, Reader};
    let bytes = package.to_bytes()?;
    let mut workbook = open_workbook_auto_from_rs(Cursor::new(bytes))
        .map_err(|error| anyhow::anyhow!("cannot read the workbook: {error}"))?;
    let names: Vec<String> = workbook.sheet_names().to_vec();
    let mut out = Vec::new();
    for name in names {
        let Ok(range) = workbook.worksheet_range(&name) else {
            continue;
        };
        let (height, width) = range.get_size();
        let (start_row, start_col) = range.start().unwrap_or((0, 0));
        out.push(format!(
            "Sheet `{name}`: {height} rows x {width} columns starting at {}{}",
            column_letters(start_col + 1),
            start_row + 1
        ));
        for (offset, row) in range.rows().take(MAX_INSPECT_ROWS).enumerate() {
            let cells: Vec<String> = row
                .iter()
                .take(MAX_INSPECT_COLS)
                .map(|cell| match cell {
                    Data::Empty => String::new(),
                    other => other.to_string(),
                })
                .collect();
            out.push(format!("  {}: {}", start_row as usize + offset + 1, cells.join(" | ")));
        }
        if height > MAX_INSPECT_ROWS {
            out.push(format!("  … {} more rows", height - MAX_INSPECT_ROWS));
        }
    }
    Ok(out.join("\n"))
}

pub fn new_workbook(sheet_name: &str) -> anyhow::Result<Vec<u8>> {
    let name = valid_sheet_name(sheet_name)?;
    let mut workbook = rust_xlsxwriter::Workbook::new();
    let worksheet = workbook.add_worksheet();
    worksheet.set_name(name.as_str())?;
    Ok(workbook.save_to_buffer()?)
}

pub fn initial_sheet_name(operations: &[XlsxOperation]) -> String {
    operations
        .iter()
        .find_map(|operation| match operation {
            XlsxOperation::AddSheet { name, .. } => Some(name.clone()),
            XlsxOperation::SetCells { sheet, .. }
            | XlsxOperation::AppendRows { sheet, .. }
            | XlsxOperation::SetColumnWidths { sheet, .. } => sheet.clone(),
            _ => None,
        })
        .filter(|name| !name.trim().is_empty())
        .unwrap_or_else(|| "Sheet1".to_string())
}

pub fn apply(
    package: &mut OoxmlPackage,
    operations: Vec<XlsxOperation>,
    created_sheet: Option<&str>,
) -> anyhow::Result<(Vec<String>, bool)> {
    if !package.has(WORKBOOK_PART) {
        bail!("this is not an Excel workbook (xl/workbook.xml is missing)");
    }
    let mut report = Vec::new();
    let mut changed = false;
    let mut formulas = false;
    for (index, operation) in operations.into_iter().enumerate() {
        let step = index + 1;
        match operation {
            XlsxOperation::Inspect => {
                report.push(format!("{step}. workbook:\n{}", inspect(package)?));
            }
            XlsxOperation::SetCells { sheet, cells } => {
                if cells.is_empty() {
                    bail!("step {step}: set_cells needs `cells`");
                }
                formulas |= cells
                    .values()
                    .any(|value| value.as_str().is_some_and(|text| text.starts_with('=')));
                let target = find_sheet(package, sheet.as_deref()).with_context(|| format!("step {step}"))?;
                let count = edit_sheet(package, &target, |model| {
                    for (reference, value) in &cells {
                        let (row, column) = parse_reference(reference)
                            .ok_or_else(|| anyhow::anyhow!("`{reference}` is not a cell reference like B3"))?;
                        set_cell(model, row, column, value);
                    }
                    Ok(cells.len())
                })
                .with_context(|| format!("step {step}"))?;
                changed = true;
                report.push(format!("{step}. set_cells: {count} cell(s) in `{}`", target.name));
            }
            XlsxOperation::AppendRows { sheet, rows } => {
                if rows.is_empty() {
                    bail!("step {step}: append_rows needs `rows`");
                }
                formulas |= rows.iter().flatten().any(|value| value.as_str().is_some_and(|text| text.starts_with('=')));
                let target = find_sheet(package, sheet.as_deref()).with_context(|| format!("step {step}"))?;
                let first = edit_sheet(package, &target, |model| {
                    let start = model
                        .rows
                        .iter()
                        .rev()
                        .find(|(_, row)| !row.cells.is_empty())
                        .map(|(number, _)| number + 1)
                        .unwrap_or(1);
                    for (offset, row) in rows.iter().enumerate() {
                        for (column, value) in row.iter().enumerate() {
                            set_cell(model, start + offset as u32, column as u32 + 1, value);
                        }
                    }
                    Ok(start as usize)
                })
                .with_context(|| format!("step {step}"))?;
                changed = true;
                report.push(format!(
                    "{step}. append_rows: {} row(s) added to `{}` starting at row {first}",
                    rows.len(),
                    target.name
                ));
            }
            XlsxOperation::AddSheet { name, rows } => {
                let target = if created_sheet.is_some_and(|created| created.eq_ignore_ascii_case(name.trim())) {
                    find_sheet(package, Some(&name))?
                } else {
                    add_sheet(package, &name).with_context(|| format!("step {step}"))?
                };
                formulas |= rows.iter().flatten().any(|value| value.as_str().is_some_and(|text| text.starts_with('=')));
                if !rows.is_empty() {
                    edit_sheet(package, &target, |model| {
                        for (row_index, row) in rows.iter().enumerate() {
                            for (column, value) in row.iter().enumerate() {
                                set_cell(model, row_index as u32 + 1, column as u32 + 1, value);
                            }
                        }
                        Ok(rows.len())
                    })?;
                }
                changed = true;
                report.push(format!("{step}. add_sheet: `{}` with {} row(s)", target.name, rows.len()));
            }
            XlsxOperation::RenameSheet { sheet, name } => {
                rename_sheet(package, &sheet, &name).with_context(|| format!("step {step}"))?;
                changed = true;
                report.push(format!(
                    "{step}. rename_sheet: `{sheet}` → `{name}` (formulas in other sheets that reference the old name are not rewritten)"
                ));
            }
            XlsxOperation::DeleteSheet { sheet } => {
                delete_sheet(package, &sheet).with_context(|| format!("step {step}"))?;
                changed = true;
                report.push(format!("{step}. delete_sheet: `{sheet}` removed"));
            }
            XlsxOperation::SetColumnWidths { sheet, widths } => {
                let target = find_sheet(package, sheet.as_deref()).with_context(|| format!("step {step}"))?;
                let count = set_column_widths(package, &target, &widths).with_context(|| format!("step {step}"))?;
                changed = true;
                report.push(format!("{step}. set_column_widths: {count} column(s) in `{}`", target.name));
            }
        }
    }
    if changed && formulas {
        mark_recalculation(package)?;
    }
    Ok((report, changed))
}
