// SPDX-License-Identifier: MIT
// Copyright (c) 2025-2026 SenWeaver
// Licensed under the MIT License.

use std::path::Path;

use serde::Serialize;

use super::types::{ItemKind, LibraryItem};

const MAX_TEXT_PREVIEW: usize = 400 * 1024;
const MAX_SHEET_ROWS: usize = 1000;
const MAX_SHEET_COLS: usize = 60;
const MAX_HTML_PREVIEW: u64 = 16 * 1024 * 1024;

#[derive(Debug, Clone, Serialize)]
#[serde(rename_all = "camelCase")]
pub struct SlideRun {
    pub text: String,
    pub size: f32,
    pub bold: bool,
    pub italic: bool,
    pub color: Option<String>,
}

#[derive(Debug, Clone, Serialize)]
#[serde(rename_all = "camelCase")]
pub struct SlideParagraph {
    pub runs: Vec<SlideRun>,
    pub align: Option<String>,
    pub level: u32,
    pub bullet: bool,
}

#[derive(Debug, Clone, Serialize)]
#[serde(tag = "kind", rename_all = "camelCase")]
pub enum SlideElement {
    Text {
        frame: Option<[i64; 4]>,
        fill: Option<String>,
        placeholder: Option<String>,
        paragraphs: Vec<SlideParagraph>,
    },
    Image {
        frame: Option<[i64; 4]>,
        src: Option<String>,
    },
    Shape {
        frame: [i64; 4],
        fill: String,
    },
}

#[derive(Debug, Clone, Serialize)]
#[serde(rename_all = "camelCase")]
pub struct SlidePreview {
    pub index: usize,
    pub background: Option<String>,
    pub elements: Vec<SlideElement>,
}

#[derive(Debug, Clone, Serialize)]
#[serde(rename_all = "camelCase")]
pub struct SheetPreview {
    pub name: String,
    pub start_row: u32,
    pub start_col: u32,
    pub rows: Vec<Vec<String>>,
    pub total_rows: usize,
    pub total_cols: usize,
    pub truncated: bool,
}

#[derive(Debug, Clone, Serialize)]
#[serde(tag = "type", rename_all = "camelCase")]
pub enum Preview {
    Deck {
        render: serde_json::Value,
    },
    Slides {
        width: i64,
        height: i64,
        slides: Vec<SlidePreview>,
    },
    Html {
        html: String,
    },
    Sheets {
        sheets: Vec<SheetPreview>,
    },
    Text {
        text: String,
        language: String,
        truncated: bool,
    },
    Media {
        kind: String,
    },
    Web {
        url: Option<String>,
        html: Option<String>,
    },
    Unsupported {
        reason: String,
    },
}

pub fn preview_item(item: &LibraryItem) -> Preview {
    let path = Path::new(&item.path);
    if !path.is_file() {
        return Preview::Unsupported {
            reason: "file-missing".to_string(),
        };
    }
    let ext = path
        .extension()
        .and_then(|e| e.to_str())
        .map(str::to_ascii_lowercase)
        .unwrap_or_default();
    if let Some(render) = deck_render(item) {
        return Preview::Deck { render };
    }
    let outcome = match item.kind {
        ItemKind::Image | ItemKind::Video | ItemKind::Audio | ItemKind::Pdf => {
            return Preview::Media {
                kind: item.kind.as_str().to_string(),
            }
        }
        ItemKind::Web => read_html(path),
        ItemKind::Text => read_text(path, &ext),
        ItemKind::Spreadsheet if ext == "csv" || ext == "tsv" => {
            read_delimited(path, if ext == "tsv" { '\t' } else { ',' })
        }
        ItemKind::Spreadsheet => office::sheets(path),
        ItemKind::Document if ext == "docx" => office::docx_html(path),
        ItemKind::Presentation if ext == "pptx" => office::pptx_slides(path),
        _ => Err(anyhow::anyhow!("unsupported-format")),
    };
    outcome.unwrap_or_else(|error| Preview::Unsupported {
        reason: format!("{error:#}"),
    })
}

fn deck_render(item: &LibraryItem) -> Option<serde_json::Value> {
    let dir = item.deck_dir.as_deref()?;
    let raw = std::fs::read_to_string(Path::new(dir).join("render.json")).ok()?;
    serde_json::from_str(&raw).ok()
}

fn read_html(path: &Path) -> anyhow::Result<Preview> {
    let size = std::fs::metadata(path)?.len();
    if size > MAX_HTML_PREVIEW {
        anyhow::bail!("html-too-large");
    }
    let bytes = std::fs::read(path)?;
    Ok(Preview::Web {
        url: None,
        html: Some(String::from_utf8_lossy(&bytes).into_owned()),
    })
}

fn read_text(path: &Path, ext: &str) -> anyhow::Result<Preview> {
    let mut bytes = Vec::new();
    {
        use std::io::Read;
        let file = std::fs::File::open(path)?;
        file.take(MAX_TEXT_PREVIEW as u64 + 1).read_to_end(&mut bytes)?;
    }
    let truncated = bytes.len() > MAX_TEXT_PREVIEW;
    bytes.truncate(MAX_TEXT_PREVIEW);
    let text = String::from_utf8_lossy(&bytes)
        .trim_start_matches('\u{feff}')
        .to_string();
    let language = match ext {
        "md" | "markdown" => "markdown",
        "json" => "json",
        "yaml" | "yml" => "yaml",
        "toml" => "toml",
        "xml" => "xml",
        _ => "text",
    };
    Ok(Preview::Text {
        text,
        language: language.to_string(),
        truncated,
    })
}

fn read_delimited(path: &Path, delimiter: char) -> anyhow::Result<Preview> {
    let raw = std::fs::read(path)?;
    let text = String::from_utf8_lossy(&raw);
    let (rows, truncated) =
        crate::knowledge_base::parse::delimited_rows(&text, delimiter, MAX_SHEET_ROWS);
    let total_cols = rows.iter().map(Vec::len).max().unwrap_or(0);
    let rows: Vec<Vec<String>> = rows
        .into_iter()
        .map(|mut row| {
            row.truncate(MAX_SHEET_COLS);
            row
        })
        .collect();
    let name = path
        .file_stem()
        .and_then(|s| s.to_str())
        .unwrap_or("Sheet1")
        .to_string();
    Ok(Preview::Sheets {
        sheets: vec![SheetPreview {
            name,
            start_row: 0,
            start_col: 0,
            total_rows: rows.len(),
            total_cols,
            rows,
            truncated,
        }],
    })
}

pub fn escape_html(text: &str) -> String {
    let mut out = String::with_capacity(text.len());
    for c in text.chars() {
        match c {
            '&' => out.push_str("&amp;"),
            '<' => out.push_str("&lt;"),
            '>' => out.push_str("&gt;"),
            '"' => out.push_str("&quot;"),
            '\'' => out.push_str("&#39;"),
            c => out.push(c),
        }
    }
    out
}

#[cfg(not(feature = "office-docs"))]
mod office {
    use super::Preview;
    use std::path::Path;

    pub fn sheets(_path: &Path) -> anyhow::Result<Preview> {
        Err(anyhow::anyhow!("office-preview-unavailable"))
    }

    pub fn docx_html(_path: &Path) -> anyhow::Result<Preview> {
        Err(anyhow::anyhow!("office-preview-unavailable"))
    }

    pub fn pptx_slides(_path: &Path) -> anyhow::Result<Preview> {
        Err(anyhow::anyhow!("office-preview-unavailable"))
    }
}

#[cfg(feature = "office-docs")]
mod office {
    use std::collections::HashMap;
    use std::io::Read;
    use std::path::Path;

    use base64::Engine as _;

    use super::{
        escape_html, Preview, SheetPreview, SlideElement, SlideParagraph, SlidePreview, SlideRun,
        MAX_SHEET_COLS, MAX_SHEET_ROWS,
    };

    const MAX_PART_BYTES: u64 = 48 * 1024 * 1024;
    const MAX_IMAGE_BYTES: u64 = 8 * 1024 * 1024;
    const MAX_TOTAL_IMAGE_BYTES: u64 = 48 * 1024 * 1024;
    const MAX_SHEETS: usize = 24;
    const MAX_SLIDES: usize = 300;

    pub enum XmlEv {
        Open {
            name: String,
            attrs: Vec<(String, String)>,
            empty: bool,
        },
        Close(String),
        Text(String),
    }

    impl XmlEv {
        fn attr(&self, key: &str) -> Option<&str> {
            match self {
                XmlEv::Open { attrs, .. } => attrs
                    .iter()
                    .find(|(k, _)| k == key)
                    .map(|(_, v)| v.as_str()),
                _ => None,
            }
        }
    }

    fn push_text(out: &mut Vec<XmlEv>, text: &str) {
        if text.is_empty() {
            return;
        }
        if let Some(XmlEv::Text(existing)) = out.last_mut() {
            existing.push_str(text);
        } else {
            out.push(XmlEv::Text(text.to_string()));
        }
    }

    fn resolve_ref(reference: &quick_xml::events::BytesRef<'_>) -> Option<String> {
        if reference.is_char_ref() {
            return reference
                .resolve_char_ref()
                .ok()
                .flatten()
                .map(|c| c.to_string());
        }
        let name = reference.decode().ok()?;
        let decoded = match name.as_ref() {
            "amp" => "&",
            "lt" => "<",
            "gt" => ">",
            "quot" => "\"",
            "apos" => "'",
            _ => return None,
        };
        Some(decoded.to_string())
    }

    fn open_event(e: &quick_xml::events::BytesStart<'_>, empty: bool) -> XmlEv {
        let name = String::from_utf8_lossy(e.name().as_ref()).into_owned();
        let attrs = e
            .attributes()
            .flatten()
            .map(|attr| {
                let key = String::from_utf8_lossy(attr.key.as_ref()).into_owned();
                let value = attr
                    .normalized_value(quick_xml::XmlVersion::Implicit1_0)
                    .map(|v| v.into_owned())
                    .unwrap_or_else(|_| String::from_utf8_lossy(attr.value.as_ref()).into_owned());
                (key, value)
            })
            .collect();
        XmlEv::Open { name, attrs, empty }
    }

    pub fn xml_events(xml: &str) -> Vec<XmlEv> {
        use quick_xml::events::Event;
        let mut reader = quick_xml::reader::Reader::from_str(xml);
        let mut out = Vec::new();
        loop {
            match reader.read_event() {
                Ok(Event::Start(e)) => out.push(open_event(&e, false)),
                Ok(Event::Empty(e)) => out.push(open_event(&e, true)),
                Ok(Event::End(e)) => {
                    out.push(XmlEv::Close(String::from_utf8_lossy(e.name().as_ref()).into_owned()))
                }
                Ok(Event::Text(e)) => {
                    if let Ok(text) = e.xml_content(quick_xml::XmlVersion::Implicit1_0) {
                        push_text(&mut out, &text);
                    }
                }
                Ok(Event::CData(e)) => {
                    if let Ok(text) = e.decode() {
                        push_text(&mut out, &text);
                    }
                }
                Ok(Event::GeneralRef(reference)) => {
                    if let Some(text) = resolve_ref(&reference) {
                        push_text(&mut out, &text);
                    }
                }
                Ok(Event::Eof) | Err(_) => break,
                _ => {}
            }
        }
        out
    }

    fn element_end(events: &[XmlEv], start: usize) -> usize {
        match &events[start] {
            XmlEv::Open { empty: true, .. } => start + 1,
            XmlEv::Open { .. } => {
                let mut depth = 0usize;
                for (offset, event) in events[start..].iter().enumerate() {
                    match event {
                        XmlEv::Open { empty: false, .. } => depth += 1,
                        XmlEv::Close(_) => {
                            depth -= 1;
                            if depth == 0 {
                                return start + offset + 1;
                            }
                        }
                        _ => {}
                    }
                }
                events.len()
            }
            _ => start + 1,
        }
    }

    fn children(events: &[XmlEv], start: usize, end: usize) -> Vec<usize> {
        let mut out = Vec::new();
        let mut i = start + 1;
        while i < end.saturating_sub(1) {
            match &events[i] {
                XmlEv::Open { .. } => {
                    out.push(i);
                    i = element_end(events, i);
                }
                _ => i += 1,
            }
        }
        out
    }

    fn name_of(event: &XmlEv) -> &str {
        match event {
            XmlEv::Open { name, .. } => name.as_str(),
            XmlEv::Close(name) => name.as_str(),
            XmlEv::Text(_) => "",
        }
    }

    fn flag(event: &XmlEv, key: &str) -> bool {
        !matches!(event.attr(key), Some("0") | Some("false") | Some("off") | Some("none"))
    }

    pub struct Package {
        archive: zip::ZipArchive<std::fs::File>,
        image_budget: u64,
        images: HashMap<String, Option<String>>,
    }

    pub struct Rel {
        pub target: String,
        pub kind: String,
        pub external: bool,
    }

    pub fn resolve_target(base_part: &str, target: &str) -> String {
        if let Some(absolute) = target.strip_prefix('/') {
            return absolute.to_string();
        }
        let mut segments: Vec<&str> = base_part.split('/').collect();
        segments.pop();
        for piece in target.split('/') {
            match piece {
                "" | "." => {}
                ".." => {
                    segments.pop();
                }
                other => segments.push(other),
            }
        }
        segments.join("/")
    }

    impl Package {
        pub fn open(path: &Path) -> anyhow::Result<Self> {
            let file = std::fs::File::open(path)?;
            let archive = zip::ZipArchive::new(file)
                .map_err(|e| anyhow::anyhow!("not a valid Office package: {e}"))?;
            Ok(Self {
                archive,
                image_budget: MAX_TOTAL_IMAGE_BYTES,
                images: HashMap::new(),
            })
        }

        pub fn read_bytes(&mut self, name: &str, limit: u64) -> Option<Vec<u8>> {
            let entry = self.archive.by_name(name).ok()?;
            if entry.size() > limit {
                return None;
            }
            let mut out = Vec::with_capacity(entry.size() as usize);
            entry.take(limit + 1).read_to_end(&mut out).ok()?;
            (out.len() as u64 <= limit).then_some(out)
        }

        pub fn read_string(&mut self, name: &str) -> Option<String> {
            self.read_bytes(name, MAX_PART_BYTES)
                .map(|bytes| String::from_utf8_lossy(&bytes).into_owned())
        }

        pub fn rels(&mut self, part: &str) -> HashMap<String, Rel> {
            let (dir, file) = match part.rsplit_once('/') {
                Some((dir, file)) => (format!("{dir}/"), file),
                None => (String::new(), part),
            };
            let rels_part = format!("{dir}_rels/{file}.rels");
            let mut out = HashMap::new();
            let Some(xml) = self.read_string(&rels_part) else {
                return out;
            };
            for event in xml_events(&xml) {
                if name_of(&event) != "Relationship" {
                    continue;
                }
                let (Some(id), Some(target)) = (event.attr("Id"), event.attr("Target")) else {
                    continue;
                };
                let external = event.attr("TargetMode") == Some("External");
                out.insert(
                    id.to_string(),
                    Rel {
                        target: if external {
                            target.to_string()
                        } else {
                            resolve_target(part, target)
                        },
                        kind: event.attr("Type").unwrap_or_default().to_string(),
                        external,
                    },
                );
            }
            out
        }

        pub fn image_data_uri(&mut self, part: &str) -> Option<String> {
            if let Some(cached) = self.images.get(part) {
                return cached.clone();
            }
            let ext = part
                .rsplit('.')
                .next()
                .map(str::to_ascii_lowercase)
                .unwrap_or_default();
            let mime = match ext.as_str() {
                "png" => Some("image/png"),
                "jpg" | "jpeg" => Some("image/jpeg"),
                "gif" => Some("image/gif"),
                "bmp" => Some("image/bmp"),
                "webp" => Some("image/webp"),
                "svg" => Some("image/svg+xml"),
                _ => None,
            };
            let uri = mime.and_then(|mime| {
                let limit = MAX_IMAGE_BYTES.min(self.image_budget);
                let bytes = self.read_bytes(part, limit)?;
                self.image_budget = self.image_budget.saturating_sub(bytes.len() as u64);
                Some(format!(
                    "data:{mime};base64,{}",
                    base64::engine::general_purpose::STANDARD.encode(&bytes)
                ))
            });
            self.images.insert(part.to_string(), uri.clone());
            uri
        }
    }

    pub fn sheets(path: &Path) -> anyhow::Result<Preview> {
        use calamine::{open_workbook_auto, Data, Reader};
        let mut workbook = open_workbook_auto(path)
            .map_err(|e| anyhow::anyhow!("cannot open spreadsheet: {e}"))?;
        let names: Vec<String> = workbook
            .sheet_names()
            .iter()
            .take(MAX_SHEETS)
            .map(|s| s.to_string())
            .collect();
        let mut sheets = Vec::new();
        for name in names {
            let Ok(range) = workbook.worksheet_range(&name) else {
                continue;
            };
            let (start_row, start_col) = range.start().unwrap_or((0, 0));
            let (height, width) = range.get_size();
            let mut rows = Vec::new();
            for row in range.rows().take(MAX_SHEET_ROWS) {
                rows.push(
                    row.iter()
                        .take(MAX_SHEET_COLS)
                        .map(|cell| match cell {
                            Data::Empty => String::new(),
                            Data::DateTime(dt) if dt.is_datetime() => {
                                let (y, mo, d, h, mi, s, _) = dt.to_ymd_hms_milli();
                                if h == 0 && mi == 0 && s == 0 {
                                    format!("{y:04}-{mo:02}-{d:02}")
                                } else {
                                    format!("{y:04}-{mo:02}-{d:02} {h:02}:{mi:02}:{s:02}")
                                }
                            }
                            Data::Float(f) if f.fract() == 0.0 && f.abs() < 1e15 => {
                                format!("{}", *f as i64)
                            }
                            other => other.to_string(),
                        })
                        .collect(),
                );
            }
            sheets.push(SheetPreview {
                name,
                start_row,
                start_col,
                rows,
                total_rows: height,
                total_cols: width,
                truncated: height > MAX_SHEET_ROWS || width > MAX_SHEET_COLS,
            });
        }
        if sheets.is_empty() {
            anyhow::bail!("spreadsheet has no readable sheets");
        }
        Ok(Preview::Sheets { sheets })
    }

    struct StyleInfo {
        name: String,
        outline: Option<u32>,
        based_on: Option<String>,
    }

    fn parse_styles(xml: Option<String>) -> HashMap<String, StyleInfo> {
        let mut out = HashMap::new();
        let Some(xml) = xml else {
            return out;
        };
        let events = xml_events(&xml);
        let mut current: Option<(String, StyleInfo)> = None;
        for event in &events {
            match event {
                XmlEv::Open { name, .. } if name == "w:style" => {
                    current = event.attr("w:styleId").map(|id| {
                        (
                            id.to_string(),
                            StyleInfo {
                                name: String::new(),
                                outline: None,
                                based_on: None,
                            },
                        )
                    });
                }
                XmlEv::Open { name, .. } if name == "w:name" => {
                    if let (Some((_, info)), Some(value)) = (current.as_mut(), event.attr("w:val")) {
                        info.name = value.to_ascii_lowercase();
                    }
                }
                XmlEv::Open { name, .. } if name == "w:outlineLvl" => {
                    if let (Some((_, info)), Some(value)) = (current.as_mut(), event.attr("w:val")) {
                        info.outline = value.parse().ok();
                    }
                }
                XmlEv::Open { name, .. } if name == "w:basedOn" => {
                    if let (Some((_, info)), Some(value)) = (current.as_mut(), event.attr("w:val")) {
                        info.based_on = Some(value.to_string());
                    }
                }
                XmlEv::Close(name) if name == "w:style" => {
                    if let Some((id, info)) = current.take() {
                        out.insert(id, info);
                    }
                }
                _ => {}
            }
        }
        out
    }

    fn parse_numbering(xml: Option<String>) -> HashMap<String, bool> {
        let mut abstract_ordered: HashMap<String, bool> = HashMap::new();
        let mut num_to_abstract: HashMap<String, String> = HashMap::new();
        let Some(xml) = xml else {
            return HashMap::new();
        };
        let events = xml_events(&xml);
        let mut abstract_id: Option<String> = None;
        let mut level: Option<String> = None;
        let mut num_id: Option<String> = None;
        for event in &events {
            match event {
                XmlEv::Open { name, .. } if name == "w:abstractNum" => {
                    abstract_id = event.attr("w:abstractNumId").map(str::to_string);
                }
                XmlEv::Open { name, .. } if name == "w:lvl" => {
                    level = event.attr("w:ilvl").map(str::to_string);
                }
                XmlEv::Open { name, .. } if name == "w:numFmt" => {
                    if level.as_deref() == Some("0") {
                        if let (Some(id), Some(fmt)) = (abstract_id.as_ref(), event.attr("w:val")) {
                            abstract_ordered.insert(id.clone(), fmt != "bullet" && fmt != "none");
                        }
                    }
                }
                XmlEv::Open { name, .. } if name == "w:num" => {
                    num_id = event.attr("w:numId").map(str::to_string);
                }
                XmlEv::Open { name, .. } if name == "w:abstractNumId" => {
                    if let (Some(num), Some(target)) = (num_id.as_ref(), event.attr("w:val")) {
                        num_to_abstract.insert(num.clone(), target.to_string());
                    }
                }
                XmlEv::Close(name) if name == "w:abstractNum" => abstract_id = None,
                XmlEv::Close(name) if name == "w:num" => num_id = None,
                _ => {}
            }
        }
        num_to_abstract
            .into_iter()
            .map(|(num, abs)| {
                let ordered = abstract_ordered.get(&abs).copied().unwrap_or(false);
                (num, ordered)
            })
            .collect()
    }

    struct DocxCtx {
        package: Package,
        styles: HashMap<String, StyleInfo>,
        numbering: HashMap<String, bool>,
        rels: HashMap<String, Rel>,
        list_open: Option<bool>,
    }

    impl DocxCtx {
        fn heading_level(&self, style_id: &str) -> Option<u32> {
            let mut current = Some(style_id.to_string());
            for _ in 0..6 {
                let id = current.take()?;
                let info = self.styles.get(&id)?;
                if info.name == "title" {
                    return Some(1);
                }
                if let Some(rest) = info.name.strip_prefix("heading ") {
                    if let Ok(level) = rest.trim().parse::<u32>() {
                        return Some(level.clamp(1, 6));
                    }
                }
                if let Some(outline) = info.outline {
                    if outline < 6 {
                        return Some(outline + 1);
                    }
                }
                current = info.based_on.clone();
            }
            None
        }

        fn image_for(&mut self, rel_id: &str) -> Option<String> {
            let rel = self.rels.get(rel_id)?;
            if rel.external {
                return None;
            }
            let target = rel.target.clone();
            self.package.image_data_uri(&target)
        }

        fn close_list(&mut self, out: &mut String) {
            if let Some(ordered) = self.list_open.take() {
                out.push_str(if ordered { "</ol>" } else { "</ul>" });
            }
        }
    }

    #[derive(Default, Clone)]
    struct RunFormat {
        bold: bool,
        italic: bool,
        underline: bool,
        strike: bool,
        color: Option<String>,
        highlight: Option<String>,
        superscript: bool,
        subscript: bool,
    }

    impl RunFormat {
        fn wrap(&self, text: &str) -> String {
            let escaped = escape_html(text).replace('\t', "&emsp;");
            let mut style = String::new();
            if self.bold {
                style.push_str("font-weight:600;");
            }
            if self.italic {
                style.push_str("font-style:italic;");
            }
            match (self.underline, self.strike) {
                (true, true) => style.push_str("text-decoration:underline line-through;"),
                (true, false) => style.push_str("text-decoration:underline;"),
                (false, true) => style.push_str("text-decoration:line-through;"),
                _ => {}
            }
            if let Some(color) = self.color.as_deref() {
                style.push_str(&format!("color:#{color};"));
            }
            if let Some(highlight) = self.highlight.as_deref() {
                style.push_str(&format!("background:{highlight};"));
            }
            let body = if style.is_empty() {
                escaped
            } else {
                format!("<span style=\"{style}\">{escaped}</span>")
            };
            if self.superscript {
                format!("<sup>{body}</sup>")
            } else if self.subscript {
                format!("<sub>{body}</sub>")
            } else {
                body
            }
        }
    }

    fn valid_hex(raw: &str) -> Option<String> {
        let trimmed = raw.trim().trim_start_matches('#');
        (trimmed.len() == 6 && trimmed.chars().all(|c| c.is_ascii_hexdigit()))
            .then(|| trimmed.to_ascii_lowercase())
    }

    fn highlight_color(raw: &str) -> Option<String> {
        let color = match raw {
            "yellow" => "#fff59d",
            "green" => "#c8e6c9",
            "cyan" => "#b2ebf2",
            "magenta" => "#f8bbd0",
            "blue" => "#bbdefb",
            "red" => "#ffcdd2",
            "lightGray" => "#eeeeee",
            "darkGray" => "#bdbdbd",
            _ => return None,
        };
        Some(color.to_string())
    }

    fn render_paragraph(ctx: &mut DocxCtx, events: &[XmlEv], start: usize, end: usize, out: &mut String, in_cell: bool) {
        let mut style_id: Option<String> = None;
        let mut align: Option<&'static str> = None;
        let mut num: Option<(String, u32)> = None;
        let mut outline: Option<u32> = None;
        let mut body = String::new();
        let mut format = RunFormat::default();
        let mut in_rpr = false;
        let mut in_ppr = false;
        let mut in_text = false;
        let mut link_stack: Vec<bool> = Vec::new();
        let mut i = start + 1;
        while i < end {
            let event = &events[i];
            match event {
                XmlEv::Open { name, empty, .. } => match name.as_str() {
                    "w:pPr" if !empty => in_ppr = true,
                    "w:pStyle" if in_ppr => style_id = event.attr("w:val").map(str::to_string),
                    "w:jc" if in_ppr => {
                        align = match event.attr("w:val") {
                            Some("center") => Some("center"),
                            Some("right") | Some("end") => Some("right"),
                            Some("both") | Some("distribute") => Some("justify"),
                            _ => None,
                        }
                    }
                    "w:outlineLvl" if in_ppr => outline = event.attr("w:val").and_then(|v| v.parse().ok()),
                    "w:numId" if in_ppr => {
                        if let Some(id) = event.attr("w:val").filter(|v| *v != "0") {
                            let level = num.as_ref().map(|(_, l)| *l).unwrap_or(0);
                            num = Some((id.to_string(), level));
                        }
                    }
                    "w:ilvl" if in_ppr => {
                        let level = event.attr("w:val").and_then(|v| v.parse().ok()).unwrap_or(0);
                        num = Some((num.map(|(id, _)| id).unwrap_or_default(), level));
                    }
                    "w:r" if !empty => format = RunFormat::default(),
                    "w:rPr" if !empty && !in_ppr => in_rpr = true,
                    "w:b" if in_rpr => format.bold = flag(event, "w:val"),
                    "w:i" if in_rpr => format.italic = flag(event, "w:val"),
                    "w:u" if in_rpr => format.underline = flag(event, "w:val"),
                    "w:strike" | "w:dstrike" if in_rpr => format.strike = flag(event, "w:val"),
                    "w:color" if in_rpr => format.color = event.attr("w:val").and_then(valid_hex),
                    "w:highlight" if in_rpr => format.highlight = event.attr("w:val").and_then(highlight_color),
                    "w:vertAlign" if in_rpr => {
                        format.superscript = event.attr("w:val") == Some("superscript");
                        format.subscript = event.attr("w:val") == Some("subscript");
                    }
                    "w:t" if !empty => in_text = true,
                    "w:tab" if !in_ppr => body.push_str("&emsp;"),
                    "w:br" | "w:cr" => {
                        if event.attr("w:type") == Some("page") {
                            body.push_str("<hr class=\"page-break\"/>");
                        } else {
                            body.push_str("<br/>");
                        }
                    }
                    "w:hyperlink" if !empty => {
                        let href = event
                            .attr("r:id")
                            .and_then(|id| ctx.rels.get(id))
                            .filter(|rel| rel.external)
                            .map(|rel| rel.target.clone())
                            .filter(|href| {
                                let lower = href.to_ascii_lowercase();
                                lower.starts_with("http://")
                                    || lower.starts_with("https://")
                                    || lower.starts_with("mailto:")
                            });
                        match href {
                            Some(href) => {
                                body.push_str(&format!(
                                    "<a href=\"{}\" target=\"_blank\" rel=\"noopener noreferrer\">",
                                    escape_html(&href)
                                ));
                                link_stack.push(true);
                            }
                            None => link_stack.push(false),
                        }
                    }
                    "a:blip" => {
                        if let Some(src) = event.attr("r:embed").and_then(|id| ctx.image_for(id)) {
                            body.push_str(&format!("<img src=\"{src}\" alt=\"\"/>"));
                        }
                    }
                    "v:imagedata" => {
                        if let Some(src) = event.attr("r:id").and_then(|id| ctx.image_for(id)) {
                            body.push_str(&format!("<img src=\"{src}\" alt=\"\"/>"));
                        }
                    }
                    _ => {}
                },
                XmlEv::Close(name) => match name.as_str() {
                    "w:pPr" => in_ppr = false,
                    "w:rPr" => in_rpr = false,
                    "w:t" => in_text = false,
                    "w:hyperlink" => {
                        if link_stack.pop() == Some(true) {
                            body.push_str("</a>");
                        }
                    }
                    _ => {}
                },
                XmlEv::Text(text) => {
                    if in_text {
                        body.push_str(&format.wrap(text));
                    }
                }
            }
            i += 1;
        }
        let heading = style_id
            .as_deref()
            .and_then(|id| ctx.heading_level(id))
            .or_else(|| outline.filter(|o| *o < 6).map(|o| o + 1));
        let style_attr = align
            .map(|a| format!(" style=\"text-align:{a}\""))
            .unwrap_or_default();
        let list = num.filter(|(id, _)| !id.is_empty());
        if let (Some((id, level)), false) = (list, in_cell) {
            let ordered = ctx.numbering.get(&id).copied().unwrap_or(false);
            if ctx.list_open != Some(ordered) {
                ctx.close_list(out);
                out.push_str(if ordered { "<ol>" } else { "<ul>" });
                ctx.list_open = Some(ordered);
            }
            let indent = if level > 0 {
                format!(" style=\"margin-left:{}em\"", level as f32 * 1.5)
            } else {
                String::new()
            };
            out.push_str(&format!("<li{indent}>{body}</li>"));
            return;
        }
        if !in_cell {
            ctx.close_list(out);
        }
        match heading {
            Some(level) if !body.trim().is_empty() => {
                out.push_str(&format!("<h{level}{style_attr}>{body}</h{level}>"));
            }
            _ if body.trim().is_empty() => {
                if !in_cell {
                    out.push_str("<p class=\"empty\"></p>");
                }
            }
            _ => out.push_str(&format!("<p{style_attr}>{body}</p>")),
        }
    }

    fn render_table(ctx: &mut DocxCtx, events: &[XmlEv], start: usize, end: usize, out: &mut String) {
        ctx.close_list(out);
        out.push_str("<table>");
        for row in children(events, start, end) {
            if name_of(&events[row]) != "w:tr" {
                continue;
            }
            out.push_str("<tr>");
            let row_end = element_end(events, row);
            for cell in children(events, row, row_end) {
                if name_of(&events[cell]) != "w:tc" {
                    continue;
                }
                let cell_end = element_end(events, cell);
                let mut span = 1u32;
                let mut merged_continue = false;
                for event in &events[cell..cell_end] {
                    match name_of(event) {
                        "w:gridSpan" => {
                            span = event.attr("w:val").and_then(|v| v.parse().ok()).unwrap_or(1);
                        }
                        "w:vMerge" => {
                            merged_continue = matches!(event.attr("w:val"), None | Some("continue"));
                        }
                        "w:p" => break,
                        _ => {}
                    }
                }
                let colspan = if span > 1 {
                    format!(" colspan=\"{span}\"")
                } else {
                    String::new()
                };
                out.push_str(&format!("<td{colspan}>"));
                if !merged_continue {
                    render_blocks(ctx, events, cell, cell_end, out, true);
                }
                out.push_str("</td>");
            }
            out.push_str("</tr>");
        }
        out.push_str("</table>");
    }

    fn render_blocks(ctx: &mut DocxCtx, events: &[XmlEv], start: usize, end: usize, out: &mut String, in_cell: bool) {
        for child in children(events, start, end) {
            let child_end = element_end(events, child);
            match name_of(&events[child]) {
                "w:p" => render_paragraph(ctx, events, child, child_end, out, in_cell),
                "w:tbl" => render_table(ctx, events, child, child_end, out),
                "w:sdt" | "w:sdtContent" | "w:customXml" | "w:smartTag" | "w:ins" => {
                    render_blocks(ctx, events, child, child_end, out, in_cell)
                }
                _ => {}
            }
        }
    }

    pub fn docx_html(path: &Path) -> anyhow::Result<Preview> {
        let mut package = Package::open(path)?;
        let document = package
            .read_string("word/document.xml")
            .ok_or_else(|| anyhow::anyhow!("missing word/document.xml"))?;
        let styles = parse_styles(package.read_string("word/styles.xml"));
        let numbering = parse_numbering(package.read_string("word/numbering.xml"));
        let rels = package.rels("word/document.xml");
        let mut ctx = DocxCtx {
            package,
            styles,
            numbering,
            rels,
            list_open: None,
        };
        let events = xml_events(&document);
        let body = events
            .iter()
            .position(|event| matches!(event, XmlEv::Open { name, empty: false, .. } if name == "w:body"))
            .ok_or_else(|| anyhow::anyhow!("document has no body"))?;
        let body_end = element_end(&events, body);
        let mut html = String::new();
        render_blocks(&mut ctx, &events, body, body_end, &mut html, false);
        ctx.close_list(&mut html);
        Ok(Preview::Html { html })
    }

    #[derive(Clone)]
    struct Placeholder {
        kind: String,
        index: Option<String>,
        frame: Option<[i64; 4]>,
    }

    #[derive(Default)]
    struct RawShape {
        picture: bool,
        table: bool,
        placeholder: Option<(String, Option<String>)>,
        frame: Option<[i64; 4]>,
        fill: Option<String>,
        embed: Option<String>,
        paragraphs: Vec<SlideParagraph>,
    }

    struct ParsedPart {
        shapes: Vec<RawShape>,
        background: Option<String>,
    }

    fn default_size(placeholder: Option<&str>) -> f32 {
        match placeholder {
            Some("ctrTitle") => 44.0,
            Some("title") => 34.0,
            Some("subTitle") => 22.0,
            _ => 18.0,
        }
    }

    fn parse_part(events: &[XmlEv]) -> ParsedPart {
        let mut shapes: Vec<RawShape> = Vec::new();
        let mut stack: Vec<RawShape> = Vec::new();
        let mut background: Option<String> = None;
        let mut in_bg = false;
        let mut in_xfrm = false;
        let mut in_sppr = false;
        let mut in_rpr = false;
        let mut in_text = false;
        let mut in_cell = false;
        let mut cell_text = String::new();
        let mut row_cells: Vec<String> = Vec::new();
        let mut paragraph: Option<SlideParagraph> = None;
        let mut run: Option<SlideRun> = None;
        let mut fill_target_run = false;
        for event in events {
            match event {
                XmlEv::Open { name, empty, .. } => match name.as_str() {
                    "p:bg" if !empty => in_bg = true,
                    "p:sp" | "p:cxnSp" if !empty => stack.push(RawShape::default()),
                    "p:pic" if !empty => stack.push(RawShape {
                        picture: true,
                        ..RawShape::default()
                    }),
                    "p:graphicFrame" if !empty => stack.push(RawShape {
                        table: true,
                        ..RawShape::default()
                    }),
                    "p:ph" => {
                        if let Some(shape) = stack.last_mut() {
                            shape.placeholder = Some((
                                event.attr("type").unwrap_or("body").to_string(),
                                event.attr("idx").map(str::to_string),
                            ));
                        }
                    }
                    "p:spPr" if !empty => in_sppr = true,
                    "a:xfrm" | "p:xfrm" if !empty => in_xfrm = true,
                    "a:off" if in_xfrm => {
                        if let Some(shape) = stack.last_mut() {
                            let frame = shape.frame.get_or_insert([0, 0, 0, 0]);
                            frame[0] = event.attr("x").and_then(|v| v.parse().ok()).unwrap_or(0);
                            frame[1] = event.attr("y").and_then(|v| v.parse().ok()).unwrap_or(0);
                        }
                    }
                    "a:ext" if in_xfrm => {
                        if let Some(shape) = stack.last_mut() {
                            let frame = shape.frame.get_or_insert([0, 0, 0, 0]);
                            frame[2] = event.attr("cx").and_then(|v| v.parse().ok()).unwrap_or(0);
                            frame[3] = event.attr("cy").and_then(|v| v.parse().ok()).unwrap_or(0);
                        }
                    }
                    "a:srgbClr" => {
                        let color = event.attr("val").and_then(valid_hex);
                        if in_rpr && fill_target_run {
                            if let Some(run) = run.as_mut() {
                                run.color = color;
                            }
                        } else if in_bg {
                            if background.is_none() {
                                background = color;
                            }
                        } else if in_sppr {
                            if let Some(shape) = stack.last_mut() {
                                if shape.fill.is_none() {
                                    shape.fill = color;
                                }
                            }
                        }
                    }
                    "a:blip" => {
                        if let Some(shape) = stack.last_mut() {
                            shape.embed = event.attr("r:embed").map(str::to_string);
                        }
                    }
                    "a:tc" if !empty => {
                        in_cell = true;
                        cell_text.clear();
                    }
                    "a:tr" if !empty => row_cells.clear(),
                    "a:p" if !empty && !in_cell => {
                        paragraph = Some(SlideParagraph {
                            runs: Vec::new(),
                            align: None,
                            level: 0,
                            bullet: false,
                        })
                    }
                    "a:pPr" => {
                        if let Some(p) = paragraph.as_mut() {
                            p.align = match event.attr("algn") {
                                Some("ctr") => Some("center".to_string()),
                                Some("r") => Some("right".to_string()),
                                Some("just") | Some("dist") => Some("justify".to_string()),
                                _ => None,
                            };
                            p.level = event.attr("lvl").and_then(|v| v.parse().ok()).unwrap_or(0);
                        }
                    }
                    "a:buChar" | "a:buAutoNum" => {
                        if let Some(p) = paragraph.as_mut() {
                            p.bullet = true;
                        }
                    }
                    "a:r" | "a:fld" if !empty => {
                        let placeholder = stack
                            .last()
                            .and_then(|s| s.placeholder.as_ref())
                            .map(|(kind, _)| kind.as_str());
                        run = Some(SlideRun {
                            text: String::new(),
                            size: default_size(placeholder),
                            bold: false,
                            italic: false,
                            color: None,
                        });
                    }
                    "a:rPr" => {
                        if let Some(run) = run.as_mut() {
                            if let Some(size) = event.attr("sz").and_then(|v| v.parse::<f32>().ok()) {
                                run.size = size / 100.0;
                            }
                            run.bold = event.attr("b").is_some_and(|v| v == "1" || v == "true");
                            run.italic = event.attr("i").is_some_and(|v| v == "1" || v == "true");
                        }
                        if !empty {
                            in_rpr = true;
                            fill_target_run = true;
                        }
                    }
                    "a:t" if !empty => in_text = true,
                    "a:br" => {
                        if let Some(p) = paragraph.as_mut() {
                            let size = p.runs.last().map(|r| r.size).unwrap_or(18.0);
                            p.runs.push(SlideRun {
                                text: "\n".to_string(),
                                size,
                                bold: false,
                                italic: false,
                                color: None,
                            });
                        }
                    }
                    _ => {}
                },
                XmlEv::Close(name) => match name.as_str() {
                    "p:bg" => in_bg = false,
                    "p:spPr" => in_sppr = false,
                    "a:xfrm" | "p:xfrm" => in_xfrm = false,
                    "a:rPr" => {
                        in_rpr = false;
                        fill_target_run = false;
                    }
                    "a:t" => in_text = false,
                    "a:r" | "a:fld" => {
                        if let (Some(done), Some(p)) = (run.take(), paragraph.as_mut()) {
                            if !done.text.is_empty() {
                                p.runs.push(done);
                            }
                        }
                    }
                    "a:p" if !in_cell => {
                        if let (Some(done), Some(shape)) = (paragraph.take(), stack.last_mut()) {
                            shape.paragraphs.push(done);
                        }
                    }
                    "a:p" if in_cell => cell_text.push(' '),
                    "a:tc" => {
                        in_cell = false;
                        row_cells.push(cell_text.trim().to_string());
                    }
                    "a:tr" => {
                        if let Some(shape) = stack.last_mut() {
                            shape.paragraphs.push(SlideParagraph {
                                runs: vec![SlideRun {
                                    text: row_cells.join("  |  "),
                                    size: 14.0,
                                    bold: shape.paragraphs.is_empty(),
                                    italic: false,
                                    color: None,
                                }],
                                align: None,
                                level: 0,
                                bullet: false,
                            });
                        }
                    }
                    "p:sp" | "p:cxnSp" | "p:pic" | "p:graphicFrame" => {
                        if let Some(shape) = stack.pop() {
                            shapes.push(shape);
                        }
                    }
                    _ => {}
                },
                XmlEv::Text(text) => {
                    if in_text {
                        if in_cell {
                            cell_text.push_str(text);
                        } else if let Some(run) = run.as_mut() {
                            run.text.push_str(text);
                        }
                    }
                }
            }
        }
        ParsedPart { shapes, background }
    }

    fn placeholders(part: &ParsedPart) -> Vec<Placeholder> {
        part.shapes
            .iter()
            .filter_map(|shape| {
                shape.placeholder.as_ref().map(|(kind, index)| Placeholder {
                    kind: kind.clone(),
                    index: index.clone(),
                    frame: shape.frame,
                })
            })
            .collect()
    }

    fn master_kind(kind: &str) -> &str {
        match kind {
            "ctrTitle" | "title" => "title",
            "subTitle" | "body" | "obj" => "body",
            other => other,
        }
    }

    fn inherited_frame(
        kind: &str,
        index: Option<&str>,
        layout: &[Placeholder],
        master: &[Placeholder],
    ) -> Option<[i64; 4]> {
        let by_index = index.and_then(|idx| {
            layout
                .iter()
                .find(|p| p.index.as_deref() == Some(idx) && p.frame.is_some())
        });
        let by_kind = layout
            .iter()
            .find(|p| p.kind == kind && p.frame.is_some());
        by_index
            .or(by_kind)
            .and_then(|p| p.frame)
            .or_else(|| {
                master
                    .iter()
                    .find(|p| master_kind(&p.kind) == master_kind(kind) && p.frame.is_some())
                    .and_then(|p| p.frame)
            })
    }

    fn related_part(rels: &HashMap<String, Rel>, suffix: &str) -> Option<String> {
        rels.values()
            .find(|rel| !rel.external && rel.kind.ends_with(suffix))
            .map(|rel| rel.target.clone())
    }

    pub fn pptx_slides(path: &Path) -> anyhow::Result<Preview> {
        let mut package = Package::open(path)?;
        let presentation = package
            .read_string("ppt/presentation.xml")
            .ok_or_else(|| anyhow::anyhow!("missing ppt/presentation.xml"))?;
        let pres_rels = package.rels("ppt/presentation.xml");
        let mut width = 12_192_000i64;
        let mut height = 6_858_000i64;
        let mut slide_parts: Vec<String> = Vec::new();
        for event in xml_events(&presentation) {
            match name_of(&event) {
                "p:sldSz" => {
                    width = event.attr("cx").and_then(|v| v.parse().ok()).unwrap_or(width);
                    height = event.attr("cy").and_then(|v| v.parse().ok()).unwrap_or(height);
                }
                "p:sldId" => {
                    if let Some(rel) = event.attr("r:id").and_then(|id| pres_rels.get(id)) {
                        slide_parts.push(rel.target.clone());
                    }
                }
                _ => {}
            }
        }
        let mut layout_cache: HashMap<String, (Vec<Placeholder>, Vec<Placeholder>, Option<String>)> =
            HashMap::new();
        let mut slides = Vec::new();
        for (index, part) in slide_parts.iter().take(MAX_SLIDES).enumerate() {
            let Some(xml) = package.read_string(part) else {
                continue;
            };
            let rels = package.rels(part);
            let layout_part = related_part(&rels, "/slideLayout");
            let (layout_ph, master_ph, inherited_bg) = match layout_part {
                Some(layout_part) => {
                    if !layout_cache.contains_key(&layout_part) {
                        let layout_parsed = package
                            .read_string(&layout_part)
                            .map(|x| parse_part(&xml_events(&x)));
                        let layout_rels = package.rels(&layout_part);
                        let master_parsed = related_part(&layout_rels, "/slideMaster")
                            .and_then(|m| package.read_string(&m))
                            .map(|x| parse_part(&xml_events(&x)));
                        let bg = layout_parsed
                            .as_ref()
                            .and_then(|p| p.background.clone())
                            .or_else(|| master_parsed.as_ref().and_then(|p| p.background.clone()));
                        layout_cache.insert(
                            layout_part.clone(),
                            (
                                layout_parsed.as_ref().map(placeholders).unwrap_or_default(),
                                master_parsed.as_ref().map(placeholders).unwrap_or_default(),
                                bg,
                            ),
                        );
                    }
                    layout_cache.get(&layout_part).cloned().unwrap_or_default()
                }
                None => (Vec::new(), Vec::new(), None),
            };
            let parsed = parse_part(&xml_events(&xml));
            let mut elements = Vec::new();
            for shape in parsed.shapes {
                let frame = shape.frame.filter(|f| f[2] > 0 && f[3] > 0).or_else(|| {
                    shape.placeholder.as_ref().and_then(|(kind, idx)| {
                        inherited_frame(kind, idx.as_deref(), &layout_ph, &master_ph)
                    })
                });
                if shape.picture {
                    let src = shape.embed.as_deref().and_then(|id| {
                        let target = rels.get(id).filter(|r| !r.external)?.target.clone();
                        package.image_data_uri(&target)
                    });
                    elements.push(SlideElement::Image { frame, src });
                    continue;
                }
                let has_text = shape
                    .paragraphs
                    .iter()
                    .any(|p| p.runs.iter().any(|r| !r.text.trim().is_empty()));
                if has_text {
                    elements.push(SlideElement::Text {
                        frame,
                        fill: shape.fill,
                        placeholder: shape.placeholder.map(|(kind, _)| kind),
                        paragraphs: shape.paragraphs,
                    });
                } else if let (Some(frame), Some(fill), false) = (frame, shape.fill, shape.table) {
                    elements.push(SlideElement::Shape { frame, fill });
                }
            }
            slides.push(SlidePreview {
                index: index + 1,
                background: parsed.background.or(inherited_bg),
                elements,
            });
        }
        if slides.is_empty() {
            anyhow::bail!("presentation has no readable slides");
        }
        Ok(Preview::Slides {
            width,
            height,
            slides,
        })
    }
}
