// SPDX-License-Identifier: MIT
// Copyright (c) 2025-2026 SenWeaver
// Licensed under the MIT License.

use serde_json::{Map, Value};

const MAX_ISSUES_PER_LEVEL: usize = 40;
const MAX_UNKNOWN_FIELD_NOTES: usize = 10;

const MANIFEST_SILENT_KEYS: &[&str] = &[
    "version",
    "id",
    "description",
    "author",
    "date",
    "subtitle",
    "language",
    "lang",
    "comment",
    "notes",
    "created",
    "updated",
    "tags",
];
const SLIDE_SILENT_KEYS: &[&str] = &[
    "id",
    "title",
    "name",
    "comment",
    "description",
    "index",
    "order",
];
const BLOCK_SILENT_KEYS: &[&str] = &[
    "comment",
    "note",
    "notes",
    "description",
    "name",
    "label",
    "alt",
];
const FLAT_FRAME_AXES: [&[&str]; 4] = [
    &["x", "left"],
    &["y", "top"],
    &["w", "width"],
    &["h", "height"],
];

#[derive(Debug, Clone, Copy, PartialEq, Eq)]
pub enum IssueLevel {
    Blocking,
    Warning,
    Note,
}

impl IssueLevel {
    pub fn severity(self) -> &'static str {
        match self {
            IssueLevel::Blocking => "P0",
            IssueLevel::Warning => "P1",
            IssueLevel::Note => "P2",
        }
    }
}

#[derive(Debug, Clone)]
pub struct SpecIssue {
    pub level: IssueLevel,
    pub path: String,
    pub message: String,
}

#[derive(Debug, Clone)]
pub struct At<T> {
    pub value: T,
    pub path: String,
}

#[derive(Debug, Clone)]
pub struct PaletteEntry {
    pub token: String,
    pub value: String,
    pub path: String,
}

#[derive(Debug, Clone, Default)]
pub struct DeckManifest {
    pub title: Option<String>,
    pub aspect: Option<At<String>>,
    pub theme: Option<At<String>>,
    pub palette: Vec<PaletteEntry>,
    pub heading_font: Option<At<String>>,
    pub body_font: Option<At<String>>,
    pub footer: Option<String>,
    pub page_numbers: Option<bool>,
    pub transition: Option<At<String>>,
    pub slides: Vec<At<String>>,
}

#[derive(Debug, Clone, Default)]
pub struct SlideSpec {
    pub layout: Option<At<String>>,
    pub background: Option<BackgroundSpec>,
    pub blocks: Vec<BlockSpec>,
    pub block_entries: usize,
    pub blocks_malformed: bool,
    pub notes: Option<String>,
}

#[derive(Debug, Clone)]
pub struct BackgroundSpec {
    pub path: String,
    pub color: Option<At<String>>,
    pub gradient: Option<Vec<At<String>>>,
    pub angle: Option<f64>,
    pub image: Option<At<String>>,
}

#[derive(Debug, Clone)]
pub struct FrameSpec {
    pub x: f64,
    pub y: f64,
    pub w: f64,
    pub h: f64,
    pub path: String,
}

#[derive(Debug, Clone, Copy)]
pub struct PointSpec {
    pub x: f64,
    pub y: f64,
}

#[derive(Debug, Clone, Default)]
pub struct BlockSpec {
    pub path: String,
    pub index: usize,
    pub id: Option<String>,
    pub kind: Option<At<String>>,
    pub slot: Option<At<String>>,
    pub frame: Option<FrameSpec>,
    pub role: Option<String>,
    pub align: Option<At<String>>,
    pub valign: Option<At<String>>,
    pub line_spacing: Option<f64>,
    pub color: Option<At<String>>,
    pub size: Option<f64>,
    pub bold: Option<bool>,
    pub italic: Option<bool>,
    pub font: Option<String>,
    pub text: Option<String>,
    pub runs: Option<Vec<RunSpec>>,
    pub items: Option<Vec<BulletItemSpec>>,
    pub marker: Option<String>,
    pub gap: Option<f64>,
    pub src: Option<At<String>>,
    pub fit: Option<At<String>>,
    pub radius: Option<f64>,
    pub shape: Option<At<String>>,
    pub fill: Option<PaintSpec>,
    pub stroke: Option<StrokeSpec>,
    pub columns: Option<Vec<f64>>,
    pub rows: Option<Vec<Vec<String>>>,
    pub header_row: Option<bool>,
    pub from: Option<At<PointSpec>>,
    pub to: Option<At<PointSpec>>,
    pub dash: Option<At<String>>,
    pub start_arrow: Option<At<String>>,
    pub end_arrow: Option<At<String>>,
}

#[derive(Debug, Clone, Default)]
pub struct RunSpec {
    pub text: String,
    pub bold: Option<bool>,
    pub italic: Option<bool>,
    pub color: Option<At<String>>,
    pub size: Option<f64>,
    pub font: Option<String>,
}

#[derive(Debug, Clone, Default)]
pub struct BulletItemSpec {
    pub text: String,
    pub level: u8,
    pub bold: Option<bool>,
    pub color: Option<At<String>>,
    pub size: Option<f64>,
}

#[derive(Debug, Clone)]
pub struct PaintSpec {
    pub color: At<String>,
    pub alpha: Option<f64>,
}

#[derive(Debug, Clone)]
pub struct StrokeSpec {
    pub color: At<String>,
    pub width: Option<f64>,
    pub alpha: Option<f64>,
}

pub fn stage_for_aspect(aspect: Option<&str>) -> (u32, u32) {
    match aspect.map(str::trim) {
        Some("4:3") => (1440, 1080),
        _ => (1920, 1080),
    }
}

pub fn parse_manifest(root: &Value, issues: &mut Vec<SpecIssue>) -> Option<DeckManifest> {
    let mut parser = parser_for(issues);
    let manifest = parser.manifest(root);
    parser.finish();
    manifest
}

pub fn parse_slide(root: &Value, issues: &mut Vec<SpecIssue>) -> Option<SlideSpec> {
    let mut parser = parser_for(issues);
    let slide = parser.slide(root);
    parser.finish();
    slide
}

fn fold_key(key: &str) -> String {
    key.chars()
        .filter(|c| !matches!(c, '_' | '-' | ' '))
        .flat_map(char::to_lowercase)
        .collect()
}

fn child_path(parent: &str, key: &str) -> String {
    let plain = key
        .chars()
        .next()
        .is_some_and(|c| c.is_ascii_alphabetic() || c == '_')
        && key.chars().all(|c| c.is_ascii_alphanumeric() || c == '_');
    if plain {
        format!("{parent}.{key}")
    } else {
        format!("{parent}[{}]", Value::String(key.to_string()))
    }
}

fn item_path(parent: &str, index: usize) -> String {
    format!("{parent}[{index}]")
}

fn type_name(value: &Value) -> &'static str {
    match value {
        Value::Null => "null",
        Value::Bool(_) => "a boolean",
        Value::Number(_) => "a number",
        Value::String(_) => "a string",
        Value::Array(_) => "an array",
        Value::Object(_) => "an object",
    }
}

fn describe(value: &Value) -> String {
    let rendered = value.to_string();
    format!(
        "{} ({})",
        type_name(value),
        crate::util::truncate_with_ellipsis(&rendered, 48)
    )
}

fn scalar_text(value: &Value) -> Option<String> {
    match value {
        Value::String(text) => Some(text.clone()),
        Value::Number(number) => Some(number.to_string()),
        Value::Bool(flag) => Some(flag.to_string()),
        _ => None,
    }
}

fn cell_text(value: &Value) -> Option<String> {
    match value {
        Value::Null => Some(String::new()),
        Value::Object(map) => ["text", "value", "label", "content"]
            .iter()
            .find_map(|key| map.get(*key))
            .and_then(scalar_text),
        other => scalar_text(other),
    }
}

fn lenient_number(value: &Value) -> Option<f64> {
    match value {
        Value::Number(number) => number.as_f64().filter(|v| v.is_finite()),
        Value::String(text) => {
            let trimmed = text.trim();
            let digits = trimmed.strip_suffix("px").unwrap_or(trimmed).trim();
            digits.parse::<f64>().ok().filter(|v| v.is_finite())
        }
        _ => None,
    }
}

fn lenient_flag(value: &Value) -> Option<bool> {
    match value {
        Value::Bool(flag) => Some(*flag),
        Value::String(text) => match text.trim().to_ascii_lowercase().as_str() {
            "true" | "yes" | "on" | "1" => Some(true),
            "false" | "no" | "off" | "0" => Some(false),
            _ => None,
        },
        Value::Number(number) => match number.as_i64() {
            Some(0) => Some(false),
            Some(1) => Some(true),
            _ => None,
        },
        _ => None,
    }
}

fn unit_opacity(value: f64) -> f64 {
    if value > 1.0 && value <= 100.0 {
        value / 100.0
    } else {
        value
    }
}

fn looks_like_image_path(text: &str) -> bool {
    let lower = text.to_ascii_lowercase();
    lower.contains('/')
        || lower.contains('\\')
        || [
            ".png", ".jpg", ".jpeg", ".webp", ".gif", ".bmp", ".svg", ".avif",
        ]
        .iter()
        .any(|ext| lower.ends_with(ext))
}

fn slide_id_from(raw: &str) -> Option<String> {
    let mut id = raw.trim().replace('\\', "/");
    while let Some(rest) = id.strip_prefix("./") {
        id = rest.to_string();
    }
    if let Some(rest) = id.strip_prefix("slides/") {
        id = rest.to_string();
    }
    if id.len() > 5 && id.to_ascii_lowercase().ends_with(".json") {
        id.truncate(id.len() - 5);
    }
    let id = id.trim();
    let valid = !id.is_empty()
        && id != "."
        && id != ".."
        && !id
            .chars()
            .any(|c| c.is_control() || matches!(c, '/' | '<' | '>' | ':' | '"' | '|' | '?' | '*'));
    valid.then(|| id.to_string())
}

struct Fields<'a> {
    path: &'a str,
    entries: Vec<(String, &'a str, &'a Value)>,
    used: Vec<bool>,
}

impl<'a> Fields<'a> {
    fn new(map: &'a Map<String, Value>, path: &'a str) -> Self {
        let entries: Vec<(String, &'a str, &'a Value)> = map
            .iter()
            .map(|(key, value)| (fold_key(key), key.as_str(), value))
            .collect();
        let used = vec![false; entries.len()];
        Self {
            path,
            entries,
            used,
        }
    }

    fn take(&mut self, names: &[&str]) -> Option<(String, &'a Value)> {
        let mut found: Option<(String, &'a Value)> = None;
        for name in names {
            let wanted = fold_key(name);
            for (index, (folded, key, value)) in self.entries.iter().enumerate() {
                if *folded != wanted {
                    continue;
                }
                self.used[index] = true;
                if found.is_none() && !value.is_null() {
                    found = Some((child_path(self.path, key), *value));
                }
            }
        }
        found
    }

    fn has(&self, names: &[&str]) -> bool {
        names.iter().any(|name| {
            let wanted = fold_key(name);
            self.entries
                .iter()
                .any(|(folded, _, value)| *folded == wanted && !value.is_null())
        })
    }
}

enum ColumnsField {
    Widths(Vec<f64>),
    Labels(Vec<String>),
    Invalid,
}

struct Parser<'i> {
    issues: &'i mut Vec<SpecIssue>,
    blocking: usize,
    advisory: usize,
    suppressed: usize,
    unknown_notes: usize,
    unknown_suppressed: usize,
}

fn parser_for(issues: &mut Vec<SpecIssue>) -> Parser<'_> {
    Parser {
        issues,
        blocking: 0,
        advisory: 0,
        suppressed: 0,
        unknown_notes: 0,
        unknown_suppressed: 0,
    }
}

impl Parser<'_> {
    fn issue(&mut self, level: IssueLevel, path: &str, message: impl Into<String>) {
        let counter = if level == IssueLevel::Blocking {
            &mut self.blocking
        } else {
            &mut self.advisory
        };
        if *counter >= MAX_ISSUES_PER_LEVEL {
            self.suppressed += 1;
            return;
        }
        *counter += 1;
        self.issues.push(SpecIssue {
            level,
            path: path.to_string(),
            message: message.into(),
        });
    }

    fn finish(self) {
        let Parser {
            issues,
            suppressed,
            unknown_suppressed,
            ..
        } = self;
        if unknown_suppressed > 0 {
            issues.push(SpecIssue {
                level: IssueLevel::Note,
                path: "$".to_string(),
                message: format!("{unknown_suppressed} more unknown field(s) were ignored."),
            });
        }
        if suppressed > 0 {
            issues.push(SpecIssue {
                level: IssueLevel::Warning,
                path: "$".to_string(),
                message: format!(
                    "{suppressed} more issue(s) in this file are not listed — fix the reported ones first."
                ),
            });
        }
    }

    fn unknown(&mut self, fields: &Fields<'_>, silent: &[&str]) {
        for (index, (folded, key, _)) in fields.entries.iter().enumerate() {
            if fields.used[index]
                || key.starts_with('_')
                || key.starts_with('$')
                || key.starts_with("//")
                || silent.contains(&folded.as_str())
            {
                continue;
            }
            if self.unknown_notes >= MAX_UNKNOWN_FIELD_NOTES {
                self.unknown_suppressed += 1;
                continue;
            }
            self.unknown_notes += 1;
            let path = child_path(fields.path, key);
            self.issue(IssueLevel::Note, &path, "Unknown field — ignored.");
        }
    }

    fn text(&mut self, value: &Value, path: &str, level: IssueLevel) -> Option<String> {
        let text = scalar_text(value);
        if text.is_none() {
            self.issue(
                level,
                path,
                format!(
                    "Expected text (a string; numbers and booleans are converted), got {}.",
                    describe(value)
                ),
            );
        }
        text
    }

    fn lines(&mut self, value: &Value, path: &str, level: IssueLevel) -> Option<String> {
        let Value::Array(items) = value else {
            return self.text(value, path, level);
        };
        let mut lines = Vec::with_capacity(items.len());
        for (index, item) in items.iter().enumerate() {
            if item.is_null() {
                continue;
            }
            match scalar_text(item) {
                Some(line) => lines.push(line),
                None => {
                    self.issue(
                        level,
                        &item_path(path, index),
                        format!("Expected a line of text, got {}.", describe(item)),
                    );
                    return None;
                }
            }
        }
        Some(lines.join("\n"))
    }

    fn word(&mut self, value: &Value, path: &str) -> Option<String> {
        self.text(value, path, IssueLevel::Warning)
            .map(|text| text.trim().to_string())
            .filter(|text| !text.is_empty())
    }

    fn opt_word(&mut self, found: Option<(String, &Value)>) -> Option<String> {
        let (path, value) = found?;
        self.word(value, &path)
    }

    fn located_word(&mut self, found: Option<(String, &Value)>) -> Option<At<String>> {
        let (path, value) = found?;
        self.word(value, &path).map(|value| At { value, path })
    }

    fn number(&mut self, value: &Value, path: &str, level: IssueLevel) -> Option<f64> {
        let number = lenient_number(value);
        if number.is_none() {
            let consequence = if level == IssueLevel::Blocking {
                ""
            } else {
                " — ignored, the default is used"
            };
            self.issue(
                level,
                path,
                format!("Expected a number, got {}{consequence}.", describe(value)),
            );
        }
        number
    }

    fn opt_number(&mut self, found: Option<(String, &Value)>) -> Option<f64> {
        let (path, value) = found?;
        self.number(value, &path, IssueLevel::Warning)
    }

    fn flag(&mut self, value: &Value, path: &str) -> Option<bool> {
        let flag = lenient_flag(value);
        if flag.is_none() {
            self.issue(
                IssueLevel::Warning,
                path,
                format!(
                    "Expected true or false, got {} — ignored, the default is used.",
                    describe(value)
                ),
            );
        }
        flag
    }

    fn opt_flag(&mut self, found: Option<(String, &Value)>) -> Option<bool> {
        let (path, value) = found?;
        self.flag(value, &path)
    }

    fn manifest(&mut self, root: &Value) -> Option<DeckManifest> {
        let Some(map) = root.as_object() else {
            self.issue(
                IssueLevel::Blocking,
                "$",
                format!("deck.json must be a JSON object, got {}.", describe(root)),
            );
            return None;
        };
        let mut fields = Fields::new(map, "$");
        let mut manifest = DeckManifest {
            title: self.opt_word(fields.take(&["title", "name"])),
            aspect: self.located_word(fields.take(&["aspect", "aspectRatio", "ratio"])),
            theme: self.located_word(fields.take(&["theme", "themeId", "style"])),
            footer: self.opt_word(fields.take(&["footer", "footerText"])),
            page_numbers: self.opt_flag(fields.take(&[
                "pageNumbers",
                "showPageNumbers",
                "pageNumber",
            ])),
            transition: self.located_word(fields.take(&["transition", "transitions"])),
            ..DeckManifest::default()
        };
        if let Some((path, value)) = fields.take(&["palette", "colors"]) {
            self.palette(value, &path, &mut manifest.palette);
        }
        if let Some((path, value)) = fields.take(&["fonts", "font"]) {
            self.fonts(value, &path, &mut manifest);
        }
        match fields.take(&["slides"]) {
            Some((path, Value::Array(entries))) => {
                for (index, entry) in entries.iter().enumerate() {
                    let entry_path = item_path(&path, index);
                    let raw = match entry {
                        Value::Object(entry_map) => Fields::new(entry_map, &entry_path)
                            .take(&["id", "file", "path", "slide"])
                            .and_then(|(_, value)| scalar_text(value)),
                        other => scalar_text(other),
                    };
                    match raw.as_deref().and_then(slide_id_from) {
                        Some(id) => manifest.slides.push(At {
                            value: id,
                            path: entry_path,
                        }),
                        None => self.issue(
                            IssueLevel::Blocking,
                            &entry_path,
                            format!(
                                "Expected a slide id such as \"01-cover\" (the file name under slides/ without .json), got {}.",
                                describe(entry)
                            ),
                        ),
                    }
                }
            }
            Some((path, other)) => self.issue(
                IssueLevel::Blocking,
                &path,
                format!(
                    "`slides` must be an array of slide ids in presentation order, got {}.",
                    describe(other)
                ),
            ),
            None => {}
        }
        self.unknown(&fields, MANIFEST_SILENT_KEYS);
        Some(manifest)
    }

    fn palette(&mut self, value: &Value, path: &str, out: &mut Vec<PaletteEntry>) {
        let Value::Object(map) = value else {
            self.issue(
                IssueLevel::Warning,
                path,
                format!(
                    "`palette` must be an object mapping palette tokens to hex colors, got {} — ignored.",
                    describe(value)
                ),
            );
            return;
        };
        for (token, raw) in map {
            if raw.is_null() {
                continue;
            }
            let entry_path = child_path(path, token);
            match raw.as_str() {
                Some(text) => out.push(PaletteEntry {
                    token: token.clone(),
                    value: text.trim().to_string(),
                    path: entry_path,
                }),
                None => self.issue(
                    IssueLevel::Warning,
                    &entry_path,
                    format!(
                        "Expected a hex color string such as \"#FF6A00\", got {} — ignored.",
                        describe(raw)
                    ),
                ),
            }
        }
    }

    fn fonts(&mut self, value: &Value, path: &str, manifest: &mut DeckManifest) {
        match value {
            Value::Object(map) => {
                let mut fields = Fields::new(map, path);
                manifest.heading_font =
                    self.located_word(fields.take(&["heading", "headings", "title", "display"]));
                manifest.body_font =
                    self.located_word(fields.take(&["body", "text", "paragraph"]));
                self.unknown(&fields, &[]);
            }
            Value::String(name) if !name.trim().is_empty() => {
                let font = At {
                    value: name.trim().to_string(),
                    path: path.to_string(),
                };
                manifest.heading_font = Some(font.clone());
                manifest.body_font = Some(font);
            }
            other => self.issue(
                IssueLevel::Warning,
                path,
                format!(
                    "`fonts` must be an object such as {{\"heading\": \"Font Name\", \"body\": \"Font Name\"}}, got {} — ignored.",
                    describe(other)
                ),
            ),
        }
    }

    fn slide(&mut self, root: &Value) -> Option<SlideSpec> {
        let Some(map) = root.as_object() else {
            self.issue(
                IssueLevel::Blocking,
                "$",
                format!(
                    "A slide file must be a JSON object with `layout` and `blocks`, got {}.",
                    describe(root)
                ),
            );
            return None;
        };
        let mut fields = Fields::new(map, "$");
        let mut slide = SlideSpec {
            layout: self.located_word(fields.take(&["layout"])),
            ..SlideSpec::default()
        };
        if let Some((path, value)) = fields.take(&["background", "bg"]) {
            slide.background = self.background(value, &path);
        }
        if let Some((path, value)) = fields.take(&["notes", "speakerNotes", "note"]) {
            slide.notes = self
                .lines(value, &path, IssueLevel::Warning)
                .map(|text| text.trim().to_string())
                .filter(|text| !text.is_empty());
        }
        match fields.take(&["blocks"]) {
            Some((path, Value::Array(entries))) => {
                slide.block_entries = entries.len();
                for (index, entry) in entries.iter().enumerate() {
                    if let Some(block) = self.block(entry, item_path(&path, index), index) {
                        slide.blocks.push(block);
                    }
                }
            }
            Some((path, other)) => {
                slide.blocks_malformed = true;
                self.issue(
                    IssueLevel::Blocking,
                    &path,
                    format!(
                        "`blocks` must be an array of block objects, got {}.",
                        describe(other)
                    ),
                );
            }
            None => {}
        }
        self.unknown(&fields, SLIDE_SILENT_KEYS);
        Some(slide)
    }

    fn background(&mut self, value: &Value, path: &str) -> Option<BackgroundSpec> {
        let mut background = BackgroundSpec {
            path: path.to_string(),
            color: None,
            gradient: None,
            angle: None,
            image: None,
        };
        match value {
            Value::Object(map) => {
                let mut fields = Fields::new(map, path);
                background.color = self.located_word(fields.take(&["color", "fill"]));
                background.image = self.located_word(fields.take(&["image", "src", "url"]));
                background.angle = self.opt_number(fields.take(&["angle"]));
                if let Some((gradient_path, gradient)) = fields.take(&["gradient", "colors"]) {
                    self.gradient(gradient, &gradient_path, &mut background);
                }
                self.unknown(&fields, &[]);
            }
            Value::String(text) if !text.trim().is_empty() => {
                let located = At {
                    value: text.trim().to_string(),
                    path: path.to_string(),
                };
                if looks_like_image_path(&located.value) {
                    background.image = Some(located);
                } else {
                    background.color = Some(located);
                }
            }
            other => {
                self.issue(
                    IssueLevel::Warning,
                    path,
                    format!(
                        "`background` must be an object such as {{\"color\": \"surface\"}}, {{\"gradient\": [\"#from\", \"#to\"]}} or {{\"image\": \"assets/x.png\"}}, got {} — using the theme background.",
                        describe(other)
                    ),
                );
                return None;
            }
        }
        Some(background)
    }

    fn gradient(&mut self, value: &Value, path: &str, background: &mut BackgroundSpec) {
        match value {
            Value::Array(stops) => {
                let mut colors = Vec::with_capacity(stops.len());
                for (index, stop) in stops.iter().enumerate() {
                    let stop_path = item_path(path, index);
                    let text = match stop {
                        Value::Object(stop_map) => Fields::new(stop_map, &stop_path)
                            .take(&["color"])
                            .and_then(|(_, value)| scalar_text(value)),
                        other => scalar_text(other),
                    };
                    match text
                        .map(|text| text.trim().to_string())
                        .filter(|text| !text.is_empty())
                    {
                        Some(color) => colors.push(At {
                            value: color,
                            path: stop_path,
                        }),
                        None => self.issue(
                            IssueLevel::Warning,
                            &stop_path,
                            format!(
                                "Expected a gradient color (palette token or hex), got {} — ignored.",
                                describe(stop)
                            ),
                        ),
                    }
                }
                background.gradient = Some(colors);
            }
            Value::Object(map) => {
                let mut fields = Fields::new(map, path);
                let from = self.located_word(fields.take(&["from", "start"]));
                let to = self.located_word(fields.take(&["to", "end"]));
                if background.angle.is_none() {
                    background.angle = self.opt_number(fields.take(&["angle"]));
                }
                self.unknown(&fields, &["angle"]);
                match (from, to) {
                    (Some(from), Some(to)) => background.gradient = Some(vec![from, to]),
                    _ => self.issue(
                        IssueLevel::Warning,
                        path,
                        "A gradient needs two colors: [\"#from\", \"#to\"] — ignored.",
                    ),
                }
            }
            other => self.issue(
                IssueLevel::Warning,
                path,
                format!(
                    "`gradient` must be an array of two colors, got {} — ignored.",
                    describe(other)
                ),
            ),
        }
    }

    fn block(&mut self, value: &Value, path: String, index: usize) -> Option<BlockSpec> {
        let Some(map) = value.as_object() else {
            self.issue(
                IssueLevel::Blocking,
                &path,
                format!("Each block must be a JSON object, got {}.", describe(value)),
            );
            return None;
        };
        let mut fields = Fields::new(map, &path);
        let mut usable = true;
        let mut block = BlockSpec {
            path: path.clone(),
            index,
            id: self.opt_word(fields.take(&["id"])),
            kind: self.located_word(fields.take(&["type", "kind"])),
            slot: self.located_word(fields.take(&["slot"])),
            ..BlockSpec::default()
        };
        match fields.take(&["frame", "rect", "bounds", "box"]) {
            Some((frame_path, frame)) => match self.frame(frame, &frame_path) {
                Some(frame) => block.frame = Some(frame),
                None => usable = false,
            },
            None => match self.flat_frame(&mut fields, &path) {
                Ok(frame) => block.frame = frame,
                Err(()) => usable = false,
            },
        }
        block.role = self.opt_word(fields.take(&["role"]));
        block.align = self.located_word(fields.take(&["align", "textAlign", "halign"]));
        block.valign = self.located_word(fields.take(&["valign", "verticalAlign"]));
        block.line_spacing = self.opt_number(fields.take(&["lineSpacing", "lineHeight"]));
        block.color = self.located_word(fields.take(&["color", "textColor", "colour"]));
        block.size = self.opt_number(fields.take(&["size", "fontSize"]));
        block.bold = self.opt_flag(fields.take(&["bold"]));
        block.italic = self.opt_flag(fields.take(&["italic"]));
        block.font = self.opt_word(fields.take(&["font", "fontFamily"]));
        if let Some((text_path, text)) = fields.take(&["text", "content"]) {
            match self.lines(text, &text_path, IssueLevel::Blocking) {
                Some(text) => block.text = Some(text),
                None => usable = false,
            }
        }
        if let Some((runs_path, runs)) = fields.take(&["runs"]) {
            match self.runs(runs, &runs_path) {
                Some(runs) => block.runs = Some(runs),
                None => usable = false,
            }
        }
        if let Some((items_path, items)) = fields.take(&["items", "bullets", "points"]) {
            match self.items(items, &items_path) {
                Some(items) => block.items = Some(items),
                None => usable = false,
            }
        }
        block.marker = self.opt_word(fields.take(&["marker", "bullet"]));
        block.gap = self.opt_number(fields.take(&["gap"]));
        block.src =
            self.located_word(fields.take(&["src", "image", "path", "url", "source", "file"]));
        block.fit = self.located_word(fields.take(&["fit", "objectFit"]));
        block.radius =
            self.opt_number(fields.take(&["radius", "cornerRadius", "borderRadius"]));
        block.shape = self.located_word(fields.take(&["shape"]));
        if let Some((fill_path, fill)) = fields.take(&["fill", "background"]) {
            block.fill = self.paint(fill, &fill_path);
        }
        if let Some((stroke_path, stroke)) = fields.take(&["stroke", "border", "outline"]) {
            let (stroke, dash) = self.stroke(stroke, &stroke_path);
            block.stroke = stroke;
            block.dash = dash;
        }
        let block_dash = self.located_word(fields.take(&["dash", "dashStyle", "lineStyle"]));
        if block.dash.is_none() {
            block.dash = block_dash;
        }
        if !self.table_fields(&mut fields, &mut block) {
            usable = false;
        }
        if !self.line_fields(&mut fields, &mut block) {
            usable = false;
        }
        self.unknown(&fields, BLOCK_SILENT_KEYS);
        usable.then_some(block)
    }

    fn table_fields(&mut self, fields: &mut Fields<'_>, block: &mut BlockSpec) -> bool {
        let mut usable = true;
        let mut header_labels: Option<Vec<String>> = None;
        if let Some((columns_path, columns)) =
            fields.take(&["columns", "colWidths", "columnWidths", "widths"])
        {
            match self.columns(columns, &columns_path) {
                ColumnsField::Widths(widths) => block.columns = Some(widths),
                ColumnsField::Labels(labels) => header_labels = Some(labels),
                ColumnsField::Invalid => {}
            }
        }
        block.header_row = self.opt_flag(fields.take(&["headerRow", "hasHeader"]));
        if let Some((header_path, header)) = fields.take(&["header", "headers"]) {
            match header {
                Value::Array(labels) => {
                    if header_labels.is_none() {
                        header_labels = Some(
                            labels
                                .iter()
                                .map(|label| cell_text(label).unwrap_or_default())
                                .collect(),
                        );
                    }
                }
                other => {
                    let flag = self.flag(other, &header_path);
                    if block.header_row.is_none() {
                        block.header_row = flag;
                    }
                }
            }
        }
        if let Some((rows_path, rows)) = fields.take(&["rows", "data", "cells"]) {
            match self.rows(rows, &rows_path) {
                Some(rows) => block.rows = Some(rows),
                None => usable = false,
            }
        }
        if let Some(labels) = header_labels.filter(|labels| !labels.is_empty()) {
            block.rows.get_or_insert_with(Vec::new).insert(0, labels);
            if block.header_row.is_none() {
                block.header_row = Some(true);
            }
        }
        usable
    }

    fn line_fields(&mut self, fields: &mut Fields<'_>, block: &mut BlockSpec) -> bool {
        let mut usable = true;
        if let Some((point_path, point)) = fields.take(&["from"]) {
            match self.point(point, &point_path) {
                Some(value) => {
                    block.from = Some(At {
                        value,
                        path: point_path,
                    });
                }
                None => usable = false,
            }
        }
        if let Some((point_path, point)) = fields.take(&["to"]) {
            match self.point(point, &point_path) {
                Some(value) => {
                    block.to = Some(At {
                        value,
                        path: point_path,
                    });
                }
                None => usable = false,
            }
        }
        block.start_arrow =
            self.located_word(fields.take(&["startArrow", "arrowStart", "headStart"]));
        block.end_arrow = self.located_word(fields.take(&["endArrow", "arrowEnd", "headEnd"]));
        let shorthand =
            self.located_word(fields.take(&["arrow", "arrows", "arrowhead", "arrowheads"]));
        if let Some(arrow) = shorthand {
            let (at_start, at_end) = match fold_key(&arrow.value).as_str() {
                "end" | "true" | "yes" | "forward" => (false, true),
                "start" | "backward" => (true, false),
                "both" | "double" => (true, true),
                "none" | "false" | "no" => (false, false),
                _ => {
                    self.issue(
                        IssueLevel::Warning,
                        &arrow.path,
                        format!(
                            "Unknown `arrow` value `{}` — use \"end\", \"start\", \"both\" or \"none\"; no arrow heads are drawn.",
                            arrow.value
                        ),
                    );
                    (false, false)
                }
            };
            if at_start && block.start_arrow.is_none() {
                block.start_arrow = Some(At {
                    value: "triangle".to_string(),
                    path: arrow.path.clone(),
                });
            }
            if at_end && block.end_arrow.is_none() {
                block.end_arrow = Some(At {
                    value: "triangle".to_string(),
                    path: arrow.path,
                });
            }
        }
        usable
    }

    fn frame(&mut self, value: &Value, path: &str) -> Option<FrameSpec> {
        match value {
            Value::Object(map) => {
                let mut fields = Fields::new(map, path);
                let x = self.coordinate(&mut fields, &["x", "left"], "x");
                let y = self.coordinate(&mut fields, &["y", "top"], "y");
                let w = self.coordinate(&mut fields, &["w", "width"], "w");
                let h = self.coordinate(&mut fields, &["h", "height"], "h");
                self.unknown(&fields, &[]);
                Some(FrameSpec {
                    x: x?,
                    y: y?,
                    w: w?,
                    h: h?,
                    path: path.to_string(),
                })
            }
            Value::Array(items) if items.len() == 4 => {
                let mut values = [0.0_f64; 4];
                for (index, item) in items.iter().enumerate() {
                    values[index] =
                        self.number(item, &item_path(path, index), IssueLevel::Blocking)?;
                }
                Some(FrameSpec {
                    x: values[0],
                    y: values[1],
                    w: values[2],
                    h: values[3],
                    path: path.to_string(),
                })
            }
            other => {
                self.issue(
                    IssueLevel::Blocking,
                    path,
                    format!(
                        "`frame` must be an object {{\"x\", \"y\", \"w\", \"h\"}} in stage pixels, got {}.",
                        describe(other)
                    ),
                );
                None
            }
        }
    }

    fn coordinate(&mut self, fields: &mut Fields<'_>, names: &[&str], label: &str) -> Option<f64> {
        match fields.take(names) {
            Some((field_path, value)) => self.number(value, &field_path, IssueLevel::Blocking),
            None => {
                let path = fields.path.to_string();
                self.issue(
                    IssueLevel::Blocking,
                    &path,
                    format!("`{label}` is missing — it must be a number in stage pixels."),
                );
                None
            }
        }
    }

    fn flat_frame(
        &mut self,
        fields: &mut Fields<'_>,
        path: &str,
    ) -> Result<Option<FrameSpec>, ()> {
        if !FLAT_FRAME_AXES.iter().all(|names| fields.has(names)) {
            return Ok(None);
        }
        let mut values = [0.0_f64; 4];
        let mut complete = true;
        for (slot, names) in values.iter_mut().zip(FLAT_FRAME_AXES) {
            let Some((field_path, value)) = fields.take(names) else {
                complete = false;
                continue;
            };
            match self.number(value, &field_path, IssueLevel::Blocking) {
                Some(number) => *slot = number,
                None => complete = false,
            }
        }
        if !complete {
            return Err(());
        }
        Ok(Some(FrameSpec {
            x: values[0],
            y: values[1],
            w: values[2],
            h: values[3],
            path: path.to_string(),
        }))
    }

    fn point(&mut self, value: &Value, path: &str) -> Option<PointSpec> {
        match value {
            Value::Object(map) => {
                let mut fields = Fields::new(map, path);
                let x = self.coordinate(&mut fields, &["x", "left"], "x");
                let y = self.coordinate(&mut fields, &["y", "top"], "y");
                self.unknown(&fields, &[]);
                Some(PointSpec { x: x?, y: y? })
            }
            Value::Array(items) if items.len() == 2 => {
                let x = self.number(&items[0], &item_path(path, 0), IssueLevel::Blocking);
                let y = self.number(&items[1], &item_path(path, 1), IssueLevel::Blocking);
                Some(PointSpec { x: x?, y: y? })
            }
            other => {
                self.issue(
                    IssueLevel::Blocking,
                    path,
                    format!(
                        "Expected a point {{\"x\", \"y\"}} (or [x, y]) in stage pixels, got {}.",
                        describe(other)
                    ),
                );
                None
            }
        }
    }

    fn paint(&mut self, value: &Value, path: &str) -> Option<PaintSpec> {
        match value {
            Value::Object(map) => {
                let mut fields = Fields::new(map, path);
                let color = self.located_word(fields.take(&["color", "colour", "fill"]));
                let alpha = self
                    .opt_number(fields.take(&["alpha", "opacity"]))
                    .map(unit_opacity);
                self.unknown(&fields, &[]);
                if color.is_none() {
                    self.issue(
                        IssueLevel::Warning,
                        path,
                        "`fill` needs a `color` (palette token or hex) — ignored.",
                    );
                }
                color.map(|color| PaintSpec { color, alpha })
            }
            Value::String(text) if !text.trim().is_empty() => Some(PaintSpec {
                color: At {
                    value: text.trim().to_string(),
                    path: path.to_string(),
                },
                alpha: None,
            }),
            other => {
                self.issue(
                    IssueLevel::Warning,
                    path,
                    format!(
                        "`fill` must be an object such as {{\"color\": \"surface\", \"alpha\": 0.9}}, got {} — ignored.",
                        describe(other)
                    ),
                );
                None
            }
        }
    }

    fn stroke(&mut self, value: &Value, path: &str) -> (Option<StrokeSpec>, Option<At<String>>) {
        match value {
            Value::Object(map) => {
                let mut fields = Fields::new(map, path);
                let color = self.located_word(fields.take(&["color", "colour", "stroke"]));
                let width =
                    self.opt_number(fields.take(&["width", "w", "weight", "thickness"]));
                let alpha = self
                    .opt_number(fields.take(&["alpha", "opacity"]))
                    .map(unit_opacity);
                let dash = self.located_word(fields.take(&["dash", "style", "dashStyle"]));
                self.unknown(&fields, &[]);
                if color.is_none() {
                    self.issue(
                        IssueLevel::Warning,
                        path,
                        "`stroke` needs a `color` (palette token or hex) — ignored.",
                    );
                }
                (
                    color.map(|color| StrokeSpec {
                        color,
                        width,
                        alpha,
                    }),
                    dash,
                )
            }
            Value::String(text) if !text.trim().is_empty() => (
                Some(StrokeSpec {
                    color: At {
                        value: text.trim().to_string(),
                        path: path.to_string(),
                    },
                    width: None,
                    alpha: None,
                }),
                None,
            ),
            other => {
                self.issue(
                    IssueLevel::Warning,
                    path,
                    format!(
                        "`stroke` must be an object such as {{\"color\": \"hairline\", \"width\": 1}}, got {} — ignored.",
                        describe(other)
                    ),
                );
                (None, None)
            }
        }
    }

    fn columns(&mut self, value: &Value, path: &str) -> ColumnsField {
        let Value::Array(items) = value else {
            self.issue(
                IssueLevel::Warning,
                path,
                format!(
                    "`columns` must be an array of relative column widths such as [2, 1, 1], got {} — using equal widths.",
                    describe(value)
                ),
            );
            return ColumnsField::Invalid;
        };
        let widths: Vec<f64> = items.iter().filter_map(lenient_number).collect();
        if widths.len() == items.len() {
            return ColumnsField::Widths(widths);
        }
        let labels: Vec<String> = items.iter().filter_map(scalar_text).collect();
        if labels.len() == items.len() {
            self.issue(
                IssueLevel::Note,
                path,
                "`columns` holds header labels here, so they were used as the first table row; `columns` is meant for relative column widths such as [2, 1, 1].",
            );
            return ColumnsField::Labels(labels);
        }
        self.issue(
            IssueLevel::Warning,
            path,
            "`columns` must contain only numbers (relative column widths) — using equal widths.",
        );
        ColumnsField::Invalid
    }

    fn rows(&mut self, value: &Value, path: &str) -> Option<Vec<Vec<String>>> {
        let Value::Array(entries) = value else {
            self.issue(
                IssueLevel::Blocking,
                path,
                format!(
                    "`rows` must be an array of rows, each row an array of cells, got {}.",
                    describe(value)
                ),
            );
            return None;
        };
        let mut rows = Vec::with_capacity(entries.len());
        let mut valid = true;
        for (row_index, entry) in entries.iter().enumerate() {
            let row_path = item_path(path, row_index);
            let Value::Array(cells) = entry else {
                valid = false;
                self.issue(
                    IssueLevel::Blocking,
                    &row_path,
                    format!(
                        "Each table row must be an array of cells, got {}.",
                        describe(entry)
                    ),
                );
                continue;
            };
            let mut row = Vec::with_capacity(cells.len());
            for (cell_index, cell) in cells.iter().enumerate() {
                match cell_text(cell) {
                    Some(text) => row.push(text),
                    None => {
                        valid = false;
                        row.push(String::new());
                        self.issue(
                            IssueLevel::Blocking,
                            &item_path(&row_path, cell_index),
                            format!(
                                "A table cell must be text, a number or a boolean, got {}.",
                                describe(cell)
                            ),
                        );
                    }
                }
            }
            rows.push(row);
        }
        valid.then_some(rows)
    }

    fn runs(&mut self, value: &Value, path: &str) -> Option<Vec<RunSpec>> {
        let Value::Array(entries) = value else {
            self.issue(
                IssueLevel::Blocking,
                path,
                format!(
                    "`runs` must be an array of {{\"text\": …}} runs, got {}.",
                    describe(value)
                ),
            );
            return None;
        };
        let mut runs = Vec::with_capacity(entries.len());
        for (index, entry) in entries.iter().enumerate() {
            let run_path = item_path(path, index);
            match entry {
                Value::Null => {}
                Value::Object(map) => {
                    let mut fields = Fields::new(map, &run_path);
                    let text = match fields.take(&["text", "content"]) {
                        Some((text_path, text)) => {
                            self.text(text, &text_path, IssueLevel::Warning)
                        }
                        None => {
                            self.issue(
                                IssueLevel::Warning,
                                &run_path,
                                "This run has no `text` — skipped.",
                            );
                            None
                        }
                    };
                    let run = RunSpec {
                        text: text.clone().unwrap_or_default(),
                        bold: self.opt_flag(fields.take(&["bold"])),
                        italic: self.opt_flag(fields.take(&["italic"])),
                        color: self.located_word(fields.take(&["color", "colour"])),
                        size: self.opt_number(fields.take(&["size", "fontSize"])),
                        font: self.opt_word(fields.take(&["font", "fontFamily"])),
                    };
                    self.unknown(&fields, &[]);
                    if text.is_some() {
                        runs.push(run);
                    }
                }
                other => match scalar_text(other) {
                    Some(text) => runs.push(RunSpec {
                        text,
                        ..RunSpec::default()
                    }),
                    None => {
                        self.issue(
                            IssueLevel::Blocking,
                            &run_path,
                            format!(
                                "A run must be an object {{\"text\": …}} or plain text, got {}.",
                                describe(other)
                            ),
                        );
                        return None;
                    }
                },
            }
        }
        Some(runs)
    }

    fn items(&mut self, value: &Value, path: &str) -> Option<Vec<BulletItemSpec>> {
        let Value::Array(entries) = value else {
            self.issue(
                IssueLevel::Blocking,
                path,
                format!(
                    "`items` must be an array of bullet points (text or {{\"text\": …, \"level\": 1}}), got {}.",
                    describe(value)
                ),
            );
            return None;
        };
        let mut items = Vec::with_capacity(entries.len());
        self.collect_items(entries, path, 0, &mut items);
        Some(items)
    }

    fn collect_items(
        &mut self,
        entries: &[Value],
        path: &str,
        level: u8,
        out: &mut Vec<BulletItemSpec>,
    ) {
        for (index, entry) in entries.iter().enumerate() {
            let entry_path = item_path(path, index);
            match entry {
                Value::Null => {}
                Value::Array(nested) => {
                    self.collect_items(nested, &entry_path, (level + 1).min(2), out);
                }
                Value::Object(map) => {
                    let mut fields = Fields::new(map, &entry_path);
                    let text = match fields.take(&["text", "content", "title"]) {
                        Some((text_path, text)) => {
                            self.text(text, &text_path, IssueLevel::Warning)
                        }
                        None => {
                            self.issue(
                                IssueLevel::Warning,
                                &entry_path,
                                "This bullet item has no `text` — skipped.",
                            );
                            None
                        }
                    };
                    let item = BulletItemSpec {
                        text: text.clone().unwrap_or_default(),
                        level: self
                            .opt_number(fields.take(&["level", "indent"]))
                            .map_or(level, |value| value.clamp(0.0, 2.0).round() as u8),
                        bold: self.opt_flag(fields.take(&["bold"])),
                        color: self.located_word(fields.take(&["color", "colour"])),
                        size: self.opt_number(fields.take(&["size", "fontSize"])),
                    };
                    self.unknown(&fields, &[]);
                    if text.is_some() {
                        out.push(item);
                    }
                }
                other => {
                    if let Some(text) = scalar_text(other) {
                        out.push(BulletItemSpec {
                            text,
                            level,
                            ..BulletItemSpec::default()
                        });
                    }
                }
            }
        }
    }
}
