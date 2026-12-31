// SPDX-License-Identifier: MIT
// Copyright (c) 2025-2026 SenWeaver
// Licensed under the MIT License.

use serde::ser::{SerializeMap, Serializer};
use serde::Serialize;
use std::collections::HashMap;

#[derive(Debug, Clone)]
pub struct ChoiceOption {
    pub id: String,
    pub description: String,
}

impl ChoiceOption {
    pub fn new(id: impl Into<String>, description: impl Into<String>) -> Self {
        Self {
            id: id.into(),
            description: description.into(),
        }
    }
}

#[derive(Debug, Clone)]
pub enum QuestionKind {
    Choice(Vec<ChoiceOption>),
    YesNo,
}

#[derive(Debug, Clone)]
pub struct Question {
    pub id: String,
    pub instructions: String,
    pub kind: QuestionKind,
}

impl Question {
    pub fn choice(
        id: impl Into<String>,
        instructions: impl Into<String>,
        options: Vec<ChoiceOption>,
    ) -> Self {
        Self {
            id: id.into(),
            instructions: instructions.into(),
            kind: QuestionKind::Choice(options),
        }
    }

    pub fn yes_no(id: impl Into<String>, instructions: impl Into<String>) -> Self {
        Self {
            id: id.into(),
            instructions: instructions.into(),
            kind: QuestionKind::YesNo,
        }
    }

    pub fn option_description(&self, option_id: &str) -> Option<&str> {
        match &self.kind {
            QuestionKind::Choice(options) => options
                .iter()
                .find(|o| o.id == option_id)
                .map(|o| o.description.as_str()),
            QuestionKind::YesNo => None,
        }
    }
}

#[derive(Debug, Clone, Default)]
pub struct DecisionRequest {
    pub state: serde_json::Value,
    pub questions: Vec<Question>,
    pub images: Vec<String>,
}

#[derive(Debug, Clone, Default)]
pub struct WireControls {
    pub think_mode: Option<String>,
    pub gate: Option<f64>,
    pub think_budget: Option<u32>,
}

impl WireControls {
    fn is_empty(&self) -> bool {
        self.think_mode.is_none() && self.gate.is_none() && self.think_budget.is_none()
    }
}

#[derive(Debug, Clone)]
pub struct ChoiceAnswer {
    pub choice: Option<String>,
    pub confidence: f64,
    pub probabilities: Vec<(String, f64)>,
    pub none_probability: Option<f64>,
}

impl ChoiceAnswer {
    pub fn probability_of(&self, id: &str) -> f64 {
        self.probabilities
            .iter()
            .find(|(k, _)| k == id)
            .map(|(_, p)| *p)
            .unwrap_or(0.0)
    }

    pub fn ranked(&self) -> Vec<(String, f64)> {
        let mut ranked = self.probabilities.clone();
        ranked.sort_by(|a, b| b.1.partial_cmp(&a.1).unwrap_or(std::cmp::Ordering::Equal));
        ranked
    }
}

#[derive(Debug, Clone)]
pub enum Answer {
    Choice(ChoiceAnswer),
    YesNo(f64),
}

struct CriteriaMap<'a>(&'a [ChoiceOption]);

impl Serialize for CriteriaMap<'_> {
    fn serialize<S: Serializer>(&self, serializer: S) -> Result<S::Ok, S::Error> {
        let mut map = serializer.serialize_map(Some(self.0.len()))?;
        for option in self.0 {
            map.serialize_entry(&option.id, &option.description)?;
        }
        map.end()
    }
}

struct WireQuestion<'a>(&'a Question);

impl Serialize for WireQuestion<'_> {
    fn serialize<S: Serializer>(&self, serializer: S) -> Result<S::Ok, S::Error> {
        match &self.0.kind {
            QuestionKind::Choice(options) => {
                let mut map = serializer.serialize_map(Some(3))?;
                map.serialize_entry("type", "choice")?;
                map.serialize_entry("instructions", &self.0.instructions)?;
                map.serialize_entry("criteria", &CriteriaMap(options))?;
                map.end()
            }
            QuestionKind::YesNo => {
                let mut map = serializer.serialize_map(Some(2))?;
                map.serialize_entry("type", "noul")?;
                map.serialize_entry("instructions", &self.0.instructions)?;
                map.end()
            }
        }
    }
}

struct QuestionsMap<'a>(&'a [Question]);

impl Serialize for QuestionsMap<'_> {
    fn serialize<S: Serializer>(&self, serializer: S) -> Result<S::Ok, S::Error> {
        let mut map = serializer.serialize_map(Some(self.0.len()))?;
        for question in self.0 {
            map.serialize_entry(&question.id, &WireQuestion(question))?;
        }
        map.end()
    }
}

struct WireBody<'a> {
    state: &'a serde_json::Value,
    questions: &'a [Question],
    images: &'a [String],
    controls: &'a WireControls,
}

impl Serialize for WireBody<'_> {
    fn serialize<S: Serializer>(&self, serializer: S) -> Result<S::Ok, S::Error> {
        let mut map = serializer.serialize_map(None)?;
        map.serialize_entry("state", self.state)?;
        map.serialize_entry("questions", &QuestionsMap(self.questions))?;
        if !self.images.is_empty() {
            map.serialize_entry("images", self.images)?;
        }
        if !self.controls.is_empty() {
            if let Some(mode) = &self.controls.think_mode {
                map.serialize_entry("think_mode", mode)?;
            }
            if let Some(gate) = self.controls.gate {
                map.serialize_entry("gate", &gate)?;
            }
            if let Some(budget) = self.controls.think_budget {
                map.serialize_entry("think_budget", &budget)?;
            }
        }
        map.end()
    }
}

pub fn encode_body(
    state: &serde_json::Value,
    questions: &[Question],
    images: &[String],
    controls: &WireControls,
) -> Result<Vec<u8>, String> {
    serde_json::to_vec(&WireBody {
        state,
        questions,
        images,
        controls,
    })
    .map_err(|e| format!("failed to encode the decision request: {e}"))
}

fn number(value: Option<&serde_json::Value>) -> Option<f64> {
    let raw = value?;
    let parsed = match raw {
        serde_json::Value::Number(n) => n.as_f64(),
        serde_json::Value::String(s) => s.trim().parse::<f64>().ok(),
        _ => None,
    }?;
    parsed.is_finite().then_some(parsed)
}

fn choice_confidence(max_probability: f64, option_count: usize) -> f64 {
    if option_count <= 1 {
        return 1.0;
    }
    let n = option_count as f64;
    ((max_probability - 1.0 / n) / (1.0 - 1.0 / n)).clamp(0.0, 1.0)
}

fn decode_choice(raw: &serde_json::Value, options: &[ChoiceOption]) -> Result<ChoiceAnswer, String> {
    let declared = raw
        .get("choice")
        .or_else(|| raw.get("label"))
        .or_else(|| raw.get("answer"));
    let declared_choice = match declared {
        Some(serde_json::Value::String(s)) => {
            let trimmed = s.trim();
            options
                .iter()
                .find(|o| o.id == trimmed)
                .map(|o| Some(o.id.clone()))
        }
        Some(serde_json::Value::Null) => Some(None),
        _ => None,
    };

    let mut probabilities: Vec<(String, f64)> = Vec::with_capacity(options.len());
    let mut has_probabilities = false;
    if let Some(map) = raw.get("probabilities").and_then(|v| v.as_object()) {
        for option in options {
            let p = number(map.get(&option.id)).unwrap_or(0.0).max(0.0);
            if map.contains_key(&option.id) {
                has_probabilities = true;
            }
            probabilities.push((option.id.clone(), p));
        }
    }
    if !has_probabilities {
        probabilities.clear();
        let chosen = declared_choice.clone().flatten();
        let Some(chosen) = chosen else {
            return Err("choice answer has neither probabilities nor a listed option".to_string());
        };
        let confidence = number(raw.get("confidence")).unwrap_or(1.0).clamp(0.0, 1.0);
        let others = options.len().saturating_sub(1).max(1) as f64;
        for option in options {
            let p = if option.id == chosen {
                confidence
            } else {
                (1.0 - confidence) / others
            };
            probabilities.push((option.id.clone(), p));
        }
    }
    let total: f64 = probabilities.iter().map(|(_, p)| *p).sum();
    if total > 0.0 {
        for entry in &mut probabilities {
            entry.1 /= total;
        }
    }

    let argmax = probabilities
        .iter()
        .max_by(|a, b| a.1.partial_cmp(&b.1).unwrap_or(std::cmp::Ordering::Equal))
        .map(|(id, p)| (id.clone(), *p));
    let choice = match declared_choice {
        Some(choice) => choice,
        None => argmax.as_ref().map(|(id, _)| id.clone()),
    };
    let max_probability = argmax.map(|(_, p)| p).unwrap_or(0.0);
    let confidence = number(raw.get("confidence"))
        .map(|c| c.clamp(0.0, 1.0))
        .unwrap_or_else(|| choice_confidence(max_probability, options.len()));
    let none_probability = number(raw.get("none_probability")).map(|p| p.clamp(0.0, 1.0));

    Ok(ChoiceAnswer {
        choice,
        confidence,
        probabilities,
        none_probability,
    })
}

fn decode_yes_no(raw: &serde_json::Value) -> Result<f64, String> {
    if let Some(p) = number(Some(raw)) {
        return Ok(p.clamp(0.0, 1.0));
    }
    let direct = number(raw.get("noul"))
        .or_else(|| number(raw.get("probability")))
        .or_else(|| number(raw.get("yes")));
    if let Some(p) = direct {
        return Ok(p.clamp(0.0, 1.0));
    }
    if let Some(map) = raw.get("probabilities").and_then(|v| v.as_object()) {
        if let Some(p) = number(map.get("yes")).or_else(|| number(map.get("true"))) {
            return Ok(p.clamp(0.0, 1.0));
        }
        if let Some(p) = number(map.get("no")).or_else(|| number(map.get("false"))) {
            return Ok((1.0 - p).clamp(0.0, 1.0));
        }
    }
    match raw.get("noul").or_else(|| raw.get("answer")) {
        Some(serde_json::Value::Bool(b)) => Ok(if *b { 1.0 } else { 0.0 }),
        _ => Err("yes/no answer has no probability".to_string()),
    }
}

pub fn decode_answers(
    body: &serde_json::Value,
    questions: &[Question],
) -> Result<HashMap<String, Answer>, String> {
    let answers = body.get("answers").unwrap_or(body);
    let mut out = HashMap::with_capacity(questions.len());
    for question in questions {
        let raw = answers
            .get(&question.id)
            .ok_or_else(|| format!("the decision service returned no answer for '{}'", question.id))?;
        let answer = match &question.kind {
            QuestionKind::Choice(options) => Answer::Choice(
                decode_choice(raw, options).map_err(|e| format!("{}: {e}", question.id))?,
            ),
            QuestionKind::YesNo => {
                Answer::YesNo(decode_yes_no(raw).map_err(|e| format!("{}: {e}", question.id))?)
            }
        };
        out.insert(question.id.clone(), answer);
    }
    Ok(out)
}
