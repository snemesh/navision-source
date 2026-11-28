// SPDX-License-Identifier: FSL-1.1-ALv2
// Copyright (c) 2026 Sergey Nemesh <snemesh@gmail.com>
//! The pace of windows' pixels to the attached client ([`crate::pace`]):
//! what happens to each window's frames, and the `Allow`s that grow.

use super::Allow;
use crate::pace::{Lane, Pace, Path};
use nova_remote_protocol::surface::SurfaceId;
use std::{
    collections::{HashMap, HashSet},
    time::{Duration, Instant},
};

/// The pace of windows' pixels to the attached client ([`crate::pace`]),
/// fed with what happens to their frames; every call answers the `Allow`s
/// that grew. One per client: it lives as long as the connection.
pub struct Pacer {
    pub(super) pace: Pace,
    pub(super) path: Path,
    windows: HashMap<SurfaceId, Paced>,
    /// Windows the compositor described ([`Pacer::surface`]) since this
    /// client came: only their commits count.
    described: HashSet<SurfaceId>,
}

/// What the pacer keeps of one window.
struct Paced {
    /// The highest `up_to` the compositor was told.
    told: u64,
    /// When to ask again for its next `Allow`, if only time (its beat, one
    /// a Mac frame) holds it.
    again: Option<Instant>,
    /// Since when the window may not commit (no `Allow` for its next), and
    /// whether that was warned about.
    waits: Option<Instant>,
    warned: bool,
    /// The last such wait that ended, from and to, until its window's next
    /// commit takes it ([`Pacer::held`]).
    held: Option<(Instant, Instant)>,
    /// Frames sent and presented since `from`, logged at `log_at`.
    sent: u32,
    shown: u32,
    from: Instant,
    log_at: Option<Instant>,
}

/// How often a window's pace is logged (debug), while it draws.
const LOG_EVERY: Duration = Duration::from_secs(5);

/// A window without an `Allow` this long is warned about.
const WAIT_WARN: Duration = Duration::from_secs(1);

impl Pacer {
    /// For a client whose screen refreshes at `refresh_mhz`.
    pub fn new(refresh_mhz: u32) -> Self {
        Pacer { pace: Pace::new(refresh_mhz), path: Path::default(), windows: HashMap::new(), described: HashSet::new() }
    }

    /// The path as quinn sees it now (`PathStats`).
    pub fn path(&mut self, path: Path) {
        self.path = path;
        self.pace.path(path);
    }

    /// The compositor described window `id` (`ToDaemon::Surface`) to this
    /// client: its commits count from now on. Again for a window already
    /// described (new memory): its count goes on.
    pub fn surface(&mut self, id: SurfaceId, _now: Instant) {
        self.described.insert(id);
    }

    /// The client's screens changed: frames in flight follow `refresh_mhz`
    /// from now on; the `Allow`s that grew.
    pub fn refresh(&mut self, refresh_mhz: u32, now: Instant) -> Vec<Allow> {
        self.pace.refresh(refresh_mhz);
        self.ask(now)
    }

    /// The compositor sent commit `serial` of `id`.
    pub fn committed(&mut self, id: SurfaceId, serial: u64, now: Instant) -> Vec<Allow> {
        let lane = Lane::Pixels(id);
        if !self.described.contains(&id) {
            // A commit of the client before (the session taken over), sent
            // before the compositor counted this window anew: its `Allow`
            // would let the window draw unpaced.
            tracing::debug!(?id, serial, "remote: a commit of a window not described to this client, not paced");
            return Vec::new();
        }
        if !self.windows.contains_key(&id) {
            // The compositor's serials need not start at 1 for this pacer.
            self.pace.start(lane, serial.saturating_sub(1));
            self.windows.insert(id, Paced { told: 0, again: None, waits: None, warned: false, held: None, sent: 0, shown: 0, from: now, log_at: None });
        }
        self.pace.committed(lane, serial, now);
        self.busy(id, now);
        self.ask(now)
    }

    /// Commit `serial` of `id` went to the client as `bytes` of tiles.
    pub fn sent(&mut self, id: SurfaceId, serial: u64, bytes: u64, now: Instant) -> Vec<Allow> {
        let Some(win) = self.windows.get_mut(&id) else { return Vec::new() };
        win.sent += 1;
        self.pace.sent(Lane::Pixels(id), serial, bytes, now);
        self.busy(id, now);
        self.ask(now)
    }

    /// Commit `serial` of `id` will never be sent (the window is hidden, or
    /// its encoding failed).
    pub fn skipped(&mut self, id: SurfaceId, serial: u64, now: Instant) -> Vec<Allow> {
        if self.windows.contains_key(&id) {
            self.pace.skipped(Lane::Pixels(id), serial, now);
        }
        self.ask(now)
    }

    /// The client presented `serial` of `id`.
    pub fn presented(&mut self, id: SurfaceId, serial: u64, now: Instant) -> Vec<Allow> {
        if let Some(win) = self.windows.get_mut(&id) {
            win.shown += 1;
            self.pace.presented(Lane::Pixels(id), serial, now);
            self.busy(id, now);
        }
        self.ask(now)
    }

    /// Window `id` is gone (or draws a scene from now on).
    pub fn gone(&mut self, id: SurfaceId, now: Instant) -> Vec<Allow> {
        self.pace.forget(Lane::Pixels(id));
        self.windows.remove(&id);
        self.described.remove(&id);
        self.ask(now)
    }

    /// When `id` last waited for an `Allow`, from and to, if it did since
    /// this was last asked: the time its program could not draw.
    pub fn held(&mut self, id: SurfaceId) -> Option<(Instant, Instant)> {
        self.windows.get_mut(&id).and_then(|w| w.held.take())
    }

    /// When the hub is to call [`Pacer::tick`] with no other event.
    pub fn wake(&self) -> Option<Instant> {
        let at = |w: &Paced| [w.again, w.log_at, w.waits.filter(|_| !w.warned).map(|since| since + WAIT_WARN)];
        self.windows.values().flat_map(at).flatten().min()
    }

    /// Time passed: asks again what waits for time, and logs.
    pub fn tick(&mut self, now: Instant) -> Vec<Allow> {
        let allows = self.ask(now);
        let Path { rtt, min_rtt, cwnd } = self.path;
        for (&id, win) in &mut self.windows {
            let (frames, bytes) = self.pace.in_flight(Lane::Pixels(id));
            if win.log_at.is_some_and(|at| now >= at) {
                let secs = now.saturating_duration_since(win.from).as_secs_f64().max(f64::EPSILON);
                let (sent_fps, shown_fps) = (f64::from(win.sent) / secs, f64::from(win.shown) / secs);
                tracing::debug!(?id, sent_fps, shown_fps, frames, bytes, ?rtt, ?min_rtt, cwnd, "remote: window pace");
                (win.sent, win.shown, win.log_at) = (0, 0, None);
            }
            if let Some(since) = win.waits.filter(|&since| !win.warned && now.saturating_duration_since(since) >= WAIT_WARN) {
                let waited = now.saturating_duration_since(since);
                tracing::warn!(?id, ?waited, up_to = win.told, frames, bytes, ?rtt, ?min_rtt, cwnd, "remote: a window has waited over a second for an Allow");
                win.warned = true;
            }
        }
        allows
    }

    /// Something happened to `id`'s frames: it is logged in a while.
    fn busy(&mut self, id: SurfaceId, now: Instant) {
        if let Some(win) = self.windows.get_mut(&id) {
            if win.log_at.is_none() {
                (win.from, win.log_at) = (now, Some(now + LOG_EVERY));
            }
        }
    }

    /// Ask every window that may not commit now again; the `Allow`s that grew.
    fn ask(&mut self, now: Instant) -> Vec<Allow> {
        let mut allows = Vec::new();
        let lanes: Vec<Lane> = self.pace.waiting().into_iter().filter(|lane| matches!(lane, Lane::Pixels(id) if self.windows.contains_key(id))).collect();
        for (lane, grant) in self.pace.up_to_many(&lanes, now) {
            let Lane::Pixels(id) = lane else { continue };
            let Some(win) = self.windows.get_mut(&id) else { continue };
            win.again = grant.again;
            let up_to = grant.up_to;
            if up_to > win.told {
                win.told = up_to;
                allows.push(Allow { id, up_to });
            }
        }
        let waiting = self.pace.waiting();
        for (&id, win) in &mut self.windows {
            if waiting.contains(&Lane::Pixels(id)) {
                win.waits.get_or_insert(now);
            } else {
                win.again = None;
                if let Some(since) = win.waits.take() {
                    (win.held, win.warned) = (Some((since, now)), false);
                }
            }
        }
        allows
    }
}
