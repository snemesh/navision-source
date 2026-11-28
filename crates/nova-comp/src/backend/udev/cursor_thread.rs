// SPDX-License-Identifier: FSL-1.1-ALv2
// Copyright (c) 2026 Sergey Nemesh <snemesh@gmail.com>
//! The legacy cursor ioctls, off the main thread: the kernel applies a
//! cursor move at once when it can (amdgpu's async cursor update), but
//! makes it an ordinary commit that waits for the ones before when it
//! cannot — live, 2026-10-28, up to 12.9 ms, the main thread standing all
//! that time. Here a worker of its own makes them: the main thread hands
//! over where the plane goes and never waits; the worker takes the newest
//! position of each CRTC (a wait leaves only the last one to make) and
//! times every ioctl, telling `NOVA_PROFILE` how long and under what the
//! slow ones were (a flip queued, variable refresh) — what decides whether
//! the kernel waits.
//!
//! The worker starts with the first move and sleeps on its channel between
//! moves: nothing wakes it while the pointer rests. It ends when the
//! backend goes (the channel closes). A refused ioctl (no cursor on the
//! plane, a lost master) is told back and the cursor goes in frames again.
//!
//! Not every driver has the async update: nvidia-drm makes each move a
//! flip of its own, and the frame's commit after it waits or is refused —
//! moving the mouse halves the frame rate there; i915 with PSR2 does the
//! same at times. No table of drivers says which: the worker times its
//! own moves, and where they keep waiting for commits ([`Waits`]) it gives
//! the cursor back to the frames for good.

use crate::frame::profile::CursorMoves as Moves;
use smithay::{backend::drm::DrmDeviceFd, reexports::drm::control::{crtc, Device}};
use std::{
    collections::HashMap,
    sync::{
        atomic::{AtomicBool, AtomicU64, Ordering::Relaxed},
        mpsc, Arc,
    },
    time::{Duration, Instant},
};

/// An ioctl this long or longer waited for a commit: the async update
/// takes tens of microseconds (live avg 0.071 ms), an ordinary commit at
/// least until the one before is done (milliseconds). Only a sorting line
/// for the profile; many in a row end the moves outside frames ([`Waits`]).
const SLOW: Duration = Duration::from_millis(1);

/// Whether this driver's moves wait for commits, from the last
/// [`Waits::WINDOW`] of them: a quarter slow, and the kernel has no async
/// cursor update here. amdgpu's stay in tens of microseconds, with a slow
/// one now and then under variable refresh (well under a quarter).
#[derive(Debug, Default)]
struct Waits {
    /// The last moves, newest in bit 0: set when slow.
    recent: u32,
    seen: u32,
}

impl Waits {
    const WINDOW: u32 = 32;
    /// Not judged by fewer moves than this: the first ones after a start
    /// or a modeset may wait for it.
    const LEAST: u32 = 16;

    /// A move took `took`: true when the moves wait too often to go on.
    fn heard(&mut self, took: Duration) -> bool {
        self.recent = (self.recent << 1) | u32::from(took >= SLOW);
        self.seen = (self.seen + 1).min(Self::WINDOW);
        self.seen >= Self::LEAST && self.recent.count_ones() * 4 >= self.seen
    }
}

/// Where one CRTC's cursor plane goes, and what stood then.
#[derive(Debug, Clone, Copy)]
struct Move {
    crtc: crtc::Handle,
    at: (i32, i32),
    /// A frame was queued on the CRTC when the move was asked.
    queued: bool,
    /// The monitor ran variable refresh.
    variable: bool,
}

/// What the moves took, since the profile last took it.
#[derive(Debug, Default)]
struct Counts {
    moves: AtomicU64,
    nanos: AtomicU64,
    max_nanos: AtomicU64,
    slow_queued: AtomicU64,
    slow_free: AtomicU64,
    slow_variable: AtomicU64,
}

impl Counts {
    fn add(&self, took: Duration, m: &Move) {
        let ns = took.as_nanos().min(u64::MAX as u128) as u64;
        self.moves.fetch_add(1, Relaxed);
        self.nanos.fetch_add(ns, Relaxed);
        self.max_nanos.fetch_max(ns, Relaxed);
        if took >= SLOW {
            let to = if m.queued { &self.slow_queued } else { &self.slow_free };
            to.fetch_add(1, Relaxed);
            if m.variable {
                self.slow_variable.fetch_add(1, Relaxed);
            }
        }
    }

    fn take(&self) -> Moves {
        Moves {
            count: self.moves.swap(0, Relaxed),
            total: Duration::from_nanos(self.nanos.swap(0, Relaxed)),
            max: Duration::from_nanos(self.max_nanos.swap(0, Relaxed)),
            slow_queued: self.slow_queued.swap(0, Relaxed),
            slow_free: self.slow_free.swap(0, Relaxed),
            slow_variable: self.slow_variable.swap(0, Relaxed),
        }
    }
}

/// The worker that moves the cursor planes of one GPU.
pub(super) struct CursorThread {
    fd: DrmDeviceFd,
    tx: Option<mpsc::Sender<Move>>,
    counts: Arc<Counts>,
    refused: Arc<AtomicBool>,
    /// The driver's moves wait for commits ([`Waits`]): never tried again.
    waits: Arc<AtomicBool>,
}

impl CursorThread {
    pub fn new(fd: DrmDeviceFd) -> Self {
        Self { fd, tx: None, counts: Arc::default(), refused: Arc::default(), waits: Arc::default() }
    }

    /// Move `crtc`'s cursor plane to `at` (its top left, in the CRTC's
    /// pixels); `queued`, `variable`: what stands on it now (for the
    /// profile). False when the worker cannot be had or the kernel refused
    /// an earlier move: the frames draw the cursor then.
    pub fn send(&mut self, crtc: crtc::Handle, at: (i32, i32), queued: bool, variable: bool) -> bool {
        if !self.working() {
            return false;
        }
        let m = Move { crtc, at, queued, variable };
        if let Some(tx) = &self.tx {
            if tx.send(m).is_ok() {
                return true;
            }
            self.tx = None;
        }
        let (tx, rx) = mpsc::channel();
        let (fd, counts, refused, waits) = (self.fd.clone(), self.counts.clone(), self.refused.clone(), self.waits.clone());
        let spawned = std::thread::Builder::new().name("nova-cursor".into()).spawn(move || run(&fd, &rx, &counts, &refused, &waits));
        if let Err(err) = spawned {
            tracing::warn!(%err, "no cursor thread: the cursor goes in frames");
            self.refused.store(true, Relaxed);
            return false;
        }
        let sent = tx.send(m).is_ok();
        self.tx = Some(tx);
        sent
    }

    /// The worker moves the planes: no ioctl was refused since the session
    /// last came back, and the driver's moves do not wait for commits.
    /// While it does not, the frames carry the cursor.
    pub fn working(&self) -> bool {
        !self.refused.load(Relaxed) && !self.waits.load(Relaxed)
    }

    /// The session has the GPU again (a refusal while another console had
    /// it said nothing of the next moves): try the worker again.
    pub fn resume(&self) {
        self.refused.store(false, Relaxed);
    }

    /// The moves since the last time asked (`NOVA_PROFILE`).
    pub fn take_moves(&self) -> Moves {
        self.counts.take()
    }
}

/// The worker: the newest move of each CRTC, made and timed, until the
/// channel closes.
fn run(fd: &DrmDeviceFd, rx: &mpsc::Receiver<Move>, counts: &Counts, refused: &AtomicBool, waits: &AtomicBool) {
    let mut newest: HashMap<crtc::Handle, Move> = HashMap::new();
    let mut judge = Waits::default();
    while let Ok(first) = rx.recv() {
        newest.insert(first.crtc, first);
        while let Ok(m) = rx.try_recv() {
            newest.insert(m.crtc, m);
        }
        for (_, m) in newest.drain() {
            let started = Instant::now();
            #[allow(deprecated)] // The legacy ioctl is the point: the kernel applies it without a commit (Mutter MR !4249).
            let moved = fd.move_cursor(m.crtc, m.at);
            let took = started.elapsed();
            counts.add(took, &m);
            if judge.heard(took) && !waits.swap(true, Relaxed) {
                let (slow, of) = (judge.recent.count_ones(), judge.seen);
                let last_ms = took.as_secs_f64() * 1000.0;
                tracing::warn!(slow, of, last_ms, "this driver's cursor moves wait for commits (no async cursor update): the cursor goes in frames from now");
            }
            if let Err(err) = moved {
                tracing::warn!(%err, "the kernel refused to move the cursor outside a frame: drawn in frames from now");
                refused.store(true, Relaxed);
            }
        }
    }
}

#[cfg(test)]
mod tests {
    use super::*;

    fn move_(queued: bool, variable: bool) -> Move {
        Move { crtc: crtc::Handle::from(std::num::NonZeroU32::new(1).unwrap()), at: (0, 0), queued, variable }
    }

    #[test]
    fn a_driver_whose_moves_wait_is_found_out_and_a_hiccup_is_not() {
        let (fast, slow) = (Duration::from_micros(70), Duration::from_millis(8));
        // amdgpu: one slow move in twenty.
        let mut w = Waits::default();
        assert!(!(0..400).any(|i| w.heard(if i % 20 == 0 { slow } else { fast })));
        // nvidia-drm: every move waits for a flip — out after the least to judge by.
        let mut w = Waits::default();
        assert_eq!((1..=40).find(|_| w.heard(slow)), Some(Waits::LEAST));
        // The first moves of a session slow, then fine: not judged by them alone.
        let mut w = Waits::default();
        assert!(!(0..200).any(|i| w.heard(if i < 3 { slow } else { fast })));
        // i915 falling to the slow path half the time, after a good start.
        let mut w = Waits::default();
        assert!((0..200).any(|i| w.heard(if i > 100 && i % 2 == 0 { slow } else { fast })));
    }

    #[test]
    fn slow_moves_are_told_by_what_stood_then() {
        let c = Counts::default();
        c.add(Duration::from_micros(70), &move_(false, false));
        c.add(Duration::from_millis(13), &move_(true, true));
        c.add(Duration::from_millis(2), &move_(false, true));
        let m = c.take();
        assert_eq!((m.count, m.max, m.slow_queued, m.slow_free, m.slow_variable), (3, Duration::from_millis(13), 1, 1, 2));
        assert_eq!(m.total, Duration::from_micros(15070));
        assert_eq!(c.take(), Moves::default(), "taken once");
    }
}
