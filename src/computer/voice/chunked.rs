// SPDX-License-Identifier: MIT
// Copyright (c) 2025-2026 SenWeaver
// Licensed under the MIT License.

use std::collections::VecDeque;
use std::time::{Duration, Instant};

use anyhow::Result;
use tokio::sync::mpsc;

use super::{RealtimeAsrSession, SessionCommand, SessionOptions, VoiceEvent, VOICE_SAMPLE_RATE};
use crate::config::TranscriptionConfig;

const FRAME_MS: usize = 20;
const FRAME_BYTES: usize = (VOICE_SAMPLE_RATE as usize / 1000) * FRAME_MS * 2;
const PRE_ROLL_MS: usize = 300;
const ONSET_MS: usize = 100;
const MIN_SPEECH_MS: usize = 250;
const MAX_SEGMENT_MS: usize = 30_000;
const NOISE_FLOOR_INIT_DB: f32 = -60.0;
const NOISE_FLOOR_MIN_DB: f32 = -90.0;
const THRESHOLD_MARGIN_DB: f32 = 10.0;
const THRESHOLD_FLOOR_DB: f32 = -52.0;
const THRESHOLD_CEIL_DB: f32 = -22.0;
const MAX_SESSION: Duration = Duration::from_secs(15 * 60);
const DRAIN_TIMEOUT: Duration = Duration::from_secs(60);
const MAX_CONSECUTIVE_FAILURES: usize = 3;
const COMMAND_QUEUE: usize = 512;
const EVENT_QUEUE: usize = 128;
const SEGMENT_QUEUE: usize = 32;
const PROBE_SILENCE_MS: usize = 1000;

#[derive(Debug, Clone)]
pub struct Params {
    pub transcription: TranscriptionConfig,
    pub sentence_silence_ms: u32,
}

impl Params {
    pub fn from_config(transcription: &TranscriptionConfig, options: &SessionOptions) -> Self {
        Self {
            transcription: transcription.clone(),
            sentence_silence_ms: options.sentence_silence_ms,
        }
    }
}

pub fn encode_wav(pcm: &[u8], sample_rate: u32) -> Vec<u8> {
    let data_len = pcm.len() as u32;
    let byte_rate = sample_rate * 2;
    let mut buf = Vec::with_capacity(44 + pcm.len());
    buf.extend_from_slice(b"RIFF");
    buf.extend_from_slice(&(36 + data_len).to_le_bytes());
    buf.extend_from_slice(b"WAVE");
    buf.extend_from_slice(b"fmt ");
    buf.extend_from_slice(&16u32.to_le_bytes());
    buf.extend_from_slice(&1u16.to_le_bytes());
    buf.extend_from_slice(&1u16.to_le_bytes());
    buf.extend_from_slice(&sample_rate.to_le_bytes());
    buf.extend_from_slice(&byte_rate.to_le_bytes());
    buf.extend_from_slice(&2u16.to_le_bytes());
    buf.extend_from_slice(&16u16.to_le_bytes());
    buf.extend_from_slice(b"data");
    buf.extend_from_slice(&data_len.to_le_bytes());
    buf.extend_from_slice(pcm);
    buf
}

fn frame_db(frame: &[u8]) -> f32 {
    let mut sum = 0f64;
    let mut count = 0usize;
    for chunk in frame.chunks_exact(2) {
        let sample = f64::from(i16::from_le_bytes([chunk[0], chunk[1]])) / 32768.0;
        sum += sample * sample;
        count += 1;
    }
    if count == 0 {
        return NOISE_FLOOR_MIN_DB;
    }
    let rms = (sum / count as f64).sqrt();
    if rms <= 1e-6 {
        NOISE_FLOOR_MIN_DB
    } else {
        (20.0 * rms.log10()) as f32
    }
}

struct Segmenter {
    silence_limit_ms: usize,
    leftover: Vec<u8>,
    pre_roll: VecDeque<Vec<u8>>,
    onset: Vec<Vec<u8>>,
    segment: Vec<u8>,
    in_speech: bool,
    speech_ms: usize,
    silence_run_ms: usize,
    noise_db: f32,
}

impl Segmenter {
    fn new(silence_limit_ms: u32) -> Self {
        Self {
            silence_limit_ms: silence_limit_ms as usize,
            leftover: Vec::with_capacity(FRAME_BYTES),
            pre_roll: VecDeque::with_capacity(PRE_ROLL_MS / FRAME_MS + 1),
            onset: Vec::new(),
            segment: Vec::new(),
            in_speech: false,
            speech_ms: 0,
            silence_run_ms: 0,
            noise_db: NOISE_FLOOR_INIT_DB,
        }
    }

    fn threshold_db(&self) -> f32 {
        (self.noise_db + THRESHOLD_MARGIN_DB).clamp(THRESHOLD_FLOOR_DB, THRESHOLD_CEIL_DB)
    }

    fn push(&mut self, chunk: &[u8]) -> Vec<Vec<u8>> {
        let mut completed = Vec::new();
        let mut data: Vec<u8> = Vec::with_capacity(self.leftover.len() + chunk.len());
        data.extend_from_slice(&self.leftover);
        data.extend_from_slice(chunk);
        self.leftover.clear();
        let full = data.len() / FRAME_BYTES * FRAME_BYTES;
        self.leftover.extend_from_slice(&data[full..]);
        for frame in data[..full].chunks_exact(FRAME_BYTES) {
            if let Some(segment) = self.feed(frame) {
                completed.push(segment);
            }
        }
        completed
    }

    fn feed(&mut self, frame: &[u8]) -> Option<Vec<u8>> {
        let level = frame_db(frame);
        let voiced = level > self.threshold_db();
        if !voiced || !self.in_speech {
            let rate = if level < self.noise_db { 0.3 } else { 0.02 };
            self.noise_db = (self.noise_db + (level - self.noise_db) * rate).max(NOISE_FLOOR_MIN_DB);
        }
        if self.in_speech {
            self.segment.extend_from_slice(frame);
            if voiced {
                self.speech_ms += FRAME_MS;
                self.silence_run_ms = 0;
            } else {
                self.silence_run_ms += FRAME_MS;
            }
            let duration_ms = self.segment.len() / FRAME_BYTES * FRAME_MS;
            if self.silence_run_ms >= self.silence_limit_ms || duration_ms >= MAX_SEGMENT_MS {
                return self.close_segment();
            }
            return None;
        }
        if voiced {
            self.onset.push(frame.to_vec());
            if self.onset.len() * FRAME_MS >= ONSET_MS {
                self.in_speech = true;
                self.speech_ms = self.onset.len() * FRAME_MS;
                self.silence_run_ms = 0;
                self.segment.clear();
                for pre in self.pre_roll.drain(..) {
                    self.segment.extend_from_slice(&pre);
                }
                for onset in self.onset.drain(..) {
                    self.segment.extend_from_slice(&onset);
                }
            }
            return None;
        }
        for onset in self.onset.drain(..) {
            self.pre_roll.push_back(onset);
        }
        self.pre_roll.push_back(frame.to_vec());
        while self.pre_roll.len() * FRAME_MS > PRE_ROLL_MS {
            self.pre_roll.pop_front();
        }
        None
    }

    fn close_segment(&mut self) -> Option<Vec<u8>> {
        self.in_speech = false;
        self.onset.clear();
        self.pre_roll.clear();
        let speech_ms = self.speech_ms;
        self.speech_ms = 0;
        self.silence_run_ms = 0;
        let segment = std::mem::take(&mut self.segment);
        if speech_ms < MIN_SPEECH_MS {
            return None;
        }
        Some(segment)
    }

    fn flush(&mut self) -> Option<Vec<u8>> {
        if !self.in_speech {
            return None;
        }
        self.close_segment()
    }
}

fn duration_ms(pcm: &[u8]) -> u64 {
    (pcm.len() as u64 * 1000) / (u64::from(VOICE_SAMPLE_RATE) * 2)
}

async fn transcribe_worker(
    transcription: TranscriptionConfig,
    mut segments: mpsc::Receiver<Vec<u8>>,
    event_tx: mpsc::Sender<VoiceEvent>,
) {
    let mut failures = 0usize;
    while let Some(pcm) = segments.recv().await {
        let wav = encode_wav(&pcm, VOICE_SAMPLE_RATE);
        match crate::channels::pipeline::transcription::transcribe_audio(
            wav,
            "segment.wav",
            &transcription,
        )
        .await
        {
            Ok(text) => {
                failures = 0;
                let trimmed = text.trim();
                if trimmed.is_empty()
                    || !crate::computer::narration::transcribe::is_meaningful_text(trimmed)
                {
                    continue;
                }
                if event_tx
                    .send(VoiceEvent::Final {
                        text: trimmed.to_string(),
                        begin_ms: None,
                        end_ms: None,
                    })
                    .await
                    .is_err()
                {
                    return;
                }
            }
            Err(e) => {
                failures += 1;
                let event = if failures >= MAX_CONSECUTIVE_FAILURES {
                    VoiceEvent::Error {
                        code: "TranscribeFailed".into(),
                        message: format!("speech transcription keeps failing: {e}"),
                    }
                } else {
                    VoiceEvent::Warning {
                        code: "TranscribeFailed".into(),
                        message: e.to_string(),
                    }
                };
                let fatal = matches!(event, VoiceEvent::Error { .. });
                if event_tx.send(event).await.is_err() || fatal {
                    return;
                }
            }
        }
    }
}

pub fn open_session(params: Params) -> RealtimeAsrSession {
    let (command_tx, command_rx) = mpsc::channel(COMMAND_QUEUE);
    let (event_tx, event_rx) = mpsc::channel(EVENT_QUEUE);
    tokio::spawn(drive(params, command_rx, event_tx));
    RealtimeAsrSession {
        commands: command_tx,
        events: event_rx,
    }
}

async fn drive(
    params: Params,
    mut command_rx: mpsc::Receiver<SessionCommand>,
    event_tx: mpsc::Sender<VoiceEvent>,
) {
    if event_tx.send(VoiceEvent::Ready).await.is_err() {
        return;
    }
    let (segment_tx, segment_rx) = mpsc::channel::<Vec<u8>>(SEGMENT_QUEUE);
    let worker = tokio::spawn(transcribe_worker(
        params.transcription.clone(),
        segment_rx,
        event_tx.clone(),
    ));
    let mut segmenter = Segmenter::new(params.sentence_silence_ms);
    let session_deadline = tokio::time::Instant::now() + MAX_SESSION;
    let mut finished_cleanly = false;

    loop {
        tokio::select! {
            command = command_rx.recv() => {
                match command {
                    Some(SessionCommand::Audio(chunk)) => {
                        for segment in segmenter.push(&chunk) {
                            let ms = duration_ms(&segment);
                            if event_tx.send(VoiceEvent::Segment { duration_ms: ms }).await.is_err() {
                                worker.abort();
                                return;
                            }
                            let _ = segment_tx.send(segment).await;
                        }
                    }
                    Some(SessionCommand::Finish) => {
                        if let Some(segment) = segmenter.flush() {
                            let ms = duration_ms(&segment);
                            let _ = event_tx.send(VoiceEvent::Segment { duration_ms: ms }).await;
                            let _ = segment_tx.send(segment).await;
                        }
                        finished_cleanly = true;
                        break;
                    }
                    Some(SessionCommand::Cancel) | None => {
                        break;
                    }
                }
            }
            _ = tokio::time::sleep_until(session_deadline) => {
                if let Some(segment) = segmenter.flush() {
                    let ms = duration_ms(&segment);
                    let _ = event_tx.send(VoiceEvent::Segment { duration_ms: ms }).await;
                    let _ = segment_tx.send(segment).await;
                }
                finished_cleanly = true;
                break;
            }
        }
    }

    drop(segment_tx);
    if finished_cleanly {
        let abort = worker.abort_handle();
        if tokio::time::timeout(DRAIN_TIMEOUT, worker).await.is_err() {
            abort.abort();
        }
    } else {
        worker.abort();
    }
    let _ = event_tx.send(VoiceEvent::Closed).await;
}

pub async fn probe(params: Params) -> Result<u64> {
    let started = Instant::now();
    let silence = vec![0u8; (VOICE_SAMPLE_RATE as usize / 1000) * PROBE_SILENCE_MS * 2];
    let wav = encode_wav(&silence, VOICE_SAMPLE_RATE);
    crate::channels::pipeline::transcription::transcribe_audio(
        wav,
        "probe.wav",
        &params.transcription,
    )
    .await?;
    Ok(started.elapsed().as_millis() as u64)
}
