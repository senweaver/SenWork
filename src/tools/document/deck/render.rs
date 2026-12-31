// SPDX-License-Identifier: MIT
// Copyright (c) 2025-2026 SenWeaver
// Licensed under the MIT License.

use serde::Serialize;

pub const TABLE_ROW_FILL_ALPHA: f64 = 0.6;
pub const TABLE_HAIRLINE_ALPHA: f64 = 0.7;

pub fn dash_pattern(dash: &str) -> &'static [f64] {
    match dash {
        "dash" => &[4.0, 3.0],
        "dot" => &[1.0, 1.0],
        "dashDot" => &[4.0, 3.0, 1.0, 3.0],
        "longDash" => &[8.0, 3.0],
        _ => &[],
    }
}

pub fn arrow_head_size(stroke_width: f64, stage_h: u32) -> f64 {
    let two_points = 25_400.0 * f64::from(stage_h.max(1)) / 6_858_000.0;
    3.0 * stroke_width.max(two_points)
}

#[derive(Debug, Clone, Serialize)]
#[serde(rename_all = "camelCase")]
pub struct RenderDeck {
    pub version: u32,
    pub title: String,
    pub theme: String,
    pub stage_w: u32,
    pub stage_h: u32,
    pub transition: String,
    pub accent: String,
    pub fonts: RenderFonts,
    pub slides: Vec<RenderSlide>,
}

#[derive(Debug, Clone, Serialize)]
#[serde(rename_all = "camelCase")]
pub struct RenderFonts {
    pub heading_latin: String,
    pub heading_ea: String,
    pub body_latin: String,
    pub body_ea: String,
    pub heading_css: String,
    pub body_css: String,
}

#[derive(Debug, Clone, Serialize)]
#[serde(rename_all = "camelCase")]
pub struct RenderSlide {
    pub id: String,
    pub layout: String,
    pub background: RenderBackground,
    #[serde(skip_serializing_if = "Option::is_none")]
    pub notes: Option<String>,
    pub blocks: Vec<RenderBlock>,
}

#[derive(Debug, Clone, Serialize)]
#[serde(rename_all = "camelCase", tag = "kind")]
pub enum RenderBackground {
    Color { color: String },
    Gradient { from: String, to: String, angle: f64 },
    Image { src: String },
}

#[derive(Debug, Clone, Serialize)]
#[serde(rename_all = "camelCase", tag = "kind")]
pub enum RenderBlock {
    Text(RenderTextBlock),
    Image(RenderImageBlock),
    Shape(RenderShapeBlock),
    Table(RenderTableBlock),
}

#[derive(Debug, Clone, Serialize)]
#[serde(rename_all = "camelCase")]
pub struct RenderTextBlock {
    pub id: String,
    pub x: f64,
    pub y: f64,
    pub w: f64,
    pub h: f64,
    pub align: String,
    pub valign: String,
    pub line_spacing: f64,
    pub paragraphs: Vec<RenderParagraph>,
}

#[derive(Debug, Clone, Serialize)]
#[serde(rename_all = "camelCase")]
pub struct RenderParagraph {
    pub bullet: bool,
    pub level: u8,
    #[serde(skip_serializing_if = "Option::is_none")]
    pub bullet_char: Option<String>,
    pub space_before: f64,
    pub runs: Vec<RenderRun>,
}

#[derive(Debug, Clone, Serialize)]
#[serde(rename_all = "camelCase")]
pub struct RenderRun {
    pub text: String,
    pub bold: bool,
    pub italic: bool,
    pub color: String,
    pub size: f64,
    pub font: String,
}

#[derive(Debug, Clone, Serialize)]
#[serde(rename_all = "camelCase")]
pub struct RenderImageBlock {
    pub id: String,
    pub x: f64,
    pub y: f64,
    pub w: f64,
    pub h: f64,
    pub src: String,
    pub fit: String,
    pub radius: f64,
}

#[derive(Debug, Clone, Serialize)]
#[serde(rename_all = "camelCase")]
pub struct RenderShapeBlock {
    pub id: String,
    pub x: f64,
    pub y: f64,
    pub w: f64,
    pub h: f64,
    pub shape: String,
    pub radius: f64,
    #[serde(skip_serializing_if = "Option::is_none")]
    pub fill: Option<RenderPaint>,
    #[serde(skip_serializing_if = "Option::is_none")]
    pub stroke: Option<RenderStroke>,
    #[serde(skip_serializing_if = "Option::is_none")]
    pub line: Option<RenderLine>,
}

#[derive(Debug, Clone, Serialize)]
#[serde(rename_all = "camelCase")]
pub struct RenderLine {
    pub x1: f64,
    pub y1: f64,
    pub x2: f64,
    pub y2: f64,
    pub dash: String,
    #[serde(skip_serializing_if = "Vec::is_empty")]
    pub dash_array: Vec<f64>,
    pub start_arrow: String,
    pub end_arrow: String,
    pub arrow_size: f64,
}

impl RenderLine {
    pub fn along_frame(x: f64, y: f64, w: f64, h: f64, stroke_width: f64) -> Self {
        let (x1, y1, x2, y2) = if w >= h {
            (x, y + h / 2.0, x + w, y + h / 2.0)
        } else {
            (x + stroke_width / 2.0, y, x + stroke_width / 2.0, y + h)
        };
        Self {
            x1,
            y1,
            x2,
            y2,
            dash: "solid".to_string(),
            dash_array: Vec::new(),
            start_arrow: "none".to_string(),
            end_arrow: "none".to_string(),
            arrow_size: 0.0,
        }
    }
}

#[derive(Debug, Clone, Serialize)]
#[serde(rename_all = "camelCase")]
pub struct RenderPaint {
    pub color: String,
    pub alpha: f64,
}

#[derive(Debug, Clone, Serialize)]
#[serde(rename_all = "camelCase")]
pub struct RenderStroke {
    pub color: String,
    pub width: f64,
    pub alpha: f64,
}

#[derive(Debug, Clone, Serialize)]
#[serde(rename_all = "camelCase")]
pub struct RenderTableBlock {
    pub id: String,
    pub x: f64,
    pub y: f64,
    pub w: f64,
    pub h: f64,
    pub col_fracs: Vec<f64>,
    pub header_row: bool,
    pub rows: Vec<Vec<String>>,
    pub size: f64,
    pub text_color: String,
    pub header_fill: String,
    pub header_text: String,
    pub row_fill: String,
    pub hairline: String,
    pub font_css: String,
    pub font_latin: String,
    pub font_ea: String,
}
