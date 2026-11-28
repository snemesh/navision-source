// SPDX-License-Identifier: FSL-1.1-ALv2
// Copyright (c) 2026 Sergey Nemesh <snemesh@gmail.com>
//! How evenly the frames of the Mac come, by the clock the window passes:
//! a `METRIC fps=… inflight=… bytes=… jitter=… past_reach=…` line in the
//! client's log about once a second, not on every frame.
//!
//! `inflight`: the most commits of one other program's window that came
//! for one frame on the glass (more than one: the server outran the Mac);
//! `bytes`: their pixels' bytes; `jitter`: the spread (standard deviation,
//! ms) of the intervals between frames that went on the glass with a frame
//! of a program; `past_reach`: frames where a list the Mac scrolled went
//! past what the program laid out of it (`apps::Motion::past_reach`).

use nova_remote_protocol::surface::SurfaceId;
use std::time::{Duration, Instant};

/// How often a `METRIC` line goes.
const EVERY: Duration = Duration::from_secs(1);

/// An interval longer than this between two frames of programs is a rest,
/// not a jerk (a clock that ticks once a minute, a window hidden a while):
/// it is not in `jitter`, else one rest says more than a second of motion.
const REST_MS: f64 = 100.0;

#[derive(Debug, Default)]
pub(super) struct Pace {
    /// The first frame shown since the last line.
    since: Option<Instant>,
    /// The last frame shown with a frame of a program.
    last: Option<Instant>,
    /// The intervals between frames shown with a frame of a program since
    /// the last line, in ms, rests left out ([`REST_MS`]).
    gaps: Vec<f64>,
    /// Commits come since the last frame shown, window by window.
    commits: Vec<(SurfaceId, u32)>,
    inflight: u32,
    bytes: u64,
    past_reach: u64,
    /// The app windows' `past_reach` all told, as last taken.
    reached: u64,
}

impl Pace {
    /// A commit of window `id` with `bytes` pixels came.
    pub fn commit(&mut self, id: SurfaceId, bytes: usize) {
        match self.commits.iter_mut().find(|(w, _)| *w == id) {
            Some((_, n)) => *n += 1,
            None => self.commits.push((id, 1)),
        }
        self.bytes += bytes as u64;
    }

    /// The app windows' frames drawn past what their apps laid out are
    /// `total` all told now (a window gone takes its own with it).
    pub fn reach(&mut self, total: u64) {
        self.past_reach += total.saturating_sub(self.reached);
        self.reached = total;
    }

    /// The frame drawn went nowhere (nothing new, or the window hidden):
    /// the commits come for it never reached the glass.
    pub fn unseen(&mut self) {
        self.commits.clear();
    }

    /// The frame drawn at `at` is on the glass.
    pub fn shown(&mut self, at: Instant) {
        let most = self.commits.drain(..).map(|(_, n)| n).max();
        if let Some(most) = most {
            self.inflight = self.inflight.max(most);
            if let Some(last) = self.last.replace(at) {
                let gap = at.saturating_duration_since(last).as_secs_f64() * 1000.0;
                if gap <= REST_MS {
                    self.gaps.push(gap);
                }
            }
        }
        let since = *self.since.get_or_insert(at);
        let took = at.saturating_duration_since(since);
        if took < EVERY || self.gaps.is_empty() {
            return;
        }
        let n = self.gaps.len() as f64;
        let mean = self.gaps.iter().sum::<f64>() / n;
        let jitter = (self.gaps.iter().map(|g| (g - mean).powi(2)).sum::<f64>() / n).sqrt();
        let fps = n / took.as_secs_f64();
        tracing::info!("METRIC fps={fps:.1} inflight={} bytes={} jitter={jitter:.2} past_reach={}", self.inflight, self.bytes, self.past_reach);
        *self = Self { since: Some(at), last: self.last, reached: self.reached, ..Self::default() };
    }
}

impl super::Live {
    /// The frame was drawn, but nothing new went on the glass (nothing
    /// changed, or the window is hidden): told to the server as
    /// [`super::Live::shown`] does (else the programs wait for their frame
    /// callbacks), not counted in the pace.
    pub fn unseen(&mut self) {
        self.pace.unseen();
        // No time drawn: `shown` leaves the pace alone.
        let drawn = self.drawn.take();
        self.shown();
        self.drawn = drawn;
    }
}
