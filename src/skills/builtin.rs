// SPDX-License-Identifier: MIT
// Copyright (c) 2025-2026 SenWeaver
// Licensed under the MIT License.

use std::path::{Path, PathBuf};
use std::sync::OnceLock;

use include_dir::{include_dir, Dir};

use super::Skill;

static BUILTIN_SKILLS: Dir<'static> = include_dir!("$CARGO_MANIFEST_DIR/assets/builtin-skills");

pub const BUILTIN_TAG: &str = "builtin";

pub fn builtin_skills_dir() -> PathBuf {
    crate::config::schema::resolved_sen_dir_sync().join("builtin-skills")
}

fn write_if_changed(path: &Path, contents: &[u8]) -> std::io::Result<()> {
    if std::fs::read(path).ok().as_deref() == Some(contents) {
        return Ok(());
    }
    if let Some(parent) = path.parent() {
        std::fs::create_dir_all(parent)?;
    }
    crate::util::atomic_write(path, contents)
}

fn materialize(root: &Path) -> std::io::Result<()> {
    let mut stack = vec![&BUILTIN_SKILLS];
    while let Some(dir) = stack.pop() {
        for file in dir.files() {
            write_if_changed(&root.join(file.path()), file.contents())?;
        }
        stack.extend(dir.dirs());
    }
    Ok(())
}

fn ensure_materialized() -> Option<&'static PathBuf> {
    static ROOT: OnceLock<Option<PathBuf>> = OnceLock::new();
    ROOT.get_or_init(|| {
        let root = builtin_skills_dir();
        match materialize(&root) {
            Ok(()) => Some(root),
            Err(error) => {
                tracing::warn!(
                    target: "skills",
                    %error,
                    "failed to materialize built-in skills"
                );
                None
            }
        }
    })
    .as_ref()
}

pub fn load_builtin_skills() -> Vec<Skill> {
    let Some(root) = ensure_materialized() else {
        return Vec::new();
    };
    super::load_skills_from_directory(root, false)
        .into_iter()
        .map(|mut skill| {
            if !skill.tags.iter().any(|tag| tag == BUILTIN_TAG) {
                skill.tags.push(BUILTIN_TAG.to_string());
            }
            if skill.author.is_none() {
                skill.author = Some("SenWork".to_string());
            }
            skill
        })
        .collect()
}

pub fn is_builtin_location(location: &Path) -> bool {
    crate::util::path_is_within(location, &builtin_skills_dir())
}
