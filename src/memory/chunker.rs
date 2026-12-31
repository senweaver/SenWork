// SPDX-License-Identifier: MIT
// Copyright (c) 2025-2026 SenWeaver
// Licensed under the MIT License.

use std::rc::Rc;

#[derive(Debug, Clone)]
pub struct Chunk {
    pub index: usize,
    pub content: String,
    pub heading: Option<Rc<str>>,
}

fn char_weight(c: char) -> f32 {
    if c.is_ascii() {
        0.25
    } else {
        1.0
    }
}

fn text_weight(text: &str) -> f32 {
    text.chars().map(char_weight).sum()
}

pub fn chunk_markdown(text: &str, max_tokens: usize) -> Vec<Chunk> {
    if text.trim().is_empty() {
        return Vec::new();
    }

    let max_weight = (max_tokens.max(32)) as f32;
    let overlap_budget = (max_weight * 0.12).max(12.0);
    let sections = split_sections(text);
    let mut chunks: Vec<Chunk> = Vec::new();

    for (heading, body) in sections {
        let body = body.trim();
        if body.is_empty() {
            continue;
        }
        let heading_ref: Option<Rc<str>> = heading.as_deref().map(Rc::from);
        if text_weight(body) <= max_weight {
            chunks.push(Chunk {
                index: chunks.len(),
                content: body.to_string(),
                heading: heading_ref,
            });
            continue;
        }
        for piece in split_long_body(body, max_weight, overlap_budget) {
            let trimmed = piece.trim();
            if trimmed.is_empty() {
                continue;
            }
            chunks.push(Chunk {
                index: chunks.len(),
                content: trimmed.to_string(),
                heading: heading_ref.clone(),
            });
        }
    }

    for (i, chunk) in chunks.iter_mut().enumerate() {
        chunk.index = i;
    }
    chunks
}

fn parse_heading(line: &str) -> Option<(usize, String)> {
    let trimmed = line.trim_start();
    let hashes = trimmed.chars().take_while(|c| *c == '#').count();
    if hashes == 0 || hashes > 6 {
        return None;
    }
    let rest = &trimmed[hashes..];
    if !rest.starts_with(' ') && !rest.starts_with('\t') {
        return None;
    }
    let title = rest.trim().trim_end_matches('#').trim();
    if title.is_empty() {
        return None;
    }
    Some((hashes, title.to_string()))
}

fn split_sections(text: &str) -> Vec<(Option<String>, String)> {
    let mut sections: Vec<(Option<String>, String)> = Vec::new();
    let mut stack: Vec<(usize, String)> = Vec::new();
    let mut current_heading: Option<String> = None;
    let mut current_body = String::new();
    let mut has_body = false;

    for line in text.lines() {
        if let Some((level, title)) = parse_heading(line) {
            if has_body || !current_body.trim().is_empty() {
                sections.push((current_heading.take(), std::mem::take(&mut current_body)));
            } else {
                current_body.clear();
            }
            has_body = false;
            while stack.last().is_some_and(|(existing, _)| *existing >= level) {
                stack.pop();
            }
            stack.push((level, title));
            current_heading = Some(
                stack
                    .iter()
                    .map(|(_, text)| text.as_str())
                    .collect::<Vec<_>>()
                    .join(" > "),
            );
        } else {
            current_body.push_str(line);
            current_body.push('\n');
            if !line.trim().is_empty() {
                has_body = true;
            }
        }
    }

    if has_body || !current_body.trim().is_empty() {
        sections.push((current_heading, current_body));
    }
    sections
}

fn split_blocks(text: &str) -> Vec<String> {
    let mut blocks: Vec<String> = Vec::new();
    let mut current = String::new();
    for line in text.lines() {
        if line.trim().is_empty() {
            if !current.trim().is_empty() {
                blocks.push(std::mem::take(&mut current));
            }
        } else {
            if !current.is_empty() {
                current.push('\n');
            }
            current.push_str(line);
        }
    }
    if !current.trim().is_empty() {
        blocks.push(current);
    }
    blocks
}

fn split_sentences(text: &str) -> Vec<String> {
    let mut out: Vec<String> = Vec::new();
    let mut current = String::new();
    let mut chars = text.chars().peekable();
    while let Some(c) = chars.next() {
        current.push(c);
        let boundary = matches!(c, '。' | '！' | '？' | '!' | '?' | '\n');
        let dot_boundary = c == '.' && chars.peek().is_none_or(|next| next.is_whitespace());
        if boundary || dot_boundary {
            if !current.trim().is_empty() {
                out.push(std::mem::take(&mut current));
            } else {
                current.clear();
            }
        }
    }
    if !current.trim().is_empty() {
        out.push(current);
    }
    out
}

fn split_oversized(text: &str, max_weight: f32) -> Vec<String> {
    let mut pieces: Vec<String> = Vec::new();
    let mut current = String::new();
    let mut current_weight = 0.0f32;
    for sentence in split_sentences(text) {
        let weight = text_weight(&sentence);
        if weight > max_weight {
            if !current.trim().is_empty() {
                pieces.push(std::mem::take(&mut current));
                current_weight = 0.0;
            }
            let mut buffer = String::new();
            let mut buffer_weight = 0.0f32;
            for ch in sentence.chars() {
                let char_cost = char_weight(ch);
                if buffer_weight + char_cost > max_weight && !buffer.is_empty() {
                    pieces.push(std::mem::take(&mut buffer));
                    buffer_weight = 0.0;
                }
                buffer.push(ch);
                buffer_weight += char_cost;
            }
            if !buffer.trim().is_empty() {
                pieces.push(buffer);
            }
            continue;
        }
        if current_weight > 0.0 && current_weight + weight > max_weight {
            pieces.push(std::mem::take(&mut current));
            current_weight = 0.0;
        }
        current.push_str(&sentence);
        current_weight += weight;
    }
    if !current.trim().is_empty() {
        pieces.push(current);
    }
    pieces
}

fn overlap_tail(text: &str, budget: f32) -> String {
    if budget <= 0.0 {
        return String::new();
    }
    let mut parts: Vec<&str> = Vec::new();
    let mut weight = 0.0f32;
    for line in text.lines().rev() {
        let line_weight = text_weight(line);
        if line_weight > budget && parts.is_empty() {
            let mut picked: Vec<char> = Vec::new();
            let mut accumulated = 0.0f32;
            for ch in line.chars().rev() {
                let char_cost = char_weight(ch);
                if accumulated + char_cost > budget {
                    break;
                }
                picked.push(ch);
                accumulated += char_cost;
            }
            picked.reverse();
            let tail: String = picked.into_iter().collect();
            return if tail.trim().is_empty() {
                String::new()
            } else {
                tail
            };
        }
        if weight + line_weight > budget {
            break;
        }
        parts.push(line);
        weight += line_weight;
    }
    parts.reverse();
    parts.join("\n")
}

fn split_long_body(body: &str, max_weight: f32, overlap_budget: f32) -> Vec<String> {
    let mut units: Vec<String> = Vec::new();
    for block in split_blocks(body) {
        if text_weight(&block) <= max_weight {
            units.push(block);
        } else {
            units.extend(split_oversized(&block, max_weight));
        }
    }
    let mut out: Vec<String> = Vec::new();
    let mut current = String::new();
    let mut current_weight = 0.0f32;
    for unit in units {
        let unit_weight = text_weight(&unit);
        if current_weight > 0.0 && current_weight + unit_weight > max_weight {
            out.push(current.trim().to_string());
            let tail = overlap_tail(&current, overlap_budget);
            current_weight = text_weight(&tail);
            current = tail;
            if !current.is_empty() {
                current.push('\n');
                current_weight += 0.25;
            }
        }
        if !current.is_empty() && !current.ends_with('\n') {
            current.push('\n');
            current_weight += 0.25;
        }
        current.push_str(&unit);
        current.push('\n');
        current_weight += unit_weight + 0.25;
    }
    if !current.trim().is_empty() {
        out.push(current.trim().to_string());
    }
    out
}
