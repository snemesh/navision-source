// SPDX-License-Identifier: FSL-1.1-ALv2
// Copyright (c) 2026 Sergey Nemesh <snemesh@gmail.com>
//! When a recording takes a frame, and when it stops by itself — the rules
//! alone, no compositor in them.
//!
//! [`Gate`]: a frame is asked for only when something on screen changed
//! since the last one ([`Stamp`]) and the frame rate allows it; between
//! frames nothing runs, and the loop is woken at the end of a pause only
//! when a change waits for it. [`Keys`]: which frames are whole ones.
//! [`over`]: the limits of a recording.

use std::time::{Duration, Instant};

/// The highest frame rate a recording may ask for.
pub const MAX_FPS: u32 = 30;
/// The leeway of a pause is at most this: half a tick of a 60 Hz screen,
/// so a frame every few seconds does not come half a second early.
const MAX_LEEWAY: Duration = Duration::from_millis(8);
/// A detached recording (nobody's connection keeps it) ends by itself after
/// this long, so a forgotten one does not run on; one tied to a client runs
/// as long as that client stays connected (a long test scenario)…
pub const MAX_DURATION: Duration = Duration::from_secs(20 * 60);
/// …and any recording once its PNGs add up to this many bytes (the disk)…
pub const MAX_BYTES: u64 = 2 * 1024 * 1024 * 1024;
/// …or this many frames.
pub const MAX_FRAMES: u64 = 20_000;
/// A whole frame at least every this many frames…
pub const KEY_EVERY: u32 = 50;
/// …and every this many ms: a player jumps anywhere drawing few frames.
pub const KEY_EVERY_MS: u64 = 10_000;
/// A change covering this much of the picture is written whole.
pub const KEY_AREA: f64 = 0.5;

/// What the screen showed when a frame was asked for: the scene's last
/// change (not the wallpaper's drift or twinkle), the pointer, whether
/// the agent's halo is lit and whether it is fading.
#[derive(Debug, Clone, Copy, PartialEq)]
pub struct Stamp {
    pub scene: Option<Instant>,
    pub pointer: (f64, f64),
    pub halo: bool,
    pub fading: bool,
}

impl Stamp {
    /// Something to record since `self`: the scene or the pointer moved,
    /// the halo came or went, or it is fading (it changes on its own).
    pub fn changed_to(&self, now: &Stamp) -> bool {
        self.scene != now.scene || self.pointer != now.pointer || self.halo != now.halo || now.fading
    }
}

#[derive(Debug, Clone, Copy, PartialEq)]
enum Stage {
    /// Nothing asked for: the next change asks.
    Idle,
    /// A capture waits for a frame in which the source changed.
    Queued,
    /// A frame came: no other before this.
    Pausing(Instant),
}

/// The frame rate and the changes of one recording.
#[derive(Debug, Clone)]
pub struct Gate {
    interval: Duration,
    stage: Stage,
    /// What the screen showed when the last capture was asked for.
    mark: Option<Stamp>,
    /// When the last capture was due: frames keep to this grid, so a
    /// frame rate as high as the screen's is not halved by its ticks
    /// coming a little early.
    slot: Option<Instant>,
}

impl Gate {
    /// At most `fps` frames a second (1 to a video's most,
    /// [`nova_record::video::MAX_FPS`]; the frames' own are [`MAX_FPS`]).
    pub fn new(fps: u32) -> Self {
        Self::every(Duration::from_secs(1) / fps.clamp(1, nova_record::video::MAX_FPS))
    }

    /// At most one frame each `interval` (a frame every few seconds too).
    pub fn every(interval: Duration) -> Self {
        Self { interval: interval.max(Duration::from_millis(1)), stage: Stage::Idle, mark: None, slot: None }
    }

    /// Whether to ask for a capture now: the first one at once, later ones
    /// when the screen changed since the last was asked for and the pause
    /// after the last frame is over.
    pub fn poll(&mut self, now: Instant, stamp: Stamp) -> bool {
        if let Stage::Pausing(until) = self.stage {
            if now < until {
                return false;
            }
            self.stage = Stage::Idle;
        }
        if self.stage != Stage::Idle || self.mark.is_some_and(|m| !m.changed_to(&stamp)) {
            return false;
        }
        self.mark = Some(stamp);
        self.stage = Stage::Queued;
        // Asked a little early or late, it takes its place on the grid:
        // on average frames come at the rate, neither above nor below.
        // After a quiet spell the grid starts again from now.
        self.slot = Some(match self.slot {
            Some(slot) if now < slot + 2 * self.interval => slot + self.interval,
            _ => now,
        });
        true
    }

    /// A capture was asked for and waits.
    pub fn queued(&self) -> bool {
        self.stage == Stage::Queued
    }

    /// The capture asked for was withdrawn: it looked at the screen and
    /// nothing in its region had changed. The next change asks again.
    pub fn unqueue(&mut self) {
        if self.stage == Stage::Queued {
            self.stage = Stage::Idle;
        }
    }

    /// The capture asked for came (or failed) at `at`: pause for the frame
    /// rate, counted from when it was due, less a quarter of the interval
    /// of leeway — the loop wakes on the screen's ticks, which come at
    /// the interval give or take, and a pause a hair too long waits a
    /// whole tick more (60 fps on a 60 Hz screen came out as 30).
    pub fn taken(&mut self, at: Instant) {
        let due = self.slot.unwrap_or(at);
        self.stage = Stage::Pausing(due + self.interval - (self.interval / 4).min(MAX_LEEWAY));
    }

    /// When the loop must wake for this recording: the end of the pause,
    /// if the screen changed during it. Otherwise never — the next change
    /// wakes the loop itself.
    pub fn wake_at(&self, stamp: &Stamp) -> Option<Instant> {
        match (self.stage, self.mark) {
            (Stage::Pausing(until), Some(mark)) if mark.changed_to(stamp) => Some(until),
            _ => None,
        }
    }
}

/// Which frames are written whole.
#[derive(Debug, Clone, Default)]
pub struct Keys {
    since: u32,
    at_ms: u64,
    size: Option<(u32, u32)>,
    force: bool,
}

impl Keys {
    /// Whether the frame at `t_ms` of `size`, a `changed` part of it
    /// different from the frame before, is a whole one: the first, one
    /// after a dropped frame, of another size, mostly changed, or due.
    pub fn whole(&mut self, t_ms: u64, size: (u32, u32), changed: f64) -> bool {
        let key = std::mem::take(&mut self.force)
            || self.size != Some(size)
            || changed >= KEY_AREA
            || self.since + 1 >= KEY_EVERY
            || t_ms.saturating_sub(self.at_ms) >= KEY_EVERY_MS;
        if key {
            (self.since, self.at_ms, self.size) = (0, t_ms, Some(size));
        } else {
            self.since += 1;
        }
        key
    }

    /// A frame was dropped: what it changed is missing, so the next is whole.
    pub fn force(&mut self) {
        self.force = true;
    }
}

/// The limits of a recording.
#[derive(Debug, Clone, Copy, PartialEq, Eq)]
pub struct Limits {
    /// `None`: no limit on time; the client's connection is its liveness.
    pub duration: Option<Duration>,
    pub bytes: u64,
    pub frames: u64,
    /// Its video goes on once its frames ran out ([`Limits::video_outlives`]).
    pub video_outlives: bool,
}

impl Default for Limits {
    fn default() -> Self {
        Self { duration: Some(MAX_DURATION), bytes: MAX_BYTES, frames: MAX_FRAMES, video_outlives: false }
    }
}

/// What a recording at its limits does ([`Limits::judge`]).
#[derive(Debug, Clone, PartialEq, Eq)]
pub enum Verdict {
    Within,
    /// No more frames are taken, for the reason given; its video goes on.
    FramesEnd(String),
    /// It stops by itself, for the reason given.
    End(String),
}

impl Limits {
    /// The limits of a recording that is `detached` from its client or not.
    pub fn of(detached: bool) -> Self {
        Self { duration: detached.then_some(MAX_DURATION), ..Self::default() }
    }

    /// The user's own recording of the screen: the video is what was asked
    /// for and the frames come beside it, so frames that ran out (their
    /// count, their bytes on disk) end the frames only. The video ends when
    /// the user stops it.
    pub fn video_outlives(self) -> Self {
        Self { video_outlives: true, ..self }
    }

    /// What a recording that ran `elapsed`, wrote `bytes` of frames and took
    /// `frames` of them does now; `video`: it records a video too.
    pub fn judge(&self, elapsed: Duration, bytes: u64, frames: u64, video: bool) -> Verdict {
        match over(self, elapsed, bytes, frames) {
            None => Verdict::Within,
            // Time is a limit of the whole recording, not of its frames.
            Some(why) if self.video_outlives && video && self.duration.is_none_or(|d| elapsed < d) => Verdict::FramesEnd(why),
            Some(why) => Verdict::End(why),
        }
    }

    /// When the recording started at `started` runs out of time, if ever.
    pub fn ends_at(&self, started: Instant) -> Option<Instant> {
        self.duration.map(|d| started + d)
    }
}

/// Why a recording that ran `elapsed`, wrote `bytes` and took `frames`
/// stops by itself; `None` while within its limits.
pub fn over(limits: &Limits, elapsed: Duration, bytes: u64, frames: u64) -> Option<String> {
    if let Some(duration) = limits.duration.filter(|d| elapsed >= *d) {
        Some(format!("the {} min limit of a detached recording", duration.as_secs() / 60))
    } else if bytes >= limits.bytes {
        Some(format!("the {} MB limit", limits.bytes / (1024 * 1024)))
    } else if frames >= limits.frames {
        Some(format!("the {} frames limit", limits.frames))
    } else {
        None
    }
}

#[cfg(test)]
mod tests {
    use super::*;

    fn stamp(scene: Option<Instant>, x: f64, fading: bool) -> Stamp {
        Stamp { scene, pointer: (x, 0.0), halo: fading, fading }
    }

    #[test]
    fn frames_are_asked_for_only_after_changes_and_at_the_frame_rate() {
        let t0 = Instant::now();
        let ms = |n: u64| t0 + Duration::from_millis(n);
        let mut g = Gate::new(8);
        let still = stamp(Some(t0), 10.0, false);
        assert!(g.poll(t0, still), "the first frame at once");
        assert!(!g.poll(ms(10), still), "one capture waits at a time");
        g.taken(ms(20));
        assert_eq!(g.wake_at(&still), None, "nothing changed: no wake-up");
        assert!(!g.poll(ms(500), still), "an unchanged screen asks for nothing, however long");
        assert!(!g.poll(ms(60_000), still));
        // The pointer moves; the pause after a frame holds back the next.
        assert!(g.poll(ms(60_010), stamp(Some(t0), 11.0, false)));
        g.taken(ms(60_020));
        let moved = stamp(Some(t0), 12.0, false);
        assert!(!g.poll(ms(60_050), moved), "within 1/8 s of the last frame");
        assert_eq!(g.wake_at(&moved), Some(ms(60_010 + 125) - MAX_LEEWAY), "a change waits: wake when the pause ends, a few ms early at most");
        assert!(g.poll(ms(60_145), moved));
        // A new scene, then the halo while it fades.
        g.taken(ms(60_150));
        assert!(g.poll(ms(60_300), stamp(Some(ms(60_290)), 12.0, false)));
        g.taken(ms(60_310));
        assert!(g.poll(ms(60_500), stamp(Some(ms(60_290)), 12.0, true)), "the halo changes by itself");
        g.taken(ms(60_510));
        assert!(g.poll(ms(60_700), stamp(Some(ms(60_290)), 12.0, true)), "while it fades");
        g.taken(ms(60_710));
        let lit = Stamp { halo: true, fading: false, ..stamp(Some(ms(60_290)), 12.0, false) };
        assert!(!g.poll(ms(60_900), lit), "a halo held at full strength changes nothing");
        // A look that found nothing changed in the region: back to idle,
        // and only the next change asks again.
        let moved = stamp(Some(ms(60_290)), 50.0, false);
        assert!(g.poll(ms(61_000), moved) && g.queued());
        g.unqueue();
        assert!(!g.queued() && !g.poll(ms(61_010), moved));
        assert!(g.poll(ms(61_020), stamp(Some(ms(60_290)), 51.0, false)));
    }

    #[test]
    fn a_frame_rate_as_high_as_the_screens_is_kept() {
        // 60 fps asked on a 60 Hz screen whose ticks wobble by a
        // millisecond, the frame drawn 3 ms after it is asked for.
        let t0 = Instant::now();
        let mut g = Gate::new(60);
        let (mut frames, mut x) = (0, 0.0);
        for tick in 0..600u64 {
            let wobble = if tick % 2 == 0 { 0 } else { 1000 };
            let now = t0 + Duration::from_micros(tick * 16_667 - wobble.min(tick * 16_667));
            x += 1.0;
            if g.poll(now, stamp(Some(t0), x, false)) {
                frames += 1;
                g.taken(now + Duration::from_millis(3));
            }
        }
        assert!((590..=600).contains(&frames), "{frames} frames of 600 ticks");
        // And never above it on a faster screen: 60 fps on 144 Hz.
        let mut g = Gate::new(60);
        let mut frames = 0;
        for tick in 0..1440u64 {
            let now = t0 + Duration::from_micros(tick * 6_944);
            x += 1.0;
            if g.poll(now, stamp(Some(t0), x, false)) {
                frames += 1;
                g.taken(now);
            }
        }
        assert!((580..=601).contains(&frames), "{frames} frames in 10 s");
    }

    #[test]
    fn a_frame_every_few_seconds_is_not_early_by_a_quarter() {
        let t0 = Instant::now();
        let ms = |n: u64| t0 + Duration::from_millis(n);
        let stamp = |n: u64| Stamp { scene: Some(ms(n)), pointer: (0.0, 0.0), halo: false, fading: false };
        let mut g = Gate::every(Duration::from_secs(2));
        assert!(g.poll(ms(0), stamp(0)));
        g.taken(ms(2));
        assert!(!g.poll(ms(1500), stamp(1500)), "not at 1.5 s");
        assert!(g.poll(ms(1995), stamp(1995)), "a few ms of leeway at most");
    }

    #[test]
    fn the_frame_rate_is_kept_within_bounds() {
        assert_eq!(Gate::new(0).interval, Duration::from_secs(1));
        assert_eq!(Gate::new(1000).interval, Duration::from_secs(1) / nova_record::video::MAX_FPS, "a video's most");
    }

    #[test]
    fn whole_frames_come_first_now_and_then_and_after_a_drop() {
        let mut k = Keys::default();
        let size = (1280, 720);
        assert!(k.whole(0, size, 0.01), "the first");
        assert!(!k.whole(100, size, 0.01));
        assert!(k.whole(200, size, 0.6), "mostly changed");
        assert!(!k.whole(300, size, 0.01));
        k.force();
        assert!(k.whole(400, size, 0.01), "after a dropped frame");
        assert!(!k.whole(500, size, 0.01));
        assert!(k.whole(600, (1920, 1080), 0.01), "another size");
        assert!(k.whole(600 + KEY_EVERY_MS, (1920, 1080), 0.01), "ten seconds on");
        let wholes = (1..=KEY_EVERY as u64 * 2).filter(|&i| k.whole(600 + KEY_EVERY_MS + i, (1920, 1080), 0.0)).count();
        assert_eq!(wholes, 2, "one every {KEY_EVERY} frames");
    }

    #[test]
    fn a_recording_stops_at_its_limits() {
        let l = Limits::default();
        assert_eq!(over(&l, Duration::from_secs(60), 1 << 20, 100), None);
        assert_eq!(over(&l, MAX_DURATION, 0, 0).as_deref(), Some("the 20 min limit of a detached recording"));
        let attached = Limits::of(false);
        assert_eq!(over(&attached, MAX_DURATION * 10, 0, 0), None, "a client's recording runs while it is connected");
        assert_eq!(attached.ends_at(Instant::now()), None);
        assert_eq!(over(&attached, Duration::ZERO, MAX_BYTES, 0).as_deref(), Some("the 2048 MB limit"), "the disk limit stays");
        assert_eq!(Limits::of(true), l);
        assert_eq!(over(&l, Duration::ZERO, MAX_BYTES, 0).as_deref(), Some("the 2048 MB limit"));
        assert_eq!(over(&l, Duration::ZERO, 0, MAX_FRAMES).as_deref(), Some("the 20000 frames limit"));
    }

    #[test]
    fn the_users_recording_ends_only_when_stopped() {
        // ⇧⊞5 → «Записать»: a screen that keeps changing (a film, a game)
        // gave a frame a second, and at 20 000 of them the video stopped too.
        let users = Limits::of(false).video_outlives();
        let six_hours = Duration::from_secs(6 * 3600);
        assert_eq!(users.judge(six_hours, 0, 100, true), Verdict::Within);
        assert_eq!(users.judge(six_hours, 0, MAX_FRAMES, true), Verdict::FramesEnd("the 20000 frames limit".into()), "the frames end, the video goes on");
        assert_eq!(users.judge(six_hours, MAX_BYTES, 0, true), Verdict::FramesEnd("the 2048 MB limit".into()));
        // A recording of frames alone has nothing left to go on with.
        assert_eq!(users.judge(six_hours, 0, MAX_FRAMES, false), Verdict::End("the 20000 frames limit".into()));
        // An agent's recording ends at its limits as ever, video or not.
        for limits in [Limits::of(false), Limits::of(true)] {
            assert_eq!(limits.judge(Duration::ZERO, 0, MAX_FRAMES, true), Verdict::End("the 20000 frames limit".into()));
            assert_eq!(limits.judge(Duration::ZERO, MAX_BYTES, 0, true), Verdict::End("the 2048 MB limit".into()));
        }
        assert_eq!(Limits::of(true).judge(MAX_DURATION, 0, 0, true), Verdict::End("the 20 min limit of a detached recording".into()));
        assert_eq!(Limits::of(true).video_outlives().judge(MAX_DURATION, MAX_BYTES, 0, true), Verdict::End("the 20 min limit of a detached recording".into()));
    }
}
