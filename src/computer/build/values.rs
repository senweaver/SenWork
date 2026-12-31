// SPDX-License-Identifier: MIT
// Copyright (c) 2025-2026 SenWeaver
// Licensed under the MIT License.

use once_cell::sync::Lazy;
use regex::Regex;
use serde::{Deserialize, Serialize};

static TOKEN_RE: Lazy<Regex> =
    Lazy::new(|| Regex::new(r"\{\{\s*([a-z0-9_]+)\s*\}\}").expect("token regex"));

#[derive(Debug, Clone, Serialize, Deserialize)]
pub struct FixedValue {
    pub id: String,
    #[serde(default)]
    pub name: String,
    #[serde(default)]
    pub value: String,
}

pub fn render_values(text: &str, values: &[FixedValue]) -> String {
    TOKEN_RE
        .replace_all(text, |caps: &regex::Captures| {
            values
                .iter()
                .find(|v| v.id == id_of(caps))
                .map(|v| v.value.clone())
                .unwrap_or_else(|| caps[0].to_string())
        })
        .into_owned()
}

fn id_of<'a>(caps: &'a regex::Captures) -> &'a str {
    caps.get(1).map(|m| m.as_str()).unwrap_or_default()
}

pub fn unresolved_tokens(text: &str, values: &[FixedValue]) -> Vec<String> {
    let mut out = Vec::new();
    for caps in TOKEN_RE.captures_iter(text) {
        let id = id_of(&caps).to_string();
        if !values.iter().any(|v| v.id == id) && !out.contains(&id) {
            out.push(id);
        }
    }
    out
}
