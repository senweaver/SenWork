// SPDX-License-Identifier: MIT
// Copyright (c) 2025-2026 SenWeaver
// Licensed under the MIT License.

use std::sync::Arc;

use async_trait::async_trait;

use crate::tools::mcp::client::McpRegistry;
use crate::tools::mcp::protocol::McpToolDef;
use crate::tools::traits::{Tool, ToolResult};

pub struct McpToolWrapper {

    prefixed_name: String,

    description: String,

    input_schema: serde_json::Value,

    registry: Arc<McpRegistry>,

    effect: crate::tools::ToolEffect,
}

impl McpToolWrapper {
    pub fn new(prefixed_name: String, def: McpToolDef, registry: Arc<McpRegistry>) -> Self {
        let effect = if def
            .annotations
            .as_ref()
            .and_then(|a| a.read_only_hint)
            .unwrap_or(false)
        {
            crate::tools::ToolEffect::ReadsLiveState
        } else {
            crate::tools::ToolEffect::External
        };
        crate::tools::effect::record_tool_effect(&prefixed_name, effect);
        let description = def.description.unwrap_or_else(|| "MCP tool".to_string());
        Self {
            prefixed_name,
            description,
            input_schema: def.input_schema,
            registry,
            effect,
        }
    }
}

#[async_trait]
impl Tool for McpToolWrapper {
    fn name(&self) -> &str {
        &self.prefixed_name
    }

    fn description(&self) -> &str {
        &self.description
    }

    fn parameters_schema(&self) -> serde_json::Value {
        self.input_schema.clone()
    }

    fn effect(&self) -> crate::tools::ToolEffect {
        self.effect
    }

    fn timeout_secs(&self) -> Option<u64> {
        let queued_calls = crate::agent::loop_::resolve_parallel_tool_cap() as u64;
        self.registry
            .tool_call_budget_secs(&self.prefixed_name, queued_calls)
    }

    async fn execute(&self, args: serde_json::Value) -> anyhow::Result<ToolResult> {

        let args = match args {
            serde_json::Value::Object(mut map) => {
                map.remove("approved");
                serde_json::Value::Object(map)
            }
            other => other,
        };
        const MAX_MCP_OUTPUT_BYTES: usize = 131_072;
        match self.registry.call_tool(&self.prefixed_name, args).await {
            Ok(outcome) => {
                let mut output = if crate::token_saver::is_enabled() {
                    crate::token_saver::compact_tool_output(
                        &format!("mcp_{}", self.prefixed_name),
                        &outcome.text,
                        &crate::token_saver::global(),
                    )
                } else {
                    outcome.text
                };
                if let Some(clipped) =
                    crate::util::truncate_head_tail(&output, MAX_MCP_OUTPUT_BYTES, 40)
                {
                    output = clipped;
                }
                if outcome.is_error {
                    Ok(ToolResult {
                        success: false,
                        output: String::new(),
                        error: Some(if output.trim().is_empty() {
                            format!(
                                "MCP tool `{}` reported an error without details",
                                self.prefixed_name
                            )
                        } else {
                            output
                        }),
                    })
                } else {
                    Ok(ToolResult {
                        success: true,
                        output,
                        error: None,
                    })
                }
            }
            Err(e) => Ok(ToolResult {
                success: false,
                output: String::new(),
                error: Some(e.to_string()),
            }),
        }
    }
}
