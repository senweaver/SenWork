// SPDX-License-Identifier: MIT
// Copyright (c) 2025-2026 SenWeaver
// Licensed under the MIT License.

use std::time::{Duration, Instant};

use async_trait::async_trait;
use serde_json::json;

use super::super::traits::{Tool, ToolResult};

const DEFAULT_WAIT_SECS: u64 = 120;
const MAX_WAIT_SECS: u64 = 1800;
const WAIT_TIMEOUT_GRACE_SECS: u64 = 30;
const POLL_INTERVAL: Duration = Duration::from_millis(250);
const TAIL_LINES: usize = 80;
const TAIL_MAX_BYTES: usize = 6_000;

pub struct BackgroundWaitTool;

impl BackgroundWaitTool {
    pub fn new() -> Self {
        Self
    }
}

impl Default for BackgroundWaitTool {
    fn default() -> Self {
        Self::new()
    }
}

fn tail_of(id: &str) -> String {
    let text = super::registry::logs_for(id, TAIL_LINES)
        .map(|(_, text)| text)
        .unwrap_or_default();
    crate::util::truncate_head_tail(&text, TAIL_MAX_BYTES, 20).unwrap_or(text)
}

fn matching_line(text: &str, start: usize) -> &str {
    let line_start = text[..start].rfind('\n').map(|i| i + 1).unwrap_or(0);
    let line_end = text[start..]
        .find('\n')
        .map(|i| start + i)
        .unwrap_or(text.len());
    text[line_start..line_end].trim_end_matches('\r')
}

#[async_trait]
impl Tool for BackgroundWaitTool {
    fn name(&self) -> &str {
        "background_wait"
    }

    fn description(&self) -> &str {
        "Block until a background shell exits, or its output matches a regex, or a timeout \
         elapses, instead of polling background_status in a loop. The pattern is checked against \
         all output retained so far and then against every new line. Returns the final status \
         (or the matching line) and a tail of the output; when the timeout elapses the shell keeps \
         running and you may wait again. Use this after starting a long task with shell \
         background:true when your next step depends on its result."
    }

    fn parameters_schema(&self) -> serde_json::Value {
        json!({
            "type": "object",
            "properties": {
                "id": {
                    "type": "string",
                    "description": "The background shell id (bg-<id> from shell background:true, or sync-<id> from block_until_ms)."
                },
                "pattern": {
                    "type": "string",
                    "description": "Optional regex; return as soon as the shell output matches it (even while still running)."
                },
                "timeout_secs": {
                    "type": "integer",
                    "description": format!(
                        "Maximum seconds to wait (default {DEFAULT_WAIT_SECS}, max {MAX_WAIT_SECS})."
                    )
                }
            },
            "required": ["id"]
        })
    }

    fn effect(&self) -> crate::tools::ToolEffect {
        crate::tools::ToolEffect::ReadsLiveState
    }

    fn timeout_secs(&self) -> Option<u64> {
        Some(MAX_WAIT_SECS + WAIT_TIMEOUT_GRACE_SECS)
    }

    async fn execute(&self, args: serde_json::Value) -> anyhow::Result<ToolResult> {
        let id = args
            .get("id")
            .and_then(|v| v.as_str())
            .map(str::trim)
            .filter(|s| !s.is_empty())
            .ok_or_else(|| anyhow::anyhow!("Missing 'id' parameter"))?;
        let timeout = Duration::from_secs(
            args.get("timeout_secs")
                .and_then(|v| v.as_u64())
                .map(|n| n.clamp(1, MAX_WAIT_SECS))
                .unwrap_or(DEFAULT_WAIT_SECS),
        );
        let regex = match args
            .get("pattern")
            .and_then(|v| v.as_str())
            .filter(|s| !s.is_empty())
        {
            Some(p) => match regex::Regex::new(p) {
                Ok(re) => Some(re),
                Err(e) => {
                    return Ok(ToolResult {
                        success: false,
                        output: String::new(),
                        error: Some(format!("invalid pattern regex: {e}")),
                    });
                }
            },
            None => None,
        };

        if super::registry::logs_for(id, 1).is_none() {
            return Ok(ToolResult {
                success: false,
                output: String::new(),
                error: Some(format!(
                    "No background shell '{id}' in this session (it may have exited and been evicted). Use background_status to list shells."
                )),
            });
        }

        let started = Instant::now();
        let mut cursor = 0u64;
        loop {
            let Some((snap, fresh, next_cursor)) = super::registry::logs_since(id, cursor) else {
                return Ok(ToolResult {
                    success: true,
                    output: format!(
                        "Background shell '{id}' is no longer tracked (it exited and was evicted)."
                    ),
                    error: None,
                });
            };
            cursor = next_cursor;
            if let Some(re) = regex.as_ref() {
                if let Some(found) = re.find(&fresh) {
                    return Ok(ToolResult {
                        success: true,
                        output: format!(
                            "pattern matched after {}s (running={}): {}\n---\n{}",
                            started.elapsed().as_secs(),
                            snap.running,
                            matching_line(&fresh, found.start()),
                            tail_of(id)
                        ),
                        error: None,
                    });
                }
            }
            if !snap.running {
                return Ok(ToolResult {
                    success: true,
                    output: format!(
                        "background shell '{id}' exited (exit code: {}) after {}s\n---\n{}",
                        snap.exit_code
                            .map(|c| c.to_string())
                            .unwrap_or_else(|| "none, killed".to_string()),
                        snap.elapsed_secs,
                        tail_of(id)
                    ),
                    error: None,
                });
            }
            if started.elapsed() >= timeout {
                return Ok(ToolResult {
                    success: true,
                    output: format!(
                        "background shell '{id}' is still running after waiting {}s{}; call background_wait again to keep waiting, background_logs to inspect it, or background_kill to stop it.\n---\n{}",
                        timeout.as_secs(),
                        if regex.is_some() {
                            " and the pattern has not matched yet"
                        } else {
                            ""
                        },
                        tail_of(id)
                    ),
                    error: None,
                });
            }
            tokio::time::sleep(POLL_INTERVAL).await;
        }
    }
}
