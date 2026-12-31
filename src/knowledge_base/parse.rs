// SPDX-License-Identifier: MIT
// Copyright (c) 2025-2026 SenWeaver
// Licensed under the MIT License.

use std::path::Path;

use crate::tools::file::office::{self, OfficeKind};

pub const MAX_SOURCE_BYTES: u64 = 200 * 1024 * 1024;

const TEXT_EXTENSIONS: &[&str] = &[
    "md", "markdown", "txt", "text", "log", "rst", "adoc", "org", "tex", "json", "jsonl", "yaml",
    "yml", "toml", "ini", "cfg", "conf", "xml", "rs", "py", "js", "jsx", "ts", "tsx", "go", "java",
    "kt", "c", "h", "cc", "cpp", "hpp", "cs", "rb", "php", "swift", "scala", "sh", "ps1", "bat",
    "sql", "css", "scss", "less", "vue", "svelte", "lua", "r", "dart", "proto", "graphql",
];

pub fn supported_extension(path: &Path) -> bool {
    let ext = extension_of(path);
    TEXT_EXTENSIONS.contains(&ext.as_str())
        || matches!(
            ext.as_str(),
            "html" | "htm" | "csv" | "tsv" | "pdf" | "docx" | "pptx" | "xlsx" | "ods"
        )
}

pub fn extension_of(path: &Path) -> String {
    path.extension()
        .and_then(|ext| ext.to_str())
        .map(str::to_ascii_lowercase)
        .unwrap_or_default()
}

pub fn extract_text(path: &Path) -> anyhow::Result<String> {
    let meta = std::fs::metadata(path)
        .map_err(|e| anyhow::anyhow!("cannot read `{}`: {e}", path.display()))?;
    if meta.len() > MAX_SOURCE_BYTES {
        anyhow::bail!(
            "`{}` is {} MiB, above the {} MiB extraction limit",
            path.display(),
            meta.len() / (1024 * 1024),
            MAX_SOURCE_BYTES / (1024 * 1024)
        );
    }
    let ext = extension_of(path);
    match ext.as_str() {
        "html" | "htm" => {
            let raw = read_lossy(path)?;
            Ok(html_to_text(&raw))
        }
        "csv" | "tsv" => {
            let raw = read_lossy(path)?;
            Ok(delimited_to_markdown(&raw, if ext == "tsv" { '\t' } else { ',' }))
        }
        "pdf" | "docx" | "pptx" | "xlsx" | "ods" => {
            let kind = match ext.as_str() {
                "pdf" => OfficeKind::Pdf,
                "docx" => OfficeKind::Docx,
                "pptx" => OfficeKind::Pptx,
                _ => OfficeKind::Xlsx,
            };
            let bytes = std::fs::read(path)
                .map_err(|e| anyhow::anyhow!("cannot read `{}`: {e}", path.display()))?;
            match office::extract_office_text(kind, &bytes)? {
                Some(text) => Ok(text),
                None => Err(anyhow::anyhow!(office::missing_support_message(kind))),
            }
        }
        _ if TEXT_EXTENSIONS.contains(&ext.as_str()) || ext.is_empty() => read_lossy(path),
        other => Err(anyhow::anyhow!("unsupported document type `.{other}`")),
    }
}

fn read_lossy(path: &Path) -> anyhow::Result<String> {
    let bytes = std::fs::read(path)
        .map_err(|e| anyhow::anyhow!("cannot read `{}`: {e}", path.display()))?;
    let text = match String::from_utf8(bytes) {
        Ok(text) => text,
        Err(err) => String::from_utf8_lossy(err.as_bytes()).into_owned(),
    };
    Ok(text.trim_start_matches('\u{feff}').to_string())
}

fn heading_tag(rest: &str) -> Option<(bool, usize)> {
    let (is_open, body) = if let Some(stripped) = rest.strip_prefix("</h") {
        (false, stripped)
    } else if let Some(stripped) = rest.strip_prefix("<h") {
        (true, stripped)
    } else {
        return None;
    };
    let digit = body.chars().next()?;
    let level = digit.to_digit(10)? as usize;
    if !(1..=6).contains(&level) {
        return None;
    }
    let after = &body[digit.len_utf8()..];
    let next = after.chars().next()?;
    if next == '>' || next.is_whitespace() {
        Some((is_open, level))
    } else {
        None
    }
}

pub fn html_to_text(html: &str) -> String {
    let mut out = String::with_capacity(html.len() / 2);
    let lower = html.to_ascii_lowercase();
    let bytes = html.as_bytes();
    let mut i = 0usize;
    while i < bytes.len() {
        if bytes[i] == b'<' {
            let rest = &lower[i..];
            if let Some((is_open, level)) = heading_tag(rest) {
                if let Some(gt) = rest.find('>') {
                    i += gt + 1;
                    if is_open {
                        if !out.is_empty() {
                            if !out.ends_with('\n') {
                                out.push('\n');
                            }
                            if !out.ends_with("\n\n") {
                                out.push('\n');
                            }
                        }
                        for _ in 0..level {
                            out.push('#');
                        }
                        out.push(' ');
                    } else if !out.ends_with('\n') {
                        out.push('\n');
                    }
                    continue;
                }
            }
            let skip_block = ["<script", "<style", "<noscript", "<template"]
                .iter()
                .find(|open| rest.starts_with(**open));
            if let Some(open) = skip_block {
                let close = format!("</{}", &open[1..]);
                match rest.find(&close) {
                    Some(end) => {
                        i += end;
                        match lower[i..].find('>') {
                            Some(gt) => i += gt + 1,
                            None => break,
                        }
                    }
                    None => break,
                }
                continue;
            }
            let block = ["<p", "<div", "<br", "<li", "<tr", "<h1", "<h2", "<h3", "<h4", "<h5", "<h6", "</p", "</div", "</li", "</tr", "</h", "<section", "<article", "<table", "</table"]
                .iter()
                .any(|tag| rest.starts_with(tag));
            match lower[i..].find('>') {
                Some(gt) => i += gt + 1,
                None => break,
            }
            if block && !out.ends_with('\n') {
                out.push('\n');
            } else if !block && !out.ends_with([' ', '\n']) {
                out.push(' ');
            }
            continue;
        }
        let next = lower[i..].find('<').map(|n| i + n).unwrap_or(bytes.len());
        out.push_str(&decode_entities(&html[i..next]));
        i = next;
    }
    collapse_blank_lines(&out)
}

pub fn decode_entities(text: &str) -> String {
    if !text.contains('&') {
        return text.to_string();
    }
    let mut out = String::with_capacity(text.len());
    let mut rest = text;
    while let Some(amp) = rest.find('&') {
        out.push_str(&rest[..amp]);
        let tail = &rest[amp..];
        let Some(semi) = tail[..tail.len().min(12)].find(';') else {
            out.push('&');
            rest = &tail[1..];
            continue;
        };
        let entity = &tail[1..semi];
        let decoded = match entity {
            "amp" => Some('&'),
            "lt" => Some('<'),
            "gt" => Some('>'),
            "quot" => Some('"'),
            "apos" | "#39" => Some('\''),
            "nbsp" => Some(' '),
            _ => entity
                .strip_prefix("#x")
                .or_else(|| entity.strip_prefix("#X"))
                .and_then(|hex| u32::from_str_radix(hex, 16).ok())
                .or_else(|| entity.strip_prefix('#').and_then(|dec| dec.parse::<u32>().ok()))
                .and_then(char::from_u32),
        };
        match decoded {
            Some(c) => {
                out.push(c);
                rest = &tail[semi + 1..];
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

fn collapse_blank_lines(text: &str) -> String {
    let mut out = String::with_capacity(text.len());
    let mut blank_run = 0usize;
    for line in text.lines() {
        let trimmed = line.split_whitespace().collect::<Vec<_>>().join(" ");
        if trimmed.is_empty() {
            blank_run += 1;
            if blank_run > 1 {
                continue;
            }
        } else {
            blank_run = 0;
        }
        out.push_str(&trimmed);
        out.push('\n');
    }
    out.trim().to_string()
}

pub fn split_delimited_line(line: &str, delimiter: char) -> Vec<String> {
    let mut cells = Vec::new();
    let mut current = String::new();
    let mut quoted = false;
    let mut chars = line.chars().peekable();
    while let Some(c) = chars.next() {
        match c {
            '"' if quoted && chars.peek() == Some(&'"') => {
                current.push('"');
                chars.next();
            }
            '"' => quoted = !quoted,
            c if c == delimiter && !quoted => cells.push(std::mem::take(&mut current)),
            c => current.push(c),
        }
    }
    cells.push(current);
    cells
}

pub fn delimited_rows(raw: &str, delimiter: char, max_rows: usize) -> (Vec<Vec<String>>, bool) {
    let mut rows = Vec::new();
    let mut truncated = false;
    let mut pending = String::new();
    for line in raw.trim_start_matches('\u{feff}').lines() {
        if !pending.is_empty() {
            pending.push('\n');
        }
        pending.push_str(line);
        if pending.matches('"').count() % 2 == 1 {
            continue;
        }
        if rows.len() >= max_rows {
            truncated = true;
            break;
        }
        rows.push(split_delimited_line(&pending, delimiter));
        pending.clear();
    }
    if !pending.is_empty() && rows.len() < max_rows {
        rows.push(split_delimited_line(&pending, delimiter));
    }
    (rows, truncated)
}

fn delimited_to_markdown(raw: &str, delimiter: char) -> String {
    let (rows, truncated) = delimited_rows(raw, delimiter, 5000);
    let width = rows.iter().map(Vec::len).max().unwrap_or(0);
    if width == 0 {
        return String::new();
    }
    let mut out = String::new();
    for (idx, row) in rows.iter().enumerate() {
        let cells: Vec<String> = (0..width)
            .map(|c| {
                row.get(c)
                    .map(|cell| cell.replace(['\r', '\n'], " ").replace('|', "\\|"))
                    .unwrap_or_default()
            })
            .collect();
        out.push_str("| ");
        out.push_str(&cells.join(" | "));
        out.push_str(" |\n");
        if idx == 0 {
            out.push_str("| ");
            out.push_str(&vec!["---"; width].join(" | "));
            out.push_str(" |\n");
        }
    }
    if truncated {
        out.push_str("\n... [more rows truncated]\n");
    }
    out
}
