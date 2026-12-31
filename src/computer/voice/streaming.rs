// SPDX-License-Identifier: MIT
// Copyright (c) 2025-2026 SenWeaver
// Licensed under the MIT License.

use std::time::{Duration, Instant};

use anyhow::{anyhow, Result};
use futures_util::{SinkExt, StreamExt};
use tokio::sync::mpsc;
use tokio_tungstenite::tungstenite::{self, Message};

use super::{RealtimeAsrSession, SessionCommand, VoiceError, VoiceEvent};
use crate::services::proxy::runtime::ProxiedWsStream;

const START_TIMEOUT: Duration = Duration::from_secs(10);
const FINISH_TIMEOUT: Duration = Duration::from_secs(8);
const IDLE_TIMEOUT: Duration = Duration::from_secs(90);
const MAX_SESSION: Duration = Duration::from_secs(15 * 60);
const PROBE_DRAIN: Duration = Duration::from_secs(3);
const COMMAND_QUEUE: usize = 512;
const EVENT_QUEUE: usize = 128;
const MAX_PENDING_AUDIO_BYTES: usize = 320_000;

pub enum ProtocolEvent {
    Ready,
    Partial {
        text: String,
        begin_ms: Option<u64>,
    },
    Final {
        text: String,
        begin_ms: Option<u64>,
        end_ms: Option<u64>,
    },
    Warning {
        code: String,
        message: String,
    },
    Send(Message),
    Finished,
    Failed {
        code: String,
        message: String,
    },
}

pub trait StreamingProtocol: Send + 'static {
    fn display_name(&self) -> &'static str;

    fn service_key(&self) -> &'static str;

    fn url(&self) -> String;

    fn headers(&self) -> Vec<(String, String)>;

    fn ready_on_connect(&self) -> bool;

    fn start_frames(&mut self) -> Vec<Message>;

    fn audio_frame(&mut self, pcm: &[u8]) -> Option<Message>;

    fn finish_frames(&mut self) -> Vec<Message>;

    fn keepalive(&self) -> Option<(Duration, Message)>;

    fn parse(&mut self, text: &str) -> Vec<ProtocolEvent>;
}

fn classify_connect_error(display_name: &str, err: anyhow::Error) -> anyhow::Error {
    let status = err
        .chain()
        .find_map(|cause| cause.downcast_ref::<tungstenite::Error>())
        .and_then(|e| match e {
            tungstenite::Error::Http(response) => Some(response.status()),
            _ => None,
        });
    let code = match status.map(|s| s.as_u16()) {
        Some(401) | Some(403) => "InvalidApiKey",
        Some(429) => "Throttling",
        _ => "ConnectionFailed",
    };
    let detail = match status {
        Some(status) => format!("{display_name} rejected the connection ({status})"),
        None => format!("failed to connect to {display_name}: {err:#}"),
    };
    anyhow!(VoiceError::new(code, detail))
}

async fn connect<P: StreamingProtocol>(protocol: &P) -> Result<ProxiedWsStream> {
    let url = protocol.url();
    let headers = protocol.headers();
    match crate::services::require_services()
        .proxy_runtime()
        .ws_connect_with_headers(&url, protocol.service_key(), None, &headers)
        .await
    {
        Ok((ws, _)) => Ok(ws),
        Err(e) => Err(classify_connect_error(protocol.display_name(), e)),
    }
}

async fn send_all(ws: &mut ProxiedWsStream, frames: Vec<Message>) -> bool {
    for frame in frames {
        if ws.send(frame).await.is_err() {
            return false;
        }
    }
    true
}

pub async fn open_session<P: StreamingProtocol>(protocol: P) -> Result<RealtimeAsrSession> {
    let ws = connect(&protocol).await?;
    let (command_tx, command_rx) = mpsc::channel(COMMAND_QUEUE);
    let (event_tx, event_rx) = mpsc::channel(EVENT_QUEUE);
    tokio::spawn(drive(ws, protocol, command_rx, event_tx));
    Ok(RealtimeAsrSession {
        commands: command_tx,
        events: event_rx,
    })
}

async fn emit(event_tx: &mpsc::Sender<VoiceEvent>, event: VoiceEvent) -> bool {
    event_tx.send(event).await.is_ok()
}

async fn drive<P: StreamingProtocol>(
    mut ws: ProxiedWsStream,
    mut protocol: P,
    mut command_rx: mpsc::Receiver<SessionCommand>,
    event_tx: mpsc::Sender<VoiceEvent>,
) {
    if !send_all(&mut ws, protocol.start_frames()).await {
        emit(
            &event_tx,
            VoiceEvent::Error {
                code: "ConnectionFailed".into(),
                message: format!("failed to start the {} session", protocol.display_name()),
            },
        )
        .await;
        return;
    }

    let mut started = protocol.ready_on_connect();
    if started && !emit(&event_tx, VoiceEvent::Ready).await {
        let _ = ws.close(None).await;
        return;
    }
    let mut finish_requested = false;
    let mut finish_sent = false;
    let mut pending_audio: Vec<Vec<u8>> = Vec::new();
    let mut pending_bytes = 0usize;
    let start_deadline = Instant::now() + START_TIMEOUT;
    let session_deadline = Instant::now() + MAX_SESSION;
    let mut finish_deadline = Instant::now() + MAX_SESSION;
    let idle = tokio::time::sleep(IDLE_TIMEOUT);
    tokio::pin!(idle);
    let keepalive = protocol.keepalive();
    let keepalive_period = keepalive
        .as_ref()
        .map(|(period, _)| *period)
        .unwrap_or(MAX_SESSION);
    let mut keepalive_tick = tokio::time::interval(keepalive_period);
    keepalive_tick.set_missed_tick_behavior(tokio::time::MissedTickBehavior::Delay);
    keepalive_tick.tick().await;

    loop {
        let mut finish_now = false;
        tokio::select! {
            frame = ws.next() => {
                match frame {
                    None => {
                        emit(&event_tx, VoiceEvent::Closed).await;
                        break;
                    }
                    Some(Err(e)) => {
                        emit(&event_tx, VoiceEvent::Error {
                            code: "ConnectionLost".into(),
                            message: format!("recognition connection error: {e}"),
                        }).await;
                        break;
                    }
                    Some(Ok(Message::Text(payload))) => {
                        let mut stop = false;
                        for event in protocol.parse(payload.as_str()) {
                            match event {
                                ProtocolEvent::Ready => {
                                    if started {
                                        continue;
                                    }
                                    started = true;
                                    if !emit(&event_tx, VoiceEvent::Ready).await {
                                        stop = true;
                                        break;
                                    }
                                    let mut frames = Vec::with_capacity(pending_audio.len());
                                    for chunk in pending_audio.drain(..) {
                                        if let Some(frame) = protocol.audio_frame(&chunk) {
                                            frames.push(frame);
                                        }
                                    }
                                    pending_bytes = 0;
                                    if !send_all(&mut ws, frames).await {
                                        emit(&event_tx, VoiceEvent::Error {
                                            code: "ConnectionLost".into(),
                                            message: "failed to forward buffered audio".into(),
                                        }).await;
                                        stop = true;
                                        break;
                                    }
                                    if finish_requested && !finish_sent {
                                        finish_sent = true;
                                        finish_deadline = Instant::now() + FINISH_TIMEOUT;
                                        if !send_all(&mut ws, protocol.finish_frames()).await {
                                            emit(&event_tx, VoiceEvent::Closed).await;
                                            stop = true;
                                            break;
                                        }
                                    }
                                }
                                ProtocolEvent::Partial { text, begin_ms } => {
                                    if !emit(&event_tx, VoiceEvent::Partial { text, begin_ms }).await {
                                        stop = true;
                                        break;
                                    }
                                }
                                ProtocolEvent::Final { text, begin_ms, end_ms } => {
                                    if !emit(&event_tx, VoiceEvent::Final { text, begin_ms, end_ms }).await {
                                        stop = true;
                                        break;
                                    }
                                }
                                ProtocolEvent::Warning { code, message } => {
                                    if !emit(&event_tx, VoiceEvent::Warning { code, message }).await {
                                        stop = true;
                                        break;
                                    }
                                }
                                ProtocolEvent::Send(frame) => {
                                    if ws.send(frame).await.is_err() {
                                        emit(&event_tx, VoiceEvent::Error {
                                            code: "ConnectionLost".into(),
                                            message: "failed to send a control frame".into(),
                                        }).await;
                                        stop = true;
                                        break;
                                    }
                                }
                                ProtocolEvent::Finished => {
                                    emit(&event_tx, VoiceEvent::Closed).await;
                                    stop = true;
                                    break;
                                }
                                ProtocolEvent::Failed { code, message } => {
                                    emit(&event_tx, VoiceEvent::Error { code, message }).await;
                                    stop = true;
                                    break;
                                }
                            }
                        }
                        if stop {
                            break;
                        }
                    }
                    Some(Ok(Message::Close(_))) => {
                        emit(&event_tx, VoiceEvent::Closed).await;
                        break;
                    }
                    Some(Ok(_)) => {}
                }
            }
            command = command_rx.recv() => {
                match command {
                    Some(SessionCommand::Audio(chunk)) => {
                        if finish_requested {
                            continue;
                        }
                        idle.as_mut().reset(tokio::time::Instant::now() + IDLE_TIMEOUT);
                        if started {
                            if let Some(frame) = protocol.audio_frame(&chunk) {
                                if ws.send(frame).await.is_err() {
                                    emit(&event_tx, VoiceEvent::Error {
                                        code: "ConnectionLost".into(),
                                        message: "failed to forward audio".into(),
                                    }).await;
                                    break;
                                }
                            }
                        } else if pending_bytes + chunk.len() <= MAX_PENDING_AUDIO_BYTES {
                            pending_bytes += chunk.len();
                            pending_audio.push(chunk);
                        }
                    }
                    Some(SessionCommand::Finish) => {
                        if finish_requested {
                            continue;
                        }
                        finish_requested = true;
                        finish_deadline = Instant::now() + FINISH_TIMEOUT + START_TIMEOUT;
                        if started {
                            finish_sent = true;
                            finish_deadline = Instant::now() + FINISH_TIMEOUT;
                            if !send_all(&mut ws, protocol.finish_frames()).await {
                                emit(&event_tx, VoiceEvent::Closed).await;
                                break;
                            }
                        }
                    }
                    Some(SessionCommand::Cancel) | None => {
                        emit(&event_tx, VoiceEvent::Closed).await;
                        break;
                    }
                }
            }
            _ = keepalive_tick.tick(), if keepalive.is_some() && started && !finish_requested => {
                if let Some((_, frame)) = keepalive.as_ref() {
                    if ws.send(frame.clone()).await.is_err() {
                        emit(&event_tx, VoiceEvent::Error {
                            code: "ConnectionLost".into(),
                            message: "failed to send keepalive".into(),
                        }).await;
                        break;
                    }
                }
            }
            _ = &mut idle => {
                finish_now = true;
                idle.as_mut().reset(tokio::time::Instant::now() + IDLE_TIMEOUT);
            }
            _ = tokio::time::sleep_until(start_deadline.into()), if !started => {
                emit(&event_tx, VoiceEvent::Error {
                    code: "StartTimeout".into(),
                    message: format!("{} did not start the recognition session in time", protocol.display_name()),
                }).await;
                break;
            }
            _ = tokio::time::sleep_until(finish_deadline.into()), if finish_requested => {
                emit(&event_tx, VoiceEvent::Closed).await;
                break;
            }
            _ = tokio::time::sleep_until(session_deadline.into()), if !finish_requested => {
                finish_now = true;
            }
        }
        if finish_now && !finish_requested {
            finish_requested = true;
            if !started {
                emit(&event_tx, VoiceEvent::Closed).await;
                break;
            }
            finish_sent = true;
            finish_deadline = Instant::now() + FINISH_TIMEOUT;
            if !send_all(&mut ws, protocol.finish_frames()).await {
                emit(&event_tx, VoiceEvent::Closed).await;
                break;
            }
        }
    }
    let _ = ws.close(None).await;
}

pub async fn probe<P: StreamingProtocol>(mut protocol: P) -> Result<u64> {
    let started_at = Instant::now();
    let mut ws = connect(&protocol).await?;
    if !send_all(&mut ws, protocol.start_frames()).await {
        return Err(anyhow!(VoiceError::new(
            "ConnectionFailed",
            format!("failed to start the {} session", protocol.display_name()),
        )));
    }
    if !protocol.ready_on_connect() {
        let display_name = protocol.display_name();
        let outcome = tokio::time::timeout(START_TIMEOUT, async {
            while let Some(frame) = ws.next().await {
                let frame = frame.map_err(|e| anyhow!("recognition connection error: {e}"))?;
                if let Message::Text(payload) = frame {
                    for event in protocol.parse(payload.as_str()) {
                        match event {
                            ProtocolEvent::Ready => return Ok(()),
                            ProtocolEvent::Failed { code, message } => {
                                return Err(anyhow!(VoiceError::new(&code, message)));
                            }
                            ProtocolEvent::Send(outgoing) => {
                                ws.send(outgoing)
                                    .await
                                    .map_err(|e| anyhow!("failed to send a control frame: {e}"))?;
                            }
                            _ => {}
                        }
                    }
                }
            }
            Err(anyhow!(
                "connection closed before the recognition session started"
            ))
        })
        .await
        .map_err(|_| {
            anyhow!(VoiceError::new(
                "StartTimeout",
                format!("{display_name} did not start the recognition session in time"),
            ))
        })?;
        outcome?;
    }
    let elapsed = started_at.elapsed().as_millis() as u64;
    let _ = send_all(&mut ws, protocol.finish_frames()).await;
    let _ = tokio::time::timeout(PROBE_DRAIN, async {
        while let Some(Ok(frame)) = ws.next().await {
            match frame {
                Message::Text(payload) => {
                    if protocol.parse(payload.as_str()).into_iter().any(|event| {
                        matches!(event, ProtocolEvent::Finished | ProtocolEvent::Failed { .. })
                    }) {
                        break;
                    }
                }
                Message::Close(_) => break,
                _ => {}
            }
        }
    })
    .await;
    let _ = ws.close(None).await;
    Ok(elapsed)
}
