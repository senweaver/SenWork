// SPDX-License-Identifier: MIT
// Copyright (c) 2025-2026 SenWeaver
// Licensed under the MIT License.

use std::collections::HashSet;

use super::element::{ElementDescriptor, ScreenElement};

const DUPLICATE_IOU: f64 = 0.85;
const PRIOR_SCALE_PX: f64 = 180.0;

pub struct RankQuery<'a> {
    pub text: &'a str,
    pub role: Option<&'a str>,
    pub wants_editable: bool,
    pub prior: Option<(i32, i32)>,
    pub recorded: Option<&'a ElementDescriptor>,
}

#[derive(Debug, Clone)]
pub struct RankedElement {
    pub element: ScreenElement,
    pub score: f64,
}

fn strip_accelerator(text: &str) -> String {
    let trimmed = text.trim();
    for (open, close) in [('(', ')'), ('（', '）')] {
        if let Some(stripped) = trimmed.strip_suffix(close) {
            if let Some(pos) = stripped.rfind(open) {
                let inner = &stripped[pos + open.len_utf8()..];
                let inner = inner.trim_start_matches('&');
                if inner.chars().count() == 1 && inner.chars().all(|c| c.is_ascii_alphanumeric()) {
                    return stripped[..pos].to_string();
                }
            }
        }
    }
    trimmed.to_string()
}

pub fn normalize_label(text: &str) -> String {
    let stripped = strip_accelerator(text);
    let mut out = String::with_capacity(stripped.len());
    for c in stripped.chars() {
        if c == '&' {
            continue;
        }
        if c.is_alphanumeric() {
            for lower in c.to_lowercase() {
                out.push(lower);
            }
        } else {
            out.push(' ');
        }
    }
    out.split_whitespace().collect::<Vec<_>>().join(" ")
}

fn char_bigrams(text: &str) -> Vec<(char, char)> {
    let chars: Vec<char> = text.chars().filter(|c| !c.is_whitespace()).collect();
    if chars.len() < 2 {
        return chars.iter().map(|c| (*c, *c)).collect();
    }
    chars.windows(2).map(|w| (w[0], w[1])).collect()
}

fn dice(a: &str, b: &str) -> f64 {
    let left = char_bigrams(a);
    let right = char_bigrams(b);
    if left.is_empty() || right.is_empty() {
        return 0.0;
    }
    let mut pool = right.clone();
    let mut hits = 0usize;
    for gram in &left {
        if let Some(pos) = pool.iter().position(|g| g == gram) {
            pool.swap_remove(pos);
            hits += 1;
        }
    }
    (2 * hits) as f64 / (left.len() + right.len()) as f64
}

fn token_overlap(a: &str, b: &str) -> f64 {
    let left: HashSet<&str> = a.split_whitespace().collect();
    let right: HashSet<&str> = b.split_whitespace().collect();
    if left.is_empty() || right.is_empty() {
        return 0.0;
    }
    let shared = left.intersection(&right).count();
    shared as f64 / left.union(&right).count() as f64
}

pub fn text_similarity(a: &str, b: &str) -> f64 {
    let a = normalize_label(a);
    let b = normalize_label(b);
    if a.is_empty() || b.is_empty() {
        return 0.0;
    }
    if a == b {
        return 1.0;
    }
    let (short, long) = if a.chars().count() <= b.chars().count() {
        (&a, &b)
    } else {
        (&b, &a)
    };
    let contains = if long.contains(short.as_str()) {
        0.6 + 0.35 * (short.chars().count() as f64 / long.chars().count() as f64)
    } else {
        0.0
    };
    contains
        .max(dice(&a, &b) * 0.9)
        .max(token_overlap(&a, &b) * 0.9)
}

pub fn role_matches(role: &str, hint: &str) -> bool {
    let role = role.to_ascii_lowercase();
    match hint {
        "button" => matches!(role.as_str(), "button" | "split button" | "menu item" | "control"),
        "menu item" => matches!(role.as_str(), "menu item" | "list item" | "button"),
        "link" => matches!(role.as_str(), "link" | "text" | "list item"),
        "tab" => matches!(role.as_str(), "tab" | "list item" | "button"),
        "edit" => matches!(role.as_str(), "edit" | "combo box" | "document"),
        "check box" => matches!(role.as_str(), "check box" | "radio button" | "button"),
        "list item" => matches!(role.as_str(), "list item" | "tree item" | "grid cell" | "menu item"),
        "icon" => matches!(role.as_str(), "image" | "button" | "list item" | "control"),
        "combo box" => matches!(role.as_str(), "combo box" | "button" | "edit"),
        other => role == other,
    }
}

fn score_element(element: &ScreenElement, query: &RankQuery<'_>) -> (f64, Vec<String>) {
    let mut score = 0.0;
    let mut evidence: Vec<String> = Vec::new();
    let text = query.text.trim();
    if !text.is_empty() {
        let name_similarity = text_similarity(&element.name, text);
        let value_similarity = element
            .value
            .as_deref()
            .map(|v| text_similarity(v, text) * 0.8)
            .unwrap_or(0.0);
        let similarity = name_similarity.max(value_similarity);
        score += similarity * 2.0;
        if name_similarity >= 0.999 {
            evidence.push("name matches exactly".to_string());
        } else if similarity >= 0.55 {
            evidence.push(format!("name similar {similarity:.2}"));
        }
    }
    if let Some(recorded) = query.recorded {
        if recorded.automation_id.is_some() && recorded.automation_id == element.automation_id {
            score += 1.2;
            evidence.push("same id as recorded".to_string());
        }
        if !recorded.role.is_empty() && recorded.role == element.role {
            score += 0.3;
        }
        if recorded.class_name.is_some() && recorded.class_name == element.class_name {
            score += 0.15;
        }
    }
    if let Some(role) = query.role {
        if role_matches(&element.role, role) {
            score += 0.35;
        }
    }
    if query.wants_editable {
        if element.editable {
            score += 0.8;
            if element.focused {
                score += 0.3;
            }
        } else {
            score -= 0.6;
        }
    }
    if let Some((px, py)) = query.prior {
        let (cx, cy) = element.rect.center();
        let dx = f64::from(cx - px);
        let dy = f64::from(cy - py);
        let distance = (dx * dx + dy * dy).sqrt();
        let inside = element.rect.contains(px, py);
        let bonus = if inside {
            0.6
        } else {
            0.6 * (-distance / PRIOR_SCALE_PX).exp()
        };
        score += bonus;
        if inside || distance < 40.0 {
            evidence.push("at the recorded position".to_string());
        } else if bonus > 0.25 {
            evidence.push("near the recorded position".to_string());
        }
    }
    if !element.enabled {
        score -= 0.3;
    }
    (score, evidence)
}

pub fn rank_elements(
    elements: Vec<ScreenElement>,
    query: &RankQuery<'_>,
    limit: usize,
) -> Vec<RankedElement> {
    let mut ranked: Vec<RankedElement> = elements
        .into_iter()
        .map(|mut element| {
            let (score, evidence) = score_element(&element, query);
            for item in evidence {
                if !element.evidence.contains(&item) {
                    element.evidence.push(item);
                }
            }
            RankedElement { element, score }
        })
        .collect();
    ranked.sort_by(|a, b| b.score.partial_cmp(&a.score).unwrap_or(std::cmp::Ordering::Equal));
    let mut kept: Vec<RankedElement> = Vec::with_capacity(limit.min(ranked.len()));
    for candidate in ranked {
        if kept.len() >= limit {
            break;
        }
        let candidate_name = normalize_label(&candidate.element.name);
        let duplicate = kept.iter().any(|existing| {
            existing.element.rect.iou(&candidate.element.rect) > DUPLICATE_IOU
                && normalize_label(&existing.element.name) == candidate_name
        });
        if !duplicate {
            kept.push(candidate);
        }
    }
    kept
}
