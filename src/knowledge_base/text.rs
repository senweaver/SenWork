// SPDX-License-Identifier: MIT
// Copyright (c) 2025-2026 SenWeaver
// Licensed under the MIT License.

use std::collections::HashSet;

pub fn is_cjk(c: char) -> bool {
    matches!(
        c as u32,
        0x3040..=0x30FF
            | 0x3400..=0x4DBF
            | 0x4E00..=0x9FFF
            | 0xAC00..=0xD7AF
            | 0xF900..=0xFAFF
            | 0x20000..=0x2A6DF
    )
}

fn flush_word(word: &mut String, out: &mut Vec<String>) {
    if !word.is_empty() {
        out.push(word.to_lowercase());
        word.clear();
    }
}

fn flush_cjk(run: &mut Vec<char>, out: &mut Vec<String>, unigrams: bool) {
    match run.len() {
        0 => {}
        1 => out.push(run[0].to_string()),
        _ => {
            if unigrams {
                out.extend(run.iter().map(char::to_string));
            }
            out.extend(run.windows(2).map(|pair| pair.iter().collect::<String>()));
        }
    }
    run.clear();
}

fn tokenize(text: &str, unigrams: bool) -> Vec<String> {
    let mut out = Vec::new();
    let mut word = String::new();
    let mut run: Vec<char> = Vec::new();
    for c in text.chars() {
        if is_cjk(c) {
            flush_word(&mut word, &mut out);
            run.push(c);
        } else if c.is_alphanumeric() || c == '_' {
            flush_cjk(&mut run, &mut out, unigrams);
            word.push(c);
        } else {
            flush_word(&mut word, &mut out);
            flush_cjk(&mut run, &mut out, unigrams);
        }
    }
    flush_word(&mut word, &mut out);
    flush_cjk(&mut run, &mut out, unigrams);
    out
}

pub fn index_terms(text: &str) -> String {
    tokenize(text, true).join(" ")
}

pub fn query_terms(query: &str) -> Vec<String> {
    let mut seen = HashSet::new();
    tokenize(query, false)
        .into_iter()
        .filter(|term| seen.insert(term.clone()))
        .take(48)
        .collect()
}

pub fn fts_match_expr(query: &str) -> Option<String> {
    let terms = query_terms(query);
    if terms.is_empty() {
        return None;
    }
    let parts: Vec<String> = terms
        .iter()
        .map(|term| {
            let quoted = format!("\"{}\"", term.replace('"', "\"\""));
            if term.chars().any(is_cjk) {
                quoted
            } else {
                format!("{quoted}*")
            }
        })
        .collect();
    Some(parts.join(" OR "))
}

pub fn token_set(text: &str) -> HashSet<String> {
    tokenize(text, false).into_iter().collect()
}

pub fn lexical_relevance(query: &str, heading: Option<&str>, body: &str) -> f32 {
    let terms = query_terms(query);
    if terms.is_empty() {
        return 0.0;
    }
    let body_lower = body.to_lowercase();
    let heading_lower = heading.unwrap_or("").to_lowercase();
    let mut matched = 0.0f32;
    for term in &terms {
        if body_lower.contains(term.as_str()) {
            matched += 1.0;
        } else if heading_lower.contains(term.as_str()) {
            matched += 0.85;
        }
    }
    let coverage = (matched / terms.len() as f32).clamp(0.0, 1.0);
    let normalized_query = query.trim().to_lowercase();
    let phrase = if normalized_query.chars().count() >= 2
        && (body_lower.contains(&normalized_query) || heading_lower.contains(&normalized_query))
    {
        0.25
    } else {
        0.0
    };
    (coverage + phrase).min(1.0)
}

pub fn excerpt_around(text: &str, query: &str, max_chars: usize) -> String {
    let lowered = text.to_lowercase();
    let anchor = query_terms(query)
        .iter()
        .filter_map(|term| lowered.find(term.as_str()))
        .min();
    let chars: Vec<char> = text.chars().collect();
    if chars.len() <= max_chars {
        return text.trim().to_string();
    }
    let anchor_chars = anchor
        .map(|byte| lowered[..byte].chars().count())
        .unwrap_or(0);
    let start = anchor_chars.saturating_sub(max_chars / 4);
    let end = (start + max_chars).min(chars.len());
    let mut out: String = chars[start..end].iter().collect();
    if start > 0 {
        out.insert(0, '…');
    }
    if end < chars.len() {
        out.push('…');
    }
    out.trim().to_string()
}
