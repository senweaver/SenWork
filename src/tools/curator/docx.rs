// SPDX-License-Identifier: MIT
// Copyright (c) 2025-2026 SenWeaver
// Licensed under the MIT License.

use super::state::CuratorTemplateKind;
use docx_rs::{
    AbstractNumbering, AlignmentType, BorderType, BreakType, Docx, FieldCharType, Footer, Header,
    Hyperlink, HyperlinkType, IndentLevel, InstrNUMPAGES, InstrPAGE, InstrText, Level, LevelJc,
    LevelOverride, LevelText, LineSpacing, LineSpacingType, NumberFormat, Numbering, NumberingId,
    PageMargin, Paragraph, Pic, Run, RunFonts, Shading, SpecialIndentType, Start, Style,
    StyleType, Table, TableBorder, TableBorderPosition, TableBorders, TableCell, TableLayoutType,
    TableOfContents, TableOfContentsItem, TableRow,
};
use std::collections::HashMap;
use std::path::{Path, PathBuf};

pub fn render_docx(
    markdown: &str,
    template: CuratorTemplateKind,
    output_path: &Path,
) -> anyhow::Result<()> {
    render_docx_with_diagrams(markdown, template, output_path, &[])
}

pub fn render_docx_with_diagrams(
    markdown: &str,
    template: CuratorTemplateKind,
    output_path: &Path,
    diagrams: &[(String, std::path::PathBuf)],
) -> anyhow::Result<()> {
    render_with_typography(markdown, template, typography_for(template), output_path, diagrams)
}

#[derive(Debug, Clone, Copy, PartialEq, Eq)]
pub enum OfficeDocStyle {
    Standard,
    Report,
    Official,
    Paper,
}

impl OfficeDocStyle {
    pub fn parse(raw: &str) -> Option<Self> {
        match raw.trim().to_ascii_lowercase().as_str() {
            "standard" | "business" | "default" => Some(Self::Standard),
            "report" => Some(Self::Report),
            "official" | "gov" | "government" => Some(Self::Official),
            "paper" | "academic" => Some(Self::Paper),
            _ => None,
        }
    }
}

#[derive(Debug, Clone, Copy)]
pub struct OfficeDocOptions {
    pub style: OfficeDocStyle,
    pub toc: Option<bool>,
    pub cover: Option<bool>,
}

fn has_cjk(text: &str) -> bool {
    text.chars().any(|c| {
        matches!(c as u32, 0x3040..=0x30FF | 0x3400..=0x4DBF | 0x4E00..=0x9FFF | 0xAC00..=0xD7AF)
    })
}

pub fn render_office_docx(
    markdown: &str,
    output_path: &Path,
    options: OfficeDocOptions,
) -> anyhow::Result<()> {
    let cjk = has_cjk(markdown);
    let (template, mut typo) = match options.style {
        OfficeDocStyle::Standard => {
            let mut typo = typography_for(CuratorTemplateKind::TechReport);
            typo.include_cover_page = false;
            typo.include_toc = false;
            typo.first_page_different = false;
            typo.margin_left = 1440;
            typo.margin_right = 1440;
            typo.body_first_line_indent = if cjk { 480 } else { 0 };
            (CuratorTemplateKind::TechReport, typo)
        }
        OfficeDocStyle::Report => (
            CuratorTemplateKind::TechReport,
            typography_for(CuratorTemplateKind::TechReport),
        ),
        OfficeDocStyle::Official => (
            CuratorTemplateKind::PaperGb7714,
            typography_for(CuratorTemplateKind::PaperGb7714),
        ),
        OfficeDocStyle::Paper => (
            CuratorTemplateKind::PaperImrad,
            typography_for(CuratorTemplateKind::PaperImrad),
        ),
    };
    if cjk {
        typo.toc_title = "\u{76ee}\u{5f55}";
    }
    if let Some(toc) = options.toc {
        typo.include_toc = toc;
    }
    if let Some(cover) = options.cover {
        typo.include_cover_page = cover;
        typo.first_page_different = cover;
    }
    render_with_typography(markdown, template, typo, output_path, &[])
}

fn render_with_typography(
    markdown: &str,
    template: CuratorTemplateKind,
    typo: Typography,
    output_path: &Path,
    diagrams: &[(String, std::path::PathBuf)],
) -> anyhow::Result<()> {
    let source = markdown.strip_prefix('\u{feff}').unwrap_or(markdown);
    let lines = source_lines(source);
    let blocks = parse_blocks(&lines, 0);
    let meta = extract_metadata(&lines, &blocks, template);

    let mut renderer =
        DocumentRenderer::new(typo, template, output_path.parent(), diagrams, &blocks);
    renderer.render_document(&blocks);
    let DocumentRenderer {
        elements,
        numberings,
        toc_entries,
        ..
    } = renderer;

    let mut doc = Docx::new()
        .default_fonts(run_fonts(typo.body_font_ascii, typo.body_font_east))
        .default_size(typo.body_size_hp)
        .default_line_spacing(
            LineSpacing::new()
                .line(typo.line_spacing_twips)
                .line_rule(LineSpacingType::Auto),
        )
        .page_size(typo.page_width_twips, typo.page_height_twips)
        .page_margin(
            PageMargin::new()
                .top(typo.margin_top)
                .bottom(typo.margin_bottom)
                .left(typo.margin_left)
                .right(typo.margin_right)
                .header(typo.margin_header)
                .footer(typo.margin_footer),
        );

    doc = register_paragraph_styles(doc, &typo);
    doc = register_numbering_definitions(doc);
    for numbering in numberings {
        doc = doc.add_numbering(numbering);
    }

    doc = doc.header(build_header(&meta, &typo));
    doc = doc.footer(build_footer(&typo));

    if typo.first_page_different {
        doc = doc.title_pg();
        doc = doc.first_header(Header::new().add_paragraph(Paragraph::new()));
        doc = doc.first_footer(Footer::new().add_paragraph(Paragraph::new()));
    }

    if typo.include_cover_page {
        for paragraph in cover_page_paragraphs(&meta, &typo) {
            doc = doc.add_paragraph(paragraph);
        }
        doc = doc.add_paragraph(page_break_paragraph());
    }

    if typo.include_toc && !toc_entries.is_empty() {
        doc = doc.add_paragraph(toc_title_paragraph(&typo));
        doc = doc.add_table_of_contents(table_of_contents(toc_entries));
        doc = doc.add_paragraph(page_break_paragraph());
    }

    for element in elements {
        doc = match element {
            BodyElement::Paragraph(paragraph) => doc.add_paragraph(*paragraph),
            BodyElement::Table(table) => doc.add_table(*table),
        };
    }

    if let Some(parent) = output_path.parent() {
        std::fs::create_dir_all(parent)?;
    }
    let mut buffer = std::io::Cursor::new(Vec::new());
    doc.build().pack(&mut buffer)?;
    crate::util::atomic_write(output_path, buffer.get_ref())?;
    crate::session::record_write_for_current_session(output_path);
    Ok(())
}

#[derive(Debug, Clone, Copy)]
struct Typography {
    body_font_ascii: &'static str,
    body_font_east: &'static str,
    heading_font_ascii: &'static str,
    heading_font_east: &'static str,
    code_font: &'static str,
    code_font_east: &'static str,
    title_size_hp: usize,
    h1_size_hp: usize,
    h2_size_hp: usize,
    h3_size_hp: usize,
    body_size_hp: usize,
    code_size_hp: usize,
    line_spacing_twips: i32,
    page_width_twips: u32,
    page_height_twips: u32,
    margin_top: i32,
    margin_bottom: i32,
    margin_left: i32,
    margin_right: i32,
    margin_header: i32,
    margin_footer: i32,
    body_first_line_indent: i32,
    include_cover_page: bool,
    include_toc: bool,
    first_page_different: bool,
    running_head_uppercase: bool,
    toc_title: &'static str,
}

const A4_WIDTH: u32 = 11906;
const A4_HEIGHT: u32 = 16838;
const LETTER_WIDTH: u32 = 12240;
const LETTER_HEIGHT: u32 = 15840;
const INCH: i32 = 1440;

const EAST_ASIA_BODY_FONT: &str = "\u{5b8b}\u{4f53}";
const EAST_ASIA_HEADING_FONT: &str = "\u{9ed1}\u{4f53}";
const EAST_ASIA_CODE_FONT: &str = "\u{65b0}\u{5b8b}\u{4f53}";
const SYMBOL_FONT: &str = "Segoe UI Symbol";

const BULLET_ABSTRACT_NUM_ID: usize = 10;
const ORDERED_PERIOD_ABSTRACT_NUM_ID: usize = 11;
const ORDERED_PAREN_ABSTRACT_NUM_ID: usize = 12;
const BULLET_NUM_ID: usize = 10;
const FIRST_ORDERED_NUM_ID: usize = 100;
const LIST_LEVEL_COUNT: usize = 9;
const LIST_BASE_INDENT: i32 = 720;
const LIST_NESTED_INDENT: i32 = 480;
const LIST_HANGING_INDENT: i32 = 360;
const MAX_ORDERED_START: usize = 32767;
const BULLET_GLYPHS: [&str; 3] = ["\u{2022}", "\u{25e6}", "\u{25aa}"];
const CHECKED_BOX: &str = "\u{2611}";
const UNCHECKED_BOX: &str = "\u{2610}";

const QUOTE_INDENT: i32 = 480;
const MIN_TEXT_WIDTH: i32 = 2880;
const MAX_LABEL_CHARS: usize = 40;
const MAX_CONTAINER_DEPTH: usize = 12;
const MIN_CONTENT_WEIGHT_FOR_PAGE_BREAK: usize = 200;
const CODE_TAB_WIDTH: usize = 4;

const HEADER_FOOTER_SIZE_HP: usize = 18;
const RUNNING_HEAD_MAX_CHARS: usize = 50;
const TOC_TITLE_STYLE_ID: &str = "TocTitle";
const TOC_TITLE_STYLE_NAME: &str = "TOC Heading";

const LINK_COLOR: &str = "0563C1";
const CAPTION_COLOR: &str = "666666";
const FOOTER_COLOR: &str = "999999";
const MAX_LINK_CHARS: usize = 2048;
const LINK_SCHEMES: [&str; 6] = ["http", "https", "mailto", "ftp", "ftps", "tel"];
const LINK_SAFE_PUNCTUATION: &str = "-._~:/?#[]@!$&'()*+,;=";

fn figure_caption_word(template: CuratorTemplateKind) -> &'static str {
    match template {
        CuratorTemplateKind::PaperGb7714
        | CuratorTemplateKind::SolutionFunctional
        | CuratorTemplateKind::SolutionGb8567_2006
        | CuratorTemplateKind::SolutionGb8567_1988 => "\u{56fe}",
        _ => "Figure",
    }
}

fn typography_for(template: CuratorTemplateKind) -> Typography {
    match template {
        CuratorTemplateKind::PaperApa => Typography {
            body_font_ascii: "Times New Roman",
            body_font_east: EAST_ASIA_BODY_FONT,
            heading_font_ascii: "Times New Roman",
            heading_font_east: EAST_ASIA_HEADING_FONT,
            code_font: "Consolas",
            code_font_east: EAST_ASIA_CODE_FONT,
            title_size_hp: 24,
            h1_size_hp: 24,
            h2_size_hp: 24,
            h3_size_hp: 24,
            body_size_hp: 24,
            code_size_hp: 20,
            line_spacing_twips: 480,
            page_width_twips: LETTER_WIDTH,
            page_height_twips: LETTER_HEIGHT,
            margin_top: INCH,
            margin_bottom: INCH,
            margin_left: INCH,
            margin_right: INCH,
            margin_header: 720,
            margin_footer: 720,
            body_first_line_indent: 720,
            include_cover_page: true,
            include_toc: false,
            first_page_different: true,
            running_head_uppercase: true,
            toc_title: "Table of Contents",
        },
        CuratorTemplateKind::PaperMla => Typography {
            body_font_ascii: "Times New Roman",
            body_font_east: EAST_ASIA_BODY_FONT,
            heading_font_ascii: "Times New Roman",
            heading_font_east: EAST_ASIA_HEADING_FONT,
            code_font: "Consolas",
            code_font_east: EAST_ASIA_CODE_FONT,
            title_size_hp: 24,
            h1_size_hp: 24,
            h2_size_hp: 24,
            h3_size_hp: 24,
            body_size_hp: 24,
            code_size_hp: 20,
            line_spacing_twips: 480,
            page_width_twips: LETTER_WIDTH,
            page_height_twips: LETTER_HEIGHT,
            margin_top: INCH,
            margin_bottom: INCH,
            margin_left: INCH,
            margin_right: INCH,
            margin_header: 720,
            margin_footer: 720,
            body_first_line_indent: 720,
            include_cover_page: false,
            include_toc: false,
            first_page_different: false,
            running_head_uppercase: false,
            toc_title: "Table of Contents",
        },
        CuratorTemplateKind::PaperChicago => Typography {
            body_font_ascii: "Times New Roman",
            body_font_east: EAST_ASIA_BODY_FONT,
            heading_font_ascii: "Times New Roman",
            heading_font_east: EAST_ASIA_HEADING_FONT,
            code_font: "Consolas",
            code_font_east: EAST_ASIA_CODE_FONT,
            title_size_hp: 24,
            h1_size_hp: 24,
            h2_size_hp: 24,
            h3_size_hp: 24,
            body_size_hp: 24,
            code_size_hp: 20,
            line_spacing_twips: 480,
            page_width_twips: LETTER_WIDTH,
            page_height_twips: LETTER_HEIGHT,
            margin_top: INCH,
            margin_bottom: INCH,
            margin_left: INCH,
            margin_right: INCH,
            margin_header: 720,
            margin_footer: 720,
            body_first_line_indent: 720,
            include_cover_page: true,
            include_toc: false,
            first_page_different: true,
            running_head_uppercase: false,
            toc_title: "Table of Contents",
        },
        CuratorTemplateKind::PaperImrad => Typography {
            body_font_ascii: "Times New Roman",
            body_font_east: EAST_ASIA_BODY_FONT,
            heading_font_ascii: "Times New Roman",
            heading_font_east: EAST_ASIA_HEADING_FONT,
            code_font: "Consolas",
            code_font_east: EAST_ASIA_CODE_FONT,
            title_size_hp: 28,
            h1_size_hp: 28,
            h2_size_hp: 26,
            h3_size_hp: 24,
            body_size_hp: 24,
            code_size_hp: 20,
            line_spacing_twips: 480,
            page_width_twips: LETTER_WIDTH,
            page_height_twips: LETTER_HEIGHT,
            margin_top: INCH,
            margin_bottom: INCH,
            margin_left: INCH,
            margin_right: INCH,
            margin_header: 720,
            margin_footer: 720,
            body_first_line_indent: 0,
            include_cover_page: false,
            include_toc: false,
            first_page_different: false,
            running_head_uppercase: false,
            toc_title: "Table of Contents",
        },
        CuratorTemplateKind::PaperGb7714 => Typography {
            body_font_ascii: "Times New Roman",
            body_font_east: EAST_ASIA_BODY_FONT,
            heading_font_ascii: "Times New Roman",
            heading_font_east: EAST_ASIA_HEADING_FONT,
            code_font: "Consolas",
            code_font_east: EAST_ASIA_CODE_FONT,
            title_size_hp: 44,
            h1_size_hp: 32,
            h2_size_hp: 28,
            h3_size_hp: 24,
            body_size_hp: 24,
            code_size_hp: 20,
            line_spacing_twips: 360,
            page_width_twips: A4_WIDTH,
            page_height_twips: A4_HEIGHT,
            margin_top: 1440,
            margin_bottom: 1440,
            margin_left: 1800,
            margin_right: 1800,
            margin_header: 851,
            margin_footer: 992,
            body_first_line_indent: 480,
            include_cover_page: true,
            include_toc: true,
            first_page_different: true,
            running_head_uppercase: false,
            toc_title: "\u{76ee}\u{5f55}",
        },
        CuratorTemplateKind::SolutionFunctional
        | CuratorTemplateKind::SolutionGb8567_2006
        | CuratorTemplateKind::SolutionGb8567_1988 => Typography {
            body_font_ascii: "Times New Roman",
            body_font_east: EAST_ASIA_BODY_FONT,
            heading_font_ascii: "Times New Roman",
            heading_font_east: EAST_ASIA_HEADING_FONT,
            code_font: "Consolas",
            code_font_east: EAST_ASIA_CODE_FONT,
            title_size_hp: 44,
            h1_size_hp: 32,
            h2_size_hp: 28,
            h3_size_hp: 24,
            body_size_hp: 24,
            code_size_hp: 20,
            line_spacing_twips: 360,
            page_width_twips: A4_WIDTH,
            page_height_twips: A4_HEIGHT,
            margin_top: 1440,
            margin_bottom: 1440,
            margin_left: 1800,
            margin_right: 1800,
            margin_header: 851,
            margin_footer: 992,
            body_first_line_indent: 480,
            include_cover_page: true,
            include_toc: true,
            first_page_different: true,
            running_head_uppercase: false,
            toc_title: "\u{76ee}\u{5f55}",
        },
        CuratorTemplateKind::SolutionIeee830
        | CuratorTemplateKind::SolutionIso29148
        | CuratorTemplateKind::SolutionIso42010
        | CuratorTemplateKind::SolutionIeee1016
        | CuratorTemplateKind::SolutionIso12207 => Typography {
            body_font_ascii: "Times New Roman",
            body_font_east: EAST_ASIA_BODY_FONT,
            heading_font_ascii: "Calibri",
            heading_font_east: EAST_ASIA_HEADING_FONT,
            code_font: "Consolas",
            code_font_east: EAST_ASIA_CODE_FONT,
            title_size_hp: 36,
            h1_size_hp: 28,
            h2_size_hp: 24,
            h3_size_hp: 22,
            body_size_hp: 22,
            code_size_hp: 20,
            line_spacing_twips: 276,
            page_width_twips: LETTER_WIDTH,
            page_height_twips: LETTER_HEIGHT,
            margin_top: INCH,
            margin_bottom: INCH,
            margin_left: INCH,
            margin_right: INCH,
            margin_header: 720,
            margin_footer: 720,
            body_first_line_indent: 0,
            include_cover_page: true,
            include_toc: true,
            first_page_different: true,
            running_head_uppercase: false,
            toc_title: "Table of Contents",
        },
        CuratorTemplateKind::TechReport => Typography {
            body_font_ascii: "Times New Roman",
            body_font_east: EAST_ASIA_BODY_FONT,
            heading_font_ascii: "Calibri",
            heading_font_east: EAST_ASIA_HEADING_FONT,
            code_font: "Consolas",
            code_font_east: EAST_ASIA_CODE_FONT,
            title_size_hp: 36,
            h1_size_hp: 28,
            h2_size_hp: 24,
            h3_size_hp: 22,
            body_size_hp: 24,
            code_size_hp: 20,
            line_spacing_twips: 360,
            page_width_twips: A4_WIDTH,
            page_height_twips: A4_HEIGHT,
            margin_top: 1440,
            margin_bottom: 1440,
            margin_left: 1800,
            margin_right: 1800,
            margin_header: 851,
            margin_footer: 992,
            body_first_line_indent: 0,
            include_cover_page: true,
            include_toc: true,
            first_page_different: true,
            running_head_uppercase: false,
            toc_title: "Table of Contents",
        },
    }
}

struct DocMetadata {
    title: String,
    standard_label: String,
    authors: String,
    affiliation: String,
    date: String,
    doc_id: String,
}

fn extract_metadata(
    lines: &[SourceLine<'_>],
    blocks: &[MdBlock],
    template: CuratorTemplateKind,
) -> DocMetadata {
    let standard_label = template_heading_label(template);
    let title = blocks
        .iter()
        .find_map(|block| match block {
            MdBlock::Heading { level: 1, text } => Some(inline_plain_text(text)),
            _ => None,
        })
        .filter(|title| !title.is_empty())
        .unwrap_or_else(|| standard_label.clone());
    let mut authors = String::new();
    let mut affiliation = String::new();
    let mut date = String::new();
    let mut doc_id = String::new();
    for line in lines {
        if line.fence != FenceRole::Outside {
            continue;
        }
        let trimmed = line.text.trim();
        if let Some(value) = metadata_field(trimmed, &["Authors", "\u{4f5c}\u{8005}", "Author"]) {
            authors = value;
        } else if let Some(value) = metadata_field(
            trimmed,
            &["Affiliation", "\u{4f5c}\u{8005}\u{5355}\u{4f4d}"],
        ) {
            affiliation = value;
        } else if let Some(value) = metadata_field(trimmed, &["Date", "\u{65e5}\u{671f}"]) {
            date = value;
        } else if let Some(value) = metadata_field(
            trimmed,
            &[
                "Report ID",
                "\u{9879}\u{76ee}\u{7f16}\u{53f7}",
                "Document ID",
            ],
        ) {
            doc_id = value;
        }
    }
    if date.is_empty() || date.contains("YYYY") {
        date = chrono::Local::now().format("%Y-%m-%d").to_string();
    }
    DocMetadata {
        title,
        standard_label,
        authors,
        affiliation,
        date,
        doc_id,
    }
}

fn metadata_field(line: &str, labels: &[&str]) -> Option<String> {
    labels
        .iter()
        .find_map(|label| strip_field_label(line, label))
        .map(inline_plain_text)
}

fn strip_field_label<'a>(line: &'a str, prefix: &str) -> Option<&'a str> {
    let label_end = line.strip_prefix("**")?.strip_prefix(prefix)?;
    let rest = [":**", "\u{ff1a}**", "**"]
        .iter()
        .find_map(|closing| label_end.strip_prefix(*closing))?;
    Some(rest.trim().trim_start_matches([':', '\u{ff1a}']).trim())
}

fn template_heading_label(template: CuratorTemplateKind) -> String {
    let label = match template {
        CuratorTemplateKind::PaperImrad => "Academic Paper (IMRaD)",
        CuratorTemplateKind::PaperApa => "Academic Paper (APA 7th Edition)",
        CuratorTemplateKind::PaperMla => "Academic Paper (MLA 9th Edition)",
        CuratorTemplateKind::PaperChicago => "Academic Paper (Chicago 17/18th Edition)",
        CuratorTemplateKind::PaperGb7714 => {
            "\u{5b66}\u{672f}\u{8bba}\u{6587} (GB/T 7714-2015 / 2025)"
        }
        CuratorTemplateKind::SolutionFunctional => {
            "\u{5de5}\u{7a0b}\u{89e3}\u{51b3}\u{65b9}\u{6848}\u{ff08}\u{529f}\u{80fd}\u{8bbe}\u{8ba1}\u{4e3a}\u{6838}\u{5fc3}\u{ff09}"
        }
        CuratorTemplateKind::SolutionGb8567_2006 => {
            "\u{8f6f}\u{4ef6}\u{89e3}\u{51b3}\u{65b9}\u{6848} (GB/T 8567-2006)"
        }
        CuratorTemplateKind::SolutionGb8567_1988 => {
            "\u{8f6f}\u{4ef6}\u{89e3}\u{51b3}\u{65b9}\u{6848} (GB/T 8567-1988)"
        }
        CuratorTemplateKind::SolutionIeee830 => {
            "Software Requirements Specification (IEEE 830-1998)"
        }
        CuratorTemplateKind::SolutionIso29148 => {
            "System/Software Requirements Specification (ISO/IEC/IEEE 29148:2011)"
        }
        CuratorTemplateKind::SolutionIso42010 => {
            "Software Architecture Description (ISO/IEC/IEEE 42010)"
        }
        CuratorTemplateKind::SolutionIeee1016 => "Software Design Description (IEEE 1016-2009)",
        CuratorTemplateKind::SolutionIso12207 => {
            "Software Lifecycle Process Plan (ISO/IEC/IEEE 12207)"
        }
        CuratorTemplateKind::TechReport => "Technical Report",
    };
    label.to_string()
}

fn heading_style_name(level: u8) -> &'static str {
    match level {
        1 => "Heading1",
        2 => "Heading2",
        3 => "Heading3",
        4 => "Heading4",
        5 => "Heading5",
        _ => "Heading6",
    }
}

fn heading_size(level: u8, typo: &Typography) -> usize {
    match level {
        1 => typo.h1_size_hp,
        2 => typo.h2_size_hp,
        3 => typo.h3_size_hp,
        4 => typo.body_size_hp + 4,
        5 => typo.body_size_hp + 2,
        _ => typo.body_size_hp,
    }
}

fn heading_spacing(level: u8) -> LineSpacing {
    let (before, after) = match level {
        1 => (360, 200),
        2 => (240, 120),
        3 => (200, 80),
        _ => (160, 60),
    };
    LineSpacing::new()
        .before(before)
        .after(after)
        .line(276)
        .line_rule(LineSpacingType::Auto)
}

fn heading_style(style_id: &str, name: &str, level: u8, typo: &Typography) -> Style {
    let mut style = Style::new(style_id, StyleType::Paragraph)
        .name(name)
        .size(heading_size(level, typo))
        .fonts(run_fonts(typo.heading_font_ascii, typo.heading_font_east))
        .line_spacing(heading_spacing(level));
    if level <= 4 {
        style = style.bold();
    }
    if level >= 5 {
        style = style.italic();
    }
    if level >= 4 {
        style = style.color("404040");
    }
    style
}

fn register_paragraph_styles(mut doc: Docx, typo: &Typography) -> Docx {
    for level in 1u8..=6 {
        let name = format!("heading {level}");
        let style = heading_style(heading_style_name(level), &name, level, typo)
            .outline_lvl(usize::from(level) - 1);
        doc = doc.add_style(style);
    }
    doc.add_style(heading_style(
        TOC_TITLE_STYLE_ID,
        TOC_TITLE_STYLE_NAME,
        1,
        typo,
    ))
}

fn list_level(level: usize, format: &str, text: String) -> Level {
    let depth = i32::try_from(level).unwrap_or(0);
    let left = LIST_BASE_INDENT.saturating_add(LIST_NESTED_INDENT.saturating_mul(depth));
    Level::new(
        level,
        Start::new(1),
        NumberFormat::new(format),
        LevelText::new(text),
        LevelJc::new("left"),
    )
    .indent(
        Some(left),
        Some(SpecialIndentType::Hanging(LIST_HANGING_INDENT)),
        None,
        None,
    )
}

fn register_numbering_definitions(doc: Docx) -> Docx {
    let mut bullets = AbstractNumbering::new(BULLET_ABSTRACT_NUM_ID);
    let mut ordered_period = AbstractNumbering::new(ORDERED_PERIOD_ABSTRACT_NUM_ID);
    let mut ordered_paren = AbstractNumbering::new(ORDERED_PAREN_ABSTRACT_NUM_ID);
    for (level, glyph) in BULLET_GLYPHS
        .iter()
        .cycle()
        .take(LIST_LEVEL_COUNT)
        .enumerate()
    {
        let ordinal = level + 1;
        bullets = bullets.add_level(list_level(level, "bullet", (*glyph).to_string()));
        ordered_period =
            ordered_period.add_level(list_level(level, "decimal", format!("%{ordinal}.")));
        ordered_paren =
            ordered_paren.add_level(list_level(level, "decimal", format!("%{ordinal})")));
    }
    doc.add_abstract_numbering(bullets)
        .add_abstract_numbering(ordered_period)
        .add_abstract_numbering(ordered_paren)
        .add_numbering(Numbering::new(BULLET_NUM_ID, BULLET_ABSTRACT_NUM_ID))
}

fn run_fonts(ascii: &str, east_asia: &str) -> RunFonts {
    RunFonts::new()
        .ascii(ascii)
        .hi_ansi(ascii)
        .east_asia(east_asia)
}

fn sanitize_text(text: &str) -> String {
    text.chars()
        .map(|ch| if ch == '\t' { ' ' } else { ch })
        .filter(|ch| !ch.is_control() && !matches!(*ch, '\u{fffe}' | '\u{ffff}'))
        .collect()
}

fn text_run(text: &str, ascii: &str, east_asia: &str, size_hp: usize) -> Run {
    Run::new()
        .add_text(sanitize_text(text))
        .fonts(run_fonts(ascii, east_asia))
        .size(size_hp)
}

#[derive(Clone, Copy)]
struct RunFormat {
    ascii_font: &'static str,
    east_font: &'static str,
    size_hp: usize,
    code_size_hp: usize,
    bold: bool,
    italic: bool,
    color: Option<&'static str>,
}

fn body_format(typo: &Typography) -> RunFormat {
    RunFormat {
        ascii_font: typo.body_font_ascii,
        east_font: typo.body_font_east,
        size_hp: typo.body_size_hp,
        code_size_hp: typo.code_size_hp,
        bold: false,
        italic: false,
        color: None,
    }
}

fn heading_format(level: u8, typo: &Typography) -> RunFormat {
    let size_hp = heading_size(level, typo);
    RunFormat {
        ascii_font: typo.heading_font_ascii,
        east_font: typo.heading_font_east,
        size_hp,
        code_size_hp: size_hp,
        bold: level <= 4,
        italic: level >= 5,
        color: if level >= 4 { Some("404040") } else { None },
    }
}

fn span_run(
    text: &str,
    style: InlineStyle,
    linked: bool,
    format: &RunFormat,
    typo: &Typography,
) -> Run {
    let mut run = if style.code {
        text_run(
            text,
            typo.code_font,
            typo.code_font_east,
            format.code_size_hp,
        )
    } else {
        text_run(text, format.ascii_font, format.east_font, format.size_hp)
    };
    if format.bold || style.bold {
        run = run.bold();
    }
    if format.italic || style.italic {
        run = run.italic();
    }
    if style.strike {
        run = run.strike();
    }
    if linked {
        run = run.color(LINK_COLOR).underline("single");
    } else if let Some(color) = format.color {
        run = run.color(color);
    }
    run
}

fn append_inline_spans(
    mut paragraph: Paragraph,
    spans: &[InlineSpan],
    format: &RunFormat,
    typo: &Typography,
) -> Paragraph {
    let mut open_link: Option<(&str, Hyperlink)> = None;
    for span in spans {
        match span {
            InlineSpan::Text { text, style, link } => {
                let run = span_run(text, *style, link.is_some(), format, typo);
                match link.as_deref() {
                    Some(target) => {
                        let hyperlink = match open_link.take() {
                            Some((current, hyperlink)) if current == target => hyperlink,
                            Some((_, finished)) => {
                                paragraph = paragraph.add_hyperlink(finished);
                                Hyperlink::new(target, HyperlinkType::External)
                            }
                            None => Hyperlink::new(target, HyperlinkType::External),
                        };
                        open_link = Some((target, hyperlink.add_run(run)));
                    }
                    None => {
                        if let Some((_, finished)) = open_link.take() {
                            paragraph = paragraph.add_hyperlink(finished);
                        }
                        paragraph = paragraph.add_run(run);
                    }
                }
            }
            InlineSpan::Break => {
                if let Some((_, finished)) = open_link.take() {
                    paragraph = paragraph.add_hyperlink(finished);
                }
                paragraph = paragraph.add_run(Run::new().add_break(BreakType::TextWrapping));
            }
        }
    }
    if let Some((_, finished)) = open_link.take() {
        paragraph = paragraph.add_hyperlink(finished);
    }
    paragraph
}

fn page_field_run(instruction: InstrText, typo: &Typography) -> Run {
    Run::new()
        .fonts(run_fonts(typo.body_font_ascii, typo.body_font_east))
        .size(HEADER_FOOTER_SIZE_HP)
        .add_field_char(FieldCharType::Begin, false)
        .add_instr_text(instruction)
        .add_field_char(FieldCharType::Separate, false)
        .add_text("1")
        .add_field_char(FieldCharType::End, false)
}

fn running_head_text(title: &str, typo: &Typography) -> String {
    let source = if typo.running_head_uppercase {
        title.to_uppercase()
    } else {
        title.to_string()
    };
    let short: String = source.chars().take(RUNNING_HEAD_MAX_CHARS).collect();
    short.trim().to_string()
}

fn build_header(meta: &DocMetadata, typo: &Typography) -> Header {
    let tinted = |run: Run| {
        if typo.running_head_uppercase {
            run
        } else {
            run.color(CAPTION_COLOR)
        }
    };
    let mut paragraph = Paragraph::new().align(AlignmentType::Right);
    let running_head = running_head_text(&meta.title, typo);
    if !running_head.is_empty() {
        paragraph = paragraph
            .add_run(tinted(text_run(
                &running_head,
                typo.body_font_ascii,
                typo.body_font_east,
                HEADER_FOOTER_SIZE_HP,
            )))
            .add_run(text_run(
                "   ",
                typo.body_font_ascii,
                typo.body_font_east,
                HEADER_FOOTER_SIZE_HP,
            ));
    }
    paragraph = paragraph.add_run(tinted(page_field_run(
        InstrText::PAGE(InstrPAGE::new()),
        typo,
    )));
    Header::new().add_paragraph(paragraph)
}

fn build_footer(typo: &Typography) -> Footer {
    let label = |text: &str| {
        text_run(
            text,
            typo.body_font_ascii,
            typo.body_font_east,
            HEADER_FOOTER_SIZE_HP,
        )
        .color(FOOTER_COLOR)
    };
    let paragraph = Paragraph::new()
        .align(AlignmentType::Center)
        .add_run(label("\u{2014} "))
        .add_run(page_field_run(InstrText::PAGE(InstrPAGE::new()), typo).color(FOOTER_COLOR))
        .add_run(label(" / "))
        .add_run(
            page_field_run(InstrText::NUMPAGES(InstrNUMPAGES::new()), typo).color(FOOTER_COLOR),
        )
        .add_run(label(" \u{2014}"));
    Footer::new().add_paragraph(paragraph)
}

fn cover_page_paragraphs(meta: &DocMetadata, typo: &Typography) -> Vec<Paragraph> {
    let centered = |run: Run| Paragraph::new().align(AlignmentType::Center).add_run(run);
    let body_line = |text: &str| {
        centered(text_run(
            text,
            typo.body_font_ascii,
            typo.body_font_east,
            typo.body_size_hp,
        ))
    };
    let note_line = |text: &str| {
        centered(
            text_run(
                text,
                typo.body_font_ascii,
                typo.body_font_east,
                typo.body_size_hp.saturating_sub(2),
            )
            .color(CAPTION_COLOR),
        )
    };
    let mut out: Vec<Paragraph> = Vec::new();
    for _ in 0..5 {
        out.push(
            Paragraph::new().line_spacing(
                LineSpacing::new()
                    .line(480)
                    .line_rule(LineSpacingType::Auto),
            ),
        );
    }
    out.push(centered(
        text_run(
            &meta.title,
            typo.heading_font_ascii,
            typo.heading_font_east,
            typo.title_size_hp,
        )
        .bold(),
    ));
    out.push(Paragraph::new());
    if !meta.authors.is_empty() && !meta.authors.contains('<') {
        out.push(body_line(&meta.authors));
    }
    if !meta.affiliation.is_empty() && !meta.affiliation.contains('<') {
        out.push(body_line(&meta.affiliation));
    }
    if !meta.date.is_empty() {
        out.push(body_line(&meta.date));
    }
    out.push(Paragraph::new());
    out.push(Paragraph::new());
    out.push(note_line(&meta.standard_label));
    if !meta.doc_id.is_empty() && !meta.doc_id.contains('<') {
        out.push(note_line(&format!("Document ID: {}", meta.doc_id)));
    }
    out
}

fn page_break_paragraph() -> Paragraph {
    Paragraph::new().add_run(Run::new().add_break(BreakType::Page))
}

fn spacer_paragraph(spacing: u32) -> Paragraph {
    Paragraph::new().line_spacing(LineSpacing::new().before(spacing).after(spacing))
}

fn caption_paragraph(text: &str, typo: &Typography) -> Paragraph {
    Paragraph::new().align(AlignmentType::Center).add_run(
        text_run(
            text,
            typo.body_font_ascii,
            typo.body_font_east,
            typo.body_size_hp.saturating_sub(2),
        )
        .italic()
        .color(CAPTION_COLOR),
    )
}

fn toc_title_paragraph(typo: &Typography) -> Paragraph {
    let format = heading_format(1, typo);
    Paragraph::new()
        .style(TOC_TITLE_STYLE_ID)
        .line_spacing(heading_spacing(1))
        .add_run(span_run(
            typo.toc_title,
            InlineStyle::default(),
            false,
            &format,
            typo,
        ))
}

fn table_of_contents(entries: Vec<TocEntry>) -> TableOfContents {
    let mut toc = TableOfContents::new()
        .heading_styles_range(1, 3)
        .hyperlink();
    for entry in entries {
        toc = toc.add_item(
            TableOfContentsItem::new()
                .text(entry.text)
                .toc_key(entry.key)
                .level(entry.level),
        );
    }
    toc
}

#[derive(Clone, Copy)]
struct BlockContext {
    left: i32,
    right: i32,
    list_level: usize,
    nested: bool,
    quoted: bool,
}

enum BodyElement {
    Paragraph(Box<Paragraph>),
    Table(Box<Table>),
}

struct TocEntry {
    level: usize,
    text: String,
    key: String,
}

struct DocumentRenderer<'a> {
    typo: Typography,
    figure_word: &'static str,
    output_dir: Option<&'a Path>,
    diagrams: &'a [(String, PathBuf)],
    diagram_map: HashMap<String, PathBuf>,
    positional_fallback_ok: bool,
    mermaid_index: usize,
    figure_number: usize,
    elements: Vec<BodyElement>,
    numberings: Vec<Numbering>,
    next_ordered_num_id: usize,
    toc_entries: Vec<TocEntry>,
    skip_first_h1: bool,
    blank_after_code: bool,
    content_weight_since_break: usize,
    max_left_indent: i32,
}

impl<'a> DocumentRenderer<'a> {
    fn new(
        typo: Typography,
        template: CuratorTemplateKind,
        output_dir: Option<&'a Path>,
        diagrams: &'a [(String, PathBuf)],
        blocks: &[MdBlock],
    ) -> Self {
        let diagram_map = diagrams
            .iter()
            .map(|(code, path)| (normalize_diagram_code(code), path.clone()))
            .collect();
        let content_twips = i32::try_from(typo.page_width_twips)
            .unwrap_or(i32::MAX)
            .saturating_sub(typo.margin_left)
            .saturating_sub(typo.margin_right);
        let max_left_indent = content_twips
            .saturating_sub(QUOTE_INDENT)
            .saturating_sub(MIN_TEXT_WIDTH)
            .max(LIST_BASE_INDENT);
        Self {
            typo,
            figure_word: figure_caption_word(template),
            output_dir,
            diagrams,
            diagram_map,
            positional_fallback_ok: diagrams.len() == count_mermaid_blocks(blocks),
            mermaid_index: 0,
            figure_number: 0,
            elements: Vec::new(),
            numberings: Vec::new(),
            next_ordered_num_id: FIRST_ORDERED_NUM_ID,
            toc_entries: Vec::new(),
            skip_first_h1: typo.include_cover_page,
            blank_after_code: false,
            content_weight_since_break: 0,
            max_left_indent,
        }
    }

    fn clamp_left(&self, left: i32) -> i32 {
        left.clamp(0, self.max_left_indent)
    }

    fn render_nested_blocks(&mut self, blocks: &[MdBlock], context: &BlockContext) {
        let mut after_code = false;
        for block in blocks {
            if !(after_code && matches!(block, MdBlock::Blank)) {
                self.render_block(block, context);
            }
            after_code = matches!(block, MdBlock::CodeBlock { .. });
        }
    }

    fn push_paragraph(&mut self, paragraph: Paragraph) {
        self.elements
            .push(BodyElement::Paragraph(Box::new(paragraph)));
    }

    fn push_table(&mut self, table: Table) {
        self.elements.push(BodyElement::Table(Box::new(table)));
    }

    fn body_paragraph(&self, quoted: bool) -> Paragraph {
        let mut spacing = LineSpacing::new()
            .line(self.typo.line_spacing_twips)
            .line_rule(LineSpacingType::Auto);
        if quoted {
            spacing = spacing.before(60).after(60);
        }
        Paragraph::new().line_spacing(spacing)
    }

    fn render_document(&mut self, blocks: &[MdBlock]) {
        let root = BlockContext {
            left: 0,
            right: 0,
            list_level: 0,
            nested: false,
            quoted: false,
        };
        for block in blocks {
            let weight_before = self.content_weight_since_break;
            let weight = block_text_weight(block);
            self.content_weight_since_break = weight_before.saturating_add(weight);
            match block {
                MdBlock::Heading { level, .. } => {
                    if *level == 1 && self.skip_first_h1 {
                        self.skip_first_h1 = false;
                        continue;
                    }
                    if *level == 2
                        && self.typo.include_toc
                        && weight_before >= MIN_CONTENT_WEIGHT_FOR_PAGE_BREAK
                    {
                        self.push_paragraph(page_break_paragraph());
                        self.content_weight_since_break = weight;
                    }
                    self.render_block(block, &root);
                }
                MdBlock::Blank => {
                    if !self.blank_after_code {
                        self.render_block(block, &root);
                    }
                }
                _ => self.render_block(block, &root),
            }
            self.blank_after_code = matches!(block, MdBlock::CodeBlock { .. });
        }
    }

    fn render_block(&mut self, block: &MdBlock, context: &BlockContext) {
        match block {
            MdBlock::Heading { level, text } => {
                if context.nested {
                    self.render_nested_heading(text, context);
                } else {
                    self.render_heading(*level, text);
                }
            }
            MdBlock::Paragraph(text) => self.render_paragraph(text, context),
            MdBlock::List(list) => self.render_list(list, context),
            MdBlock::CodeBlock {
                lang,
                lines,
                indent,
            } => self.render_code_block(lang, lines, *indent, context),
            MdBlock::Table {
                header,
                alignments,
                rows,
            } => self.render_table(header, alignments, rows, context),
            MdBlock::Image { alt, path } => self.render_image(alt, path, context),
            MdBlock::Blockquote(children) => {
                let inner = BlockContext {
                    left: self.clamp_left(context.left.saturating_add(QUOTE_INDENT)),
                    right: QUOTE_INDENT,
                    list_level: context.list_level,
                    nested: true,
                    quoted: true,
                };
                self.render_nested_blocks(children, &inner);
            }
            MdBlock::HorizontalRule => {}
            MdBlock::Blank => {
                if !context.quoted {
                    self.push_paragraph(Paragraph::new());
                }
            }
        }
    }

    fn render_heading(&mut self, level: u8, text: &str) {
        let spans = parse_inline(text);
        if spans.is_empty() {
            return;
        }
        let typo = self.typo;
        let format = heading_format(level, &typo);
        let mut paragraph = Paragraph::new()
            .style(heading_style_name(level))
            .line_spacing(heading_spacing(level));
        if typo.include_toc && level <= 3 {
            let bookmark_id = self.toc_entries.len() + 1;
            let key = format!("_Toc{bookmark_id:08}");
            paragraph = paragraph.add_bookmark_start(bookmark_id, key.as_str());
            paragraph = append_inline_spans(paragraph, &spans, &format, &typo);
            paragraph = paragraph.add_bookmark_end(bookmark_id);
            self.toc_entries.push(TocEntry {
                level: usize::from(level),
                text: sanitize_text(&spans_plain_text(&spans)),
                key,
            });
        } else {
            paragraph = append_inline_spans(paragraph, &spans, &format, &typo);
        }
        self.push_paragraph(paragraph);
    }

    fn render_nested_heading(&mut self, text: &str, context: &BlockContext) {
        let typo = self.typo;
        let format = RunFormat {
            bold: true,
            ..body_format(&typo)
        };
        let paragraph = append_inline_spans(
            self.body_paragraph(context.quoted),
            &parse_inline(text),
            &format,
            &typo,
        );
        self.push_paragraph(with_container_indent(paragraph, context));
    }

    fn render_paragraph(&mut self, text: &str, context: &BlockContext) {
        let typo = self.typo;
        let spans = parse_inline(text);
        let mut paragraph = append_inline_spans(
            self.body_paragraph(context.quoted),
            &spans,
            &body_format(&typo),
            &typo,
        );
        if context.nested {
            paragraph = with_container_indent(paragraph, context);
        } else if typo.body_first_line_indent > 0 {
            let line_block = spans
                .iter()
                .any(|span| matches!(span, InlineSpan::Break));
            paragraph = if line_block {
                paragraph.indent(Some(typo.body_first_line_indent), None, None, None)
            } else {
                paragraph.indent(
                    None,
                    Some(SpecialIndentType::FirstLine(typo.body_first_line_indent)),
                    None,
                    None,
                )
            };
        }
        self.push_paragraph(paragraph);
    }

    fn render_list(&mut self, list: &MdList, context: &BlockContext) {
        let typo = self.typo;
        let level = context.list_level.min(LIST_LEVEL_COUNT - 1);
        let text_indent = self.clamp_left(context.left.saturating_add(
            if context.list_level == 0 {
                LIST_BASE_INDENT
            } else {
                LIST_NESTED_INDENT
            },
        ));
        let numbering_id = match list.ordered {
            Some(ordered) => {
                let id = self.next_ordered_num_id;
                self.next_ordered_num_id += 1;
                let abstract_id = if ordered.paren {
                    ORDERED_PAREN_ABSTRACT_NUM_ID
                } else {
                    ORDERED_PERIOD_ABSTRACT_NUM_ID
                };
                self.numberings.push(
                    Numbering::new(id, abstract_id)
                        .add_override(LevelOverride::new(level).start(ordered.start)),
                );
                id
            }
            None => BULLET_NUM_ID,
        };
        let item_context = BlockContext {
            left: text_indent,
            right: context.right,
            list_level: context.list_level + 1,
            nested: true,
            quoted: context.quoted,
        };
        let format = body_format(&typo);
        for item in &list.items {
            let lead_position = item
                .blocks
                .iter()
                .position(|block| !matches!(block, MdBlock::Blank));
            let lead_block = lead_position
                .and_then(|position| item.blocks.get(position).map(|block| (position, block)));
            let (lead, lead_bold, rest_start) = match lead_block {
                Some((position, MdBlock::Paragraph(text))) => (text.as_str(), false, position + 1),
                Some((position, MdBlock::Heading { text, .. })) => {
                    (text.as_str(), true, position + 1)
                }
                Some((position, _)) => ("", false, position),
                None => ("", false, item.blocks.len()),
            };
            let lead_format = RunFormat {
                bold: lead_bold,
                ..format
            };
            let numbered = list.ordered.is_some() || item.task.is_none();
            let mut paragraph = self.body_paragraph(context.quoted);
            if let Some(checked) = item.task {
                let glyph = if checked { CHECKED_BOX } else { UNCHECKED_BOX };
                paragraph =
                    paragraph.add_run(text_run(glyph, SYMBOL_FONT, SYMBOL_FONT, format.size_hp));
                paragraph = if numbered {
                    paragraph.add_run(text_run(
                        " ",
                        format.ascii_font,
                        format.east_font,
                        format.size_hp,
                    ))
                } else {
                    paragraph.add_run(Run::new().add_tab())
                };
            }
            paragraph = append_inline_spans(paragraph, &parse_inline(lead), &lead_format, &typo);
            if numbered {
                paragraph =
                    paragraph.numbering(NumberingId::new(numbering_id), IndentLevel::new(level));
            }
            paragraph = paragraph.indent(
                Some(text_indent),
                Some(SpecialIndentType::Hanging(LIST_HANGING_INDENT)),
                Some(context.right),
                None,
            );
            self.push_paragraph(paragraph);
            self.render_nested_blocks(
                item.blocks.get(rest_start..).unwrap_or(&[]),
                &item_context,
            );
        }
    }

    fn render_code_block(
        &mut self,
        lang: &str,
        lines: &[String],
        indent: usize,
        context: &BlockContext,
    ) {
        let typo = self.typo;
        let matchable = !context.quoted && !self.diagrams.is_empty();
        let diagram = if matchable && is_mermaid_block(lang, lines) {
            let by_code = self
                .diagram_map
                .get(&normalize_diagram_code(&lines.join("\n")))
                .cloned();
            let resolved = by_code.or_else(|| {
                if self.positional_fallback_ok {
                    self.diagrams
                        .get(self.mermaid_index)
                        .map(|(_, path)| path.clone())
                } else {
                    None
                }
            });
            self.mermaid_index += 1;
            resolved
        } else {
            None
        };
        if let Some(path) = diagram {
            if let Some(image) =
                embed_image_paragraph(&path.to_string_lossy(), self.output_dir, &typo)
            {
                self.push_paragraph(image);
                self.figure_number += 1;
                let caption = format!("{} {}", self.figure_word, self.figure_number);
                self.push_paragraph(caption_paragraph(&caption, &typo));
                self.push_paragraph(spacer_paragraph(40));
                return;
            }
        }
        let mut table = code_block_table(lines, indent, &typo);
        if context.nested {
            table = table.indent(context.left);
        }
        self.push_table(table);
        self.push_paragraph(spacer_paragraph(40));
    }

    fn render_table(
        &mut self,
        header: &[String],
        alignments: &[ColumnAlignment],
        rows: &[Vec<String>],
        context: &BlockContext,
    ) {
        let Some(mut table) = markdown_table(header, alignments, rows, &self.typo) else {
            return;
        };
        if context.nested {
            table = table.indent(context.left);
        }
        self.push_table(table);
        self.push_paragraph(spacer_paragraph(60));
    }

    fn render_image(&mut self, alt: &str, path: &str, context: &BlockContext) {
        let typo = self.typo;
        let label = inline_plain_text(alt);
        if let Some(image) = embed_image_paragraph(path, self.output_dir, &typo) {
            self.push_paragraph(image);
            self.figure_number += 1;
            let caption = if label.is_empty() {
                format!("{} {}", self.figure_word, self.figure_number)
            } else {
                format!("{} {}: {}", self.figure_word, self.figure_number, label)
            };
            self.push_paragraph(caption_paragraph(&caption, &typo));
            return;
        }
        let Some((caption, target)) = image_reference(&label, path) else {
            return;
        };
        let spans = [InlineSpan::Text {
            text: caption,
            style: InlineStyle::default(),
            link: target,
        }];
        let paragraph = append_inline_spans(
            self.body_paragraph(context.quoted),
            &spans,
            &body_format(&typo),
            &typo,
        );
        self.push_paragraph(with_container_indent(paragraph, context));
    }
}

fn with_container_indent(paragraph: Paragraph, context: &BlockContext) -> Paragraph {
    if context.nested {
        paragraph.indent(Some(context.left), None, Some(context.right), None)
    } else {
        paragraph
    }
}

fn table_border(position: TableBorderPosition, size: usize) -> TableBorder {
    TableBorder::new(position)
        .border_type(BorderType::Single)
        .size(size)
}

fn markdown_table(
    header: &[String],
    alignments: &[ColumnAlignment],
    rows: &[Vec<String>],
    typo: &Typography,
) -> Option<Table> {
    let columns = header.len();
    if columns == 0 {
        return None;
    }
    let mut table_rows: Vec<TableRow> = Vec::with_capacity(rows.len() + 1);
    table_rows.push(TableRow::new(table_cells(
        header, columns, alignments, typo, true, false,
    )));
    for (index, row) in rows.iter().enumerate() {
        table_rows.push(TableRow::new(table_cells(
            row,
            columns,
            alignments,
            typo,
            false,
            index % 2 == 1,
        )));
    }
    Some(
        Table::new(table_rows)
            .layout(TableLayoutType::Autofit)
            .set_borders(
                TableBorders::new()
                    .set(table_border(TableBorderPosition::Top, 8))
                    .set(table_border(TableBorderPosition::Bottom, 8))
                    .set(table_border(TableBorderPosition::Left, 4))
                    .set(table_border(TableBorderPosition::Right, 4))
                    .set(table_border(TableBorderPosition::InsideH, 4))
                    .set(table_border(TableBorderPosition::InsideV, 4)),
            ),
    )
}

fn table_cells(
    cells: &[String],
    columns: usize,
    alignments: &[ColumnAlignment],
    typo: &Typography,
    is_header: bool,
    zebra: bool,
) -> Vec<TableCell> {
    (0..columns)
        .map(|column| {
            let text = cells.get(column).map(String::as_str).unwrap_or("");
            let alignment = alignments
                .get(column)
                .copied()
                .unwrap_or(ColumnAlignment::Left);
            let mut cell = TableCell::new().add_paragraph(table_cell_paragraph(
                text, alignment, typo, is_header,
            ));
            if is_header {
                cell = cell.shading(Shading::new().fill("E8E8E8"));
            } else if zebra {
                cell = cell.shading(Shading::new().fill("F6F6F8"));
            }
            cell
        })
        .collect()
}

fn table_cell_paragraph(
    text: &str,
    alignment: ColumnAlignment,
    typo: &Typography,
    is_header: bool,
) -> Paragraph {
    let format = RunFormat {
        bold: is_header,
        ..body_format(typo)
    };
    let paragraph = Paragraph::new().line_spacing(
        LineSpacing::new()
            .line(240)
            .line_rule(LineSpacingType::Auto)
            .before(30)
            .after(30),
    );
    let paragraph = match alignment {
        ColumnAlignment::Left => paragraph,
        ColumnAlignment::Center => paragraph.align(AlignmentType::Center),
        ColumnAlignment::Right => paragraph.align(AlignmentType::Right),
    };
    append_inline_spans(paragraph, &parse_inline(text), &format, typo)
}

fn expand_tabs(text: &str) -> String {
    let mut expanded = String::with_capacity(text.len());
    let mut column = 0usize;
    for ch in text.chars() {
        if ch == '\t' {
            let fill = CODE_TAB_WIDTH - column % CODE_TAB_WIDTH;
            for _ in 0..fill {
                expanded.push(' ');
            }
            column += fill;
        } else {
            expanded.push(ch);
            column += 1;
        }
    }
    expanded
}

fn code_block_border(position: TableBorderPosition) -> TableBorder {
    table_border(position, 4).color("D0D0D5")
}

fn code_block_table(lines: &[String], indent: usize, typo: &Typography) -> Table {
    let mut cell = TableCell::new().shading(Shading::new().fill("F4F4F5"));
    if lines.is_empty() {
        cell = cell.add_paragraph(Paragraph::new());
    }
    let line_height = i32::try_from(typo.code_size_hp)
        .unwrap_or(20)
        .saturating_mul(12);
    for line in lines {
        let display = expand_tabs(strip_columns(line, indent));
        let run = text_run(
            &display,
            typo.code_font,
            typo.code_font_east,
            typo.code_size_hp,
        )
        .color("1A1A1A");
        let paragraph = Paragraph::new()
            .line_spacing(
                LineSpacing::new()
                    .line(line_height)
                    .line_rule(LineSpacingType::Auto)
                    .before(10)
                    .after(10),
            )
            .add_run(run);
        cell = cell.add_paragraph(paragraph);
    }
    Table::new(vec![TableRow::new(vec![cell])])
        .layout(TableLayoutType::Autofit)
        .set_borders(
            TableBorders::new()
                .set(code_block_border(TableBorderPosition::Top))
                .set(code_block_border(TableBorderPosition::Bottom))
                .set(code_block_border(TableBorderPosition::Left))
                .set(code_block_border(TableBorderPosition::Right)),
        )
}

fn content_width_emu(typo: &Typography) -> u32 {
    let content_twips = (typo.page_width_twips as i32) - typo.margin_left - typo.margin_right;
    let content_twips = content_twips.max(2000) as u32;
    content_twips.saturating_mul(635)
}

fn embed_image_paragraph(
    rel_path: &str,
    base: Option<&Path>,
    typo: &Typography,
) -> Option<Paragraph> {
    if rel_path.starts_with("http://")
        || rel_path.starts_with("https://")
        || rel_path.starts_with("data:")
    {
        return None;
    }
    let candidate = Path::new(rel_path);
    let resolved = if candidate.is_absolute() {
        candidate.to_path_buf()
    } else {
        base?.join(candidate)
    };
    let bytes = std::fs::read(&resolved).ok()?;
    let img = ::image::load_from_memory(&bytes).ok()?;
    let (w_px, h_px) = ::image::GenericImageView::dimensions(&img);
    if w_px == 0 || h_px == 0 {
        return None;
    }
    let mut png_buf = std::io::Cursor::new(Vec::<u8>::new());
    img.write_to(&mut png_buf, ::image::ImageFormat::Png).ok()?;
    let png_bytes = png_buf.into_inner();

    const EMU_PER_PX: u64 = 9525;
    let mut w_emu = (w_px as u64) * EMU_PER_PX;
    let mut h_emu = (h_px as u64) * EMU_PER_PX;
    let max_w = content_width_emu(typo) as u64;
    if w_emu > max_w && w_emu > 0 {
        h_emu = h_emu.saturating_mul(max_w) / w_emu;
        w_emu = max_w;
    }
    let pic = Pic::new_with_dimensions(png_bytes, w_px, h_px).size(
        w_emu.min(u32::MAX as u64) as u32,
        h_emu.min(u32::MAX as u64) as u32,
    );
    Some(
        Paragraph::new()
            .align(AlignmentType::Center)
            .line_spacing(LineSpacing::new().before(80).after(40))
            .add_run(Run::new().add_image(pic)),
    )
}

fn normalize_diagram_code(code: &str) -> String {
    let lines: Vec<&str> = code
        .lines()
        .map(|l| l.trim_end_matches(['\r', ' ', '\t']))
        .collect();
    let mut start = 0usize;
    let mut end = lines.len();
    while start < end && lines[start].is_empty() {
        start += 1;
    }
    while end > start && lines[end - 1].is_empty() {
        end -= 1;
    }
    lines[start..end].join("\n").trim().to_string()
}

fn first_diagram_line(lines: &[String]) -> Option<&str> {
    let mut in_directive = false;
    for raw in lines {
        let line = raw.trim();
        if line.is_empty() {
            continue;
        }
        if in_directive {
            if line.contains("}%%") {
                in_directive = false;
            }
            continue;
        }
        if line.starts_with("%%{") {
            if !line.contains("}%%") {
                in_directive = true;
            }
            continue;
        }
        if line.starts_with("%%") {
            continue;
        }
        return Some(line);
    }
    None
}

fn is_mermaid_block(lang: &str, lines: &[String]) -> bool {
    const DIAGRAM_TOKENS: &[&str] = &[
        "graph",
        "flowchart",
        "flowchart-elk",
        "sequencediagram",
        "classdiagram",
        "classdiagram-v2",
        "statediagram",
        "statediagram-v2",
        "erdiagram",
        "journey",
        "gantt",
        "pie",
        "gitgraph",
        "mindmap",
        "timeline",
        "requirement",
        "requirementdiagram",
        "quadrantchart",
        "xychart",
        "xychart-beta",
        "sankey",
        "sankey-beta",
        "block-beta",
        "packet",
        "packet-beta",
        "radar",
        "radar-beta",
        "treemap",
        "treemap-beta",
        "treeview-beta",
        "venn-beta",
        "wardley-beta",
        "eventmodeling",
        "ishikawa",
        "ishikawa-beta",
        "architecture",
        "architecture-beta",
        "kanban",
        "c4context",
        "c4container",
        "c4component",
        "c4dynamic",
        "c4deployment",
    ];
    let lang_key = lang
        .split_whitespace()
        .next()
        .unwrap_or("")
        .to_ascii_lowercase();
    if lang_key == "mermaid" {
        return true;
    }
    if lang_key.is_empty() || lang_key == "text" || lang_key == "plaintext" || lang_key == "plain"
    {
        if let Some(first) = first_diagram_line(lines) {
            let token = first
                .split_whitespace()
                .next()
                .unwrap_or("")
                .trim_end_matches([':', ';'])
                .to_ascii_lowercase();
            return DIAGRAM_TOKENS.iter().any(|s| token == *s);
        }
    }
    false
}

fn count_mermaid_blocks(blocks: &[MdBlock]) -> usize {
    blocks
        .iter()
        .map(|block| match block {
            MdBlock::CodeBlock { lang, lines, .. } => usize::from(is_mermaid_block(lang, lines)),
            MdBlock::List(list) => list
                .items
                .iter()
                .map(|item| count_mermaid_blocks(&item.blocks))
                .sum(),
            _ => 0,
        })
        .sum()
}

fn parse_image_line(line: &str) -> Option<(String, String)> {
    let rest = line.trim().strip_prefix("![")?;
    let (alt, after) = rest.split_once("](")?;
    let inner = after.strip_suffix(')')?.trim();
    let (path, remainder) = match inner.strip_prefix('<') {
        Some(bracketed) => bracketed.split_once('>')?,
        None => inner
            .split_once(char::is_whitespace)
            .unwrap_or((inner, "")),
    };
    let title = remainder.trim();
    let quoted = |quote: char| {
        title.len() >= 2 && title.starts_with(quote) && title.ends_with(quote)
    };
    let path = if title.is_empty() || quoted('"') || quoted('\'') {
        path
    } else if inner.contains(['(', ')', '<', '>', '"']) {
        return None;
    } else {
        inner
    };
    let path = path.trim().trim_matches(['"', '<', '>']);
    if path.is_empty() {
        return None;
    }
    Some((alt.to_string(), path.to_string()))
}

fn image_reference(label: &str, destination: &str) -> Option<(String, Option<String>)> {
    let destination = destination.trim();
    let label = label.trim();
    let scheme = link_scheme(destination);
    let inline_data = scheme.is_some_and(|scheme| scheme.eq_ignore_ascii_case("data"));
    let caption = if !label.is_empty() {
        label
    } else if inline_data {
        ""
    } else {
        destination
    };
    if caption.is_empty() {
        return None;
    }
    let remote = scheme.is_some_and(|scheme| {
        scheme.eq_ignore_ascii_case("http") || scheme.eq_ignore_ascii_case("https")
    });
    let target = if remote {
        resolve_link_target(destination)
    } else {
        None
    };
    Some((caption.to_string(), target))
}

#[derive(Clone, Copy, PartialEq, Eq)]
enum FenceRole {
    Outside,
    Open,
    Body,
    Close,
}

#[derive(Clone, Copy)]
struct SourceLine<'a> {
    raw: &'a str,
    text: &'a str,
    fence: FenceRole,
}

struct FenceOpening<'a> {
    marker: char,
    length: usize,
    indent: usize,
    info: &'a str,
}

#[derive(Clone, Copy, PartialEq, Eq)]
enum ColumnAlignment {
    Left,
    Center,
    Right,
}

#[derive(Clone, Copy, PartialEq, Eq)]
enum ListKind {
    Bullet(char),
    Ordered { paren: bool },
}

struct ListMarker<'a> {
    kind: ListKind,
    number: usize,
    content_offset: usize,
    content: &'a str,
}

#[derive(Clone, Copy)]
struct OrderedList {
    start: usize,
    paren: bool,
}

struct MdListItem {
    task: Option<bool>,
    blocks: Vec<MdBlock>,
}

struct MdList {
    ordered: Option<OrderedList>,
    items: Vec<MdListItem>,
}

enum MdBlock {
    Heading {
        level: u8,
        text: String,
    },
    Paragraph(String),
    List(MdList),
    CodeBlock {
        lang: String,
        lines: Vec<String>,
        indent: usize,
    },
    Table {
        header: Vec<String>,
        alignments: Vec<ColumnAlignment>,
        rows: Vec<Vec<String>>,
    },
    Image {
        alt: String,
        path: String,
    },
    Blockquote(Vec<MdBlock>),
    HorizontalRule,
    Blank,
}

fn is_horizontal_rule(trimmed: &str) -> bool {
    if trimmed.is_empty() {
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

fn block_text_weight(block: &MdBlock) -> usize {
    match block {
        MdBlock::Heading { text, .. } | MdBlock::Paragraph(text) => text.chars().count(),
        MdBlock::List(list) => list
            .items
            .iter()
            .flat_map(|item| item.blocks.iter())
            .map(block_text_weight)
            .sum(),
        MdBlock::Blockquote(children) => children.iter().map(block_text_weight).sum(),
        MdBlock::CodeBlock { lines, .. } => lines.iter().map(|line| line.chars().count()).sum(),
        MdBlock::Table { header, rows, .. } => {
            header
                .iter()
                .map(|cell| cell.chars().count())
                .sum::<usize>()
                + rows
                    .iter()
                    .flat_map(|row| row.iter())
                    .map(|cell| cell.chars().count())
                    .sum::<usize>()
        }
        MdBlock::Image { .. } => 200,
        MdBlock::HorizontalRule | MdBlock::Blank => 0,
    }
}

fn split_indent(text: &str) -> (usize, &str) {
    let mut width = 0usize;
    for (offset, ch) in text.char_indices() {
        match ch {
            ' ' => width += 1,
            '\t' => width = (width / 4 + 1) * 4,
            _ => return (width, text.get(offset..).unwrap_or("")),
        }
    }
    (width, "")
}

fn strip_columns(text: &str, columns: usize) -> &str {
    let mut width = 0usize;
    for (offset, ch) in text.char_indices() {
        if width >= columns {
            return text.get(offset..).unwrap_or("");
        }
        match ch {
            ' ' => width += 1,
            '\t' => width = (width / 4 + 1) * 4,
            _ => return text.get(offset..).unwrap_or(""),
        }
    }
    ""
}

fn parse_fence_opening(raw: &str) -> Option<FenceOpening<'_>> {
    let rest = raw.trim_start();
    let marker = rest.chars().next().filter(|ch| matches!(ch, '`' | '~'))?;
    let length = rest.chars().take_while(|ch| *ch == marker).count();
    if length < 3 {
        return None;
    }
    let info = rest.trim_start_matches(marker).trim();
    if marker == '`' && info.contains('`') {
        return None;
    }
    let (indent, _) = split_indent(raw);
    Some(FenceOpening {
        marker,
        length,
        indent,
        info,
    })
}

fn is_fence_closing(raw: &str, marker: char, length: usize) -> bool {
    let rest = raw.trim();
    !rest.is_empty()
        && rest.chars().all(|ch| ch == marker)
        && rest.chars().count() >= length
}

fn next_fence_role(open: &mut Option<(char, usize)>, raw: &str) -> FenceRole {
    match *open {
        Some((marker, length)) => {
            if is_fence_closing(raw, marker, length) {
                *open = None;
                FenceRole::Close
            } else {
                FenceRole::Body
            }
        }
        None => match parse_fence_opening(raw) {
            Some(opening) => {
                *open = Some((opening.marker, opening.length));
                FenceRole::Open
            }
            None => FenceRole::Outside,
        },
    }
}

fn source_lines(markdown: &str) -> Vec<SourceLine<'_>> {
    let mut lines = Vec::new();
    let mut open: Option<(char, usize)> = None;
    for line in markdown.lines() {
        let raw = line.trim_end_matches('\r');
        let fence = next_fence_role(&mut open, raw);
        lines.push(SourceLine {
            raw,
            text: raw,
            fence,
        });
    }
    lines
}

fn is_blank_line(line: &SourceLine<'_>) -> bool {
    line.fence == FenceRole::Outside && line.text.trim().is_empty()
}

fn parse_atx_heading(rest: &str) -> Option<(u8, &str)> {
    let level = rest.chars().take_while(|ch| *ch == '#').count();
    if level == 0 || level > 6 {
        return None;
    }
    let after = rest.trim_start_matches('#');
    if !(after.is_empty() || after.starts_with([' ', '\t'])) {
        return None;
    }
    let text = after.trim();
    let without_closing = text.trim_end_matches('#');
    let text = if without_closing.is_empty() {
        ""
    } else if without_closing.len() < text.len() && without_closing.ends_with([' ', '\t']) {
        without_closing.trim_end()
    } else {
        text
    };
    Some((u8::try_from(level).unwrap_or(6), text))
}

fn list_marker(rest: &str) -> Option<ListMarker<'_>> {
    if is_horizontal_rule(rest.trim()) {
        return None;
    }
    let first = rest.chars().next()?;
    let (kind, number, width, after) = if matches!(first, '-' | '*' | '+') {
        (ListKind::Bullet(first), 0usize, 1usize, rest.strip_prefix(first)?)
    } else if first.is_ascii_digit() {
        let digits = rest.chars().take_while(char::is_ascii_digit).count();
        if digits > 5 {
            return None;
        }
        let number = rest
            .chars()
            .take_while(char::is_ascii_digit)
            .filter_map(|ch| ch.to_digit(10))
            .fold(0usize, |total, digit| {
                total.saturating_mul(10).saturating_add(digit as usize)
            });
        if number > MAX_ORDERED_START {
            return None;
        }
        let tail = rest.trim_start_matches(|ch: char| ch.is_ascii_digit());
        let (paren, after) = match tail.strip_prefix('.') {
            Some(after) => (false, after),
            None => (true, tail.strip_prefix(')')?),
        };
        (ListKind::Ordered { paren }, number, digits + 1, after)
    } else {
        return None;
    };
    if !(after.is_empty() || after.starts_with([' ', '\t'])) {
        return None;
    }
    let (gap, content) = split_indent(after);
    if content.is_empty() {
        return Some(ListMarker {
            kind,
            number,
            content_offset: width + 1,
            content: "",
        });
    }
    if gap > 4 {
        return Some(ListMarker {
            kind,
            number,
            content_offset: width + 1,
            content: strip_columns(after, 1),
        });
    }
    Some(ListMarker {
        kind,
        number,
        content_offset: width + gap,
        content,
    })
}

fn split_task_marker(content: &str) -> (Option<bool>, &str) {
    for (prefix, checked) in [("[ ]", false), ("[x]", true), ("[X]", true)] {
        if let Some(rest) = content.strip_prefix(prefix) {
            if rest.is_empty() || rest.starts_with([' ', '\t']) {
                return (Some(checked), rest.trim_start());
            }
        }
    }
    (None, content)
}

fn quote_marker_tail(text: &str) -> Option<&str> {
    let tail = text.strip_prefix('>')?;
    if tail.is_empty() || tail.starts_with([' ', '\t', '>']) {
        Some(tail)
    } else {
        None
    }
}

fn strip_quote_marker(rest: &str) -> Option<&str> {
    let mut content = quote_marker_tail(rest)?;
    while let Some(inner) = quote_marker_tail(content.trim_start_matches(' ')) {
        content = inner;
    }
    Some(content.strip_prefix(' ').unwrap_or(content))
}

fn has_unescaped_pipe(text: &str) -> bool {
    let mut chars = text.chars();
    while let Some(ch) = chars.next() {
        match ch {
            '\\' => {
                chars.next();
            }
            '|' => return true,
            _ => {}
        }
    }
    false
}

fn split_table_row(text: &str) -> Vec<String> {
    let trimmed = text.trim();
    let mut cells: Vec<String> = Vec::new();
    let mut current = String::new();
    let mut closed_by_pipe = false;
    let mut chars = trimmed.chars();
    while let Some(ch) = chars.next() {
        closed_by_pipe = false;
        match ch {
            '\\' => match chars.next() {
                Some('|') => current.push('|'),
                Some(escaped) => {
                    current.push('\\');
                    current.push(escaped);
                }
                None => current.push('\\'),
            },
            '|' => {
                cells.push(current.trim().to_string());
                current.clear();
                closed_by_pipe = true;
            }
            _ => current.push(ch),
        }
    }
    if !closed_by_pipe {
        cells.push(current.trim().to_string());
    }
    if trimmed.starts_with('|') && !cells.is_empty() {
        cells.remove(0);
    }
    cells
}

fn parse_table_delimiter(text: &str) -> Option<Vec<ColumnAlignment>> {
    let trimmed = text.trim();
    if !trimmed.contains('|') || !trimmed.contains('-') {
        return None;
    }
    if !trimmed
        .chars()
        .all(|ch| matches!(ch, '|' | '-' | ':' | ' ' | '\t'))
    {
        return None;
    }
    let cells = split_table_row(trimmed);
    if cells.is_empty() {
        return None;
    }
    let mut alignments = Vec::with_capacity(cells.len());
    for cell in &cells {
        let left = cell.starts_with(':');
        let right = cell.ends_with(':');
        let dashes = cell.strip_prefix(':').unwrap_or(cell);
        let dashes = dashes.strip_suffix(':').unwrap_or(dashes);
        if dashes.is_empty() || !dashes.chars().all(|ch| ch == '-') {
            return None;
        }
        alignments.push(match (left, right) {
            (true, true) => ColumnAlignment::Center,
            (false, true) => ColumnAlignment::Right,
            _ => ColumnAlignment::Left,
        });
    }
    Some(alignments)
}

fn starts_table(line: &SourceLine<'_>, next: Option<&SourceLine<'_>>) -> bool {
    let Some(next) = next else {
        return false;
    };
    if line.fence != FenceRole::Outside || next.fence != FenceRole::Outside {
        return false;
    }
    has_unescaped_pipe(line.text)
        && !split_table_row(line.text).is_empty()
        && parse_table_delimiter(next.text).is_some()
}

fn is_table_body_row(line: &SourceLine<'_>) -> bool {
    if line.fence != FenceRole::Outside {
        return false;
    }
    let trimmed = line.text.trim();
    if trimmed.is_empty() {
        return false;
    }
    if trimmed.starts_with('|') {
        return true;
    }
    has_unescaped_pipe(trimmed)
        && !trimmed.starts_with('>')
        && !trimmed.starts_with('#')
        && list_marker(trimmed).is_none()
}

fn interrupts_paragraph(line: &SourceLine<'_>, next: Option<&SourceLine<'_>>) -> bool {
    if line.fence != FenceRole::Outside {
        return true;
    }
    let (_, rest) = split_indent(line.text);
    let trimmed = rest.trim();
    if trimmed.is_empty()
        || parse_atx_heading(trimmed).is_some()
        || is_horizontal_rule(trimmed)
        || strip_quote_marker(trimmed).is_some()
        || parse_image_line(trimmed).is_some()
    {
        return true;
    }
    if list_marker(rest).is_some_and(|marker| !marker.content.trim().is_empty()) {
        return true;
    }
    starts_table(line, next)
}

fn parse_blocks(lines: &[SourceLine<'_>], depth: usize) -> Vec<MdBlock> {
    let mut blocks: Vec<MdBlock> = Vec::new();
    let mut index = 0usize;
    while let Some(line) = lines.get(index) {
        if line.fence == FenceRole::Open {
            let mut body: Vec<String> = Vec::new();
            let mut cursor = index + 1;
            while let Some(inner) = lines.get(cursor) {
                if inner.fence != FenceRole::Body {
                    break;
                }
                body.push(inner.raw.to_string());
                cursor += 1;
            }
            if lines
                .get(cursor)
                .is_some_and(|inner| inner.fence == FenceRole::Close)
            {
                cursor += 1;
            }
            let (lang, indent) = match parse_fence_opening(line.raw) {
                Some(opening) => (opening.info.to_string(), opening.indent),
                None => (String::new(), 0),
            };
            blocks.push(MdBlock::CodeBlock {
                lang,
                lines: body,
                indent,
            });
            index = cursor;
            continue;
        }
        let (_, rest) = split_indent(line.text);
        let trimmed = rest.trim();
        if trimmed.is_empty() {
            blocks.push(MdBlock::Blank);
            index += 1;
            continue;
        }
        if line.fence == FenceRole::Outside {
            if let Some((level, text)) = parse_atx_heading(trimmed) {
                blocks.push(if text.is_empty() {
                    MdBlock::Blank
                } else {
                    MdBlock::Heading {
                        level,
                        text: text.to_string(),
                    }
                });
                index += 1;
                continue;
            }
            if is_horizontal_rule(trimmed) {
                blocks.push(MdBlock::HorizontalRule);
                index += 1;
                continue;
            }
            if let Some((alt, path)) = parse_image_line(trimmed) {
                blocks.push(MdBlock::Image { alt, path });
                index += 1;
                continue;
            }
            if depth < MAX_CONTAINER_DEPTH && strip_quote_marker(trimmed).is_some() {
                let (children, next) = parse_blockquote(lines, index, depth);
                blocks.push(MdBlock::Blockquote(children));
                index = next.max(index + 1);
                continue;
            }
            if starts_table(line, lines.get(index + 1)) {
                let (table, next) = parse_table(lines, index);
                blocks.push(table);
                index = next.max(index + 1);
                continue;
            }
            if depth < MAX_CONTAINER_DEPTH && list_marker(rest).is_some() {
                let (list, next) = parse_list(lines, index, depth);
                if next > index && !list.items.is_empty() {
                    blocks.push(MdBlock::List(list));
                    index = next;
                    continue;
                }
            }
        }
        let (text, next) = parse_paragraph(lines, index);
        blocks.push(MdBlock::Paragraph(text));
        index = next.max(index + 1);
    }
    blocks
}

fn is_label_line(text: &str) -> bool {
    let Some((label, after)) = text
        .strip_prefix("**")
        .and_then(|rest| rest.split_once("**"))
    else {
        return false;
    };
    let label = label.trim();
    !label.is_empty()
        && label.chars().count() <= MAX_LABEL_CHARS
        && (label.ends_with([':', '\u{ff1a}'])
            || after.trim_start().starts_with([':', '\u{ff1a}']))
}

fn parse_paragraph(lines: &[SourceLine<'_>], start: usize) -> (String, usize) {
    let mut text = String::new();
    let mut previous_label = false;
    let mut index = start;
    while let Some(line) = lines.get(index) {
        if index > start && interrupts_paragraph(line, lines.get(index + 1)) {
            break;
        }
        let part = line.text.trim_start();
        let label = is_label_line(part);
        if index > start {
            let forced_break = previous_label && label && !text.ends_with('\\');
            text.push_str(if forced_break { "  \n" } else { "\n" });
        }
        text.push_str(part);
        previous_label = label;
        index += 1;
    }
    (text.trim_end().to_string(), index)
}

fn parse_table(lines: &[SourceLine<'_>], start: usize) -> (MdBlock, usize) {
    let header = lines
        .get(start)
        .map(|line| split_table_row(line.text))
        .unwrap_or_default();
    let alignments = lines
        .get(start + 1)
        .and_then(|line| parse_table_delimiter(line.text))
        .unwrap_or_default();
    let mut rows: Vec<Vec<String>> = Vec::new();
    let mut index = start + 2;
    while let Some(line) = lines.get(index) {
        if !is_table_body_row(line) {
            break;
        }
        rows.push(split_table_row(line.text));
        index += 1;
    }
    (
        MdBlock::Table {
            header,
            alignments,
            rows,
        },
        index,
    )
}

fn keeps_paragraph_open(text: &str) -> bool {
    let plain = text.trim();
    !plain.is_empty()
        && !plain.starts_with('|')
        && parse_atx_heading(plain).is_none()
        && !is_horizontal_rule(plain)
}

fn parse_blockquote<'a>(
    lines: &[SourceLine<'a>],
    start: usize,
    depth: usize,
) -> (Vec<MdBlock>, usize) {
    let mut inner: Vec<SourceLine<'a>> = Vec::new();
    let mut index = start;
    let mut open_fence: Option<(char, usize)> = None;
    let mut paragraph_open = false;
    while let Some(line) = lines.get(index) {
        if line.fence != FenceRole::Outside {
            break;
        }
        let (_, rest) = split_indent(line.text);
        if let Some(content) = strip_quote_marker(rest) {
            let fence = next_fence_role(&mut open_fence, content);
            paragraph_open = fence == FenceRole::Outside && keeps_paragraph_open(content);
            inner.push(SourceLine {
                raw: content,
                text: content,
                fence,
            });
        } else if paragraph_open
            && !rest.trim().is_empty()
            && !interrupts_paragraph(line, lines.get(index + 1))
        {
            inner.push(SourceLine {
                raw: rest,
                text: rest,
                fence: FenceRole::Outside,
            });
        } else {
            break;
        }
        index += 1;
    }
    (parse_blocks(&inner, depth + 1), index)
}

fn push_fence_region<'a>(
    lines: &[SourceLine<'a>],
    start: usize,
    columns: usize,
    target: &mut Vec<SourceLine<'a>>,
) -> usize {
    let mut index = start;
    while let Some(line) = lines.get(index) {
        let expected = if index == start {
            line.fence == FenceRole::Open
        } else {
            matches!(line.fence, FenceRole::Body | FenceRole::Close)
        };
        if !expected {
            break;
        }
        target.push(SourceLine {
            raw: line.raw,
            text: strip_columns(line.text, columns),
            fence: line.fence,
        });
        index += 1;
        if line.fence == FenceRole::Close {
            break;
        }
    }
    index.max(start + 1)
}

fn belongs_to_list_item(
    line: &SourceLine<'_>,
    marker_indent: usize,
    content_column: usize,
) -> bool {
    let (indent, rest) = split_indent(line.text);
    match line.fence {
        FenceRole::Open => indent >= content_column,
        FenceRole::Outside => {
            indent >= content_column
                || (indent >= marker_indent + 2 && list_marker(rest).is_some())
        }
        FenceRole::Body | FenceRole::Close => false,
    }
}

fn parse_list<'a>(lines: &[SourceLine<'a>], start: usize, depth: usize) -> (MdList, usize) {
    let mut items: Vec<MdListItem> = Vec::new();
    let mut ordered: Option<OrderedList> = None;
    let mut list_kind: Option<ListKind> = None;
    let mut last_number = 0usize;
    let mut pending_blanks = 0usize;
    let mut index = start;
    let mut end = start;
    while let Some(line) = lines.get(index) {
        if line.fence != FenceRole::Outside {
            break;
        }
        let (indent, rest) = split_indent(line.text);
        let Some(marker) = list_marker(rest) else {
            break;
        };
        match list_kind {
            Some(kind) => {
                let restarts = pending_blanks > 0
                    && matches!(kind, ListKind::Ordered { .. })
                    && marker.number == 1
                    && last_number > 1;
                if kind != marker.kind || restarts {
                    break;
                }
                if let Some(previous) = items.last_mut() {
                    for _ in 0..pending_blanks {
                        previous.blocks.push(MdBlock::Blank);
                    }
                }
            }
            None => {
                list_kind = Some(marker.kind);
                if let ListKind::Ordered { paren } = marker.kind {
                    ordered = Some(OrderedList {
                        start: marker.number,
                        paren,
                    });
                }
            }
        }
        last_number = marker.number;
        let mut content_column = indent + marker.content_offset;
        let (task, lead) = split_task_marker(marker.content);
        let mut item_lines: Vec<SourceLine<'a>> = vec![SourceLine {
            raw: line.raw,
            text: lead,
            fence: FenceRole::Outside,
        }];
        let mut paragraph_open = keeps_paragraph_open(lead);
        let mut cursor = index + 1;
        while let Some(candidate) = lines.get(cursor) {
            if candidate.fence == FenceRole::Open {
                if split_indent(candidate.text).0 < content_column {
                    break;
                }
                cursor = push_fence_region(lines, cursor, content_column, &mut item_lines);
                paragraph_open = false;
                continue;
            }
            if candidate.fence != FenceRole::Outside {
                break;
            }
            let (candidate_indent, candidate_rest) = split_indent(candidate.text);
            if candidate_rest.trim().is_empty() {
                let mut lookahead = cursor + 1;
                while lines.get(lookahead).is_some_and(is_blank_line) {
                    lookahead += 1;
                }
                let continues = lines.get(lookahead).is_some_and(|following| {
                    belongs_to_list_item(following, indent, content_column)
                });
                if !continues {
                    break;
                }
                for _ in cursor..lookahead {
                    item_lines.push(SourceLine {
                        raw: "",
                        text: "",
                        fence: FenceRole::Outside,
                    });
                }
                cursor = lookahead;
                paragraph_open = false;
                continue;
            }
            let nested_marker = list_marker(candidate_rest).is_some();
            if candidate_indent >= content_column
                || (nested_marker && candidate_indent >= indent + 2)
            {
                content_column = content_column.min(candidate_indent);
                item_lines.push(SourceLine {
                    raw: candidate.raw,
                    text: strip_columns(candidate.text, content_column),
                    fence: FenceRole::Outside,
                });
                paragraph_open = keeps_paragraph_open(candidate_rest);
                cursor += 1;
                continue;
            }
            if nested_marker
                || !paragraph_open
                || interrupts_paragraph(candidate, lines.get(cursor + 1))
            {
                break;
            }
            item_lines.push(SourceLine {
                raw: candidate.raw,
                text: candidate_rest,
                fence: FenceRole::Outside,
            });
            cursor += 1;
        }
        items.push(MdListItem {
            task,
            blocks: parse_blocks(&item_lines, depth + 1),
        });
        end = cursor;
        index = cursor;
        while lines.get(index).is_some_and(is_blank_line) {
            index += 1;
        }
        pending_blanks = index.saturating_sub(cursor);
    }
    (MdList { ordered, items }, end)
}

#[derive(Clone, Copy, PartialEq, Eq, Default)]
struct InlineStyle {
    bold: bool,
    italic: bool,
    strike: bool,
    code: bool,
}

enum InlineSpan {
    Text {
        text: String,
        style: InlineStyle,
        link: Option<String>,
    },
    Break,
}

#[derive(Clone, Copy)]
enum Emphasis {
    Italic,
    Bold,
    Strike,
}

struct DelimiterRun {
    marker: char,
    remaining: usize,
    length: usize,
    can_open: bool,
    can_close: bool,
    active: bool,
    opened: Vec<Emphasis>,
    closed: Vec<Emphasis>,
}

enum InlineNode {
    Text(String),
    Code(String),
    Delimiter(DelimiterRun),
    Bracket { image: bool, active: bool },
    HardBreak,
    SoftBreak,
}

struct InlineItem {
    node: InlineNode,
    link: Option<usize>,
}

fn parse_inline(text: &str) -> Vec<InlineSpan> {
    let chars: Vec<char> = text.chars().collect();
    let mut scanner = InlineScanner {
        chars: &chars,
        pos: 0,
        items: Vec::new(),
        pending: String::new(),
        brackets: Vec::new(),
        targets: Vec::new(),
        exhausted_backticks: Vec::new(),
    };
    scanner.scan();
    let InlineScanner {
        mut items, targets, ..
    } = scanner;
    resolve_emphasis(&mut items, 0);
    flatten_inline(&items, &targets)
}

fn spans_plain_text(spans: &[InlineSpan]) -> String {
    let mut plain = String::new();
    for span in spans {
        match span {
            InlineSpan::Text { text, .. } => plain.push_str(text),
            InlineSpan::Break => plain.push(' '),
        }
    }
    plain.split_whitespace().collect::<Vec<_>>().join(" ")
}

fn inline_plain_text(text: &str) -> String {
    spans_plain_text(&parse_inline(text))
}

fn is_cjk_character(ch: char) -> bool {
    matches!(
        u32::from(ch),
        0x1100..=0x11FF
            | 0x2E80..=0x2FDF
            | 0x2FF0..=0x303F
            | 0x3041..=0x33FF
            | 0x3400..=0x4DBF
            | 0x4E00..=0x9FFF
            | 0xA960..=0xA97F
            | 0xAC00..=0xD7FF
            | 0xF900..=0xFAFF
            | 0xFE10..=0xFE1F
            | 0xFE30..=0xFE6F
            | 0xFF00..=0xFFEF
            | 0x1B000..=0x1B16F
            | 0x1F200..=0x1F2FF
            | 0x20000..=0x3FFFD
    )
}

fn is_fullwidth_punctuation(ch: char) -> bool {
    matches!(
        u32::from(ch),
        0x3001..=0x303F
            | 0xFE10..=0xFE1F
            | 0xFE30..=0xFE6F
            | 0xFF01..=0xFF0F
            | 0xFF1A..=0xFF20
            | 0xFF3B..=0xFF40
            | 0xFF5B..=0xFF65
    )
}

fn joins_without_space(ch: char) -> bool {
    matches!(
        u32::from(ch),
        0x2E80..=0x2FDF
            | 0x3001..=0x303F
            | 0x3041..=0x312F
            | 0x31A0..=0x31FF
            | 0x3400..=0x4DBF
            | 0x4E00..=0x9FFF
            | 0xF900..=0xFAFF
            | 0xFE10..=0xFE1F
            | 0xFE30..=0xFE6F
            | 0xFF00..=0xFF9F
            | 0xFFE0..=0xFFEF
            | 0x20000..=0x3FFFD
    )
}

fn needs_joining_space(before: char, after: char) -> bool {
    if before.is_whitespace() || after.is_whitespace() {
        return false;
    }
    if is_fullwidth_punctuation(before) || is_fullwidth_punctuation(after) {
        return false;
    }
    !(joins_without_space(before) && joins_without_space(after))
}

fn is_punctuation_character(ch: char) -> bool {
    if ch.is_ascii() {
        return ch.is_ascii_punctuation();
    }
    matches!(
        u32::from(ch),
        0x00A1..=0x00A9
            | 0x00AB..=0x00B1
            | 0x00B4
            | 0x00B6..=0x00B8
            | 0x00BB
            | 0x00BF
            | 0x00D7
            | 0x00F7
            | 0x2010..=0x2027
            | 0x2030..=0x205E
            | 0x20A0..=0x20CF
            | 0x2100..=0x214F
            | 0x2190..=0x23FF
            | 0x2500..=0x27BF
            | 0x2900..=0x2BFF
            | 0x2E00..=0x2E7F
            | 0x3001..=0x303F
            | 0xFE10..=0xFE1F
            | 0xFE30..=0xFE6F
            | 0xFF01..=0xFF0F
            | 0xFF1A..=0xFF20
            | 0xFF3B..=0xFF40
            | 0xFF5B..=0xFF65
            | 0xFFE0..=0xFFE6
    )
}

fn delimiter_flanking(before: Option<char>, after: Option<char>) -> (bool, bool) {
    let space_before = before.map_or(true, char::is_whitespace);
    let space_after = after.map_or(true, char::is_whitespace);
    let cjk_before = before.is_some_and(is_cjk_character);
    let cjk_after = after.is_some_and(is_cjk_character);
    let punct_before = !cjk_before && before.is_some_and(is_punctuation_character);
    let punct_after = !cjk_after && after.is_some_and(is_punctuation_character);
    let left = !space_after && (!punct_after || space_before || punct_before || cjk_before);
    let right = !space_before && (!punct_before || space_after || punct_after || cjk_after);
    (left, right)
}

fn bracket_literal(image: bool) -> &'static str {
    if image {
        "!["
    } else {
        "["
    }
}

fn normalize_code_span(content: String) -> String {
    let padded = content.len() >= 2
        && content.starts_with(' ')
        && content.ends_with(' ')
        && !content.trim_matches(' ').is_empty();
    if !padded {
        return content;
    }
    content
        .strip_prefix(' ')
        .and_then(|inner| inner.strip_suffix(' '))
        .unwrap_or(content.as_str())
        .to_string()
}

fn link_scheme(target: &str) -> Option<&str> {
    let (scheme, _) = target.split_once(':')?;
    let mut chars = scheme.chars();
    let first = chars.next()?;
    let valid = first.is_ascii_alphabetic()
        && chars.all(|ch| ch.is_ascii_alphanumeric() || matches!(ch, '+' | '.' | '-'));
    if valid {
        Some(scheme)
    } else {
        None
    }
}

fn encode_link_target(target: &str, web: bool) -> String {
    let chars: Vec<char> = target.chars().collect();
    let mut encoded = String::with_capacity(target.len());
    for (index, ch) in chars.iter().copied().enumerate() {
        if ch == '%' {
            let escaped = [index + 1, index + 2]
                .iter()
                .all(|next| chars.get(*next).is_some_and(char::is_ascii_hexdigit));
            encoded.push_str(if escaped { "%" } else { "%25" });
        } else if ch == '\\' && !web {
            encoded.push('/');
        } else if ch.is_ascii_alphanumeric() || LINK_SAFE_PUNCTUATION.contains(ch) {
            encoded.push(ch);
        } else if ch.is_control() {
            continue;
        } else if !ch.is_ascii() && !web {
            encoded.push(ch);
        } else {
            let mut buffer = [0u8; 4];
            for byte in ch.encode_utf8(&mut buffer).bytes() {
                encoded.push_str(&format!("%{byte:02X}"));
            }
        }
    }
    encoded
}

fn resolve_link_target(destination: &str) -> Option<String> {
    let trimmed = destination.trim();
    if trimmed.is_empty() || trimmed.starts_with('#') {
        return None;
    }
    let normalized = if trimmed.starts_with("//") {
        format!("https:{trimmed}")
    } else {
        trimmed.to_string()
    };
    let web = match link_scheme(&normalized) {
        Some(scheme) => {
            if !LINK_SCHEMES
                .iter()
                .any(|allowed| scheme.eq_ignore_ascii_case(allowed))
            {
                return None;
            }
            !scheme.eq_ignore_ascii_case("mailto") && !scheme.eq_ignore_ascii_case("tel")
        }
        None => false,
    };
    let encoded = encode_link_target(&normalized, web);
    if encoded.is_empty() {
        None
    } else {
        Some(encoded)
    }
}

fn is_email_address(text: &str) -> bool {
    let Some((local, domain)) = text.split_once('@') else {
        return false;
    };
    let local_ok = !local.is_empty()
        && local
            .chars()
            .all(|ch| ch.is_ascii_alphanumeric() || ".!#$%&'*+/=?^_`{|}~-".contains(ch));
    let domain_ok = domain.contains('.')
        && domain.split('.').all(|label| {
            !label.is_empty()
                && !label.starts_with('-')
                && !label.ends_with('-')
                && label
                    .chars()
                    .all(|ch| ch.is_ascii_alphanumeric() || ch == '-')
        });
    local_ok && domain_ok
}

fn skip_link_whitespace(chars: &[char], start: usize) -> usize {
    let mut index = start;
    while chars
        .get(index)
        .is_some_and(|ch| matches!(ch, ' ' | '\t' | '\n'))
    {
        index += 1;
    }
    index
}

fn parse_link_tail(chars: &[char], start: usize) -> Option<(String, usize)> {
    if chars.get(start) != Some(&'(') {
        return None;
    }
    let mut index = skip_link_whitespace(chars, start + 1);
    let mut destination = String::new();
    if chars.get(index) == Some(&'<') {
        index += 1;
        loop {
            let ch = *chars.get(index)?;
            if destination.len() > MAX_LINK_CHARS {
                return None;
            }
            match ch {
                '>' => {
                    index += 1;
                    break;
                }
                '<' | '\n' => return None,
                '\\' => match chars.get(index + 1) {
                    Some(escaped) if escaped.is_ascii_punctuation() => {
                        destination.push(*escaped);
                        index += 2;
                    }
                    _ => {
                        destination.push('\\');
                        index += 1;
                    }
                },
                _ => {
                    destination.push(ch);
                    index += 1;
                }
            }
        }
    } else {
        let mut depth = 0usize;
        while let Some(&ch) = chars.get(index) {
            if destination.len() > MAX_LINK_CHARS {
                return None;
            }
            match ch {
                '\\' => match chars.get(index + 1) {
                    Some(escaped) if escaped.is_ascii_punctuation() => {
                        destination.push(*escaped);
                        index += 2;
                    }
                    _ => {
                        destination.push('\\');
                        index += 1;
                    }
                },
                '(' => {
                    depth += 1;
                    destination.push(ch);
                    index += 1;
                }
                ')' => {
                    if depth == 0 {
                        break;
                    }
                    depth -= 1;
                    destination.push(ch);
                    index += 1;
                }
                _ if ch.is_whitespace() || ch.is_control() => break,
                _ => {
                    destination.push(ch);
                    index += 1;
                }
            }
        }
        if depth != 0 {
            return None;
        }
    }
    let after_destination = index;
    index = skip_link_whitespace(chars, index);
    if index > after_destination {
        if let Some(closing) = chars.get(index).and_then(|quote| match quote {
            '"' => Some('"'),
            '\'' => Some('\''),
            '(' => Some(')'),
            _ => None,
        }) {
            let title_start = index;
            index += 1;
            loop {
                let ch = *chars.get(index)?;
                if index - title_start > MAX_LINK_CHARS {
                    return None;
                }
                if ch == '\\' {
                    index += 2;
                } else if ch == closing {
                    index += 1;
                    break;
                } else {
                    index += 1;
                }
            }
            index = skip_link_whitespace(chars, index);
        }
    }
    if chars.get(index) == Some(&')') {
        Some((destination, index + 1))
    } else {
        None
    }
}

fn angle_autolink(chars: &[char], start: usize) -> Option<(String, String, usize)> {
    let mut index = start + 1;
    let mut label = String::new();
    loop {
        let ch = *chars.get(index)?;
        if ch == '>' {
            break;
        }
        if ch == '<' || ch.is_whitespace() || ch.is_control() || label.len() > MAX_LINK_CHARS {
            return None;
        }
        label.push(ch);
        index += 1;
    }
    let target = if link_scheme(&label).is_some() {
        resolve_link_target(&label)?
    } else if is_email_address(&label) {
        format!("mailto:{label}")
    } else {
        return None;
    };
    Some((label, target, index + 1))
}

fn line_break_tag_end(chars: &[char], start: usize) -> Option<usize> {
    let letter_at = |offset: usize, letter: char| {
        chars
            .get(start + offset)
            .is_some_and(|ch| ch.eq_ignore_ascii_case(&letter))
    };
    if !(letter_at(1, 'b') && letter_at(2, 'r')) {
        return None;
    }
    let mut index = start + 3;
    while chars.get(index).is_some_and(|ch| matches!(ch, ' ' | '\t')) {
        index += 1;
    }
    if chars.get(index) == Some(&'/') {
        index += 1;
    }
    if chars.get(index) == Some(&'>') {
        Some(index + 1)
    } else {
        None
    }
}

fn named_entity(name: &str) -> Option<&'static str> {
    let value = match name {
        "amp" => "&",
        "lt" => "<",
        "gt" => ">",
        "quot" => "\"",
        "apos" => "'",
        "nbsp" => "\u{a0}",
        "ensp" => "\u{2002}",
        "emsp" => "\u{2003}",
        "thinsp" => "\u{2009}",
        "copy" => "\u{a9}",
        "reg" => "\u{ae}",
        "trade" => "\u{2122}",
        "hellip" => "\u{2026}",
        "mdash" => "\u{2014}",
        "ndash" => "\u{2013}",
        "lsquo" => "\u{2018}",
        "rsquo" => "\u{2019}",
        "ldquo" => "\u{201c}",
        "rdquo" => "\u{201d}",
        "laquo" => "\u{ab}",
        "raquo" => "\u{bb}",
        "times" => "\u{d7}",
        "divide" => "\u{f7}",
        "middot" => "\u{b7}",
        "bull" => "\u{2022}",
        "deg" => "\u{b0}",
        "plusmn" => "\u{b1}",
        "micro" => "\u{b5}",
        "sect" => "\u{a7}",
        "para" => "\u{b6}",
        "le" => "\u{2264}",
        "ge" => "\u{2265}",
        "ne" => "\u{2260}",
        "asymp" => "\u{2248}",
        "infin" => "\u{221e}",
        "larr" => "\u{2190}",
        "rarr" => "\u{2192}",
        "uarr" => "\u{2191}",
        "darr" => "\u{2193}",
        "harr" => "\u{2194}",
        "check" => "\u{2713}",
        "cross" => "\u{2717}",
        "euro" => "\u{20ac}",
        "pound" => "\u{a3}",
        "yen" => "\u{a5}",
        "cent" => "\u{a2}",
        _ => return None,
    };
    Some(value)
}

fn decode_entity(chars: &[char], start: usize) -> Option<(String, usize)> {
    let mut index = start + 1;
    let mut name = String::new();
    loop {
        let ch = *chars.get(index)?;
        if ch == ';' {
            break;
        }
        if !(ch.is_ascii_alphanumeric() || ch == '#') || name.len() >= 32 {
            return None;
        }
        name.push(ch);
        index += 1;
    }
    let end = index + 1;
    let Some(number) = name.strip_prefix('#') else {
        return named_entity(&name).map(|value| (value.to_string(), end));
    };
    let code = match number.strip_prefix(['x', 'X']) {
        Some(hex) if !hex.is_empty() && hex.len() <= 6 => u32::from_str_radix(hex, 16).ok()?,
        Some(_) => return None,
        None if !number.is_empty() && number.len() <= 7 => number.parse::<u32>().ok()?,
        None => return None,
    };
    let decoded = char::from_u32(code)
        .filter(|ch| *ch != '\0')
        .unwrap_or('\u{fffd}');
    Some((decoded.to_string(), end))
}

fn bare_url_scheme_length(chars: &[char], start: usize) -> usize {
    for prefix in ["https://", "http://"] {
        let matched = prefix.chars().enumerate().all(|(offset, expected)| {
            chars
                .get(start + offset)
                .is_some_and(|ch| ch.eq_ignore_ascii_case(&expected))
        });
        if matched {
            return prefix.len();
        }
    }
    0
}

fn is_bare_url_char(ch: char) -> bool {
    ch.is_ascii_graphic() && !matches!(ch, '<' | '>' | '"' | '`' | '\\')
}

fn count_char(label: &[char], wanted: char) -> usize {
    label.iter().filter(|ch| **ch == wanted).count()
}

fn trim_bare_url_tail(label: &mut Vec<char>) {
    while let Some(&last) = label.last() {
        let removable = match last {
            '?' | '!' | '.' | ',' | ':' | ';' | '*' | '_' | '~' | '\'' => true,
            ')' => count_char(label, ')') > count_char(label, '('),
            ']' => count_char(label, ']') > count_char(label, '['),
            '}' => count_char(label, '}') > count_char(label, '{'),
            _ => false,
        };
        if !removable {
            break;
        }
        label.pop();
    }
}

struct InlineScanner<'c> {
    chars: &'c [char],
    pos: usize,
    items: Vec<InlineItem>,
    pending: String,
    brackets: Vec<usize>,
    targets: Vec<String>,
    exhausted_backticks: Vec<usize>,
}

impl InlineScanner<'_> {
    fn scan(&mut self) {
        while let Some(&ch) = self.chars.get(self.pos) {
            match ch {
                '\\' => self.scan_backslash(),
                '\n' => self.scan_line_ending(),
                '`' => self.scan_code_span(),
                '*' | '_' | '~' => self.scan_delimiter_run(ch),
                '[' => self.open_bracket(false, 1),
                '!' if self.chars.get(self.pos + 1) == Some(&'[') => self.open_bracket(true, 2),
                ']' => self.close_bracket(),
                '<' => self.scan_angle(),
                '&' => self.scan_entity(),
                'h' | 'H' => self.scan_bare_url(ch),
                _ => {
                    self.pending.push(ch);
                    self.pos += 1;
                }
            }
        }
        self.flush_pending();
    }

    fn flush_pending(&mut self) {
        if !self.pending.is_empty() {
            let text = std::mem::take(&mut self.pending);
            self.items.push(InlineItem {
                node: InlineNode::Text(text),
                link: None,
            });
        }
    }

    fn push_node(&mut self, node: InlineNode) {
        self.flush_pending();
        self.items.push(InlineItem { node, link: None });
    }

    fn push_linked_text(&mut self, text: String, target: Option<String>) {
        let link = target.map(|url| {
            let index = self.targets.len();
            self.targets.push(url);
            index
        });
        self.flush_pending();
        self.items.push(InlineItem {
            node: InlineNode::Text(text),
            link,
        });
    }

    fn trim_pending_end(&mut self) {
        let kept = self.pending.trim_end_matches([' ', '\t']).len();
        self.pending.truncate(kept);
    }

    fn skip_inline_spaces(&mut self) {
        while self
            .chars
            .get(self.pos)
            .is_some_and(|ch| matches!(ch, ' ' | '\t'))
        {
            self.pos += 1;
        }
    }

    fn run_length(&self, start: usize, marker: char) -> usize {
        self.chars.get(start..).map_or(0, |rest| {
            rest.iter().take_while(|ch| **ch == marker).count()
        })
    }

    fn scan_backslash(&mut self) {
        match self.chars.get(self.pos + 1).copied() {
            Some('\n') => {
                self.trim_pending_end();
                self.push_node(InlineNode::HardBreak);
                self.pos += 2;
                self.skip_inline_spaces();
            }
            Some(escaped) if escaped.is_ascii_punctuation() => {
                self.pending.push(escaped);
                self.pos += 2;
            }
            _ => {
                self.pending.push('\\');
                self.pos += 1;
            }
        }
    }

    fn scan_line_ending(&mut self) {
        let trailing_spaces = self
            .pending
            .chars()
            .rev()
            .take_while(|ch| *ch == ' ')
            .count();
        self.trim_pending_end();
        self.push_node(if trailing_spaces >= 2 {
            InlineNode::HardBreak
        } else {
            InlineNode::SoftBreak
        });
        self.pos += 1;
        self.skip_inline_spaces();
    }

    fn scan_code_span(&mut self) {
        let length = self.run_length(self.pos, '`').max(1);
        let content_start = self.pos + length;
        if !self.exhausted_backticks.contains(&length) {
            let mut index = content_start;
            while let Some(&ch) = self.chars.get(index) {
                if ch != '`' {
                    index += 1;
                    continue;
                }
                let closing = self.run_length(index, '`').max(1);
                if closing == length {
                    let content: String = self
                        .chars
                        .get(content_start..index)
                        .unwrap_or(&[])
                        .iter()
                        .map(|ch| if *ch == '\n' { ' ' } else { *ch })
                        .collect();
                    self.push_node(InlineNode::Code(normalize_code_span(content)));
                    self.pos = index + closing;
                    return;
                }
                index += closing;
            }
            self.exhausted_backticks.push(length);
        }
        for _ in 0..length {
            self.pending.push('`');
        }
        self.pos = content_start;
    }

    fn scan_delimiter_run(&mut self, marker: char) {
        let start = self.pos;
        let length = self.run_length(start, marker).max(1);
        let end = start + length;
        self.pos = end;
        if marker == '~' && length != 2 {
            for _ in 0..length {
                self.pending.push(marker);
            }
            return;
        }
        let before = start
            .checked_sub(1)
            .and_then(|index| self.chars.get(index))
            .copied();
        let after = self.chars.get(end).copied();
        let (left, right) = delimiter_flanking(before, after);
        let (can_open, can_close) = if marker == '_' {
            let punct_before = before.is_some_and(is_punctuation_character);
            let punct_after = after.is_some_and(is_punctuation_character);
            (
                left && (!right || punct_before),
                right && (!left || punct_after),
            )
        } else {
            (left, right)
        };
        self.push_node(InlineNode::Delimiter(DelimiterRun {
            marker,
            remaining: length,
            length,
            can_open,
            can_close,
            active: true,
            opened: Vec::new(),
            closed: Vec::new(),
        }));
    }

    fn open_bracket(&mut self, image: bool, width: usize) {
        self.flush_pending();
        self.brackets.push(self.items.len());
        self.items.push(InlineItem {
            node: InlineNode::Bracket {
                image,
                active: true,
            },
            link: None,
        });
        self.pos += width;
    }

    fn close_bracket(&mut self) {
        let opening = self.brackets.pop().and_then(|index| {
            match self.items.get(index).map(|item| &item.node) {
                Some(InlineNode::Bracket { image, active }) => Some((index, *image, *active)),
                _ => None,
            }
        });
        let link = opening.and_then(|(index, image, active)| {
            if !active {
                return None;
            }
            parse_link_tail(self.chars, self.pos + 1)
                .map(|(destination, next)| (index, image, destination, next))
        });
        let Some((open_index, image, destination, next)) = link else {
            self.pending.push(']');
            self.pos += 1;
            return;
        };
        self.flush_pending();
        self.pos = next;
        resolve_emphasis(&mut self.items, open_index + 1);
        let label = items_plain_text(self.items.get(open_index + 1..).unwrap_or(&[]));
        if image {
            self.items.truncate(open_index);
            if let Some((caption, target)) = image_reference(&label, &destination) {
                self.push_linked_text(caption, target);
            }
            return;
        }
        if let Some(item) = self.items.get_mut(open_index) {
            item.node = InlineNode::Text(String::new());
        }
        if label.trim().is_empty() {
            self.items.push(InlineItem {
                node: InlineNode::Text(destination.trim().to_string()),
                link: None,
            });
        }
        let Some(target) = resolve_link_target(&destination) else {
            return;
        };
        let target_index = self.targets.len();
        self.targets.push(target);
        for item in self.items.iter_mut().skip(open_index + 1) {
            item.link = Some(target_index);
        }
        for index in &self.brackets {
            if let Some(InlineItem {
                node:
                    InlineNode::Bracket {
                        image: false,
                        active,
                    },
                ..
            }) = self.items.get_mut(*index)
            {
                *active = false;
            }
        }
    }

    fn scan_angle(&mut self) {
        if let Some((label, target, next)) = angle_autolink(self.chars, self.pos) {
            self.push_linked_text(label, Some(target));
            self.pos = next;
            return;
        }
        if let Some(next) = line_break_tag_end(self.chars, self.pos) {
            self.trim_pending_end();
            self.push_node(InlineNode::HardBreak);
            self.pos = next;
            self.skip_inline_spaces();
            return;
        }
        self.pending.push('<');
        self.pos += 1;
    }

    fn scan_entity(&mut self) {
        match decode_entity(self.chars, self.pos) {
            Some((decoded, next)) => {
                self.pending.push_str(&decoded);
                self.pos = next;
            }
            None => {
                self.pending.push('&');
                self.pos += 1;
            }
        }
    }

    fn scan_bare_url(&mut self, first: char) {
        let start = self.pos;
        let scheme_length = bare_url_scheme_length(self.chars, start);
        let at_boundary = start
            .checked_sub(1)
            .and_then(|index| self.chars.get(index))
            .map_or(true, |ch| !ch.is_ascii_alphanumeric());
        if scheme_length == 0 || !at_boundary {
            self.pending.push(first);
            self.pos += 1;
            return;
        }
        let inside_bracket = !self.brackets.is_empty();
        let mut label: Vec<char> = Vec::new();
        let mut ends: Vec<usize> = Vec::new();
        let mut index = start;
        let mut square_depth = 0usize;
        while let Some(&ch) = self.chars.get(index) {
            if label.len() >= MAX_LINK_CHARS {
                break;
            }
            if ch == '\\' {
                match self.chars.get(index + 1) {
                    Some(&escaped)
                        if escaped.is_ascii_punctuation() && is_bare_url_char(escaped) =>
                    {
                        label.push(escaped);
                        index += 2;
                        ends.push(index);
                        continue;
                    }
                    _ => break,
                }
            }
            if !is_bare_url_char(ch) {
                break;
            }
            if ch == '[' {
                square_depth += 1;
            }
            if ch == ']' {
                if square_depth == 0 && inside_bracket {
                    break;
                }
                square_depth = square_depth.saturating_sub(1);
            }
            label.push(ch);
            index += 1;
            ends.push(index);
        }
        trim_bare_url_tail(&mut label);
        let host_ok = label
            .get(scheme_length)
            .is_some_and(|ch| ch.is_ascii_alphanumeric() || *ch == '[');
        let end = label
            .len()
            .checked_sub(1)
            .and_then(|last| ends.get(last))
            .copied();
        let (Some(end), true) = (end, host_ok) else {
            self.pending.push(first);
            self.pos += 1;
            return;
        };
        let text: String = label.into_iter().collect();
        match resolve_link_target(&text) {
            Some(target) => self.push_linked_text(text, Some(target)),
            None => self.pending.push_str(&text),
        }
        self.pos = end.max(start + 1);
    }
}

fn items_plain_text(items: &[InlineItem]) -> String {
    let mut plain = String::new();
    for item in items {
        match &item.node {
            InlineNode::Text(text) | InlineNode::Code(text) => plain.push_str(text),
            InlineNode::Delimiter(run) => {
                for _ in 0..run.remaining {
                    plain.push(run.marker);
                }
            }
            InlineNode::Bracket { image, .. } => plain.push_str(bracket_literal(*image)),
            InlineNode::HardBreak | InlineNode::SoftBreak => plain.push(' '),
        }
    }
    plain
}

fn delimiter_run<'i>(
    items: &'i [InlineItem],
    stack: &[usize],
    slot: usize,
) -> Option<&'i DelimiterRun> {
    let index = *stack.get(slot)?;
    match &items.get(index)?.node {
        InlineNode::Delimiter(run) => Some(run),
        _ => None,
    }
}

fn delimiter_run_mut<'i>(
    items: &'i mut [InlineItem],
    stack: &[usize],
    slot: usize,
) -> Option<&'i mut DelimiterRun> {
    let index = *stack.get(slot)?;
    let item = items.get_mut(index)?;
    match &mut item.node {
        InlineNode::Delimiter(run) => Some(run),
        _ => None,
    }
}

fn unlink_slot(previous: &mut [Option<usize>], following: &mut [Option<usize>], slot: usize) {
    let before = previous.get(slot).copied().flatten();
    let after = following.get(slot).copied().flatten();
    if let Some(index) = before {
        if let Some(entry) = following.get_mut(index) {
            *entry = after;
        }
    }
    if let Some(index) = after {
        if let Some(entry) = previous.get_mut(index) {
            *entry = before;
        }
    }
}

fn resolve_emphasis(items: &mut [InlineItem], bottom: usize) {
    let stack: Vec<usize> = items
        .iter()
        .enumerate()
        .skip(bottom)
        .filter(|(_, item)| matches!(&item.node, InlineNode::Delimiter(run) if run.active))
        .map(|(index, _)| index)
        .collect();
    let count = stack.len();
    let mut previous: Vec<Option<usize>> = (0..count).map(|slot| slot.checked_sub(1)).collect();
    let mut following: Vec<Option<usize>> = (0..count)
        .map(|slot| Some(slot + 1).filter(|next| *next < count))
        .collect();
    let mut floors: [[[Option<usize>; 3]; 2]; 3] = [[[None; 3]; 2]; 3];
    let mut cursor = if count == 0 { None } else { Some(0usize) };
    while let Some(slot) = cursor {
        let next_slot = following.get(slot).copied().flatten();
        let closer = delimiter_run(items, &stack, slot).map(|run| {
            (
                run.marker,
                run.can_open,
                run.can_close,
                run.length,
                run.remaining,
            )
        });
        let Some((marker, can_open, can_close, length, remaining)) = closer else {
            cursor = next_slot;
            continue;
        };
        if !can_close || remaining == 0 {
            cursor = next_slot;
            continue;
        }
        let class = match marker {
            '*' => 0usize,
            '_' => 1,
            _ => 2,
        };
        let opens = usize::from(can_open);
        let floor = floors[class][opens][length % 3];
        let mut candidate = previous.get(slot).copied().flatten();
        let mut matched: Option<(usize, usize)> = None;
        while let Some(opener_slot) = candidate {
            if floor.is_some_and(|limit| opener_slot <= limit) {
                break;
            }
            if let Some(opener) = delimiter_run(items, &stack, opener_slot) {
                if opener.marker == marker && opener.can_open && opener.remaining > 0 {
                    let blocked = marker != '~'
                        && (can_open || opener.can_close)
                        && (opener.length + length) % 3 == 0
                        && !(opener.length % 3 == 0 && length % 3 == 0);
                    if !blocked {
                        matched = Some((opener_slot, opener.remaining));
                        break;
                    }
                }
            }
            candidate = previous.get(opener_slot).copied().flatten();
        }
        let Some((opener_slot, opener_remaining)) = matched else {
            floors[class][opens][length % 3] = previous.get(slot).copied().flatten();
            if !can_open {
                unlink_slot(&mut previous, &mut following, slot);
            }
            cursor = next_slot;
            continue;
        };
        let used = if marker == '~' || (opener_remaining >= 2 && remaining >= 2) {
            2
        } else {
            1
        };
        let emphasis = match (marker, used) {
            ('~', _) => Emphasis::Strike,
            (_, 2) => Emphasis::Bold,
            _ => Emphasis::Italic,
        };
        if let Some(run) = delimiter_run_mut(items, &stack, opener_slot) {
            run.remaining = run.remaining.saturating_sub(used);
            run.opened.push(emphasis);
        }
        if let Some(run) = delimiter_run_mut(items, &stack, slot) {
            run.remaining = run.remaining.saturating_sub(used);
            run.closed.push(emphasis);
        }
        if let Some(entry) = following.get_mut(opener_slot) {
            *entry = Some(slot);
        }
        if let Some(entry) = previous.get_mut(slot) {
            *entry = Some(opener_slot);
        }
        if opener_remaining <= used {
            unlink_slot(&mut previous, &mut following, opener_slot);
        }
        if remaining <= used {
            unlink_slot(&mut previous, &mut following, slot);
            cursor = next_slot;
        }
    }
    for index in stack {
        if let Some(InlineItem {
            node: InlineNode::Delimiter(run),
            ..
        }) = items.get_mut(index)
        {
            run.active = false;
        }
    }
}

#[derive(Default)]
struct EmphasisDepth {
    bold: usize,
    italic: usize,
    strike: usize,
}

impl EmphasisDepth {
    fn counter(&mut self, emphasis: Emphasis) -> &mut usize {
        match emphasis {
            Emphasis::Bold => &mut self.bold,
            Emphasis::Italic => &mut self.italic,
            Emphasis::Strike => &mut self.strike,
        }
    }

    fn open(&mut self, emphasis: Emphasis) {
        let counter = self.counter(emphasis);
        *counter = counter.saturating_add(1);
    }

    fn close(&mut self, emphasis: Emphasis) {
        let counter = self.counter(emphasis);
        *counter = counter.saturating_sub(1);
    }

    fn style(&self, code: bool) -> InlineStyle {
        InlineStyle {
            bold: self.bold > 0,
            italic: self.italic > 0,
            strike: self.strike > 0,
            code,
        }
    }
}

struct SpanBuilder<'t> {
    spans: Vec<InlineSpan>,
    targets: &'t [String],
    pending_soft_break: Option<(InlineStyle, Option<usize>)>,
    last_char: Option<char>,
}

impl SpanBuilder<'_> {
    fn push(&mut self, text: &str, style: InlineStyle, link: Option<usize>) {
        let targets = self.targets;
        let target = match link {
            Some(index) => targets.get(index),
            None => None,
        };
        if let Some(InlineSpan::Text {
            text: previous,
            style: previous_style,
            link: previous_link,
        }) = self.spans.last_mut()
        {
            if *previous_style == style && previous_link.as_ref() == target {
                previous.push_str(text);
                return;
            }
        }
        self.spans.push(InlineSpan::Text {
            text: text.to_string(),
            style,
            link: target.cloned(),
        });
    }

    fn text(&mut self, text: &str, style: InlineStyle, link: Option<usize>) {
        let Some(first) = text.chars().next() else {
            return;
        };
        if let Some((soft_style, soft_link)) = self.pending_soft_break.take() {
            if self
                .last_char
                .is_some_and(|before| needs_joining_space(before, first))
            {
                self.push(" ", soft_style, soft_link);
            }
        }
        self.push(text, style, link);
        self.last_char = text.chars().next_back();
    }

    fn soft_break(&mut self, style: InlineStyle, link: Option<usize>) {
        if self.last_char.is_some() {
            self.pending_soft_break = Some((style, link));
        }
    }

    fn hard_break(&mut self) {
        self.pending_soft_break = None;
        self.last_char = None;
        if !self.spans.is_empty() {
            self.spans.push(InlineSpan::Break);
        }
    }

    fn finish(mut self) -> Vec<InlineSpan> {
        while matches!(self.spans.last(), Some(InlineSpan::Break)) {
            self.spans.pop();
        }
        self.spans
    }
}

fn flatten_inline(items: &[InlineItem], targets: &[String]) -> Vec<InlineSpan> {
    let mut builder = SpanBuilder {
        spans: Vec::new(),
        targets,
        pending_soft_break: None,
        last_char: None,
    };
    let mut depth = EmphasisDepth::default();
    for item in items {
        match &item.node {
            InlineNode::Text(text) => builder.text(text, depth.style(false), item.link),
            InlineNode::Code(text) => builder.text(text, depth.style(true), item.link),
            InlineNode::Delimiter(run) => {
                for emphasis in &run.closed {
                    depth.close(*emphasis);
                }
                if run.remaining > 0 {
                    let literal = run.marker.to_string().repeat(run.remaining);
                    builder.text(&literal, depth.style(false), item.link);
                }
                for emphasis in &run.opened {
                    depth.open(*emphasis);
                }
            }
            InlineNode::Bracket { image, .. } => {
                builder.text(bracket_literal(*image), depth.style(false), item.link);
            }
            InlineNode::HardBreak => builder.hard_break(),
            InlineNode::SoftBreak => builder.soft_break(depth.style(false), item.link),
        }
    }
    builder.finish()
}
