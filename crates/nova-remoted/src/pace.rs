// SPDX-License-Identifier: FSL-1.1-ALv2
// Copyright (c) 2026 Sergey Nemesh <snemesh@gmail.com>
//! The pace of frames to one client: how many frames a window may have in
//! flight (committed, not yet `Presented`), how many bytes all of them may
//! hold, and how often a scene window's `up_to` may grow. Pure: no network,
//! no clock of its own — every call is given `now`, and the path (RTT, the
//! least RTT, the congestion window) comes from quinn's `PathStats`.
//!
//! The daemon turns [`Pace::up_to`] into `Allow{id, up_to}` to the
//! compositor, which releases the window's frame callback while the
//! window's last committed serial is below `up_to`: `up_to` is the highest
//! serial the window may commit.

use nova_remote_link::quinn;
use nova_remote_protocol::surface::SurfaceId;
use std::collections::{HashMap, VecDeque};
use std::time::{Duration, Instant};

/// The least byte budget, whatever the delivery rate says.
pub const FLOOR: u64 = 256 * 1024;

/// Scene windows draw at most this often (millihertz): faster motion is
/// the Mac's own, from hints.
const SCENE_MHZ: u32 = 60_000;

/// The part of the budget kept for scenes (windows' and the shell's):
/// one quarter, which pixels never take. A pace with no pixels gives
/// scenes the whole budget.
const SCENE_SHARE: u64 = 4;

/// What QUIC says about the path, taken from `quinn::PathStats`.
#[derive(Clone, Copy, Debug, Default, PartialEq, Eq)]
pub struct Path {
    pub rtt: Duration,
    pub min_rtt: Duration,
    pub cwnd: u64,
}

impl From<&quinn::PathStats> for Path {
    fn from(stats: &quinn::PathStats) -> Self {
        Path { rtt: stats.rtt, min_rtt: stats.min_rtt, cwnd: stats.cwnd }
    }
}

/// Whose frames: a window's pixels, a window's scene (`AppFrame`), or the
/// shell's scene.
#[derive(Clone, Copy, Debug, PartialEq, Eq, Hash)]
pub enum Lane {
    Pixels(SurfaceId),
    Scene(SurfaceId),
    Shell,
}

impl Lane {
    fn is_scene(self) -> bool {
        !matches!(self, Lane::Pixels(_))
    }
}

/// Frames one window may have in flight at `rtt` with a Mac screen of
/// `refresh_mhz` (millihertz, as `hello::Screen.refresh_mhz`).
///
/// `clamp(ceil(RTT × hz) + 1, 2, hz)` with the delay taken as RTT plus one
/// Mac screen period, since the client sends `Presented` once a frame of
/// its screen (05-stage0-measure.md): `clamp(ceil(RTT × hz) + 2, 2, hz)`.
/// In integers, so that 30 ms at 100 Hz is exactly 3 periods. An unknown
/// refresh (0) counts as [`SCENE_MHZ`].
pub fn frames(rtt: Duration, refresh_mhz: u32) -> u32 {
    let refresh_mhz = if refresh_mhz == 0 { SCENE_MHZ } else { refresh_mhz };
    let periods = (rtt.as_nanos() * u128::from(refresh_mhz)).div_ceil(1_000_000_000_000);
    let most = (refresh_mhz / 1000).max(2);
    (periods + 2).min(u128::from(most)) as u32
}

/// The answer of [`Pace::up_to`].
#[derive(Clone, Copy, Debug, PartialEq, Eq)]
pub struct Grant {
    /// The highest serial the lane may commit now. Never goes down.
    pub up_to: u64,
    /// When to ask again, if the lane may not commit now and no `Presented`
    /// will say so (a window's next beat).
    pub again: Option<Instant>,
}

/// One lane's frames: committed and not yet presented, oldest first, with
/// their bytes once sent.
#[derive(Default)]
struct Flight {
    frames: VecDeque<(u64, Option<u64>)>,
    /// The highest serial committed or sent.
    last: u64,
    /// The bytes of the last frame sent: what a frame still being encoded
    /// is taken to hold.
    last_bytes: u64,
    up_to: u64,
    /// For a window (scene or pixels): when `up_to` may next grow.
    next: Option<Instant>,
}

impl Flight {
    fn bytes(&self) -> u64 {
        self.frames.iter().map(|&(_, bytes)| bytes.unwrap_or(self.last_bytes)).sum()
    }
}

/// The pace of one connection.
pub struct Pace {
    refresh_mhz: u32,
    path: Path,
    lanes: HashMap<Lane, Flight>,
    /// Bytes the client presented and when, for the last [`Pace::base`].
    shown: VecDeque<(Instant, u64)>,
}

impl Pace {
    pub fn new(refresh_mhz: u32) -> Self {
        Pace { refresh_mhz, path: Path::default(), lanes: HashMap::new(), shown: VecDeque::new() }
    }

    /// The path as quinn sees it now.
    pub fn path(&mut self, path: Path) {
        self.path = path;
    }

    /// The Mac's screen refreshes at `refresh_mhz` now (0: unknown).
    pub fn refresh(&mut self, refresh_mhz: u32) {
        self.refresh_mhz = refresh_mhz;
    }

    /// Frames in flight one window may have on the current path (also the
    /// shell's `Pace{scene_frames}`): from the least RTT, so that a queue in
    /// the network does not raise them.
    pub fn frames(&self) -> u32 {
        frames(self.path.min_rtt, self.refresh_mhz)
    }

    /// Bytes all frames in flight may hold: bytes the client presented in
    /// the last least RTT plus one Mac screen period, twice, at least
    /// [`FLOOR`].
    pub fn budget(&self, now: Instant) -> u64 {
        let base = self.base();
        let shown: u64 = self.shown.iter().filter(|&&(at, _)| now.saturating_duration_since(at) <= base).map(|&(_, bytes)| bytes).sum();
        (2 * shown).max(FLOOR)
    }

    /// The window of `lane` committed `serial`: from now on it is in flight.
    /// Every committed serial later goes to [`Pace::sent`] or to
    /// [`Pace::skipped`].
    pub fn committed(&mut self, lane: Lane, serial: u64, now: Instant) {
        let flight = self.lanes.entry(lane).or_default();
        flight.frames.push_back((serial, None));
        flight.last = flight.last.max(serial);
        self.forget_shown(now);
    }

    /// A frame of `lane` with `serial` and `bytes` went to the client; sent
    /// again under the same serial (a still video region drawn again), its
    /// bytes add up.
    pub fn sent(&mut self, lane: Lane, serial: u64, bytes: u64, now: Instant) {
        let flight = self.lanes.entry(lane).or_default();
        match flight.frames.iter_mut().find(|(s, _)| *s == serial) {
            Some(frame) => frame.1 = Some(frame.1.unwrap_or(0) + bytes),
            None => flight.frames.push_back((serial, Some(bytes))),
        }
        flight.last = flight.last.max(serial);
        flight.last_bytes = bytes;
        self.forget_shown(now);
    }

    /// The committed `serial` of `lane` will never be sent (the window is
    /// hidden, its encoding failed).
    pub fn skipped(&mut self, lane: Lane, serial: u64, now: Instant) {
        if let Some(flight) = self.lanes.get_mut(&lane) {
            flight.frames.retain(|&(s, _)| s != serial);
        }
        self.forget_shown(now);
    }

    /// `lane` is no more (its window closed, or went from pixels to a
    /// scene): its frames in flight hold no budget, and it waits for
    /// nothing.
    pub fn forget(&mut self, lane: Lane) {
        self.lanes.remove(&lane);
    }

    /// The count of `lane` starts at its window's current `serial` (a new
    /// connection, or a window first seen with a serial far from 0): nothing
    /// in flight, `serial` the last committed.
    pub fn start(&mut self, lane: Lane, serial: u64) {
        self.lanes.insert(lane, Flight { last: serial, up_to: serial, ..Flight::default() });
    }

    /// Frames of `lane` in flight and the bytes they hold.
    pub fn in_flight(&self, lane: Lane) -> (usize, u64) {
        self.lanes.get(&lane).map_or((0, 0), |flight| (flight.frames.len(), flight.bytes()))
    }

    /// The client presented `serial` of `lane` (and so every earlier one).
    pub fn presented(&mut self, lane: Lane, serial: u64, now: Instant) {
        let Some(flight) = self.lanes.get_mut(&lane) else { return };
        let mut bytes = 0;
        while let Some(&(s, b)) = flight.frames.front() {
            if s > serial {
                break;
            }
            bytes += b.unwrap_or(0);
            flight.frames.pop_front();
        }
        if bytes > 0 {
            self.shown.push_back((now, bytes));
        }
        self.forget_shown(now);
    }

    /// Lanes that may not commit now (their last committed serial reached
    /// `up_to`): the daemon asks them again after any `Presented`, `sent`
    /// (a frame's bytes known may free room) and `skipped` (its frame left
    /// the flight with no `Presented` to come).
    pub fn waiting(&self) -> Vec<Lane> {
        self.lanes.iter().filter(|(_, flight)| flight.last >= flight.up_to).map(|(&lane, _)| lane).collect()
    }

    /// The highest serial `lane` may commit now. Never goes down.
    pub fn up_to(&mut self, lane: Lane, now: Instant) -> Grant {
        self.grant(lane, now, 0)
    }

    /// [`Pace::up_to`] of each of `lanes` in one pass: a frame allowed to
    /// one lane takes room from the next ones of its share, as much as the
    /// lane's last frame sent.
    pub fn up_to_many(&mut self, lanes: &[Lane], now: Instant) -> Vec<(Lane, Grant)> {
        // Bytes allowed in this pass: of scenes, of pixels.
        let (mut scenes, mut pixels) = (0, 0);
        let mut grants = Vec::with_capacity(lanes.len());
        for &lane in lanes {
            let allowed = if lane.is_scene() { &mut scenes } else { &mut pixels };
            let before = self.lanes.get(&lane).map_or(0, |flight| flight.up_to);
            let grant = self.grant(lane, now, *allowed);
            if grant.up_to > before {
                *allowed += self.lanes.get(&lane).map_or(0, |flight| flight.last_bytes);
            }
            grants.push((lane, grant));
        }
        grants
    }

    /// [`Pace::up_to`] with `allowed` bytes more taken in `lane`'s share.
    fn grant(&mut self, lane: Lane, now: Instant, allowed: u64) -> Grant {
        let frames = self.frames() as usize;
        let room = self.room(lane.is_scene(), now, allowed);
        // Scene windows keep to the Mac's screen at most 60 Hz; pixel
        // windows to the Mac's screen, since it shows one frame a period.
        let period = match lane {
            Lane::Scene(_) => Some(scene_period(self.refresh_mhz)),
            Lane::Pixels(_) => Some(period(if self.refresh_mhz == 0 { SCENE_MHZ } else { self.refresh_mhz })),
            Lane::Shell => None,
        };
        let flight = self.lanes.entry(lane).or_default();
        let fits = flight.frames.is_empty() || (flight.frames.len() < frames && room);
        let beat = if period.is_some() { flight.next.filter(|&next| now < next) } else { None };
        if flight.up_to > flight.last {
            return Grant { up_to: flight.up_to, again: None };
        }
        if fits && beat.is_none() {
            flight.up_to = flight.last + 1;
            if let Some(period) = period {
                // Keep to the beat; start it again after a pause.
                flight.next = Some(match flight.next {
                    Some(next) if now < next + period => next + period,
                    _ => now + period,
                });
            }
        }
        // A pixel window held by frames or bytes waits for a `Presented`
        // (or `sent`, `skipped`), not for time.
        let again = match lane {
            _ if flight.up_to > flight.last => None,
            Lane::Pixels(_) if !fits => None,
            _ => beat,
        };
        Grant { up_to: flight.up_to, again }
    }

    /// Is there room in the share of scenes (`scene`) or of pixels for one
    /// more frame, with `allowed` bytes more taken? Scenes keep their
    /// quarter against pixels; in a pace with no pixels (`Scenes`' own)
    /// they take the whole budget.
    fn room(&self, scene: bool, now: Instant, allowed: u64) -> bool {
        let budget = self.budget(now);
        let pixels = self.lanes.keys().any(|lane| !lane.is_scene());
        let share = match (scene, pixels) {
            (true, true) => budget / SCENE_SHARE,
            (true, false) => budget,
            (false, _) => budget - budget / SCENE_SHARE,
        };
        let bytes: u64 = self.lanes.iter().filter(|(lane, _)| lane.is_scene() == scene).map(|(_, flight)| flight.bytes()).sum();
        bytes + allowed < share
    }

    /// How far back presented bytes count to the budget: the least RTT plus
    /// one Mac screen period, since `Presented` comes once a frame of the
    /// Mac's screen.
    fn base(&self) -> Duration {
        self.path.min_rtt + period(if self.refresh_mhz == 0 { SCENE_MHZ } else { self.refresh_mhz })
    }

    fn forget_shown(&mut self, now: Instant) {
        let base = self.base();
        while self.shown.front().is_some_and(|&(at, _)| now.saturating_duration_since(at) > base) {
            self.shown.pop_front();
        }
    }
}

/// How often a scene window's `up_to` may grow: the Mac's screen, at most
/// [`SCENE_MHZ`].
fn scene_period(refresh_mhz: u32) -> Duration {
    period(if refresh_mhz == 0 { SCENE_MHZ } else { refresh_mhz.min(SCENE_MHZ) })
}

/// One period of `mhz` (millihertz, not 0).
fn period(mhz: u32) -> Duration {
    Duration::from_nanos(1_000_000_000_000 / u64::from(mhz))
}

#[cfg(test)]
mod tests {
    use super::*;

    const MIB: u64 = 1 << 20;
    const KIB: u64 = 1 << 10;

    fn ms(n: u64) -> Duration {
        Duration::from_millis(n)
    }

    fn path(rtt: Duration) -> Path {
        Path { rtt, min_rtt: rtt, cwnd: 1 << 20 }
    }

    fn pace(rtt: Duration, refresh_mhz: u32) -> Pace {
        let mut p = Pace::new(refresh_mhz);
        p.path(path(rtt));
        p
    }

    /// May `lane`, whose last committed serial is `last`, commit one more?
    fn may_commit(p: &mut Pace, lane: Lane, last: u64, now: Instant) -> bool {
        p.up_to(lane, now).up_to > last
    }

    // Reading of "с поправкой на то, что Presented приходит раз за кадр
    // экрана Mac" (05-stage0-measure.md:65): the acknowledgement comes up
    // to one Mac screen period after the RTT, so the delay the frames in
    // flight must cover is RTT + 1/hz:
    //   clamp(ceil((RTT + 1/hz) × hz) + 1, 2, hz) = clamp(ceil(RTT × hz) + 2, 2, hz).
    // Integer arithmetic: 30 ms × 100 Hz is exactly 3 periods, not 4.
    #[test]
    fn frames_by_rtt_and_refresh() {
        let table: [(u64, [u32; 3]); 3] = [
            //  RTT      60   100  120 Hz
            (0, [2, 2, 2]),
            (30, [4, 5, 6]),
            (80, [7, 10, 12]),
        ];
        let rates = [60_000, 100_000, 120_000];
        for (rtt, want) in table {
            for (mhz, want) in rates.iter().zip(want) {
                assert_eq!(frames(ms(rtt), *mhz), want, "RTT {rtt} ms at {} Hz", mhz / 1000);
            }
        }
    }

    #[test]
    fn frames_top_out_at_the_refresh_rate() {
        assert_eq!(frames(Duration::from_secs(2), 60_000), 60);
        assert_eq!(frames(Duration::from_secs(2), 120_000), 120);
        // 59.94 Hz is not rounded into a third frame at RTT 0.
        assert_eq!(frames(Duration::ZERO, 59_940), 2);
    }

    #[test]
    fn degenerate_inputs_do_not_panic() {
        // An unknown refresh (0) or one below the floor of 2 frames must not
        // reach `clamp(x, 2, hz)` with hz < 2 (that panics).
        for mhz in [0, 1, 1_000] {
            let n = frames(ms(80), mhz);
            assert!((2..=60).contains(&n), "{mhz} mHz gave {n} frames");
        }
        let mut p = Pace::new(0);
        p.path(Path { rtt: Duration::ZERO, min_rtt: Duration::ZERO, cwnd: 0 });
        let t0 = Instant::now();
        assert!(p.frames() >= 2);
        assert_eq!(p.budget(t0), FLOOR);
        assert!(may_commit(&mut p, Lane::Pixels(SurfaceId(1)), 0, t0));
    }

    #[test]
    fn path_comes_from_quinn_path_stats() {
        let mut stats = quinn::PathStats::default();
        stats.rtt = ms(80);
        stats.min_rtt = ms(31);
        stats.cwnd = 123_456;
        assert_eq!(Path::from(&stats), Path { rtt: ms(80), min_rtt: ms(31), cwnd: 123_456 });
    }

    // T7b: was `frames_follow_the_path_rtt` (7 frames at RTT 80, least RTT
    // 10). Frames now come from the least RTT plus a Mac screen period, so
    // that a queue in the network does not raise them.
    #[test]
    fn frames_follow_the_least_rtt() {
        let mut p = Pace::new(60_000);
        p.path(Path { rtt: ms(80), min_rtt: ms(10), cwnd: 1 << 20 });
        assert_eq!(p.frames(), frames(ms(10), 60_000));
        assert_eq!(p.frames(), 3);
        p.path(path(ms(30)));
        assert_eq!(p.frames(), 4);
    }

    #[test]
    fn budget_is_twice_what_was_presented_in_the_least_rtt_and_a_mac_frame() {
        let t0 = Instant::now();
        let w = Lane::Pixels(SurfaceId(1));
        let mut p = pace(ms(50), 60_000);
        // Nothing presented yet: the floor.
        assert_eq!(p.budget(t0), FLOOR);
        p.sent(w, 1, MIB, t0 + ms(90));
        p.presented(w, 1, t0 + ms(100));
        assert_eq!(p.budget(t0 + ms(120)), 2 * MIB);
        // Presented more than an RTT ago: no longer counted.
        assert_eq!(p.budget(t0 + ms(200)), FLOOR);
        // A small delivery rate never takes the budget below the floor.
        p.sent(w, 2, 100 * KIB, t0 + ms(290));
        p.presented(w, 2, t0 + ms(300));
        assert_eq!(p.budget(t0 + ms(310)), FLOOR);
    }

    #[test]
    fn presented_frees_every_earlier_frame() {
        let t0 = Instant::now();
        let w = Lane::Pixels(SurfaceId(1));
        let mut p = pace(Duration::ZERO, 60_000);
        assert_eq!(p.frames(), 2);
        // T68: one frame a Mac screen period at most, so the asks are 17 ms
        // apart (60 Hz).
        assert!(may_commit(&mut p, w, 0, t0));
        p.sent(w, 1, KIB, t0);
        assert!(may_commit(&mut p, w, 1, t0 + ms(17)));
        p.sent(w, 2, KIB, t0 + ms(17));
        // Two in flight, two allowed.
        assert!(!may_commit(&mut p, w, 2, t0 + ms(34)));
        // The client shows the latest only: `Presented` 2 frees 1 and 2,
        // so two may be in flight again.
        p.presented(w, 2, t0 + ms(35));
        assert!(may_commit(&mut p, w, 2, t0 + ms(35)));
        p.sent(w, 3, KIB, t0 + ms(35));
        // A late, older `Presented` changes nothing and does not panic.
        p.presented(w, 1, t0 + ms(36));
        assert!(may_commit(&mut p, w, 3, t0 + ms(52)));
        p.sent(w, 4, KIB, t0 + ms(52));
        assert!(!may_commit(&mut p, w, 4, t0 + ms(69)));
        // `Presented` of a lane never sent does not panic either.
        p.presented(Lane::Pixels(SurfaceId(99)), 7, t0 + ms(2));
    }

    // `up_to` never goes down, so a check that grants a frame cannot be
    // taken back: the tests below send first and ask after, and compare
    // with a second `Pace` rather than asking the same one twice.

    #[test]
    fn big_frame_still_goes() {
        let t0 = Instant::now();
        let w = Lane::Pixels(SurfaceId(1));
        let other = Lane::Pixels(SurfaceId(2));
        let mut p = pace(Duration::ZERO, 60_000);
        assert_eq!(p.budget(t0), FLOOR);
        // A frame of 16 budgets in flight: no second one for that window...
        p.sent(w, 1, 4 * MIB, t0);
        assert!(!may_commit(&mut p, w, 1, t0 + ms(1)));
        // ...but another window with nothing in flight gets its one frame.
        assert!(may_commit(&mut p, other, 0, t0 + ms(1)));
        p.sent(other, 1, 4 * MIB, t0 + ms(1));
        assert!(!may_commit(&mut p, other, 1, t0 + ms(2)));
        // Once presented, the next one may go again, though still too big.
        p.presented(w, 1, t0 + ms(5));
        assert!(may_commit(&mut p, w, 1, t0 + ms(5)));
    }

    #[test]
    fn pixels_wait_when_pixels_fill_the_budget() {
        let t0 = Instant::now();
        let a = Lane::Pixels(SurfaceId(1));
        // Alone, a small frame in flight leaves room for a second.
        let mut alone = pace(Duration::ZERO, 60_000);
        alone.sent(a, 1, KIB, t0);
        assert!(may_commit(&mut alone, a, 1, t0));
        // Two other windows fill the budget many times over: it waits.
        let mut p = pace(Duration::ZERO, 60_000);
        p.sent(a, 1, KIB, t0);
        p.sent(Lane::Pixels(SurfaceId(2)), 1, 4 * MIB, t0);
        p.sent(Lane::Pixels(SurfaceId(3)), 1, 4 * MIB, t0);
        assert!(!may_commit(&mut p, a, 1, t0));
    }

    #[test]
    fn scene_share_is_not_taken_by_pixels() {
        let t0 = Instant::now();
        let scene = Lane::Scene(SurfaceId(10));
        let mut p = pace(Duration::ZERO, 60_000);
        for id in 1..=4 {
            p.sent(Lane::Pixels(SurfaceId(id)), 1, 4 * MIB, t0);
        }
        // A pixel window with a small frame in flight waits...
        p.sent(Lane::Pixels(SurfaceId(5)), 1, KIB, t0);
        assert!(!may_commit(&mut p, Lane::Pixels(SurfaceId(5)), 1, t0));
        // ...a scene window does not: its first frame goes at once and its
        // second (two frames allowed at RTT 0) within a frame of the screen.
        assert!(may_commit(&mut p, scene, 0, t0));
        p.sent(scene, 1, 2 * KIB, t0);
        assert!(may_commit(&mut p, scene, 1, t0 + ms(17)));
    }

    #[test]
    fn shell_scene_bytes_are_counted() {
        let t0 = Instant::now();
        let scene = Lane::Scene(SurfaceId(10));
        // Without the shell's bytes, a small scene frame in flight leaves
        // room for a second.
        let mut alone = pace(Duration::ZERO, 60_000);
        alone.sent(scene, 1, KIB, t0);
        assert!(may_commit(&mut alone, scene, 1, t0 + ms(17)));
        // The shell's scene fills the scenes' share: the window's second
        // frame waits, but another scene window still gets its one.
        let mut p = pace(Duration::ZERO, 60_000);
        p.sent(scene, 1, KIB, t0);
        p.sent(Lane::Shell, 1, 4 * MIB, t0);
        assert!(!may_commit(&mut p, scene, 1, t0 + ms(17)));
        assert!(may_commit(&mut p, Lane::Scene(SurfaceId(11)), 0, t0 + ms(17)));
        // The shell's frame presented: room again.
        p.presented(Lane::Shell, 1, t0 + ms(20));
        assert!(may_commit(&mut p, scene, 1, t0 + ms(34)));
    }

    /// Frames a window that commits as soon as it may (once per 250 µs
    /// step) and is presented at once gets in the second of two seconds
    /// (the first holds the frames allowed at the start).
    fn frames_in_second_second(lane: Lane, refresh_mhz: u32) -> u64 {
        let t0 = Instant::now();
        let mut p = pace(Duration::ZERO, refresh_mhz);
        let step = Duration::from_micros(250);
        let mut last = 0;
        let mut counted = 0;
        for i in 0..8_000u32 {
            let now = t0 + step * i;
            if p.up_to(lane, now).up_to > last {
                last += 1;
                p.sent(lane, last, 10 * KIB, now);
                p.presented(lane, last, now);
                if i >= 4_000 {
                    counted += 1;
                }
            }
        }
        counted
    }

    #[test]
    fn scene_allow_at_most_60hz() {
        let scene = Lane::Scene(SurfaceId(10));
        // (Mac screen, frames a second the scene window may draw)
        for (mhz, want) in [(30_000, 30), (50_000, 50), (60_000, 60), (100_000, 60), (120_000, 60)] {
            let got = frames_in_second_second(scene, mhz);
            assert!((want - 1..=want + 1).contains(&got), "{} Hz Mac: scene window drew {got} frames in a second, want ~{want}", mhz / 1000);
        }
        // Pixel windows: at the Mac's rate with no 60 Hz cap (T68,
        // `t68_pixels_allow_once_a_mac_frame`).
    }

    // ---- T7b: no window stops for good, no queue raises the pace ----

    /// One Mac screen period at `refresh_mhz`.
    fn mac_frame(refresh_mhz: u32) -> Duration {
        Duration::from_nanos(1_000_000_000_000 / u64::from(refresh_mhz))
    }

    #[test]
    fn hidden_window_does_not_freeze() {
        let t0 = Instant::now();
        let mut p = pace(Duration::ZERO, 60_000);
        // The window committed 1 while hidden: the daemon sends nothing and
        // says so. The window may commit 2.
        let hidden = Lane::Pixels(SurfaceId(1));
        assert!(may_commit(&mut p, hidden, 0, t0));
        p.committed(hidden, 1, t0);
        p.skipped(hidden, 1, t0);
        assert!(may_commit(&mut p, hidden, 1, t0 + ms(17)), "hidden pixel window: skipped 1, yet may not commit 2 — it stands for good");
        // A hidden scene window, on its next beat.
        let scene = Lane::Scene(SurfaceId(10));
        assert!(may_commit(&mut p, scene, 0, t0));
        p.committed(scene, 1, t0);
        p.skipped(scene, 1, t0);
        assert!(may_commit(&mut p, scene, 1, t0 + ms(17)), "hidden scene window: skipped 1, yet may not commit 2 a beat later");
        // A skipped frame was never presented: it does not count to the budget.
        assert_eq!(p.budget(t0 + ms(17)), FLOOR);
    }

    #[test]
    fn failed_encoding_does_not_freeze() {
        let t0 = Instant::now();
        let w = Lane::Pixels(SurfaceId(1));
        let mut p = pace(Duration::ZERO, 60_000);
        assert_eq!(p.frames(), 2);
        // T68: asks a Mac screen period (17 ms at 60 Hz) apart.
        assert!(may_commit(&mut p, w, 0, t0));
        p.committed(w, 1, t0);
        p.sent(w, 1, KIB, t0);
        assert!(may_commit(&mut p, w, 1, t0 + ms(17)));
        // The encoding of 2 failed: only 1 is in flight, of 2 allowed.
        p.committed(w, 2, t0 + ms(17));
        p.skipped(w, 2, t0 + ms(18));
        assert!(may_commit(&mut p, w, 2, t0 + ms(34)), "encoding of 2 failed and was skipped, yet 3 may not be committed");
        p.committed(w, 3, t0 + ms(34));
        p.sent(w, 3, KIB, t0 + ms(35));
        // 1 and 3 in flight: two of two.
        assert!(!may_commit(&mut p, w, 3, t0 + ms(51)));
        p.presented(w, 3, t0 + ms(55));
        assert!(may_commit(&mut p, w, 3, t0 + ms(55)));
    }

    #[test]
    fn frame_is_in_flight_from_its_commit() {
        let t0 = Instant::now();
        let w = Lane::Pixels(SurfaceId(1));
        let mut p = pace(Duration::ZERO, 60_000);
        assert_eq!(p.frames(), 2);
        // T68: asks a Mac screen period (17 ms at 60 Hz) apart.
        assert!(may_commit(&mut p, w, 0, t0));
        p.committed(w, 1, t0);
        // 1 is still being encoded (no `sent` yet): the window draws 2
        // meanwhile.
        assert!(may_commit(&mut p, w, 1, t0 + ms(17)), "frame 1 committed, not yet sent: the window may not draw 2 — encoding stands in its way");
        p.committed(w, 2, t0 + ms(18));
        // Two committed, none sent: both in flight, a third waits.
        assert!(!may_commit(&mut p, w, 2, t0 + ms(34)));
        // `sent` gives the bytes of a frame already counted: no frame more.
        p.sent(w, 1, KIB, t0 + ms(35));
        p.sent(w, 2, KIB, t0 + ms(36));
        assert!(!may_commit(&mut p, w, 2, t0 + ms(36)));
        p.presented(w, 1, t0 + ms(40));
        assert!(may_commit(&mut p, w, 2, t0 + ms(40)), "1 presented, 2 in flight: 3 may go (a `sent` after `committed` counted twice?)");
    }

    #[test]
    fn committed_frame_holds_the_bytes_of_the_last_one_until_sent() {
        let t0 = Instant::now();
        let a = Lane::Pixels(SurfaceId(1));
        let b = Lane::Pixels(SurfaceId(2));
        let later = t0 + ms(200);
        // A drew one big frame long ago: the budget is back at the floor.
        let start = || {
            let mut p = pace(Duration::ZERO, 60_000);
            p.sent(a, 1, 4 * MIB, t0);
            p.presented(a, 1, t0 + ms(1));
            p.sent(b, 1, KIB, later);
            p
        };
        let mut p = start();
        assert_eq!(p.budget(later), FLOOR);
        // A commits 2: until it is sent it counts as big as 1, so B's
        // second frame waits.
        p.committed(a, 2, later);
        assert!(!may_commit(&mut p, b, 1, later), "A's frame 2 is being encoded and holds no bytes: B goes past the budget");
        // Sent, 2 is small: room for B.
        p.sent(a, 2, KIB, later + ms(1));
        assert!(may_commit(&mut p, b, 1, later + ms(1)), "A's frame 2 was sent small, yet B still waits");
        // Skipped instead: it holds nothing.
        let mut p = start();
        p.committed(a, 2, later);
        assert!(!may_commit(&mut p, b, 1, later));
        p.skipped(a, 2, later + ms(1));
        assert!(may_commit(&mut p, b, 1, later + ms(1)), "A's frame 2 was skipped, yet B still waits");
        assert_eq!(p.budget(later + ms(1)), FLOOR);
    }

    #[test]
    fn scene_refused_by_the_beat_is_told_when_to_ask_again() {
        let t0 = Instant::now();
        let scene = Lane::Scene(SurfaceId(10));
        // Mac 120 Hz: `Presented` comes after 8 ms, the 60 Hz beat after 16.7.
        let mut p = pace(Duration::ZERO, 120_000);
        assert!(may_commit(&mut p, scene, 0, t0));
        p.committed(scene, 1, t0);
        p.sent(scene, 1, 2 * KIB, t0);
        p.presented(scene, 1, t0 + ms(8));
        let grant = p.up_to(scene, t0 + ms(8));
        assert_eq!(grant.up_to, 1, "the beat is 60 Hz: no frame 2 at 8 ms");
        let again = grant.again.expect("refused by the beat with no time to ask again: no event comes, the window stands");
        assert!(again > t0 + ms(8) && again <= t0 + mac_frame(60_000) + Duration::from_nanos(1), "ask again at {:?}, want the next beat (16.7 ms)", again - t0);
        assert!(p.up_to(scene, again).up_to > 1, "asked at the time it said, the scene window may still not draw");
    }

    #[test]
    fn window_waiting_for_room_is_asked_again_after_another_presented() {
        let t0 = Instant::now();
        let a = Lane::Pixels(SurfaceId(1));
        let b = Lane::Pixels(SurfaceId(2));
        let c = Lane::Pixels(SurfaceId(3));
        let mut p = pace(Duration::ZERO, 60_000);
        p.sent(a, 1, KIB, t0);
        p.sent(b, 1, 4 * MIB, t0);
        p.sent(c, 1, 4 * MIB, t0);
        // B and C fill the budget: A's second frame waits for room.
        assert!(!may_commit(&mut p, a, 1, t0));
        assert!(p.waiting().contains(&a), "A waits for room, but Pace does not list it: nobody asks it again");
        // B's and C's `Presented` free the room; A's own has not come.
        p.presented(b, 1, t0 + ms(5));
        p.presented(c, 1, t0 + ms(5));
        assert!(p.waiting().contains(&a), "after another window's Presented, A must be among those the daemon asks again");
        assert!(may_commit(&mut p, a, 1, t0 + ms(5)));
        assert!(!p.waiting().contains(&a), "A got its frame: it no longer waits");
    }

    /// Events of [`Daemon`].
    #[derive(Clone, Copy)]
    enum Event {
        Presented(usize, u64),
        Again(usize),
    }

    /// A daemon that asks `Pace` only when something happens, as the real
    /// one will (T16, T35): after a window commits, after any `Presented`
    /// (that lane, then every waiting one) and at the time an answer said to
    /// ask again (one timer per lane). Each window commits as soon as it
    /// may, the daemon sends at once and the client presents `delay` later.
    /// No other event: no polling.
    struct Daemon<'a> {
        pace: &'a mut Pace,
        lanes: Vec<Lane>,
        delay: Duration,
        last: Vec<u64>,
        timer: Vec<Option<Instant>>,
        queue: Vec<(Instant, Event)>,
        /// The most frames each lane had in flight (T68).
        most: Vec<usize>,
    }

    impl<'a> Daemon<'a> {
        fn new(pace: &'a mut Pace, lanes: &[Lane], delay: Duration) -> Self {
            let n = lanes.len();
            Daemon { pace, lanes: lanes.to_vec(), delay, last: vec![0; n], timer: vec![None; n], queue: Vec::new(), most: vec![0; n] }
        }

        fn ask(&mut self, i: usize, now: Instant) {
            let lane = self.lanes[i];
            loop {
                let grant = self.pace.up_to(lane, now);
                if let Some(at) = grant.again {
                    assert!(at > now, "{lane:?}: told to ask again at once");
                    if self.timer[i].is_none_or(|t| at < t) {
                        self.timer[i] = Some(at);
                        self.queue.push((at, Event::Again(i)));
                    }
                }
                if grant.up_to <= self.last[i] {
                    break;
                }
                self.last[i] += 1;
                let serial = self.last[i];
                self.pace.committed(lane, serial, now);
                self.pace.sent(lane, serial, 2 * KIB, now);
                self.most[i] = self.most[i].max(self.pace.in_flight(lane).0);
                self.queue.push((now + self.delay, Event::Presented(i, serial)));
            }
        }

        /// Frames of each lane presented in the second of two seconds.
        fn second_second(&mut self) -> Vec<u64> {
            let t0 = Instant::now();
            let (from, until) = (t0 + Duration::from_secs(1), t0 + Duration::from_secs(2));
            let mut counted = vec![0; self.lanes.len()];
            for i in 0..self.lanes.len() {
                self.ask(i, t0);
            }
            let mut steps = 0;
            while let Some(k) = (0..self.queue.len()).min_by_key(|&k| self.queue[k].0) {
                let (now, event) = self.queue.swap_remove(k);
                if now >= until {
                    break;
                }
                steps += 1;
                assert!(steps < 100_000, "the daemon spins");
                match event {
                    Event::Presented(i, serial) => {
                        self.pace.presented(self.lanes[i], serial, now);
                        if now >= from {
                            counted[i] += 1;
                        }
                        self.ask(i, now);
                        for lane in self.pace.waiting() {
                            if let Some(j) = self.lanes.iter().position(|&l| l == lane) {
                                self.ask(j, now);
                            }
                        }
                    }
                    Event::Again(i) => {
                        if self.timer[i] == Some(now) {
                            self.timer[i] = None;
                            self.ask(i, now);
                        }
                    }
                }
            }
            counted
        }
    }

    #[test]
    fn scene_window_goes_on_without_outside_events() {
        let scene = Lane::Scene(SurfaceId(10));
        // The client presents a frame of the Mac's screen later; the scene
        // window draws at the Mac's rate, at most 60 Hz.
        for (mhz, want) in [(120_000, 60), (100_000, 60), (60_000, 60), (50_000, 50)] {
            let mut p = pace(Duration::ZERO, mhz);
            let got = Daemon::new(&mut p, &[scene], mac_frame(mhz)).second_second()[0];
            assert!((want - 1..=want + 1).contains(&got), "{} Hz Mac: scene window drew {got} frames in a second with no outside events, want ~{want}", mhz / 1000);
        }
    }

    #[test]
    fn growing_rtt_with_the_same_least_rtt_keeps_frames() {
        // A queue in the network raises the smoothed RTT; the least RTT
        // stays. Frames in flight must not grow with the queue (Wi-Fi at
        // 60 Hz: 4 → 11).
        let mut p = Pace::new(60_000);
        for rtt in [30, 40, 60, 100, 150] {
            p.path(Path { rtt: ms(rtt), min_rtt: ms(30), cwnd: 1 << 20 });
            assert_eq!(p.frames(), 4, "RTT {rtt} ms, least RTT 30 ms at 60 Hz");
        }
    }

    #[test]
    fn growing_rtt_with_the_same_least_rtt_keeps_the_budget() {
        let t0 = Instant::now();
        let w = Lane::Pixels(SurfaceId(1));
        let mut calm = pace(ms(30), 60_000);
        let mut queued = Pace::new(60_000);
        queued.path(Path { rtt: ms(150), min_rtt: ms(30), cwnd: 1 << 20 });
        // The same frames, presented once a Mac frame.
        for k in 0..30u32 {
            let at = t0 + mac_frame(60_000) * k;
            for p in [&mut calm, &mut queued] {
                p.sent(w, u64::from(k) + 1, 100 * KIB, at);
                p.presented(w, u64::from(k) + 1, at + ms(30));
            }
        }
        let now = t0 + mac_frame(60_000) * 29 + ms(31);
        assert!(calm.budget(now) > FLOOR);
        assert_eq!(queued.budget(now), calm.budget(now), "RTT 150 ms, most of it queue, least RTT 30 ms: the budget grew with the queue");
    }

    #[test]
    fn at_home_budget_holds_between_presented_batches() {
        // RTT 2 ms, Mac 60 Hz: `Presented` comes once a Mac frame (16.7 ms),
        // so the bytes presented "in the last RTT" are mostly none.
        let t0 = Instant::now();
        let w = Lane::Pixels(SurfaceId(1));
        let big = 400 * KIB;
        let mut p = pace(ms(2), 60_000);
        for k in 0..10u32 {
            let at = t0 + mac_frame(60_000) * k;
            p.sent(w, u64::from(k) + 1, big, at);
            p.presented(w, u64::from(k) + 1, at + ms(2));
            if k >= 1 {
                for gap in 3..=16 {
                    let budget = p.budget(at + ms(gap));
                    assert!(budget >= 2 * big, "{} ms after a Presented of {} KiB: budget {} KiB (floor {} KiB)", gap - 2, big / KIB, budget / KIB, FLOOR / KIB);
                }
            }
        }
        // A second big frame may go while the first is in flight: not one
        // by one.
        let at = t0 + mac_frame(60_000) * 10;
        p.sent(w, 11, big, at);
        assert!(may_commit(&mut p, w, 11, at + ms(1)), "RTT 2 ms: a second {} KiB frame waits for the first — stop and wait", big / KIB);
    }

    // ---- T16: lanes that end, and lanes that start late ----

    #[test]
    fn forgotten_lane_frees_the_share_and_waits_for_nothing() {
        let t0 = Instant::now();
        let a = Lane::Pixels(SurfaceId(1));
        let closed = Lane::Pixels(SurfaceId(2));
        let to_scene = Lane::Pixels(SurfaceId(3));
        let mut p = pace(Duration::ZERO, 60_000);
        p.sent(a, 1, KIB, t0);
        p.sent(closed, 1, 4 * MIB, t0);
        p.sent(to_scene, 1, 4 * MIB, t0);
        assert!(!may_commit(&mut p, a, 1, t0), "two big frames in flight fill the budget");
        // One window closed, the other draws a scene from now on: their
        // pixels in flight will never be presented.
        p.forget(closed);
        p.forget(to_scene);
        let waiting = p.waiting();
        assert!(!waiting.contains(&closed) && !waiting.contains(&to_scene), "a forgotten lane is still asked again after every Presented: {waiting:?}");
        assert!(may_commit(&mut p, a, 1, t0 + ms(1)), "frames of forgotten lanes still hold the budget: A waits for good");
        assert_eq!(p.budget(t0 + ms(1)), FLOOR, "a forgotten frame was never presented");
    }

    #[test]
    fn lane_starts_at_the_windows_serial() {
        let t0 = Instant::now();
        let w = Lane::Pixels(SurfaceId(1));
        // A new connection: the window has committed 1200 frames already.
        let mut p = pace(ms(30), 60_000);
        p.start(w, 1200);
        let grant = p.up_to(w, t0);
        assert!(grant.up_to > 1200, "a window at serial 1200 allowed up to {}: it may not commit and stands for good", grant.up_to);
        assert_eq!(grant.up_to, 1201, "one frame at a time, as from 0");
        // And it goes on from there.
        p.committed(w, 1201, t0 + ms(1));
        assert!(may_commit(&mut p, w, 1201, t0 + ms(17)), "30 ms at 60 Hz: 4 frames, 1 in flight, a Mac frame later");
    }

    // ---- T16b: a Mac screen of unknown refresh ----

    #[test]
    fn unknown_refresh_counts_frames_as_60hz() {
        // `base()` and `scene_period()` take an unknown refresh (0) as 60 Hz;
        // frames in flight must too, not 2 at any RTT.
        for rtt in [0, 10, 30, 80, 2000] {
            assert_eq!(frames(ms(rtt), 0), frames(ms(rtt), 60_000), "RTT {rtt} ms, refresh unknown (0): frames as at 60 Hz");
        }
        // Measured (05-stage0/t16): frames=2 at least RTT 81 ms, ~21 frames a second.
        let mut p = Pace::new(0);
        p.path(Path { rtt: ms(80), min_rtt: ms(80), cwnd: 1 << 20 });
        assert_eq!(p.frames(), 7, "refresh unknown (0), least RTT 80 ms");
    }

    // ---- T44d: a pace of scenes alone ----

    /// `Scenes` keeps a pace of its own with scene lanes only: the quarter
    /// kept for scenes against pixels leaves three quarters to no one. With
    /// no pixels in the pace the scenes take the whole budget: at 60 Hz and
    /// a least RTT of 30 ms (4 frames) a window may have three frames of
    /// 100 KiB in flight within the floor of 256 KiB, not one.
    #[test]
    fn scenes_alone_take_the_whole_budget() {
        let t0 = Instant::now();
        let scene = Lane::Scene(SurfaceId(10));
        let mut p = pace(ms(30), 60_000);
        assert_eq!((p.frames(), p.budget(t0)), (4, FLOOR), "the case: 4 frames, the floor");
        assert!(may_commit(&mut p, scene, 0, t0));
        p.sent(scene, 1, 100 * KIB, t0);
        assert!(
            may_commit(&mut p, scene, 1, t0 + ms(17)),
            "100 KiB in flight of a pace with scenes only: the scenes' quarter (64 KiB) is full, but no pixels take the rest of {} KiB",
            FLOOR / KIB
        );
        p.sent(scene, 2, 100 * KIB, t0 + ms(17));
        assert!(may_commit(&mut p, scene, 2, t0 + ms(34)), "200 KiB in flight, under the whole budget of {} KiB", FLOOR / KIB);
        p.sent(scene, 3, 100 * KIB, t0 + ms(34));
        assert!(!may_commit(&mut p, scene, 3, t0 + ms(51)), "300 KiB in flight: over the whole budget, the fourth frame waits");
    }

    /// Guard: with pixels in the same pace (the shell's scene and the
    /// windows' pixels in `surfaces.rs`), scenes keep their quarter, as
    /// before.
    #[test]
    fn with_pixels_scenes_keep_their_quarter() {
        let t0 = Instant::now();
        let scene = Lane::Scene(SurfaceId(10));
        let mut p = pace(ms(30), 60_000);
        p.sent(Lane::Pixels(SurfaceId(1)), 1, KIB, t0);
        assert!(may_commit(&mut p, scene, 0, t0));
        p.sent(scene, 1, 100 * KIB, t0);
        assert!(!may_commit(&mut p, scene, 1, t0 + ms(17)), "100 KiB of scenes in flight beside pixels: over the scenes' quarter of {} KiB", FLOOR / 4 / KIB);
        // The shell's scene beside pixels, as in `surfaces.rs`: the same.
        let mut shell = pace(ms(30), 60_000);
        shell.sent(Lane::Pixels(SurfaceId(1)), 1, KIB, t0);
        assert!(may_commit(&mut shell, Lane::Shell, 0, t0));
        shell.sent(Lane::Shell, 1, 100 * KIB, t0);
        assert!(!may_commit(&mut shell, Lane::Shell, 1, t0 + ms(17)), "the shell's 100 KiB beside pixels: over the scenes' quarter");
    }

    // ---- T68: pixel windows no faster than the Mac's screen ----
    //
    // The Mac sends `Presented` once a frame of its screen and shows only
    // the last frame it got in that period. Pixel windows get at most one
    // `Allow` a Mac screen period (`refresh_mhz`, 0 as 60 Hz, no 60 Hz cap
    // as scenes have), kept to a beat as scenes' are: a frame asked for
    // early in a period goes at once if the period's frame is not yet
    // taken; refused by the beat, the lane is told when to ask again.
    // Frames in flight are still capped by `frames()`.

    #[test]
    fn t68_pixels_allow_once_a_mac_frame() {
        let w = Lane::Pixels(SurfaceId(1));
        // (Mac screen, frames a second the window may draw), presented at
        // once: only the beat holds it.
        for (mhz, want) in [(60_000, 60), (100_000, 100), (120_000, 120), (144_000, 144), (0, 60)] {
            let got = frames_in_second_second(w, mhz);
            assert!(
                (want - 1..=want + 1).contains(&got),
                "{} Hz Mac, RTT 0, presented at once: the pixel window drew {got} frames in a second, want ~{want} (one a Mac frame; the Mac shows only the last of a period)",
                mhz / 1000
            );
        }
    }

    #[test]
    fn t68_pixels_presented_once_a_mac_frame_keep_to_the_screen() {
        // As the Mac sends it: `Presented` a frame of its screen after the
        // RTT. Today two frames go a period at RTT 0 (2 in flight, both
        // freed by one `Presented`), ~200 a second at 100 Hz.
        let w = Lane::Pixels(SurfaceId(1));
        for (rtt, mhz, want) in [(0, 100_000, 100), (0, 60_000, 60), (30, 60_000, 60), (80, 60_000, 60), (0, 120_000, 120)] {
            let mut p = pace(ms(rtt), mhz);
            let mut d = Daemon::new(&mut p, &[w], ms(rtt) + mac_frame(mhz));
            let got = d.second_second()[0];
            assert!(
                got <= want + 1,
                "RTT {rtt} ms, {} Hz Mac, Presented once a Mac frame: {got} frames a second reached the client, want at most {} (the Mac shows one a period)",
                mhz / 1000,
                want + 1
            );
            assert!(got + 1 >= want, "RTT {rtt} ms, {} Hz Mac: only {got} frames a second, want ~{want}: the window is held below the screen", mhz / 1000);
            let frames = frames(ms(rtt), mhz) as usize;
            assert!(d.most[0] <= frames, "RTT {rtt} ms, {} Hz: {} frames in flight, over frames() = {frames}", mhz / 1000, d.most[0]);
        }
    }

    #[test]
    fn t68_rtt_80_still_has_7_frames_in_flight() {
        // RTT 80 ms at 60 Hz: frames() = 7. Asked once a Mac frame with
        // nothing presented, the window goes 7 frames ahead, one a period;
        // never two in one period.
        let t0 = Instant::now();
        let w = Lane::Pixels(SurfaceId(1));
        let mut p = pace(ms(80), 60_000);
        assert_eq!(p.frames(), 7);
        let f = mac_frame(60_000);
        let mut last = 0;
        for k in 0..7u32 {
            let at = t0 + f * k;
            assert!(may_commit(&mut p, w, last, at), "RTT 80 ms, 60 Hz: frame {} of 7 in flight refused at {:?}", k + 1, at - t0);
            last += 1;
            p.committed(w, last, at);
            p.sent(w, last, KIB, at);
            // A second frame in the same period: refused, and told when.
            let soon = at + ms(2);
            let grant = p.up_to(w, soon);
            if k < 6 {
                assert_eq!(grant.up_to, last, "RTT 80 ms, 60 Hz: a second Allow {:?} after the first, in the same Mac frame", soon - at);
                let again = grant.again.expect("refused by the beat with no time to ask again: no Presented is due, the window stands");
                assert!(again > soon && again <= t0 + f * (k + 1) + Duration::from_nanos(1), "ask again at {:?}, want the next Mac frame {:?}", again - t0, f * (k + 1));
            }
        }
        assert_eq!(p.in_flight(w).0, 7);
        // Seven of seven in flight: the eighth waits for a `Presented`, not
        // for time.
        let grant = p.up_to(w, t0 + f * 8);
        assert_eq!(grant.up_to, 7, "8 frames in flight at RTT 80 ms, 60 Hz");
        assert_eq!(grant.again, None, "waits for Presented: no timer");
        assert!(p.waiting().contains(&w));
    }

    #[test]
    fn t68_frame_ready_after_presented_goes_at_once() {
        // Input latency must not grow: a frame the window commits right
        // after the Mac's `Presented`, early in the next period, is allowed
        // at once, not a period later.
        let t0 = Instant::now();
        let w = Lane::Pixels(SurfaceId(1));
        let f = mac_frame(60_000);
        let mut p = pace(Duration::ZERO, 60_000);
        assert!(may_commit(&mut p, w, 0, t0));
        p.committed(w, 1, t0);
        p.sent(w, 1, KIB, t0);
        // 5 ms on, in the same period: no second frame; ask again at the
        // next Mac frame.
        let grant = p.up_to(w, t0 + ms(5));
        assert_eq!(grant.up_to, 1, "RTT 0, 60 Hz: a second Allow 5 ms after the first, in the same Mac frame");
        let again = grant.again.expect("refused by the beat with no time to ask again: the window stands");
        assert!(again > t0 + ms(5) && again <= t0 + f + Duration::from_nanos(1), "ask again at {:?}, want the next Mac frame (16.7 ms)", again - t0);
        assert!(p.waiting().contains(&w), "refused by the beat, but not among those asked again");
        // `Presented` 1 at the Mac's next frame; the window's frame is
        // ready 1 ms later: it goes at once.
        p.presented(w, 1, t0 + f);
        let grant = p.up_to(w, t0 + f + ms(1));
        assert_eq!(grant.up_to, 2, "a frame ready 1 ms into a new Mac frame waits: input latency grows by a period");
        p.committed(w, 2, t0 + f + ms(1));
        p.sent(w, 2, KIB, t0 + f + ms(1));
        // A late frame in its period (14 ms into it) does not shift the
        // beat: the next one goes 1 ms into the next period, not 14 ms.
        p.presented(w, 2, t0 + f * 2);
        let late = t0 + f * 2 + ms(14);
        assert_eq!(p.up_to(w, late).up_to, 3);
        p.committed(w, 3, late);
        p.sent(w, 3, KIB, late);
        p.presented(w, 3, t0 + f * 3);
        assert_eq!(p.up_to(w, t0 + f * 3 + ms(1)).up_to, 4, "a frame late in its period pushed the next period's frame back");
    }

    #[test]
    fn t68_presented_a_bit_early_is_not_a_period_late() {
        // The Mac's clock jitters: `Presented` comes 0.3 ms before the
        // beat. The frame ready at once goes at once or at the beat, never
        // a period later.
        let t0 = Instant::now();
        let w = Lane::Pixels(SurfaceId(1));
        let f = mac_frame(100_000);
        let mut p = pace(Duration::ZERO, 100_000);
        assert!(may_commit(&mut p, w, 0, t0));
        p.committed(w, 1, t0);
        p.sent(w, 1, KIB, t0);
        let early = t0 + f - Duration::from_micros(300);
        p.presented(w, 1, early);
        let ready = early + Duration::from_micros(100);
        let grant = p.up_to(w, ready);
        if grant.up_to == 1 {
            let again = grant.again.expect("refused by the beat with no time to ask again: the window stands");
            assert!(again > ready && again <= t0 + f + Duration::from_nanos(1), "Presented 0.3 ms early: ask again at {:?}, want by the beat {:?}", again - t0, f);
            assert_eq!(p.up_to(w, again).up_to, 2, "asked at the time it said, the window may still not draw");
        }
    }

    /// Frames the window gets in the second after [`Pace::refresh`] turns a
    /// Mac screen of `from` into one of `to`, after a second at `from`
    /// (as [`frames_in_second_second`]).
    fn frames_after_refresh(from: u32, to: u32) -> u64 {
        let t0 = Instant::now();
        let w = Lane::Pixels(SurfaceId(1));
        let mut p = pace(Duration::ZERO, from);
        let step = Duration::from_micros(250);
        let mut last = 0;
        let mut counted = 0;
        for i in 0..12_000u32 {
            let now = t0 + step * i;
            if i == 4_000 {
                p.refresh(to);
            }
            if p.up_to(w, now).up_to > last {
                last += 1;
                p.sent(w, last, 10 * KIB, now);
                p.presented(w, last, now);
                if i >= 8_000 {
                    counted += 1;
                }
            }
        }
        counted
    }

    #[test]
    fn t68_new_refresh_changes_the_period() {
        // The client's screens changed (a new `hello`, the window on another
        // Mac screen): the period follows at once.
        for (from, to, want) in [(120_000, 60_000, 60), (60_000, 120_000, 120), (60_000, 100_000, 100), (100_000, 0, 60)] {
            let got = frames_after_refresh(from, to);
            assert!(
                (want - 1..=want + 1).contains(&got),
                "Mac screen {} Hz, then {} Hz: the pixel window drew {got} frames in a second after, want ~{want}",
                from / 1000,
                to / 1000
            );
        }
    }

    #[test]
    fn t68_each_pixel_window_has_its_own_beat() {
        // Two windows at once, both at the Mac's rate: one's frame does not
        // take the other's period.
        let t0 = Instant::now();
        let (a, b) = (Lane::Pixels(SurfaceId(1)), Lane::Pixels(SurfaceId(2)));
        let mut p = pace(Duration::ZERO, 60_000);
        assert!(may_commit(&mut p, a, 0, t0));
        p.sent(a, 1, KIB, t0);
        assert!(may_commit(&mut p, b, 0, t0 + ms(1)), "B's first frame waits for A's beat");
        p.sent(b, 1, KIB, t0 + ms(1));
        assert!(!may_commit(&mut p, a, 1, t0 + ms(2)), "A: two Allows in one Mac frame");
        assert!(!may_commit(&mut p, b, 1, t0 + ms(2)), "B: two Allows in one Mac frame");
    }
}
