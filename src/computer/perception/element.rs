// SPDX-License-Identifier: MIT
// Copyright (c) 2025-2026 SenWeaver
// Licensed under the MIT License.

use serde::{Deserialize, Serialize};

use crate::computer::coordinates::MonitorRect;

const LABEL_LIMIT: usize = 110;
const NAME_LIMIT: usize = 60;
const VALUE_LIMIT: usize = 30;

#[derive(Debug, Clone, Copy, PartialEq, Eq, Serialize)]
#[serde(rename_all = "snake_case")]
pub enum ElementSource {
    Accessibility,
    Text,
    Template,
    RecordedPoint,
}

impl ElementSource {
    pub fn as_str(self) -> &'static str {
        match self {
            ElementSource::Accessibility => "accessibility",
            ElementSource::Text => "text",
            ElementSource::Template => "template",
            ElementSource::RecordedPoint => "recorded_point",
        }
    }
}

#[derive(Debug, Clone, Copy, PartialEq, Eq, Default, Serialize, Deserialize)]
pub struct PixelRect {
    pub left: i32,
    pub top: i32,
    pub right: i32,
    pub bottom: i32,
}

impl PixelRect {
    pub fn new(left: i32, top: i32, right: i32, bottom: i32) -> Self {
        Self {
            left: left.min(right),
            top: top.min(bottom),
            right: left.max(right),
            bottom: top.max(bottom),
        }
    }

    pub fn around(x: i32, y: i32, half: i32) -> Self {
        Self::new(x - half, y - half, x + half, y + half)
    }

    pub fn width(&self) -> i32 {
        self.right - self.left
    }

    pub fn height(&self) -> i32 {
        self.bottom - self.top
    }

    pub fn area(&self) -> i64 {
        i64::from(self.width().max(0)) * i64::from(self.height().max(0))
    }

    pub fn is_empty(&self) -> bool {
        self.width() <= 0 || self.height() <= 0
    }

    pub fn center(&self) -> (i32, i32) {
        (
            self.left + self.width() / 2,
            self.top + self.height() / 2,
        )
    }

    pub fn contains(&self, x: i32, y: i32) -> bool {
        x >= self.left && x < self.right && y >= self.top && y < self.bottom
    }

    pub fn intersection(&self, other: &PixelRect) -> PixelRect {
        let left = self.left.max(other.left);
        let top = self.top.max(other.top);
        let right = self.right.min(other.right);
        let bottom = self.bottom.min(other.bottom);
        if right <= left || bottom <= top {
            PixelRect::default()
        } else {
            PixelRect {
                left,
                top,
                right,
                bottom,
            }
        }
    }

    pub fn union(&self, other: &PixelRect) -> PixelRect {
        if self.is_empty() {
            return *other;
        }
        if other.is_empty() {
            return *self;
        }
        PixelRect {
            left: self.left.min(other.left),
            top: self.top.min(other.top),
            right: self.right.max(other.right),
            bottom: self.bottom.max(other.bottom),
        }
    }

    pub fn iou(&self, other: &PixelRect) -> f64 {
        let inter = self.intersection(other).area();
        if inter == 0 {
            return 0.0;
        }
        let union = self.area() + other.area() - inter;
        if union <= 0 {
            0.0
        } else {
            inter as f64 / union as f64
        }
    }

    pub fn monitor_rect(monitor: &MonitorRect) -> PixelRect {
        PixelRect::new(
            monitor.x,
            monitor.y,
            monitor.x + monitor.width.max(1),
            monitor.y + monitor.height.max(1),
        )
    }
}

#[derive(Debug, Clone, PartialEq, Serialize, Deserialize)]
#[serde(rename_all = "camelCase")]
pub struct ElementDescriptor {
    pub role: String,
    #[serde(default)]
    pub name: String,
    #[serde(default, skip_serializing_if = "Option::is_none")]
    pub automation_id: Option<String>,
    #[serde(default, skip_serializing_if = "Option::is_none")]
    pub class_name: Option<String>,
    #[serde(default)]
    pub rect: PixelRect,
    #[serde(default)]
    pub editable: bool,
    #[serde(default, skip_serializing_if = "Option::is_none")]
    pub window_title: Option<String>,
    #[serde(default, skip_serializing_if = "Option::is_none")]
    pub process: Option<String>,
}

impl ElementDescriptor {
    pub fn describe(&self) -> String {
        let mut out = describe_role_name(&self.role, &self.name);
        if let Some(app) = self
            .process
            .as_deref()
            .map(app_display_name)
            .filter(|a| !a.is_empty())
        {
            out.push_str(&format!(" in {app}"));
        } else if let Some(title) = self.window_title.as_deref().filter(|t| !t.trim().is_empty()) {
            out.push_str(&format!(" in \"{}\"", clip(title, 40)));
        }
        out
    }
}

#[derive(Debug, Clone)]
pub struct WindowInfo {
    pub handle: isize,
    pub pid: u32,
    pub title: String,
    pub process: String,
    pub rect: PixelRect,
    pub minimized: bool,
}

impl WindowInfo {
    pub fn app(&self) -> String {
        app_display_name(&self.process)
    }

    pub fn label(&self) -> String {
        let app = self.app();
        let title = clip(&self.title, 60);
        let base = if title.is_empty() {
            app
        } else if app.is_empty() {
            format!("\"{title}\"")
        } else {
            format!("\"{title}\" ({app})")
        };
        if self.minimized {
            format!("{base}, minimized")
        } else {
            base
        }
    }
}

#[derive(Debug, Clone)]
pub struct ScreenElement {
    pub role: String,
    pub name: String,
    pub value: Option<String>,
    pub automation_id: Option<String>,
    pub class_name: Option<String>,
    pub rect: PixelRect,
    pub enabled: bool,
    pub focused: bool,
    pub editable: bool,
    pub source: ElementSource,
    pub evidence: Vec<String>,
}

impl ScreenElement {
    pub fn descriptor(&self, window: Option<&WindowInfo>) -> ElementDescriptor {
        ElementDescriptor {
            role: self.role.clone(),
            name: self.name.clone(),
            automation_id: self.automation_id.clone(),
            class_name: self.class_name.clone(),
            rect: self.rect,
            editable: self.editable,
            window_title: window.map(|w| w.title.clone()).filter(|t| !t.is_empty()),
            process: window.map(|w| w.process.clone()).filter(|p| !p.is_empty()),
        }
    }

    pub fn short_label(&self) -> String {
        describe_role_name(&self.role, &self.name)
    }

    pub fn option_label(&self, monitor: &MonitorRect) -> String {
        let mut out = describe_role_name(&self.role, &self.name);
        if let Some(value) = self.value.as_deref().filter(|v| !v.trim().is_empty()) {
            if value.trim() != self.name.trim() {
                out.push_str(&format!(" = \"{}\"", clip(value, VALUE_LIMIT)));
            }
        }
        let mut flags: Vec<&str> = Vec::new();
        if self.focused {
            flags.push("focused");
        }
        if !self.enabled {
            flags.push("disabled");
        }
        if !flags.is_empty() {
            out.push_str(&format!(" ({})", flags.join(", ")));
        }
        out.push_str(" · ");
        out.push_str(region_label(&self.rect, monitor));
        for evidence in &self.evidence {
            out.push_str(" · ");
            out.push_str(evidence);
        }
        clip(&out, LABEL_LIMIT)
    }
}

pub fn describe_role_name(role: &str, name: &str) -> String {
    let role = if role.trim().is_empty() { "element" } else { role.trim() };
    let name = clip(name, NAME_LIMIT);
    if name.is_empty() {
        role.to_string()
    } else {
        format!("{role} \"{name}\"")
    }
}

pub fn app_display_name(process: &str) -> String {
    let stem = std::path::Path::new(process)
        .file_stem()
        .map(|s| s.to_string_lossy().to_ascii_lowercase())
        .unwrap_or_default();
    if stem.is_empty() {
        return String::new();
    }
    crate::computer::activity::window::pretty_app_name(&stem)
        .map(str::to_string)
        .unwrap_or(stem)
}

pub fn region_label(rect: &PixelRect, monitor: &MonitorRect) -> &'static str {
    let (cx, cy) = rect.center();
    let w = monitor.width.max(1);
    let h = monitor.height.max(1);
    let col = ((cx - monitor.x).clamp(0, w - 1) * 3 / w).clamp(0, 2);
    let row = ((cy - monitor.y).clamp(0, h - 1) * 3 / h).clamp(0, 2);
    match (row, col) {
        (0, 0) => "top-left",
        (0, 1) => "top",
        (0, _) => "top-right",
        (1, 0) => "left",
        (1, 1) => "center",
        (1, _) => "right",
        (_, 0) => "bottom-left",
        (_, 1) => "bottom",
        _ => "bottom-right",
    }
}

pub fn clip(text: &str, limit: usize) -> String {
    let collapsed = text.split_whitespace().collect::<Vec<_>>().join(" ");
    if collapsed.chars().count() <= limit {
        collapsed
    } else {
        let cut: String = collapsed.chars().take(limit).collect();
        format!("{cut}…")
    }
}
