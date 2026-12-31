use anyhow::{ensure, Context, Result};
use serde::{Deserialize, Serialize};
use serde_json::Value;
use std::{fs, io, path::Path};

#[derive(Clone, Deserialize, Serialize)]
pub(super) struct Package {
    pub name: String,
    pub version: String,
    #[serde(default)]
    pub description: String,
    #[serde(default)]
    pub integrity: String,
    #[serde(default)]
    pub pages: Vec<PluginPage>,
    #[serde(default)]
    pub native_only: bool,
    #[serde(default)]
    pub client_entry: Option<String>,
    #[serde(default)]
    pub client_inject: Vec<String>,
    #[serde(default)]
    pub client_external: Vec<String>,
}

#[derive(Clone, Deserialize, Serialize)]
pub(super) struct PluginPage {
    pub id: String,
    pub title: String,
    #[serde(default = "default_page_icon")]
    pub icon: String,
    pub entry: String,
}

fn default_page_icon() -> String {
    "extension".to_string()
}

fn valid_part(part: &str) -> bool {
    let stem = part
        .split('.')
        .next()
        .unwrap_or_default()
        .to_ascii_lowercase();
    !stem.is_empty()
        && !part.ends_with('.')
        && !matches!(stem.as_str(), "con" | "prn" | "aux" | "nul")
        && !(stem.len() == 4
            && (stem.starts_with("com") || stem.starts_with("lpt"))
            && stem.ends_with(|c: char| c.is_ascii_digit()))
        && part
            .bytes()
            .all(|c| c.is_ascii_alphanumeric() || b".-_".contains(&c))
}

impl Package {
    fn validate_name(name: &str) -> Result<()> {
        let valid = match name.strip_prefix('@') {
            Some(scoped) => scoped
                .split_once('/')
                .is_some_and(|(scope, id)| valid_part(scope) && valid_part(id)),
            None => valid_part(name),
        };
        ensure!(
            valid
                && name.len() <= 214
                && name == name.to_ascii_lowercase()
                && !matches!(
                    name,
                    "node_modules" | "__proto__" | "constructor" | "prototype"
                ),
            "非法组合包名称: {name}"
        );
        Ok(())
    }

    pub fn validate(&self) -> Result<()> {
        Self::validate_name(&self.name)?;
        ensure!(
            self.version.len() <= 128
                && valid_part(&self.version.replace('+', "-"))
                && self.version.starts_with(|c: char| c.is_ascii_digit()),
            "非法版本号: {}",
            self.version
        );
        Ok(())
    }

    pub fn read(dir: &Path, installing: bool) -> Result<Self> {
        let file = dir.join("package.json");
        let meta = regular(&file).with_context(|| format!("无法读取 {}", file.display()))?;
        ensure!(
            meta.is_file() && meta.len() <= 4 * 1024 * 1024,
            "无效的 package.json"
        );
        let manifest: Value = serde_json::from_slice(&fs::read(file)?)?;
        let mut package = Self::deserialize(&manifest)?;
        package.validate()?;
        let bundle = &manifest["dsh"]["bundle"];
        package.native_only = bundle.get("patch").is_none();
        if let Some(client) = manifest.get("dsh").and_then(|dsh| dsh.get("client")) {
            ensure!(client["platform"] == "web", "dsh.client.platform 仅支持 web");
            let raw_entry = manifest
                .get("exports")
                .and_then(Value::as_object)
                .and_then(|exports| exports.get("./client"))
                .and_then(|value| value.as_str().or_else(|| value.get("default").and_then(Value::as_str)))
                .unwrap_or("lib/client.js");
            let relative = raw_entry.strip_prefix("./").unwrap_or(raw_entry);
            ensure!(!relative.is_empty() && relative.len() <= 1024 && relative.split('/').count() <= 48, "非法 Client module 入口: {raw_entry}");
            let mut entry = dir.to_owned();
            for part in relative.split('/') {
                super::archive::validate_part(part)?;
                entry.push(part);
                regular(&entry).with_context(|| format!("Client module 入口不可用: {raw_entry}"))?;
            }
            let meta = regular(&entry)?;
            ensure!(meta.is_file() && meta.len() <= 8 * 1024 * 1024, "Client module 入口无效或过大");
            ensure!(relative.ends_with(".js") || relative.ends_with(".mjs"), "Client module 入口必须是 JavaScript bundle");
            package.client_entry = Some(relative.to_string());
            for (field, output) in [("inject", &mut package.client_inject), ("external", &mut package.client_external)] {
                if let Some(entries) = client.get(field) {
                    *output = Vec::<String>::deserialize(entries).with_context(|| format!("dsh.client.{field} 必须是字符串数组"))?;
                    ensure!(output.len() <= 128 && output.iter().all(|item| !item.is_empty() && item.len() <= 256), "dsh.client.{field} 条目无效");
                }
            }
        }
        if let Some(pages) = bundle.get("pages") {
            package.pages = Vec::<PluginPage>::deserialize(pages)
                .context("dsh.bundle.pages 必须是页面声明数组")?;
            ensure!(package.pages.len() <= 64, "插件页面数量超限");
            let mut page_ids = std::collections::HashSet::new();
            for page in &package.pages {
                ensure!(
                    !page.id.is_empty()
                        && page.id.len() <= 64
                        && page.id.bytes().all(|c| c.is_ascii_alphanumeric() || b"-_".contains(&c))
                        && page_ids.insert(page.id.clone()),
                    "插件页面 ID 无效或重复: {}",
                    page.id
                );
                ensure!(
                    !page.title.trim().is_empty() && page.title.len() <= 160,
                    "插件页面标题无效"
                );
                ensure!(
                    !page.icon.is_empty()
                        && page.icon.len() <= 64
                        && page.icon.bytes().all(|c| c.is_ascii_alphanumeric() || b"-_".contains(&c)),
                    "插件页面图标无效"
                );
                let relative = page.entry.strip_prefix("./").unwrap_or(&page.entry);
                ensure!(
                    !relative.is_empty()
                        && relative.len() <= 1024
                        && relative.split('/').count() <= 48,
                    "非法插件页面入口: {}",
                    page.entry
                );
                let mut path = dir.to_owned();
                for part in relative.split('/') {
                    super::archive::validate_part(part)?;
                    path.push(part);
                    regular(&path).with_context(|| format!("插件页面入口不可用: {}", page.entry))?;
                }
                ensure!(path.is_file(), "插件页面入口不是文件: {}", page.entry);
            }
        }
        let patches = match &bundle["patch"] {
            Value::String(s) => vec![s.clone()],
            Value::Array(_) => Vec::<String>::deserialize(&bundle["patch"])
                .context("dsh.bundle.patch 必须是字符串数组")?,
            Value::Null if !package.pages.is_empty() => Vec::new(),
            _ => anyhow::bail!("缺少有效的 dsh.bundle.patch"),
        };
        ensure!(
            patches.len() <= 4096 && (!patches.is_empty() || !package.pages.is_empty()),
            "插件包必须声明运行时 patch 或页面"
        );
        for patch in patches {
            let relative = patch.strip_prefix("./").unwrap_or(&patch);
            ensure!(
                relative.len() <= 1024 && relative.split('/').count() <= 48,
                "非法补丁路径: {patch}"
            );
            let mut path = dir.to_owned();
            for part in relative.split('/') {
                super::archive::validate_part(part)?;
                path.push(part);
                regular(&path).with_context(|| format!("补丁路径不可用: {patch}"))?;
            }
            ensure!(path.is_file(), "补丁不是文件: {patch}");
        }
        if let Some(value) = bundle.get("platforms") {
            let platforms = Vec::<String>::deserialize(value)?;
            let host = match std::env::consts::OS {
                "windows" => "win32",
                "macos" => "darwin",
                other => other,
            };
            ensure!(
                !platforms.is_empty()
                    && platforms.iter().all(|p| matches!(
                        p.as_str(),
                        "aix"
                            | "android"
                            | "darwin"
                            | "freebsd"
                            | "haiku"
                            | "linux"
                            | "openbsd"
                            | "sunos"
                            | "win32"
                            | "cygwin"
                            | "netbsd"
                            | "wsl"
                    )),
                "无效的 dsh.bundle.platforms"
            );
            ensure!(
                !installing
                    || platforms.iter().any(|p| p == host
                        || (p == "wsl"
                            && host == "linux"
                            && std::env::var_os("WSL_DISTRO_NAME").is_some())),
                "此组合包不支持当前平台 {host}"
            );
        }
        package.integrity = super::archive::integrity(dir)?;
        dependencies(dir, &manifest)?;
        Ok(package)
    }
}

pub(super) fn install_missing_dependencies(dir: &Path) -> Result<()> {
    let manifest_path = dir.join("package.json");
    let manifest: Value = serde_json::from_slice(&fs::read(&manifest_path)?)?;
    let mut missing = Vec::new();
    for key in ["dependencies", "peerDependencies"] {
        let Some(entries) = manifest.get(key).and_then(Value::as_object) else { continue };
        for (name, requirement) in entries {
            if key == "dependencies" && manifest["optionalDependencies"].get(name).is_some() { continue; }
            if key == "peerDependencies" && manifest["peerDependenciesMeta"][name]["optional"] == true { continue; }
            if key == "peerDependencies" {
                if let Some(home) = crate::BUNDLE_HOME.get() {
                    if home.join("node_modules").join(name).join("package.json").is_file() { continue; }
                }
            }
            if dir.join("node_modules").join(name).join("package.json").is_file() { continue; }
            missing.push(format!("{}@{}", name, requirement.as_str().unwrap_or("*")));
        }
    }
    if missing.is_empty() { return Ok(()); }
    install_dependencies(dir, &missing).with_context(|| format!("插件缺少运行依赖：{}；自动联网安装失败", missing.join(", ")))
}

fn install_dependencies(dir: &Path, missing: &[String]) -> Result<()> {
    let explicit = std::env::var_os("SEN_BUNDLE_NPM").map(std::path::PathBuf::from);
    let mut npm_args: Vec<String> = ["install", "--omit=dev", "--ignore-scripts", "--no-audit", "--no-fund", "--no-progress", "--no-save", "--package-lock=false"]
        .into_iter().map(String::from).collect();
    npm_args.extend(missing.iter().cloned());
    let mut candidates: Vec<(String, Vec<String>)> = Vec::new();
    if let Some(npm) = explicit {
        candidates.push((npm.to_string_lossy().into_owned(), npm_args.clone()));
    }
    if cfg!(windows) {
        candidates.push(("npm.cmd".into(), npm_args.clone()));
        candidates.push(("npm".into(), npm_args.clone()));
        candidates.push(("bun.exe".into(), vec!["install".into(), "--production".into()]));
        candidates.push(("bun".into(), vec!["install".into(), "--production".into()]));
    } else {
        candidates.push(("npm".into(), npm_args));
        candidates.push(("bun".into(), vec!["install".into(), "--production".into()]));
    }
    let mut last_error = String::new();
    for (command, args) in candidates {
        let mut process = senweavercoding::util::hidden_sync_command(&command);
        process.args(&args).current_dir(dir).stdin(std::process::Stdio::null());
        match process.output() {
            Ok(output) if output.status.success() => return Ok(()),
            Ok(output) => {
                last_error = format!("{command}: {}", String::from_utf8_lossy(&output.stderr).trim());
            }
            Err(error) => last_error = format!("{command}: {error}"),
        }
    }
    anyhow::bail!("{}", if last_error.is_empty() { "未找到 npm 或 bun".to_string() } else { last_error })
}

fn dependencies(root: &Path, manifest: &Value) -> Result<()> {
    use semver::{Version, VersionReq};
    use std::collections::HashMap;
    let mut pending = vec![(root.to_owned(), manifest.clone())];
    let mut versions = HashMap::new();
    let mut budget = 32 * 1024 * 1024u64;
    let mut remaining = 100_000usize;
    while let Some((dir, doc)) = pending.pop() {
        for key in ["dependencies", "peerDependencies"] {
            let Some(deps) = doc.get(key) else { continue };
            for (name, req) in deps.as_object().context("无效依赖列表")? {
                remaining = remaining.checked_sub(1).context("依赖数量超限")?;
                if (key == "dependencies" && doc["optionalDependencies"].get(name).is_some())
                    || (key == "peerDependencies"
                        && doc["peerDependenciesMeta"][name]["optional"] == true)
                {
                    continue;
                }
                let spec = req.as_str().context("依赖版本必须为字符串")?.trim();
                Package::validate_name(name)?;
                let mut resolved = None;
                for parent in dir.ancestors().take_while(|p| p.starts_with(root)) {
                    if parent.ends_with("node_modules") {
                        continue;
                    }
                    let candidate = parent.join("node_modules").join(name);
                    if candidate.join("package.json").try_exists()? {
                        resolved = Some(candidate);
                        break;
                    }
                }
                let host_peer = if resolved.is_none() && key == "peerDependencies" {
                    crate::BUNDLE_HOME.get().map(|home| home.join("node_modules").join(name)).filter(|candidate| candidate.join("package.json").is_file())
                } else {
                    None
                };
                let external_peer = host_peer.is_some();
                let path = resolved.or(host_peer).context(format!(
                    "缺少运行依赖 {name}@{spec}：请随包提供 node_modules，或安装所需宿主依赖"
                ))?;
                let version = match versions.entry(path.clone()) {
                    std::collections::hash_map::Entry::Occupied(e) => e.into_mut(),
                    std::collections::hash_map::Entry::Vacant(e) => {
                        if !external_peer { super::storage::checked_path(root, &path)?; }
                        let file = path.join("package.json");
                        let size = regular(&file)?.len();
                        ensure!(size <= 4 * 1024 * 1024, "依赖清单过大");
                        budget = budget.checked_sub(size).context("依赖清单总量超限")?;
                        let child: Value = serde_json::from_slice(&fs::read(file)?)?;
                        ensure!(child["name"] == name.as_str(), "依赖名称不匹配: {name}");
                        let version =
                            Version::parse(child["version"].as_str().context("依赖缺少版本")?)?;
                        if !external_peer { pending.push((path, child)); }
                        e.insert(version)
                    }
                };
                let matches = spec.split("||").map(str::trim).any(|s| {
                    if let Ok(exact) = Version::parse(s) {
                        return exact == *version;
                    }
                    let range = s
                        .split_whitespace()
                        .map(|part| part.trim_end_matches(','))
                        .collect::<Vec<_>>()
                        .join(", ");
                    let range = if range.starts_with(|c: char| c.is_ascii_digit())
                        && !range.contains([',', '*', 'x', 'X'])
                    {
                        format!("={range}")
                    } else {
                        range
                    };
                    VersionReq::parse(&range).is_ok_and(|req| req.matches(version))
                });
                ensure!(matches, "离线依赖 {name}@{version} 不满足 {spec}");
            }
        }
    }
    Ok(())
}

pub(super) fn regular(path: &Path) -> Result<fs::Metadata> {
    let meta = path.symlink_metadata()?;
    #[cfg(windows)]
    {
        use std::os::windows::fs::MetadataExt;
        ensure!(
            meta.file_attributes() & 0x400 == 0,
            "不支持重解析点: {}",
            path.display()
        );
    }
    ensure!(
        meta.is_file() || meta.is_dir(),
        "不支持链接或特殊文件: {}",
        path.display()
    );
    Ok(meta)
}

pub(super) fn snapshot(source: &Path, target: &Path) -> Result<()> {
    use io::Read;
    fs::create_dir(target)?;
    for (name, meta) in super::archive::files(source, true)? {
        let dest = target.join(&name);
        fs::create_dir_all(dest.parent().context("无效文件路径")?)?;
        let mut input = fs::File::open(source.join(name))?.take(meta.len() + 1);
        let mut file = fs::File::create_new(dest)?;
        ensure!(
            io::copy(&mut input, &mut file)? == meta.len(),
            "复制期间源文件发生变化"
        );
        #[cfg(unix)]
        {
            use std::os::unix::fs::PermissionsExt;
            file.set_permissions(fs::Permissions::from_mode(
                meta.permissions().mode() & 0o755,
            ))?;
        }
    }
    Ok(())
}
