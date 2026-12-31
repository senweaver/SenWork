use super::package::regular;
use anyhow::{ensure, Context, Result};
use serde_json::{json, Value};
use std::{
    fs,
    io::Write,
    path::{Component, Path, PathBuf},
};

pub(super) fn directory(dir: &Path) -> Result<()> {
    match fs::create_dir(dir) {
        Ok(()) => Ok(()),
        Err(e) if e.kind() == std::io::ErrorKind::AlreadyExists && regular(dir)?.is_dir() => Ok(()),
        Err(e) => Err(e.into()),
    }
}

fn write(root: &Path, name: &str, value: &Value) -> Result<()> {
    let temp = root.join(".writing");
    let mut file = fs::File::create_new(&temp)?;
    file.write_all(&serde_json::to_vec_pretty(value)?)?;
    file.sync_all()?;
    drop(file);
    fs::rename(temp, root.join(name))?;
    Ok(())
}

pub(super) fn read(root: &Path) -> Result<Value> {
    let manifest = root.join("package.json");
    if !manifest.try_exists()? {
        return Ok(
            json!({"private":true,"dsh":{"profile":{"bundles":[]}},"catalog":{"installed":[],"published":[]},"revision":0}),
        );
    }
    regular(&manifest)?;
    let doc: Value = serde_json::from_slice(&fs::read(manifest)?)?;
    ensure!(
        doc["revision"].is_u64() && doc["catalog"].is_object() && doc["dsh"]["profile"].is_object(),
        "组合包索引格式无效"
    );
    Ok(doc)
}

pub(super) fn checked_path(root: &Path, path: &Path) -> Result<()> {
    let mut dir = root.to_owned();
    for part in path.strip_prefix(root)?.components() {
        ensure!(matches!(part, Component::Normal(_)), "非法目录");
        dir.push(part);
        if !dir.try_exists()? {
            break;
        }
        ensure!(regular(&dir)?.is_dir(), "非法组合包目录: {}", dir.display());
    }
    Ok(())
}

pub(super) struct Transaction<'a> {
    root: &'a Path,
    moves: Vec<(PathBuf, PathBuf)>,
}

impl<'a> Transaction<'a> {
    pub fn new(root: &'a Path) -> Self {
        Self {
            root,
            moves: Vec::new(),
        }
    }

    pub fn relocate(&mut self, from: &Path, to: &Path) -> Result<()> {
        checked_path(self.root, from)?;
        ensure!(from.try_exists()?, "找不到组合包目录: {}", from.display());
        let mut dir = self.root.to_owned();
        for part in to
            .parent()
            .context("无效目标目录")?
            .strip_prefix(self.root)?
            .components()
        {
            dir.push(part);
            directory(&dir)?;
        }
        self.moves.push((
            from.strip_prefix(self.root)?.to_owned(),
            to.strip_prefix(self.root)?.to_owned(),
        ));
        Ok(())
    }

    pub fn commit(self, mut doc: Value) -> Result<()> {
        let revision = doc["revision"]
            .as_u64()
            .context("无效索引版本")?
            .checked_add(1)
            .context("索引版本溢出")?;
        doc["revision"] = json!(revision);
        write(
            self.root,
            ".transaction",
            &json!({"revision":revision,"moves":self.moves}),
        )?;
        for (from, to) in &self.moves {
            let source = self.root.join(from);
            let target = self.root.join(to);
            ensure!(
                regular(&source)?.is_dir() && !target.try_exists()?,
                "无法移动组合包目录: {}",
                source.display()
            );
            fs::rename(source, target)?;
        }
        write(self.root, "package.json", &doc)
    }
}

pub(super) fn recover(root: &Path) -> Result<()> {
    let temp = root.join(".writing");
    if temp.try_exists()? {
        fs::remove_file(temp)?;
    }
    let journal = root.join(".transaction");
    if journal.try_exists()? {
        regular(&journal)?;
        let record: Value = serde_json::from_slice(&fs::read(&journal)?)?;
        if read(root)?["revision"] != record["revision"] {
            let moves: Vec<(PathBuf, PathBuf)> = serde_json::from_value(record["moves"].clone())?;
            for (from, to) in moves.into_iter().rev() {
                for path in [&from, &to] {
                    ensure!(
                        path.components().all(|c| matches!(c, Component::Normal(_)))
                            && [
                                "node_modules",
                                ".history",
                                ".published",
                                ".stage",
                                ".discard"
                            ]
                            .iter()
                            .any(|prefix| path.starts_with(prefix)),
                        "无效事务路径"
                    );
                }
                let source = root.join(from);
                let target = root.join(to);
                checked_path(root, &source)?;
                checked_path(root, &target)?;
                if !source.try_exists()? && target.try_exists()? {
                    fs::rename(target, source)?;
                }
            }
        }
        fs::remove_file(journal)?;
    }
    for name in [".stage", ".discard"] {
        let path = root.join(name);
        if path.try_exists()? {
            regular(&path)?;
            fs::remove_dir_all(path)?;
        }
    }
    Ok(())
}
