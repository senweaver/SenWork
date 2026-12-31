// SPDX-License-Identifier: MIT
// Copyright (c) 2025-2026 SenWeaver
// Licensed under the MIT License.

use std::sync::Arc;

use super::act::{ApprovedAction, InputAction};
use super::engine::{step_decision, target_detail, Executor, StepOutcome, StepView, StopReason};
use super::recover::RecoverOutcome;
use crate::computer::decision::{questions, ChoiceOption};
use crate::computer::input::core::{ClickButton, ScrollDirection};
use crate::computer::perception::accessibility;
use crate::computer::perception::element::{ElementDescriptor, ElementSource, PixelRect, ScreenElement};
use crate::computer::perception::rank::text_similarity;
use crate::computer::perception::text;
use crate::computer::perception::{rank_elements, RankQuery, ScreenSnapshot};
use crate::computer::recorder::template_match::{self, ReferenceTemplate};
use crate::computer::run::StepDecision;

const MAX_TARGET_ATTEMPTS: u32 = 3;
const RETRY_WAIT_MS: u64 = 700;
const TEXT_CANDIDATE_LIMIT: usize = 80;
const RECORDED_POINT_RADIUS: i32 = 16;
const TEMPLATE_NEAR_PX: f64 = 36.0;

#[derive(Debug, Clone, Copy)]
pub enum CandidateMode {
    Screen,
    RecordedPoint { x: i32, y: i32 },
}

#[derive(Clone)]
pub struct TargetRequest {
    pub step: String,
    pub question_id: &'static str,
    pub action_phrase: String,
    pub target_label: String,
    pub query_text: String,
    pub role: Option<String>,
    pub wants_editable: bool,
    pub editable_only: bool,
    pub prior: Option<(i32, i32)>,
    pub recorded: Option<ElementDescriptor>,
    pub template: Option<Arc<ReferenceTemplate>>,
    pub reference_crop: Option<String>,
    pub monitor_hint: Option<u32>,
    pub mode: CandidateMode,
    pub recover: bool,
}

pub enum TargetAction {
    Click { button: ClickButton, count: u32 },
    Move,
    TypeInto { text: String, replace: bool },
    ScrollAt { direction: ScrollDirection, amount: i32 },
    DragTo { destination: Box<TargetRequest> },
    DragBy { dx: i32, dy: i32 },
}

pub struct ResolvedTarget {
    pub element: ScreenElement,
    pub snapshot: ScreenSnapshot,
    pub decision: StepDecision,
}

pub enum Resolution {
    Found(Box<ResolvedTarget>),
    NoCandidates,
    Outcome(StepOutcome),
}

fn plain_element(name: String, rect: PixelRect, source: ElementSource) -> ScreenElement {
    ScreenElement {
        role: "element".to_string(),
        name,
        value: None,
        automation_id: None,
        class_name: None,
        rect,
        enabled: true,
        focused: false,
        editable: false,
        source,
        evidence: Vec::new(),
    }
}

async fn locate_template(
    template: &Arc<ReferenceTemplate>,
    snapshot: &ScreenSnapshot,
    prior: Option<(f64, f64)>,
) -> Option<(i32, i32, f32)> {
    let template = Arc::clone(template);
    let image = Arc::clone(&snapshot.frame.image);
    let monitor = snapshot.monitor();
    let hit = tokio::task::spawn_blocking(move || template_match::locate_in_frame(&template, &image, prior))
        .await
        .ok()
        .flatten()?;
    let (x, y) = monitor.denormalize(hit.x_norm, hit.y_norm);
    Some((x, y, hit.score))
}

impl Executor {
    async fn collect_candidates(
        &self,
        snapshot: &ScreenSnapshot,
        request: &TargetRequest,
        include_text: bool,
    ) -> Vec<ScreenElement> {
        let limit = self.client.settings().max_candidates;
        let monitor = snapshot.monitor();
        match request.mode {
            CandidateMode::RecordedPoint { x, y } => {
                let mut element = match accessibility::element_at(x, y).await {
                    Some(found) => ScreenElement {
                        role: found.role,
                        name: found.name,
                        value: None,
                        automation_id: found.automation_id,
                        class_name: found.class_name,
                        rect: if found.rect.is_empty() {
                            PixelRect::around(x, y, RECORDED_POINT_RADIUS)
                        } else {
                            found.rect
                        },
                        enabled: true,
                        focused: false,
                        editable: found.editable,
                        source: ElementSource::RecordedPoint,
                        evidence: Vec::new(),
                    },
                    None => plain_element(
                        request.query_text.clone(),
                        PixelRect::around(x, y, RECORDED_POINT_RADIUS),
                        ElementSource::RecordedPoint,
                    ),
                };
                element.evidence.push("at the recorded position".to_string());
                if let Some(recorded) = request.recorded.as_ref().filter(|r| !r.name.is_empty() || !r.role.is_empty()) {
                    let same = recorded.role == element.role
                        && text_similarity(&recorded.name, &element.name) >= 0.999;
                    if same {
                        element.evidence.push("same element as recorded".to_string());
                    } else {
                        element.evidence.push(format!("recorded as {}", recorded.describe()));
                    }
                }
                if let Some(template) = &request.template {
                    match locate_template(template, snapshot, Some(monitor.normalize(x, y))).await {
                        Some((hx, hy, score)) => {
                            let dx = f64::from(hx - x);
                            let dy = f64::from(hy - y);
                            if (dx * dx + dy * dy).sqrt() <= TEMPLATE_NEAR_PX {
                                element
                                    .evidence
                                    .push(format!("looks like the recorded element {score:.2}"));
                            } else {
                                element
                                    .evidence
                                    .push("the recorded element now appears elsewhere".to_string());
                            }
                        }
                        None => element
                            .evidence
                            .push("does not look like the recorded element".to_string()),
                    }
                }
                vec![element]
            }
            CandidateMode::Screen => {
                let mut pool: Vec<ScreenElement> = snapshot
                    .elements
                    .iter()
                    .filter(|e| !request.editable_only || e.editable)
                    .cloned()
                    .collect();
                let mut template_rect: Option<PixelRect> = None;
                if let Some(template) = &request.template {
                    let prior = request.prior.map(|(px, py)| monitor.normalize(px, py));
                    let located = locate_template(template, snapshot, prior)
                        .await
                        .filter(|(x, y, _)| !snapshot.shows_own_window_at(*x, *y));
                    if let Some((x, y, score)) = located {
                        let evidence = format!("looks like the recorded element {score:.2}");
                        let host = pool
                            .iter_mut()
                            .filter(|e| e.rect.contains(x, y))
                            .min_by_key(|e| e.rect.area());
                        match host {
                            Some(element) => {
                                element.evidence.push(evidence);
                                template_rect = Some(element.rect);
                            }
                            None => {
                                let rect = PixelRect::around(x, y, RECORDED_POINT_RADIUS);
                                let mut element = plain_element(
                                    request.query_text.clone(),
                                    rect,
                                    ElementSource::Template,
                                );
                                element.evidence.push(evidence);
                                pool.push(element);
                                template_rect = Some(rect);
                            }
                        }
                    }
                }
                if include_text && !request.editable_only {
                    pool.extend(snapshot.without_own_pixels(
                        text::text_elements(&snapshot.frame, &request.query_text, TEXT_CANDIDATE_LIMIT)
                            .await,
                    ));
                }
                let query = RankQuery {
                    text: &request.query_text,
                    role: request.role.as_deref(),
                    wants_editable: request.wants_editable,
                    prior: request.prior,
                    recorded: request.recorded.as_ref(),
                };
                let mut ranked: Vec<ScreenElement> = rank_elements(pool.clone(), &query, limit)
                    .into_iter()
                    .map(|r| r.element)
                    .collect();
                if let Some(rect) = template_rect {
                    if !ranked.iter().any(|e| e.rect == rect) {
                        if let Some(element) = pool.into_iter().find(|e| e.rect == rect) {
                            ranked.insert(0, element);
                            ranked.truncate(limit);
                        }
                    }
                }
                ranked
            }
        }
    }

    pub(super) async fn resolve_target(&mut self, request: &TargetRequest) -> Resolution {
        let mut attempts = 0u32;
        let mut include_text = false;
        let text_available = crate::computer::sensitive::ocr::ocr_available();
        loop {
            if self.cancel.is_cancelled() {
                return Resolution::Outcome(StepOutcome::Stop(StopReason::Cancelled));
            }
            let snapshot = match self.perceive(request.monitor_hint).await {
                Ok(snapshot) => snapshot,
                Err(reason) => return Resolution::Outcome(StepOutcome::Stop(reason)),
            };
            let candidates = self.collect_candidates(&snapshot, request, include_text).await;
            if candidates.is_empty() {
                if request.editable_only && attempts == 0 {
                    return Resolution::NoCandidates;
                }
                if !include_text && text_available && !request.editable_only {
                    include_text = true;
                    continue;
                }
            } else {
                let monitor = snapshot.monitor();
                let options: Vec<ChoiceOption> = candidates
                    .iter()
                    .enumerate()
                    .map(|(i, c)| ChoiceOption::new(format!("e{}", i + 1), c.option_label(&monitor)))
                    .collect();
                let question = questions::target_question(
                    request.question_id,
                    &request.action_phrase,
                    &request.step,
                    options,
                );
                let extra: Vec<String> = request.reference_crop.iter().cloned().collect();
                let (outcome, effect) = match self
                    .decide(&snapshot, &request.step, vec![question.clone()], &extra, false)
                    .await
                {
                    Ok(result) => result,
                    Err(reason) => return Resolution::Outcome(StepOutcome::Stop(reason)),
                };
                let Some(answer) = outcome.choice(request.question_id) else {
                    return Resolution::Outcome(StepOutcome::Stop(StopReason::Failed {
                        code: "decision_malformed",
                        message: "the decision service returned no target answer".to_string(),
                        detail: None,
                    }));
                };
                if self.accepted(answer) {
                    let index = answer
                        .choice
                        .as_deref()
                        .and_then(|c| c.strip_prefix('e'))
                        .and_then(|n| n.parse::<usize>().ok())
                        .and_then(|n| n.checked_sub(1));
                    if let Some(element) = index.and_then(|i| candidates.get(i)).cloned() {
                        let decision = step_decision("target", &question, answer, &outcome, effect);
                        return Resolution::Found(Box::new(ResolvedTarget {
                            element,
                            snapshot,
                            decision,
                        }));
                    }
                }
                if !include_text && text_available && !request.editable_only {
                    include_text = true;
                    continue;
                }
            }
            attempts += 1;
            if attempts > MAX_TARGET_ATTEMPTS {
                let answer = self
                    .ask_user(
                        "decision_target_missing",
                        format!("could not find {} for: {}", request.target_label, request.step),
                        Some(target_detail(&request.query_text, &request.target_label)),
                    )
                    .await;
                if let Some(outcome) = Self::answer_outcome(answer) {
                    return Resolution::Outcome(outcome);
                }
                attempts = 0;
                include_text = false;
                continue;
            }
            if request.recover {
                let problem = format!("{} was not found on the screen", request.target_label);
                match self.recover(&problem, &request.step, false).await {
                    RecoverOutcome::Retry | RecoverOutcome::Continue => {}
                    RecoverOutcome::AskUser => attempts = MAX_TARGET_ATTEMPTS,
                    RecoverOutcome::Stop(reason) => return Resolution::Outcome(StepOutcome::Stop(reason)),
                }
            } else if let Err(reason) = self.pause(RETRY_WAIT_MS).await {
                return Resolution::Outcome(StepOutcome::Stop(reason));
            }
        }
    }

    pub async fn target_action(&mut self, request: TargetRequest, action: TargetAction) -> StepOutcome {
        let resolved = match self.resolve_target(&request).await {
            Resolution::Found(resolved) => *resolved,
            Resolution::NoCandidates => {
                return StepOutcome::Stop(StopReason::Failed {
                    code: "decision_target_missing",
                    message: format!("no candidates for {}", request.target_label),
                    detail: Some(target_detail(&request.query_text, &request.target_label)),
                });
            }
            Resolution::Outcome(outcome) => return outcome,
        };
        let point = match request.mode {
            CandidateMode::RecordedPoint { x, y } => (x, y),
            CandidateMode::Screen => resolved.element.rect.center(),
        };
        let input = match action {
            TargetAction::Click { button, count } => InputAction::Click {
                x: point.0,
                y: point.1,
                button,
                count,
            },
            TargetAction::Move => InputAction::MoveTo {
                x: point.0,
                y: point.1,
            },
            TargetAction::TypeInto { text, replace } => InputAction::TypeText {
                text,
                focus: if resolved.element.focused {
                    None
                } else {
                    Some(point)
                },
                replace: replace && resolved.element.role != "document",
            },
            TargetAction::ScrollAt { direction, amount } => InputAction::Scroll {
                x: point.0,
                y: point.1,
                direction,
                amount,
            },
            TargetAction::DragBy { dx, dy } => InputAction::Drag {
                from: point,
                to: (point.0 + dx, point.1 + dy),
            },
            TargetAction::DragTo { destination } => {
                let target = match self.resolve_target(&destination).await {
                    Resolution::Found(found) => found.element.rect.center(),
                    Resolution::NoCandidates => {
                        return StepOutcome::Stop(StopReason::Failed {
                            code: "decision_target_missing",
                            message: format!("no candidates for {}", destination.target_label),
                            detail: Some(target_detail(
                                &destination.query_text,
                                &destination.target_label,
                            )),
                        });
                    }
                    Resolution::Outcome(outcome) => return outcome,
                };
                InputAction::Drag {
                    from: point,
                    to: target,
                }
            }
        };
        let view = StepView {
            thought: request.step.clone(),
            element_description: Some(resolved.element.short_label()),
            target_box: Some(resolved.snapshot.normalize_rect(&resolved.element.rect)),
            candidate_source: Some(resolved.element.source.as_str()),
        };
        let approved = ApprovedAction::new(input, resolved.decision);
        match self.execute(approved, &resolved.snapshot, view).await {
            Ok(()) => StepOutcome::Done,
            Err(reason) => StepOutcome::Stop(reason),
        }
    }
}
