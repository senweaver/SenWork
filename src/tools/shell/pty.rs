// SPDX-License-Identifier: MIT
// Copyright (c) 2025-2026 SenWeaver
// Licensed under the MIT License.

#![cfg(feature = "pty")]

use super::capture::{CapturedText, LineSplitter, OutputCapture, StreamDecoder};
use super::foreground::CancelWatch;
use super::process_tree::ProcessTree;
use crate::tools::background::registry::{self, BackgroundShellSignal, BgStream};
use std::io::Read;
use std::path::PathBuf;
use std::sync::Arc;
use std::sync::atomic::{AtomicBool, Ordering};
use std::time::{Duration, Instant};

const PTY_ROWS: u16 = 40;
const PTY_COLS: u16 = 160;
const POLL_INTERVAL: Duration = Duration::from_millis(100);
const FINAL_DRAIN: Duration = Duration::from_millis(400);
const READ_CHUNK_BYTES: usize = 8192;

pub(crate) struct PtyRequest {
    pub(crate) command: String,
    pub(crate) cwd: PathBuf,
    pub(crate) env: Vec<(String, String)>,
    pub(crate) timeout: Duration,
    pub(crate) mirror_id: String,
    pub(crate) session_id: Option<String>,
}

pub(crate) struct PtyRunOutcome {
    pub(crate) exit_code: Option<i32>,
    pub(crate) output: CapturedText,
    pub(crate) timed_out: bool,
    pub(crate) cancelled: bool,
}

struct StopOnDrop(Arc<AtomicBool>);

impl Drop for StopOnDrop {
    fn drop(&mut self) {
        self.0.store(true, Ordering::Release);
    }
}

struct PtySink {
    splitter: LineSplitter,
    decoder: StreamDecoder,
    capture: OutputCapture,
    mirror_id: String,
    session_id: Option<String>,
    live: Option<crate::agent::tool_handler::live_output::LiveOutputSink>,
}

impl PtySink {
    fn feed(&mut self, bytes: &[u8]) {
        let Self {
            splitter,
            decoder,
            capture,
            mirror_id,
            session_id,
            live,
        } = self;
        splitter.push(bytes, |segment| {
            deliver(
                segment,
                decoder,
                capture,
                mirror_id,
                session_id.as_deref(),
                live.as_ref(),
            )
        });
    }

    fn finish(&mut self) -> CapturedText {
        let Self {
            splitter,
            decoder,
            capture,
            mirror_id,
            session_id,
            live,
        } = self;
        splitter.finish(|segment| {
            deliver(
                segment,
                decoder,
                capture,
                mirror_id,
                session_id.as_deref(),
                live.as_ref(),
            )
        });
        capture.snapshot()
    }
}

fn deliver(
    segment: &[u8],
    decoder: &mut StreamDecoder,
    capture: &mut OutputCapture,
    mirror_id: &str,
    session_id: Option<&str>,
    live: Option<&crate::agent::tool_handler::live_output::LiveOutputSink>,
) {
    let decoded = decoder.decode(segment);
    if let Some(sink) = live {
        sink.emit("stdout", &decoded);
    }
    let text = crate::token_saver::pipeline::strip_ansi_only(&decoded);
    if text.is_empty() {
        return;
    }
    capture.push_line(&text);
    registry::publish(BackgroundShellSignal::Chunk {
        id: mirror_id.to_string(),
        stream: BgStream::Stdout,
        line: text,
        session_id: session_id.map(str::to_string),
    });
}

pub(crate) async fn run_command_in_pty(request: PtyRequest) -> anyhow::Result<PtyRunOutcome> {
    let stop = Arc::new(AtomicBool::new(false));
    let _stop_guard = StopOnDrop(stop.clone());
    let mut cancel = CancelWatch::new(request.session_id.as_deref());
    let task_stop = stop.clone();
    let live = crate::agent::tool_handler::live_output::LiveOutputSink::capture();
    let task = tokio::task::spawn_blocking(move || run_blocking(request, &task_stop, live));
    tokio::pin!(task);
    tokio::select! {
        joined = &mut task => {
            return joined.map_err(|e| anyhow::anyhow!("pty task join error: {e}"))?;
        }
        _ = cancel.cancelled() => {}
    }
    drop(cancel);
    stop.store(true, Ordering::Release);
    let mut outcome = task
        .await
        .map_err(|e| anyhow::anyhow!("pty task join error: {e}"))??;
    outcome.cancelled = true;
    Ok(outcome)
}

fn run_blocking(
    request: PtyRequest,
    stop: &AtomicBool,
    live: Option<crate::agent::tool_handler::live_output::LiveOutputSink>,
) -> anyhow::Result<PtyRunOutcome> {
    use portable_pty::{CommandBuilder, PtySize, native_pty_system};

    let PtyRequest {
        command,
        cwd,
        env,
        timeout,
        mirror_id,
        session_id,
    } = request;

    let pair = native_pty_system()
        .openpty(PtySize {
            rows: PTY_ROWS,
            cols: PTY_COLS,
            pixel_width: 0,
            pixel_height: 0,
        })
        .map_err(|e| anyhow::anyhow!("openpty failed: {e}"))?;

    let mut builder = if cfg!(windows) {
        let mut b = CommandBuilder::new("cmd.exe");
        b.args(["/C", &format!("chcp 65001 >nul & {command}")]);
        b
    } else {
        let mut b = CommandBuilder::new("/bin/sh");
        b.args(["-lc", &command]);
        b
    };
    builder.cwd(&cwd);
    builder.env_clear();
    for (k, v) in env {
        builder.env(k, v);
    }

    let mut child = pair
        .slave
        .spawn_command(builder)
        .map_err(|e| anyhow::anyhow!("pty spawn failed: {e}"))?;
    drop(pair.slave);
    let mut tree = ProcessTree::adopt(child.process_id());

    let mut reader = pair
        .master
        .try_clone_reader()
        .map_err(|e| anyhow::anyhow!("pty reader unavailable: {e}"))?;
    let (tx, rx) = std::sync::mpsc::channel::<Vec<u8>>();
    std::thread::spawn(move || {
        let mut buf = [0u8; READ_CHUNK_BYTES];
        loop {
            match reader.read(&mut buf) {
                Ok(0) | Err(_) => break,
                Ok(n) => {
                    if tx.send(buf[..n].to_vec()).is_err() {
                        break;
                    }
                }
            }
        }
    });

    let mut sink = PtySink {
        splitter: LineSplitter::new(),
        decoder: StreamDecoder::new(),
        capture: OutputCapture::new(),
        mirror_id,
        session_id,
        live,
    };
    let deadline = Instant::now() + timeout;
    let mut timed_out = false;
    let mut exit_code: Option<i32> = None;
    let mut killed = false;
    let mut reader_open = true;

    loop {
        if let Some(status) = child
            .try_wait()
            .map_err(|e| anyhow::anyhow!("pty wait failed: {e}"))?
        {
            exit_code = Some(status.exit_code() as i32);
            break;
        }
        if stop.load(Ordering::Acquire) {
            killed = true;
            break;
        }
        if Instant::now() >= deadline {
            timed_out = true;
            killed = true;
            break;
        }
        if reader_open {
            match rx.recv_timeout(POLL_INTERVAL) {
                Ok(chunk) => sink.feed(&chunk),
                Err(std::sync::mpsc::RecvTimeoutError::Timeout) => {}
                Err(std::sync::mpsc::RecvTimeoutError::Disconnected) => reader_open = false,
            }
        } else {
            std::thread::sleep(POLL_INTERVAL);
        }
    }

    if killed {
        tree.terminate();
        let _ = child.kill();
        let _ = child.wait();
    }
    let drain_deadline = Instant::now() + FINAL_DRAIN;
    while let Some(left) = drain_deadline.checked_duration_since(Instant::now()) {
        match rx.recv_timeout(left.min(POLL_INTERVAL)) {
            Ok(chunk) => sink.feed(&chunk),
            Err(std::sync::mpsc::RecvTimeoutError::Timeout) => {}
            Err(std::sync::mpsc::RecvTimeoutError::Disconnected) => break,
        }
    }
    drop(pair.master);
    if killed {
        drop(tree);
    } else {
        tree.release();
    }

    Ok(PtyRunOutcome {
        exit_code,
        output: sink.finish(),
        timed_out,
        cancelled: false,
    })
}
