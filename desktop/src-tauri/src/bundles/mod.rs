mod archive;
mod http;
mod package;
mod storage;

use anyhow::{bail, ensure, Context, Result};
use package::Package;
use serde::{Deserialize, Serialize};
use serde_json::{json, Value};
use std::{
    fs,
    path::{Path, PathBuf},
};
use storage::Transaction;

#[derive(Deserialize, Serialize)]
struct Installation {
    #[serde(flatten)]
    package: Package,
    enabled: bool,
    config: Value,
    history: Vec<String>,
    #[serde(default)]
    history_integrity: Vec<String>,
}

#[derive(Deserialize, Serialize)]
struct Catalog {
    installed: Vec<Installation>,
    published: Vec<Package>,
}

fn open_profile(verify: bool) -> Result<(PathBuf, fs::File)> {
    let home = crate::sen_config_dir().context("无法确定配置目录")?;
    fs::create_dir_all(&home)?;
    let root = home.join("bundles");
    storage::directory(&root)?;
    let lock = fs::File::options()
        .create(true)
        .truncate(false)
        .write(true)
        .open(root.join(".lock"))?;
    let mut attempts = 0;
    loop {
        match lock.try_lock() {
            Ok(()) => break,
            Err(error) => {
                let message = error.to_string();
                let would_block = message.to_ascii_lowercase().contains("would block");
                if !would_block || attempts >= 400 {
                    return Err(anyhow::anyhow!("组合包目录正在使用中: {error}"));
                }
                attempts += 1;
                std::thread::sleep(std::time::Duration::from_millis(25));
            }
        }
    }
    storage::recover(&root)?;
    storage::directory(&root.join("node_modules"))?;
    if !verify && root.join("package.json").try_exists()? {
        return Ok((root, lock));
    }
    let mut doc = storage::read(&root)?;
    let mut catalog: Catalog = serde_json::from_value(doc["catalog"].clone())?;
    let mut changed = !root.join("package.json").try_exists()?;
    for item in &mut catalog.installed {
        item.package.validate()?;
        if item.enabled {
            let live = root.join("node_modules").join(&item.package.name);
            let valid = !item.package.integrity.is_empty()
                && storage::checked_path(&root, &live)
                    .and_then(|_| Package::read(&live, true))
                    .is_ok_and(|p| {
                        p.name == item.package.name
                            && p.version == item.package.version
                            && p.integrity == item.package.integrity
                    });
            if !valid {
                item.enabled = false;
                changed = true;
            }
        }
    }
    let authorized: Vec<_> = catalog.installed                .iter().filter(|item| item.enabled && !item.package.native_only)
        .map(|item| &item.package.name).collect();
    if changed || doc["dsh"]["profile"]["bundles"] != json!(authorized) {
        commit(&mut doc, catalog, Transaction::new(&root))?;
        storage::recover(&root)?;
    }
    Ok((root, lock))
}

pub fn profile_dir() -> Result<PathBuf, String> {
    open_profile(true)
        .map(|(root, _)| root)
        .map_err(|e| format!("{e:#}"))
}

fn field<'a>(params: &'a Value, key: &str) -> Result<&'a str> {
    params[key]
        .as_str()
        .filter(|s| !s.trim().is_empty())
        .with_context(|| format!("缺少参数 {key}"))
}

fn release(root: &Path, package: &Package) -> PathBuf {
    root.join(".published")
        .join(&package.name)
        .join(&package.version)
}

fn stage(root: &Path, source: &Path, installing: bool) -> Result<Package> {
    let meta = package::regular(source)?;
    let source = source.canonicalize()?;
    let stage = root.join(".stage");
    if meta.is_file() {
        let lower = source.to_string_lossy().to_ascii_lowercase();
        ensure!(
            lower.ends_with(".tgz") || lower.ends_with(".tar.gz") || lower.ends_with(".zip"),
            "仅支持 .tgz、.tar.gz 或 .zip"
        );
        let checksum = archive::unpack(&source, &stage)?;
        if installing {
            package::install_missing_dependencies(&stage)?;
        }
        let copied = Package::read(&stage, installing)?;
        ensure!(
            checksum.is_none_or(|s| s == copied.integrity),
            "压缩包完整性校验失败"
        );
        return Ok(copied);
    }
    ensure!(
        !root.canonicalize()?.starts_with(&source),
        "不能从组合包存储目录的上级安装"
    );
    let mut source_dir = source.clone();
    if !source_dir.join("package.json").is_file() {
        let mut candidates = Vec::new();
        for entry in fs::read_dir(&source_dir)? {
            let entry = entry?;
            if entry.file_type()?.is_dir() && entry.path().join("package.json").is_file() {
                candidates.push(entry.path());
            }
        }
        if candidates.len() == 1 {
            source_dir = candidates.remove(0);
        }
    }
    package::snapshot(&source_dir, &stage)?;
    if installing {
        package::install_missing_dependencies(&stage)?;
    }
    Package::read(&stage, installing)
}

impl Catalog {
    fn change(
        &mut self,
        root: &Path,
        tx: &mut Transaction<'_>,
        action: &str,
        params: &Value,
    ) -> Result<()> {
        let modules = root.join("node_modules");
        let staged = root.join(".stage");
        let discard = root.join(".discard");
        if matches!(action, "install" | "publish" | "installPublished") {
            let package = if action == "installPublished" {
                let name = field(params, "name")?;
                let version = field(params, "version")?;
                let selected = self
                    .published
                    .iter()
                    .find(|p| p.name == name && p.version == version)
                    .context("找不到指定的发布版本")?;
                let published = release(root, selected);
                storage::checked_path(root, &published)?;
                let copied = stage(root, &published, true)?;
                ensure!(
                    copied.name == name
                        && copied.version == version
                        && copied.integrity == selected.integrity,
                    "发布记录与包不一致"
                );
                copied
            } else {
                let path = Path::new(field(params, "path")?);
                let dir = if path.is_file() && path.ends_with("package.json") {
                    path.parent().context("无效的清单路径")?
                } else {
                    path
                };
                stage(root, dir, action != "publish")?
            };
            if let Some(expected) = params.get("integrity") {
                ensure!(
                    expected
                        .as_str()
                        .is_some_and(|hash| hash.eq_ignore_ascii_case(&package.integrity)),
                    "组合包与指定的 SHA-256 摘要不一致"
                );
            }
            if action == "publish" {
                ensure!(
                    !self.published.iter().any(|p| p.name == package.name
                        && p.version.eq_ignore_ascii_case(&package.version)),
                    "该版本已发布"
                );
                tx.relocate(&staged, &release(root, &package))?;
                self.published.push(package);
                return Ok(());
            }
            let live = modules.join(&package.name);
            if let Some(current) = self
                .installed
                .iter_mut()
                .find(|i| i.package.name == package.name)
            {
                let history = root
                    .join(".history")
                    .join(&package.name)
                    .join(current.history.len().to_string());
                tx.relocate(&live, &history)?;
                current
                    .history_integrity
                    .resize(current.history.len(), String::new());
                current
                    .history_integrity
                    .push(current.package.integrity.clone());
                current.history.push(current.package.version.clone());
                current.enabled = false;
                current.package = package;
            } else {
                self.installed.push(Installation {
                    package,
                    enabled: false,
                    history_integrity: Vec::new(),
                    config: json!({}),
                    history: Vec::new(),
                });
            }
            tx.relocate(&staged, &live)?;
            return Ok(());
        }
        let name = field(params, "name")?;
        let index = self
            .installed
            .iter()
            .position(|i| i.package.name == name)
            .context("组合包未安装")?;
        let current = &mut self.installed[index];
        let live = modules.join(name);
        let history = root.join(".history").join(name);
        match action {
            "enable" => {
                ensure!(params["authorized"] == true, "启用组合包需要显式授权");
                ensure!(
                    field(params, "version")? == current.package.version
                        && field(params, "integrity")? == current.package.integrity,
                    "插件版本或内容已更改，请刷新并重新确认授权"
                );
                storage::checked_path(root, &live)?;
                let package = Package::read(&live, true)?;
                ensure!(
                    package.name == name
                        && package.version == current.package.version
                        && package.integrity == current.package.integrity,
                    "已安装包与索引不一致"
                );
                current.enabled = true;
            }
            "disable" => current.enabled = false,
            "configure" => {
                ensure!(params["config"].is_object(), "config 必须是 JSON 对象");
                current.config = params["config"].clone();
            }
            "uninstall" => {
                tx.relocate(&live, &discard.join("current"))?;
                if history.try_exists()? {
                    tx.relocate(&history, &discard.join("history"))?;
                }
                self.installed.remove(index);
            }
            "rollback" => {
                let version = current.history.pop().context("没有可回滚的版本")?;
                let previous = history.join(current.history.len().to_string());
                storage::checked_path(root, &previous)?;
                let package = Package::read(&previous, true)?;
                ensure!(
                    package.name == name && package.version == version,
                    "历史包与索引不一致"
                );
                ensure!(
                    current.history_integrity.pop().as_ref() == Some(&package.integrity),
                    "历史包摘要缺失或不匹配"
                );
                current.enabled = false;
                tx.relocate(&live, &discard)?;
                tx.relocate(&previous, &live)?;
                current.package = package;
            }
            _ => bail!("未知组合包操作: {action}"),
        }
        Ok(())
    }
}

fn manage(root: &Path, action: &str, params: Value) -> Result<Value> {
    let mut doc = storage::read(root)?;
    let mut catalog: Catalog = serde_json::from_value(doc["catalog"].clone())?;
    for package in catalog
        .installed
        .iter()
        .map(|i| &i.package)
        .chain(&catalog.published)
    {
        package.validate()?;
    }
    if action == "list" && root.join("package.json").try_exists()? {
        let mut catalog = doc["catalog"].take();
        let pages = catalog["installed"]
            .as_array()
            .into_iter()
            .flatten()
            .filter(|item| item["enabled"] == true)
            .flat_map(|item| {
                let package_name = item["name"].as_str().unwrap_or_default().to_string();
                let package_version = item["version"].as_str().unwrap_or_default().to_string();
                let integrity = item["integrity"].as_str().unwrap_or_default().to_string();
                item["pages"].as_array().cloned().unwrap_or_default().into_iter().map(move |page| {
                    json!({
                        "plugin": package_name,
                        "version": package_version,
                        "integrity": integrity,
                        "id": page["id"],
                        "title": page["title"],
                        "icon": page["icon"],
                        "entry": page["entry"],
                    })
                })
            })
            .collect::<Vec<_>>();
        catalog["pages"] = json!(pages);
        return Ok(catalog);
    }
    if action == "export" {
        let name = field(&params, "name")?;
        let version = field(&params, "version")?;
        let selected = catalog
            .published
            .iter()
            .find(|p| p.name == name && p.version == version)
            .context("找不到指定的发布版本")?;
        let dir = release(root, selected);
        storage::checked_path(root, &dir)?;
        let package = Package::read(&dir, false)?;
        ensure!(
            package.name == name
                && package.version == version
                && package.integrity == selected.integrity,
            "发布包与索引不一致"
        );
        let output = archive::export(root, &dir, &package, Path::new(field(&params, "path")?))?;
        let mut result = doc["catalog"].take();
        result["path"] = json!(output);
        return Ok(result);
    }
    let mut tx = Transaction::new(root);
    if action != "list" {
        catalog.change(root, &mut tx, action, &params)?;
    }
    commit(&mut doc, catalog, tx)
}

fn commit(doc: &mut Value, catalog: Catalog, tx: Transaction<'_>) -> Result<Value> {
    let mut config = json!({});
    let mut dependencies = json!({});
    let mut bundles = Vec::new();
    for item in catalog.installed.iter().filter(|item| item.enabled && !item.package.native_only) {
        let name = &item.package.name;
        bundles.push(name);
        dependencies[name] = json!(item.package.version);
        config[name] = item.config.clone();
    }
    doc["dependencies"] = dependencies;
    doc["dsh"]["profile"]["bundles"] = json!(bundles);
    doc["dsh"]["profile"]["config"] = config;
    let result = serde_json::to_value(catalog)?;
    doc["catalog"] = result.clone();
    tx.commit(doc.take())?;
    Ok(result)
}

#[tauri::command]
pub async fn bundle_page_source(plugin: String, page: String) -> Result<String, String> {
    tokio::task::spawn_blocking(move || -> Result<String> {
        let (root, _lock) = open_profile(true)?;
        let doc = storage::read(&root)?;
        let catalog: Catalog = serde_json::from_value(doc["catalog"].clone())?;
        let item = catalog.installed.iter().find(|item| item.package.name == plugin && item.enabled)
            .context("插件未启用")?;
        let entry = item.package.pages.iter().find(|entry| entry.id == page)
            .context("插件页面不存在")?;
        let base = root.join("node_modules").join(&plugin);
        storage::checked_path(&root, &base)?;
        let relative = entry.entry.strip_prefix("./").unwrap_or(&entry.entry);
        let path = base.join(relative);
        ensure!(path.starts_with(&base), "插件页面路径越界");
        let meta = package::regular(&path)?;
        ensure!(meta.is_file() && meta.len() <= 8 * 1024 * 1024, "插件页面文件无效或过大");
        let extension = path.extension().and_then(|value| value.to_str()).unwrap_or_default();
        ensure!(matches!(extension, "js" | "mjs"), "插件页面入口必须是 JavaScript bundle");
        let package = Package::read(&base, true)?;
        ensure!(package.integrity == item.package.integrity, "插件文件完整性已变化");
        Ok(fs::read_to_string(path)?)
    }).await.map_err(|error| error.to_string())?.map_err(|error| format!("{error:#}"))
}

#[tauri::command]
pub async fn bundle_client_module(plugin: String) -> Result<Value, String> {
    tokio::task::spawn_blocking(move || -> Result<Value> {
        let (root, _lock) = open_profile(true)?;
        let doc = storage::read(&root)?;
        let catalog: Catalog = serde_json::from_value(doc["catalog"].clone())?;
        let item = catalog.installed.iter().find(|item| item.package.name == plugin && item.enabled)
            .context("插件未启用")?;
        let entry = item.package.client_entry.as_ref().context("插件没有声明 dsh.client")?;
        let base = root.join("node_modules").join(&plugin);
        storage::checked_path(&root, &base)?;
        let path = base.join(entry);
        let meta = package::regular(&path)?;
        ensure!(meta.is_file() && meta.len() <= 8 * 1024 * 1024, "Client module 文件无效或过大");
        let package = Package::read(&base, true)?;
        ensure!(package.integrity == item.package.integrity, "插件文件完整性已变化");
        let source = fs::read_to_string(path)?;
        Ok(json!({"id":plugin,"integrity":package.integrity,"source":source,"inject":package.client_inject,"external":package.client_external}))
    }).await.map_err(|error| error.to_string())?.map_err(|error| format!("{error:#}"))
}

#[tauri::command]
pub async fn bundle_http_routes() -> Result<Value, String> {
    http::routes().await
}

#[tauri::command]
pub async fn bundle_http_request(method: String, path: String, body: Option<String>) -> Result<Value, String> {
    http::request(method, path, body.unwrap_or_default()).await
}

#[tauri::command]
pub async fn bundle_manage(action: String, params: Value) -> Result<Value, String> {
    static LOCK: tokio::sync::Mutex<()> = tokio::sync::Mutex::const_new(());
    let _guard = LOCK.lock().await;
    let changed = !matches!(action.as_str(), "list" | "export" | "publish");
    let mut result = tokio::task::spawn_blocking(move || -> Result<Value> {
        let (root, _lock) = open_profile(false)?;
        let result = manage(&root, if action == "refresh" { "list" } else { &action }, params);
        if let Err(error) = storage::recover(&root) {
            if result.is_err() {
                return Err(error.context("恢复组合包事务失败"));
            }
            tracing::warn!(%error, "组合包事务清理失败");
        }
        result
    })
    .await
    .map_err(|e| e.to_string())?
    .map_err(|e| format!("{e:#}"))?;
    if changed {
        http::reset();
        crate::refresh_bundle_host().await;
    }
    result["runtime"] = crate::bundle_status();
    Ok(result)
}
