// SPDX-License-Identifier: MIT
// Copyright (c) 2025-2026 SenWeaver
// Licensed under the MIT License.

use std::collections::BTreeMap;
use std::io::{Cursor, Read, Write};
use std::path::Path;

use anyhow::{bail, Context};

const MAX_PART_BYTES: u64 = 256 * 1024 * 1024;
const CONTENT_TYPES: &str = "[Content_Types].xml";

pub struct OoxmlPackage {
    parts: BTreeMap<String, Vec<u8>>,
}

impl OoxmlPackage {
    pub fn open(path: &Path) -> anyhow::Result<Self> {
        let bytes = std::fs::read(path).with_context(|| format!("cannot read {}", path.display()))?;
        Self::from_bytes(&bytes)
    }

    pub fn from_bytes(bytes: &[u8]) -> anyhow::Result<Self> {
        let mut archive = zip::ZipArchive::new(Cursor::new(bytes))
            .context("the file is not a valid Office Open XML package")?;
        let mut parts = BTreeMap::new();
        for index in 0..archive.len() {
            let mut entry = archive.by_index(index)?;
            if entry.is_dir() {
                continue;
            }
            let name = entry.name().replace('\\', "/");
            let mut data = Vec::new();
            (&mut entry).take(MAX_PART_BYTES + 1).read_to_end(&mut data)?;
            if data.len() as u64 > MAX_PART_BYTES {
                bail!("package part `{name}` is too large");
            }
            parts.insert(name, data);
        }
        if !parts.contains_key(CONTENT_TYPES) {
            bail!("the file has no [Content_Types].xml; it is not an Office document");
        }
        Ok(Self { parts })
    }

    pub fn has(&self, name: &str) -> bool {
        self.parts.contains_key(name)
    }

    pub fn names(&self) -> impl Iterator<Item = &String> {
        self.parts.keys()
    }

    pub fn text(&self, name: &str) -> anyhow::Result<String> {
        let bytes = self
            .parts
            .get(name)
            .ok_or_else(|| anyhow::anyhow!("the document has no `{name}` part"))?;
        Ok(String::from_utf8_lossy(bytes).into_owned())
    }

    pub fn bytes(&self, name: &str) -> Option<&[u8]> {
        self.parts.get(name).map(Vec::as_slice)
    }

    pub fn put(&mut self, name: &str, bytes: Vec<u8>) {
        self.parts.insert(name.to_string(), bytes);
    }

    pub fn put_text(&mut self, name: &str, text: String) {
        self.parts.insert(name.to_string(), text.into_bytes());
    }

    pub fn remove(&mut self, name: &str) {
        self.parts.remove(name);
    }

    pub fn to_bytes(&self) -> anyhow::Result<Vec<u8>> {
        let mut writer = zip::ZipWriter::new(Cursor::new(Vec::new()));
        let options = zip::write::SimpleFileOptions::default()
            .compression_method(zip::CompressionMethod::Deflated);
        let mut ordered: Vec<(&String, &Vec<u8>)> = Vec::with_capacity(self.parts.len());
        if let Some(types) = self.parts.get_key_value(CONTENT_TYPES) {
            ordered.push(types);
        }
        ordered.extend(self.parts.iter().filter(|(name, _)| name.as_str() != CONTENT_TYPES));
        for (name, data) in ordered {
            writer
                .start_file(name.as_str(), options)
                .with_context(|| format!("cannot write `{name}`"))?;
            writer.write_all(data)?;
        }
        Ok(writer.finish()?.into_inner())
    }

    pub fn save(&self, path: &Path) -> anyhow::Result<()> {
        let bytes = self.to_bytes()?;
        crate::util::atomic_write(path, &bytes)
            .with_context(|| format!("cannot write {}", path.display()))
    }

    pub fn add_override(&mut self, part: &str, content_type: &str) -> anyhow::Result<()> {
        let mut types = self.text(CONTENT_TYPES)?;
        let part_name = format!("/{}", part.trim_start_matches('/'));
        if types.contains(&format!("PartName=\"{part_name}\"")) {
            return Ok(());
        }
        let entry = format!("<Override PartName=\"{part_name}\" ContentType=\"{content_type}\"/>");
        let Some(close) = types.rfind("</Types>") else {
            bail!("[Content_Types].xml is malformed");
        };
        types.insert_str(close, &entry);
        self.put_text(CONTENT_TYPES, types);
        Ok(())
    }

    pub fn remove_override(&mut self, part: &str) -> anyhow::Result<()> {
        let types = self.text(CONTENT_TYPES)?;
        let part_name = format!("/{}", part.trim_start_matches('/'));
        let marker = format!("PartName=\"{part_name}\"");
        let Some(at) = types.find(&marker) else {
            return Ok(());
        };
        let start = types[..at].rfind("<Override").unwrap_or(at);
        let end = types[at..].find("/>").map(|offset| at + offset + 2).unwrap_or(at);
        let mut updated = types.clone();
        updated.replace_range(start..end, "");
        self.put_text(CONTENT_TYPES, updated);
        Ok(())
    }
}

pub fn escape(text: &str) -> String {
    let mut out = String::with_capacity(text.len());
    for c in text.chars() {
        match c {
            '&' => out.push_str("&amp;"),
            '<' => out.push_str("&lt;"),
            '>' => out.push_str("&gt;"),
            '"' => out.push_str("&quot;"),
            c if (c as u32) < 0x20 && !matches!(c, '\t' | '\n' | '\r') => {}
            c => out.push(c),
        }
    }
    out
}

pub fn unescape(text: &str) -> String {
    if !text.contains('&') {
        return text.to_string();
    }
    let mut out = String::with_capacity(text.len());
    let mut rest = text;
    while let Some(at) = rest.find('&') {
        out.push_str(&rest[..at]);
        let tail = &rest[at..];
        let Some(end) = tail.find(';').filter(|end| *end <= 10) else {
            out.push('&');
            rest = &tail[1..];
            continue;
        };
        let entity = &tail[1..end];
        let decoded = match entity {
            "amp" => Some('&'),
            "lt" => Some('<'),
            "gt" => Some('>'),
            "quot" => Some('"'),
            "apos" => Some('\''),
            _ => entity
                .strip_prefix("#x")
                .and_then(|hex| u32::from_str_radix(hex, 16).ok())
                .or_else(|| entity.strip_prefix('#').and_then(|dec| dec.parse::<u32>().ok()))
                .and_then(char::from_u32),
        };
        match decoded {
            Some(c) => {
                out.push(c);
                rest = &tail[end + 1..];
            }
            None => {
                out.push('&');
                rest = &tail[1..];
            }
        }
    }
    out.push_str(rest);
    out
}

fn tag_boundary(xml: &str, after_name: usize) -> bool {
    matches!(
        xml.as_bytes().get(after_name),
        Some(b' ' | b'>' | b'/' | b'\t' | b'\r' | b'\n')
    )
}

fn open_tag_end(xml: &str, start: usize) -> Option<usize> {
    let mut quote: Option<u8> = None;
    for (offset, byte) in xml.as_bytes()[start..].iter().enumerate() {
        match quote {
            Some(open) if *byte == open => quote = None,
            Some(_) => {}
            None => match byte {
                b'"' | b'\'' => quote = Some(*byte),
                b'>' => return Some(start + offset + 1),
                _ => {}
            },
        }
    }
    None
}

pub fn elements(xml: &str, tag: &str, from: usize, to: usize) -> Vec<(usize, usize)> {
    let open = format!("<{tag}");
    let close = format!("</{tag}>");
    let mut out = Vec::new();
    let mut cursor = from;
    while cursor < to {
        let Some(found) = xml[cursor..to].find(&open) else {
            break;
        };
        let start = cursor + found;
        if !tag_boundary(xml, start + open.len()) {
            cursor = start + open.len();
            continue;
        }
        let Some(head_end) = open_tag_end(xml, start) else {
            break;
        };
        if xml[..head_end].ends_with("/>") {
            out.push((start, head_end));
            cursor = head_end;
            continue;
        }
        let mut depth = 1usize;
        let mut scan = head_end;
        let mut end = None;
        while scan < to {
            let next_open = xml[scan..to].find(&open).map(|i| scan + i);
            let next_close = xml[scan..to].find(&close).map(|i| scan + i);
            match (next_open, next_close) {
                (Some(o), Some(c)) if o < c => {
                    if tag_boundary(xml, o + open.len()) {
                        let inner_end = open_tag_end(xml, o).unwrap_or(o + open.len());
                        if !xml[..inner_end].ends_with("/>") {
                            depth += 1;
                        }
                        scan = inner_end;
                    } else {
                        scan = o + open.len();
                    }
                }
                (_, Some(c)) => {
                    depth -= 1;
                    scan = c + close.len();
                    if depth == 0 {
                        end = Some(scan);
                        break;
                    }
                }
                _ => break,
            }
        }
        let Some(end) = end else {
            break;
        };
        out.push((start, end));
        cursor = end;
    }
    out
}

pub fn inner_range(xml: &str, element: (usize, usize)) -> Option<(usize, usize)> {
    let head_end = open_tag_end(xml, element.0)?;
    if xml[..head_end].ends_with("/>") {
        return None;
    }
    let close_start = xml[..element.1].rfind("</")?;
    Some((head_end, close_start))
}

pub fn attribute(element_head: &str, name: &str) -> Option<String> {
    let pattern = format!(" {name}=\"");
    let start = element_head.find(&pattern)? + pattern.len();
    let end = element_head[start..].find('"')? + start;
    Some(unescape(&element_head[start..end]))
}

pub fn head(xml: &str, element: (usize, usize)) -> &str {
    let end = open_tag_end(xml, element.0).unwrap_or(element.1);
    &xml[element.0..end]
}

pub struct TextRun {
    pub text_range: (usize, usize),
    pub text: String,
}

pub fn text_runs(xml: &str, paragraph: (usize, usize), text_tag: &str) -> Vec<TextRun> {
    elements(xml, text_tag, paragraph.0, paragraph.1)
        .into_iter()
        .map(|element| match inner_range(xml, element) {
            Some(range) => TextRun {
                text_range: range,
                text: unescape(&xml[range.0..range.1]),
            },
            None => TextRun {
                text_range: (element.1, element.1),
                text: String::new(),
            },
        })
        .collect()
}

pub fn paragraph_text(xml: &str, paragraph: (usize, usize), text_tag: &str) -> String {
    text_runs(xml, paragraph, text_tag)
        .into_iter()
        .map(|run| run.text)
        .collect()
}

pub struct Replacement {
    pub range: (usize, usize),
    pub with: String,
}

pub fn apply_replacements(xml: &str, mut replacements: Vec<Replacement>) -> String {
    replacements.sort_by(|a, b| b.range.0.cmp(&a.range.0));
    let mut out = xml.to_string();
    for replacement in replacements {
        out.replace_range(replacement.range.0..replacement.range.1, &replacement.with);
    }
    out
}

pub fn replace_in_paragraph(
    xml: &str,
    paragraph: (usize, usize),
    text_tag: &str,
    find: &str,
    replace: &str,
    all: bool,
    preserve_space_attr: Option<&str>,
) -> (Vec<Replacement>, usize) {
    let runs: Vec<TextRun> = text_runs(xml, paragraph, text_tag)
        .into_iter()
        .filter(|run| run.text_range.0 < run.text_range.1)
        .collect();
    if runs.is_empty() || find.is_empty() {
        return (Vec::new(), 0);
    }
    let joined: String = runs.iter().map(|run| run.text.as_str()).collect();
    let mut matches: Vec<usize> = Vec::new();
    let mut search_from = 0;
    while let Some(found) = joined[search_from..].find(find) {
        matches.push(search_from + found);
        search_from += found + find.len();
        if !all {
            break;
        }
    }
    if matches.is_empty() {
        return (Vec::new(), 0);
    }
    let mut starts: Vec<usize> = Vec::with_capacity(runs.len());
    let mut offset = 0;
    for run in &runs {
        starts.push(offset);
        offset += run.text.len();
    }
    let mut new_texts: Vec<String> = runs.iter().map(|run| run.text.clone()).collect();
    for &match_start in matches.iter().rev() {
        let match_end = match_start + find.len();
        let mut inserted = false;
        for (index, run) in runs.iter().enumerate() {
            let run_start = starts[index];
            let run_end = run_start + run.text.len();
            if run_end <= match_start || run_start >= match_end {
                continue;
            }
            let local_start = match_start.saturating_sub(run_start);
            let local_end = (match_end - run_start).min(run.text.len());
            let current = &mut new_texts[index];
            let replacement = if inserted { "" } else { replace };
            if local_start <= current.len()
                && local_end <= current.len()
                && current.is_char_boundary(local_start)
                && current.is_char_boundary(local_end)
            {
                current.replace_range(local_start..local_end, replacement);
            }
            inserted = true;
        }
    }
    let count = matches.len();
    let mut replacements = Vec::new();
    for (index, run) in runs.iter().enumerate() {
        if new_texts[index] == run.text {
            continue;
        }
        replacements.push(Replacement {
            range: run.text_range,
            with: escape(&new_texts[index]),
        });
        if let Some(attr) = preserve_space_attr {
            let head_start = xml[..run.text_range.0].rfind('<').unwrap_or(run.text_range.0);
            let head_text = &xml[head_start..run.text_range.0];
            if !head_text.contains(attr) {
                let insert_at = run.text_range.0 - 1;
                replacements.push(Replacement {
                    range: (insert_at, insert_at),
                    with: format!(" {attr}"),
                });
            }
        }
    }
    (replacements, count)
}

pub fn next_relationship_id(rels: &str) -> String {
    let mut max = 0u32;
    let mut rest = rels;
    while let Some(at) = rest.find("Id=\"rId") {
        let tail = &rest[at + 7..];
        let digits: String = tail.chars().take_while(char::is_ascii_digit).collect();
        if let Ok(value) = digits.parse::<u32>() {
            max = max.max(value);
        }
        rest = &tail[digits.len()..];
    }
    format!("rId{}", max + 1)
}

pub fn relationships(rels: &str) -> Vec<(String, String, String)> {
    elements(rels, "Relationship", 0, rels.len())
        .into_iter()
        .filter_map(|element| {
            let head = head(rels, element);
            Some((
                attribute(head, "Id")?,
                attribute(head, "Type").unwrap_or_default(),
                attribute(head, "Target")?,
            ))
        })
        .collect()
}

pub fn add_relationship(rels: &str, id: &str, kind: &str, target: &str) -> anyhow::Result<String> {
    let Some(close) = rels.rfind("</Relationships>") else {
        bail!("relationship part is malformed");
    };
    let mut out = rels.to_string();
    out.insert_str(
        close,
        &format!("<Relationship Id=\"{id}\" Type=\"{kind}\" Target=\"{}\"/>", escape(target)),
    );
    Ok(out)
}

pub fn remove_relationship(rels: &str, id: &str) -> String {
    let mut out = rels.to_string();
    for element in elements(rels, "Relationship", 0, rels.len()).into_iter().rev() {
        if attribute(head(rels, element), "Id").as_deref() == Some(id) {
            out.replace_range(element.0..element.1, "");
        }
    }
    out
}

pub fn rels_path(part: &str) -> String {
    match part.rsplit_once('/') {
        Some((dir, file)) => format!("{dir}/_rels/{file}.rels"),
        None => format!("_rels/{part}.rels"),
    }
}

pub fn resolve_target(base_part: &str, target: &str) -> String {
    if let Some(absolute) = target.strip_prefix('/') {
        return absolute.to_string();
    }
    let mut segments: Vec<&str> = base_part.split('/').collect();
    segments.pop();
    for segment in target.split('/') {
        match segment {
            ".." => {
                segments.pop();
            }
            "." | "" => {}
            other => segments.push(other),
        }
    }
    segments.join("/")
}
