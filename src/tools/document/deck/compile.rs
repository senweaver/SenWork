// SPDX-License-Identifier: MIT
// Copyright (c) 2025-2026 SenWeaver
// Licensed under the MIT License.

use std::collections::{BTreeMap, HashMap, HashSet};
use std::path::{Path, PathBuf};
use std::sync::{Arc, Mutex, OnceLock, PoisonError};

use serde_json::Value;

use super::pptx::{self, MediaLibrary};
use super::render::{
    arrow_head_size, dash_pattern, RenderBackground, RenderBlock, RenderDeck, RenderFonts,
    RenderImageBlock, RenderLine, RenderPaint, RenderParagraph, RenderRun, RenderShapeBlock,
    RenderSlide, RenderStroke, RenderTableBlock, RenderTextBlock, TABLE_ROW_FILL_ALPHA,
};
use super::spec::{
    self, stage_for_aspect, At, BlockSpec, BulletItemSpec, DeckManifest, PointSpec, RunSpec,
    SlideSpec, SpecIssue,
};
use super::theme::{self, role_preset, DeckTheme, FontKind, LayoutSlot};

pub const MANIFEST_FILE: &str = "deck.json";
pub const SLIDES_DIR: &str = "slides";
pub const RENDER_FILE: &str = "render.json";
pub const PPTX_FILE: &str = "deck.pptx";
pub const REPORT_FILE: &str = "compile-report.json";

const BLOCKING: &str = "P0";
const WARNING: &str = "P1";
const NOTE: &str = "P2";

const GENERIC_FONT_FAMILIES: &[&str] = &[
    "serif",
    "sans-serif",
    "monospace",
    "cursive",
    "fantasy",
    "system-ui",
    "ui-serif",
    "ui-sans-serif",
    "ui-monospace",
    "ui-rounded",
    "inherit",
    "initial",
    "unset",
];

#[derive(Debug, Clone)]
pub struct CompileFinding {
    pub severity: &'static str,
    pub location: String,
    pub message: String,
}

#[derive(Debug, Default)]
pub struct CompileOutcome {
    pub findings: Vec<CompileFinding>,
    pub slide_count: usize,
    pub declared_slides: usize,
    pub pending_slides: Vec<String>,
    pub render_written: bool,
    pub pptx_written: bool,
    pub blocked: bool,
    pub pptx_path: Option<PathBuf>,
}

fn severity_rank(severity: &str) -> u8 {
    match severity {
        BLOCKING => 0,
        WARNING => 1,
        _ => 2,
    }
}

fn locate(file: &str, path: &str) -> String {
    if path.is_empty() || path == "$" {
        file.to_string()
    } else {
        format!("{file} → {path}")
    }
}

fn shown_path(path: &Path) -> String {
    crate::util::strip_verbatim_prefix(path.to_path_buf())
        .display()
        .to_string()
}

impl CompileOutcome {
    fn push(
        &mut self,
        severity: &'static str,
        location: impl Into<String>,
        message: impl Into<String>,
    ) {
        self.findings.push(CompileFinding {
            severity,
            location: location.into(),
            message: message.into(),
        });
    }

    fn absorb(&mut self, file: &str, issues: Vec<SpecIssue>) {
        for issue in issues {
            self.push(
                issue.level.severity(),
                locate(file, &issue.path),
                issue.message,
            );
        }
    }

    fn seal(&mut self) {
        if self.blocked {
            self.findings.insert(
                0,
                CompileFinding {
                    severity: BLOCKING,
                    location: RENDER_FILE.to_string(),
                    message: format!(
                        "Compile blocked: no `{RENDER_FILE}` could be produced, so the canvas cannot display this deck and `{PPTX_FILE}` was not updated. Fix the other P0 findings, then compile again."
                    ),
                },
            );
        }
        self.findings
            .sort_by_key(|finding| severity_rank(finding.severity));
    }

    pub fn count(&self, severity: &str) -> usize {
        self.findings
            .iter()
            .filter(|f| f.severity == severity)
            .count()
    }

    pub fn format_report(&self, deck_rel: &str) -> String {
        let p0 = self.count(BLOCKING);
        let p1 = self.count(WARNING);
        let p2 = self.count(NOTE);
        let mut out = format!(
            "Deck compile — {deck_rel}\nSlides compiled: {} of {} · P0: {p0} · P1: {p1} · P2: {p2}\n",
            self.slide_count, self.declared_slides
        );
        if self.blocked {
            out.push_str(&format!(
                "Result: BLOCKED — no `{RENDER_FILE}` could be produced, so the canvas cannot show this deck; `{PPTX_FILE}` was not updated.\n"
            ));
        } else if !self.render_written {
            out.push_str(&format!(
                "Result: no outputs yet — `{RENDER_FILE}` and `{PPTX_FILE}` are written once at least one slide file listed in deck.json exists.\n"
            ));
        } else if let Some(pptx) = self.pptx_path.as_ref() {
            out.push_str(&format!(
                "Outputs written: `{RENDER_FILE}` (canvas preview) and `{}` (final PPTX file).\n",
                shown_path(pptx)
            ));
        } else {
            out.push_str(&format!(
                "Outputs: `{RENDER_FILE}` (canvas preview) is up to date, but `{PPTX_FILE}` was NOT updated — see the `{PPTX_FILE}` finding below.\n"
            ));
        }
        if !self.pending_slides.is_empty() {
            out.push_str(&format!(
                "Slides listed in deck.json but not written yet: {}.\n",
                self.pending_slides.join(", ")
            ));
        }
        for f in &self.findings {
            out.push_str(&format!("\n[{}] {}: {}", f.severity, f.location, f.message));
        }
        if p0 > 0 {
            out.push_str(
                "\n\nFix every P0 finding (and write every pending slide file), then call `deck_compile` again until the deck is clean.",
            );
        } else if !self.pending_slides.is_empty() {
            out.push_str("\n\nWrite the pending slide files, then call `deck_compile` again.");
        } else if !self.pptx_written {
            out.push_str(&format!(
                "\n\nThe spec has no blocking findings, but `{PPTX_FILE}` on disk is stale until the problem reported for it is resolved."
            ));
        } else if self.findings.is_empty() {
            out.push_str("\nNo findings. The deck spec is clean and the PPTX is up to date.");
        } else {
            out.push_str("\n\nNo blocking findings — the PPTX is up to date.");
        }
        out
    }
}

pub fn deck_dir_for_spec_path(abs_path: &Path) -> Option<PathBuf> {
    let file_name = abs_path.file_name()?.to_str()?;
    if file_name.eq_ignore_ascii_case(MANIFEST_FILE) {
        return abs_path.parent().map(Path::to_path_buf);
    }
    let ext_ok = abs_path
        .extension()
        .and_then(|e| e.to_str())
        .map(|e| e.eq_ignore_ascii_case("json"))
        .unwrap_or(false);
    if !ext_ok {
        return None;
    }
    let parent = abs_path.parent()?;
    if parent
        .file_name()
        .and_then(|n| n.to_str())
        .map(|n| n.eq_ignore_ascii_case(SLIDES_DIR))
        .unwrap_or(false)
    {
        let deck_dir = parent.parent()?;
        if deck_dir.join(MANIFEST_FILE).is_file() {
            return Some(deck_dir.to_path_buf());
        }
    }
    None
}

fn visual_len(text: &str) -> usize {
    text.chars()
        .map(|c| if (c as u32) < 0x2E80 { 1 } else { 2 })
        .sum()
}

fn single_line(text: &str) -> String {
    text.split_whitespace().collect::<Vec<_>>().join(" ")
}

fn workspace_rel(abs: &Path, workspace: &Path) -> Option<String> {
    let canonical = |path: &Path| {
        crate::util::strip_verbatim_prefix(
            std::fs::canonicalize(path).unwrap_or_else(|_| path.to_path_buf()),
        )
    };
    canonical(abs)
        .strip_prefix(canonical(workspace))
        .ok()
        .map(|rel| rel.to_string_lossy().replace('\\', "/"))
}

fn normalize_aspect(raw: &str) -> String {
    raw.chars()
        .filter(|c| !c.is_whitespace())
        .map(|c| {
            if matches!(c, 'x' | 'X' | '/' | '：' | '×' | '-') {
                ':'
            } else {
                c
            }
        })
        .collect()
}

fn font_family(raw: &str) -> Option<String> {
    let first = raw.split(',').next().unwrap_or_default();
    let cleaned: String = first.chars().filter(|c| !c.is_control()).collect();
    let name = cleaned
        .trim()
        .trim_matches(|c| c == '"' || c == '\'')
        .trim();
    let generic = GENERIC_FONT_FAMILIES
        .iter()
        .any(|family| family.eq_ignore_ascii_case(name));
    if name.is_empty() || name.chars().count() > 80 || generic {
        return None;
    }
    Some(name.to_string())
}

fn css_font_stack(family: Option<&str>, base: &str) -> String {
    match family {
        Some(name) => format!(
            "'{}',{base}",
            name.replace('\\', "\\\\").replace('\'', "\\'")
        ),
        None => base.to_string(),
    }
}

fn font_name(kind: FontKind) -> &'static str {
    match kind {
        FontKind::Heading => "heading",
        FontKind::Body => "body",
    }
}

fn font_kind(raw: Option<&str>, fallback: FontKind) -> FontKind {
    match raw.map(str::trim).map(str::to_ascii_lowercase).as_deref() {
        Some("heading") => FontKind::Heading,
        Some("body") => FontKind::Body,
        _ => fallback,
    }
}

fn align_name(raw: &str) -> Option<&'static str> {
    match raw.trim().to_ascii_lowercase().as_str() {
        "left" | "start" => Some("left"),
        "center" | "centre" | "middle" => Some("center"),
        "right" | "end" => Some("right"),
        "justify" | "justified" => Some("justify"),
        _ => None,
    }
}

fn valign_name(raw: &str) -> Option<&'static str> {
    match raw.trim().to_ascii_lowercase().as_str() {
        "top" | "start" => Some("top"),
        "middle" | "center" | "centre" => Some("middle"),
        "bottom" | "end" => Some("bottom"),
        _ => None,
    }
}

fn fold_word(raw: &str) -> String {
    raw.chars()
        .filter(char::is_ascii_alphanumeric)
        .collect::<String>()
        .to_ascii_lowercase()
}

fn bullet_lines(text: &str) -> Vec<BulletItemSpec> {
    text.lines()
        .map(|line| {
            line.trim()
                .trim_start_matches(['-', '*', '•', '·'])
                .trim()
        })
        .filter(|line| !line.is_empty())
        .map(|line| BulletItemSpec {
            text: line.to_string(),
            ..BulletItemSpec::default()
        })
        .collect()
}

fn rgb_or_white(hex: &str) -> [f64; 3] {
    theme::hex_rgb(hex).unwrap_or([1.0, 1.0, 1.0])
}

#[derive(Clone, Copy)]
struct Rect {
    x: f64,
    y: f64,
    w: f64,
    h: f64,
}

impl Rect {
    fn contains(&self, px: f64, py: f64) -> bool {
        px >= self.x && px <= self.x + self.w && py >= self.y && py <= self.y + self.h
    }
}

struct Placed<'a> {
    id: &'a str,
    shown: &'a str,
    rect: Rect,
}

struct TableTone {
    index: usize,
    explicit: Option<String>,
}

struct SlideParts {
    blocks: Vec<RenderBlock>,
    tables: Vec<TableTone>,
    ids: HashSet<String>,
}

impl SlideParts {
    fn claim_id(&mut self, wanted: &str) -> String {
        let base = if wanted.trim().is_empty() {
            "block"
        } else {
            wanted.trim()
        };
        let mut candidate = base.to_string();
        let mut suffix = 2usize;
        while !self.ids.insert(candidate.to_lowercase()) {
            candidate = format!("{base}-{suffix}");
            suffix += 1;
        }
        candidate
    }
}

enum BlockKind {
    Text,
    Bullets,
    Image,
    Table,
    Shape(Option<&'static str>),
}

struct TextDefaults {
    size: f64,
    bold: bool,
    italic: bool,
    color: String,
    font: FontKind,
    line_spacing: f64,
    budget: usize,
    align: String,
}

struct DeckSettings {
    theme: &'static DeckTheme,
    stage_w: u32,
    stage_h: u32,
    overrides: BTreeMap<String, String>,
    title: String,
    transition: String,
    heading_font: Option<String>,
    body_font: Option<String>,
}

struct ResolveCtx<'a> {
    theme: &'static DeckTheme,
    overrides: &'a BTreeMap<String, String>,
    stage_w: f64,
    stage_h: f64,
    stage_rows: u32,
    slot_scale: f64,
    deck_dir: &'a Path,
    workspace: &'a Path,
    manifest: &'a DeckManifest,
    body_latin: &'a str,
    body_css: &'a str,
}

impl ResolveCtx<'_> {
    fn color(&self, value: &str) -> Option<String> {
        theme::resolve_color(value, self.theme, Some(self.overrides))
    }

    fn token(&self, token: &str) -> String {
        self.color(token).unwrap_or_else(|| "#000000".to_string())
    }

    fn slot_rect(&self, slot: &LayoutSlot) -> Rect {
        Rect {
            x: slot.x * self.slot_scale,
            y: slot.y,
            w: slot.w * self.slot_scale,
            h: slot.h,
        }
    }

    fn text_alternatives(&self) -> Vec<String> {
        let text = self.token("text");
        let text_rgb = rgb_or_white(&text);
        let mut opposite: Option<(f64, String)> = None;
        for token in ["onAccent", "background", "surface"] {
            let candidate = self.token(token);
            let ratio = theme::contrast_ratio(text_rgb, rgb_or_white(&candidate));
            if opposite.as_ref().is_none_or(|(best, _)| ratio > *best) {
                opposite = Some((ratio, candidate));
            }
        }
        let mut alternatives = vec![text];
        if let Some((_, color)) = opposite {
            alternatives.push(color);
        }
        alternatives
    }

    fn gradient_at(&self, from: &str, to: &str, angle: f64, px: f64, py: f64) -> [f64; 3] {
        let theta = angle.to_radians();
        let (dx, dy) = (theta.sin(), -theta.cos());
        let length = (self.stage_w * dx).abs() + (self.stage_h * dy).abs();
        let t = if length > 0.0 {
            (((px - self.stage_w / 2.0) * dx + (py - self.stage_h / 2.0) * dy) / length + 0.5)
                .clamp(0.0, 1.0)
        } else {
            0.5
        };
        theme::composite(rgb_or_white(to), t, rgb_or_white(from))
    }

    fn backdrops(
        &self,
        background: &RenderBackground,
        below: &[RenderBlock],
        area: Rect,
    ) -> Vec<[f64; 3]> {
        const UNKNOWN: [[f64; 3]; 2] = [[0.0, 0.0, 0.0], [1.0, 1.0, 1.0]];
        let mut samples = Vec::new();
        for row in 0..3 {
            for column in 0..3 {
                let px = area.x + area.w * (0.2 + 0.3 * f64::from(column));
                let py = area.y + area.h * (0.2 + 0.3 * f64::from(row));
                let mut colors: Vec<[f64; 3]> = match background {
                    RenderBackground::Color { color } => vec![rgb_or_white(color)],
                    RenderBackground::Gradient { from, to, angle } => {
                        vec![self.gradient_at(from, to, *angle, px, py)]
                    }
                    RenderBackground::Image { .. } => UNKNOWN.to_vec(),
                };
                for block in below {
                    match block {
                        RenderBlock::Shape(shape) if shape.shape != "line" => {
                            let Some(fill) = shape.fill.as_ref() else {
                                continue;
                            };
                            let frame = Rect {
                                x: shape.x,
                                y: shape.y,
                                w: shape.w,
                                h: shape.h,
                            };
                            let inside = if shape.shape == "ellipse" {
                                let rx = (shape.w / 2.0).max(0.5);
                                let ry = (shape.h / 2.0).max(0.5);
                                let nx = (px - (shape.x + shape.w / 2.0)) / rx;
                                let ny = (py - (shape.y + shape.h / 2.0)) / ry;
                                nx * nx + ny * ny <= 1.0
                            } else {
                                frame.contains(px, py)
                            };
                            if inside {
                                let top = rgb_or_white(&fill.color);
                                for color in &mut colors {
                                    *color = theme::composite(top, fill.alpha, *color);
                                }
                            }
                        }
                        RenderBlock::Image(image) => {
                            let frame = Rect {
                                x: image.x,
                                y: image.y,
                                w: image.w,
                                h: image.h,
                            };
                            if frame.contains(px, py) {
                                colors = UNKNOWN.to_vec();
                            }
                        }
                        RenderBlock::Table(table) => {
                            let frame = Rect {
                                x: table.x,
                                y: table.y,
                                w: table.w,
                                h: table.h,
                            };
                            if frame.contains(px, py) {
                                let top = rgb_or_white(&table.row_fill);
                                for color in &mut colors {
                                    *color = theme::composite(top, TABLE_ROW_FILL_ALPHA, *color);
                                }
                            }
                        }
                        _ => {}
                    }
                }
                samples.extend(colors);
            }
        }
        samples
    }
}

struct SlideCompiler<'a> {
    ctx: &'a ResolveCtx<'a>,
    media: &'a mut MediaLibrary,
    out: &'a mut CompileOutcome,
    file: &'a str,
}

impl SlideCompiler<'_> {
    fn report(&mut self, severity: &'static str, path: &str, message: impl Into<String>) {
        self.out.push(severity, locate(self.file, path), message);
    }

    fn color_or_hex(&mut self, value: Option<&At<String>>, fallback_hex: &str) -> String {
        let Some(given) = value else {
            return fallback_hex.to_string();
        };
        match self.ctx.color(&given.value) {
            Some(hex) => hex,
            None => {
                self.report(
                    WARNING,
                    &given.path,
                    format!(
                        "Unknown color `{}` — use a palette token ({}) or a hex value such as #FF6A00; the default color is used.",
                        given.value,
                        theme::PALETTE_TOKENS.join(", ")
                    ),
                );
                fallback_hex.to_string()
            }
        }
    }

    fn color_or(&mut self, value: Option<&At<String>>, fallback_token: &str) -> String {
        let fallback = self.ctx.token(fallback_token);
        self.color_or_hex(value, &fallback)
    }

    fn compile(&mut self, slide_id: &str, index: usize, spec: &SlideSpec) -> Option<RenderSlide> {
        let layout = match spec.layout.as_ref() {
            Some(layout) if theme::is_known_layout(&layout.value) => {
                layout.value.trim().to_ascii_lowercase()
            }
            Some(layout) => {
                self.report(
                    WARNING,
                    &layout.path,
                    format!(
                        "Unknown layout `{}` — using `content`. Available: {}.",
                        layout.value,
                        theme::LAYOUT_IDS.join(", ")
                    ),
                );
                "content".to_string()
            }
            None => "content".to_string(),
        };
        if spec.blocks_malformed {
            return None;
        }
        if spec.block_entries == 0 {
            self.report(BLOCKING, "$.blocks", "Slide has no `blocks`.");
            return None;
        }
        if spec.block_entries > 14 {
            self.report(
                WARNING,
                "$.blocks",
                format!(
                    "{} blocks on one slide — simplify (≤12 including decorations).",
                    spec.block_entries
                ),
            );
        }
        let background = self.background(spec);
        let mut declared = HashSet::new();
        for block in &spec.blocks {
            if let Some(id) = block.id.as_deref() {
                if !declared.insert(id.to_lowercase()) {
                    self.report(
                        WARNING,
                        &format!("{}.id", block.path),
                        format!(
                            "Duplicate block id `{id}` on this slide — block ids must be unique so canvas point-selects stay precise; this one is rendered with a numeric suffix."
                        ),
                    );
                }
            }
        }
        let mut parts = SlideParts {
            blocks: Vec::new(),
            tables: Vec::new(),
            ids: ["_page", "_footer"].iter().map(|id| (*id).to_string()).collect(),
        };
        for block in &spec.blocks {
            self.block(block, &layout, &mut parts);
        }
        if parts.blocks.is_empty() {
            self.report(
                BLOCKING,
                "$.blocks",
                "No renderable blocks survived validation on this slide.",
            );
            return None;
        }
        self.tone_tables(&background, &mut parts);
        self.furniture(&layout, index, &mut parts);
        Some(RenderSlide {
            id: slide_id.to_string(),
            layout,
            background,
            notes: spec.notes.clone(),
            blocks: parts.blocks,
        })
    }

    fn background(&mut self, spec: &SlideSpec) -> RenderBackground {
        if let Some(bg) = spec.background.as_ref() {
            if let Some(image) = bg.image.as_ref() {
                if let Some(rel) = self.locate_asset(image, "Background image") {
                    match self.media.inspect(self.ctx.workspace, &rel) {
                        Ok(()) => return RenderBackground::Image { src: rel },
                        Err(problem) => self.report(
                            BLOCKING,
                            &image.path,
                            format!(
                                "Background image `{}` {problem} The slide falls back to the theme background; convert or regenerate the asset, or drop the `image` background.",
                                image.value
                            ),
                        ),
                    }
                }
            }
            if let Some(stops) = bg.gradient.as_ref() {
                if stops.len() >= 2 {
                    let from = self.color_or(Some(&stops[0]), "background");
                    let to = self.color_or(Some(&stops[1]), "accent");
                    if stops.len() > 2 {
                        self.report(
                            NOTE,
                            &bg.path,
                            "Only the first two gradient colors are used.",
                        );
                    }
                    return RenderBackground::Gradient {
                        from,
                        to,
                        angle: bg.angle.unwrap_or(135.0),
                    };
                }
                self.report(
                    WARNING,
                    &bg.path,
                    "A gradient background needs two colors — ignored.",
                );
            }
            if let Some(color) = bg.color.as_ref() {
                return RenderBackground::Color {
                    color: self.color_or(Some(color), "background"),
                };
            }
        }
        if let Some((from, to, angle)) = self.ctx.theme.background_gradient {
            return RenderBackground::Gradient {
                from: from.to_string(),
                to: to.to_string(),
                angle,
            };
        }
        RenderBackground::Color {
            color: self.ctx.token("background"),
        }
    }

    fn locate_asset(&mut self, src: &At<String>, what: &str) -> Option<String> {
        let raw = src.value.trim();
        let lower = raw.to_ascii_lowercase();
        if lower.starts_with("http://") || lower.starts_with("https://") || lower.starts_with("data:")
        {
            self.report(
                BLOCKING,
                &src.path,
                format!(
                    "{what} `{}` is a remote URL or data URI — save the file under the deck's `assets/` directory and reference it by path.",
                    crate::util::truncate_with_ellipsis(raw, 80)
                ),
            );
            return None;
        }
        let normalized = raw.replace('\\', "/");
        let normalized = normalized.trim_start_matches("./");
        let relative = normalized.trim_start_matches('/');
        let ctx = self.ctx;
        let mut candidates = vec![ctx.deck_dir.join(normalized), ctx.workspace.join(normalized)];
        if let Some(parent) = ctx.deck_dir.parent() {
            candidates.push(parent.join(normalized));
        }
        if relative != normalized {
            candidates.push(ctx.deck_dir.join(relative));
            candidates.push(ctx.workspace.join(relative));
        }
        let Some(found) = candidates.iter().find(|path| path.is_file()) else {
            self.report(
                BLOCKING,
                &src.path,
                format!(
                    "{what} file `{raw}` not found (looked relative to the deck directory and the workspace root) — generate or fix the asset, or remove the reference."
                ),
            );
            return None;
        };
        let rel = workspace_rel(found, ctx.workspace);
        if rel.is_none() {
            self.report(
                BLOCKING,
                &src.path,
                format!("{what} `{raw}` resolves outside the workspace."),
            );
        }
        rel
    }

    fn block_kind(&mut self, block: &BlockSpec, shown: &str) -> Option<BlockKind> {
        let Some(kind) = block.kind.as_ref() else {
            self.report(
                BLOCKING,
                shown,
                "Block is missing `type` (text | bullets | image | shape | table).",
            );
            return None;
        };
        let kind_name = fold_word(&kind.value);
        Some(match kind_name.as_str() {
            "text" | "textbox" | "paragraph" => BlockKind::Text,
            "bullets" | "bullet" | "list" => BlockKind::Bullets,
            "image" | "img" | "picture" | "photo" => BlockKind::Image,
            "table" => BlockKind::Table,
            "shape" => BlockKind::Shape(None),
            "rect" | "rectangle" => BlockKind::Shape(Some("rect")),
            "roundrect" | "rounded" | "roundedrect" => BlockKind::Shape(Some("roundRect")),
            "ellipse" | "circle" | "oval" => BlockKind::Shape(Some("ellipse")),
            "line" | "rule" | "divider" | "arrow" => BlockKind::Shape(Some("line")),
            _ => {
                self.report(
                    BLOCKING,
                    &kind.path,
                    format!(
                        "Unknown block type `{}` (supported: text, bullets, image, shape, table).",
                        kind.value
                    ),
                );
                return None;
            }
        })
    }

    fn shape_name(&mut self, block: &BlockSpec, implied: Option<&'static str>) -> &'static str {
        if let Some(shape) = implied {
            return shape;
        }
        let Some(shape) = block.shape.as_ref() else {
            return "rect";
        };
        match fold_word(&shape.value).as_str() {
            "rect" | "rectangle" | "square" => "rect",
            "roundrect" | "rounded" | "roundedrect" => "roundRect",
            "ellipse" | "circle" | "oval" => "ellipse",
            "line" | "rule" | "arrow" => "line",
            _ => {
                self.report(
                    WARNING,
                    &shape.path,
                    format!(
                        "Unknown shape `{}` — using `rect` (supported: rect, roundRect, ellipse, line).",
                        shape.value
                    ),
                );
                "rect"
            }
        }
    }

    fn block(&mut self, block: &BlockSpec, layout: &str, parts: &mut SlideParts) {
        let wanted = block
            .id
            .clone()
            .unwrap_or_else(|| format!("block-{}", block.index + 1));
        let shown = format!("{} (block `{wanted}`)", block.path);
        let Some(kind) = self.block_kind(block, &shown) else {
            return;
        };
        let slot = block.slot.as_ref().and_then(|name| {
            theme::layout_slots(layout)
                .iter()
                .find(|slot| slot.name.eq_ignore_ascii_case(name.value.trim()))
        });
        if let (Some(name), None) = (block.slot.as_ref(), slot) {
            let available: Vec<&str> = theme::layout_slots(layout).iter().map(|s| s.name).collect();
            self.report(
                WARNING,
                &name.path,
                format!(
                    "Unknown slot `{}` for layout `{layout}` (available: {}) — falling back to the explicit frame, if any.",
                    name.value,
                    available.join(", ")
                ),
            );
        }
        let frame = block
            .frame
            .as_ref()
            .map(|f| Rect {
                x: f.x,
                y: f.y,
                w: f.w,
                h: f.h,
            })
            .or_else(|| slot.map(|s| self.ctx.slot_rect(s)));
        if let BlockKind::Shape(implied) = kind {
            let shape = self.shape_name(block, implied);
            if shape == "line" {
                self.line(block, &wanted, &shown, frame, parts);
                return;
            }
            if let Some(rect) = self.placed(block, frame, &shown) {
                let placed = Placed {
                    id: &wanted,
                    shown: &shown,
                    rect,
                };
                self.shape(block, shape, &placed, parts);
            }
            return;
        }
        let Some(rect) = self.placed(block, frame, &shown) else {
            return;
        };
        let placed = Placed {
            id: &wanted,
            shown: &shown,
            rect,
        };
        match kind {
            BlockKind::Text => self.text(block, slot, &placed, parts),
            BlockKind::Bullets => self.bullets(block, slot, &placed, parts),
            BlockKind::Image => self.image(block, &placed, parts),
            BlockKind::Table => self.table(block, slot, &placed, parts),
            BlockKind::Shape(_) => {}
        }
    }

    fn placed(&mut self, block: &BlockSpec, frame: Option<Rect>, shown: &str) -> Option<Rect> {
        let Some(raw) = frame else {
            self.report(
                BLOCKING,
                shown,
                "Block has neither a `frame` ({x, y, w, h} in stage pixels) nor a valid `slot` — it cannot be placed.",
            );
            return None;
        };
        if raw.w <= 0.0 || raw.h <= 0.0 {
            let path = block.frame.as_ref().map_or(shown, |f| f.path.as_str());
            self.report(
                WARNING,
                path,
                format!(
                    "Frame size {:.0}x{:.0} is not positive — clamped to 1px; fix the geometry.",
                    raw.w, raw.h
                ),
            );
        }
        let rect = Rect {
            x: raw.x,
            y: raw.y,
            w: raw.w.max(1.0),
            h: raw.h.max(1.0),
        };
        if let Some(given) = block.frame.as_ref() {
            self.check_bounds(rect, &given.path);
        }
        Some(rect)
    }

    fn check_bounds(&mut self, rect: Rect, path: &str) {
        let (stage_w, stage_h) = (self.ctx.stage_w, self.ctx.stage_h);
        let outside = rect.x < -4.0
            || rect.y < -4.0
            || rect.x + rect.w > stage_w + 4.0
            || rect.y + rect.h > stage_h + 4.0;
        let full_bleed = rect.x <= 0.0
            && rect.y <= 0.0
            && rect.x + rect.w >= stage_w
            && rect.y + rect.h >= stage_h;
        if outside && !full_bleed {
            self.report(
                WARNING,
                path,
                format!(
                    "Frame ({:.0},{:.0} {:.0}x{:.0}) extends beyond the {stage_w:.0}x{stage_h:.0} stage — content will be cut off in the PPTX; fix the geometry (or make it an intentional full-bleed covering the whole stage).",
                    rect.x, rect.y, rect.w, rect.h
                ),
            );
        }
    }

    fn align(&mut self, block: &BlockSpec, slot: Option<&LayoutSlot>) -> String {
        let fallback = slot.map_or("left", |s| s.align);
        let Some(given) = block.align.as_ref() else {
            return fallback.to_string();
        };
        match align_name(&given.value) {
            Some(name) => name.to_string(),
            None => {
                self.report(
                    WARNING,
                    &given.path,
                    format!(
                        "Unknown align `{}` — use left, center, right or justify; using `{fallback}`.",
                        given.value
                    ),
                );
                fallback.to_string()
            }
        }
    }

    fn valign(&mut self, block: &BlockSpec) -> String {
        let Some(given) = block.valign.as_ref() else {
            return "top".to_string();
        };
        match valign_name(&given.value) {
            Some(name) => name.to_string(),
            None => {
                self.report(
                    WARNING,
                    &given.path,
                    format!(
                        "Unknown valign `{}` — use top, middle or bottom; using `top`.",
                        given.value
                    ),
                );
                "top".to_string()
            }
        }
    }

    fn text_defaults(&mut self, block: &BlockSpec, slot: Option<&LayoutSlot>) -> TextDefaults {
        if let Some(given) = block.role.as_deref().filter(|r| !theme::is_known_role(r)) {
            self.report(
                WARNING,
                &format!("{}.role", block.path),
                format!(
                    "Unknown role `{given}` — using `body` (roles: {}).",
                    theme::ROLE_IDS.join(", ")
                ),
            );
        }
        let role_name = block
            .role
            .clone()
            .or_else(|| slot.map(|s| s.role.to_string()))
            .unwrap_or_else(|| "body".to_string());
        let preset = role_preset(&role_name);
        let color = self.color_or(block.color.as_ref(), preset.color_token);
        let align = self.align(block, slot);
        TextDefaults {
            size: block.size.filter(|s| *s > 4.0).unwrap_or(preset.size),
            bold: block.bold.unwrap_or(preset.bold),
            italic: block.italic.unwrap_or(false),
            color,
            font: font_kind(block.font.as_deref(), preset.font),
            line_spacing: block
                .line_spacing
                .filter(|v| *v >= 0.8 && *v <= 3.0)
                .unwrap_or(preset.line_spacing),
            budget: preset.budget,
            align,
        }
    }

    fn run(&mut self, run: &RunSpec, defaults: &TextDefaults) -> RenderRun {
        RenderRun {
            text: run.text.clone(),
            bold: run.bold.unwrap_or(defaults.bold),
            italic: run.italic.unwrap_or(defaults.italic),
            color: self.color_or_hex(run.color.as_ref(), &defaults.color),
            size: run.size.filter(|s| *s > 4.0).unwrap_or(defaults.size),
            font: font_name(font_kind(run.font.as_deref(), defaults.font)).to_string(),
        }
    }

    fn paragraphs(
        &mut self,
        block: &BlockSpec,
        defaults: &TextDefaults,
        shown: &str,
    ) -> Vec<RenderParagraph> {
        let mut paragraphs: Vec<RenderParagraph> = Vec::new();
        let runs = block.runs.as_deref().unwrap_or_default();
        if runs.iter().any(|run| !run.text.trim().is_empty()) {
            let mut rendered = Vec::with_capacity(runs.len());
            for run in runs.iter().filter(|run| !run.text.is_empty()) {
                rendered.push(self.run(run, defaults));
            }
            paragraphs.push(RenderParagraph {
                bullet: false,
                level: 0,
                bullet_char: None,
                space_before: 0.0,
                runs: rendered,
            });
        } else if let Some(text) = block.text.as_deref() {
            for (index, line) in text.split('\n').enumerate() {
                let line = line.trim_end();
                if line.trim().is_empty() {
                    continue;
                }
                paragraphs.push(RenderParagraph {
                    bullet: false,
                    level: 0,
                    bullet_char: None,
                    space_before: if index == 0 { 0.0 } else { defaults.size * 0.35 },
                    runs: vec![RenderRun {
                        text: line.to_string(),
                        bold: defaults.bold,
                        italic: defaults.italic,
                        color: defaults.color.clone(),
                        size: defaults.size,
                        font: font_name(defaults.font).to_string(),
                    }],
                });
            }
        }
        let total: usize = paragraphs
            .iter()
            .flat_map(|p| p.runs.iter())
            .map(|r| visual_len(&r.text))
            .sum();
        if total > defaults.budget * 3 {
            self.report(
                WARNING,
                shown,
                format!(
                    "Text is far over budget ({total} visual chars, budget ~{}) — tighten the copy or split the slide.",
                    defaults.budget
                ),
            );
        }
        paragraphs
    }

    fn text(
        &mut self,
        block: &BlockSpec,
        slot: Option<&LayoutSlot>,
        placed: &Placed<'_>,
        parts: &mut SlideParts,
    ) {
        let defaults = self.text_defaults(block, slot);
        let paragraphs = self.paragraphs(block, &defaults, placed.shown);
        if paragraphs.is_empty() {
            self.report(
                BLOCKING,
                placed.shown,
                "Text block has no `text` or `runs` content.",
            );
            return;
        }
        let valign = self.valign(block);
        let rect = placed.rect;
        let id = parts.claim_id(placed.id);
        parts.blocks.push(RenderBlock::Text(RenderTextBlock {
            id,
            x: rect.x,
            y: rect.y,
            w: rect.w,
            h: rect.h,
            align: defaults.align,
            valign,
            line_spacing: defaults.line_spacing,
            paragraphs,
        }));
    }

    fn bullets(
        &mut self,
        block: &BlockSpec,
        slot: Option<&LayoutSlot>,
        placed: &Placed<'_>,
        parts: &mut SlideParts,
    ) {
        let defaults = self.text_defaults(block, slot);
        let marker = block
            .marker
            .as_deref()
            .and_then(|m| m.chars().next())
            .map_or_else(|| self.ctx.theme.bullet.to_string(), String::from);
        let gap = block
            .gap
            .filter(|g| *g >= 0.0)
            .unwrap_or(defaults.size * 0.6);
        let from_text: Vec<BulletItemSpec>;
        let items: &[BulletItemSpec] = match block.items.as_deref() {
            Some(items) if !items.is_empty() => items,
            _ => {
                from_text = block.text.as_deref().map(bullet_lines).unwrap_or_default();
                &from_text
            }
        };
        if items.len() > 7 {
            self.report(
                WARNING,
                placed.shown,
                format!(
                    "{} bullet items — keep it to at most 6 per slide (6x6 rule); split or regroup.",
                    items.len()
                ),
            );
        }
        let mut paragraphs: Vec<RenderParagraph> = Vec::new();
        for (index, item) in items.iter().enumerate() {
            let text = item.text.trim();
            if text.is_empty() {
                continue;
            }
            let length = visual_len(text);
            if length > 110 {
                self.report(
                    WARNING,
                    placed.shown,
                    format!(
                        "Bullet item {} is too long ({length} visual chars) — keep each point under ~50 characters.",
                        index + 1
                    ),
                );
            }
            let level = item.level.min(2);
            let size = item
                .size
                .filter(|s| *s > 4.0)
                .unwrap_or(if level > 0 {
                    defaults.size * 0.88
                } else {
                    defaults.size
                });
            let color = self.color_or_hex(item.color.as_ref(), &defaults.color);
            let space_before = if paragraphs.is_empty() { 0.0 } else { gap };
            paragraphs.push(RenderParagraph {
                bullet: true,
                level,
                bullet_char: Some(marker.clone()),
                space_before,
                runs: vec![RenderRun {
                    text: text.to_string(),
                    bold: item.bold.unwrap_or(defaults.bold),
                    italic: defaults.italic,
                    color,
                    size,
                    font: font_name(defaults.font).to_string(),
                }],
            });
        }
        if paragraphs.is_empty() {
            self.report(BLOCKING, placed.shown, "Bullets block has no `items`.");
            return;
        }
        let valign = self.valign(block);
        let rect = placed.rect;
        let id = parts.claim_id(placed.id);
        parts.blocks.push(RenderBlock::Text(RenderTextBlock {
            id,
            x: rect.x,
            y: rect.y,
            w: rect.w,
            h: rect.h,
            align: defaults.align,
            valign,
            line_spacing: defaults.line_spacing,
            paragraphs,
        }));
    }

    fn image(&mut self, block: &BlockSpec, placed: &Placed<'_>, parts: &mut SlideParts) {
        let Some(src) = block.src.as_ref() else {
            self.report(BLOCKING, placed.shown, "Image block is missing `src`.");
            return;
        };
        let Some(rel) = self.locate_asset(src, "Image") else {
            return;
        };
        let rect = placed.rect;
        let radius = block
            .radius
            .filter(|r| *r >= 0.0)
            .unwrap_or(0.0)
            .min(rect.w.min(rect.h) / 2.0);
        if let Err(problem) = self.media.inspect(self.ctx.workspace, &rel) {
            self.report(
                BLOCKING,
                &src.path,
                format!(
                    "Image `{}` {problem} The slide shows a placeholder instead; convert or regenerate the asset as PNG or JPEG, or remove this block.",
                    src.value
                ),
            );
            self.placeholder(placed, radius, &src.value, parts);
            return;
        }
        let fit = match block.fit.as_ref() {
            None => "cover",
            Some(fit) => match fold_word(&fit.value).as_str() {
                "cover" | "fill" | "crop" => "cover",
                "contain" | "fit" => "contain",
                _ => {
                    self.report(
                        WARNING,
                        &fit.path,
                        format!("Unknown fit `{}` — use cover or contain; using `cover`.", fit.value),
                    );
                    "cover"
                }
            },
        };
        let id = parts.claim_id(placed.id);
        parts.blocks.push(RenderBlock::Image(RenderImageBlock {
            id,
            x: rect.x,
            y: rect.y,
            w: rect.w,
            h: rect.h,
            src: rel,
            fit: fit.to_string(),
            radius,
        }));
    }

    fn placeholder(&self, placed: &Placed<'_>, radius: f64, src: &str, parts: &mut SlideParts) {
        let ctx = self.ctx;
        let rect = placed.rect;
        let muted = ctx.token("muted");
        let frame_id = parts.claim_id(&format!("{}-placeholder", placed.id));
        parts.blocks.push(RenderBlock::Shape(RenderShapeBlock {
            id: frame_id,
            x: rect.x,
            y: rect.y,
            w: rect.w,
            h: rect.h,
            shape: "rect".to_string(),
            radius,
            fill: Some(RenderPaint {
                color: muted.clone(),
                alpha: 0.16,
            }),
            stroke: Some(RenderStroke {
                color: muted.clone(),
                width: 2.0,
                alpha: 0.9,
            }),
            line: None,
        }));
        let file = src.rsplit(['/', '\\']).next().unwrap_or(src);
        let title_size = (rect.h * 0.12).clamp(16.0, 34.0);
        let detail_size = (title_size * 0.7).max(13.0);
        let caption = |text: String, size: f64, bold: bool, color: String, space_before: f64| {
            RenderParagraph {
                bullet: false,
                level: 0,
                bullet_char: None,
                space_before,
                runs: vec![RenderRun {
                    text,
                    bold,
                    italic: false,
                    color,
                    size,
                    font: "body".to_string(),
                }],
            }
        };
        let id = parts.claim_id(placed.id);
        parts.blocks.push(RenderBlock::Text(RenderTextBlock {
            id,
            x: rect.x,
            y: rect.y,
            w: rect.w,
            h: rect.h,
            align: "center".to_string(),
            valign: "middle".to_string(),
            line_spacing: 1.25,
            paragraphs: vec![
                caption(
                    "Image unavailable".to_string(),
                    title_size,
                    true,
                    ctx.token("text"),
                    0.0,
                ),
                caption(
                    format!("{file} cannot be embedded in the PPTX — use PNG or JPEG"),
                    detail_size,
                    false,
                    muted,
                    detail_size * 0.4,
                ),
            ],
        }));
    }

    fn shape(
        &mut self,
        block: &BlockSpec,
        shape: &'static str,
        placed: &Placed<'_>,
        parts: &mut SlideParts,
    ) {
        let fill = block.fill.as_ref().map(|paint| RenderPaint {
            color: self.color_or(Some(&paint.color), "surface"),
            alpha: paint.alpha.unwrap_or(1.0).clamp(0.0, 1.0),
        });
        let stroke = block.stroke.as_ref().map(|stroke| RenderStroke {
            color: self.color_or(Some(&stroke.color), "hairline"),
            width: stroke.width.unwrap_or(1.0).clamp(0.25, 64.0),
            alpha: stroke.alpha.unwrap_or(1.0).clamp(0.0, 1.0),
        });
        if fill.is_none() && stroke.is_none() {
            self.report(
                BLOCKING,
                placed.shown,
                "Shape block needs `fill` and/or `stroke` — an invisible shape is not allowed.",
            );
            return;
        }
        for unsupported in [
            block.dash.as_ref(),
            block.start_arrow.as_ref(),
            block.end_arrow.as_ref(),
        ]
        .into_iter()
        .flatten()
        {
            self.report(
                NOTE,
                &unsupported.path,
                "Dash styles and arrow heads are only drawn on `line` shapes — ignored here.",
            );
        }
        let rect = placed.rect;
        let limit = rect.w.min(rect.h) / 2.0;
        let radius = match (shape, block.radius.filter(|r| *r >= 0.0)) {
            ("ellipse", _) => 0.0,
            (_, Some(radius)) => radius.min(limit),
            ("roundRect", None) => 16.0_f64.min(limit),
            _ => 0.0,
        };
        let id = parts.claim_id(placed.id);
        parts.blocks.push(RenderBlock::Shape(RenderShapeBlock {
            id,
            x: rect.x,
            y: rect.y,
            w: rect.w,
            h: rect.h,
            shape: shape.to_string(),
            radius,
            fill,
            stroke,
            line: None,
        }));
    }

    fn dash_name(&mut self, block: &BlockSpec) -> &'static str {
        let Some(dash) = block.dash.as_ref() else {
            return "solid";
        };
        match fold_word(&dash.value).as_str() {
            "solid" | "none" | "false" => "solid",
            "dash" | "dashed" | "true" => "dash",
            "dot" | "dots" | "dotted" => "dot",
            "dashdot" | "dotdash" => "dashDot",
            "longdash" | "longdashed" | "lgdash" => "longDash",
            _ => {
                self.report(
                    WARNING,
                    &dash.path,
                    format!(
                        "Unknown dash style `{}` — use solid, dash, dot, dashDot or longDash; drawing a solid line.",
                        dash.value
                    ),
                );
                "solid"
            }
        }
    }

    fn arrow_name(&mut self, arrow: Option<&At<String>>) -> &'static str {
        let Some(arrow) = arrow else {
            return "none";
        };
        match fold_word(&arrow.value).as_str() {
            "none" | "false" | "no" => "none",
            "triangle" | "true" | "yes" | "arrow" | "filled" => "triangle",
            "stealth" | "sharp" => "stealth",
            "diamond" => "diamond",
            "oval" | "circle" | "dot" | "round" => "oval",
            _ => {
                self.report(
                    WARNING,
                    &arrow.path,
                    format!(
                        "Unknown arrow head `{}` — use none, triangle, stealth, diamond or oval; drawing a triangle.",
                        arrow.value
                    ),
                );
                "triangle"
            }
        }
    }

    fn line_in_frame(
        &mut self,
        block: &BlockSpec,
        frame: Option<Rect>,
        width: f64,
        shown: &str,
    ) -> Option<(Rect, RenderLine)> {
        let Some(raw) = frame else {
            self.report(
                BLOCKING,
                shown,
                "Line has no geometry — give it a `frame` (a horizontal rule when w >= h, otherwise a vertical one), a `slot`, or `from`/`to` points.",
            );
            return None;
        };
        let rect = Rect {
            x: raw.x,
            y: raw.y,
            w: raw.w.max(1.0),
            h: raw.h.max(1.0),
        };
        if let Some(given) = block.frame.as_ref() {
            self.check_bounds(rect, &given.path);
        }
        let line = RenderLine::along_frame(rect.x, rect.y, rect.w, rect.h, width);
        Some((rect, line))
    }

    fn line_between(
        &mut self,
        from: &At<PointSpec>,
        to: &At<PointSpec>,
        width: f64,
    ) -> Option<(Rect, RenderLine)> {
        let (x1, y1, x2, y2) = (from.value.x, from.value.y, to.value.x, to.value.y);
        let (dx, dy) = (x2 - x1, y2 - y1);
        if dx.hypot(dy) < 0.5 {
            self.report(
                BLOCKING,
                &to.path,
                "`from` and `to` are the same point — the line has no length.",
            );
            return None;
        }
        let (stage_w, stage_h) = (self.ctx.stage_w, self.ctx.stage_h);
        for point in [from, to] {
            let (px, py) = (point.value.x, point.value.y);
            if px < -4.0 || py < -4.0 || px > stage_w + 4.0 || py > stage_h + 4.0 {
                self.report(
                    WARNING,
                    &point.path,
                    format!(
                        "Point ({px:.0},{py:.0}) lies outside the {stage_w:.0}x{stage_h:.0} stage — the line will be cut off in the PPTX."
                    ),
                );
            }
        }
        let half = width / 2.0;
        let pad_x = if dy.abs() < 1e-6 { 0.0 } else { half };
        let pad_y = if dx.abs() < 1e-6 { 0.0 } else { half };
        let rect = Rect {
            x: x1.min(x2) - pad_x,
            y: y1.min(y2) - pad_y,
            w: dx.abs() + 2.0 * pad_x,
            h: dy.abs() + 2.0 * pad_y,
        };
        let line = RenderLine {
            x1,
            y1,
            x2,
            y2,
            dash: "solid".to_string(),
            dash_array: Vec::new(),
            start_arrow: "none".to_string(),
            end_arrow: "none".to_string(),
            arrow_size: 0.0,
        };
        Some((rect, line))
    }

    fn line(
        &mut self,
        block: &BlockSpec,
        id: &str,
        shown: &str,
        frame: Option<Rect>,
        parts: &mut SlideParts,
    ) {
        let (color, width, alpha) = match (block.stroke.as_ref(), block.fill.as_ref()) {
            (Some(stroke), _) => (
                self.color_or(Some(&stroke.color), "hairline"),
                stroke.width.unwrap_or(1.0),
                stroke.alpha.unwrap_or(1.0),
            ),
            (None, Some(fill)) => (
                self.color_or(Some(&fill.color), "hairline"),
                frame.map_or(2.0, |f| f.w.abs().min(f.h.abs()).clamp(1.0, 24.0)),
                fill.alpha.unwrap_or(1.0),
            ),
            (None, None) => {
                self.report(
                    BLOCKING,
                    shown,
                    "Line shape needs a `stroke` such as {\"color\": \"hairline\", \"width\": 2}.",
                );
                return;
            }
        };
        let width = width.clamp(0.25, 64.0);
        let alpha = alpha.clamp(0.0, 1.0);
        let geometry = match (block.from.as_ref(), block.to.as_ref()) {
            (Some(from), Some(to)) => self.line_between(from, to, width),
            (Some(lonely), None) | (None, Some(lonely)) => {
                self.report(
                    BLOCKING,
                    &lonely.path,
                    "`from` and `to` must be given together (two points in stage pixels).",
                );
                None
            }
            (None, None) => self.line_in_frame(block, frame, width, shown),
        };
        let Some((rect, mut line)) = geometry else {
            return;
        };
        let dash = self.dash_name(block);
        line.dash = dash.to_string();
        line.dash_array = dash_pattern(dash).iter().map(|unit| unit * width).collect();
        line.start_arrow = self.arrow_name(block.start_arrow.as_ref()).to_string();
        line.end_arrow = self.arrow_name(block.end_arrow.as_ref()).to_string();
        if line.start_arrow != "none" || line.end_arrow != "none" {
            line.arrow_size = arrow_head_size(width, self.ctx.stage_rows);
        }
        let id = parts.claim_id(id);
        parts.blocks.push(RenderBlock::Shape(RenderShapeBlock {
            id,
            x: rect.x,
            y: rect.y,
            w: rect.w,
            h: rect.h,
            shape: "line".to_string(),
            radius: 0.0,
            fill: None,
            stroke: Some(RenderStroke {
                color,
                width,
                alpha,
            }),
            line: Some(line),
        }));
    }

    fn table(
        &mut self,
        block: &BlockSpec,
        slot: Option<&LayoutSlot>,
        placed: &Placed<'_>,
        parts: &mut SlideParts,
    ) {
        let Some(rows) = block.rows.as_ref().filter(|rows| !rows.is_empty()) else {
            self.report(BLOCKING, placed.shown, "Table block is missing `rows`.");
            return;
        };
        let col_count = rows.iter().map(Vec::len).max().unwrap_or(0);
        if col_count == 0 {
            self.report(BLOCKING, placed.shown, "Table rows are empty.");
            return;
        }
        if rows.len() > 9 || col_count > 6 {
            self.report(
                WARNING,
                placed.shown,
                format!(
                    "Table is dense ({} rows × {col_count} cols) — keep tables presentation-sized (≤8 rows, ≤5 cols).",
                    rows.len()
                ),
            );
        }
        let mut fracs: Vec<f64> = block
            .columns
            .clone()
            .unwrap_or_default()
            .into_iter()
            .filter(|v| *v > 0.0)
            .collect();
        if fracs.len() != col_count {
            if let Some(given) = block.columns.as_ref() {
                self.report(
                    NOTE,
                    &format!("{}.columns", block.path),
                    format!(
                        "`columns` lists {} usable width(s) for {col_count} column(s) — using equal widths.",
                        given.len()
                    ),
                );
            }
            fracs = vec![1.0; col_count];
        }
        let total: f64 = fracs.iter().sum();
        let fracs: Vec<f64> = fracs.iter().map(|v| v / total).collect();
        let normalized_rows: Vec<Vec<String>> = rows
            .iter()
            .map(|row| {
                let mut cells: Vec<String> = row.iter().map(|cell| single_line(cell)).collect();
                cells.resize(col_count, String::new());
                cells
            })
            .collect();
        let role_name = block
            .role
            .clone()
            .or_else(|| slot.map(|s| s.role.to_string()))
            .unwrap_or_else(|| "body".to_string());
        let ctx = self.ctx;
        let base_color = ctx.token(role_preset(&role_name).color_token);
        let explicit = block
            .color
            .as_ref()
            .filter(|given| ctx.color(&given.value).is_some())
            .map(|given| given.path.clone());
        let text_color = self.color_or_hex(block.color.as_ref(), &base_color);
        let rect = placed.rect;
        let id = parts.claim_id(placed.id);
        parts.tables.push(TableTone {
            index: parts.blocks.len(),
            explicit,
        });
        parts.blocks.push(RenderBlock::Table(RenderTableBlock {
            id,
            x: rect.x,
            y: rect.y,
            w: rect.w,
            h: rect.h,
            col_fracs: fracs,
            header_row: block.header_row.unwrap_or(true),
            rows: normalized_rows,
            size: block.size.filter(|s| *s > 4.0).unwrap_or(28.0),
            text_color,
            header_fill: ctx.token("accent"),
            header_text: ctx.token("onAccent"),
            row_fill: ctx.token("surface"),
            hairline: ctx.token("hairline"),
            font_css: ctx.body_css.to_string(),
            font_latin: ctx.body_latin.to_string(),
            font_ea: ctx.theme.body_ea.to_string(),
        }));
    }

    fn tone_tables(&mut self, background: &RenderBackground, parts: &mut SlideParts) {
        if parts.tables.is_empty() {
            return;
        }
        let ctx = self.ctx;
        let alternatives = ctx.text_alternatives();
        for tone in std::mem::take(&mut parts.tables) {
            let (below, rest) = parts.blocks.split_at_mut(tone.index);
            let Some(RenderBlock::Table(table)) = rest.first_mut() else {
                continue;
            };
            let area = Rect {
                x: table.x,
                y: table.y,
                w: table.w,
                h: table.h,
            };
            let row_fill = rgb_or_white(&table.row_fill);
            let body_fills: Vec<[f64; 3]> = ctx
                .backdrops(background, below, area)
                .into_iter()
                .map(|backdrop| theme::composite(row_fill, TABLE_ROW_FILL_ALPHA, backdrop))
                .collect();
            let header_fills = [rgb_or_white(&table.header_fill)];
            table.header_text =
                theme::readable_text_color(&table.header_text, &alternatives, &header_fills);
            let body_text = theme::readable_text_color(&table.text_color, &alternatives, &body_fills);
            if body_text != table.text_color {
                if let Some(path) = tone.explicit.as_deref() {
                    let ratio = theme::text_contrast(&table.text_color, &body_fills).unwrap_or(1.0);
                    let message = format!(
                        "Table text color {} has only {ratio:.1}:1 contrast against the row fill (target {:.1}:1) — rendered in {body_text} instead.",
                        table.text_color,
                        theme::TEXT_CONTRAST_TARGET
                    );
                    self.out.push(NOTE, locate(self.file, path), message);
                }
                table.text_color = body_text;
            }
        }
    }

    fn furniture(&self, layout: &str, index: usize, parts: &mut SlideParts) {
        if matches!(layout, "cover" | "ending" | "image-full") {
            return;
        }
        let ctx = self.ctx;
        let muted = ctx.token("muted");
        let caption = |id: String, rect: Rect, align: &str, text: String| {
            RenderBlock::Text(RenderTextBlock {
                id,
                x: rect.x,
                y: rect.y,
                w: rect.w,
                h: rect.h,
                align: align.to_string(),
                valign: "top".to_string(),
                line_spacing: 1.0,
                paragraphs: vec![RenderParagraph {
                    bullet: false,
                    level: 0,
                    bullet_char: None,
                    space_before: 0.0,
                    runs: vec![RenderRun {
                        text,
                        bold: false,
                        italic: false,
                        color: muted.clone(),
                        size: 22.0,
                        font: "body".to_string(),
                    }],
                }],
            })
        };
        parts.ids.remove("_page");
        parts.ids.remove("_footer");
        if ctx.manifest.page_numbers.unwrap_or(true) {
            let id = parts.claim_id("_page");
            parts.blocks.push(caption(
                id,
                Rect {
                    x: ctx.stage_w - 320.0,
                    y: 1006.0,
                    w: 200.0,
                    h: 44.0,
                },
                "right",
                format!("{:02} / {:02}", index + 1, ctx.manifest.slides.len()),
            ));
        }
        if let Some(footer) = ctx.manifest.footer.as_deref() {
            let id = parts.claim_id("_footer");
            parts.blocks.push(caption(
                id,
                Rect {
                    x: 120.0,
                    y: 1006.0,
                    w: ctx.stage_w - 480.0,
                    h: 44.0,
                },
                "left",
                footer.to_string(),
            ));
        }
    }
}

enum SpecFile {
    Missing,
    Unreadable(String),
    Parsed(Value),
}

fn read_spec(path: &Path) -> SpecFile {
    let bytes = match std::fs::read(path) {
        Ok(bytes) => bytes,
        Err(error) if error.kind() == std::io::ErrorKind::NotFound => return SpecFile::Missing,
        Err(error) => return SpecFile::Unreadable(format!("Cannot read the file: {error}.")),
    };
    let Ok(text) = String::from_utf8(bytes) else {
        return SpecFile::Unreadable(
            "The file is not valid UTF-8 — save it as UTF-8 JSON.".to_string(),
        );
    };
    let body = text.trim_start_matches('\u{feff}');
    if body.trim().is_empty() {
        return SpecFile::Unreadable("The file is empty — write the JSON spec.".to_string());
    }
    match serde_json::from_str::<Value>(body) {
        Ok(value) => SpecFile::Parsed(value),
        Err(error) => SpecFile::Unreadable(format!("Invalid JSON: {error}.")),
    }
}

fn load_manifest(deck_dir: &Path, out: &mut CompileOutcome) -> Option<DeckManifest> {
    let value = match read_spec(&deck_dir.join(MANIFEST_FILE)) {
        SpecFile::Parsed(value) => value,
        SpecFile::Missing => {
            out.push(
                BLOCKING,
                MANIFEST_FILE,
                "deck.json not found in the deck directory — write the deck manifest first.",
            );
            return None;
        }
        SpecFile::Unreadable(reason) => {
            out.push(BLOCKING, MANIFEST_FILE, reason);
            return None;
        }
    };
    let mut issues = Vec::new();
    let manifest = spec::parse_manifest(&value, &mut issues);
    out.absorb(MANIFEST_FILE, issues);
    manifest
}

fn font_override(font: Option<&At<String>>, out: &mut CompileOutcome) -> Option<String> {
    let font = font?;
    let family = font_family(&font.value);
    if family.is_none() {
        out.push(
            WARNING,
            locate(MANIFEST_FILE, &font.path),
            format!(
                "`{}` is not a usable font family name — using the theme font.",
                font.value
            ),
        );
    }
    family
}

fn deck_settings(manifest: &DeckManifest, out: &mut CompileOutcome) -> DeckSettings {
    let theme_id = match manifest.theme.as_ref() {
        Some(given) if theme::is_known_theme(&given.value) => given.value.as_str(),
        Some(given) => {
            out.push(
                WARNING,
                locate(MANIFEST_FILE, &given.path),
                format!(
                    "Unknown theme `{}` — falling back to `{}`. Available: {}.",
                    given.value,
                    theme::DEFAULT_THEME_ID,
                    theme::THEMES
                        .iter()
                        .map(|t| t.id)
                        .collect::<Vec<_>>()
                        .join(", ")
                ),
            );
            theme::DEFAULT_THEME_ID
        }
        None => theme::DEFAULT_THEME_ID,
    };

    let aspect = manifest
        .aspect
        .as_ref()
        .map(|given| normalize_aspect(&given.value));
    if let (Some(given), Some(normalized)) = (manifest.aspect.as_ref(), aspect.as_deref()) {
        if !matches!(normalized, "16:9" | "4:3") {
            out.push(
                WARNING,
                locate(MANIFEST_FILE, &given.path),
                format!(
                    "Unknown aspect `{}` — using 16:9 (supported: 16:9, 4:3).",
                    given.value
                ),
            );
        }
    }
    let (stage_w, stage_h) = stage_for_aspect(aspect.as_deref());

    let mut overrides = BTreeMap::new();
    for entry in &manifest.palette {
        let Some(token) = theme::palette_token(&entry.token) else {
            out.push(
                WARNING,
                locate(MANIFEST_FILE, &entry.path),
                format!(
                    "Unknown palette token `{}` — ignored (tokens: {}).",
                    entry.token,
                    theme::PALETTE_TOKENS.join(", ")
                ),
            );
            continue;
        };
        match theme::normalize_hex(&entry.value) {
            Some(hex) => {
                overrides.insert(token.to_string(), hex);
            }
            None => out.push(
                WARNING,
                locate(MANIFEST_FILE, &entry.path),
                format!(
                    "Palette value `{}` is not a hex color such as #FF6A00 — ignored.",
                    entry.value
                ),
            ),
        }
    }

    let title = match manifest.title.as_deref() {
        Some(title) => single_line(title),
        None => {
            out.push(
                WARNING,
                locate(MANIFEST_FILE, "$.title"),
                "`title` is missing — set the deck title.",
            );
            "Slide deck".to_string()
        }
    };

    let transition = match manifest.transition.as_ref() {
        Some(given) => {
            let lowered = given.value.to_ascii_lowercase();
            if matches!(lowered.as_str(), "none" | "subtle" | "cinematic") {
                lowered
            } else {
                out.push(
                    WARNING,
                    locate(MANIFEST_FILE, &given.path),
                    format!(
                        "Unknown transition `{}` — using `subtle` (supported: none, subtle, cinematic).",
                        given.value
                    ),
                );
                "subtle".to_string()
            }
        }
        None => "subtle".to_string(),
    };

    DeckSettings {
        theme: theme::theme_for(theme_id),
        stage_w,
        stage_h,
        overrides,
        title,
        transition,
        heading_font: font_override(manifest.heading_font.as_ref(), out),
        body_font: font_override(manifest.body_font.as_ref(), out),
    }
}

fn compile_slides(
    manifest: &DeckManifest,
    ctx: &ResolveCtx<'_>,
    media: &mut MediaLibrary,
    out: &mut CompileOutcome,
) -> Vec<RenderSlide> {
    let mut slides = Vec::new();
    let mut seen = HashSet::new();
    for (index, entry) in manifest.slides.iter().enumerate() {
        let slide_id = entry.value.as_str();
        if !seen.insert(slide_id.to_lowercase()) {
            out.push(
                WARNING,
                locate(MANIFEST_FILE, &entry.path),
                format!("Duplicate slide id `{slide_id}` in `slides` — the repeat is skipped."),
            );
            continue;
        }
        let file = format!("{SLIDES_DIR}/{slide_id}.json");
        let slide_path = ctx
            .deck_dir
            .join(SLIDES_DIR)
            .join(format!("{slide_id}.json"));
        let value = match read_spec(&slide_path) {
            SpecFile::Parsed(value) => value,
            SpecFile::Missing => {
                out.pending_slides.push(slide_id.to_string());
                continue;
            }
            SpecFile::Unreadable(reason) => {
                out.push(BLOCKING, file, reason);
                continue;
            }
        };
        let mut issues = Vec::new();
        let parsed = spec::parse_slide(&value, &mut issues);
        out.absorb(&file, issues);
        let Some(slide_spec) = parsed else {
            continue;
        };
        let mut compiler = SlideCompiler {
            ctx,
            media: &mut *media,
            out: &mut *out,
            file: &file,
        };
        if let Some(slide) = compiler.compile(slide_id, index, &slide_spec) {
            slides.push(slide);
        }
    }
    slides
}

fn replace_if_changed(path: &Path, bytes: &[u8]) -> std::io::Result<()> {
    let same_size = std::fs::metadata(path)
        .map(|meta| meta.len() == bytes.len() as u64)
        .unwrap_or(false);
    if same_size && std::fs::read(path).is_ok_and(|existing| existing == bytes) {
        return Ok(());
    }
    crate::util::atomic_write(path, bytes)
}

fn pptx_replace_failure(path: &Path, error: &std::io::Error) -> String {
    let shown = shown_path(path);
    let locked = cfg!(windows) && matches!(error.raw_os_error(), Some(5 | 32 | 33));
    if locked {
        format!(
            "`{shown}` could not be replaced because another program has it open (most likely PowerPoint). The existing file was left untouched and is now out of date; the canvas preview (`{RENDER_FILE}`) is up to date. Close the presentation and run `deck_compile` again to refresh the PPTX. ({error})"
        )
    } else {
        format!(
            "`{shown}` could not be written ({error}). The existing file, if any, was left untouched; the canvas preview (`{RENDER_FILE}`) is up to date."
        )
    }
}

fn write_outputs(
    deck_dir: &Path,
    workspace: &Path,
    render: &RenderDeck,
    media: &mut MediaLibrary,
    out: &mut CompileOutcome,
) {
    let json = match serde_json::to_string_pretty(render) {
        Ok(json) => json,
        Err(error) => {
            out.push(
                BLOCKING,
                RENDER_FILE,
                format!("Failed to serialize the render model: {error}."),
            );
            out.blocked = true;
            return;
        }
    };
    let render_path = deck_dir.join(RENDER_FILE);
    if let Err(error) = replace_if_changed(&render_path, json.as_bytes()) {
        out.push(
            BLOCKING,
            RENDER_FILE,
            format!(
                "Failed to write the render model `{}`: {error}.",
                shown_path(&render_path)
            ),
        );
        out.blocked = true;
        return;
    }
    out.render_written = true;

    let pptx_path = deck_dir.join(PPTX_FILE);
    let bytes = match pptx::build_render_pptx(render, workspace, media) {
        Ok(bytes) => bytes,
        Err(error) => {
            out.push(
                WARNING,
                PPTX_FILE,
                format!(
                    "The PPTX could not be generated ({error}); `{}` was left untouched. The canvas preview (`{RENDER_FILE}`) is up to date.",
                    shown_path(&pptx_path)
                ),
            );
            return;
        }
    };
    match replace_if_changed(&pptx_path, &bytes) {
        Ok(()) => {
            out.pptx_written = true;
            out.pptx_path = Some(pptx_path);
        }
        Err(error) => out.push(WARNING, PPTX_FILE, pptx_replace_failure(&pptx_path, &error)),
    }
}

fn run_compile(deck_dir: &Path, workspace: &Path, out: &mut CompileOutcome) {
    let Some(manifest) = load_manifest(deck_dir, out) else {
        out.blocked = true;
        return;
    };
    out.declared_slides = manifest.slides.len();
    if manifest.slides.is_empty() {
        if out.count(BLOCKING) == 0 {
            out.push(
                BLOCKING,
                locate(MANIFEST_FILE, "$.slides"),
                "`slides` is empty or missing — list the slide ids in presentation order.",
            );
        }
        out.blocked = true;
        return;
    }
    let settings = deck_settings(&manifest, out);
    let heading_latin = settings
        .heading_font
        .clone()
        .unwrap_or_else(|| settings.theme.heading_latin.to_string());
    let body_latin = settings
        .body_font
        .clone()
        .unwrap_or_else(|| settings.theme.body_latin.to_string());
    let heading_css = css_font_stack(settings.heading_font.as_deref(), settings.theme.heading_css);
    let body_css = css_font_stack(settings.body_font.as_deref(), settings.theme.body_css);
    let ctx = ResolveCtx {
        theme: settings.theme,
        overrides: &settings.overrides,
        stage_w: f64::from(settings.stage_w),
        stage_h: f64::from(settings.stage_h),
        stage_rows: settings.stage_h,
        slot_scale: f64::from(settings.stage_w) / 1920.0,
        deck_dir,
        workspace,
        manifest: &manifest,
        body_latin: &body_latin,
        body_css: &body_css,
    };
    let mut media = MediaLibrary::new();
    let slides = compile_slides(&manifest, &ctx, &mut media, out);
    out.slide_count = slides.len();
    if slides.is_empty() {
        if out.pending_slides.is_empty() && out.count(BLOCKING) == 0 {
            out.push(
                BLOCKING,
                locate(MANIFEST_FILE, "$.slides"),
                "None of the listed slides could be compiled.",
            );
        }
        out.blocked = out.count(BLOCKING) > 0;
        return;
    }
    if slides.len() < 3 && out.pending_slides.is_empty() {
        out.push(
            WARNING,
            MANIFEST_FILE,
            format!(
                "Only {} slide(s) compiled — a complete deck needs at least cover, content and ending.",
                slides.len()
            ),
        );
    }
    let render = RenderDeck {
        version: 1,
        title: settings.title.clone(),
        theme: settings.theme.id.to_string(),
        stage_w: settings.stage_w,
        stage_h: settings.stage_h,
        transition: settings.transition.clone(),
        accent: ctx.token("accent"),
        fonts: RenderFonts {
            heading_latin,
            heading_ea: settings.theme.heading_ea.to_string(),
            body_latin: body_latin.clone(),
            body_ea: settings.theme.body_ea.to_string(),
            heading_css,
            body_css: body_css.clone(),
        },
        slides,
    };
    write_outputs(deck_dir, workspace, &render, &mut media, out);
}

fn deck_lock(deck_dir: &Path) -> Arc<Mutex<()>> {
    static LOCKS: OnceLock<Mutex<HashMap<PathBuf, Arc<Mutex<()>>>>> = OnceLock::new();
    let key = std::fs::canonicalize(deck_dir).unwrap_or_else(|_| deck_dir.to_path_buf());
    let mut locks = LOCKS
        .get_or_init(|| Mutex::new(HashMap::new()))
        .lock()
        .unwrap_or_else(PoisonError::into_inner);
    Arc::clone(locks.entry(key).or_default())
}

fn write_report(deck_dir: &Path, out: &CompileOutcome) {
    let findings: Vec<Value> = out
        .findings
        .iter()
        .map(|finding| {
            serde_json::json!({
                "severity": finding.severity,
                "location": finding.location,
                "message": finding.message,
            })
        })
        .collect();
    let report = serde_json::json!({
        "blocked": out.blocked,
        "renderWritten": out.render_written,
        "pptxWritten": out.pptx_written,
        "slideCount": out.slide_count,
        "declaredSlides": out.declared_slides,
        "pendingSlides": out.pending_slides,
        "findings": findings,
    });
    let Ok(bytes) = serde_json::to_vec_pretty(&report) else {
        return;
    };
    if let Err(error) = replace_if_changed(&deck_dir.join(REPORT_FILE), &bytes) {
        tracing::debug!(
            target: "document.deck",
            deck_dir = %shown_path(deck_dir),
            error = %error,
            "failed to write the deck compile report"
        );
    }
}

pub fn compile_deck(deck_dir: &Path, workspace: &Path) -> CompileOutcome {
    let lock = deck_lock(deck_dir);
    let _guard = lock.lock().unwrap_or_else(PoisonError::into_inner);
    let mut out = CompileOutcome::default();
    run_compile(deck_dir, workspace, &mut out);
    out.seal();
    if deck_dir.is_dir() {
        write_report(deck_dir, &out);
    }
    out
}

pub fn compile_deck_quiet(deck_dir: &Path, workspace: &Path) {
    let _ = compile_deck(deck_dir, workspace);
}
