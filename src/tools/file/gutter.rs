// SPDX-License-Identifier: MIT
// Copyright (c) 2025-2026 SenWeaver
// Licensed under the MIT License.

pub struct Stripped {
    pub text: String,
    pub first_line: usize,
}

pub enum Gutters {
    Absent,
    Stripped(String),
    Mixed(usize),
}

fn split_line(raw: &str) -> (&str, &str) {
    let content = raw.trim_end_matches(['\n', '\r']);
    (content, &raw[content.len()..])
}

fn parse_prefix(content: &str) -> Option<(usize, usize)> {
    let bytes = content.as_bytes();
    let mut pos = 0usize;
    while pos < bytes.len() && pos < 12 && bytes[pos] == b' ' {
        pos += 1;
    }
    let digits_start = pos;
    while pos < bytes.len() && bytes[pos].is_ascii_digit() {
        pos += 1;
    }
    let digits = pos - digits_start;
    if digits == 0 || digits > 9 {
        return None;
    }
    let number: usize = content[digits_start..pos].parse().ok()?;
    if number == 0 {
        return None;
    }
    let rest = &content[pos..];
    let separator = if rest.starts_with(": ") {
        2
    } else if rest == ":" {
        1
    } else if rest.starts_with('\t') || rest.starts_with('|') {
        1
    } else if rest.starts_with('\u{2192}') || rest.starts_with('\u{2502}') {
        '\u{2192}'.len_utf8()
    } else {
        return None;
    };
    Some((number, pos + separator))
}

pub fn strip_line_numbers(text: &str) -> Option<Stripped> {
    let mut base: Option<usize> = None;
    let mut out = String::with_capacity(text.len());
    let mut numbered = 0usize;
    for (idx, raw) in text.split_inclusive('\n').enumerate() {
        let (content, eol) = split_line(raw);
        if content.trim().is_empty() {
            out.push_str(raw);
            continue;
        }
        let (number, prefix_len) = parse_prefix(content)?;
        let line_base = number.checked_sub(idx).filter(|b| *b >= 1)?;
        match base {
            None => base = Some(line_base),
            Some(existing) if existing == line_base => {}
            Some(_) => return None,
        }
        out.push_str(&content[prefix_len..]);
        out.push_str(eol);
        numbered += 1;
    }
    if numbered == 0 {
        return None;
    }
    Some(Stripped {
        text: out,
        first_line: base?,
    })
}

pub fn strip_replacement_numbers(text: &str) -> Gutters {
    let mut non_blank = 0usize;
    let mut numbered = 0usize;
    let mut first_plain: Option<usize> = None;
    for (idx, raw) in text.split_inclusive('\n').enumerate() {
        let (content, _) = split_line(raw);
        if content.trim().is_empty() {
            continue;
        }
        non_blank += 1;
        if parse_prefix(content).is_some() {
            numbered += 1;
        } else if first_plain.is_none() {
            first_plain = Some(idx + 1);
        }
    }
    if numbered == 0 || non_blank == 0 {
        return Gutters::Absent;
    }
    if numbered == non_blank {
        let mut out = String::with_capacity(text.len());
        for raw in text.split_inclusive('\n') {
            let (content, eol) = split_line(raw);
            match parse_prefix(content) {
                Some((_, prefix_len)) => {
                    out.push_str(&content[prefix_len..]);
                    out.push_str(eol);
                }
                None => out.push_str(raw),
            }
        }
        return Gutters::Stripped(out);
    }
    if numbered * 2 >= non_blank {
        return Gutters::Mixed(first_plain.unwrap_or(1));
    }
    Gutters::Absent
}

pub fn looks_numbered(text: &str) -> bool {
    let mut non_blank = 0usize;
    let mut numbered = 0usize;
    for raw in text.split_inclusive('\n') {
        let (content, _) = split_line(raw);
        if content.trim().is_empty() {
            continue;
        }
        non_blank += 1;
        if parse_prefix(content).is_some() {
            numbered += 1;
        }
    }
    non_blank > 0 && numbered * 2 >= non_blank
}
