// SPDX-License-Identifier: MIT
// Copyright (c) 2025-2026 SenWeaver
// Licensed under the MIT License.
use super::traits::{Tool, ToolResult};
use async_trait::async_trait;
use parking_lot::RwLock;
use serde_json::json;
use std::path::{Path, PathBuf};
use std::sync::Arc;

use crate::services::lsp::{DiagnosticSeverity, LspDiagnostic};

pub struct DiagnosticsTool {
    workspace_root: Arc<RwLock<PathBuf>>,
}

impl DiagnosticsTool {
    pub fn new(workspace_root: Arc<RwLock<PathBuf>>) -> Self {
        Self { workspace_root }
    }

    async fn try_cached_lsp_diagnostics(&self, path: Option<&str>) -> Option<String> {
        let services = crate::services::try_get_services()?;
        let workspace = self.workspace_root.read().clone();
        let all = services.lsp.get_all_diagnostics().await;
        if all.is_empty() {
            return None;
        }

        let filter_abs: Option<PathBuf> = path.map(|p| {
            let pb = PathBuf::from(p);
            if pb.is_absolute() {
                pb
            } else {
                workspace.join(p)
            }
        });

        let mut formatted: Vec<String> = Vec::new();
        let mut entries: Vec<(&PathBuf, &Vec<LspDiagnostic>)> = all.iter().collect();
        entries.sort_by(|a, b| a.0.cmp(b.0));

        for (file, diags) in entries {
            if let Some(filter) = filter_abs.as_ref() {
                if !paths_equivalent(file, filter) {
                    continue;
                }
            }
            for diag in diags {
                formatted.push(format_lsp_diagnostic(file, &workspace, diag));
            }
        }

        if formatted.is_empty() {

            return None;
        }

        let joined = formatted.join("\n");
        if joined.len() > 32_768 {
            Some(format!(
                "{}\n\n... truncated ({} bytes total)",
                crate::util::truncate_str_bytes(&joined, 32_768),
                joined.len()
            ))
        } else {
            Some(joined)
        }
    }

    async fn run_check(&self, path: Option<&str>) -> anyhow::Result<String> {
        let workspace = self.workspace_root.read().clone();

        let (program, args, filter_by_path): (&str, Vec<String>, bool) =
            if workspace.join("Cargo.toml").exists() {
                (
                    "cargo",
                    vec!["check".to_string(), "--message-format=short".to_string()],
                    true,
                )
            } else if workspace.join("package.json").exists() {
                if workspace.join("node_modules/.bin/tsc").exists()
                    || workspace.join("tsconfig.json").exists()
                {
                    (
                        "npx",
                        ["--no-install", "tsc", "--noEmit", "--pretty", "false"]
                            .map(String::from)
                            .to_vec(),
                        true,
                    )
                } else {
                    (
                        "npx",
                        vec![
                            "--no-install".to_string(),
                            "eslint".to_string(),
                            "--format".to_string(),
                            "compact".to_string(),
                            "--".to_string(),
                            path.unwrap_or(".").to_string(),
                        ],
                        false,
                    )
                }
            } else if workspace.join("pyproject.toml").exists()
                || workspace.join("setup.py").exists()
            {
                let Some(file) = path else {
                    return Ok(
                        "Python syntax diagnostics check one file at a time: pass `path` with the file to check."
                            .to_string(),
                    );
                };
                (
                    "python",
                    vec![
                        "-c".to_string(),
                        PYTHON_SYNTAX_CHECK.to_string(),
                        file.to_string(),
                    ],
                    false,
                )
            } else if workspace.join("go.mod").exists() {
                ("go", vec!["vet".to_string(), "./...".to_string()], true)
            } else {
                return Ok(
                    "No recognized project type found. Supported: Cargo.toml (Rust), \
                        package.json (JS/TS), pyproject.toml (Python), go.mod (Go)."
                        .to_string(),
                );
            };
        let tool_label = program;

        let mut command = crate::util::hidden_async_command(crate::util::resolve_program(program));
        command
            .args(&args)
            .current_dir(&workspace)
            .kill_on_drop(true)
            .stdin(std::process::Stdio::null())
            .stdout(std::process::Stdio::piped())
            .stderr(std::process::Stdio::piped());

        let output = tokio::time::timeout(
            std::time::Duration::from_secs(CHECK_TIMEOUT_SECS),
            command.output(),
        )
        .await
        .map_err(|_| {
            anyhow::anyhow!("{tool_label} timed out after {CHECK_TIMEOUT_SECS} seconds")
        })?
        .map_err(|e| anyhow::anyhow!("failed to run {tool_label}: {e}"))?;

        let stdout = crate::util::decode_subprocess_bytes(&output.stdout);
        let stderr = crate::util::decode_subprocess_bytes(&output.stderr);
        let combined = if stdout.is_empty() {
            stderr
        } else if stderr.is_empty() {
            stdout
        } else {
            format!("{stdout}\n{stderr}")
        };

        if filter_by_path {
            if let Some(requested) = path {
                let needle = diagnostic_path_needle(&workspace, requested);
                let filtered: Vec<&str> = combined
                    .lines()
                    .filter(|line| line.replace('\\', "/").contains(&needle))
                    .collect();
                if filtered.is_empty() {
                    return Ok(format!("No diagnostics found for {requested}"));
                }
                return Ok(clip_diagnostics(filtered.join("\n")));
            }
        }

        if combined.trim().is_empty() {
            Ok("No diagnostics found; the project checks cleanly.".to_string())
        } else {
            Ok(clip_diagnostics(combined))
        }
    }
}

const CHECK_TIMEOUT_SECS: u64 = 180;

const MAX_DIAGNOSTICS_BYTES: usize = 32_768;

const PYTHON_SYNTAX_CHECK: &str = r#"import ast, sys
path = sys.argv[1]
try:
    with open(path, 'rb') as handle:
        ast.parse(handle.read(), path)
except SyntaxError as err:
    print(f'{path}:{err.lineno or 1}:{err.offset or 1}: error: {err.msg}')
    sys.exit(1)
"#;

fn clip_diagnostics(text: String) -> String {
    if text.len() <= MAX_DIAGNOSTICS_BYTES {
        return text;
    }
    format!(
        "{}\n\n... truncated ({} bytes total)",
        crate::util::truncate_str_bytes(&text, MAX_DIAGNOSTICS_BYTES),
        text.len()
    )
}

fn diagnostic_path_needle(workspace: &Path, requested: &str) -> String {
    let candidate = Path::new(requested);
    let relative = crate::util::path_relative_to(candidate, workspace)
        .unwrap_or_else(|| candidate.to_path_buf());
    relative
        .to_string_lossy()
        .replace('\\', "/")
        .trim_start_matches("./")
        .to_string()
}

#[async_trait]
impl Tool for DiagnosticsTool {
    fn name(&self) -> &str {
        "diagnostics"
    }

    fn effect(&self) -> crate::tools::ToolEffect {
        crate::tools::ToolEffect::ReadOnly
    }

    fn description(&self) -> &str {
        "Query project diagnostics (errors, warnings) by running the project's \
         type checker or linter. Supports Rust (cargo check), TypeScript (tsc, or eslint \
         when the project has no tsconfig), Python (syntax check of one file), and Go (go vet). \
         Returns file:line:severity format."
    }

    fn parameters_schema(&self) -> serde_json::Value {
        json!({
            "type": "object",
            "properties": {
                "path": {
                    "type": "string",
                    "description": "Optional file path: limits the diagnostics to that file (required for Python projects)"
                }
            },
            "required": []
        })
    }

    fn timeout_secs(&self) -> Option<u64> {
        Some(CHECK_TIMEOUT_SECS + 20)
    }

    async fn execute(&self, args: serde_json::Value) -> anyhow::Result<ToolResult> {
        let path = args
            .get("path")
            .and_then(|v| v.as_str())
            .map(str::trim)
            .filter(|p| !p.is_empty());
        if path.is_some_and(|p| p.starts_with('-')) {
            return Ok(ToolResult {
                success: false,
                output: String::new(),
                error: Some("`path` must be a file path, not a command-line option.".to_string()),
            });
        }

        if let Some(cached) = self.try_cached_lsp_diagnostics(path).await {
            return Ok(ToolResult {
                success: true,
                output: cached,
                error: None,
            });
        }

        match self.run_check(path).await {
            Ok(output) => Ok(ToolResult {
                success: true,
                output,
                error: None,
            }),
            Err(e) => Ok(ToolResult {
                success: false,
                output: String::new(),
                error: Some(format!("Diagnostics check failed: {e}")),
            }),
        }
    }
}

fn paths_equivalent(a: &Path, b: &Path) -> bool {
    if a == b {
        return true;
    }
    match (a.canonicalize(), b.canonicalize()) {
        (Ok(ca), Ok(cb)) => ca == cb,
        _ => a.file_name() == b.file_name() && a == b,
    }
}

fn format_lsp_diagnostic(file: &Path, workspace: &Path, diag: &LspDiagnostic) -> String {
    let display_path = crate::util::path_relative_to(file, workspace)
        .unwrap_or_else(|| file.to_path_buf());
    let display = display_path.display();
    let line = diag.range.start_line + 1;
    let col = diag.range.start_character + 1;
    let severity = match diag.severity {
        DiagnosticSeverity::Error => "error",
        DiagnosticSeverity::Warning => "warning",
        DiagnosticSeverity::Information => "info",
        DiagnosticSeverity::Hint => "hint",
    };
    let mut suffix = String::new();
    if let Some(code) = diag.code.as_ref() {
        suffix.push_str(&format!(" [{code}]"));
    }
    if let Some(source) = diag.source.as_ref() {
        suffix.push_str(&format!(" ({source})"));
    }
    format!(
        "{display}:{line}:{col}: {severity}: {message}{suffix}",
        message = diag.message
    )
}
