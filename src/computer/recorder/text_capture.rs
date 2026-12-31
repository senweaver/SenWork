// SPDX-License-Identifier: MIT
// Copyright (c) 2025-2026 SenWeaver
// Licensed under the MIT License.

pub async fn focused_text() -> Option<String> {
    crate::computer::perception::accessibility::focused_element()
        .await
        .and_then(|focused| focused.value)
}

pub fn typed_delta(baseline: Option<&str>, current: Option<&str>, fallback: &str) -> String {
    match (baseline, current) {
        (Some(base), Some(now)) => {
            if now.len() >= base.len() && now.starts_with(base) {
                let delta = &now[base.len()..];
                if delta.is_empty() {
                    fallback.to_string()
                } else {
                    delta.to_string()
                }
            } else if !now.is_empty() && now != base {
                now.to_string()
            } else {
                fallback.to_string()
            }
        }
        _ => fallback.to_string(),
    }
}
