// SPDX-License-Identifier: MIT
// Copyright (c) 2025-2026 SenWeaver
// Licensed under the MIT License.

use anyhow::{Context, Result, bail, ensure};
use base64::{Engine, engine::general_purpose::STANDARD};
use minisign_verify::{PublicKey, Signature};
use semver::Version;
use serde::Deserialize;
use std::io::{self, Write};
use std::path::Path;
use tempfile::TempPath;

const RELEASES_API: &str = "https://api.github.com/repos/senweaver/SenWork/releases";
const RELEASES_PAGE: &str = "https://github.com/senweaver/SenWork/releases";
const TAURI_CONFIG: &str = include_str!("../../desktop/src-tauri/tauri.conf.json");
const MAX_ARCHIVE_BYTES: usize = 256 * 1024 * 1024;
const MAX_BINARY_BYTES: u64 = 512 * 1024 * 1024;
const MAX_SIGNATURE_BYTES: usize = 16 * 1024;
const MAX_METADATA_BYTES: u64 = 8 * 1024;

#[derive(Deserialize)]
struct Release {
    tag_name: String,
    assets: Vec<Asset>,
}

#[derive(Deserialize)]
struct Asset {
    name: String,
}

#[derive(Deserialize)]
struct PackageMetadata {
    version: String,
    target: String,
}

pub async fn run(target_version: Option<&str>, check_only: bool, force: bool) -> Result<()> {
    let current = Version::parse(env!("CARGO_PKG_VERSION"))?;
    let requested = target_version.map(parse_version).transpose()?;
    let client = reqwest::Client::builder()
        .user_agent(format!("senwork/{current}"))
        .https_only(true)
        .timeout(std::time::Duration::from_secs(15))
        .build()?;
    let url = match &requested {
        Some(version) => format!("{RELEASES_API}/tags/v{version}"),
        None => format!("{RELEASES_API}/latest"),
    };
    let release: Release = client
        .get(url)
        .send()
        .await
        .context("failed to reach GitHub releases API")?
        .error_for_status()?
        .json()
        .await
        .context("invalid GitHub release metadata")?;
    let latest = parse_version(&release.tag_name)?;
    ensure!(release.tag_name == format!("v{latest}"), "unexpected release tag");
    if let Some(requested) = requested {
        ensure!(latest == requested, "GitHub returned a different release than requested");
    }
    if !latest.cmp_precedence(&current).is_gt() {
        println!("Installed v{current} is already at least as new as v{latest}.");
        return Ok(());
    }
    println!("Update available: v{current} -> v{latest}");
    if check_only {
        return Ok(());
    }

    let release_page = format!("{RELEASES_PAGE}/tag/{}", release.tag_name);
    let target = archive_target()
        .with_context(|| format!("no CLI auto-update for this platform; see {release_page}"))?;
    let archive_name = format!("senwork-cli-{}-{target}.tar.gz", release.tag_name);
    let sig_name = format!("{archive_name}.sig");
    ensure!(
        [&archive_name, &sig_name].into_iter().all(|name| {
            release.assets.iter().filter(|asset| asset.name == name.as_str()).count() == 1
        }),
        "no matching signed CLI update; update manually from {release_page}"
    );
    if !force && !confirm_update()? {
        println!("Update cancelled. Re-run with --force to skip this prompt.");
        return Ok(());
    }

    let current_exe = std::env::current_exe()
        .context("cannot determine current executable path")?
        .canonicalize()
        .context("cannot resolve current executable path")?;
    let download_base = format!("{RELEASES_PAGE}/download/{}", release.tag_name);
    let signature = download(&client, &format!("{download_base}/{sig_name}"), MAX_SIGNATURE_BYTES).await?;
    let archive = download(&client, &format!("{download_base}/{archive_name}"), MAX_ARCHIVE_BYTES).await?;
    let result = tokio::task::spawn_blocking(move || -> Result<()> {
        verify_archive(&archive, &signature)?;
        let staged = stage_executable(&archive, &current_exe, &latest, target)?;
        validate_executable(&staged, &latest)?;
        replace_executable(staged, &current_exe)?;
        println!("Successfully updated to v{latest}.");
        Ok(())
    })
    .await
    .context("CLI update worker failed")?;
    result.with_context(|| format!("could not install the CLI update; see {release_page}"))
}

fn parse_version(value: &str) -> Result<Version> {
    Version::parse(value.strip_prefix('v').unwrap_or(value))
        .with_context(|| format!("invalid release version: {value}"))
}

fn archive_target() -> Option<&'static str> {
    match (std::env::consts::OS, std::env::consts::ARCH) {
        ("windows", "x86_64") if cfg!(target_env = "msvc") => Some("windows-x86_64"),
        ("linux", "x86_64") if cfg!(target_env = "gnu") => Some("linux-x86_64"),
        ("macos", "aarch64" | "x86_64") => Some("macos-universal"),
        _ => None,
    }
}

fn confirm_update() -> Result<bool> {
    print!("Install the signed update and replace the current executable? [y/N] ");
    io::stdout().flush()?;
    let mut answer = String::new();
    io::stdin().read_line(&mut answer)?;
    Ok(matches!(answer.trim().to_ascii_lowercase().as_str(), "y" | "yes"))
}

async fn download(client: &reqwest::Client, url: &str, limit: usize) -> Result<Vec<u8>> {
    let mut response = client
        .get(url)
        .timeout(std::time::Duration::from_secs(300))
        .send()
        .await
        .context("failed to download update asset")?
        .error_for_status()?;
    ensure!(response.content_length().is_none_or(|size| size <= limit as u64), "update asset is too large");
    let mut bytes = Vec::new();
    while let Some(chunk) = response.chunk().await? {
        ensure!(chunk.len() <= limit - bytes.len(), "update asset is too large");
        bytes.extend_from_slice(&chunk);
    }
    ensure!(!bytes.is_empty(), "update asset is empty");
    Ok(bytes)
}

fn verify_archive(archive: &[u8], signature: &[u8]) -> Result<()> {
    let config: serde_json::Value = serde_json::from_str(TAURI_CONFIG)?;
    let encoded_key = config["plugins"]["updater"]["pubkey"]
        .as_str()
        .context("missing configured update public key")?;
    let key = STANDARD.decode(encoded_key.trim())?;
    let key = PublicKey::decode(std::str::from_utf8(&key)?)?;
    let signature = STANDARD.decode(std::str::from_utf8(signature)?.trim())?;
    let signature = Signature::decode(std::str::from_utf8(&signature)?)?;
    key.verify(archive, &signature, true)
        .context("CLI archive signature verification failed")
}

fn stage_executable(bytes: &[u8], current: &Path, version: &Version, target: &str) -> Result<TempPath> {
    let name = if cfg!(windows) { "senwork.exe" } else { "senwork" };
    let directory = current.parent().context("cannot determine the installation directory")?;
    let mut staged = tempfile::Builder::new()
        .prefix(".senwork-update-")
        .suffix(if cfg!(windows) { ".exe" } else { "" })
        .tempfile_in(directory)
        .context("cannot stage an executable in the installation directory")?;
    let mut archive = tar::Archive::new(flate2::read::GzDecoder::new(bytes));
    let mut metadata = None;
    let mut has_binary = false;
    for entry in archive.entries()? {
        let mut entry = entry?;
        ensure!(entry.header().entry_type().is_file(), "unexpected archive entry type");
        let path = entry.path()?;
        if path.as_os_str() == "cli-update.json" {
            ensure!(metadata.is_none() && entry.size() <= MAX_METADATA_BYTES, "invalid CLI package metadata entry");
            metadata = Some(serde_json::from_reader::<_, PackageMetadata>(&mut entry)?);
        } else if path.as_os_str() == name {
            ensure!(!has_binary && (1..=MAX_BINARY_BYTES).contains(&entry.size()), "invalid CLI executable entry");
            let size = entry.size();
            ensure!(io::copy(&mut entry, staged.as_file_mut())? == size, "truncated executable entry");
            has_binary = true;
        } else {
            bail!("unexpected CLI archive entry: {}", path.display());
        }
    }
    let metadata = metadata.context("signed CLI archive has no version metadata")?;
    ensure!(metadata.version == version.to_string() && metadata.target == target, "signed CLI archive does not match the selected version and platform");
    ensure!(has_binary, "signed CLI archive has no executable");
    #[cfg(unix)]
    {
        use std::os::unix::fs::PermissionsExt;
        let mode = current.metadata()?.permissions().mode() & 0o777;
        staged.as_file().set_permissions(std::fs::Permissions::from_mode(mode))?;
    }
    staged.as_file().sync_all()?;
    Ok(staged.into_temp_path())
}

fn validate_executable(staged: &Path, version: &Version) -> Result<()> {
    let output = crate::util::hidden_sync_command(staged)
        .arg("--version")
        .current_dir(staged.parent().context("staged executable has no parent directory")?)
        .output()
        .context("cannot execute the signed update for a version check")?;
    ensure!(output.status.success(), "updated CLI failed to report its version");
    let reported = std::str::from_utf8(&output.stdout)?.trim();
    ensure!(reported == format!("senwork {version}"), "signed CLI reported unexpected version: {reported}");
    Ok(())
}

#[cfg(not(windows))]
fn replace_executable(staged: TempPath, current: &Path) -> Result<()> {
    staged.persist(current).context("cannot replace the CLI executable")
}

#[cfg(windows)]
fn replace_executable(staged: TempPath, current: &Path) -> Result<()> {
    let parent = current.parent().context("cannot determine the installation directory")?;
    let backup = tempfile::Builder::new().prefix(".senwork-backup-").tempdir_in(parent)?;
    let old = backup.path().join("senwork.exe");
    std::fs::rename(current, &old).context("cannot move the running executable aside")?;
    if let Err(err) = staged.persist_noclobber(current) {
        if let Err(rollback) = std::fs::rename(&old, current) {
            let retained = backup.keep();
            bail!("replacement failed: {err}; rollback failed: {rollback}; previous executable retained at {}", retained.join("senwork.exe").display());
        }
        return Err(err).context("cannot install the new CLI; the previous executable was restored");
    }
    if std::fs::remove_file(&old).is_err() {
        let retained = backup.keep();
        eprintln!("The previous executable can be removed after this process exits: {}", retained.join("senwork.exe").display());
    }
    Ok(())
}
