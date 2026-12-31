use super::{package::regular, storage, Package};
use anyhow::{ensure, Context, Result};
use flate2::{bufread::GzDecoder, write::GzEncoder, Compression};
use sha2::{Digest, Sha256};
use std::{
    collections::{BTreeMap, HashSet},
    fs,
    io::{self, BufRead, BufReader, Read},
    path::{Path, PathBuf},
};

const MAX_BYTES: u64 = 512 * 1024 * 1024;
const MAX_ENTRIES: usize = 32_768;
const CHECKSUM: &str = ".bundle-sha256";

pub(super) fn validate_part(part: &str) -> Result<()> {
    let lower = part.to_lowercase();
    let stem = lower.split('.').next().unwrap_or_default().trim_end();
    ensure!(
        !part.is_empty()
            && part.len() <= 255
            && !part.ends_with([' ', '.'])
            && !part.contains(['/', '\\', ':', '<', '>', '"', '|', '?', '*'])
            && !part.chars().any(char::is_control)
            && !matches!(stem, "con" | "prn" | "aux" | "nul" | "conin$" | "conout$")
            && !stem
                .strip_prefix("com")
                .or_else(|| stem.strip_prefix("lpt"))
                .is_some_and(|s| s.chars().count() == 1
                    && s.contains(|c: char| c.is_ascii_digit() || "¹²³".contains(c))),
        "非法组合包路径分量: {part}"
    );
    Ok(())
}

fn excluded(part: &str) -> bool {
    let name = part.to_lowercase();
    matches!(
        name.as_str(),
        ".git"
            | ".hg"
            | ".svn"
            | ".npmrc"
            | ".yarnrc"
            | ".yarnrc.yml"
            | ".netrc"
            | "_netrc"
            | ".pypirc"
            | ".ssh"
            | ".aws"
            | ".azure"
            | ".gnupg"
            | ".docker"
            | ".git-credentials"
            | ".env"
            | "credentials"
            | "secrets"
            | "id_rsa"
            | "id_dsa"
            | "id_ed25519"
            | "id_ecdsa"
    ) || [
        ".env.",
        "credentials.",
        "secrets.",
        "service-account.",
        "auth.json",
        "tokens.json",
    ]
    .iter()
    .any(|p| name.starts_with(p))
        || [".pem", ".key", ".p12", ".pfx", ".jks", ".kdbx", ".env"]
            .iter()
            .any(|p| name.ends_with(p))
}

pub(super) fn files(root: &Path, filter: bool) -> Result<BTreeMap<String, fs::Metadata>> {
    let mut pending = vec![String::new()];
    let mut seen = HashSet::new();
    let mut result = BTreeMap::new();
    let mut remaining = MAX_BYTES;
    while let Some(prefix) = pending.pop() {
        let dir = root.join(&prefix);
        ensure!(regular(&dir)?.is_dir(), "无效包目录");
        for entry in fs::read_dir(dir)? {
            let entry = entry?;
            let part = entry
                .file_name()
                .into_string()
                .map_err(|_| anyhow::anyhow!("路径必须为 UTF-8"))?;
            validate_part(&part)?;
            let name = format!("{prefix}{part}");
            ensure!(
                name.len() <= 1024
                    && name.split('/').count() <= 48
                    && seen.insert(name.to_lowercase())
                    && seen.len() <= MAX_ENTRIES,
                "包路径重复或超限: {name}"
            );
            if excluded(&part) {
                ensure!(filter, "包中存在敏感文件: {name}");
                continue;
            }
            ensure!(!name.eq_ignore_ascii_case(CHECKSUM), "保留的文件名称");
            let meta = regular(&entry.path())?;
            if meta.is_dir() {
                pending.push(format!("{name}/"));
            } else {
                remaining = remaining
                    .checked_sub(meta.len())
                    .context("组合包超过 512 MiB")?;
                result.insert(name, meta);
            }
        }
    }
    Ok(result)
}

fn digest(name: &str, size: u64, input: &mut impl Read, hash: &mut Sha256) -> Result<()> {
    hash.update((name.len() as u64).to_be_bytes());
    hash.update(name.as_bytes());
    hash.update(size.to_be_bytes());
    ensure!(
        io::copy(&mut input.take(size + 1), hash)? == size,
        "包文件长度变化"
    );
    Ok(())
}

pub(super) fn integrity(dir: &Path) -> Result<String> {
    let mut hash = Sha256::new();
    for (name, meta) in files(dir, false)? {
        digest(
            &name,
            meta.len(),
            &mut fs::File::open(dir.join(&name))?,
            &mut hash,
        )?;
    }
    Ok(format!("{:x}", hash.finalize()))
}

pub(super) fn unpack(path: &Path, stage: &Path) -> Result<Option<String>> {
    if path.extension().and_then(|extension| extension.to_str()).is_some_and(|extension| extension.eq_ignore_ascii_case("zip")) {
        return unpack_zip(path, stage).map(Some);
    }
    let size = regular(path)?.len();
    ensure!(
        size > 0 && size <= MAX_BYTES + 8 * 1024 * 1024,
        "压缩包大小超限"
    );
    let mut source = BufReader::new(fs::File::open(path)?.take(size));
    let limit = (size * 250 + 1024 * 1024).min(MAX_BYTES + 64 * 1024 * 1024);
    let mut stream = GzDecoder::new(&mut source).take(limit + 1);
    let mut tar = tar::Archive::new(&mut stream);
    fs::create_dir(stage)?;
    let mut remaining = MAX_BYTES;
    let mut seen = HashSet::new();
    let mut directories = HashSet::new();
    let mut checksum = None;
    let mut prefixed = None;
    let mut tar_size = 0u64;
    for (index, item) in tar.entries()?.raw(true).enumerate() {
        ensure!(index < MAX_ENTRIES + 2, "归档条目数量超限");
        let mut entry = item?;
        let kind = entry.header().entry_type();
        ensure!(
            kind.is_file() || (kind.is_dir() && entry.size() == 0),
            "不允许链接、特殊文件或扩展头"
        );
        ensure!(entry.size() <= MAX_BYTES, "归档文件过大");
        tar_size += 512 + entry.size().div_ceil(512) * 512;
        let raw = entry.path_bytes();
        let raw = std::str::from_utf8(&raw)?;
        let name = raw.strip_prefix("./").unwrap_or(raw);
        if kind.is_dir() && (name.is_empty() || name == ".") {
            continue;
        }
        let name = if kind.is_dir() {
            name.strip_suffix('/').unwrap_or(name)
        } else {
            name
        };
        if kind.is_dir() && name == "package" {
            continue;
        }
        let wrapped = name.starts_with("package/");
        ensure!(
            *prefixed.get_or_insert(wrapped) == wrapped,
            "归档根目录不一致"
        );
        let name = name.strip_prefix("package/").unwrap_or(name);
        let parts: Vec<_> = name.split('/').collect();
        ensure!(
            parts.len() <= 48 && seen.insert(name.to_lowercase()),
            "归档路径重复或过深"
        );
        for part in &parts {
            validate_part(part)?;
        }
        if name == CHECKSUM {
            ensure!(kind.is_file() && entry.size() == 64, "无效包摘要");
            let mut value = String::new();
            entry.read_to_string(&mut value)?;
            checksum = Some(value);
            continue;
        }
        remaining = remaining
            .checked_sub(entry.size())
            .context("归档解压超过 512 MiB")?;
        if parts.iter().any(|part| excluded(part)) {
            continue;
        }
        let mut target = stage.to_owned();
        for part in &parts[..parts.len() - usize::from(kind.is_file())] {
            target.push(part);
            if directories.insert(target.clone()) {
                ensure!(directories.len() <= MAX_ENTRIES, "归档目录数量超限");
                storage::directory(&target)?;
            }
        }
        if kind.is_file() {
            let mut file = fs::File::create_new(stage.join(name))?;
            let expected = entry.size();
            ensure!(io::copy(&mut entry, &mut file)? == expected, "归档文件截断");
            #[cfg(unix)]
            {
                use std::os::unix::fs::PermissionsExt;
                file.set_permissions(fs::Permissions::from_mode(
                    0o600 | (entry.header().mode()? & 0o155),
                ))?;
            }
        }
    }
    let mut buffer = [0; 8192];
    loop {
        let n = stream.read(&mut buffer)?;
        if n == 0 {
            break;
        }
        ensure!(buffer[..n].iter().all(|b| *b == 0), "归档尾部存在额外数据");
    }
    let decoded = limit + 1 - stream.limit();
    ensure!(
        decoded >= tar_size + 1024 && decoded % 512 == 0,
        "归档结束标记不完整"
    );
    ensure!(
        stream.limit() > 0 && source.fill_buf()?.is_empty(),
        "解压超限或包含额外压缩流"
    );
    Ok(checksum)
}

fn unpack_zip(path: &Path, stage: &Path) -> Result<String> {
    use std::io::Read;
    let metadata = regular(path)?;
    ensure!(metadata.is_file() && metadata.len() > 0 && metadata.len() <= MAX_BYTES + 8 * 1024 * 1024, "ZIP 插件归档大小超限");
    let file = fs::File::open(path)?;
    let mut archive = zip::ZipArchive::new(file).context("ZIP 插件归档损坏")?;
    ensure!(archive.len() > 0 && archive.len() <= MAX_ENTRIES, "ZIP 插件条目数量无效");
    let raw_stage = stage.with_file_name(".zip-stage");
    if raw_stage.try_exists()? {
        fs::remove_dir_all(&raw_stage)?;
    }
    fs::create_dir(&raw_stage)?;
    let mut seen = HashSet::new();
    let mut remaining = MAX_BYTES;
    let mut checksum = None;
    for index in 0..archive.len() {
        let mut entry = archive.by_index(index)?;
        if let Some(mode) = entry.unix_mode() {
            ensure!(mode & 0o170000 != 0o120000, "ZIP 插件归档不允许符号链接");
        }
        let raw = entry.name().replace('\\', "/");
        if raw.is_empty() { continue; }
        let directory = entry.is_dir();
        let trimmed = raw.trim_end_matches('/');
        if trimmed.is_empty() { continue; }
        let parts: Vec<_> = trimmed.split('/').collect();
        ensure!(parts.len() <= 48 && parts.iter().all(|part| !part.is_empty() && *part != "." && *part != ".."), "ZIP 路径深度无效");
        for part in &parts { validate_part(part)?; }
        if directory { continue; }
        ensure!(seen.insert(trimmed.to_lowercase()), "ZIP 插件归档路径重复");
        remaining = remaining.checked_sub(entry.size()).context("ZIP 插件归档解压后超过 512 MiB")?;
        if parts.iter().any(|part| excluded(part)) { continue; }
        let target = raw_stage.join(trimmed);
        fs::create_dir_all(target.parent().context("ZIP 目标路径无效")?)?;
        let mut output = fs::File::create_new(&target)?;
        let expected = entry.size();
        ensure!(std::io::copy(&mut entry, &mut output)? == expected, "ZIP 插件文件截断");
        output.sync_all()?;
    }
    let root_manifest = raw_stage.join("package.json");
    if root_manifest.is_file() {
        if raw_stage.join(CHECKSUM).is_file() {
            let mut value = String::new();
            fs::File::open(raw_stage.join(CHECKSUM))?.read_to_string(&mut value)?;
            checksum = Some(value);
        }
        fs::rename(&raw_stage, stage)?;
    } else {
        let manifests = fs::read_dir(&raw_stage)?
            .filter_map(|entry| entry.ok())
            .filter(|entry| entry.path().is_dir() && entry.path().join("package.json").is_file())
            .collect::<Vec<_>>();
        ensure!(manifests.len() == 1, "ZIP 根目录必须包含 package.json，或只有一个插件根目录");
        let nested = manifests[0].path();
        let manifest_path = nested.join(CHECKSUM);
        if manifest_path.is_file() {
            let mut value = String::new();
            fs::File::open(manifest_path)?.read_to_string(&mut value)?;
            checksum = Some(value);
        }
        fs::rename(&nested, stage)?;
        fs::remove_dir_all(&raw_stage)?;
    }
    if let Some(expected) = checksum {
        ensure!(expected.len() == 64 && expected.eq_ignore_ascii_case(&integrity(stage)?), "ZIP 内置 SHA-256 与插件内容不匹配");
    }
    Ok(integrity(stage)?)
}

pub(super) fn export(root: &Path, dir: &Path, package: &Package, output: &Path) -> Result<PathBuf> {
    ensure!(regular(output)?.is_dir(), "请选择输出目录");
    let output = output.canonicalize()?;
    ensure!(
        !output.starts_with(root.canonicalize()?),
        "不能导出至组合包存储目录"
    );
    let name = format!("{}-{}.tgz", package.name.replace('/', "-"), package.version);
    validate_part(&name)?;
    let target = output.join(name);
    let mut temp = tempfile::NamedTempFile::new_in(&output)?;
    let mut builder = tar::Builder::new(GzEncoder::new(temp.as_file_mut(), Compression::default()));
    for (name, meta) in files(dir, false)? {
        let mut header = tar::Header::new_ustar();
        header.set_path(format!("package/{name}"))?;
        header.set_size(meta.len());
        #[cfg(unix)]
        {
            use std::os::unix::fs::PermissionsExt;
            header.set_mode(meta.permissions().mode() & 0o755);
        }
        #[cfg(not(unix))]
        header.set_mode(0o644);
        header.set_cksum();
        builder.append(&header, fs::File::open(dir.join(name))?.take(meta.len()))?;
    }
    let mut header = tar::Header::new_ustar();
    header.set_mode(0o644);
    header.set_size(64);
    builder.append_data(
        &mut header,
        format!("package/{CHECKSUM}"),
        package.integrity.as_bytes(),
    )?;
    builder.into_inner()?.finish()?.sync_all()?;
    let stage = root.join(".stage");
    ensure!(
        unpack(temp.path(), &stage)?.as_ref() == Some(&package.integrity)
            && integrity(&stage)? == package.integrity,
        "导出包回读校验失败"
    );
    temp.persist_noclobber(&target)
        .context("导出失败，请确认目标文件不存在")?;
    Ok(target)
}
