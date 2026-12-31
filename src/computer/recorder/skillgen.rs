// SPDX-License-Identifier: MIT
// Copyright (c) 2025-2026 SenWeaver
// Licensed under the MIT License.

use anyhow::{anyhow, bail, Result};
use std::fmt::Write as _;
use std::path::Path;
use tokio::sync::mpsc::UnboundedSender;

use super::types::{RecordedStep, RecorderEvent, RecorderStatus, RecordingManifest, SkillParameter};
use crate::computer::decision::questions;
use crate::computer::decision::{DecisionClient, DecisionRequest};
use crate::computer::perception::element::clip;
use crate::config::Config;

const OCR_CROP_PX: u32 = 320;
const PARAMETER_THRESHOLD: f64 = 0.5;
const STEP_SUMMARY_LIMIT: usize = 40;

fn is_cjk(c: char) -> bool {
    matches!(c as u32, 0x3400..=0x4DBF | 0x4E00..=0x9FFF | 0xF900..=0xFAFF)
}

pub(crate) fn prefers_chinese(manifest: &RecordingManifest) -> bool {
    manifest.task.chars().any(is_cjk)
        || manifest
            .steps
            .iter()
            .filter_map(|s| s.element_description.as_deref())
            .any(|d| d.chars().any(is_cjk))
}

fn needs_description(step: &RecordedStep) -> bool {
    step.element_description.is_none()
        && step.x_norm.is_some()
        && matches!(
            step.action_type.as_str(),
            "click" | "double_click" | "right_click" | "drag" | "move_mouse" | "type"
        )
}

async fn ocr_description(recording_dir: &Path, step: &RecordedStep) -> Option<String> {
    let file = step.screenshot_file.clone()?;
    let x_norm = step.x_norm?;
    let y_norm = step.y_norm?;
    let path = recording_dir.join(file);
    tokio::task::spawn_blocking(move || {
        let image = image::open(&path).ok()?.to_rgba8();
        let (width, height) = image.dimensions();
        if width == 0 || height == 0 {
            return None;
        }
        let cx = (x_norm / 1000.0 * f64::from(width)).round() as i64;
        let cy = (y_norm / 1000.0 * f64::from(height)).round() as i64;
        let half = i64::from(OCR_CROP_PX / 2);
        let x0 = (cx - half).clamp(0, i64::from(width) - 1);
        let y0 = (cy - half).clamp(0, i64::from(height) - 1);
        let x1 = (cx + half).clamp(x0 + 1, i64::from(width));
        let y1 = (cy + half).clamp(y0 + 1, i64::from(height));
        let crop = image::imageops::crop_imm(
            &image,
            x0 as u32,
            y0 as u32,
            (x1 - x0) as u32,
            (y1 - y0) as u32,
        )
        .to_image();
        let lines = crate::computer::sensitive::ocr::recognize(&crop).ok()?;
        let local_x = (cx - x0) as f64;
        let local_y = (cy - y0) as f64;
        let mut best: Option<(f64, String)> = None;
        for line in &lines {
            let line_text: String = line
                .words
                .iter()
                .map(|w| w.text.trim())
                .collect::<Vec<_>>()
                .join(" ");
            for word in &line.words {
                let wx = f64::from(word.x) + f64::from(word.w) / 2.0;
                let wy = f64::from(word.y) + f64::from(word.h) / 2.0;
                let inside = local_x >= f64::from(word.x)
                    && local_x <= f64::from(word.x + word.w)
                    && local_y >= f64::from(word.y)
                    && local_y <= f64::from(word.y + word.h);
                let distance = if inside {
                    0.0
                } else {
                    ((wx - local_x).powi(2) + (wy - local_y).powi(2)).sqrt()
                };
                let label = if line_text.chars().count() <= 30 {
                    line_text.clone()
                } else {
                    word.text.trim().to_string()
                };
                if label.is_empty() {
                    continue;
                }
                if best.as_ref().is_none_or(|(d, _)| distance < *d) {
                    best = Some((distance, label));
                }
            }
        }
        best.filter(|(d, _)| *d < 80.0).map(|(_, text)| format!("text \"{}\"", clip(&text, 40)))
    })
    .await
    .ok()
    .flatten()
}

fn position_description(step: &RecordedStep) -> String {
    format!(
        "the element at ({}, {})",
        step.x_norm.unwrap_or(0.0).round() as i64,
        step.y_norm.unwrap_or(0.0).round() as i64
    )
}

fn step_context(step: &RecordedStep) -> String {
    match step.element_description.as_deref() {
        Some(desc) => format!("into {desc}"),
        None => "into the focused field".to_string(),
    }
}

pub(crate) fn step_line(step: &RecordedStep, chinese: bool, parameters: &[SkillParameter]) -> String {
    let target = step
        .element_description
        .clone()
        .unwrap_or_else(|| position_description(step));
    let value = match step.parameter.as_deref() {
        Some(id) if parameters.iter().any(|p| p.id == id) => format!("`{{{{{id}}}}}`"),
        _ => step
            .value
            .as_deref()
            .map(|v| format!("\"{}\"", clip(v, STEP_SUMMARY_LIMIT)))
            .unwrap_or_default(),
    };
    let amount = step.amount.unwrap_or(3);
    if chinese {
        match step.action_type.as_str() {
            "click" => format!("点击 {target}"),
            "double_click" => format!("双击 {target}"),
            "right_click" => format!("右键点击 {target}"),
            "move_mouse" => format!("将鼠标移到 {target}"),
            "drag" => format!("拖动 {target}"),
            "type" => match step.element_description.as_deref() {
                Some(desc) => format!("在 {desc} 中输入 {value}"),
                None => format!("在当前光标处输入 {value}"),
            },
            "key_press" => format!("按下 {value}"),
            "scroll" => format!(
                "向{}滚动 {amount} 格",
                match step.value.as_deref() {
                    Some("up") => "上",
                    Some("left") => "左",
                    Some("right") => "右",
                    _ => "下",
                }
            ),
            "wait" => format!("等待 {} 毫秒", step.amount.unwrap_or(800)),
            other => format!("执行 {other}"),
        }
    } else {
        match step.action_type.as_str() {
            "click" => format!("Click {target}"),
            "double_click" => format!("Double-click {target}"),
            "right_click" => format!("Right-click {target}"),
            "move_mouse" => format!("Move the mouse to {target}"),
            "drag" => format!("Drag {target}"),
            "type" => match step.element_description.as_deref() {
                Some(desc) => format!("Type {value} into {desc}"),
                None => format!("Type {value} at the text cursor"),
            },
            "key_press" => format!("Press {value}"),
            "scroll" => format!(
                "Scroll {} {amount} notches",
                step.value.as_deref().unwrap_or("down")
            ),
            "wait" => format!("Wait {} ms", step.amount.unwrap_or(800)),
            other => format!("Perform {other}"),
        }
    }
}

fn escape_yaml(value: &str) -> String {
    value.replace('\\', "\\\\").replace('"', "\\\"")
}

fn compose_skill_md(name: &str, manifest: &RecordingManifest) -> String {
    let chinese = prefers_chinese(manifest);
    let title = if manifest.task.trim().is_empty() {
        name.to_string()
    } else {
        clip(&manifest.task, 80)
    };
    let mut out = String::new();
    out.push_str("---\n");
    let _ = writeln!(out, "name: {name}");
    let _ = writeln!(out, "description: \"{}\"", escape_yaml(&clip(&manifest.task, 200)));
    out.push_str("version: 0.1.0\n");
    out.push_str("author: sen-recorder\n");
    out.push_str("tags: [recorded, computer-use]\n");
    out.push_str("---\n\n");
    let _ = writeln!(out, "# {title}\n");
    if chinese {
        out.push_str("本技能由桌面录制生成。回放时每一步都会先由本地决策模型在当前屏幕上确认目标，确认后才执行。\n\n");
        out.push_str("## 输入参数\n\n");
    } else {
        out.push_str("Generated from a desktop recording. During replay every step is confirmed on the current screen by the local decision model before it runs.\n\n");
        out.push_str("## Inputs\n\n");
    }
    if manifest.parameters.is_empty() {
        out.push_str(if chinese { "- 无\n" } else { "- None\n" });
    } else {
        for parameter in &manifest.parameters {
            if chinese {
                let _ = writeln!(
                    out,
                    "- `{{{{{}}}}}`：{}（默认值：\"{}\"）",
                    parameter.id,
                    parameter.label,
                    clip(&parameter.default_value, 60)
                );
            } else {
                let _ = writeln!(
                    out,
                    "- `{{{{{}}}}}`: {} (default: \"{}\")",
                    parameter.id,
                    parameter.label,
                    clip(&parameter.default_value, 60)
                );
            }
        }
    }
    out.push_str(if chinese { "\n## 步骤\n\n" } else { "\n## Steps\n\n" });
    for (index, step) in manifest.steps.iter().enumerate() {
        let _ = writeln!(
            out,
            "{}. {}",
            index + 1,
            step_line(step, chinese, &manifest.parameters)
        );
    }
    if chinese {
        out.push_str("\n## 校验\n\n- 最后一步完成后，确认屏幕上出现了录制时的结果；若某一步未生效，回放会暂停并请求确认。\n");
    } else {
        out.push_str("\n## Verification\n\n- After the last step, confirm the screen shows the same result as in the recording; if a step has no effect, the replay pauses and asks for confirmation.\n");
    }
    out
}

async fn identify_parameters(
    client: &DecisionClient,
    manifest: &RecordingManifest,
    chinese: bool,
) -> Result<Vec<(usize, SkillParameter)>> {
    let typed: Vec<(usize, String)> = manifest
        .steps
        .iter()
        .enumerate()
        .filter(|(_, s)| s.action_type == "type")
        .filter_map(|(i, s)| {
            s.value
                .as_deref()
                .map(str::trim)
                .filter(|v| !v.is_empty())
                .map(|v| (i, v.to_string()))
        })
        .collect();
    if typed.is_empty() {
        return Ok(Vec::new());
    }
    let summaries: Vec<String> = manifest
        .steps
        .iter()
        .take(40)
        .map(|s| clip(&step_line(s, false, &[]), 80))
        .collect();
    let question_list = typed
        .iter()
        .enumerate()
        .map(|(n, (index, value))| {
            questions::variable_question(&format!("v{}", n + 1), value, &step_context(&manifest.steps[*index]))
        })
        .collect();
    let request = DecisionRequest {
        state: serde_json::json!({
            "task": clip(&manifest.task, 300),
            "recorded_steps": summaries,
        }),
        questions: question_list,
        images: Vec::new(),
    };
    let outcome = client
        .decide(&request)
        .await
        .map_err(|e| anyhow!("{e}"))?;
    let mut found = Vec::new();
    let mut counter = 0usize;
    for (n, (index, value)) in typed.iter().enumerate() {
        let probability = outcome.yes(&format!("v{}", n + 1)).unwrap_or(0.0);
        if probability < PARAMETER_THRESHOLD {
            continue;
        }
        counter += 1;
        let step = &manifest.steps[*index];
        let label = step
            .target
            .as_ref()
            .map(|t| t.name.trim().to_string())
            .filter(|n| !n.is_empty())
            .unwrap_or_else(|| {
                if chinese {
                    format!("输入 {counter}")
                } else {
                    format!("Input {counter}")
                }
            });
        found.push((
            *index,
            SkillParameter {
                id: format!("input_{counter}"),
                label,
                default_value: value.clone(),
                probability: Some(probability),
            },
        ));
    }
    Ok(found)
}

pub async fn generate(
    config: &Config,
    workspace_dir: &Path,
    name: &str,
    event_tx: &UnboundedSender<RecorderEvent>,
) -> Result<String> {
    let skill_dir = workspace_dir.join("skills").join(name);
    let manifest_path = skill_dir.join("recording.json");
    let data = tokio::fs::read_to_string(&manifest_path)
        .await
        .map_err(|e| anyhow!("recording '{name}' not found: {e}"))?;
    let mut manifest: RecordingManifest =
        serde_json::from_str(&data).map_err(|e| anyhow!("invalid recording '{name}': {e}"))?;

    if manifest.steps.is_empty() {
        bail!("recording contains no steps to generate a skill from");
    }

    let client = DecisionClient::from_config(config);
    client
        .ensure_available()
        .await
        .map_err(|e| anyhow!("{e}"))?;

    let pending: Vec<usize> = manifest
        .steps
        .iter()
        .enumerate()
        .filter(|(_, s)| needs_description(s))
        .map(|(i, _)| i)
        .collect();
    let total = pending.len();
    let _ = event_tx.send(RecorderEvent::status_code(
        RecorderStatus::Generating,
        "skill_annotating",
        format!("describing 0/{total} steps"),
    ));
    for (done, index) in pending.into_iter().enumerate() {
        let step = manifest.steps[index].clone();
        let description = match step.target.as_ref() {
            Some(target) => Some(target.describe()),
            None => ocr_description(&skill_dir, &step).await,
        };
        let description = description.unwrap_or_else(|| position_description(&step));
        manifest.steps[index].element_description = Some(description);
        let _ = event_tx.send(RecorderEvent::status_code(
            RecorderStatus::Generating,
            "skill_annotating",
            format!("describing {}/{total} steps", done + 1),
        ));
    }

    let _ = event_tx.send(RecorderEvent::status_code(
        RecorderStatus::Generating,
        "skill_parameters",
        "identifying inputs that change between runs",
    ));
    let chinese = prefers_chinese(&manifest);
    let parameters = identify_parameters(&client, &manifest, chinese).await?;
    for step in &mut manifest.steps {
        step.parameter = None;
    }
    let mut collected = Vec::with_capacity(parameters.len());
    for (index, parameter) in parameters {
        manifest.steps[index].parameter = Some(parameter.id.clone());
        collected.push(parameter);
    }
    manifest.parameters = collected;

    let _ = event_tx.send(RecorderEvent::status_code(
        RecorderStatus::Generating,
        "skill_drafting",
        "writing SKILL.md",
    ));
    manifest.skill_name = Some(name.to_string());
    let skill_md = compose_skill_md(name, &manifest);

    tokio::fs::write(skill_dir.join("SKILL.md"), skill_md.as_bytes()).await?;
    tokio::fs::write(&manifest_path, serde_json::to_vec_pretty(&manifest)?).await?;

    Ok(name.to_string())
}
