// SPDX-License-Identifier: MIT
// Copyright (c) 2025-2026 SenWeaver
// Licensed under the MIT License.

use schemars::JsonSchema;
use serde::{Deserialize, Serialize};

#[derive(Debug, Clone, Serialize, Deserialize, JsonSchema)]
pub struct CuratorConfig {
    #[serde(default = "default_neutral_naming_terms")]
    pub neutral_naming_terms: Vec<String>,
}

impl Default for CuratorConfig {
    fn default() -> Self {
        Self {
            neutral_naming_terms: default_neutral_naming_terms(),
        }
    }
}

pub(crate) fn default_neutral_naming_terms() -> Vec<String> {
    [
        "one-api",
        "new-api",
        "newswapi",
        "litellm",
        "openrouter",
        "portkey",
        "sen api",
        "vllm",
        "fastchat",
        "langchain",
        "llama.cpp",
        "ollama",
        "ray serve",
        "tritoninference",
        "tgi",
        "text-generation-inference",
    ]
    .iter()
    .map(|term| (*term).to_string())
    .collect()
}
