// SPDX-License-Identifier: MIT
// Copyright (c) 2025-2026 SenWeaver
// Licensed under the MIT License.

use std::collections::HashMap;
use std::io::{Cursor, Write};
use std::path::Path;

use image::ImageDecoder;

use super::render::{
    RenderBackground, RenderBlock, RenderDeck, RenderImageBlock, RenderLine, RenderShapeBlock,
    RenderSlide, RenderTableBlock, RenderTextBlock, TABLE_HAIRLINE_ALPHA, TABLE_ROW_FILL_ALPHA,
};

const EMU_SLIDE_CY: u64 = 6_858_000;
const EMU_NOTES_CX: u64 = 6_858_000;
const EMU_NOTES_CY: u64 = 9_144_000;
const MAX_LINE_WIDTH_EMU: i64 = 20_116_800;

const MAX_IMAGE_BYTES: u64 = 64 * 1024 * 1024;
const JPEG_QUALITY: u8 = 92;

const PLACEHOLDER_FILL: &str = "E5E7EB";
const PLACEHOLDER_OUTLINE: &str = "9CA3AF";
const PLACEHOLDER_TEXT: &str = "374151";

const REL_NS: &str = "http://schemas.openxmlformats.org/package/2006/relationships";
const R_OFFICE_DOC: &str =
    "http://schemas.openxmlformats.org/officeDocument/2006/relationships/officeDocument";
const R_CORE_PROPS: &str =
    "http://schemas.openxmlformats.org/package/2006/relationships/metadata/core-properties";
const R_EXT_PROPS: &str =
    "http://schemas.openxmlformats.org/officeDocument/2006/relationships/extended-properties";
const R_SLIDE_MASTER: &str =
    "http://schemas.openxmlformats.org/officeDocument/2006/relationships/slideMaster";
const R_NOTES_MASTER: &str =
    "http://schemas.openxmlformats.org/officeDocument/2006/relationships/notesMaster";
const R_SLIDE: &str = "http://schemas.openxmlformats.org/officeDocument/2006/relationships/slide";
const R_SLIDE_LAYOUT: &str =
    "http://schemas.openxmlformats.org/officeDocument/2006/relationships/slideLayout";
const R_THEME: &str = "http://schemas.openxmlformats.org/officeDocument/2006/relationships/theme";
const R_IMAGE: &str = "http://schemas.openxmlformats.org/officeDocument/2006/relationships/image";
const R_NOTES_SLIDE: &str =
    "http://schemas.openxmlformats.org/officeDocument/2006/relationships/notesSlide";
const R_PRES_PROPS: &str =
    "http://schemas.openxmlformats.org/officeDocument/2006/relationships/presProps";
const R_VIEW_PROPS: &str =
    "http://schemas.openxmlformats.org/officeDocument/2006/relationships/viewProps";
const R_TABLE_STYLES: &str =
    "http://schemas.openxmlformats.org/officeDocument/2006/relationships/tableStyles";

const NS_A: &str = "http://schemas.openxmlformats.org/drawingml/2006/main";
const NS_P: &str = "http://schemas.openxmlformats.org/presentationml/2006/main";
const NS_R: &str = "http://schemas.openxmlformats.org/officeDocument/2006/relationships";

fn xml_escape(input: &str) -> String {
    let mut out = String::with_capacity(input.len() + 8);
    for ch in input.chars() {
        match ch {
            '&' => out.push_str("&amp;"),
            '<' => out.push_str("&lt;"),
            '>' => out.push_str("&gt;"),
            '"' => out.push_str("&quot;"),
            '\'' => out.push_str("&apos;"),
            '\t' => out.push_str("&#9;"),
            '\n' => out.push_str("&#10;"),
            '\r' => out.push_str("&#13;"),
            '\u{0}'..='\u{8}'
            | '\u{b}'
            | '\u{c}'
            | '\u{e}'..='\u{1f}'
            | '\u{fffe}'
            | '\u{ffff}' => {}
            _ => out.push(ch),
        }
    }
    out
}

fn single_line(input: &str) -> String {
    input.split_whitespace().collect::<Vec<_>>().join(" ")
}

fn hex6(raw: &str) -> String {
    let hex: String = raw
        .trim()
        .trim_start_matches('#')
        .chars()
        .filter(|c| c.is_ascii_hexdigit())
        .take(6)
        .collect::<String>()
        .to_ascii_uppercase();
    if hex.len() == 6 {
        hex
    } else if hex.len() == 3 {
        hex.chars().flat_map(|c| [c, c]).collect()
    } else {
        "000000".to_string()
    }
}

fn slide_emu(stage_w: u32, stage_h: u32) -> (u64, u64) {
    let w = stage_w.max(1) as u64;
    let h = stage_h.max(1) as u64;
    let cx = (EMU_SLIDE_CY.saturating_mul(w) / h / 100) * 100;
    (cx.max(914_400), EMU_SLIDE_CY)
}

fn rels_xml(entries: &[(String, &str, String)]) -> String {
    let mut out = format!(
        "<?xml version=\"1.0\" encoding=\"UTF-8\" standalone=\"yes\"?>\n<Relationships xmlns=\"{REL_NS}\">"
    );
    for (id, rel_type, target) in entries {
        out.push_str(&format!(
            "<Relationship Id=\"{}\" Type=\"{}\" Target=\"{}\"/>",
            xml_escape(id),
            xml_escape(rel_type),
            xml_escape(target)
        ));
    }
    out.push_str("</Relationships>");
    out
}

struct EmuMapper {
    sx: f64,
    sy: f64,
}

impl EmuMapper {
    fn new(cx: u64, cy: u64, stage_w: u32, stage_h: u32) -> Self {
        Self {
            sx: cx as f64 / stage_w.max(1) as f64,
            sy: cy as f64 / stage_h.max(1) as f64,
        }
    }

    fn x(&self, px: f64) -> i64 {
        (px * self.sx).round() as i64
    }

    fn y(&self, px: f64) -> i64 {
        (px * self.sy).round() as i64
    }

    fn rect(&self, x: f64, y: f64, w: f64, h: f64) -> (i64, i64, i64, i64) {
        (
            self.x(x),
            self.y(y),
            ((w.max(0.5) * self.sx).round() as i64).max(6_350),
            ((h.max(0.5) * self.sy).round() as i64).max(6_350),
        )
    }

    fn stroke(&self, px: f64) -> i64 {
        ((px.max(0.0) * self.sy).round() as i64).clamp(1, MAX_LINE_WIDTH_EMU)
    }
}

#[derive(Clone, Copy)]
struct Frame {
    x: f64,
    y: f64,
    w: f64,
    h: f64,
}

fn font_size_attr(px: f64) -> u64 {
    ((px.max(8.0) * 50.0).round() as u64).clamp(400, 40_000)
}

fn align_code(raw: &str) -> &'static str {
    match raw.trim().to_ascii_lowercase().as_str() {
        "center" | "ctr" => "ctr",
        "right" | "end" | "r" => "r",
        "justify" | "just" => "just",
        _ => "l",
    }
}

fn anchor_code(raw: &str) -> &'static str {
    match raw.trim().to_ascii_lowercase().as_str() {
        "middle" | "center" | "ctr" => "ctr",
        "bottom" | "b" => "b",
        _ => "t",
    }
}

#[derive(Clone, Copy, PartialEq, Eq)]
enum ImageKind {
    Png,
    Jpeg,
    Gif,
    Bmp,
    Ico,
    Tiff,
    WebP,
    Avif,
    Heif,
    Svg,
    Markup,
    Unknown,
}

impl ImageKind {
    fn sniff(bytes: &[u8]) -> Self {
        if bytes.starts_with(&[0x89, b'P', b'N', b'G', 0x0D, 0x0A, 0x1A, 0x0A]) {
            return Self::Png;
        }
        if bytes.starts_with(&[0xFF, 0xD8, 0xFF]) {
            return Self::Jpeg;
        }
        if bytes.starts_with(b"GIF87a") || bytes.starts_with(b"GIF89a") {
            return Self::Gif;
        }
        if bytes.len() >= 12 && bytes.starts_with(b"RIFF") && &bytes[8..12] == b"WEBP" {
            return Self::WebP;
        }
        if bytes.len() >= 12 && &bytes[4..8] == b"ftyp" {
            return match &bytes[8..12] {
                b"avif" | b"avis" => Self::Avif,
                b"heic" | b"heix" | b"hevc" | b"hevx" | b"heim" | b"heis" | b"mif1" | b"msf1" => {
                    Self::Heif
                }
                _ => Self::Unknown,
            };
        }
        if bytes.starts_with(b"II*\0") || bytes.starts_with(b"MM\0*") {
            return Self::Tiff;
        }
        if bytes.starts_with(&[0, 0, 1, 0]) || bytes.starts_with(&[0, 0, 2, 0]) {
            return Self::Ico;
        }
        if bytes.len() >= 26 && bytes.starts_with(b"BM") {
            return Self::Bmp;
        }
        let head = String::from_utf8_lossy(&bytes[..bytes.len().min(2048)]).to_ascii_lowercase();
        let head = head.trim_start_matches('\u{feff}').trim_start();
        if head.starts_with('<') {
            if head.contains("<svg") {
                return Self::Svg;
            }
            return Self::Markup;
        }
        Self::Unknown
    }

    fn describe(self) -> &'static str {
        match self {
            Self::Png => "a PNG image",
            Self::Jpeg => "a JPEG image",
            Self::Gif => "a GIF image",
            Self::Bmp => "a BMP image",
            Self::Ico => "an ICO image",
            Self::Tiff => "a TIFF image",
            Self::WebP => "a WebP image",
            Self::Avif => "an AVIF image",
            Self::Heif => "a HEIC/HEIF image",
            Self::Svg => "an SVG vector image",
            Self::Markup => "an HTML or XML document rather than an image",
            Self::Unknown => "not a recognized image file",
        }
    }

    fn codec(self) -> Option<image::ImageFormat> {
        match self {
            Self::Gif => Some(image::ImageFormat::Gif),
            Self::Bmp => Some(image::ImageFormat::Bmp),
            Self::Ico => Some(image::ImageFormat::Ico),
            Self::Tiff => Some(image::ImageFormat::Tiff),
            Self::WebP => Some(image::ImageFormat::WebP),
            Self::Avif => Some(image::ImageFormat::Avif),
            _ => None,
        }
    }
}

pub fn supported_image_formats() -> String {
    let convertible: Vec<&str> = [
        (image::ImageFormat::Bmp, "BMP"),
        (image::ImageFormat::Gif, "GIF"),
        (image::ImageFormat::Ico, "ICO"),
        (image::ImageFormat::Tiff, "TIFF"),
        (image::ImageFormat::WebP, "WebP"),
    ]
    .iter()
    .filter(|(format, _)| format.reading_enabled())
    .map(|(_, name)| *name)
    .collect();
    if convertible.is_empty() {
        "Supported image formats: PNG and JPEG.".to_string()
    } else {
        format!(
            "Supported image formats: PNG and JPEG (embedded as-is); {} (converted to PNG).",
            convertible.join(", ")
        )
    }
}

struct PreparedImage {
    bytes: Vec<u8>,
    extension: &'static str,
    width: u32,
    height: u32,
    part: Option<String>,
}

fn png_dimensions(bytes: &[u8]) -> image::ImageResult<(u32, u32)> {
    image::ImageReader::with_format(Cursor::new(bytes), image::ImageFormat::Png).into_dimensions()
}

fn upright_jpeg(
    bytes: &[u8],
    orientation: image::metadata::Orientation,
) -> Option<PreparedImage> {
    let mut upright =
        image::ImageReader::with_format(Cursor::new(bytes), image::ImageFormat::Jpeg)
            .decode()
            .ok()?;
    upright.apply_orientation(orientation);
    let pixels = upright.to_rgb8();
    let mut encoded = Vec::new();
    image::codecs::jpeg::JpegEncoder::new_with_quality(&mut encoded, JPEG_QUALITY)
        .encode_image(&pixels)
        .ok()?;
    Some(PreparedImage {
        width: pixels.width(),
        height: pixels.height(),
        bytes: encoded,
        extension: "jpeg",
        part: None,
    })
}

fn prepare_jpeg(bytes: Vec<u8>) -> Result<PreparedImage, String> {
    let (width, height, orientation) = {
        let mut decoder = image::ImageReader::with_format(
            Cursor::new(bytes.as_slice()),
            image::ImageFormat::Jpeg,
        )
        .into_decoder()
        .map_err(|error| format!("has a JPEG signature but cannot be decoded ({error})."))?;
        let (width, height) = decoder.dimensions();
        let orientation = decoder
            .orientation()
            .unwrap_or(image::metadata::Orientation::NoTransforms);
        (width, height, orientation)
    };
    if width == 0 || height == 0 {
        return Err("has a JPEG signature but reports a zero size.".to_string());
    }
    if orientation != image::metadata::Orientation::NoTransforms {
        if let Some(upright) = upright_jpeg(&bytes, orientation) {
            return Ok(upright);
        }
    }
    Ok(PreparedImage {
        bytes,
        extension: "jpeg",
        width,
        height,
        part: None,
    })
}

fn transcode_to_png(bytes: &[u8], format: image::ImageFormat) -> image::ImageResult<PreparedImage> {
    let decoded = image::ImageReader::with_format(Cursor::new(bytes), format).decode()?;
    let flattened = if decoded.color().has_alpha() {
        image::DynamicImage::ImageRgba8(decoded.to_rgba8())
    } else {
        image::DynamicImage::ImageRgb8(decoded.to_rgb8())
    };
    let mut encoded = Cursor::new(Vec::new());
    flattened.write_to(&mut encoded, image::ImageFormat::Png)?;
    Ok(PreparedImage {
        bytes: encoded.into_inner(),
        extension: "png",
        width: flattened.width(),
        height: flattened.height(),
        part: None,
    })
}

fn load_image(path: &Path) -> Result<PreparedImage, String> {
    let size = std::fs::metadata(path)
        .map_err(|error| format!("cannot be read ({error})."))?
        .len();
    if size > MAX_IMAGE_BYTES {
        return Err(format!(
            "is {} MB, above the {} MB limit for embedded images — downscale or compress it.",
            size / (1024 * 1024),
            MAX_IMAGE_BYTES / (1024 * 1024)
        ));
    }
    let bytes = std::fs::read(path).map_err(|error| format!("cannot be read ({error})."))?;
    if bytes.is_empty() {
        return Err("is an empty file.".to_string());
    }
    match ImageKind::sniff(&bytes) {
        ImageKind::Png => {
            let (width, height) = png_dimensions(&bytes).map_err(|error| {
                format!("has a PNG signature but its header is corrupt ({error}).")
            })?;
            Ok(PreparedImage {
                bytes,
                extension: "png",
                width,
                height,
                part: None,
            })
        }
        ImageKind::Jpeg => prepare_jpeg(bytes),
        other => match other
            .codec()
            .filter(image::ImageFormat::reading_enabled)
        {
            Some(format) => transcode_to_png(&bytes, format).map_err(|error| {
                format!(
                    "is {} that could not be converted to PNG ({error}).",
                    other.describe()
                )
            }),
            None => Err(format!(
                "is {}; it cannot be embedded in the PPTX. {}",
                other.describe(),
                supported_image_formats()
            )),
        },
    }
}

fn content_hash(bytes: &[u8]) -> u64 {
    use std::hash::{Hash, Hasher};
    let mut hasher = std::collections::hash_map::DefaultHasher::new();
    bytes.len().hash(&mut hasher);
    bytes.hash(&mut hasher);
    hasher.finish()
}

#[derive(Default)]
pub struct MediaLibrary {
    lookup: HashMap<String, Result<usize, String>>,
    images: Vec<PreparedImage>,
    digests: HashMap<u64, Vec<usize>>,
    named_parts: usize,
}

impl MediaLibrary {
    pub fn new() -> Self {
        Self::default()
    }

    pub fn inspect(&mut self, workspace: &Path, src: &str) -> Result<(), String> {
        self.resolve(workspace, src).map(|_| ())
    }

    fn resolve(&mut self, workspace: &Path, src: &str) -> Result<usize, String> {
        if let Some(known) = self.lookup.get(src) {
            return known.clone();
        }
        let path = workspace.join(src.replace('/', std::path::MAIN_SEPARATOR_STR));
        let resolved = load_image(&path).map(|image| self.intern(image));
        self.lookup.insert(src.to_string(), resolved.clone());
        resolved
    }

    fn intern(&mut self, image: PreparedImage) -> usize {
        let digest = content_hash(&image.bytes);
        let duplicate = self.digests.get(&digest).and_then(|candidates| {
            candidates
                .iter()
                .copied()
                .find(|index| self.images[*index].bytes == image.bytes)
        });
        if let Some(index) = duplicate {
            return index;
        }
        let index = self.images.len();
        self.images.push(image);
        self.digests.entry(digest).or_default().push(index);
        index
    }

    fn dimensions(&self, index: usize) -> (u32, u32) {
        let image = &self.images[index];
        (image.width, image.height)
    }

    fn part_name(&mut self, index: usize) -> String {
        if let Some(name) = &self.images[index].part {
            return name.clone();
        }
        self.named_parts += 1;
        let name = format!("image{}.{}", self.named_parts, self.images[index].extension);
        self.images[index].part = Some(name.clone());
        name
    }

    fn reset_parts(&mut self) {
        self.named_parts = 0;
        for image in &mut self.images {
            image.part = None;
        }
    }

    fn parts(&self) -> Vec<(&str, &[u8])> {
        self.images
            .iter()
            .filter_map(|image| {
                image
                    .part
                    .as_deref()
                    .map(|name| (name, image.bytes.as_slice()))
            })
            .collect()
    }
}

fn content_types_xml(slide_count: usize, with_notes: bool, media: &MediaLibrary) -> String {
    let mut out = String::from(
        "<?xml version=\"1.0\" encoding=\"UTF-8\" standalone=\"yes\"?>\n\
         <Types xmlns=\"http://schemas.openxmlformats.org/package/2006/content-types\">\
         <Default Extension=\"rels\" ContentType=\"application/vnd.openxmlformats-package.relationships+xml\"/>\
         <Default Extension=\"xml\" ContentType=\"application/xml\"/>",
    );
    let parts = media.parts();
    if parts.iter().any(|(name, _)| name.ends_with(".png")) {
        out.push_str("<Default Extension=\"png\" ContentType=\"image/png\"/>");
    }
    if parts.iter().any(|(name, _)| name.ends_with(".jpeg")) {
        out.push_str("<Default Extension=\"jpeg\" ContentType=\"image/jpeg\"/>");
    }
    out.push_str(
        "<Override PartName=\"/ppt/presentation.xml\" ContentType=\"application/vnd.openxmlformats-officedocument.presentationml.presentation.main+xml\"/>\
         <Override PartName=\"/ppt/slideMasters/slideMaster1.xml\" ContentType=\"application/vnd.openxmlformats-officedocument.presentationml.slideMaster+xml\"/>\
         <Override PartName=\"/ppt/slideLayouts/slideLayout1.xml\" ContentType=\"application/vnd.openxmlformats-officedocument.presentationml.slideLayout+xml\"/>\
         <Override PartName=\"/ppt/theme/theme1.xml\" ContentType=\"application/vnd.openxmlformats-officedocument.theme+xml\"/>\
         <Override PartName=\"/ppt/presProps.xml\" ContentType=\"application/vnd.openxmlformats-officedocument.presentationml.presProps+xml\"/>\
         <Override PartName=\"/ppt/viewProps.xml\" ContentType=\"application/vnd.openxmlformats-officedocument.presentationml.viewProps+xml\"/>\
         <Override PartName=\"/ppt/tableStyles.xml\" ContentType=\"application/vnd.openxmlformats-officedocument.presentationml.tableStyles+xml\"/>\
         <Override PartName=\"/docProps/core.xml\" ContentType=\"application/vnd.openxmlformats-package.core-properties+xml\"/>\
         <Override PartName=\"/docProps/app.xml\" ContentType=\"application/vnd.openxmlformats-officedocument.extended-properties+xml\"/>",
    );
    if with_notes {
        out.push_str(
            "<Override PartName=\"/ppt/notesMasters/notesMaster1.xml\" ContentType=\"application/vnd.openxmlformats-officedocument.presentationml.notesMaster+xml\"/>\
             <Override PartName=\"/ppt/theme/theme2.xml\" ContentType=\"application/vnd.openxmlformats-officedocument.theme+xml\"/>",
        );
    }
    for i in 1..=slide_count {
        out.push_str(&format!(
            "<Override PartName=\"/ppt/slides/slide{i}.xml\" ContentType=\"application/vnd.openxmlformats-officedocument.presentationml.slide+xml\"/>"
        ));
        if with_notes {
            out.push_str(&format!(
                "<Override PartName=\"/ppt/notesSlides/notesSlide{i}.xml\" ContentType=\"application/vnd.openxmlformats-officedocument.presentationml.notesSlide+xml\"/>"
            ));
        }
    }
    out.push_str("</Types>");
    out
}

fn presentation_xml(slide_count: usize, with_notes: bool, cx: u64, cy: u64) -> String {
    let mut out = format!(
        "<?xml version=\"1.0\" encoding=\"UTF-8\" standalone=\"yes\"?>\n\
         <p:presentation xmlns:a=\"{NS_A}\" xmlns:r=\"{NS_R}\" xmlns:p=\"{NS_P}\">\
         <p:sldMasterIdLst><p:sldMasterId id=\"2147483648\" r:id=\"rId1\"/></p:sldMasterIdLst>"
    );
    if with_notes {
        let notes_rid = slide_count + 2;
        out.push_str(&format!(
            "<p:notesMasterIdLst><p:notesMasterId r:id=\"rId{notes_rid}\"/></p:notesMasterIdLst>"
        ));
    }
    out.push_str("<p:sldIdLst>");
    for i in 1..=slide_count {
        let sld_id = 255 + i;
        let rid = 1 + i;
        out.push_str(&format!("<p:sldId id=\"{sld_id}\" r:id=\"rId{rid}\"/>"));
    }
    out.push_str(&format!(
        "</p:sldIdLst><p:sldSz cx=\"{cx}\" cy=\"{cy}\"/><p:notesSz cx=\"{EMU_NOTES_CX}\" cy=\"{EMU_NOTES_CY}\"/></p:presentation>"
    ));
    out
}

fn presentation_rels(slide_count: usize, with_notes: bool) -> String {
    let mut entries: Vec<(String, &str, String)> = vec![(
        "rId1".to_string(),
        R_SLIDE_MASTER,
        "slideMasters/slideMaster1.xml".to_string(),
    )];
    for i in 1..=slide_count {
        entries.push((
            format!("rId{}", 1 + i),
            R_SLIDE,
            format!("slides/slide{i}.xml"),
        ));
    }
    let mut next = slide_count + 2;
    if with_notes {
        entries.push((
            format!("rId{next}"),
            R_NOTES_MASTER,
            "notesMasters/notesMaster1.xml".to_string(),
        ));
        next += 1;
    }
    entries.push((format!("rId{next}"), R_PRES_PROPS, "presProps.xml".to_string()));
    entries.push((
        format!("rId{}", next + 1),
        R_VIEW_PROPS,
        "viewProps.xml".to_string(),
    ));
    entries.push((
        format!("rId{}", next + 2),
        R_TABLE_STYLES,
        "tableStyles.xml".to_string(),
    ));
    rels_xml(&entries)
}

fn empty_sp_tree() -> &'static str {
    "<p:spTree><p:nvGrpSpPr><p:cNvPr id=\"1\" name=\"\"/><p:cNvGrpSpPr/><p:nvPr/></p:nvGrpSpPr>\
     <p:grpSpPr><a:xfrm><a:off x=\"0\" y=\"0\"/><a:ext cx=\"0\" cy=\"0\"/><a:chOff x=\"0\" y=\"0\"/><a:chExt cx=\"0\" cy=\"0\"/></a:xfrm></p:grpSpPr>"
}

fn clr_map() -> &'static str {
    "<p:clrMap bg1=\"lt1\" tx1=\"dk1\" bg2=\"lt2\" tx2=\"dk2\" accent1=\"accent1\" accent2=\"accent2\" accent3=\"accent3\" accent4=\"accent4\" accent5=\"accent5\" accent6=\"accent6\" hlink=\"hlink\" folHlink=\"folHlink\"/>"
}

fn slide_master_xml() -> String {
    format!(
        "<?xml version=\"1.0\" encoding=\"UTF-8\" standalone=\"yes\"?>\n\
         <p:sldMaster xmlns:a=\"{NS_A}\" xmlns:r=\"{NS_R}\" xmlns:p=\"{NS_P}\">\
         <p:cSld>{tree}</p:spTree></p:cSld>{map}\
         <p:sldLayoutIdLst><p:sldLayoutId id=\"2147483649\" r:id=\"rId1\"/></p:sldLayoutIdLst>\
         <p:txStyles><p:titleStyle/><p:bodyStyle/><p:otherStyle/></p:txStyles>\
         </p:sldMaster>",
        tree = empty_sp_tree(),
        map = clr_map(),
    )
}

fn slide_master_rels() -> String {
    rels_xml(&[
        (
            "rId1".to_string(),
            R_SLIDE_LAYOUT,
            "../slideLayouts/slideLayout1.xml".to_string(),
        ),
        ("rId2".to_string(), R_THEME, "../theme/theme1.xml".to_string()),
    ])
}

fn slide_layout_xml() -> String {
    format!(
        "<?xml version=\"1.0\" encoding=\"UTF-8\" standalone=\"yes\"?>\n\
         <p:sldLayout xmlns:a=\"{NS_A}\" xmlns:r=\"{NS_R}\" xmlns:p=\"{NS_P}\" type=\"blank\">\
         <p:cSld name=\"Blank\">{tree}</p:spTree></p:cSld>\
         <p:clrMapOvr><a:masterClrMapping/></p:clrMapOvr>\
         </p:sldLayout>",
        tree = empty_sp_tree(),
    )
}

fn slide_layout_rels() -> String {
    rels_xml(&[(
        "rId1".to_string(),
        R_SLIDE_MASTER,
        "../slideMasters/slideMaster1.xml".to_string(),
    )])
}

fn notes_master_xml() -> String {
    format!(
        "<?xml version=\"1.0\" encoding=\"UTF-8\" standalone=\"yes\"?>\n\
         <p:notesMaster xmlns:a=\"{NS_A}\" xmlns:r=\"{NS_R}\" xmlns:p=\"{NS_P}\">\
         <p:cSld>{tree}</p:spTree></p:cSld>{map}\
         </p:notesMaster>",
        tree = empty_sp_tree(),
        map = clr_map(),
    )
}

fn notes_master_rels() -> String {
    rels_xml(&[("rId1".to_string(), R_THEME, "../theme/theme2.xml".to_string())])
}

struct ThemePalette {
    text: String,
    background: String,
    muted: String,
    surface: String,
    accent: String,
    accent2: String,
    hairline: String,
}

struct ThemeFonts<'a> {
    major: &'a str,
    major_ea: &'a str,
    minor: &'a str,
    minor_ea: &'a str,
}

fn theme_xml(name: &str, palette: &ThemePalette, fonts: &ThemeFonts<'_>) -> String {
    format!(
        "<?xml version=\"1.0\" encoding=\"UTF-8\" standalone=\"yes\"?>\n\
         <a:theme xmlns:a=\"{NS_A}\" name=\"{name}\"><a:themeElements>\
         <a:clrScheme name=\"{name}\">\
         <a:dk1><a:srgbClr val=\"{text}\"/></a:dk1>\
         <a:lt1><a:srgbClr val=\"{background}\"/></a:lt1>\
         <a:dk2><a:srgbClr val=\"{muted}\"/></a:dk2>\
         <a:lt2><a:srgbClr val=\"{surface}\"/></a:lt2>\
         <a:accent1><a:srgbClr val=\"{accent}\"/></a:accent1>\
         <a:accent2><a:srgbClr val=\"{accent2}\"/></a:accent2>\
         <a:accent3><a:srgbClr val=\"{muted}\"/></a:accent3>\
         <a:accent4><a:srgbClr val=\"{hairline}\"/></a:accent4>\
         <a:accent5><a:srgbClr val=\"{accent}\"/></a:accent5>\
         <a:accent6><a:srgbClr val=\"{accent2}\"/></a:accent6>\
         <a:hlink><a:srgbClr val=\"{accent}\"/></a:hlink>\
         <a:folHlink><a:srgbClr val=\"{accent2}\"/></a:folHlink>\
         </a:clrScheme>\
         <a:fontScheme name=\"{name}\">\
         <a:majorFont><a:latin typeface=\"{major}\"/><a:ea typeface=\"{major_ea}\"/><a:cs typeface=\"\"/></a:majorFont>\
         <a:minorFont><a:latin typeface=\"{minor}\"/><a:ea typeface=\"{minor_ea}\"/><a:cs typeface=\"\"/></a:minorFont>\
         </a:fontScheme>\
         <a:fmtScheme name=\"{name}\">\
         <a:fillStyleLst>\
         <a:solidFill><a:schemeClr val=\"phClr\"/></a:solidFill>\
         <a:solidFill><a:schemeClr val=\"phClr\"/></a:solidFill>\
         <a:solidFill><a:schemeClr val=\"phClr\"/></a:solidFill>\
         </a:fillStyleLst>\
         <a:lnStyleLst>\
         <a:ln w=\"6350\"><a:solidFill><a:schemeClr val=\"phClr\"/></a:solidFill></a:ln>\
         <a:ln w=\"12700\"><a:solidFill><a:schemeClr val=\"phClr\"/></a:solidFill></a:ln>\
         <a:ln w=\"19050\"><a:solidFill><a:schemeClr val=\"phClr\"/></a:solidFill></a:ln>\
         </a:lnStyleLst>\
         <a:effectStyleLst>\
         <a:effectStyle><a:effectLst/></a:effectStyle>\
         <a:effectStyle><a:effectLst/></a:effectStyle>\
         <a:effectStyle><a:effectLst/></a:effectStyle>\
         </a:effectStyleLst>\
         <a:bgFillStyleLst>\
         <a:solidFill><a:schemeClr val=\"phClr\"/></a:solidFill>\
         <a:solidFill><a:schemeClr val=\"phClr\"/></a:solidFill>\
         <a:solidFill><a:schemeClr val=\"phClr\"/></a:solidFill>\
         </a:bgFillStyleLst>\
         </a:fmtScheme>\
         </a:themeElements></a:theme>",
        name = xml_escape(name),
        text = palette.text,
        background = palette.background,
        muted = palette.muted,
        surface = palette.surface,
        accent = palette.accent,
        accent2 = palette.accent2,
        hairline = palette.hairline,
        major = xml_escape(fonts.major),
        major_ea = xml_escape(fonts.major_ea),
        minor = xml_escape(fonts.minor),
        minor_ea = xml_escape(fonts.minor_ea),
    )
}

fn run_fonts<'a>(deck: &'a RenderDeck, font: &str) -> (&'a str, &'a str) {
    if font.eq_ignore_ascii_case("heading") {
        (&deck.fonts.heading_latin, &deck.fonts.heading_ea)
    } else {
        (&deck.fonts.body_latin, &deck.fonts.body_ea)
    }
}

fn bullet_indent(level: u8) -> (i64, i64) {
    match level {
        0 => (342_900, -342_900),
        1 => (742_950, -342_900),
        _ => (1_143_000, -342_900),
    }
}

struct RunStyle<'a> {
    size_attr: u64,
    bold: bool,
    italic: bool,
    color: &'a str,
    latin: &'a str,
    ea: &'a str,
}

fn run_properties_xml(style: &RunStyle<'_>) -> String {
    format!(
        "<a:rPr lang=\"en-US\" altLang=\"zh-CN\" sz=\"{}\"{}{} dirty=\"0\">\
         <a:solidFill><a:srgbClr val=\"{}\"/></a:solidFill>\
         <a:latin typeface=\"{}\"/><a:ea typeface=\"{}\"/></a:rPr>",
        style.size_attr,
        if style.bold { " b=\"1\"" } else { "" },
        if style.italic { " i=\"1\"" } else { "" },
        hex6(style.color),
        xml_escape(style.latin),
        xml_escape(style.ea),
    )
}

fn append_text_runs(out: &mut String, text: &str, properties: &str) {
    let normalized = text.replace("\r\n", "\n").replace('\r', "\n");
    for (index, segment) in normalized.split('\n').enumerate() {
        if index > 0 {
            out.push_str(&format!("<a:br>{properties}</a:br>"));
        }
        if !segment.is_empty() {
            out.push_str(&format!(
                "<a:r>{properties}<a:t>{}</a:t></a:r>",
                xml_escape(segment)
            ));
        }
    }
}

fn text_shape_xml(
    block: &RenderTextBlock,
    deck: &RenderDeck,
    shape_id: usize,
    mapper: &EmuMapper,
    accent_hex: &str,
) -> String {
    let (off_x, off_y, ext_x, ext_y) = mapper.rect(block.x, block.y, block.w, block.h);
    let anchor = anchor_code(&block.valign);
    let ln_spc_val = ((block.line_spacing.clamp(0.6, 3.0)) * 100_000.0).round() as u64;
    let algn = align_code(&block.align);

    let mut paragraphs_xml = String::new();
    for para in &block.paragraphs {
        let mut p_pr = format!("<a:pPr algn=\"{algn}\"");
        if para.bullet {
            let (mar_l, indent) = bullet_indent(para.level);
            p_pr.push_str(&format!(
                " lvl=\"{}\" marL=\"{mar_l}\" indent=\"{indent}\"",
                para.level.min(8)
            ));
        }
        p_pr.push('>');
        p_pr.push_str(&format!(
            "<a:lnSpc><a:spcPct val=\"{ln_spc_val}\"/></a:lnSpc>"
        ));
        if para.space_before > 0.1 {
            let pts = (para.space_before * 50.0).round() as u64;
            p_pr.push_str(&format!("<a:spcBef><a:spcPts val=\"{pts}\"/></a:spcBef>"));
        }
        if para.bullet {
            let marker: String = para
                .bullet_char
                .as_deref()
                .and_then(|m| m.trim().chars().next())
                .unwrap_or('•')
                .to_string();
            p_pr.push_str(&format!(
                "<a:buClr><a:srgbClr val=\"{accent_hex}\"/></a:buClr><a:buChar char=\"{}\"/>",
                xml_escape(&marker)
            ));
        } else {
            p_pr.push_str("<a:buNone/>");
        }
        p_pr.push_str("</a:pPr>");

        let mut runs_xml = String::new();
        for run in &para.runs {
            if run.text.is_empty() {
                continue;
            }
            let (latin, ea) = run_fonts(deck, &run.font);
            let properties = run_properties_xml(&RunStyle {
                size_attr: font_size_attr(run.size),
                bold: run.bold,
                italic: run.italic,
                color: &run.color,
                latin,
                ea,
            });
            append_text_runs(&mut runs_xml, &run.text, &properties);
        }
        if runs_xml.is_empty() {
            continue;
        }
        paragraphs_xml.push_str(&format!("<a:p>{p_pr}{runs_xml}</a:p>"));
    }
    if paragraphs_xml.is_empty() {
        return String::new();
    }

    format!(
        "<p:sp>\
         <p:nvSpPr><p:cNvPr id=\"{shape_id}\" name=\"{}\"/>\
         <p:cNvSpPr txBox=\"1\"/><p:nvPr/></p:nvSpPr>\
         <p:spPr><a:xfrm><a:off x=\"{off_x}\" y=\"{off_y}\"/><a:ext cx=\"{ext_x}\" cy=\"{ext_y}\"/></a:xfrm>\
         <a:prstGeom prst=\"rect\"><a:avLst/></a:prstGeom><a:noFill/></p:spPr>\
         <p:txBody>\
         <a:bodyPr wrap=\"square\" lIns=\"0\" tIns=\"0\" rIns=\"0\" bIns=\"0\" anchor=\"{anchor}\"><a:normAutofit/></a:bodyPr>\
         <a:lstStyle/>{paragraphs_xml}</p:txBody>\
         </p:sp>",
        xml_escape(&format!("Text {}", block.id)),
    )
}

fn color_xml(hex: &str, alpha: f64) -> String {
    let color = hex6(hex);
    let alpha = (alpha.clamp(0.0, 1.0) * 100_000.0).round() as u64;
    if alpha >= 100_000 {
        format!("<a:srgbClr val=\"{color}\"/>")
    } else {
        format!("<a:srgbClr val=\"{color}\"><a:alpha val=\"{alpha}\"/></a:srgbClr>")
    }
}

fn solid_fill_xml(hex: &str, alpha: f64) -> String {
    format!("<a:solidFill>{}</a:solidFill>", color_xml(hex, alpha))
}

fn rect_geometry_xml(radius: f64, w: f64, h: f64) -> String {
    if radius > 0.0 {
        let min_side = w.min(h).max(1.0);
        let adj = (((radius / min_side) * 100_000.0).round() as u64).min(50_000);
        format!(
            "<a:prstGeom prst=\"roundRect\"><a:avLst><a:gd name=\"adj\" fmla=\"val {adj}\"/></a:avLst></a:prstGeom>"
        )
    } else {
        "<a:prstGeom prst=\"rect\"><a:avLst/></a:prstGeom>".to_string()
    }
}

fn preset_dash(dash: &str) -> Option<&'static str> {
    match dash {
        "dash" => Some("dash"),
        "dot" => Some("sysDot"),
        "dashDot" => Some("dashDot"),
        "longDash" => Some("lgDash"),
        _ => None,
    }
}

fn line_end_xml(tag: &str, kind: &str) -> String {
    match kind {
        "triangle" | "stealth" | "diamond" | "oval" | "arrow" => {
            format!("<a:{tag} type=\"{kind}\" w=\"med\" len=\"med\"/>")
        }
        _ => String::new(),
    }
}

fn line_xml(block: &RenderShapeBlock, shape_id: usize, mapper: &EmuMapper) -> String {
    let Some(stroke) = block.stroke.as_ref() else {
        return String::new();
    };
    let derived;
    let line = match block.line.as_ref() {
        Some(line) => line,
        None => {
            derived = RenderLine::along_frame(block.x, block.y, block.w, block.h, stroke.width);
            &derived
        }
    };
    let (start_x, start_y) = (mapper.x(line.x1), mapper.y(line.y1));
    let (end_x, end_y) = (mapper.x(line.x2), mapper.y(line.y2));
    let mut flips = String::new();
    if end_x < start_x {
        flips.push_str(" flipH=\"1\"");
    }
    if end_y < start_y {
        flips.push_str(" flipV=\"1\"");
    }
    let dash = preset_dash(&line.dash)
        .map(|preset| format!("<a:prstDash val=\"{preset}\"/>"))
        .unwrap_or_default();
    format!(
        "<p:cxnSp>\
         <p:nvCxnSpPr><p:cNvPr id=\"{shape_id}\" name=\"{}\"/><p:cNvCxnSpPr/><p:nvPr/></p:nvCxnSpPr>\
         <p:spPr><a:xfrm{flips}><a:off x=\"{}\" y=\"{}\"/><a:ext cx=\"{}\" cy=\"{}\"/></a:xfrm>\
         <a:prstGeom prst=\"line\"><a:avLst/></a:prstGeom>\
         <a:ln w=\"{}\" cap=\"flat\">{}{dash}{}{}</a:ln></p:spPr>\
         </p:cxnSp>",
        xml_escape(&format!("Line {}", block.id)),
        start_x.min(end_x),
        start_y.min(end_y),
        (end_x - start_x).abs(),
        (end_y - start_y).abs(),
        mapper.stroke(stroke.width),
        solid_fill_xml(&stroke.color, stroke.alpha),
        line_end_xml("headEnd", &line.start_arrow),
        line_end_xml("tailEnd", &line.end_arrow),
    )
}

fn shape_xml(block: &RenderShapeBlock, shape_id: usize, mapper: &EmuMapper) -> String {
    if block.shape == "line" {
        return line_xml(block, shape_id, mapper);
    }
    let (off_x, off_y, ext_x, ext_y) = mapper.rect(block.x, block.y, block.w, block.h);
    let geometry = if block.shape == "ellipse" {
        "<a:prstGeom prst=\"ellipse\"><a:avLst/></a:prstGeom>".to_string()
    } else {
        rect_geometry_xml(block.radius, block.w, block.h)
    };
    let fill = match &block.fill {
        Some(paint) => solid_fill_xml(&paint.color, paint.alpha),
        None => "<a:noFill/>".to_string(),
    };
    let outline = match &block.stroke {
        Some(stroke) => format!(
            "<a:ln w=\"{}\">{}</a:ln>",
            mapper.stroke(stroke.width),
            solid_fill_xml(&stroke.color, stroke.alpha)
        ),
        None => "<a:ln><a:noFill/></a:ln>".to_string(),
    };
    format!(
        "<p:sp>\
         <p:nvSpPr><p:cNvPr id=\"{shape_id}\" name=\"{}\"/><p:cNvSpPr/><p:nvPr/></p:nvSpPr>\
         <p:spPr><a:xfrm><a:off x=\"{off_x}\" y=\"{off_y}\"/><a:ext cx=\"{ext_x}\" cy=\"{ext_y}\"/></a:xfrm>\
         {geometry}{fill}{outline}</p:spPr>\
         <p:txBody><a:bodyPr/><a:lstStyle/><a:p/></p:txBody>\
         </p:sp>",
        xml_escape(&format!("Shape {}", block.id)),
    )
}

struct PlacedImage {
    rel: usize,
    frame: Frame,
    radius: f64,
    crop: Option<(u64, u64, u64, u64)>,
}

fn place_image(block: &RenderImageBlock, width: u32, height: u32, rel: usize) -> PlacedImage {
    let mut frame = Frame {
        x: block.x,
        y: block.y,
        w: block.w.max(1.0),
        h: block.h.max(1.0),
    };
    let mut crop = None;
    if width > 0 && height > 0 {
        let img_aspect = f64::from(width) / f64::from(height);
        let frame_aspect = frame.w / frame.h;
        if block.fit == "contain" {
            if img_aspect > frame_aspect {
                let new_h = frame.w / img_aspect;
                frame.y += (frame.h - new_h) / 2.0;
                frame.h = new_h;
            } else {
                let new_w = frame.h * img_aspect;
                frame.x += (frame.w - new_w) / 2.0;
                frame.w = new_w;
            }
        } else if (img_aspect - frame_aspect).abs() > 0.005 {
            if img_aspect > frame_aspect {
                let keep = frame_aspect / img_aspect;
                let cut = (((1.0 - keep) / 2.0) * 100_000.0).round() as u64;
                crop = Some((cut, 0, cut, 0));
            } else {
                let keep = img_aspect / frame_aspect;
                let cut = (((1.0 - keep) / 2.0) * 100_000.0).round() as u64;
                crop = Some((0, cut, 0, cut));
            }
        }
    }
    PlacedImage {
        rel,
        frame,
        radius: block.radius,
        crop,
    }
}

fn pic_xml(placed: &PlacedImage, block: &RenderImageBlock, shape_id: usize, mapper: &EmuMapper) -> String {
    let frame = placed.frame;
    let (off_x, off_y, ext_x, ext_y) = mapper.rect(frame.x, frame.y, frame.w, frame.h);
    let src_rect = match placed.crop {
        Some((l, t, r, b)) => format!("<a:srcRect l=\"{l}\" t=\"{t}\" r=\"{r}\" b=\"{b}\"/>"),
        None => String::new(),
    };
    let geometry = rect_geometry_xml(placed.radius, frame.w, frame.h);
    format!(
        "<p:pic>\
         <p:nvPicPr><p:cNvPr id=\"{shape_id}\" name=\"{}\" descr=\"{}\"/><p:cNvPicPr><a:picLocks noChangeAspect=\"1\"/></p:cNvPicPr><p:nvPr/></p:nvPicPr>\
         <p:blipFill><a:blip r:embed=\"rId{}\"/>{src_rect}<a:stretch><a:fillRect/></a:stretch></p:blipFill>\
         <p:spPr><a:xfrm><a:off x=\"{off_x}\" y=\"{off_y}\"/><a:ext cx=\"{ext_x}\" cy=\"{ext_y}\"/></a:xfrm>\
         {geometry}</p:spPr>\
         </p:pic>",
        xml_escape(&format!("Image {}", block.id)),
        xml_escape(file_label(&block.src)),
        placed.rel,
    )
}

fn placeholder_xml(
    frame: Frame,
    block_id: &str,
    label: &str,
    shape_id: usize,
    mapper: &EmuMapper,
) -> String {
    let (off_x, off_y, ext_x, ext_y) = mapper.rect(frame.x, frame.y, frame.w, frame.h);
    let size_attr = font_size_attr((frame.h * 0.16).clamp(14.0, 28.0));
    let inset = mapper.stroke(12.0);
    let outline = mapper.stroke(2.0);
    let text = xml_escape(label);
    format!(
        "<p:sp>\
         <p:nvSpPr><p:cNvPr id=\"{shape_id}\" name=\"{}\" descr=\"{text}\"/><p:cNvSpPr/><p:nvPr/></p:nvSpPr>\
         <p:spPr><a:xfrm><a:off x=\"{off_x}\" y=\"{off_y}\"/><a:ext cx=\"{ext_x}\" cy=\"{ext_y}\"/></a:xfrm>\
         <a:prstGeom prst=\"rect\"><a:avLst/></a:prstGeom>\
         <a:solidFill><a:srgbClr val=\"{PLACEHOLDER_FILL}\"/></a:solidFill>\
         <a:ln w=\"{outline}\"><a:solidFill><a:srgbClr val=\"{PLACEHOLDER_OUTLINE}\"/></a:solidFill><a:prstDash val=\"dash\"/></a:ln></p:spPr>\
         <p:txBody>\
         <a:bodyPr wrap=\"square\" lIns=\"{inset}\" tIns=\"{inset}\" rIns=\"{inset}\" bIns=\"{inset}\" anchor=\"ctr\"><a:normAutofit/></a:bodyPr>\
         <a:lstStyle/>\
         <a:p><a:pPr algn=\"ctr\"><a:buNone/></a:pPr>\
         <a:r><a:rPr lang=\"en-US\" sz=\"{size_attr}\" dirty=\"0\"><a:solidFill><a:srgbClr val=\"{PLACEHOLDER_TEXT}\"/></a:solidFill></a:rPr>\
         <a:t>{text}</a:t></a:r></a:p>\
         </p:txBody>\
         </p:sp>",
        xml_escape(&format!("Image placeholder {block_id}")),
    )
}

fn table_xml(block: &RenderTableBlock, shape_id: usize, mapper: &EmuMapper) -> String {
    let (off_x, off_y, ext_x, ext_y) = mapper.rect(block.x, block.y, block.w, block.h);
    let row_count = block.rows.len().max(1);
    let row_h = (ext_y as f64 / row_count as f64).round() as i64;

    let mut grid = String::from("<a:tblGrid>");
    for frac in &block.col_fracs {
        let w = ((ext_x as f64) * frac).round() as i64;
        grid.push_str(&format!("<a:gridCol w=\"{}\"/>", w.max(6_350)));
    }
    grid.push_str("</a:tblGrid>");

    let header_fill = solid_fill_xml(&block.header_fill, 1.0);
    let row_fill = solid_fill_xml(&block.row_fill, TABLE_ROW_FILL_ALPHA);
    let border = format!(
        "<a:lnB w=\"{}\">{}</a:lnB>",
        mapper.stroke(1.0),
        solid_fill_xml(&block.hairline, TABLE_HAIRLINE_ALPHA)
    );
    let header_style = RunStyle {
        size_attr: font_size_attr(block.size * 0.95),
        bold: true,
        italic: false,
        color: &block.header_text,
        latin: &block.font_latin,
        ea: &block.font_ea,
    };
    let body_style = RunStyle {
        size_attr: font_size_attr(block.size),
        bold: false,
        italic: false,
        color: &block.text_color,
        latin: &block.font_latin,
        ea: &block.font_ea,
    };
    let header_properties = run_properties_xml(&header_style);
    let body_properties = run_properties_xml(&body_style);

    let mut rows_xml = String::new();
    for (ri, row) in block.rows.iter().enumerate() {
        let is_header = block.header_row && ri == 0;
        let (properties, style, fill) = if is_header {
            (&header_properties, &header_style, &header_fill)
        } else {
            (&body_properties, &body_style, &row_fill)
        };
        rows_xml.push_str(&format!("<a:tr h=\"{row_h}\">"));
        for cell in row {
            let mut content = String::new();
            append_text_runs(&mut content, cell, properties);
            if content.is_empty() {
                content = format!(
                    "<a:endParaRPr lang=\"en-US\" altLang=\"zh-CN\" sz=\"{}\" dirty=\"0\"/>",
                    style.size_attr
                );
            }
            rows_xml.push_str(&format!(
                "<a:tc><a:txBody><a:bodyPr/><a:lstStyle/><a:p><a:pPr algn=\"l\"><a:buNone/></a:pPr>\
                 {content}</a:p></a:txBody>\
                 <a:tcPr marL=\"91440\" marR=\"91440\" marT=\"45720\" marB=\"45720\" anchor=\"ctr\">{border}{fill}</a:tcPr></a:tc>"
            ));
        }
        rows_xml.push_str("</a:tr>");
    }

    format!(
        "<p:graphicFrame>\
         <p:nvGraphicFramePr><p:cNvPr id=\"{shape_id}\" name=\"{}\"/><p:cNvGraphicFramePr/><p:nvPr/></p:nvGraphicFramePr>\
         <p:xfrm><a:off x=\"{off_x}\" y=\"{off_y}\"/><a:ext cx=\"{ext_x}\" cy=\"{ext_y}\"/></p:xfrm>\
         <a:graphic><a:graphicData uri=\"http://schemas.openxmlformats.org/drawingml/2006/table\">\
         <a:tbl><a:tblPr firstRow=\"{}\" bandRow=\"0\"/>{grid}{rows_xml}</a:tbl>\
         </a:graphicData></a:graphic>\
         </p:graphicFrame>",
        xml_escape(&format!("Table {}", block.id)),
        u8::from(block.header_row),
    )
}

fn gradient_fill_xml(from: &str, to: &str, angle: f64) -> String {
    let ooxml_deg = ((angle - 90.0).rem_euclid(360.0) * 60_000.0).round() as u64;
    format!(
        "<a:gradFill><a:gsLst>\
         <a:gs pos=\"0\"><a:srgbClr val=\"{}\"/></a:gs>\
         <a:gs pos=\"100000\"><a:srgbClr val=\"{}\"/></a:gs>\
         </a:gsLst><a:lin ang=\"{ooxml_deg}\" scaled=\"1\"/></a:gradFill>",
        hex6(from),
        hex6(to),
    )
}

fn color_background_xml(color: &str) -> String {
    format!(
        "<p:bg><p:bgPr><a:solidFill><a:srgbClr val=\"{}\"/></a:solidFill><a:effectLst/></p:bgPr></p:bg>",
        hex6(color)
    )
}

fn gradient_background_xml(from: &str, to: &str, angle: f64) -> String {
    format!(
        "<p:bg><p:bgPr>{}<a:effectLst/></p:bgPr></p:bg>",
        gradient_fill_xml(from, to, angle)
    )
}

fn theme_background_xml(theme_id: &str) -> String {
    let theme = super::theme::theme_for(theme_id);
    match theme.background_gradient {
        Some((from, to, angle)) => gradient_background_xml(from, to, angle),
        None => color_background_xml(theme.colors.background),
    }
}

fn transition_xml(transition: &str) -> &'static str {
    match transition {
        "none" => "",
        "cinematic" => "<p:transition spd=\"slow\"><p:fade thruBlk=\"1\"/></p:transition>",
        _ => "<p:transition spd=\"med\"><p:fade/></p:transition>",
    }
}

fn file_label(src: &str) -> &str {
    src.rsplit(['/', '\\']).next().unwrap_or(src)
}

struct BuiltSlide {
    xml: String,
    rels: Vec<(String, &'static str, String)>,
}

struct SlideAssembly<'a> {
    mapper: EmuMapper,
    workspace: &'a Path,
    rels: Vec<(String, &'static str, String)>,
    media_rels: HashMap<String, usize>,
    next_rel: usize,
    next_shape: usize,
    body: String,
}

impl SlideAssembly<'_> {
    fn push(&mut self, xml: String) {
        if !xml.is_empty() {
            self.body.push_str(&xml);
            self.next_shape += 1;
        }
    }

    fn media_rel(&mut self, part: &str) -> usize {
        if let Some(existing) = self.media_rels.get(part) {
            return *existing;
        }
        let rel = self.next_rel;
        self.next_rel += 1;
        self.rels
            .push((format!("rId{rel}"), R_IMAGE, format!("../media/{part}")));
        self.media_rels.insert(part.to_string(), rel);
        rel
    }

    fn picture(&mut self, block: &RenderImageBlock, media: &mut MediaLibrary) -> Result<(), String> {
        let index = media.resolve(self.workspace, &block.src)?;
        let (width, height) = media.dimensions(index);
        let part = media.part_name(index);
        let rel = self.media_rel(&part);
        let placed = place_image(block, width, height, rel);
        let xml = pic_xml(&placed, block, self.next_shape, &self.mapper);
        self.push(xml);
        Ok(())
    }

    fn placeholder(&mut self, frame: Frame, block_id: &str, src: &str, problem: &str) {
        let label = single_line(&format!(
            "Image not embedded: {} {problem}",
            file_label(src)
        ));
        let xml = placeholder_xml(frame, block_id, &label, self.next_shape, &self.mapper);
        self.push(xml);
    }
}

struct DeckContext<'a> {
    deck: &'a RenderDeck,
    cx: u64,
    cy: u64,
    accent_hex: String,
    workspace: &'a Path,
    with_notes: bool,
}

fn build_slide(
    index: usize,
    slide: &RenderSlide,
    context: &DeckContext<'_>,
    media: &mut MediaLibrary,
) -> BuiltSlide {
    let deck = context.deck;
    let stage_w = f64::from(deck.stage_w);
    let stage_h = f64::from(deck.stage_h);
    let mut assembly = SlideAssembly {
        mapper: EmuMapper::new(context.cx, context.cy, deck.stage_w, deck.stage_h),
        workspace: context.workspace,
        rels: vec![(
            "rId1".to_string(),
            R_SLIDE_LAYOUT,
            "../slideLayouts/slideLayout1.xml".to_string(),
        )],
        media_rels: HashMap::new(),
        next_rel: 2,
        next_shape: 2,
        body: String::new(),
    };

    let background = match &slide.background {
        RenderBackground::Color { color } => color_background_xml(color),
        RenderBackground::Gradient { from, to, angle } => gradient_background_xml(from, to, *angle),
        RenderBackground::Image { src } => {
            let block = RenderImageBlock {
                id: "_bg".to_string(),
                x: 0.0,
                y: 0.0,
                w: stage_w,
                h: stage_h,
                src: src.clone(),
                fit: "cover".to_string(),
                radius: 0.0,
            };
            match assembly.picture(&block, media) {
                Ok(()) => String::new(),
                Err(problem) => {
                    let margin = stage_h / 45.0;
                    let badge = Frame {
                        x: margin,
                        y: margin,
                        w: (stage_w * 0.5).min(stage_w - 2.0 * margin),
                        h: stage_h / 12.0,
                    };
                    assembly.placeholder(badge, "_bg", src, &problem);
                    theme_background_xml(&deck.theme)
                }
            }
        }
    };

    for block in &slide.blocks {
        match block {
            RenderBlock::Text(text) => {
                let xml = text_shape_xml(
                    text,
                    deck,
                    assembly.next_shape,
                    &assembly.mapper,
                    &context.accent_hex,
                );
                assembly.push(xml);
            }
            RenderBlock::Shape(shape) => {
                let xml = shape_xml(shape, assembly.next_shape, &assembly.mapper);
                assembly.push(xml);
            }
            RenderBlock::Image(image) => {
                if let Err(problem) = assembly.picture(image, media) {
                    let frame = Frame {
                        x: image.x,
                        y: image.y,
                        w: image.w.max(1.0),
                        h: image.h.max(1.0),
                    };
                    assembly.placeholder(frame, &image.id, &image.src, &problem);
                }
            }
            RenderBlock::Table(table) => {
                let xml = table_xml(table, assembly.next_shape, &assembly.mapper);
                assembly.push(xml);
            }
        }
    }

    if context.with_notes {
        assembly.rels.push((
            format!("rId{}", assembly.next_rel),
            R_NOTES_SLIDE,
            format!("../notesSlides/notesSlide{}.xml", index + 1),
        ));
    }

    let xml = format!(
        "<?xml version=\"1.0\" encoding=\"UTF-8\" standalone=\"yes\"?>\n\
         <p:sld xmlns:a=\"{NS_A}\" xmlns:r=\"{NS_R}\" xmlns:p=\"{NS_P}\">\
         <p:cSld>{background}{tree}\
         {body}\
         </p:spTree></p:cSld>\
         <p:clrMapOvr><a:masterClrMapping/></p:clrMapOvr>\
         {transition}\
         </p:sld>",
        tree = empty_sp_tree(),
        body = assembly.body,
        transition = transition_xml(&deck.transition),
    );
    BuiltSlide {
        xml,
        rels: assembly.rels,
    }
}

fn notes_slide_xml(notes: &str) -> String {
    let mut paragraphs = String::new();
    let mut any = false;
    for line in notes.lines() {
        let trimmed = line.trim_end();
        if trimmed.is_empty() {
            paragraphs.push_str("<a:p/>");
        } else {
            paragraphs.push_str(&format!(
                "<a:p><a:r><a:t>{}</a:t></a:r></a:p>",
                xml_escape(trimmed)
            ));
            any = true;
        }
    }
    if !any {
        paragraphs = "<a:p/>".to_string();
    }
    format!(
        "<?xml version=\"1.0\" encoding=\"UTF-8\" standalone=\"yes\"?>\n\
         <p:notes xmlns:a=\"{NS_A}\" xmlns:r=\"{NS_R}\" xmlns:p=\"{NS_P}\">\
         <p:cSld>{tree}\
         <p:sp>\
         <p:nvSpPr><p:cNvPr id=\"2\" name=\"Notes Placeholder\"/><p:cNvSpPr><a:spLocks noGrp=\"1\"/></p:cNvSpPr>\
         <p:nvPr><p:ph type=\"body\" idx=\"1\"/></p:nvPr></p:nvSpPr>\
         <p:spPr/>\
         <p:txBody><a:bodyPr/><a:lstStyle/>{paragraphs}</p:txBody>\
         </p:sp>\
         </p:spTree></p:cSld>\
         <p:clrMapOvr><a:masterClrMapping/></p:clrMapOvr>\
         </p:notes>",
        tree = empty_sp_tree(),
    )
}

fn notes_slide_rels(index: usize) -> String {
    rels_xml(&[
        (
            "rId1".to_string(),
            R_NOTES_MASTER,
            "../notesMasters/notesMaster1.xml".to_string(),
        ),
        (
            "rId2".to_string(),
            R_SLIDE,
            format!("../slides/slide{index}.xml"),
        ),
    ])
}

fn core_props_xml(title: &str) -> String {
    format!(
        "<?xml version=\"1.0\" encoding=\"UTF-8\" standalone=\"yes\"?>\n\
         <cp:coreProperties xmlns:cp=\"http://schemas.openxmlformats.org/package/2006/metadata/core-properties\" \
         xmlns:dc=\"http://purl.org/dc/elements/1.1/\" xmlns:dcterms=\"http://purl.org/dc/terms/\" \
         xmlns:xsi=\"http://www.w3.org/2001/XMLSchema-instance\">\
         <dc:title>{}</dc:title><dc:creator>SenWork</dc:creator>\
         </cp:coreProperties>",
        xml_escape(&single_line(title))
    )
}

fn app_props_xml(slide_count: usize) -> String {
    format!(
        "<?xml version=\"1.0\" encoding=\"UTF-8\" standalone=\"yes\"?>\n\
         <Properties xmlns=\"http://schemas.openxmlformats.org/officeDocument/2006/extended-properties\" \
         xmlns:vt=\"http://schemas.openxmlformats.org/officeDocument/2006/docPropsVTypes\">\
         <Application>SenWork</Application><Slides>{slide_count}</Slides>\
         </Properties>"
    )
}

fn pres_props_xml() -> String {
    format!(
        "<?xml version=\"1.0\" encoding=\"UTF-8\" standalone=\"yes\"?>\n\
         <p:presentationPr xmlns:a=\"{NS_A}\" xmlns:r=\"{NS_R}\" xmlns:p=\"{NS_P}\"/>"
    )
}

fn view_props_xml() -> String {
    format!(
        "<?xml version=\"1.0\" encoding=\"UTF-8\" standalone=\"yes\"?>\n\
         <p:viewPr xmlns:a=\"{NS_A}\" xmlns:r=\"{NS_R}\" xmlns:p=\"{NS_P}\"/>"
    )
}

fn table_styles_xml() -> String {
    format!(
        "<?xml version=\"1.0\" encoding=\"UTF-8\" standalone=\"yes\"?>\n\
         <a:tblStyleLst xmlns:a=\"{NS_A}\" def=\"{{5C22544A-7EE6-4342-B048-85BDC9FD1C3A}}\"/>"
    )
}

fn deck_palette(deck: &RenderDeck) -> ThemePalette {
    let theme = super::theme::theme_for(&deck.theme);
    ThemePalette {
        text: hex6(theme.colors.text),
        background: hex6(theme.colors.background),
        muted: hex6(theme.colors.muted),
        surface: hex6(theme.colors.surface),
        accent: hex6(theme.colors.accent),
        accent2: hex6(theme.colors.accent2),
        hairline: hex6(theme.colors.hairline),
    }
}

type Archive = zip::ZipWriter<Cursor<Vec<u8>>>;

fn entry_options(method: zip::CompressionMethod) -> zip::write::SimpleFileOptions {
    zip::write::SimpleFileOptions::default()
        .compression_method(method)
        .last_modified_time(zip::DateTime::default())
}

fn put_text(archive: &mut Archive, name: &str, content: &str) -> std::io::Result<()> {
    archive
        .start_file(name, entry_options(zip::CompressionMethod::Deflated))
        .map_err(|error| std::io::Error::other(error.to_string()))?;
    archive.write_all(content.as_bytes())
}

fn put_binary(archive: &mut Archive, name: &str, bytes: &[u8]) -> std::io::Result<()> {
    archive
        .start_file(name, entry_options(zip::CompressionMethod::Stored))
        .map_err(|error| std::io::Error::other(error.to_string()))?;
    archive.write_all(bytes)
}

pub fn build_render_pptx(
    deck: &RenderDeck,
    workspace: &Path,
    media: &mut MediaLibrary,
) -> std::io::Result<Vec<u8>> {
    if deck.slides.is_empty() {
        return Err(std::io::Error::other("no slides to export"));
    }
    let with_notes = deck.slides.iter().any(|s| {
        s.notes
            .as_deref()
            .map(|n| !n.trim().is_empty())
            .unwrap_or(false)
    });
    let (cx, cy) = slide_emu(deck.stage_w, deck.stage_h);
    let count = deck.slides.len();
    let palette = deck_palette(deck);
    let fonts = ThemeFonts {
        major: &deck.fonts.heading_latin,
        major_ea: &deck.fonts.heading_ea,
        minor: &deck.fonts.body_latin,
        minor_ea: &deck.fonts.body_ea,
    };
    let context = DeckContext {
        deck,
        cx,
        cy,
        accent_hex: hex6(&deck.accent),
        workspace,
        with_notes,
    };

    media.reset_parts();
    let mut built: Vec<BuiltSlide> = Vec::with_capacity(count);
    for (index, slide) in deck.slides.iter().enumerate() {
        built.push(build_slide(index, slide, &context, media));
    }

    let mut archive: Archive = zip::ZipWriter::new(Cursor::new(Vec::new()));
    put_text(
        &mut archive,
        "[Content_Types].xml",
        &content_types_xml(count, with_notes, media),
    )?;
    put_text(
        &mut archive,
        "_rels/.rels",
        &rels_xml(&[
            (
                "rId1".to_string(),
                R_OFFICE_DOC,
                "ppt/presentation.xml".to_string(),
            ),
            (
                "rId2".to_string(),
                R_CORE_PROPS,
                "docProps/core.xml".to_string(),
            ),
            (
                "rId3".to_string(),
                R_EXT_PROPS,
                "docProps/app.xml".to_string(),
            ),
        ]),
    )?;
    put_text(&mut archive, "docProps/core.xml", &core_props_xml(&deck.title))?;
    put_text(&mut archive, "docProps/app.xml", &app_props_xml(count))?;
    put_text(
        &mut archive,
        "ppt/presentation.xml",
        &presentation_xml(count, with_notes, cx, cy),
    )?;
    put_text(
        &mut archive,
        "ppt/_rels/presentation.xml.rels",
        &presentation_rels(count, with_notes),
    )?;
    put_text(&mut archive, "ppt/presProps.xml", &pres_props_xml())?;
    put_text(&mut archive, "ppt/viewProps.xml", &view_props_xml())?;
    put_text(&mut archive, "ppt/tableStyles.xml", &table_styles_xml())?;
    put_text(
        &mut archive,
        "ppt/slideMasters/slideMaster1.xml",
        &slide_master_xml(),
    )?;
    put_text(
        &mut archive,
        "ppt/slideMasters/_rels/slideMaster1.xml.rels",
        &slide_master_rels(),
    )?;
    put_text(
        &mut archive,
        "ppt/slideLayouts/slideLayout1.xml",
        &slide_layout_xml(),
    )?;
    put_text(
        &mut archive,
        "ppt/slideLayouts/_rels/slideLayout1.xml.rels",
        &slide_layout_rels(),
    )?;
    put_text(
        &mut archive,
        "ppt/theme/theme1.xml",
        &theme_xml("SenDeck", &palette, &fonts),
    )?;
    if with_notes {
        put_text(
            &mut archive,
            "ppt/theme/theme2.xml",
            &theme_xml("SenDeckNotes", &palette, &fonts),
        )?;
        put_text(
            &mut archive,
            "ppt/notesMasters/notesMaster1.xml",
            &notes_master_xml(),
        )?;
        put_text(
            &mut archive,
            "ppt/notesMasters/_rels/notesMaster1.xml.rels",
            &notes_master_rels(),
        )?;
    }

    for (idx, slide) in built.iter().enumerate() {
        let i = idx + 1;
        put_text(&mut archive, &format!("ppt/slides/slide{i}.xml"), &slide.xml)?;
        put_text(
            &mut archive,
            &format!("ppt/slides/_rels/slide{i}.xml.rels"),
            &rels_xml(&slide.rels),
        )?;
        if with_notes {
            let notes = deck.slides[idx].notes.as_deref().unwrap_or("");
            put_text(
                &mut archive,
                &format!("ppt/notesSlides/notesSlide{i}.xml"),
                &notes_slide_xml(notes),
            )?;
            put_text(
                &mut archive,
                &format!("ppt/notesSlides/_rels/notesSlide{i}.xml.rels"),
                &notes_slide_rels(i),
            )?;
        }
    }

    for (name, bytes) in media.parts() {
        put_binary(&mut archive, &format!("ppt/media/{name}"), bytes)?;
    }

    let finished = archive
        .finish()
        .map_err(|error| std::io::Error::other(error.to_string()))?;
    Ok(finished.into_inner())
}

pub fn write_render_pptx(
    out_path: &Path,
    deck: &RenderDeck,
    workspace: &Path,
) -> std::io::Result<()> {
    let bytes = build_render_pptx(deck, workspace, &mut MediaLibrary::new())?;
    crate::util::atomic_write(out_path, &bytes)
}
