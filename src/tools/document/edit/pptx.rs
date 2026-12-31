// SPDX-License-Identifier: MIT
// Copyright (c) 2025-2026 SenWeaver
// Licensed under the MIT License.

use anyhow::{bail, Context};
use serde::Deserialize;

use super::package::{
    add_relationship, apply_replacements, attribute, elements, escape, head, next_relationship_id,
    paragraph_text, relationships, rels_path, remove_relationship, replace_in_paragraph,
    resolve_target, OoxmlPackage, Replacement,
};

const PRESENTATION_PART: &str = "ppt/presentation.xml";
const PRESENTATION_RELS: &str = "ppt/_rels/presentation.xml.rels";
const SLIDE_REL: &str = "http://schemas.openxmlformats.org/officeDocument/2006/relationships/slide";
const LAYOUT_REL: &str =
    "http://schemas.openxmlformats.org/officeDocument/2006/relationships/slideLayout";
const SLIDE_TYPE: &str = "application/vnd.openxmlformats-officedocument.presentationml.slide+xml";
const DEFAULT_WIDTH: i64 = 12_192_000;
const DEFAULT_HEIGHT: i64 = 6_858_000;

#[derive(Debug, Deserialize)]
#[serde(tag = "op", rename_all = "snake_case")]
pub enum PptxOperation {
    Inspect,
    ReplaceText {
        find: String,
        replace: String,
        #[serde(default = "default_true")]
        all: bool,
        #[serde(default)]
        slide: Option<usize>,
    },
    AddSlide {
        title: String,
        #[serde(default)]
        bullets: Vec<BulletSpec>,
        #[serde(default)]
        position: Option<usize>,
    },
    DuplicateSlide {
        slide: usize,
        #[serde(default)]
        position: Option<usize>,
    },
    MoveSlide {
        slide: usize,
        to: usize,
    },
    DeleteSlide {
        slide: usize,
    },
}

#[derive(Debug, Deserialize)]
#[serde(untagged)]
pub enum BulletSpec {
    Text(String),
    Item {
        text: String,
        #[serde(default)]
        level: u32,
    },
}

fn default_true() -> bool {
    true
}

struct SlideRef {
    element: (usize, usize),
    rel_id: String,
    part: String,
}

fn slide_refs(package: &OoxmlPackage) -> anyhow::Result<(String, Vec<SlideRef>)> {
    let presentation = package.text(PRESENTATION_PART)?;
    let rels = package.text(PRESENTATION_RELS)?;
    let targets = relationships(&rels);
    let mut out = Vec::new();
    for slide in elements(&presentation, "p:sldId", 0, presentation.len()) {
        let Some(rel_id) = attribute(head(&presentation, slide), "r:id") else {
            continue;
        };
        let Some((_, _, target)) = targets.iter().find(|(id, _, _)| *id == rel_id) else {
            continue;
        };
        out.push(SlideRef {
            element: slide,
            rel_id,
            part: resolve_target(PRESENTATION_PART, target),
        });
    }
    Ok((presentation, out))
}

fn slide_number_check(count: usize, slide: usize, label: &str) -> anyhow::Result<()> {
    if slide == 0 || slide > count {
        bail!("{label} {slide} does not exist (the presentation has {count} slides)");
    }
    Ok(())
}

fn reorder(package: &mut OoxmlPackage, order: Vec<String>) -> anyhow::Result<()> {
    let (presentation, refs) = slide_refs(package)?;
    let Some(list) = elements(&presentation, "p:sldIdLst", 0, presentation.len()).into_iter().next() else {
        bail!("presentation.xml has no slide list");
    };
    let mut body = String::from("<p:sldIdLst>");
    for rel_id in order {
        if let Some(found) = refs.iter().find(|slide| slide.rel_id == rel_id) {
            body.push_str(&presentation[found.element.0..found.element.1]);
        }
    }
    body.push_str("</p:sldIdLst>");
    let updated = apply_replacements(
        &presentation,
        vec![Replacement {
            range: list,
            with: body,
        }],
    );
    package.put_text(PRESENTATION_PART, updated);
    Ok(())
}

fn next_slide_part(package: &OoxmlPackage) -> (usize, String) {
    let mut index = 1;
    while package.has(&format!("ppt/slides/slide{index}.xml")) {
        index += 1;
    }
    (index, format!("ppt/slides/slide{index}.xml"))
}

fn register_slide(
    package: &mut OoxmlPackage,
    index: usize,
    part: &str,
    position: Option<usize>,
) -> anyhow::Result<()> {
    package.add_override(part, SLIDE_TYPE)?;
    let rels = package.text(PRESENTATION_RELS)?;
    let rel_id = next_relationship_id(&rels);
    package.put_text(
        PRESENTATION_RELS,
        add_relationship(&rels, &rel_id, SLIDE_REL, &format!("slides/slide{index}.xml"))?,
    );
    let mut presentation = package.text(PRESENTATION_PART)?;
    let mut max_id = 255u32;
    for slide in elements(&presentation, "p:sldId", 0, presentation.len()) {
        if let Some(id) = attribute(head(&presentation, slide), "id").and_then(|v| v.parse::<u32>().ok()) {
            max_id = max_id.max(id);
        }
    }
    let entry = format!("<p:sldId id=\"{}\" r:id=\"{rel_id}\"/>", max_id + 1);
    if let Some(close) = presentation.find("</p:sldIdLst>") {
        presentation.insert_str(close, &entry);
    } else if let Some(at) = presentation.find("<p:sldIdLst/>") {
        presentation.replace_range(at..at + "<p:sldIdLst/>".len(), &format!("<p:sldIdLst>{entry}</p:sldIdLst>"));
    } else {
        let anchor = presentation
            .find("</p:sldMasterIdLst>")
            .map(|at| at + "</p:sldMasterIdLst>".len())
            .ok_or_else(|| anyhow::anyhow!("presentation.xml has no slide master list"))?;
        presentation.insert_str(anchor, &format!("<p:sldIdLst>{entry}</p:sldIdLst>"));
    }
    package.put_text(PRESENTATION_PART, presentation);
    if let Some(position) = position {
        let (_, refs) = slide_refs(package)?;
        let mut order: Vec<String> = refs.iter().map(|slide| slide.rel_id.clone()).collect();
        if let Some(last) = order.pop() {
            let at = position.saturating_sub(1).min(order.len());
            order.insert(at, last);
            reorder(package, order)?;
        }
    }
    Ok(())
}

fn slide_size(package: &OoxmlPackage) -> (i64, i64) {
    let Ok(presentation) = package.text(PRESENTATION_PART) else {
        return (DEFAULT_WIDTH, DEFAULT_HEIGHT);
    };
    elements(&presentation, "p:sldSz", 0, presentation.len())
        .into_iter()
        .next()
        .map(|size| {
            let size_head = head(&presentation, size);
            (
                attribute(size_head, "cx").and_then(|v| v.parse().ok()).unwrap_or(DEFAULT_WIDTH),
                attribute(size_head, "cy").and_then(|v| v.parse().ok()).unwrap_or(DEFAULT_HEIGHT),
            )
        })
        .unwrap_or((DEFAULT_WIDTH, DEFAULT_HEIGHT))
}

struct LayoutChoice {
    part: String,
    has_title: bool,
    body_idx: Option<String>,
}

fn choose_layout(package: &OoxmlPackage) -> anyhow::Result<LayoutChoice> {
    let mut layouts: Vec<String> = package
        .names()
        .filter(|name| name.starts_with("ppt/slideLayouts/slideLayout") && name.ends_with(".xml"))
        .cloned()
        .collect();
    layouts.sort_by_key(|name| {
        name.trim_start_matches("ppt/slideLayouts/slideLayout")
            .trim_end_matches(".xml")
            .parse::<u32>()
            .unwrap_or(u32::MAX)
    });
    if layouts.is_empty() {
        bail!("the presentation has no slide layouts");
    }
    let mut fallback: Option<LayoutChoice> = None;
    for part in layouts {
        let xml = package.text(&part)?;
        let root_head = elements(&xml, "p:sldLayout", 0, xml.len())
            .into_iter()
            .next()
            .map(|root| head(&xml, root).to_string())
            .unwrap_or_default();
        let layout_type = attribute(&root_head, "type").unwrap_or_default();
        let placeholders: Vec<(Option<String>, Option<String>)> = elements(&xml, "p:ph", 0, xml.len())
            .into_iter()
            .map(|ph| {
                let ph_head = head(&xml, ph);
                (attribute(ph_head, "type"), attribute(ph_head, "idx"))
            })
            .collect();
        let has_title = placeholders
            .iter()
            .any(|(kind, _)| matches!(kind.as_deref(), Some("title") | Some("ctrTitle")));
        let body_idx = placeholders
            .iter()
            .find(|(kind, idx)| {
                idx.is_some() && matches!(kind.as_deref(), None | Some("body") | Some("obj"))
            })
            .and_then(|(_, idx)| idx.clone());
        let choice = LayoutChoice {
            part,
            has_title,
            body_idx,
        };
        if layout_type == "obj" && choice.has_title && choice.body_idx.is_some() {
            return Ok(choice);
        }
        let better = fallback.as_ref().map_or(true, |current| {
            (choice.has_title, choice.body_idx.is_some()) > (current.has_title, current.body_idx.is_some())
        });
        if better {
            fallback = Some(choice);
        }
    }
    fallback.ok_or_else(|| anyhow::anyhow!("no usable slide layout"))
}

fn text_paragraph(text: &str, level: u32) -> String {
    let ppr = if level > 0 {
        format!("<a:pPr lvl=\"{}\"/>", level.min(8))
    } else {
        String::new()
    };
    format!(
        "<a:p>{ppr}<a:r><a:rPr lang=\"zh-CN\" altLang=\"en-US\" dirty=\"0\"/><a:t>{}</a:t></a:r></a:p>",
        escape(text)
    )
}

fn new_slide_xml(
    title: &str,
    bullets: &[BulletSpec],
    layout: &LayoutChoice,
    size: (i64, i64),
) -> String {
    let (width, height) = size;
    let margin_x = width / 14;
    let title_geometry = if layout.has_title {
        "<p:spPr/>".to_string()
    } else {
        format!(
            "<p:spPr><a:xfrm><a:off x=\"{margin_x}\" y=\"{}\"/><a:ext cx=\"{}\" cy=\"{}\"/></a:xfrm><a:prstGeom prst=\"rect\"><a:avLst/></a:prstGeom></p:spPr>",
            height / 18,
            width - 2 * margin_x,
            height / 6
        )
    };
    let body_geometry = if layout.body_idx.is_some() {
        "<p:spPr/>".to_string()
    } else {
        format!(
            "<p:spPr><a:xfrm><a:off x=\"{margin_x}\" y=\"{}\"/><a:ext cx=\"{}\" cy=\"{}\"/></a:xfrm><a:prstGeom prst=\"rect\"><a:avLst/></a:prstGeom></p:spPr>",
            height * 4 / 15,
            width - 2 * margin_x,
            height * 3 / 5
        )
    };
    let body_ph = layout
        .body_idx
        .as_deref()
        .map(|idx| format!("<p:ph idx=\"{}\"/>", escape(idx)))
        .unwrap_or_else(|| "<p:ph type=\"body\" idx=\"1\"/>".to_string());
    let mut body_paragraphs: String = bullets
        .iter()
        .map(|bullet| match bullet {
            BulletSpec::Text(text) => text_paragraph(text, 0),
            BulletSpec::Item { text, level } => text_paragraph(text, *level),
        })
        .collect();
    if body_paragraphs.is_empty() {
        body_paragraphs = "<a:p><a:endParaRPr lang=\"zh-CN\" altLang=\"en-US\" dirty=\"0\"/></a:p>".to_string();
    }
    let body_shape = if bullets.is_empty() {
        String::new()
    } else {
        format!(
            "<p:sp><p:nvSpPr><p:cNvPr id=\"3\" name=\"Content Placeholder 2\"/><p:cNvSpPr><a:spLocks noGrp=\"1\"/></p:cNvSpPr><p:nvPr>{body_ph}</p:nvPr></p:nvSpPr>{body_geometry}<p:txBody><a:bodyPr/><a:lstStyle/>{body_paragraphs}</p:txBody></p:sp>"
        )
    };
    format!(
        "<?xml version=\"1.0\" encoding=\"UTF-8\" standalone=\"yes\"?>\n<p:sld xmlns:a=\"http://schemas.openxmlformats.org/drawingml/2006/main\" xmlns:r=\"http://schemas.openxmlformats.org/officeDocument/2006/relationships\" xmlns:p=\"http://schemas.openxmlformats.org/presentationml/2006/main\"><p:cSld><p:spTree><p:nvGrpSpPr><p:cNvPr id=\"1\" name=\"\"/><p:cNvGrpSpPr/><p:nvPr/></p:nvGrpSpPr><p:grpSpPr><a:xfrm><a:off x=\"0\" y=\"0\"/><a:ext cx=\"0\" cy=\"0\"/><a:chOff x=\"0\" y=\"0\"/><a:chExt cx=\"0\" cy=\"0\"/></a:xfrm></p:grpSpPr><p:sp><p:nvSpPr><p:cNvPr id=\"2\" name=\"Title 1\"/><p:cNvSpPr><a:spLocks noGrp=\"1\"/></p:cNvSpPr><p:nvPr><p:ph type=\"title\"/></p:nvPr></p:nvSpPr>{title_geometry}<p:txBody><a:bodyPr/><a:lstStyle/>{}</p:txBody></p:sp>{body_shape}</p:spTree></p:cSld><p:clrMapOvr><a:masterClrMapping/></p:clrMapOvr></p:sld>",
        text_paragraph(title, 0)
    )
}

fn slide_summary(xml: &str) -> (String, String) {
    let mut title = String::new();
    let mut texts: Vec<String> = Vec::new();
    for shape in elements(xml, "p:sp", 0, xml.len()) {
        let is_title = elements(xml, "p:ph", shape.0, shape.1).into_iter().any(|ph| {
            matches!(
                attribute(head(xml, ph), "type").as_deref(),
                Some("title") | Some("ctrTitle")
            )
        });
        let shape_text: Vec<String> = elements(xml, "a:p", shape.0, shape.1)
            .into_iter()
            .map(|paragraph| paragraph_text(xml, paragraph, "a:t"))
            .filter(|text| !text.trim().is_empty())
            .collect();
        if is_title && title.is_empty() {
            title = shape_text.join(" ");
        } else {
            texts.extend(shape_text);
        }
    }
    (title, texts.join(" / "))
}

pub fn apply(package: &mut OoxmlPackage, operations: Vec<PptxOperation>) -> anyhow::Result<(Vec<String>, bool)> {
    if !package.has(PRESENTATION_PART) {
        bail!("this is not a PowerPoint presentation (ppt/presentation.xml is missing)");
    }
    let mut report = Vec::new();
    let mut changed = false;
    for (index, operation) in operations.into_iter().enumerate() {
        let step = index + 1;
        match operation {
            PptxOperation::Inspect => {
                let (_, refs) = slide_refs(package)?;
                let mut lines = vec![format!("{step}. {} slide(s):", refs.len())];
                for (number, slide) in refs.iter().enumerate() {
                    let xml = package.text(&slide.part)?;
                    let (title, body) = slide_summary(&xml);
                    let excerpt: String = body.chars().take(240).collect();
                    lines.push(format!("  Slide {}: {} — {}", number + 1, if title.is_empty() { "(no title)" } else { title.as_str() }, excerpt));
                }
                report.push(lines.join("\n"));
            }
            PptxOperation::ReplaceText {
                find,
                replace,
                all,
                slide,
            } => {
                if find.is_empty() {
                    bail!("step {step}: replace_text needs a non-empty `find`");
                }
                let (_, refs) = slide_refs(package)?;
                if let Some(number) = slide {
                    slide_number_check(refs.len(), number, "slide").with_context(|| format!("step {step}"))?;
                }
                let mut total = 0usize;
                for (number, slide_ref) in refs.iter().enumerate() {
                    if slide.is_some_and(|wanted| wanted != number + 1) {
                        continue;
                    }
                    if !all && total > 0 {
                        break;
                    }
                    let xml = package.text(&slide_ref.part)?;
                    let mut replacements = Vec::new();
                    for paragraph in elements(&xml, "a:p", 0, xml.len()) {
                        if !all && total > 0 {
                            break;
                        }
                        let (found, count) =
                            replace_in_paragraph(&xml, paragraph, "a:t", &find, &replace, all, None);
                        total += count;
                        replacements.extend(found);
                    }
                    if !replacements.is_empty() {
                        package.put_text(&slide_ref.part, apply_replacements(&xml, replacements));
                    }
                }
                if total > 0 {
                    changed = true;
                    report.push(format!("{step}. replace_text: {total} replacement(s)"));
                } else {
                    report.push(format!("{step}. replace_text: `{find}` was not found"));
                }
            }
            PptxOperation::AddSlide {
                title,
                bullets,
                position,
            } => {
                let layout = choose_layout(package).with_context(|| format!("step {step}"))?;
                let (index, part) = next_slide_part(package);
                let xml = new_slide_xml(&title, &bullets, &layout, slide_size(package));
                package.put_text(&part, xml);
                let rels_part = rels_path(&part);
                let layout_target = format!(
                    "../slideLayouts/{}",
                    layout.part.rsplit('/').next().unwrap_or_default()
                );
                package.put_text(
                    &rels_part,
                    add_relationship(
                        "<?xml version=\"1.0\" encoding=\"UTF-8\" standalone=\"yes\"?>\n<Relationships xmlns=\"http://schemas.openxmlformats.org/package/2006/relationships\"></Relationships>",
                        "rId1",
                        LAYOUT_REL,
                        &layout_target,
                    )?,
                );
                register_slide(package, index, &part, position).with_context(|| format!("step {step}"))?;
                changed = true;
                report.push(format!("{step}. add_slide: `{title}` added"));
            }
            PptxOperation::DuplicateSlide { slide, position } => {
                let (_, refs) = slide_refs(package)?;
                slide_number_check(refs.len(), slide, "slide").with_context(|| format!("step {step}"))?;
                let source = &refs[slide - 1];
                let xml = package.text(&source.part)?;
                let (index, part) = next_slide_part(package);
                package.put_text(&part, xml);
                let source_rels = rels_path(&source.part);
                if package.has(&source_rels) {
                    let mut rels = package.text(&source_rels)?;
                    for (id, kind, _) in relationships(&rels) {
                        if kind.ends_with("/notesSlide") {
                            rels = remove_relationship(&rels, &id);
                        }
                    }
                    package.put_text(&rels_path(&part), rels);
                }
                register_slide(package, index, &part, Some(position.unwrap_or(slide + 1)))
                    .with_context(|| format!("step {step}"))?;
                changed = true;
                report.push(format!("{step}. duplicate_slide: slide {slide} copied"));
            }
            PptxOperation::MoveSlide { slide, to } => {
                let (_, refs) = slide_refs(package)?;
                slide_number_check(refs.len(), slide, "slide").with_context(|| format!("step {step}"))?;
                slide_number_check(refs.len(), to, "position").with_context(|| format!("step {step}"))?;
                let mut order: Vec<String> = refs.iter().map(|s| s.rel_id.clone()).collect();
                let moved = order.remove(slide - 1);
                order.insert(to - 1, moved);
                reorder(package, order)?;
                changed = true;
                report.push(format!("{step}. move_slide: slide {slide} → position {to}"));
            }
            PptxOperation::DeleteSlide { slide } => {
                let (presentation, refs) = slide_refs(package)?;
                slide_number_check(refs.len(), slide, "slide").with_context(|| format!("step {step}"))?;
                if refs.len() == 1 {
                    bail!("step {step}: a presentation must keep at least one slide");
                }
                let target = &refs[slide - 1];
                let updated = apply_replacements(
                    &presentation,
                    vec![Replacement {
                        range: target.element,
                        with: String::new(),
                    }],
                );
                package.put_text(PRESENTATION_PART, updated);
                let rels = package.text(PRESENTATION_RELS)?;
                package.put_text(PRESENTATION_RELS, remove_relationship(&rels, &target.rel_id));
                let part = target.part.clone();
                let rels_part = rels_path(&part);
                if package.has(&rels_part) {
                    let slide_rels = package.text(&rels_part)?;
                    for (_, kind, notes_target) in relationships(&slide_rels) {
                        if kind.ends_with("/notesSlide") {
                            let notes = resolve_target(&part, &notes_target);
                            package.remove(&rels_path(&notes));
                            package.remove(&notes);
                            package.remove_override(&notes)?;
                        }
                    }
                }
                package.remove(&rels_part);
                package.remove(&part);
                package.remove_override(&part)?;
                changed = true;
                report.push(format!("{step}. delete_slide: slide {slide} removed"));
            }
        }
    }
    Ok((report, changed))
}
