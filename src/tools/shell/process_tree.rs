// SPDX-License-Identifier: MIT
// Copyright (c) 2025-2026 SenWeaver
// Licensed under the MIT License.

use crate::security::job_object::{JobLimits, JobObjectGuard, spawn_in_job};

#[cfg(unix)]
const GRACEFUL_TERM_WAIT: std::time::Duration = std::time::Duration::from_millis(400);
#[cfg(windows)]
const TASKKILL_DEADLINE: std::time::Duration = std::time::Duration::from_secs(5);

pub(crate) struct ProcessTree {
    pid: Option<u32>,
    job: Option<JobObjectGuard>,
    armed: bool,
}

impl ProcessTree {
    pub(crate) async fn spawn(
        cmd: tokio::process::Command,
        limits: Option<JobLimits>,
    ) -> std::io::Result<(Self, tokio::process::Child)> {
        let (job, child) = spawn_in_job(cmd, limits.unwrap_or_else(JobLimits::unlimited)).await?;
        let pid = child.id();
        Ok((
            Self {
                pid,
                job: Some(job).filter(JobObjectGuard::is_active),
                armed: true,
            },
            child,
        ))
    }

    #[cfg(feature = "pty")]
    pub(crate) fn adopt(pid: Option<u32>) -> Self {
        let job = pid.and_then(|pid| {
            let job = JobObjectGuard::create(JobLimits::unlimited()).ok()?;
            if !job.is_active() {
                return None;
            }
            job.assign_pid(pid).ok()?;
            Some(job)
        });
        Self {
            pid,
            job,
            armed: true,
        }
    }

    pub(crate) fn terminate(&mut self) {
        if let Some(job) = &self.job {
            if job.terminate(1).is_ok() {
                return;
            }
        }
        kill_tree_by_pid(self.pid);
    }

    pub(crate) async fn terminate_gracefully(&mut self) {
        #[cfg(unix)]
        {
            if let Some(pid) = self.pid {
                #[allow(unsafe_code)]
                unsafe {
                    libc::killpg(pid as libc::pid_t, libc::SIGTERM);
                }
                tokio::time::sleep(GRACEFUL_TERM_WAIT).await;
            }
        }
        #[cfg(windows)]
        {
            if self.job.is_none() {
                if let Some(pid) = self.pid {
                    let mut cmd = crate::util::hidden_async_command("taskkill");
                    cmd.args(["/PID", &pid.to_string(), "/T", "/F"])
                        .stdin(std::process::Stdio::null())
                        .stdout(std::process::Stdio::null())
                        .stderr(std::process::Stdio::null());
                    let _ = tokio::time::timeout(TASKKILL_DEADLINE, cmd.status()).await;
                }
            }
        }
        self.terminate();
    }

    pub(crate) fn release(mut self) {
        self.armed = false;
        if let Some(job) = &self.job {
            if let Err(err) = job.set_kill_on_close(false) {
                tracing::debug!(error = %err, "could not detach surviving processes from the job object");
            }
        }
    }
}

impl Drop for ProcessTree {
    fn drop(&mut self) {
        if self.armed {
            self.terminate();
        }
    }
}

fn kill_tree_by_pid(pid: Option<u32>) {
    let Some(pid) = pid else {
        return;
    };
    #[cfg(unix)]
    {
        #[allow(unsafe_code)]
        unsafe {
            libc::killpg(pid as libc::pid_t, libc::SIGKILL);
        }
    }
    #[cfg(windows)]
    {
        let spawned = crate::util::hidden_sync_command("taskkill")
            .args(["/PID", &pid.to_string(), "/T", "/F"])
            .stdin(std::process::Stdio::null())
            .stdout(std::process::Stdio::null())
            .stderr(std::process::Stdio::null())
            .spawn();
        if let Err(err) = spawned {
            tracing::debug!(pid, error = %err, "taskkill could not be started");
        }
    }
    #[cfg(not(any(unix, windows)))]
    {
        let _ = pid;
    }
}
