// SPDX-License-Identifier: MIT
// Copyright (c) 2025-2026 SenWeaver
// Licensed under the MIT License.
use super::traits::RuntimeAdapter;
use std::path::{Path, PathBuf};

pub struct NativeRuntime;

impl NativeRuntime {
    pub fn new() -> Self {
        Self
    }
}

impl RuntimeAdapter for NativeRuntime {
    fn name(&self) -> &str {
        "native"
    }

    fn has_shell_access(&self) -> bool {
        true
    }

    fn has_filesystem_access(&self) -> bool {
        true
    }

    fn storage_path(&self) -> PathBuf {
        crate::config::schema::resolved_sen_dir_sync()
    }

    fn supports_long_running(&self) -> bool {
        true
    }

    fn build_shell_command(
        &self,
        command: &str,
        workspace_dir: &Path,
    ) -> anyhow::Result<tokio::process::Command> {
        #[cfg(not(target_os = "windows"))]
        {
            let mut process = crate::util::hidden_async_command("sh");
            process.arg("-c").arg(command).current_dir(workspace_dir);
            Ok(process)
        }

        #[cfg(target_os = "windows")]
        {
            use std::os::windows::process::CommandExt;
            let mut std_cmd = crate::util::hidden_sync_command("cmd.exe");
            std_cmd
                .raw_arg("/S")
                .raw_arg("/C")
                .raw_arg(format!("\"{command}\""))
                .current_dir(workspace_dir);
            Ok(tokio::process::Command::from(std_cmd))
        }
    }
}
