// SPDX-License-Identifier: MIT
// Copyright (c) 2025-2026 SenWeaver
// Licensed under the MIT License.

use super::reference_helpers::{
    self as helpers, ItemShape, ReceiptLog, ReferenceCapture, ReferenceItem, ReferenceKey,
    Registration, RegistrationStatus,
};
use super::state::CuratorState;
use super::tools::{
    curators_base_dir, display_path, path_is_under_curators_dir, rejected, writable_session,
};
use crate::security::SecurityPolicy;
use crate::tools::traits::{Tool, ToolResult};
use async_trait::async_trait;
use serde_json::{Value, json};
use std::path::{Path, PathBuf};
use std::sync::Arc;

const TOOL_NAME: &str = "curator_local_reference";

const PROJECT_ITEMS: ItemShape = ItemShape {
    tool: TOOL_NAME,
    parameter: "projects",
    target_field: "path",
    option_fields: &["subpath", "label", "note"],
    example: r#"projects=["vendor/some-library", {"path": "packages/core", "subpath": "src", "note": "reference implementation"}]"#,
};

pub struct CuratorLocalReferenceTool {
    state: CuratorState,
    security: Arc<SecurityPolicy>,
}

impl CuratorLocalReferenceTool {
    pub fn new(state: CuratorState, security: Arc<SecurityPolicy>) -> Self {
        Self { state, security }
    }
}

#[async_trait]
impl Tool for CuratorLocalReferenceTool {
    fn name(&self) -> &str {
        TOOL_NAME
    }

    fn effect(&self) -> crate::tools::ToolEffect {
        crate::tools::ToolEffect::WritesFiles
    }

    fn description(&self) -> &str {
        "Register one or more LOCAL reference projects (directories already present inside the \
         workspace) as Curator references. For each project the tool extracts README / LICENSE \
         / architecture or design docs / build manifests and a key-source skeleton, then appends \
         a `[Ln]` entry to `sources.md` and a structured section to `research_notes.md`. Use \
         this for git submodules, vendored libraries, sister projects, or third-party reference \
         codebases the user has placed under the current workspace. Paths may be \
         workspace-relative or absolute, but they must resolve INSIDE the workspace and OUTSIDE \
         `.senwork/curators/` (the curator output area). A directory that is already \
         registered with the same `subpath` keeps its `[Ln]` id and nothing is added. The \
         result lists one receipt per requested project."
    }

    fn parameters_schema(&self) -> Value {
        json!({
            "type": "object",
            "properties": {
                "projects": {
                    "type": "array",
                    "description": "Local reference projects already placed inside the workspace. Each entry is a directory path string (workspace-relative, or absolute inside the workspace) or an object with `path` and optional `subpath`, `label`, `note`.",
                    "items": {
                        "oneOf": [
                            {"type": "string"},
                            {
                                "type": "object",
                                "properties": {
                                    "path": {"type": "string", "description": "Directory of the project: a workspace-relative path, or an absolute path that lies inside the workspace. Required."},
                                    "subpath": {"type": "string", "description": "Optional directory inside <path>, relative to it (no leading `/`, no `..`), to focus the scan on."},
                                    "label": {"type": "string", "description": "Optional human-readable title (defaults to the directory name)."},
                                    "note": {"type": "string", "description": "Optional one-line context note (why this project is being added)."}
                                },
                                "required": ["path"]
                            }
                        ]
                    },
                    "minItems": 1
                },
                "max_files_per_project": {
                    "type": "integer",
                    "minimum": 1,
                    "maximum": 30,
                    "description": "How many source files to include in each project's skeleton (default 10)."
                },
                "tags": {
                    "type": "array",
                    "items": {"type": "string"},
                    "description": "Tags to attach to every appended source/note entry."
                }
            },
            "required": ["projects"]
        })
    }

    async fn execute(&self, args: Value) -> anyhow::Result<ToolResult> {
        let params = match CallParams::parse(&args) {
            Ok(params) => params,
            Err(message) => return Ok(rejected(message)),
        };
        let active = match writable_session(&self.state, &self.security, TOOL_NAME).await {
            Ok(session) => session,
            Err(e) => return Ok(rejected(e.to_string())),
        };
        let root_dir = crate::util::strip_verbatim_prefix(active.root_dir.clone());
        let workspace = crate::util::strip_verbatim_prefix(self.security.workspace_dir());
        let mut log = ReceiptLog::default();

        for item in params.items {
            let requested = item.target.clone();
            let plan = ProjectPlan {
                item,
                root_dir: root_dir.clone(),
                workspace: workspace.clone(),
                max_files: params.max_files,
                tags: params.tags.clone(),
            };
            let outcome = tokio::task::spawn_blocking(move || register_project(&plan))
                .await
                .unwrap_or_else(|e| {
                    Err(format!(
                        "an internal task of {TOOL_NAME} stopped unexpectedly ({e}); call {TOOL_NAME} again with this project"
                    ))
                });
            let receipt = match outcome {
                Ok(receipt) => receipt,
                Err(reason) => {
                    log.failed(&format!("{requested}  -  {reason}"));
                    continue;
                }
            };
            helpers::publish_changes(&receipt.registration).await;
            let label = receipt.label.as_str();
            let id = receipt.registration.id.as_str();
            let title = receipt.registration.title.as_str();
            match receipt.registration.status {
                RegistrationStatus::Added | RegistrationStatus::Refreshed => {
                    log.registered(&format!(
                        "{label}  -  registered as {id} ({title}): license {}, {} key files. Cite it as {id}.",
                        receipt.license.as_deref().unwrap_or("not detected"),
                        receipt.key_files
                    ));
                }
                RegistrationStatus::AlreadyRegistered => log.existing(&format!(
                    "{label}  -  already registered as {id}; nothing was added. Cite it as {id}."
                )),
            }
        }

        let footer = format!(
            "Entries are in `{}`; excerpts are in `{}`.",
            display_path(&helpers::sources_path(&root_dir)),
            display_path(&helpers::notes_path(&root_dir))
        );
        Ok(log.into_tool_result(TOOL_NAME, PROJECT_ITEMS.parameter, &footer))
    }
}

struct CallParams {
    items: Vec<ReferenceItem>,
    max_files: usize,
    tags: Vec<String>,
}

impl CallParams {
    fn parse(args: &Value) -> Result<Self, String> {
        Ok(Self {
            items: helpers::parse_reference_items(&PROJECT_ITEMS, args.get("projects"))?,
            max_files: helpers::parse_bounded_count(
                TOOL_NAME,
                args,
                "max_files_per_project",
                10,
                1,
                30,
            )?,
            tags: helpers::parse_tags(TOOL_NAME, args.get("tags"))?,
        })
    }
}

fn canonical_plain(path: &Path) -> Option<PathBuf> {
    std::fs::canonicalize(path)
        .ok()
        .map(crate::util::strip_verbatim_prefix)
}

struct WorkspaceScope {
    root: PathBuf,
    curators: PathBuf,
}

impl WorkspaceScope {
    fn open(workspace: &Path) -> Result<Self, String> {
        let root = canonical_plain(workspace).ok_or_else(|| {
            format!(
                "the workspace `{}` cannot be resolved",
                display_path(workspace)
            )
        })?;
        let curators_dir = curators_base_dir(&root);
        let curators = canonical_plain(&curators_dir).unwrap_or(curators_dir);
        Ok(Self { root, curators })
    }

    fn contains(&self, absolute: &Path) -> bool {
        crate::util::path_is_within(absolute, &self.root)
    }

    fn relative(&self, absolute: &Path) -> PathBuf {
        absolute
            .components()
            .skip(self.root.components().count())
            .collect()
    }

    fn is_curator_area(&self, absolute: &Path) -> bool {
        crate::util::path_is_within(absolute, &self.curators)
            || path_is_under_curators_dir(&self.relative(absolute))
    }
}

struct ProjectDir {
    absolute: PathBuf,
    relative: String,
}

fn resolve_project_dir(raw: &str, scope: &WorkspaceScope) -> Result<ProjectDir, String> {
    let requested = Path::new(raw);
    let candidate = if requested.is_absolute() {
        requested.to_path_buf()
    } else {
        scope.root.join(requested)
    };
    let absolute = canonical_plain(&candidate).ok_or_else(|| {
        format!(
            "`{}` does not exist; pass an existing directory inside the workspace `{}`",
            display_path(&candidate),
            display_path(&scope.root)
        )
    })?;
    if !scope.contains(&absolute) {
        return Err(format!(
            "`{}` is outside the workspace `{}`; only directories inside the workspace can be registered. Copy the project into the workspace, or use curator_git_reference for a remote repository",
            display_path(&absolute),
            display_path(&scope.root)
        ));
    }
    if scope.is_curator_area(&absolute) {
        return Err(format!(
            "`{}` is inside `.senwork/curators/`, the Curator output area, which cannot be its own reference; pass a project directory elsewhere in the workspace",
            display_path(&absolute)
        ));
    }
    if !absolute.is_dir() {
        return Err(format!(
            "`{}` is a file, not a directory; pass the project directory that contains it",
            display_path(&absolute)
        ));
    }
    let relative = scope
        .relative(&absolute)
        .to_string_lossy()
        .replace('\\', "/");
    Ok(ProjectDir {
        absolute,
        relative: if relative.is_empty() {
            ".".to_string()
        } else {
            relative
        },
    })
}

struct ProjectPlan {
    item: ReferenceItem,
    root_dir: PathBuf,
    workspace: PathBuf,
    max_files: usize,
    tags: Vec<String>,
}

struct ProjectReceipt {
    registration: Registration,
    label: String,
    key_files: usize,
    license: Option<String>,
}

fn register_project(plan: &ProjectPlan) -> Result<ProjectReceipt, String> {
    let scope = WorkspaceScope::open(&plan.workspace)?;
    let project = resolve_project_dir(&plan.item.target, &scope)?;
    let subpath = match plan.item.option("subpath") {
        Some(raw) => helpers::normalize_subpath(raw)?,
        None => None,
    };
    let scan_root = helpers::resolve_scan_root(&project.absolute, subpath.as_deref())?;
    if let Some(focused) = subpath.as_deref() {
        let inside_output_area = canonical_plain(&scan_root)
            .is_some_and(|resolved| scope.is_curator_area(&resolved));
        if inside_output_area {
            return Err(format!(
                "subpath `{focused}` is inside `.senwork/curators/`, the Curator output area, which cannot be its own reference"
            ));
        }
    }
    let label = match subpath.as_deref() {
        Some(focused) => format!("{} (subpath `{focused}`)", project.relative),
        None => project.relative.clone(),
    };
    let key = ReferenceKey::local(&project.relative, subpath.as_deref());
    if let Some(entry) = helpers::find_registered_reference(&plan.root_dir, &key) {
        return Ok(ProjectReceipt {
            registration: Registration::already_registered(entry),
            label,
            key_files: 0,
            license: None,
        });
    }

    let metadata = helpers::detect_repo_metadata(&project.absolute, &scan_root);
    let skeleton = helpers::scan_code_skeleton(&project.absolute, &scan_root, plan.max_files);
    let mut fields: Vec<(&'static str, String)> =
        vec![("Absolute path", display_path(&project.absolute))];
    if let Some(license) = metadata.license_summary() {
        fields.push(("License", license));
    }
    let default_title = project
        .absolute
        .file_name()
        .map(|name| name.to_string_lossy().into_owned())
        .unwrap_or_else(|| project.relative.clone());
    let capture = ReferenceCapture {
        key: &key,
        default_title: &default_title,
        label: plan.item.option("label"),
        fields,
        metadata: &metadata,
        skeleton: &skeleton,
        tags: &plan.tags,
        note: plan.item.option("note"),
    };
    let registration = helpers::register_reference(&plan.root_dir, &capture, false)
        .map_err(|e| format!("the project was scanned but could not be recorded: {e:#}"))?;
    Ok(ProjectReceipt {
        registration,
        label,
        key_files: skeleton.len(),
        license: metadata.license_name.clone(),
    })
}
