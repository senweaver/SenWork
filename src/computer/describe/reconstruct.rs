// SPDX-License-Identifier: MIT
// Copyright (c) 2025-2026 SenWeaver
// Licensed under the MIT License.

use anyhow::{anyhow, Result};
use std::collections::{BTreeSet, HashMap};
use std::path::{Path, PathBuf};
use tokio::sync::mpsc::UnboundedSender;

use super::analysis::{load_analysis, save_analysis, Analysis, AnalysisStep, Confidence};
use crate::computer::activity::events::read_events;
use crate::computer::narration::{load_transcript, NarrationSegment};
use crate::computer::perception::element::clip;
use crate::computer::recorder::skillgen::step_line;
use crate::computer::recorder::types::{RecordedStep, RecordingManifest};
use crate::computer::sensitive::{self, RedactionContext};
use crate::computer::timeline::{self, load_bundle, SessionBundle};
use crate::config::Config;

const MIN_SEGMENT_MS: i64 = 1_500;
const MAX_STEP_LINES: usize = 12;
const MAX_EVIDENCE: usize = 3;
const INTENT_LIMIT: usize = 200;

#[derive(Debug, Clone, serde::Serialize)]
#[serde(tag = "type", rename_all = "snake_case")]
pub enum AnalyzeEvent {
    Progress {
        phase: String,
        #[serde(skip_serializing_if = "Option::is_none")]
        message: Option<String>,
    },
    Analysis {
        analysis: Analysis,
        #[serde(skip_serializing_if = "Option::is_none")]
        redacted_count: Option<usize>,
    },
    Error {
        message: String,
    },
}

pub struct AnalyzeRequest {
    pub dir: PathBuf,
    pub session_id: String,
}

fn emit(tx: &UnboundedSender<AnalyzeEvent>, phase: &str, message: &str) {
    let _ = tx.send(AnalyzeEvent::Progress {
        phase: phase.to_string(),
        message: Some(message.to_string()),
    });
}

fn has_cjk(text: &str) -> bool {
    text.chars()
        .any(|c| matches!(c as u32, 0x3400..=0x4DBF | 0x4E00..=0x9FFF | 0xF900..=0xFAFF))
}

fn first_sentences(segments: &[NarrationSegment]) -> Option<String> {
    let joined = segments
        .iter()
        .map(|s| s.text.trim())
        .filter(|t| !t.is_empty())
        .collect::<Vec<_>>()
        .join(" ");
    if joined.trim().is_empty() {
        return None;
    }
    let mut out = String::new();
    let mut sentences = 0usize;
    for c in joined.chars() {
        out.push(c);
        if matches!(c, '。' | '！' | '？' | '.' | '!' | '?') {
            sentences += 1;
            if sentences >= 2 {
                break;
            }
        }
    }
    Some(clip(&out, INTENT_LIMIT))
}

fn step_confidence(steps: &[&RecordedStep]) -> Confidence {
    if steps.is_empty() {
        return Confidence::Low;
    }
    let anchored = steps.iter().filter(|s| s.target.is_some()).count();
    let described = steps
        .iter()
        .filter(|s| s.element_description.is_some() || s.target.is_some())
        .count();
    if anchored == steps.len() {
        Confidence::High
    } else if described * 2 >= steps.len() {
        Confidence::Medium
    } else {
        Confidence::Low
    }
}

fn step_index_by_seq(dir: &Path) -> HashMap<u64, usize> {
    read_events(dir)
        .into_iter()
        .filter(|e| e.kind.starts_with("input."))
        .filter_map(|e| {
            e.payload
                .get("stepIndex")
                .and_then(|v| v.as_u64())
                .map(|i| (e.seq, i as usize))
        })
        .collect()
}

fn segment_steps(
    bundle: &SessionBundle,
    manifest: &RecordingManifest,
    seq_to_step: &HashMap<u64, usize>,
    chinese: bool,
    narration: &[NarrationSegment],
    redaction: &RedactionContext,
) -> Vec<AnalysisStep> {
    let started = bundle.session.started_at;
    let mut out = Vec::new();
    for segment in &bundle.steps {
        let mut indices: Vec<usize> = segment
            .event_seqs
            .iter()
            .filter_map(|seq| seq_to_step.get(seq).copied())
            .filter(|i| *i < manifest.steps.len())
            .collect();
        indices.sort_unstable();
        indices.dedup();
        let recorded: Vec<&RecordedStep> = indices.iter().map(|i| &manifest.steps[*i]).collect();
        let duration = segment.end_ms - segment.start_ms;
        if recorded.is_empty()
            && segment.urls.is_empty()
            && segment.markers.is_empty()
            && duration < MIN_SEGMENT_MS
        {
            continue;
        }
        let app = segment.app.clone().unwrap_or_default();
        let lines: Vec<String> = recorded
            .iter()
            .take(MAX_STEP_LINES)
            .map(|s| step_line(s, chinese, &manifest.parameters))
            .collect();
        let title = match (lines.first(), lines.len()) {
            (Some(first), 1) => first.clone(),
            (Some(first), n) => {
                if chinese {
                    format!("{} 等 {} 个操作", clip(first, 50), n)
                } else {
                    format!("{} (+{} more)", clip(first, 50), n - 1)
                }
            }
            (None, _) => match segment.hosts.first() {
                Some(host) if chinese => format!("浏览 {host}"),
                Some(host) => format!("Browse {host}"),
                None if chinese => {
                    format!("使用 {}", if app.is_empty() { "桌面" } else { app.as_str() })
                }
                None => format!(
                    "Use {}",
                    if app.is_empty() { "the desktop" } else { app.as_str() }
                ),
            },
        };
        let start_ms = (segment.start_ms - started).max(0);
        let end_ms = (segment.end_ms - started).max(start_ms);
        let spoken: Vec<String> = narration
            .iter()
            .filter(|n| n.at_ms >= start_ms && n.at_ms <= end_ms)
            .map(|n| clip(n.text.trim(), 120))
            .filter(|t| !t.is_empty())
            .take(2)
            .collect();
        let mut detail = lines.join(if chinese { "；" } else { "; " });
        if !spoken.is_empty() {
            if !detail.is_empty() {
                detail.push_str(if chinese { "。" } else { ". " });
            }
            detail.push_str(&if chinese {
                format!("旁白：{}", spoken.join(" "))
            } else {
                format!("Narration: {}", spoken.join(" "))
            });
        }
        let mut evidence: Vec<String> = Vec::new();
        evidence.extend(segment.titles.iter().take(MAX_EVIDENCE).cloned());
        evidence.extend(segment.urls.iter().take(MAX_EVIDENCE).cloned());
        evidence.extend(segment.markers.iter().take(MAX_EVIDENCE).cloned());
        out.push(AnalysisStep {
            id: format!("s{}", out.len() + 1),
            title: redaction.redact_text(&title),
            detail: redaction.redact_text(&detail),
            start_ms: Some(start_ms),
            end_ms: Some(end_ms),
            apps: if app.is_empty() { Vec::new() } else { vec![app] },
            evidence: evidence
                .into_iter()
                .map(|e| redaction.redact_text(&clip(&e, 160)))
                .collect(),
            confidence: step_confidence(&recorded),
        });
    }
    out
}

fn manifest_steps(manifest: &RecordingManifest, chinese: bool, redaction: &RedactionContext) -> Vec<AnalysisStep> {
    let mut groups: Vec<(String, Vec<&RecordedStep>)> = Vec::new();
    for step in &manifest.steps {
        let window = step
            .target
            .as_ref()
            .and_then(|t| t.window_title.clone().or_else(|| t.process.clone()))
            .unwrap_or_default();
        match groups.last_mut() {
            Some((current, items)) if *current == window => items.push(step),
            _ => groups.push((window, vec![step])),
        }
    }
    groups
        .into_iter()
        .enumerate()
        .map(|(i, (window, items))| {
            let lines: Vec<String> = items
                .iter()
                .take(MAX_STEP_LINES)
                .map(|s| step_line(s, chinese, &manifest.parameters))
                .collect();
            let title = match (lines.first(), lines.len()) {
                (Some(first), 1) => first.clone(),
                (Some(first), n) if chinese => format!("{} 等 {} 个操作", clip(first, 50), n),
                (Some(first), n) => format!("{} (+{} more)", clip(first, 50), n - 1),
                (None, _) => window.clone(),
            };
            AnalysisStep {
                id: format!("s{}", i + 1),
                title: redaction.redact_text(&title),
                detail: redaction.redact_text(&lines.join(if chinese { "；" } else { "; " })),
                start_ms: None,
                end_ms: None,
                apps: Vec::new(),
                evidence: if window.is_empty() {
                    Vec::new()
                } else {
                    vec![redaction.redact_text(&clip(&window, 160))]
                },
                confidence: step_confidence(&items),
            }
        })
        .collect()
}

pub async fn run_analyze(
    config: &Config,
    workspace_dir: &Path,
    request: AnalyzeRequest,
    tx: &UnboundedSender<AnalyzeEvent>,
) -> Result<Analysis> {
    let AnalyzeRequest { dir, session_id } = request;
    emit(tx, "start", "Reconstructing the session…");

    if crate::computer::narration::transcribe::has_pending_transcription(&dir) {
        emit(tx, "working", "Transcribing narration…");
        let started_epoch = read_events(&dir).first().map(|e| e.epoch).unwrap_or(0);
        if let Err(e) =
            crate::computer::narration::transcribe::transcribe_recording(config, &dir, started_epoch)
                .await
        {
            tracing::warn!("pre-analysis narration transcription failed: {e}");
        }
    }

    let manifest: RecordingManifest = {
        let data = tokio::fs::read_to_string(dir.join("recording.json"))
            .await
            .map_err(|e| anyhow!("recording '{session_id}' not found: {e}"))?;
        serde_json::from_str(&data).map_err(|e| anyhow!("invalid recording '{session_id}': {e}"))?
    };

    if !timeline::is_processed(&dir) {
        emit(tx, "working", "Building the timeline…");
        timeline::process_recording(&dir, &session_id, &manifest.task).await?;
    }

    emit(tx, "working", "Checking for sensitive details…");
    let advanced = sensitive::load_privacy_settings(workspace_dir).advanced_protection;
    let scan_dir = dir.clone();
    let scan_session = session_id.clone();
    let redaction = tokio::task::spawn_blocking(move || {
        sensitive::build_redaction(&scan_dir, &scan_session, advanced)
    })
    .await
    .map_err(|e| anyhow!("sensitive scan task failed: {e}"))?;

    emit(tx, "working", "Grouping actions into steps…");
    let narration = load_transcript(&dir)
        .map(|t| t.segments)
        .unwrap_or_default();
    let bundle = load_bundle(&dir);
    let chinese = has_cjk(&manifest.task)
        || narration.iter().any(|n| has_cjk(&n.text))
        || manifest
            .steps
            .iter()
            .filter_map(|s| s.element_description.as_deref())
            .any(has_cjk);
    let mut steps = match bundle.as_ref() {
        Some(bundle) => {
            let seq_to_step = step_index_by_seq(&dir);
            segment_steps(bundle, &manifest, &seq_to_step, chinese, &narration, &redaction)
        }
        None => Vec::new(),
    };
    if steps.is_empty() {
        steps = manifest_steps(&manifest, chinese, &redaction);
    }

    let apps: Vec<String> = steps
        .iter()
        .flat_map(|s| s.apps.iter().cloned())
        .collect::<BTreeSet<_>>()
        .into_iter()
        .collect();
    let (intent, intent_confidence, rationale) = match first_sentences(&narration) {
        Some(spoken) => (
            spoken,
            Confidence::High,
            if chinese {
                "根据录制时的旁白归纳".to_string()
            } else {
                "Summarized from the narration recorded with the session".to_string()
            },
        ),
        None if !manifest.task.trim().is_empty() => (
            clip(&manifest.task, INTENT_LIMIT),
            Confidence::Medium,
            if chinese {
                "根据录制前填写的任务描述".to_string()
            } else {
                "Taken from the task description entered before recording".to_string()
            },
        ),
        None => (
            if chinese {
                format!(
                    "在 {} 中完成 {} 个操作",
                    if apps.is_empty() { "桌面".to_string() } else { apps.join("、") },
                    manifest.steps.len()
                )
            } else {
                format!(
                    "Complete {} actions in {}",
                    manifest.steps.len(),
                    if apps.is_empty() { "the desktop".to_string() } else { apps.join(", ") }
                )
            },
            Confidence::Low,
            if chinese {
                "根据录制到的应用与操作推断".to_string()
            } else {
                "Inferred from the recorded applications and actions".to_string()
            },
        ),
    };
    let title = if manifest.task.trim().is_empty() {
        clip(&intent, 60)
    } else {
        clip(&manifest.task, 60)
    };

    let prior = load_analysis(&dir);
    let analysis = Analysis {
        version: 1,
        session_id: session_id.clone(),
        revision: prior.as_ref().map(|p| p.revision + 1).unwrap_or(1),
        created_at: chrono::Utc::now().timestamp_millis(),
        narration_source_updated_at: crate::computer::narration::transcript_updated_at(&dir),
        title: redaction.redact_text(&title),
        intent: redaction.redact_text(&intent),
        intent_confidence,
        intent_rationale: rationale,
        steps,
        feedback_log: prior.as_ref().map(|p| p.feedback_log.clone()).unwrap_or_default(),
        approved: false,
        approved_at: None,
    };
    save_analysis(&dir, &analysis)?;

    let redacted_count = redaction
        .report
        .as_ref()
        .map(|r| r.total_findings)
        .filter(|n| *n > 0);
    if let Some(report) = redaction.report.as_ref() {
        sensitive::save_report(&dir, Some(report));
    }
    emit(tx, "done", "Analysis ready.");
    let _ = tx.send(AnalyzeEvent::Analysis {
        analysis: analysis.clone(),
        redacted_count,
    });
    Ok(analysis)
}
