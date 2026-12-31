// SPDX-License-Identifier: MIT
// Copyright (c) 2025-2026 SenWeaver
// Licensed under the MIT License.

use std::sync::Arc;

use super::element::{ElementSource, PixelRect, ScreenElement};
use super::rank::normalize_label;
use crate::computer::capture::RawFrame;
use crate::computer::coordinates::MonitorRect;
use crate::computer::sensitive::ocr::{OcrLine, OcrWord};

const MAX_TEXT_ELEMENTS: usize = 160;

fn is_cjk(c: char) -> bool {
    matches!(c as u32,
        0x3040..=0x30FF | 0x3400..=0x4DBF | 0x4E00..=0x9FFF | 0xAC00..=0xD7AF | 0xF900..=0xFAFF | 0xFF00..=0xFFEF)
}

fn join_words(words: &[OcrWord]) -> String {
    let mut out = String::new();
    for word in words {
        let text = word.text.trim();
        if text.is_empty() {
            continue;
        }
        let needs_space = match (out.chars().last(), text.chars().next()) {
            (Some(prev), Some(next)) => !is_cjk(prev) && !is_cjk(next),
            _ => false,
        };
        if needs_space {
            out.push(' ');
        }
        out.push_str(text);
    }
    out
}

fn word_rect(word: &OcrWord, monitor: &MonitorRect, sx: f64, sy: f64) -> PixelRect {
    let left = monitor.x + (f64::from(word.x) * sx).round() as i32;
    let top = monitor.y + (f64::from(word.y) * sy).round() as i32;
    let right = monitor.x + (f64::from(word.x + word.w) * sx).round() as i32;
    let bottom = monitor.y + (f64::from(word.y + word.h) * sy).round() as i32;
    PixelRect::new(left, top, right, bottom)
}

fn span_rect(words: &[OcrWord], monitor: &MonitorRect, sx: f64, sy: f64) -> PixelRect {
    words
        .iter()
        .map(|w| word_rect(w, monitor, sx, sy))
        .fold(PixelRect::default(), |acc, r| acc.union(&r))
}

fn text_element(name: String, rect: PixelRect) -> ScreenElement {
    ScreenElement {
        role: "text".to_string(),
        name,
        value: None,
        automation_id: None,
        class_name: None,
        rect,
        enabled: true,
        focused: false,
        editable: false,
        source: ElementSource::Text,
        evidence: Vec::new(),
    }
}

fn focus_span(line: &OcrLine, focus: &str) -> Option<(usize, usize)> {
    let words = &line.words;
    let mut best: Option<(usize, usize)> = None;
    for start in 0..words.len() {
        for end in start + 1..=words.len() {
            let joined = normalize_label(&join_words(&words[start..end]));
            if joined.contains(focus) {
                let better = best.map_or(true, |(s, e)| end - start < e - s);
                if better {
                    best = Some((start, end));
                }
                break;
            }
        }
    }
    best
}

fn recognize_elements(
    image: &image::RgbaImage,
    monitor: &MonitorRect,
    focus: &str,
    limit: usize,
) -> Vec<ScreenElement> {
    let Ok(lines) = crate::computer::sensitive::ocr::recognize(image) else {
        return Vec::new();
    };
    if image.width() == 0 || image.height() == 0 {
        return Vec::new();
    }
    let sx = f64::from(monitor.width.max(1)) / f64::from(image.width());
    let sy = f64::from(monitor.height.max(1)) / f64::from(image.height());
    let focus = normalize_label(focus);
    let mut out: Vec<ScreenElement> = Vec::new();
    for line in &lines {
        let text = join_words(&line.words);
        if text.trim().is_empty() {
            continue;
        }
        let rect = span_rect(&line.words, monitor, sx, sy);
        if rect.is_empty() {
            continue;
        }
        if !focus.is_empty() && line.words.len() > 1 {
            let normalized = normalize_label(&text);
            if normalized.contains(&focus) && normalized.chars().count() > focus.chars().count() + 2 {
                if let Some((start, end)) = focus_span(line, &focus) {
                    let sub = &line.words[start..end];
                    let sub_rect = span_rect(sub, monitor, sx, sy);
                    if !sub_rect.is_empty() {
                        out.push(text_element(join_words(sub), sub_rect));
                    }
                }
            }
        }
        out.push(text_element(text, rect));
        if out.len() >= MAX_TEXT_ELEMENTS {
            break;
        }
    }
    out.truncate(limit.min(MAX_TEXT_ELEMENTS));
    out
}

pub async fn text_elements(frame: &RawFrame, focus: &str, limit: usize) -> Vec<ScreenElement> {
    let image = Arc::clone(&frame.image);
    let monitor = frame.monitor;
    let focus = focus.to_string();
    tokio::task::spawn_blocking(move || recognize_elements(&image, &monitor, &focus, limit))
        .await
        .unwrap_or_default()
}
