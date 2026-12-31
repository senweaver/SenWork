// SPDX-License-Identifier: MIT
// Copyright (c) 2025-2026 SenWeaver
// Licensed under the MIT License.
use super::traits::{Tool, ToolResult};
use crate::security::SecurityPolicy;
use crate::security::job_object::JobLimits;
use crate::security::traits::Sandbox;
use crate::tools::shell::core::{
    COMMAND_TIMEOUT_GRACE_SECS, ForegroundLaunch, MAX_COMMAND_TIMEOUT_SECS, ShellRun,
    clamp_timeout, collect_isolated_shell_env, launch_foreground, not_executed,
    prepare_isolated_command, resolve_working_dir,
};
use crate::tools::shell::session_state::{self, ShellDialect, StateProbe};
use async_trait::async_trait;
use serde_json::json;
use std::path::PathBuf;
use std::sync::Arc;
use std::time::{Duration, Instant};

const DEFAULT_TIMEOUT_SECS: u64 = 120;

const MAX_ENCODED_COMMAND_CHARS: usize = 30_000;

pub struct PowerShellTool {
    security: Arc<SecurityPolicy>,
    sandbox: Arc<dyn Sandbox>,
    job_limits: Option<JobLimits>,
}

impl PowerShellTool {
    pub fn new(security: Arc<SecurityPolicy>, sandbox: Arc<dyn Sandbox>) -> Self {
        let job_limits = if sandbox.name() == "windows-job-object" {
            Some(JobLimits::default())
        } else {
            None
        };
        Self {
            security,
            sandbox,
            job_limits,
        }
    }

    pub fn with_resource_limits(
        mut self,
        resources: &crate::config::schema::ResourceLimitsConfig,
    ) -> Self {
        self.job_limits = self
            .job_limits
            .map(|limits| limits.with_resource_overrides(resources));
        self
    }
}

struct ScriptFile {
    path: PathBuf,
}

impl Drop for ScriptFile {
    fn drop(&mut self) {
        let _ = std::fs::remove_file(&self.path);
    }
}

fn encode_script(script: &str) -> String {
    use base64::Engine as _;
    let utf16le: Vec<u8> = script
        .encode_utf16()
        .flat_map(|unit| unit.to_le_bytes())
        .collect();
    base64::engine::general_purpose::STANDARD.encode(utf16le)
}

const UTF8_OUTPUT_PRELUDE: &str = "$__senUtf8 = New-Object System.Text.UTF8Encoding $false; \
     try { [Console]::OutputEncoding = $__senUtf8 } catch {}; \
     try { [Console]::InputEncoding = $__senUtf8 } catch {}; \
     $OutputEncoding = $__senUtf8; Remove-Variable __senUtf8 -ErrorAction SilentlyContinue;";

fn powershell_invocation(script: &str) -> std::io::Result<(Vec<String>, Option<ScriptFile>)> {
    let mut args: Vec<String> = ["-NoLogo", "-NoProfile", "-NonInteractive"]
        .iter()
        .map(|s| s.to_string())
        .collect();
    if !session_state::powershell_requires_leading_position(script) {
        let encoded = encode_script(&format!("{UTF8_OUTPUT_PRELUDE}\n{script}"));
        if encoded.len() <= MAX_ENCODED_COMMAND_CHARS {
            args.push("-EncodedCommand".to_string());
            args.push(encoded);
            return Ok((args, None));
        }
    }
    let path =
        std::env::temp_dir().join(format!("sen-ps-{}.ps1", uuid::Uuid::new_v4().as_simple()));
    let mut bytes = vec![0xEF, 0xBB, 0xBF];
    bytes.extend_from_slice(script.as_bytes());
    std::fs::write(&path, bytes)?;
    let literal = path.to_string_lossy().replace('\'', "''");
    let loader = format!(
        "{UTF8_OUTPUT_PRELUDE}\nInvoke-Expression ([System.IO.File]::ReadAllText('{literal}', [System.Text.Encoding]::UTF8))"
    );
    args.push("-EncodedCommand".to_string());
    args.push(encode_script(&loader));
    Ok((args, Some(ScriptFile { path })))
}

#[async_trait]
impl Tool for PowerShellTool {
    fn name(&self) -> &str {
        "powershell"
    }

    fn description(&self) -> &str {
        concat!(
            "Execute a Windows PowerShell 5.1 script (`powershell.exe -NoProfile -NonInteractive`, output forced to UTF-8) ",
            "and return its stdout, a `stderr:` section, a `duration:` line and a final `exit code:` line (the exit code of the last native ",
            "program, 0 when the last statement succeeded, otherwise 1). Cmdlets, variables, pipelines and script blocks ",
            "are checked by a PowerShell-aware security policy: read-only cmdlets run freely; Copy-Item, Move-Item, ",
            "Rename-Item, New-Item and Stop-Process count as medium risk; Remove-Item, registry writes, Invoke-Expression, ",
            "web requests, Start-Process -Verb RunAs, Set-ExecutionPolicy, service control, Stop-/Restart-Computer and ",
            "nested -EncodedCommand count as high risk and are blocked unless the policy allows them (prefer the ",
            "`delete_path` tool for deletions); recursive deletion of drive roots, the home, system or workspace root ",
            "directories or `.git`, and disk formatting are never allowed. Native programs called from the script must be ",
            "on the command allowlist. The working directory and environment variables persist across calls in this chat ",
            "session (shared with the `shell` tool); pass `reset_session: true` to start fresh in the workspace root, or ",
            "`working_directory` to run one script elsewhere. stdin is closed. Default timeout 120s (`timeout_secs`, ",
            "max 1800); on timeout or cancellation the whole process tree is killed. Very long output keeps its beginning ",
            "and its end; the full output is archived and the truncation marker names the blob id to pass to ",
            "`tool_result_expand`. Scripts that must begin with `using`, `param(` or `#requires` are supported."
        )
    }

    fn parameters_schema(&self) -> serde_json::Value {
        json!({
            "type": "object",
            "properties": {
                "command": {
                    "type": "string",
                    "description": "The PowerShell command or script to execute (multi-line scripts are supported)"
                },
                "working_directory": {
                    "type": "string",
                    "description": "Run this script in the given directory (absolute, or relative to the workspace root) instead of the session working directory, without changing the session directory"
                },
                "timeout_secs": {
                    "type": "integer",
                    "description": format!(
                        "Timeout in seconds (default {DEFAULT_TIMEOUT_SECS}, max {MAX_COMMAND_TIMEOUT_SECS}). The whole process tree is killed when it elapses."
                    ),
                    "default": DEFAULT_TIMEOUT_SECS
                },
                "compact": {
                    "type": "boolean",
                    "description": "Enable token-saver output compaction. Defaults to true. Set false to receive the raw output (still subject to the 32KB per-stream cap that keeps the beginning and the end).",
                    "default": true
                },
                "reset_session": {
                    "type": "boolean",
                    "description": "Clear the persisted working directory and environment of this chat session before running, so the script starts in the workspace root with the default environment.",
                    "default": false
                }
            },
            "required": ["command"]
        })
    }

    fn effect(&self) -> crate::tools::ToolEffect {
        crate::tools::ToolEffect::ExecutesCommands
    }

    fn timeout_secs(&self) -> Option<u64> {
        Some(MAX_COMMAND_TIMEOUT_SECS + COMMAND_TIMEOUT_GRACE_SECS)
    }

    async fn execute(&self, args: serde_json::Value) -> anyhow::Result<ToolResult> {
        let call_started = Instant::now();
        if !self.security.can_act() {
            return Ok(not_executed("Action blocked: autonomy is read-only"));
        }

        let command = args
            .get("command")
            .and_then(|v| v.as_str())
            .ok_or_else(|| anyhow::anyhow!("Missing 'command' parameter"))?;

        if command.trim().is_empty() {
            return Ok(not_executed(
                "The 'command' parameter is empty. Provide the exact PowerShell command to run.",
            ));
        }

        let session_id = session_state::current_session_id();
        if args
            .get("reset_session")
            .and_then(|v| v.as_bool())
            .unwrap_or(false)
        {
            if let Some(sid) = session_id.as_deref() {
                session_state::remove_session_state(sid);
            }
        }
        let session = session_id.as_deref().map(session_state::load);

        let workspace = crate::util::strip_verbatim_prefix(self.security.workspace_dir());
        let explicit = args
            .get("working_directory")
            .or_else(|| args.get("working_dir"))
            .and_then(|v| v.as_str())
            .map(str::trim)
            .filter(|s| !s.is_empty());
        let location = match resolve_working_dir(
            &self.security,
            &workspace,
            explicit,
            session.as_ref().and_then(|s| s.cwd.as_deref()),
            "working_directory",
        )
        .await
        {
            Ok(loc) => loc,
            Err(reason) => return Ok(not_executed(reason)),
        };

        let preflight = match crate::tools::shell::preflight::acquire_shell_execution_clearance(
            &self.security,
            command,
            ShellDialect::PowerShell,
            &location.path,
        )
        .await
        {
            Ok(guards) => guards,
            Err(result) => return Ok(result),
        };

        let requested_secs = args.get("timeout_secs").and_then(|v| v.as_u64());
        let (timeout, timeout_note) = clamp_timeout(
            requested_secs.map(Duration::from_secs),
            Duration::from_secs(DEFAULT_TIMEOUT_SECS),
            Duration::from_secs(MAX_COMMAND_TIMEOUT_SECS),
            call_started,
            "timeout_secs",
            &requested_secs.map(|s| s.to_string()).unwrap_or_default(),
        );

        let probe = session_id.is_some().then(StateProbe::new);
        let script = match probe.as_ref() {
            Some(p) => p
                .wrap(ShellDialect::PowerShell, command)
                .unwrap_or_else(|| session_state::powershell_script(command, None)),
            None => session_state::powershell_script(command, None),
        };
        let (ps_args, script_file) = match powershell_invocation(&script) {
            Ok(pair) => pair,
            Err(e) => {
                return Ok(not_executed(format!(
                    "Failed to stage the PowerShell script in a temporary file: {e}"
                )));
            }
        };

        let base_env = collect_isolated_shell_env(&self.security);
        let mut cmd = crate::util::hidden_async_command("powershell");
        cmd.args(&ps_args);
        cmd.current_dir(&location.path);
        if let Err(e) = prepare_isolated_command(&mut cmd, self.sandbox.as_ref(), &base_env) {
            return Ok(not_executed(format!("Sandbox error: {e}")));
        }
        if let Some(state) = session.as_ref() {
            state.apply_to_command(&mut cmd);
        }

        let mut notes: Vec<String> = Vec::new();
        notes.extend(timeout_note);
        notes.extend(location.note.clone());
        let compact = args
            .get("compact")
            .and_then(|v| v.as_bool())
            .unwrap_or(true);

        let run = ShellRun {
            command,
            dialect: ShellDialect::PowerShell,
            location,
            workspace,
            session_id,
            session,
            base_env,
            notes,
            compact,
            timeout,
        };
        let result = launch_foreground(
            cmd,
            run,
            ForegroundLaunch {
                security: &self.security,
                job_limits: self.job_limits,
                preflight,
                block_until: None,
                probe,
                mirror_prefix: "ps",
            },
        )
        .await;
        drop(script_file);
        Ok(result)
    }
}
