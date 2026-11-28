// SPDX-License-Identifier: FSL-1.1-ALv2
// Copyright (c) 2026 Sergey Nemesh <snemesh@gmail.com>
//! How long NovaOS takes to come up, in its log: a line per phase with the
//! time since the process started — the theme and state, the backend (GPU
//! and monitors), the control socket, the loop running, the first frame on
//! screen. A restart is only as unnoticeable as it is short; this is where
//! its cost shows, and where a phase that grows shows first. Costs one
//! relaxed load per frame after the first.

use std::{
    sync::{
        atomic::{AtomicBool, Ordering},
        OnceLock,
    },
    time::Instant,
};

static START: OnceLock<Instant> = OnceLock::new();
static FIRST_FRAME: AtomicBool = AtomicBool::new(false);

/// The process starts: first thing in `main`.
pub fn begin() {
    START.get_or_init(Instant::now);
}

/// Phase `name` is done.
pub fn phase(name: &'static str) {
    let ms = START.get().map_or(0.0, |t| t.elapsed().as_secs_f64() * 1000.0);
    tracing::info!(phase = name, ms = format!("{ms:.1}"), "startup");
}

/// A frame reached a screen: the first says so.
pub fn frame_shown() {
    if !FIRST_FRAME.load(Ordering::Relaxed) && !FIRST_FRAME.swap(true, Ordering::Relaxed) {
        phase("first frame");
    }
}
