// SPDX-License-Identifier: MIT
// Copyright (c) 2025-2026 SenWeaver
// Licensed under the MIT License.
use super::super::background::registry::{self, BackgroundShellSignal, BgStream};
use super::capture::{CapturedText, LineSplitter, OutputCapture, StreamDecoder};
use super::preflight::ShellPreflight;
use super::process_tree::ProcessTree;
use super::session_state::{ProbeBlock, ProbeScanner};
use parking_lot::Mutex;
use std::sync::Arc;
use std::time::{Duration, Instant};
use tokio::io::AsyncReadExt;
use tokio::sync::oneshot;

const READ_CHUNK_BYTES: usize = 16 * 1024;
const EXIT_DRAIN_GRACE: Duration = Duration::from_millis(1500);
const KILL_WAIT: Duration = Duration::from_secs(3);
const POST_KILL_DRAIN: Duration = Duration::from_secs(2);
const HEARTBEAT_INTERVAL: Duration = Duration::from_secs(2);
const BACKGROUND_EXCLUSIVE_HOLD: Duration = Duration::from_secs(30);
const PREVIEW_LINES: usize = 20;

pub(crate) const CANCELLED_BANNER: &str = "The user manually cancelled this command. \
     Do not retry this exact command unless it is essential; \
     prefer to continue with the next step or work around it.";

struct StreamShared {
    capture: OutputCapture,
    capturing: bool,
    probe: Option<ProbeBlock>,
}

pub(crate) struct StreamReader {
    shared: Arc<Mutex<StreamShared>>,
    done: Option<oneshot::Receiver<()>>,
}

impl StreamReader {
    pub(crate) fn spawn<R>(
        pipe: Option<R>,
        mirror_id: String,
        stream: BgStream,
        session_id: Option<String>,
        scanner: Option<ProbeScanner>,
        capturing: bool,
        label: &'static str,
    ) -> Self
    where
        R: tokio::io::AsyncRead + Unpin + Send + 'static,
    {
        let shared = Arc::new(Mutex::new(StreamShared {
            capture: OutputCapture::new(),
            capturing,
            probe: None,
        }));
        let (done_tx, done_rx) = oneshot::channel();
        let task_shared = shared.clone();
        let live = if capturing {
            crate::agent::tool_handler::live_output::LiveOutputSink::capture()
        } else {
            None
        };
        crate::runtime::spawn_supervised(label, async move {
            if let Some(pipe) = pipe {
                pump_stream(
                    pipe,
                    &task_shared,
                    &mirror_id,
                    stream,
                    session_id.as_deref(),
                    scanner,
                    live.as_ref(),
                )
                .await;
            }
            let _ = done_tx.send(());
        });
        Self {
            shared,
            done: Some(done_rx),
        }
    }

    pub(crate) async fn wait_done(&mut self, limit: Duration) -> bool {
        let Some(rx) = self.done.as_mut() else {
            return true;
        };
        match tokio::time::timeout(limit, rx).await {
            Ok(_) => {
                self.done = None;
                true
            }
            Err(_) => false,
        }
    }

    pub(crate) fn snapshot(&self) -> CapturedText {
        self.shared.lock().capture.snapshot()
    }

    fn take_probe(&self) -> Option<ProbeBlock> {
        self.shared.lock().probe.take()
    }

    fn stop_capturing(&self) {
        self.shared.lock().capturing = false;
    }
}

async fn pump_stream<R>(
    mut pipe: R,
    shared: &Mutex<StreamShared>,
    mirror_id: &str,
    stream: BgStream,
    session_id: Option<&str>,
    mut scanner: Option<ProbeScanner>,
    live: Option<&crate::agent::tool_handler::live_output::LiveOutputSink>,
) where
    R: tokio::io::AsyncRead + Unpin,
{
    let mut splitter = LineSplitter::new();
    let mut decoder = StreamDecoder::new();
    let mut buf = vec![0u8; READ_CHUNK_BYTES];
    let mut user: Vec<u8> = Vec::with_capacity(READ_CHUNK_BYTES);
    loop {
        let read = match pipe.read(&mut buf).await {
            Ok(0) | Err(_) => break,
            Ok(n) => n,
        };
        user.clear();
        match scanner.as_mut() {
            Some(scan) => {
                scan.feed(&buf[..read], &mut user);
                if let Some(block) = scan.take_completed() {
                    shared.lock().probe = Some(block);
                }
            }
            None => user.extend_from_slice(&buf[..read]),
        }
        splitter.push(&user, |segment| {
            deliver(segment, &mut decoder, shared, mirror_id, stream, session_id, live)
        });
    }
    user.clear();
    if let Some(scan) = scanner.as_mut() {
        scan.finish(&mut user);
        if let Some(block) = scan.take_completed() {
            shared.lock().probe = Some(block);
        }
    }
    splitter.push(&user, |segment| {
        deliver(segment, &mut decoder, shared, mirror_id, stream, session_id, live)
    });
    splitter.finish(|segment| {
        deliver(segment, &mut decoder, shared, mirror_id, stream, session_id, live)
    });
}

fn deliver(
    segment: &[u8],
    decoder: &mut StreamDecoder,
    shared: &Mutex<StreamShared>,
    mirror_id: &str,
    stream: BgStream,
    session_id: Option<&str>,
    live: Option<&crate::agent::tool_handler::live_output::LiveOutputSink>,
) {
    let text = decoder.decode(segment);
    if text.is_empty() {
        return;
    }
    let capturing = {
        let mut guard = shared.lock();
        if guard.capturing {
            guard.capture.push_line(&text);
        }
        guard.capturing
    };
    if capturing {
        if let Some(sink) = live {
            let label = if stream == BgStream::Stderr {
                "stderr"
            } else {
                "stdout"
            };
            sink.emit(label, &text);
        }
    }
    registry::publish(BackgroundShellSignal::Chunk {
        id: mirror_id.to_string(),
        stream,
        line: text,
        session_id: session_id.map(str::to_string),
    });
}

struct ForegroundRegistration {
    session_id: String,
    token: u64,
}

impl Drop for ForegroundRegistration {
    fn drop(&mut self) {
        registry::unregister_foreground(&self.session_id, self.token);
    }
}

pub(crate) struct CancelWatch {
    _registration: Option<ForegroundRegistration>,
    _keepalive: Option<oneshot::Sender<()>>,
    kill_rx: oneshot::Receiver<()>,
    session_cancel: Option<tokio_util::sync::CancellationToken>,
}

impl CancelWatch {
    pub(crate) fn new(session_id: Option<&str>) -> Self {
        let (kill_tx, kill_rx) = oneshot::channel::<()>();
        let (registration, keepalive) = match session_id {
            Some(sid) => {
                let token = registry::register_foreground(
                    sid.to_string(),
                    crate::session::current_connection_id(),
                    kill_tx,
                );
                (
                    Some(ForegroundRegistration {
                        session_id: sid.to_string(),
                        token,
                    }),
                    None,
                )
            }
            None => (None, Some(kill_tx)),
        };
        let session_cancel = session_id
            .and_then(crate::session::get_turn_feed)
            .map(|feed| feed.current_cancel_token());
        Self {
            _registration: registration,
            _keepalive: keepalive,
            kill_rx,
            session_cancel,
        }
    }

    pub(crate) async fn cancelled(&mut self) {
        let token = self.session_cancel.clone();
        tokio::select! {
            _ = &mut self.kill_rx => {}
            _ = async move {
                match token {
                    Some(t) => t.cancelled().await,
                    None => std::future::pending::<()>().await,
                }
            } => {}
        }
    }
}

pub(crate) struct ForegroundRequest<'a> {
    pub(crate) child: tokio::process::Child,
    pub(crate) tree: ProcessTree,
    pub(crate) preflight: Option<ShellPreflight>,
    pub(crate) mirror_id: &'a str,
    pub(crate) session_id: Option<&'a str>,
    pub(crate) started: Instant,
    pub(crate) timeout: Duration,
    pub(crate) block_until: Option<Duration>,
    pub(crate) command_text: &'a str,
    pub(crate) scanner: Option<ProbeScanner>,
}

pub(crate) struct ForegroundCapture {
    pub(crate) stdout: CapturedText,
    pub(crate) stderr: CapturedText,
    pub(crate) probe: Option<ProbeBlock>,
}

pub(crate) enum ForegroundOutcome {
    Exited {
        status: std::process::ExitStatus,
        capture: ForegroundCapture,
        preflight: Option<ShellPreflight>,
        survivors_terminated: bool,
    },
    TimedOut(ForegroundCapture),
    Cancelled(ForegroundCapture),
    WaitFailed(std::io::Error, ForegroundCapture),
    Backgrounded {
        preview: String,
    },
}

fn collect(stdout: &StreamReader, stderr: &StreamReader) -> ForegroundCapture {
    ForegroundCapture {
        stdout: stdout.snapshot(),
        stderr: stderr.snapshot(),
        probe: stdout.take_probe(),
    }
}

fn preview_text(stdout: &CapturedText, stderr: &CapturedText) -> String {
    stdout
        .text
        .lines()
        .chain(stderr.text.lines())
        .take(PREVIEW_LINES)
        .collect::<Vec<_>>()
        .join("\n")
}

async fn kill_and_collect(
    child: &mut tokio::process::Child,
    tree: &mut ProcessTree,
    stdout: &mut StreamReader,
    stderr: &mut StreamReader,
    label: &str,
) -> ForegroundCapture {
    tree.terminate_gracefully().await;
    let _ = child.start_kill();
    if tokio::time::timeout(KILL_WAIT, child.wait()).await.is_err() {
        tracing::warn!(
            mirror_id = label,
            "shell child did not exit within {}s after its process tree was terminated",
            KILL_WAIT.as_secs()
        );
    }
    let _ = tokio::join!(
        stdout.wait_done(POST_KILL_DRAIN),
        stderr.wait_done(POST_KILL_DRAIN)
    );
    collect(stdout, stderr)
}

pub(crate) async fn run_foreground(request: ForegroundRequest<'_>) -> ForegroundOutcome {
    let ForegroundRequest {
        mut child,
        mut tree,
        preflight,
        mirror_id,
        session_id,
        started,
        timeout,
        block_until,
        command_text,
        scanner,
    } = request;

    let mut stdout = StreamReader::spawn(
        child.stdout.take(),
        mirror_id.to_string(),
        BgStream::Stdout,
        session_id.map(str::to_string),
        scanner,
        true,
        "tools.shell.stdout",
    );
    let mut stderr = StreamReader::spawn(
        child.stderr.take(),
        mirror_id.to_string(),
        BgStream::Stderr,
        session_id.map(str::to_string),
        None,
        true,
        "tools.shell.stderr",
    );

    enum Wait {
        Exited(std::io::Result<std::process::ExitStatus>),
        Timeout,
        Cancelled,
        Background,
    }

    let mut cancel = CancelWatch::new(session_id);
    let deadline = tokio::time::sleep(timeout);
    tokio::pin!(deadline);
    let block_sleep = async {
        match block_until {
            Some(d) => tokio::time::sleep(d).await,
            None => std::future::pending::<()>().await,
        }
    };
    tokio::pin!(block_sleep);
    let mut heartbeat = tokio::time::interval(HEARTBEAT_INTERVAL);
    heartbeat.tick().await;

    let waited = loop {
        tokio::select! {
            status = child.wait() => break Wait::Exited(status),
            _ = &mut deadline => break Wait::Timeout,
            _ = &mut block_sleep => break Wait::Background,
            _ = cancel.cancelled() => break Wait::Cancelled,
            _ = heartbeat.tick() => {
                registry::publish(BackgroundShellSignal::Heartbeat {
                    id: mirror_id.to_string(),
                    elapsed_secs: started.elapsed().as_secs(),
                    session_id: session_id.map(str::to_string),
                });
            }
        }
    };
    drop(cancel);

    match waited {
        Wait::Background => {
            let preview = preview_text(&stdout.snapshot(), &stderr.snapshot());
            stdout.stop_capturing();
            stderr.stop_capturing();
            let (kill_tx, kill_rx) = oneshot::channel::<()>();
            registry::register(
                mirror_id.to_string(),
                command_text.to_string(),
                kill_tx,
                session_id.map(str::to_string),
            );
            spawn_job_watchdog(JobWatch {
                id: mirror_id.to_string(),
                child,
                tree,
                stdout,
                stderr,
                preflight,
                kill_rx,
                started,
                session_id: session_id.map(str::to_string),
                max_lifetime: None,
            });
            ForegroundOutcome::Backgrounded { preview }
        }
        Wait::Timeout => {
            let capture =
                kill_and_collect(&mut child, &mut tree, &mut stdout, &mut stderr, mirror_id).await;
            drop(preflight);
            ForegroundOutcome::TimedOut(capture)
        }
        Wait::Cancelled => {
            let capture =
                kill_and_collect(&mut child, &mut tree, &mut stdout, &mut stderr, mirror_id).await;
            drop(preflight);
            ForegroundOutcome::Cancelled(capture)
        }
        Wait::Exited(Ok(status)) => {
            let (out_done, err_done) = tokio::join!(
                stdout.wait_done(EXIT_DRAIN_GRACE),
                stderr.wait_done(EXIT_DRAIN_GRACE)
            );
            let survivors_terminated = if out_done && err_done {
                tree.release();
                false
            } else {
                tree.terminate();
                let _ = tokio::join!(
                    stdout.wait_done(POST_KILL_DRAIN),
                    stderr.wait_done(POST_KILL_DRAIN)
                );
                true
            };
            ForegroundOutcome::Exited {
                status,
                capture: collect(&stdout, &stderr),
                preflight,
                survivors_terminated,
            }
        }
        Wait::Exited(Err(err)) => {
            let capture =
                kill_and_collect(&mut child, &mut tree, &mut stdout, &mut stderr, mirror_id).await;
            drop(preflight);
            ForegroundOutcome::WaitFailed(err, capture)
        }
    }
}

pub(crate) struct JobWatch {
    pub(crate) id: String,
    pub(crate) child: tokio::process::Child,
    pub(crate) tree: ProcessTree,
    pub(crate) stdout: StreamReader,
    pub(crate) stderr: StreamReader,
    pub(crate) preflight: Option<ShellPreflight>,
    pub(crate) kill_rx: oneshot::Receiver<()>,
    pub(crate) started: Instant,
    pub(crate) session_id: Option<String>,
    pub(crate) max_lifetime: Option<Duration>,
}

pub(crate) fn spawn_job_watchdog(job: JobWatch) {
    const LABEL: &str = "tools.shell.job_watchdog";
    let future = watch_job(job);
    match crate::session::current_session_context() {
        Some(ctx) => {
            crate::runtime::spawn_supervised(
                LABEL,
                crate::session::scope_session_context(ctx, future),
            );
        }
        None => {
            crate::runtime::spawn_supervised(LABEL, future);
        }
    }
}

async fn watch_job(job: JobWatch) {
    let JobWatch {
        id,
        mut child,
        mut tree,
        mut stdout,
        mut stderr,
        mut preflight,
        mut kill_rx,
        started,
        session_id,
        max_lifetime,
    } = job;

    let lifetime_cap = async {
        match max_lifetime {
            Some(limit) => tokio::time::sleep(limit).await,
            None => std::future::pending::<()>().await,
        }
    };
    tokio::pin!(lifetime_cap);
    let exclusive_hold = tokio::time::sleep(BACKGROUND_EXCLUSIVE_HOLD);
    tokio::pin!(exclusive_hold);
    let mut exclusive_held = preflight
        .as_ref()
        .is_some_and(|p| p.workspace_guard.is_some() || p.resource_guard.is_some());
    let mut ticker = tokio::time::interval(HEARTBEAT_INTERVAL);
    ticker.tick().await;

    let (status, killed) = loop {
        tokio::select! {
            status = child.wait() => break (status.ok(), false),
            _ = &mut kill_rx => {
                tree.terminate_gracefully().await;
                let _ = child.start_kill();
                let status = tokio::time::timeout(KILL_WAIT, child.wait())
                    .await
                    .ok()
                    .and_then(Result::ok);
                break (status, true);
            }
            _ = &mut lifetime_cap => {
                tracing::warn!(
                    target: "tools.shell.bg",
                    id = %id,
                    max_secs = max_lifetime.map(|d| d.as_secs()).unwrap_or(0),
                    "background shell exceeded configured max lifetime; terminating"
                );
                tree.terminate_gracefully().await;
                let _ = child.start_kill();
                let status = tokio::time::timeout(KILL_WAIT, child.wait())
                    .await
                    .ok()
                    .and_then(Result::ok);
                break (status, true);
            }
            _ = &mut exclusive_hold, if exclusive_held => {
                if let Some(p) = preflight.as_mut() {
                    p.release_exclusive();
                }
                exclusive_held = false;
            }
            _ = ticker.tick() => {
                registry::publish(BackgroundShellSignal::Heartbeat {
                    id: id.clone(),
                    elapsed_secs: started.elapsed().as_secs(),
                    session_id: session_id.clone(),
                });
            }
        }
    };

    let detached_cleanly = !killed && {
        let (out_done, err_done) = tokio::join!(
            stdout.wait_done(EXIT_DRAIN_GRACE),
            stderr.wait_done(EXIT_DRAIN_GRACE)
        );
        out_done && err_done
    };
    if detached_cleanly {
        tree.release();
    } else {
        tree.terminate();
        let _ = tokio::join!(
            stdout.wait_done(POST_KILL_DRAIN),
            stderr.wait_done(POST_KILL_DRAIN)
        );
    }

    let exit_code = status.and_then(|s| s.code());
    if exit_code == Some(0) && !killed {
        if let Some(p) = preflight.as_ref() {
            p.record_guarded_writes();
        }
    }
    drop(preflight);
    registry::unregister(&id);
    registry::publish(BackgroundShellSignal::Exited {
        id,
        elapsed_secs: started.elapsed().as_secs(),
        exit_code,
        session_id,
    });
}
