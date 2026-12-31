// SPDX-License-Identifier: MIT
// Copyright (c) 2025-2026 SenWeaver
// Licensed under the MIT License.

use tokio_util::sync::CancellationToken;

use crate::computer::capture;
use crate::computer::recorder::template_match;

const SETTLE_POLL_MS: u64 = 110;
const SETTLE_MIN_WAIT_MS: u64 = 250;
const SETTLE_MAX_WAIT_MS: u64 = 2_000;
const SETTLE_DIFF_THRESHOLD: f64 = 0.0045;

pub fn settle_cap(delay_ms: u64) -> u64 {
    delay_ms.clamp(SETTLE_MIN_WAIT_MS, SETTLE_MAX_WAIT_MS)
}

pub async fn sleep_or_cancel(cancel: &CancellationToken, ms: u64) {
    if ms == 0 {
        return;
    }
    tokio::select! {
        () = cancel.cancelled() => {}
        () = tokio::time::sleep(std::time::Duration::from_millis(ms)) => {}
    }
}

pub async fn wait_for_settle(cancel: &CancellationToken, monitor_id: Option<u32>, cap_ms: u64) {
    let cap_ms = cap_ms.max(SETTLE_MIN_WAIT_MS);
    let started = std::time::Instant::now();
    let mut previous: Option<capture::RawFrame> = None;
    loop {
        sleep_or_cancel(cancel, SETTLE_POLL_MS).await;
        if cancel.is_cancelled() {
            return;
        }
        let Ok(frame) = capture::capture_raw(monitor_id).await else {
            return;
        };
        if let Some(prior) = &previous {
            if template_match::frame_diff_ratio(&prior.image, &frame.image) < SETTLE_DIFF_THRESHOLD {
                return;
            }
        }
        if started.elapsed().as_millis() as u64 >= cap_ms {
            return;
        }
        previous = Some(frame);
    }
}
