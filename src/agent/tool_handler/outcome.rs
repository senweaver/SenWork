// SPDX-License-Identifier: MIT
// Copyright (c) 2025-2026 SenWeaver
// Licensed under the MIT License.

use crate::tools::ToolResult;

pub struct NormalizedToolOutcome {
    pub output: String,
    pub success: bool,
    pub error_reason: Option<String>,
}

pub fn is_command_execution_tool(tool_name: &str) -> bool {
    crate::security::permissions::is_shell_tool(crate::agent::tool_authorizer::canonical_tool_name(
        tool_name,
    ))
}

pub fn normalize_tool_result(tool_name: &str, result: ToolResult) -> NormalizedToolOutcome {
    let command_tool = is_command_execution_tool(tool_name);
    if result.success {
        let output = if command_tool {
            merge_success_streams(result.output, result.error)
        } else {
            result.output
        };
        return NormalizedToolOutcome {
            output,
            success: true,
            error_reason: None,
        };
    }

    if command_tool {
        return command_failure(tool_name, result);
    }

    let reason = merge_failure_detail(result.error, result.output);
    NormalizedToolOutcome {
        output: format!("Error: {reason}"),
        success: false,
        error_reason: Some(reason),
    }
}

const FAILURE_DETAIL_CAP_BYTES: usize = 8_000;

fn merge_failure_detail(error: Option<String>, output: String) -> String {
    let Some(error) = error.filter(|e| !e.trim().is_empty()) else {
        return output;
    };
    let detail = output.trim();
    if detail.is_empty() || error.contains(detail) {
        return error;
    }
    let detail = crate::util::truncate_head_tail(detail, FAILURE_DETAIL_CAP_BYTES, 70)
        .unwrap_or_else(|| detail.to_string());
    format!("{}\n\n{detail}", error.trim_end())
}

fn merge_success_streams(output: String, error: Option<String>) -> String {
    let Some(stderr) = error.filter(|e| !e.trim().is_empty()) else {
        return output;
    };
    let stderr = stderr.trim_end();
    if output.contains(stderr) {
        return output;
    }
    let stdout = output.trim_end();
    if stdout.is_empty() {
        format!("stderr:\n{stderr}")
    } else {
        format!("{stdout}\nstderr:\n{stderr}")
    }
}

enum CommandStatus {
    Exit(i32),
    TimedOut,
    Killed,
}

fn parse_status_line(line: &str) -> Option<CommandStatus> {
    let line = line.trim();
    if let Some(code) = line.strip_prefix("exit code: ") {
        return code.trim().parse::<i32>().ok().map(CommandStatus::Exit);
    }
    if line.starts_with("timed out after ") && line.ends_with('s') {
        return Some(CommandStatus::TimedOut);
    }
    if line == "killed" || line.starts_with("killed (") {
        return Some(CommandStatus::Killed);
    }
    None
}

const LOOP_GUARD_NOTE: &str = "A call whose exact arguments already failed twice in a row is refused by the loop guard, so change the command before retrying.";

fn timeout_guidance(tool_name: &str) -> &'static str {
    match tool_name {
        "powershell" => {
            "pass a larger `timeout_secs` (maximum 1800), or split the work into smaller steps"
        }
        "shell" => {
            "pass a larger `timeout_ms` (maximum 1800000), run it with `background: true` and wait for it with background_wait, or split the work into smaller steps"
        }
        _ => "allow it more time, run it in the background, or split the work into smaller steps",
    }
}

fn failure_banner(tool_name: &str, status: &CommandStatus) -> String {
    match status {
        CommandStatus::Exit(code) => format!(
            "[Command exited with code {code}. Read the output below to find the cause, fix it, then run a corrected command. {LOOP_GUARD_NOTE} If the cause is unclear, ask the user.]"
        ),
        CommandStatus::TimedOut => format!(
            "[Command timed out and its whole process tree was killed. Do not repeat it unchanged: {}. If it is waiting for interactive input, rerun it with non-interactive flags. {LOOP_GUARD_NOTE}]",
            timeout_guidance(tool_name)
        ),
        CommandStatus::Killed => format!(
            "[Command was killed before it finished (see the last line). Check the output below for the reason (for example the system running out of memory), then decide whether to rerun it differently. {LOOP_GUARD_NOTE}]"
        ),
    }
}

fn command_failure(tool_name: &str, result: ToolResult) -> NormalizedToolOutcome {
    let body = result.output.trim_end();
    let status_line = body.lines().last().unwrap_or("");
    if let Some(status) = parse_status_line(status_line) {
        let banner = failure_banner(tool_name, &status);
        return NormalizedToolOutcome {
            output: format!("{banner}\n\n{body}"),
            success: false,
            error_reason: Some(
                result
                    .error
                    .filter(|e| !e.trim().is_empty())
                    .unwrap_or_else(|| status_line.trim().to_string()),
            ),
        };
    }

    if body.trim().is_empty() {
        let reason = result
            .error
            .filter(|e| !e.trim().is_empty())
            .unwrap_or_else(|| "command failed before producing any output".to_string());
        return NormalizedToolOutcome {
            output: format!("Error: {reason}"),
            success: false,
            error_reason: Some(reason),
        };
    }

    let stderr = result.error.as_deref().unwrap_or("").trim();
    let mut parts = vec![format!(
        "[Command failed. Inspect stdout/stderr below; if you have a concrete fix, apply it and run a corrected command. {LOOP_GUARD_NOTE} If the cause is unclear, ask the user.]"
    )];
    parts.push(format!("stdout:\n{}", body.trim()));
    if !stderr.is_empty() {
        parts.push(format!("stderr:\n{stderr}"));
    }
    let preview = if stderr.is_empty() {
        body.trim().to_string()
    } else {
        stderr.to_string()
    };
    NormalizedToolOutcome {
        output: parts.join("\n\n"),
        success: false,
        error_reason: Some(preview),
    }
}
