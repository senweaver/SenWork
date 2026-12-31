// SPDX-License-Identifier: MIT
// Copyright (c) 2025-2026 SenWeaver
// Licensed under the MIT License.

pub mod registry;

use std::path::Path;

pub use registry::{registry, Project, ProjectInput, ProjectRegistry};

pub fn project_for_path(path: &Path) -> Option<Project> {
    registry().for_path(path)
}

pub fn prompt_section(project: &Project) -> String {
    let mut out = format!(
        "\n\n## Project: {}\n\nWorking folder: `{}`.",
        project.name, project.work_dir
    );
    if !project.description.trim().is_empty() {
        out.push_str(&format!("\n{}", project.description.trim()));
    }
    if !project.instructions.trim().is_empty() {
        out.push_str("\n\n### Project instructions (follow them in every turn)\n");
        out.push_str(project.instructions.trim());
    }
    out
}
