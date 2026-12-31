// SPDX-License-Identifier: MIT
// Copyright (c) 2025-2026 SenWeaver
// Licensed under the MIT License.

use std::time::{Duration, Instant};

use async_trait::async_trait;
use serde_json::json;

use super::super::traits::{Tool, ToolResult};

const EXIT_CONFIRM_DEADLINE: Duration = Duration::from_secs(6);
const EXIT_POLL_INTERVAL: Duration = Duration::from_millis(150);
const FINAL_TAIL_LINES: usize = 20;

pub struct BackgroundKillTool;

impl BackgroundKillTool {
    pub fn new() -> Self {
        Self
    }
}

impl Default for BackgroundKillTool {
    fn default() -> Self {
        Self::new()
    }
}

fn final_tail(id: &str) -> String {
    super::registry::logs_for(id, FINAL_TAIL_LINES)
        .map(|(_, text)| text)
        .filter(|text| !text.trim().is_empty())
        .map(|text| format!("\n--- last output ---\n{}", text.trim_end()))
        .unwrap_or_default()
}

#[async_trait]
impl Tool for BackgroundKillTool {
    fn name(&self) -> &str {
        "background_kill"
    }

    fn description(&self) -> &str {
        "Terminate a background shell (started with shell background:true or moved to the \
         background by block_until_ms) together with its whole process tree, wait briefly for \
         it to exit and report its final status and last output. Use background_status to list \
         shells and background_logs to inspect output."
    }

    fn parameters_schema(&self) -> serde_json::Value {
        json!({
            "type": "object",
            "properties": {
                "id": {
                    "type": "string",
                    "description": "The id of the background shell to kill (bg-<id> or sync-<id>)"
                }
            },
            "required": ["id"]
        })
    }

    fn effect(&self) -> crate::tools::ToolEffect {
        crate::tools::ToolEffect::ExecutesCommands
    }

    async fn execute(&self, args: serde_json::Value) -> anyhow::Result<ToolResult> {
        let id = args
            .get("id")
            .and_then(|v| v.as_str())
            .map(str::trim)
            .filter(|s| !s.is_empty())
            .ok_or_else(|| anyhow::anyhow!("Missing 'id' parameter"))?;

        let Some(current) = super::registry::status_snapshot()
            .into_iter()
            .find(|s| s.id == id)
        else {
            return Ok(ToolResult {
                success: false,
                output: String::new(),
                error: Some(format!(
                    "No background shell '{id}' in this session; use background_status to list shells."
                )),
            });
        };
        if !current.running {
            return Ok(ToolResult {
                success: true,
                output: format!(
                    "Background shell '{id}' had already exited (exit code: {}).{}",
                    current
                        .exit_code
                        .map(|c| c.to_string())
                        .unwrap_or_else(|| "unknown".to_string()),
                    final_tail(id)
                ),
                error: None,
            });
        }

        if !super::registry::kill(id) {
            return Ok(ToolResult {
                success: false,
                output: String::new(),
                error: Some(format!(
                    "Background shell '{id}' is already being stopped; check background_status in a moment."
                )),
            });
        }

        let deadline = Instant::now() + EXIT_CONFIRM_DEADLINE;
        loop {
            tokio::time::sleep(EXIT_POLL_INTERVAL).await;
            let snapshot = super::registry::status_snapshot()
                .into_iter()
                .find(|s| s.id == id);
            match snapshot {
                Some(snap) if !snap.running => {
                    return Ok(ToolResult {
                        success: true,
                        output: format!(
                            "Background shell '{id}' and its process tree were terminated after {}s (exit code: {}).{}",
                            snap.elapsed_secs,
                            snap.exit_code
                                .map(|c| c.to_string())
                                .unwrap_or_else(|| "none, killed".to_string()),
                            final_tail(id)
                        ),
                        error: None,
                    });
                }
                None => {
                    return Ok(ToolResult {
                        success: true,
                        output: format!(
                            "Background shell '{id}' and its process tree were terminated."
                        ),
                        error: None,
                    });
                }
                Some(_) if Instant::now() >= deadline => {
                    return Ok(ToolResult {
                        success: true,
                        output: format!(
                            "Kill signal delivered to background shell '{id}'; its process tree is still shutting down. Check background_status in a few seconds."
                        ),
                        error: None,
                    });
                }
                Some(_) => {}
            }
        }
    }
}
