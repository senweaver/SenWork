// SPDX-License-Identifier: MIT
// Copyright (c) 2025-2026 SenWeaver
// Licensed under the MIT License.

use anyhow::Result;

use super::accessibility;
use super::element::{PixelRect, ScreenElement, WindowInfo};
use crate::computer::capture::{self, RawFrame};
use crate::computer::coordinates::MonitorRect;

pub struct ScreenSnapshot {
    pub frame: RawFrame,
    pub window: Option<WindowInfo>,
    pub elements: Vec<ScreenElement>,
    pub own_windows: Vec<PixelRect>,
}

impl ScreenSnapshot {
    pub fn monitor(&self) -> MonitorRect {
        self.frame.monitor
    }

    pub fn shows_own_window_at(&self, x: i32, y: i32) -> bool {
        self.own_windows.iter().any(|r| r.contains(x, y))
    }

    pub fn without_own_pixels(&self, elements: Vec<ScreenElement>) -> Vec<ScreenElement> {
        elements
            .into_iter()
            .filter(|e| {
                let (cx, cy) = e.rect.center();
                !self.shows_own_window_at(cx, cy)
            })
            .collect()
    }

    pub fn focused(&self) -> Option<&ScreenElement> {
        self.elements.iter().find(|e| e.focused)
    }

    pub fn normalize_rect(&self, rect: &PixelRect) -> [f64; 4] {
        let monitor = self.frame.monitor;
        let (x0, y0) = monitor.normalize(rect.left, rect.top);
        let (x1, y1) = monitor.normalize(rect.right, rect.bottom);
        [x0, y0, x1, y1]
    }

    pub fn work_point(&self) -> (i32, i32) {
        let monitor = self.frame.monitor;
        let bounds = PixelRect::monitor_rect(&monitor);
        if let Some(window) = self.window.as_ref() {
            let visible = window.rect.intersection(&bounds);
            if !visible.is_empty() {
                return visible.center();
            }
        }
        bounds.center()
    }

    pub fn window_title(&self) -> Option<&str> {
        self.window
            .as_ref()
            .map(|w| w.title.as_str())
            .filter(|t| !t.trim().is_empty())
    }

    pub fn app_name(&self) -> Option<String> {
        self.window.as_ref().map(|w| w.app()).filter(|a| !a.is_empty())
    }
}

pub async fn capture_snapshot(element_limit: usize, monitor_hint: Option<u32>) -> Result<ScreenSnapshot> {
    let snapshot = accessibility::snapshot_foreground(element_limit).await;
    let monitor_id = match monitor_hint {
        Some(id) => Some(id),
        None => match snapshot.window.as_ref().map(|w| w.rect).filter(|r| !r.is_empty()) {
            Some(rect) => {
                let (cx, cy) = rect.center();
                capture::list_monitors()
                    .await
                    .into_iter()
                    .find(|m| m.contains(cx, cy))
                    .map(|m| m.id)
            }
            None => None,
        },
    };
    let frame = capture::capture_raw(monitor_id).await?;
    let bounds = PixelRect::monitor_rect(&frame.monitor);
    let elements = snapshot
        .elements
        .into_iter()
        .filter(|e| !e.rect.intersection(&bounds).is_empty())
        .collect();
    let own_windows = accessibility::own_window_rects()
        .await
        .into_iter()
        .filter(|r| !r.intersection(&bounds).is_empty())
        .collect();
    Ok(ScreenSnapshot {
        frame,
        window: snapshot.window,
        elements,
        own_windows,
    })
}
