// SPDX-License-Identifier: MIT
// Copyright (c) 2025-2026 SenWeaver
// Licensed under the MIT License.

const ERROR_PREFIXES: &[&str] = &[
    "Error:",
    "error:",
    "Error executing ",
    "Unknown tool: ",
    "[Tool error]",
    "[Refused]",
    "[Cancelled by user]",
    "Tool failed:",
    "Blocked by guardrails:",
    "RBAC denied:",
    "Cancelled by hook:",
];

fn has_error_prefix(output: &str) -> bool {
    let trimmed = output.trim_start();
    ERROR_PREFIXES.iter().any(|p| trimmed.starts_with(p))
}

pub fn tool_result_is_error(success: bool, output: &str) -> bool {
    !success || has_error_prefix(output)
}
