// SPDX-License-Identifier: MIT
// Copyright (c) 2025-2026 SenWeaver
// Licensed under the MIT License.

use std::io::Write;
use std::path::PathBuf;

pub fn load_env() {
    let candidates = [
        crate::util::get_runtime_var_os("SENWORK_WORKSPACE")
            .map(PathBuf::from)
            .filter(|p| p.is_absolute())
            .map(|p| p.join(".env")),
        std::env::current_dir().ok().map(|p| p.join(".env")),
        std::env::current_exe()
            .ok()
            .and_then(|p| p.parent().map(|d| d.join(".env"))),
    ]
    .into_iter()
    .flatten()
    .filter(|p| p.is_file());

    for path in candidates {
        if dotenvy::from_path(&path).is_ok() {
            tracing::debug!(path = %path.display(), "Loaded env file");
        }
    }
}

pub fn parse_temperature(s: &str) -> std::result::Result<f64, String> {
    let t: f64 = s
        .parse()
        .map_err(|e: std::num::ParseFloatError| format!("{e}"))?;
    crate::config::schema::validate_temperature(t)
}

pub fn print_no_command_help() -> anyhow::Result<()> {
    println!("SenWork  -  AI Code Editor\n");
    println!("Usage:");
    println!("  senwork                          Start interactive session");
    println!("  senwork \"explain this code\"      Start with initial prompt");
    println!("  senwork -p \"summarize\"           One-shot print mode");
    println!("  senwork -c                       Continue last conversation");
    println!("  senwork onboard                  First-time setup");
    println!("  senwork --help                   Show all commands");
    println!();
    println!("Run `senwork onboard` if this is your first time.");

    #[cfg(windows)]
    pause_after_no_command_help();

    Ok(())
}

#[cfg(windows)]
fn pause_after_no_command_help() {
    println!();
    print!("Press Enter to exit...");
    let _ = std::io::stdout().flush();
    let mut line = String::new();
    let _ = std::io::stdin().read_line(&mut line);
}

#[cfg(not(windows))]
fn _keep_write_trait_imported(_w: &mut dyn Write) {}
