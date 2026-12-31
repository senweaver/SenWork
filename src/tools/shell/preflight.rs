// SPDX-License-Identifier: MIT
// Copyright (c) 2025-2026 SenWeaver
// Licensed under the MIT License.

use super::session_state::ShellDialect;
use crate::security::SecurityPolicy;
use crate::tools::traits::ToolResult;
use std::path::{Path, PathBuf};

pub struct ShellPreflight {
    pub resource_guard: Option<crate::session::resource_lock::ResourceGuard>,
    pub workspace_guard: Option<crate::session::resource_lock::ResourceGuard>,
    pub write_guards: Option<Vec<crate::session::resource_lock::ResourceGuard>>,
}

impl ShellPreflight {
    pub fn guarded_write_paths(&self) -> Vec<PathBuf> {
        let Some(guards) = &self.write_guards else {
            return Vec::new();
        };
        guards
            .iter()
            .filter_map(|guard| match guard.kind() {
                crate::session::resource_lock::ResourceKind::FileWrite { path } => {
                    Some(path.clone())
                }
                _ => None,
            })
            .collect()
    }

    pub fn record_guarded_writes(&self) {
        for path in self.guarded_write_paths() {
            if path.is_file() {
                crate::session::record_write_for_current_session(&path);
            }
        }
    }

    pub fn release_exclusive(&mut self) {
        self.workspace_guard = None;
        self.resource_guard = None;
    }
}

fn deny(error: String) -> ToolResult {
    ToolResult {
        success: false,
        output: String::new(),
        error: Some(error),
    }
}

fn resolve_target(target: &str, cwd: &Path) -> PathBuf {
    let candidate = Path::new(target);
    if candidate.is_absolute() {
        candidate.to_path_buf()
    } else {
        cwd.join(candidate)
    }
}

pub(crate) async fn acquire_shell_execution_clearance(
    security: &SecurityPolicy,
    command: &str,
    dialect: ShellDialect,
    cwd: &Path,
) -> Result<ShellPreflight, ToolResult> {
    let approved = crate::agent::loop_::current_tool_runtime_approved();

    if security.is_rate_limited() {
        return Err(deny(
            "Rate limit exceeded: too many actions in the last hour".into(),
        ));
    }

    let verdict = match dialect {
        ShellDialect::PowerShell => security.validate_powershell_execution(command, approved, cwd),
        ShellDialect::Cmd | ShellDialect::Posix => {
            security.validate_command_execution(command, approved)
        }
    };
    let risk_level = match verdict {
        Ok(risk) => risk,
        Err(reason) => {
            crate::security::record_command_execution(
                "agent", command, "denied", approved, false, false, 0,
            );
            return Err(deny(reason));
        }
    };

    let forbidden = match dialect {
        ShellDialect::PowerShell => security.forbidden_path_argument_powershell(command, cwd),
        ShellDialect::Cmd | ShellDialect::Posix => {
            security.forbidden_path_argument_in(command, cwd)
        }
    };
    if let Some(path) = forbidden {
        return Err(deny(format!(
            "Path blocked by security policy: {path}. Only paths inside the workspace or [autonomy].allowed_roots may be referenced, and forbidden paths are never accessible."
        )));
    }

    let write_targets = match dialect {
        ShellDialect::PowerShell => security.powershell_write_targets(command),
        ShellDialect::Cmd | ShellDialect::Posix => {
            super::core::extract_shell_write_targets(command, dialect)
        }
    };
    if let Some(reason) = super::core::validate_shell_write_targets(&write_targets, cwd) {
        return Err(deny(reason));
    }

    if !security.record_action() {
        return Err(deny("Rate limit exceeded: action budget exhausted".into()));
    }

    crate::security::record_command_execution(
        "agent",
        command,
        risk_level.as_str(),
        approved,
        true,
        true,
        0,
    );

    let resource_guard = match crate::session::acquire_shell_for_current_session().await {
        Some(Ok(g)) => Some(g),
        Some(Err(e)) => return Err(deny(format!("{e}"))),
        None => None,
    };

    let workspace_guard = if super::core::workspace_build_lock_enabled()
        && super::core::command_is_build_like(command)
    {
        match crate::session::acquire_workspace_exclusive_for_current_session().await {
            Some(Ok(g)) => Some(g),
            Some(Err(e)) => return Err(deny(format!("{e}"))),
            None => None,
        }
    } else {
        None
    };

    let write_guards = {
        let paths: Vec<PathBuf> = write_targets
            .iter()
            .map(|target| resolve_target(target, cwd))
            .collect();
        if paths.is_empty() {
            None
        } else {
            match crate::session::acquire_many_file_write_guards(paths).await {
                Ok(guards) => guards,
                Err(e) => return Err(deny(format!("{e}"))),
            }
        }
    };

    Ok(ShellPreflight {
        resource_guard,
        workspace_guard,
        write_guards,
    })
}
