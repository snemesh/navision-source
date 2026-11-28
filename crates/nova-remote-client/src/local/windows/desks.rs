// SPDX-License-Identifier: FSL-1.1-ALv2
// Copyright (c) 2026 Sergey Nemesh <snemesh@gmail.com>
//! Desktops sliding by on the client: the server switched desktops at once
//! and says so ([`WinStart::Desk`]), with the windows of every desktop of
//! the screen at rest ([`Desks`]); the strip runs here on the compositor's
//! own spring and look (`nova_shell_live::desks`), and each desktop it
//! shows is drawn where it puts it, as `nova-comp/src/render/windows.rs`
//! draws a sliding monitor. At rest nothing here runs.
//!
//! [`WinStart::Desk`]: nova_remote_protocol::scene::local::windows::WinStart::Desk
//! [`Desks`]: nova_remote_protocol::scene::local::windows::Desks

use nova_anim::RectF;
use nova_remote_protocol::scene::local::windows::DeskLook;
use nova_remote_protocol::Input;
use nova_shell_live::desks::slide::{follow, release, Tracker};
use nova_shell_live::desks::{Look, Shown, Strip, BUMP};
use std::time::{Duration, Instant};

struct Sliding {
    strip: Strip,
    last: Option<Instant>,
}

/// Fingers on the strip: where they took it, and their travel.
struct Drag {
    /// The desktop shown when they touched, and how many there are.
    start: usize,
    count: usize,
    /// Where the strip stood when they touched (mid-way, if it slid).
    base: f64,
    tracker: Tracker,
}

/// How long the answer to a swipe here is waited for, from the first
/// frame after the lift: a round trip on a slow link and the server's
/// frame are well within it; past it, the server did not switch, and a
/// switch of the same desktops later is its own, not the answer.
const ANSWER_WAIT: Duration = Duration::from_secs(2);

/// A swipe here the server has not answered yet: the desktops it went
/// from and to, the look its strip went on, and the first frame after the
/// lift (none before it).
struct Told {
    from: usize,
    to: usize,
    look: Look,
    since: Option<Instant>,
}

#[derive(Default)]
pub(super) struct DeskSlide {
    sliding: Option<Sliding>,
    /// The look of the last switch: a knock at the end is drawn in it too.
    look: Look,
    drag: Option<Drag>,
    /// The swipes here, oldest first, until the server's switch for each
    /// comes: that one is the strip under way already.
    told: Vec<Told>,
}

impl DeskSlide {
    /// The screen went from desktop `from` to `to`, drawn as `look`;
    /// `motion`: «Меньше движения» is off. Fingers on the strip lose it,
    /// unless it is the answer to their swipe: that one only tells the
    /// look, whose spring the strip takes from where it is if the swipe
    /// went in another.
    /// The strip of a swipe answered later than that heads where the
    /// swipes after it sent it. A switch of the server's own drops the
    /// swipes not answered: their answers would come from another desktop.
    pub fn switched(&mut self, from: usize, to: usize, look: DeskLook, motion: bool) {
        let look = look_of(look);
        let mut to = to;
        if let Some(n) = self.told.iter().position(|t| (t.from, t.to) == (from, to)) {
            let same = look == self.told[n].look;
            self.told.drain(..=n);
            to = self.told.last().map_or(to, |t| t.to);
            self.look = look;
            if same || self.drag.is_some() {
                return;
            }
        } else {
            self.told.clear();
            self.drag = None;
            self.look = look;
        }
        let s = self.sliding.get_or_insert_with(|| Sliding { strip: Strip::new(from), last: None });
        s.strip.aim(to, motion, self.look.spring());
    }

    /// The screen's model came at `now`: its desktops switch as `look`
    /// draws them (none from an older server: as the last switch drew
    /// them), and a swipe whose answer is overdue is answered no more.
    pub fn model(&mut self, look: Option<DeskLook>, now: Instant) {
        self.waited(now);
        if let Some(look) = look {
            self.look = look_of(look);
        }
    }

    /// The swipes not answered by `now` since their first frame
    /// ([`ANSWER_WAIT`]) are forgotten.
    fn waited(&mut self, now: Instant) {
        for t in &mut self.told {
            t.since.get_or_insert(now);
        }
        self.told.retain(|t| t.since.is_some_and(|at| now.saturating_duration_since(at) < ANSWER_WAIT));
    }

    /// When the oldest swipe not answered is answered no more: the screen
    /// goes back to the model's desktop then ([`DeskSlide::told`]). One
    /// overdue and not yet forgotten is due now.
    pub fn next(&self, _now: Instant) -> Option<Instant> {
        self.told.iter().filter_map(|t| t.since).map(|at| at + ANSWER_WAIT).min()
    }

    /// The desktop the last swipe not answered went to: the screen shows
    /// it at rest until the answer comes, as the compositor, which switched
    /// as the fingers lifted.
    pub fn told(&self) -> Option<usize> {
        self.told.last().map(|t| t.to)
    }

    /// The screen was asked for a desktop past its end at `at`; not while
    /// fingers hold the strip.
    pub fn bump(&mut self, at: usize, toward_right: bool) {
        if self.drag.is_some() {
            return;
        }
        let s = self.sliding.get_or_insert_with(|| Sliding { strip: Strip::new(at), last: None });
        s.strip.kick(if toward_right { BUMP } else { -BUMP });
    }

    /// The strip springs on to `now`; whether it still moves. At rest it
    /// goes; held by the fingers it has no spring of its own.
    pub fn step(&mut self, now: Instant) -> bool {
        self.waited(now);
        let Some(s) = &mut self.sliding else { return false };
        if self.drag.is_some() {
            s.last = None;
            return false;
        }
        let dt = f64::from(nova_anim::clock::since(s.last, now));
        s.last = Some(now);
        let moving = s.strip.step(dt);
        if !moving {
            self.sliding = None;
        }
        moving
    }

    /// Two fingers on the Mac's trackpad took the strip on desktop `start`
    /// of `count` (the screen's `Desks`), having gone `dx` touchpad units
    /// by `at` (the Mac's time, as `nova-remote-app/src/input.rs` gives
    /// it): it follows them from where it stands (mid-way, if it slides)
    /// on the shell's `Tracker` and `follow`. While a swipe before is not
    /// answered, the screen's `Desks` still show where it went from: the
    /// fingers take it from where that one sent it.
    pub fn swipe_start(&mut self, start: usize, count: usize, dx: f64, at: Duration) {
        let start = self.told.last().map_or(start, |t| t.to);
        let base = self.sliding.as_ref().map_or(start as f64, |s| s.strip.pos());
        self.drag = Some(Drag { start, count, base, tracker: Tracker::default() });
        self.swipe_move(dx, at);
    }

    /// The fingers went on by `dx` touchpad units at `at`.
    pub fn swipe_move(&mut self, dx: f64, at: Duration) {
        let Some(d) = &mut self.drag else { return };
        let pos = follow(&mut d.tracker, dx, at, d.base, d.start, d.count);
        let s = self.sliding.get_or_insert_with(|| Sliding { strip: Strip::new(d.start), last: None });
        s.strip.hold(pos);
    }

    /// The fingers lifted (`cancelled`: the swipe was given up): the strip
    /// goes on as the compositor's does (`nova_shell_live::desks::slide::release`,
    /// then the look's spring for a desktop changed), and the server hears
    /// where to (`Input::Desk` for `screen`), unless it goes back where the
    /// fingers took it.
    pub fn swipe_end(&mut self, cancelled: bool, motion: bool, screen: &str) -> Option<Input> {
        let d = self.drag.take()?;
        let s = self.sliding.get_or_insert_with(|| Sliding { strip: Strip::new(d.start), last: None });
        let origin = s.strip.pos() as f32;
        let to = release(&mut s.strip, &d.tracker, d.start, d.count, cancelled, motion);
        if to == d.start {
            return None;
        }
        s.strip.aim(to, motion, self.look.spring());
        self.told.push(Told { from: d.start, to, look: self.look, since: None });
        Some(Input::Desk { screen: screen.to_owned(), to: to as u32, origin })
    }

    /// What the screen shows of its `count` desktops while the strip is
    /// off its desktop, as the look draws it; `None` at rest.
    pub fn shown(&self, count: usize, motion: bool) -> Option<Vec<Shown>> {
        let s = self.sliding.as_ref().filter(|_| count > 0)?;
        Some(self.look.pose(s.strip.shown(count, !motion)))
    }
}

fn look_of(look: DeskLook) -> Look {
    match look {
        DeskLook::Slide => Look::Slide,
        DeskLook::Depth => Look::Depth,
        DeskLook::Overview => Look::Overview,
        DeskLook::Melt => Look::Melt,
    }
}

/// Where the windows of a desktop the strip shows are drawn: off to the
/// side, seen through, smaller about the middle of the screen.
#[derive(Debug, Clone, Copy, PartialEq)]
pub(super) struct Slid {
    dx: f32,
    pub alpha: f32,
    pub scale: f32,
    about: (f32, f32),
}

impl Slid {
    pub const REST: Slid = Slid { dx: 0.0, alpha: 1.0, scale: 1.0, about: (0.0, 0.0) };

    /// Desktop `s` on the screen at `screen`.
    pub fn of(s: &Shown, screen: RectF) -> Self {
        Slid { dx: s.shift * screen.w, alpha: s.alpha, scale: s.scale, about: (screen.x + screen.w / 2.0, screen.y + screen.h / 2.0) }
    }

    /// Where `frame` stands for its middle to be where the desktop's scale
    /// about the screen's middle puts it (its size is the pose's).
    pub fn place(&self, frame: RectF) -> RectF {
        let k = 1.0 - self.scale;
        let (cx, cy) = (frame.x + frame.w / 2.0, frame.y + frame.h / 2.0);
        RectF { x: frame.x + self.dx + (self.about.0 - cx) * k, y: frame.y + (self.about.1 - cy) * k, ..frame }
    }
}

#[cfg(test)]
mod tests {
    use super::*;
    use std::time::Duration;

    #[test]
    fn a_switch_slides_the_strip_here_and_rests() {
        let (mut d, t0) = (DeskSlide::default(), Instant::now());
        assert!(d.shown(3, true).is_none(), "at rest it shows the desktop");
        d.switched(0, 1, DeskLook::Slide, true);
        assert!(d.step(t0), "it sets off");
        assert!(d.step(t0 + Duration::from_millis(50)));
        let shown = d.shown(3, true).expect("the strip is off");
        assert_eq!(shown.iter().map(|s| s.workspace).collect::<Vec<_>>(), [0, 1], "both desktops, side by side");
        assert!(shown[0].shift < 0.0 && shown[1].shift > 0.0);
        let mut t = 50;
        while d.step(t0 + Duration::from_millis(t)) {
            t += 16;
            assert!(t < 2000, "it rests");
        }
        assert!(d.shown(3, true).is_none());
    }

    #[test]
    fn a_desktop_off_to_the_side_and_smaller_is_drawn_so() {
        let screen = RectF::new(0.0, 0.0, 1000.0, 800.0);
        let half = Slid::of(&Shown { workspace: 1, shift: 0.5, alpha: 1.0, scale: 1.0 }, screen);
        assert_eq!(half.place(RectF::new(100.0, 100.0, 200.0, 100.0)), RectF::new(600.0, 100.0, 200.0, 100.0));
        let small = Slid::of(&Shown { workspace: 1, shift: 0.0, alpha: 1.0, scale: 0.5 }, screen);
        assert_eq!(small.place(RectF::new(400.0, 350.0, 200.0, 100.0)), RectF::new(400.0, 350.0, 200.0, 100.0), "the middle stays");
        assert_eq!(Slid::REST.place(RectF::new(1.0, 2.0, 3.0, 4.0)), RectF::new(1.0, 2.0, 3.0, 4.0));
    }

    /// T32: the strip under two fingers on the Mac's trackpad, led by the
    /// shell's own `Tracker` on the Mac's clock and let go as the
    /// compositor lets go of its own. The numbers are the compositor's
    /// (`nova-shell-live/src/desks/slide.rs`, `tests` and `released`, taken
    /// from `nova-comp` before the move); a swipe's updates come in as
    /// `nova-remote-app/src/input.rs` hands them on: held back by the same
    /// lock in the same touchpad units (the shell's `Recognizer` here).
    mod t32 {
        use super::*;
        use nova_shell_live::desks::slide::{follow, release, Recognizer, Swipe, Tracker};

        const COUNT: usize = 4;
        const SCREEN: &str = "built-in";
        /// The frames after the fingers lift, ms from the first.
        const AFTER: [u64; 7] = [0, 8, 16, 24, 50, 100, 200];

        /// What the screen shows: (desktop, shift in screens).
        type Place = Vec<(usize, f32)>;
        type Events = Vec<(f64, f64, u64)>;

        fn ms(n: u64) -> Duration {
            Duration::from_millis(n)
        }

        fn by(n: std::ops::Range<u64>, dx: f64) -> impl Iterator<Item = (f64, f64, u64)> {
            n.map(move |i| (dx, 0.0, i * 8))
        }

        /// Slow, past the middle: on to the next desktop.
        fn past() -> Events {
            [(-10.0, 0.0, 0), (-10.0, 0.0, 8)].into_iter().chain(by(2..30, -8.0)).chain(by(30..60, 0.0)).collect()
        }

        /// Where the strip stands, as the strip look shows it (the look of a desk slide at first).
        fn pos(d: &DeskSlide) -> Option<f64> {
            d.shown(COUNT, true)?.first().map(|s| s.workspace as f64 - f64::from(s.shift))
        }

        fn place(d: &DeskSlide) -> Option<Place> {
            d.shown(COUNT, true).map(|v| v.iter().map(|x| (x.workspace, x.shift)).collect())
        }

        /// The compositor's touchpad updates `(dx, dy, ms)` on desktop
        /// `start`, handed on as the Mac's router does, with a frame of the
        /// app's at each (`t0` + the event's ms): where the strip stands after each.
        fn swipe(d: &mut DeskSlide, start: usize, events: &[(f64, f64, u64)], t0: Instant) -> Vec<Option<f64>> {
            let mut r = Recognizer::default();
            r.begin(3);
            let mut at = Vec::new();
            for &(dx, dy, t) in events {
                match r.update(dx, dy) {
                    Swipe::Start { dx } => d.swipe_start(start, COUNT, dx, ms(t)),
                    Swipe::Move { dx } => d.swipe_move(dx, ms(t)),
                    Swipe::None | Swipe::End { .. } => {
                        at.push(None);
                        continue;
                    }
                }
                assert!(!d.step(t0 + ms(t)), "a strip the fingers hold has no spring of its own (at {t} ms)");
                at.push(pos(d));
            }
            at
        }

        /// Frames at each of [`AFTER`] from `t1` (what `seen` saw then),
        /// then 8 ms frames until at rest: when, ms after `t1`.
        fn lifted<T>(d: &mut DeskSlide, t1: Instant, seen: impl Fn(&DeskSlide) -> T) -> (Vec<T>, u64) {
            let at = AFTER.iter().map(|&k| {
                d.step(t1 + ms(k));
                seen(d)
            });
            let at: Vec<_> = at.collect();
            let mut now = t1 + ms(*AFTER.last().unwrap());
            let mut frames = 0;
            while d.step(now) && frames < 1000 {
                now += ms(8);
                frames += 1;
            }
            (at, (now - t1).as_millis() as u64)
        }

        fn near(got: &Option<Place>, want: &[(usize, f32)], what: &str) {
            let got = got.as_ref().unwrap_or_else(|| panic!("{what}: the strip is at rest, the compositor's {want:?}"));
            let same = got.len() == want.len() && got.iter().zip(want).all(|(g, w)| g.0 == w.0 && (g.1 - w.1).abs() < 1e-5);
            assert!(same, "{what}: {got:?}, the compositor's {want:?}");
        }

        /// `Input::Desk` toward `to` from `origin` for [`SCREEN`].
        fn sent(got: Option<Input>, to: u32, origin: f32, what: &str) {
            let Some(Input::Desk { screen, to: went, origin: from }) = got.clone() else { panic!("{what}: Input::Desk, not {got:?}") };
            assert_eq!((screen.as_str(), went), (SCREEN, to), "{what}: the screen and the desktop");
            assert!((from - origin).abs() < 1e-5, "{what}: from where the fingers held it: {from}, not {origin}");
        }

        #[test]
        fn strip_follows_tracker() {
            let t0 = Instant::now();
            let mut d = DeskSlide::default();
            let events = past();
            let at = swipe(&mut d, 1, &events, t0);
            let follows: Vec<bool> = at.iter().map(Option::is_some).collect();
            assert_eq!(follows, (0..events.len()).map(|i| i >= 1).collect::<Vec<_>>(), "it follows from the update that decided the axis");
            for (i, w) in [(1, 1.05), (15, 1.33), (29, 1.61), (59, 1.61)] {
                let got = at[i].unwrap();
                assert!((got - w).abs() < 1e-5, "after update {i}: {got}, the compositor's {w}");
            }
            // The desktop beside comes into view from the start: its windows are drawn (and asked for) at once.
            let mut d = DeskSlide::default();
            d.swipe_start(1, COUNT, -20.0, ms(8));
            let shown: Vec<_> = d.shown(COUNT, true).expect("off its desktop from the start").iter().map(|s| s.workspace).collect();
            assert_eq!(shown, [1, 2], "the one the fingers bring");
            // Past the first desktop the strip only gives a little, as on the compositor.
            let mut d = DeskSlide::default();
            let at = swipe(&mut d, 0, &by(0..100, 20.0).collect::<Vec<_>>(), t0);
            for (i, w) in [(0, -0.017_647_061), (10, -0.049_253_732), (50, -0.057_303_37), (99, -0.058_593_75)] {
                let got = at[i].unwrap();
                assert!((got - w).abs() < 1e-5, "past the first, after update {i}: {got}, the compositor's {w}");
            }
        }

        #[test]
        fn release_sends_desk() {
            type Case = (&'static str, Events, bool, Option<(u32, f32)>, [&'static [(usize, f32)]; 7], u64);
            let cases: [Case; 3] = [
                (
                    "slow, past the middle",
                    past(),
                    false,
                    Some((2, 1.61)),
                    [
                        &[(1, -0.61), (2, 0.39)],
                        &[(1, -0.620_230_9), (2, 0.379_769_1)],
                        &[(1, -0.639_679_2), (2, 0.360_320_8)],
                        &[(1, -0.664_469_7), (2, 0.335_530_28)],
                        &[(1, -0.754_776_1), (2, 0.245_223_88)],
                        &[(1, -0.886_796_7), (2, 0.113_203_29)],
                        &[(1, -0.980_406_9), (2, 0.019_593_12)],
                    ],
                    512,
                ),
                (
                    "given up past the neighbour: home, nothing to tell",
                    by(0..40, -12.0).collect(),
                    true,
                    None,
                    [
                        &[(2, -0.037_499_905), (3, 0.962_500_1)],
                        &[(2, -0.032_007_694), (3, 0.967_992_3)],
                        &[(1, -0.993_673_56), (2, 0.006_326_437)],
                        &[(1, -0.935_261_96), (2, 0.064_738_035)],
                        &[(1, -0.697_519_06), (2, 0.302_480_94)],
                        &[(1, -0.326_847_43), (2, 0.673_152_57)],
                        &[(1, -0.056_972_384), (2, 0.943_027_6)],
                    ],
                    568,
                ),
                (
                    "flicked back home: nothing to tell",
                    by(0..25, -12.0).chain(by(25..37, 15.0)).collect(),
                    false,
                    None,
                    [
                        &[(1, -0.3), (2, 0.7)],
                        &[(1, -0.281_267_88), (2, 0.718_732_1)],
                        &[(1, -0.259_605_88), (2, 0.740_394_1)],
                        &[(1, -0.236_767_41), (2, 0.763_232_6)],
                        &[(1, -0.166_053_3), (2, 0.833_946_7)],
                        &[(1, -0.074_230_67), (2, 0.925_769_3)],
                        &[(1, -0.012_646_675), (2, 0.987_353_3)],
                    ],
                    488,
                ),
            ];
            for (what, events, cancelled, want, after, rest) in cases {
                let t0 = Instant::now();
                let mut d = DeskSlide::default();
                swipe(&mut d, 1, &events, t0);
                let got = d.swipe_end(cancelled, true, SCREEN);
                match want {
                    Some((to, origin)) => sent(got, to, origin, what),
                    None => assert_eq!(got, None, "{what}"),
                }
                assert_eq!(d.swipe_end(false, true, SCREEN), None, "{what}: one lift, one Input::Desk");
                // The first frame after the lift sets off from where the fingers left it, whenever it comes.
                let (seen, at_rest) = lifted(&mut d, t0 + ms(600), place);
                for (k, (got, w)) in AFTER.iter().zip(seen.iter().zip(after)) {
                    near(got, w, &format!("{what}: {k} ms after the lift"));
                }
                assert_eq!(at_rest, rest, "{what}: the moment the strip comes to rest");
            }
            // No fingers on it: nothing to let go.
            assert_eq!(DeskSlide::default().swipe_end(false, true, SCREEN), None);
        }

        #[test]
        fn release_with_less_motion_dissolves_and_sends_desk() {
            let t0 = Instant::now();
            let mut d = DeskSlide::default();
            swipe(&mut d, 1, &past(), t0);
            sent(d.swipe_end(false, false, SCREEN), 2, 1.61, "with less motion");
            let blend = |d: &DeskSlide| d.shown(COUNT, false).map(|v| v.iter().map(|x| (x.workspace, x.shift, x.alpha)).collect::<Vec<_>>());
            let want = [
                Some([0.39, 0.61]),
                Some([0.370_422_48, 0.629_577_5]),
                Some([0.330_555_44, 0.669_444_56]),
                Some([0.274_854_6, 0.725_145_4]),
                Some([0.114_811_66, 0.885_188_34]),
                Some([0.006_445_050_2, 0.993_554_95]),
                None,
            ];
            let (got, at_rest) = lifted(&mut d, t0 + ms(600), blend);
            for ((k, g), w) in AFTER.iter().zip(got).zip(want) {
                match (g, w) {
                    (Some(shown), Some([a, b])) => {
                        let same = shown.len() == 2 && shown[0].0 == 1 && shown[1].0 == 2 && shown.iter().all(|x| x.1 == 0.0) && (shown[0].2 - a).abs() < 1e-5 && (shown[1].2 - b).abs() < 1e-5;
                        assert!(same, "{k} ms: {shown:?}, the compositor's 1 and 2 at {a} {b} in place");
                    }
                    (None, None) => {}
                    (g, w) => panic!("{k} ms: {g:?}, the compositor's {w:?}"),
                }
            }
            assert_eq!(at_rest, 200, "done in the dissolve's time");
        }

        #[test]
        fn a_second_swipe_catches_the_sliding_strip_where_it_is() {
            let t0 = Instant::now();
            let mut d = DeskSlide::default();
            swipe(&mut d, 1, &past(), t0);
            sent(d.swipe_end(false, true, SCREEN), 2, 1.61, "the first swipe");
            let t1 = t0 + ms(500);
            for k in [0, 8, 16, 24, 50] {
                d.step(t1 + ms(k));
            }
            let caught = pos(&d).expect("on its way");
            assert!((caught - 1.754_776_1).abs() < 1e-6, "on its way: {caught}");
            let events: Events = (0..10).map(|i| (-12.0, 0.0, 1000 + i * 8)).collect();
            let at = swipe(&mut d, 2, &events, t0);
            assert_eq!(at[0], None, "held back at first");
            for (i, w) in [(1, 1.814_776_1), (9, 2.054_776_2)] {
                let got = at[i].unwrap();
                assert!((got - w).abs() < 1e-6, "after update {i}: {got}, the compositor's {w}");
            }
            sent(d.swipe_end(false, true, SCREEN), 3, 2.054_776_2, "the second swipe");
            let want = [2.054_776_2, 2.101_296_7, 2.161_835_9, 2.229_457_4, 2.450_823_8, 2.751_332_5, 2.957_362_9];
            let (got, at_rest) = lifted(&mut d, t0 + ms(1200), pos);
            for ((k, g), w) in AFTER.iter().zip(got).zip(want) {
                assert!(g.is_some_and(|g| (g - w).abs() < 1e-6), "{k} ms after the lift: {g:?}, the compositor's {w}");
            }
            assert_eq!(at_rest, 552, "the moment it comes to rest");
        }

        /// The compositor's monitor for one swipe on desktop `start` in
        /// `look`: its `Slides` (`nova-comp/src/windows/desk_slide/slides.rs`:
        /// the strip held where `follow` puts it, let go through `release`,
        /// stepped by the frame clock's time since its last step while it
        /// moves, dropped at rest) and `desk_swipe_end` → `desk_moved`
        /// (`desk_slide/mod.rs`): a desktop changed, so `switched` sends the
        /// strip on there on the look's spring. Each 8 ms frame from the
        /// lift: what the screen shows, the look's pose of it.
        fn compositor(look: Look, start: usize, events: &[(f64, f64, u64)], cancelled: bool, motion: bool, t1: Instant) -> Vec<Option<Vec<Shown>>> {
            let mut r = Recognizer::default();
            r.begin(3);
            let (mut tracker, mut strip) = (Tracker::default(), Strip::new(start));
            for &(dx, dy, t) in events {
                let dx = match r.update(dx, dy) {
                    Swipe::Start { dx } | Swipe::Move { dx } => dx,
                    Swipe::None | Swipe::End { .. } => continue,
                };
                strip.hold(follow(&mut tracker, dx, ms(t), start as f64, start, COUNT));
            }
            let Swipe::End { cancelled: given_up } = r.end(cancelled) else { panic!("the compositor's swipe") };
            let to = release(&mut strip, &tracker, start, COUNT, given_up, motion);
            if to != start {
                strip.aim(to, motion, look.spring());
            }
            let (mut strip, mut last, mut frames) = (Some(strip), None, Vec::new());
            for k in 0..400 {
                let now = t1 + ms(8 * k);
                let dt = f64::from(nova_anim::clock::since(last, now));
                let moving = strip.as_mut().is_some_and(|s| s.step(dt));
                if !moving {
                    strip = None;
                }
                last = moving.then_some(now);
                frames.push(strip.as_ref().map(|s| look.pose(s.shown(COUNT, !motion))));
                if strip.is_none() {
                    break;
                }
            }
            frames
        }

        /// The client's strip for the same swipe, its look `look` told by a
        /// switch before it (at rest by the swipe): each 8 ms frame from the lift.
        fn client(look: DeskLook, start: usize, events: &[(f64, f64, u64)], cancelled: bool, motion: bool, t0: Instant, echo: Option<(u64, DeskLook)>) -> Vec<Option<Vec<Shown>>> {
            let mut d = DeskSlide::default();
            d.switched(0, start, look, motion);
            let mut t = 0;
            while d.step(t0 + ms(t)) {
                t += 8;
                assert!(t < 3000, "the switch before the swipe rests");
            }
            let t0 = t0 + ms(t + 100);
            swipe(&mut d, start, events, t0);
            let to = d.swipe_end(cancelled, motion, SCREEN);
            let t1 = t0 + ms(events.last().unwrap().2 + 100);
            let mut frames = Vec::new();
            for k in 0..400u64 {
                if let (Some((at, said)), Some(Input::Desk { to, .. })) = (echo, &to) {
                    if k == at {
                        // The server's answer: it went from `start` to where the fingers sent it.
                        d.switched(start, *to as usize, said, motion);
                    }
                }
                let moving = d.step(t1 + ms(8 * k));
                frames.push(d.shown(COUNT, motion));
                if !moving {
                    break;
                }
            }
            frames
        }

        fn same(got: &[Option<Vec<Shown>>], want: &[Option<Vec<Shown>>], what: &str) {
            for (k, (g, w)) in got.iter().zip(want).enumerate() {
                let alike = match (g, w) {
                    (Some(g), Some(w)) => {
                        g.len() == w.len()
                            && g.iter().zip(w).all(|(a, b)| a.workspace == b.workspace && (a.shift - b.shift).abs() < 1e-5 && (a.alpha - b.alpha).abs() < 1e-5 && (a.scale - b.scale).abs() < 1e-5)
                    }
                    (None, None) => true,
                    _ => false,
                };
                assert!(alike, "{what}: {} ms after the lift: {g:?}, the compositor's {w:?}", 8 * k);
            }
            assert_eq!(got.len(), want.len(), "{what}: at rest at the same frame");
        }

        /// The coordinator's note to T32: in the overview NovaOS lets the
        /// strip go on its look's spring once the desktop changed; the
        /// client does so at once, not waiting for the server's answer.
        #[test]
        fn the_strip_matches_the_compositor_in_the_overview() {
            let flick: Events = by(0..8, 12.0).collect();
            let given_up: Events = by(0..40, -12.0).collect();
            let cases: [(&str, &Events, bool, bool); 4] = [
                ("slow, past the middle", &past(), false, true),
                ("a flick", &flick, false, true),
                ("given up: home on the fingers' spring", &given_up, true, true),
                ("with less motion", &past(), false, false),
            ];
            for (what, events, cancelled, motion) in cases {
                let t0 = Instant::now();
                let got = client(DeskLook::Overview, 1, events, cancelled, motion, t0, None);
                let want = compositor(Look::Overview, 1, events, cancelled, motion, t0);
                assert!(got.first().is_some_and(Option::is_some), "{what}: the strip goes on after the lift: {:?}", got.first());
                same(&got, &want, what);
            }
            // The overview's own spring, not the fingers': it takes longer to rest than on the strip (512 ms).
            let t0 = Instant::now();
            let slow = compositor(Look::Overview, 1, &past(), false, true, t0);
            assert!(slow.len() * 8 > 700, "the overview's spring: at rest after {} ms", slow.len() * 8);
        }

        #[test]
        fn the_servers_answer_to_the_swipe_changes_nothing() {
            for motion in [true, false] {
                let t0 = Instant::now();
                let quiet = client(DeskLook::Overview, 1, &past(), false, motion, t0, None);
                let answered = client(DeskLook::Overview, 1, &past(), false, motion, t0, Some((3, DeskLook::Overview)));
                assert!(quiet.first().is_some_and(Option::is_some), "motion {motion}: the strip goes on after the lift");
                same(&answered, &quiet, &format!("motion {motion}: answered 24 ms after the lift"));
            }
        }

        /// A client that knew no look yet (no switch before) lets go on the
        /// strip's spring; the answer tells the overview: from there on its
        /// spring and its pose, from where the strip is.
        #[test]
        fn an_answer_in_another_look_takes_its_spring_from_where_the_strip_is() {
            let t0 = Instant::now();
            let mut d = DeskSlide::default();
            let events = past();
            swipe(&mut d, 1, &events, t0);
            sent(d.swipe_end(false, true, SCREEN), 2, 1.61, "the swipe");
            // The compositor's strip for it, as `compositor` keeps it.
            let mut r = Recognizer::default();
            r.begin(3);
            let (mut tracker, mut strip) = (Tracker::default(), Strip::new(1));
            for &(dx, dy, t) in &events {
                if let Swipe::Start { dx } | Swipe::Move { dx } = r.update(dx, dy) {
                    strip.hold(follow(&mut tracker, dx, ms(t), 1.0, 1, COUNT));
                }
            }
            assert_eq!(release(&mut strip, &tracker, 1, COUNT, false, true), 2);
            let t1 = t0 + ms(600);
            let mut last = None;
            for k in 0..400u64 {
                if k == 3 {
                    d.switched(1, 2, DeskLook::Overview, true);
                    strip.aim(2, true, Look::Overview.spring());
                }
                let now = t1 + ms(8 * k);
                let dt = f64::from(nova_anim::clock::since(last, now));
                let moving = strip.step(dt);
                last = moving.then_some(now);
                let look = if k < 3 { Look::Slide } else { Look::Overview };
                let want = moving.then(|| look.pose(strip.shown(COUNT, false)));
                let got = if d.step(now) { d.shown(COUNT, true) } else { None };
                same(&[got], &[want], &format!("frame {k}"));
                if !moving {
                    break;
                }
            }
        }

        #[test]
        fn a_switch_from_the_server_wins_over_the_fingers() {
            let t0 = Instant::now();
            let mut d = DeskSlide::default();
            let events = past();
            swipe(&mut d, 1, &events[..20], t0);
            let held = pos(&d).expect("the fingers hold it");
            // A key on the server: desktop 3.
            d.switched(1, 3, DeskLook::Slide, true);
            d.step(t0 + ms(200));
            d.step(t0 + ms(250));
            let going = pos(&d).unwrap();
            assert!(going > held, "it heads for desktop 3: {held} → {going}");
            d.swipe_move(-8.0, ms(260));
            assert_eq!(pos(&d), Some(going), "the fingers lost it");
            assert_eq!(d.swipe_end(false, true, SCREEN), None, "nothing to tell: the server chose");
        }

        #[test]
        fn a_knock_while_the_fingers_hold_is_left_out() {
            let t0 = Instant::now();
            let mut d = DeskSlide::default();
            swipe(&mut d, 1, &past(), t0);
            d.bump(1, true);
            sent(d.swipe_end(false, true, SCREEN), 2, 1.61, "the swipe");
            let (seen, _) = lifted(&mut d, t0 + ms(600), place);
            near(&seen[1], &[(1, -0.620_230_9), (2, 0.379_769_1)], "8 ms after the lift, as with no knock");
            near(&seen[4], &[(1, -0.754_776_1), (2, 0.245_223_88)], "50 ms after the lift, as with no knock");
        }

        /// T32b: the look of a desktop switch comes in the screen's
        /// `Desks` (the model), so the client's strip takes the look's
        /// spring and pose from the session's first swipe, not from the
        /// server's first answer; and the answers to swipes the server has
        /// not answered yet are told apart from switches of its own. Here
        /// through the client's windows as a session has them: the models
        /// the server sends (`Drawn::model`) and the swipes the Mac's
        /// router hands on (`LocalWindows::swipe`); the strip read where
        /// the windows read it. Inside `t32`, for its compositor.
        mod t32b {
            use super::*;
            use crate::local::parts::Drawn;
            use crate::local::windows::LocalWindows;
            use nova_remote_protocol::scene::local::windows::{Desks, WinStart, WindowsModel};
            use nova_remote_protocol::scene::local::Model;

            /// The screen's windows model on desktop `shown` of [`COUNT`],
            /// no windows; `look`: the look of a switch the `Desks` carry
            /// (none: a server before T32b). Put on the wire's own way in,
            /// so that this builds before and after the field is there.
            fn model(shown: usize, look: Option<DeskLook>, starts: Vec<(u64, WinStart)>) -> Model {
                let desks = Desks { shown, count: COUNT, ..Default::default() };
                let model = WindowsModel { zone: RectF::new(0.0, 32.0, 1280.0, 768.0), windows: vec![], starts, spark: false, desks };
                let mut value = serde_json::to_value(&model).unwrap();
                if let Some(look) = look {
                    value["desks"]["look"] = serde_json::to_value(look).unwrap();
                }
                let model: WindowsModel = serde_json::from_value(value).unwrap();
                Model::Windows(Box::new(model))
            }

            /// A session's windows: the first model the server sends, at `t0`.
            fn session(first: Model, motion: bool, t0: Instant) -> LocalWindows {
                let mut w = LocalWindows { motion, ..LocalWindows::default() };
                w.model(first, t0);
                w
            }

            /// What the strip shows now, as the windows draw it.
            fn shows(w: &LocalWindows) -> Option<Vec<Shown>> {
                w.desk_slide.shown(COUNT, w.motion)
            }

            /// Where the strip stands, as the strip look shows it.
            fn at(w: &LocalWindows) -> Option<f64> {
                shows(w)?.first().map(|s| s.workspace as f64 - f64::from(s.shift))
            }

            /// The touchpad updates `(dx, dy, ms)` handed on to the windows
            /// as the Mac's router does, a frame at each (`t0` + its ms),
            /// then the lift: what the strip showed after each update the
            /// fingers led, and what the windows tell the server.
            fn swiped(w: &mut LocalWindows, events: &[(f64, f64, u64)], cancelled: bool, t0: Instant) -> (Vec<Option<Vec<Shown>>>, Option<Input>) {
                let mut r = Recognizer::default();
                r.begin(3);
                let mut held = Vec::new();
                for &(dx, dy, t) in events {
                    let swipe = r.update(dx, dy);
                    if !matches!(swipe, Swipe::Start { .. } | Swipe::Move { .. }) {
                        continue;
                    }
                    assert_eq!(w.swipe(swipe, ms(t), SCREEN), None, "nothing to tell while the fingers hold it (at {t} ms)");
                    assert!(!w.desk_slide.step(t0 + ms(t)), "a strip the fingers hold has no spring of its own (at {t} ms)");
                    held.push(shows(w));
                }
                let end = events.last().map_or(0, |e| e.2);
                let lift = r.end(cancelled);
                assert!(matches!(lift, Swipe::End { .. }), "the fingers led the strip: {lift:?}");
                (held, w.swipe(lift, ms(end), SCREEN))
            }

            /// The compositor's monitor while the fingers hold its strip
            /// (`desk_shown`: the look of the setting poses it all along):
            /// what it shows after each update they lead.
            fn compositor_held(look: Look, start: usize, events: &[(f64, f64, u64)], motion: bool) -> Vec<Option<Vec<Shown>>> {
                let mut r = Recognizer::default();
                r.begin(3);
                let (mut tracker, mut strip) = (Tracker::default(), Strip::new(start));
                let mut held = Vec::new();
                for &(dx, dy, t) in events {
                    let dx = match r.update(dx, dy) {
                        Swipe::Start { dx } | Swipe::Move { dx } => dx,
                        Swipe::None | Swipe::End { .. } => continue,
                    };
                    strip.hold(follow(&mut tracker, dx, ms(t), start as f64, start, COUNT));
                    held.push(Some(look.pose(strip.shown(COUNT, !motion))));
                }
                held
            }

            /// Frames every 8 ms from `t1` until the strip rests, what it
            /// shows at each; `answers`: the models the server sends, each
            /// on its frame, before that frame's step.
            fn frames(w: &mut LocalWindows, t1: Instant, mut answers: Vec<(u64, Model)>) -> Vec<Option<Vec<Shown>>> {
                let mut seen = Vec::new();
                for k in 0..400u64 {
                    let now = t1 + ms(8 * k);
                    while answers.first().is_some_and(|(at, _)| *at == k) {
                        let (_, m) = answers.remove(0);
                        w.model(m, now);
                    }
                    let moving = w.desk_slide.step(now);
                    seen.push(shows(w));
                    if !moving && answers.is_empty() {
                        break;
                    }
                }
                seen
            }

            /// (1) The first swipe of a session in the overview: no switch
            /// before it, no answer yet. The model's `Desks` say the
            /// overview: the strip is posed so under the fingers and goes
            /// on the overview's spring as they lift, as the compositor's.
            #[test]
            fn the_first_swipe_of_a_session_matches_the_compositor_in_the_overview() {
                let flick: Events = by(0..8, 12.0).collect();
                let given_up: Events = by(0..40, -12.0).collect();
                let cases: [(&str, &Events, bool, bool); 4] = [
                    ("slow, past the middle", &past(), false, true),
                    ("a flick", &flick, false, true),
                    ("given up: home", &given_up, true, true),
                    ("with less motion", &past(), false, false),
                ];
                for (what, events, cancelled, motion) in cases {
                    let t0 = Instant::now();
                    let mut w = session(model(1, Some(DeskLook::Overview), vec![]), motion, t0);
                    assert!(shows(&w).is_none(), "{what}: at rest before the swipe");
                    let (held, _) = swiped(&mut w, events, cancelled, t0);
                    same(&held, &compositor_held(Look::Overview, 1, events, motion), &format!("{what}: under the fingers"));
                    let t1 = t0 + ms(events.last().unwrap().2 + 100);
                    let got = frames(&mut w, t1, vec![]);
                    let want = compositor(Look::Overview, 1, events, cancelled, motion, t1);
                    assert!(got.first().is_some_and(Option::is_some), "{what}: the strip goes on after the lift: {:?}", got.first());
                    same(&got, &want, &format!("{what}: after the lift"));
                }
            }

            /// The first answer of the server to that swipe changes nothing
            /// of it: the look it tells is the one the model said.
            #[test]
            fn the_answer_to_the_first_swipe_changes_nothing_in_the_overview() {
                let t0 = Instant::now();
                let mut quiet = session(model(1, Some(DeskLook::Overview), vec![]), true, t0);
                let mut answered = session(model(1, Some(DeskLook::Overview), vec![]), true, t0);
                let (_, sent_quiet) = swiped(&mut quiet, &past(), false, t0);
                let (_, sent_answered) = swiped(&mut answered, &past(), false, t0);
                sent(sent_quiet.clone(), 2, 1.61, "the swipe");
                assert_eq!(sent_answered, sent_quiet);
                let t1 = t0 + ms(600);
                let answer = model(2, Some(DeskLook::Overview), vec![(1, WinStart::Desk { from: 1, to: 2, look: DeskLook::Overview })]);
                let want = frames(&mut quiet, t1, vec![]);
                let got = frames(&mut answered, t1, vec![(3, answer)]);
                same(&got, &want, "answered 24 ms after the lift");
                same(&want, &compositor(Look::Overview, 1, &past(), false, true, t1), "with no answer, as the compositor");
            }

            /// The first swipe 1 → 2, its strip caught on the way by a
            /// second swipe before the server answered the first: the
            /// model still says desktop 1. The numbers are the
            /// compositor's for the second swipe from desktop 2 (it shows
            /// desktop 2 as soon as the first lift reaches it), as in
            /// `a_second_swipe_catches_the_sliding_strip_where_it_is`:
            /// where the strip stands after each update of the second.
            fn two_swipes(w: &mut LocalWindows, t0: Instant) -> Vec<Option<f64>> {
                let (_, first) = swiped(w, &past(), false, t0);
                sent(first, 2, 1.61, "the first swipe");
                let t1 = t0 + ms(500);
                for k in [0, 8, 16, 24, 50] {
                    w.desk_slide.step(t1 + ms(k));
                }
                let caught = at(w).expect("on its way");
                assert!((caught - 1.754_776_1).abs() < 1e-6, "on its way: {caught}");
                let events: Events = (0..10).map(|i| (-12.0, 0.0, 1000 + i * 8)).collect();
                let (held, second) = swiped(w, &events, false, t0);
                let held: Vec<Option<f64>> = held.iter().map(|s| s.as_ref().and_then(|v| v.first()).map(|s| s.workspace as f64 - f64::from(s.shift))).collect();
                sent(second, 3, 2.054_776_2, "the second swipe: from desktop 2 on to 3");
                held
            }

            /// Where the strip stands at each of [`AFTER`] from the second
            /// lift, the compositor's.
            const SECOND: [f64; 7] = [2.054_776_2, 2.101_296_7, 2.161_835_9, 2.229_457_4, 2.450_823_8, 2.751_332_5, 2.957_362_9];

            /// Frames at each of [`AFTER`] from the second lift, then 8 ms
            /// frames until at rest; `answers`: the models the server
            /// sends, each just before the frame of its place in [`AFTER`].
            fn second_lift(w: &mut LocalWindows, t0: Instant, mut answers: Vec<(usize, Model)>, what: &str) {
                let t1 = t0 + ms(1200);
                for (i, (k, want)) in AFTER.iter().zip(SECOND).enumerate() {
                    let now = t1 + ms(*k);
                    while answers.first().is_some_and(|(at, _)| *at == i) {
                        let (_, m) = answers.remove(0);
                        w.model(m, now);
                    }
                    w.desk_slide.step(now);
                    let g = at(w);
                    assert!(g.is_some_and(|g| (g - want).abs() < 1e-6), "{what}: {k} ms after the second lift: {g:?}, the compositor's {want}");
                }
                let mut now = t1 + ms(*AFTER.last().unwrap());
                let mut frames = 0;
                while w.desk_slide.step(now) && frames < 1000 {
                    now += ms(8);
                    frames += 1;
                }
                assert_eq!((now - t1).as_millis(), 552, "{what}: the moment it comes to rest");
                assert!(shows(w).is_none(), "{what}: at rest");
            }

            /// (2) The second swipe before the server answered the first
            /// takes it from where the first sent it (desktop 2), not
            /// from the desktop the model still shows (1): on to 3.
            #[test]
            fn a_second_swipe_before_the_answer_starts_where_the_first_sent_it() {
                let t0 = Instant::now();
                let mut w = session(model(1, Some(DeskLook::Slide), vec![]), true, t0);
                two_swipes(&mut w, t0);
                second_lift(&mut w, t0, vec![], "no answer yet");
            }

            /// Under the fingers of that second swipe, the strip goes as
            /// the compositor's from desktop 2.
            #[test]
            fn the_second_swipe_before_the_answer_follows_from_desktop_two() {
                let t0 = Instant::now();
                let mut w = session(model(1, Some(DeskLook::Slide), vec![]), true, t0);
                let held = two_swipes(&mut w, t0);
                for (i, want) in [(0, 1.814_776_1), (8, 2.054_776_2)] {
                    let g = held[i];
                    assert!(g.is_some_and(|g| (g - want).abs() < 1e-6), "after update {} of the second swipe: {g:?}, the compositor's {want} (from desktop 2)", i + 1);
                }
            }

            /// (3) The server's answer to the first swipe comes after the
            /// second lift (and with it the model on desktop 2), then the
            /// answer to the second: the strip goes on to desktop 3 as if
            /// neither came, never back toward 2.
            #[test]
            fn the_first_answer_after_the_second_swipe_leaves_the_strip_on_its_way() {
                let t0 = Instant::now();
                let mut w = session(model(1, Some(DeskLook::Slide), vec![]), true, t0);
                two_swipes(&mut w, t0);
                let first = (1, WinStart::Desk { from: 1, to: 2, look: DeskLook::Slide });
                let second = (2, WinStart::Desk { from: 2, to: 3, look: DeskLook::Slide });
                let answers = vec![(3, model(2, Some(DeskLook::Slide), vec![first.clone()])), (4, model(3, Some(DeskLook::Slide), vec![first, second]))];
                second_lift(&mut w, t0, answers, "the answers 24 and 50 ms after the second lift");
            }

            /// A swipe 1 → 2 on desktop 1, let go at `t0`: the windows and
            /// when their strip came to rest.
            fn let_go(t0: Instant) -> (LocalWindows, Instant) {
                let mut w = session(model(1, Some(DeskLook::Slide), vec![]), true, t0);
                let (_, sent_) = swiped(&mut w, &past(), false, t0);
                sent(sent_, 2, 1.61, "the swipe");
                let t1 = t0 + ms(600);
                let seen = frames(&mut w, t1, vec![]);
                assert!(seen.last().is_some_and(Option::is_none), "it rests");
                (w, t1 + ms(8 * (seen.len() as u64 - 1)))
            }

            /// The server's switch 1 → 2 (`serial`) as a session that heard
            /// of no swipe sees it from `t`: each 8 ms frame until at rest.
            fn a_switch_alone(t: Instant, serial: u64) -> Vec<Option<Vec<Shown>>> {
                let mut w = session(model(1, Some(DeskLook::Slide), vec![]), true, t);
                frames(&mut w, t, vec![(0, model(2, Some(DeskLook::Slide), vec![(serial, WinStart::Desk { from: 1, to: 2, look: DeskLook::Slide })]))])
            }

            /// (4) The answer to a swipe never came (the server did not
            /// switch): seconds on, a switch of the server's own from 1 to
            /// 2 — the same pair — slides as any switch, not taken for
            /// that answer and left out.
            #[test]
            fn a_switch_long_after_an_unanswered_swipe_is_not_left_out() {
                let t0 = Instant::now();
                let (mut w, rest) = let_go(t0);
                let later = rest + Duration::from_secs(3);
                let switch = model(2, Some(DeskLook::Slide), vec![(1, WinStart::Desk { from: 1, to: 2, look: DeskLook::Slide })]);
                let got = frames(&mut w, later, vec![(0, switch)]);
                assert!(got.first().is_some_and(Option::is_some), "the switch 3 s after the strip rested slides: {:?}", got.first());
                same(&got, &a_switch_alone(later, 1), "as a switch with no swipe before it");
            }

            /// The answer late, after the strip came to rest but within a
            /// round trip on a slow link (700 ms after the lift): still the
            /// answer, the strip does not slide again.
            #[test]
            fn a_late_answer_within_a_round_trip_is_still_the_answer() {
                let t0 = Instant::now();
                let (mut w, _) = let_go(t0);
                let t1 = t0 + ms(600);
                let answer = model(2, Some(DeskLook::Slide), vec![(1, WinStart::Desk { from: 1, to: 2, look: DeskLook::Slide })]);
                w.model(answer, t1 + ms(700));
                assert!(!w.desk_slide.step(t1 + ms(700)) && shows(&w).is_none(), "the answer slides nothing again: {:?}", shows(&w));
            }

            /// A server before T32b says no look in its `Desks`: the first
            /// swipe goes on the strip's spring, as before (T32).
            #[test]
            fn desks_with_no_look_slide_as_before() {
                let t0 = Instant::now();
                let mut w = session(model(1, None, vec![]), true, t0);
                let (_, sent_) = swiped(&mut w, &past(), false, t0);
                sent(sent_, 2, 1.61, "the swipe");
                let t1 = t0 + ms(600);
                same(&frames(&mut w, t1, vec![]), &compositor(Look::Slide, 1, &past(), false, true, t1), "the strip's own look");
            }

            /// T32c: the compositor switches as the fingers lift, so from
            /// the moment its strip rests it shows the desktop the swipe
            /// went to. Here the server answers later (within
            /// [`ANSWER_WAIT`]): until it does, the screen shows the
            /// desktop the last swipe not answered went to, never the one
            /// the model still shows; the answer changes nothing on it; no
            /// answer by the deadline, and the screen goes back to the
            /// model's. And the answer to a swipe let go in one look but
            /// switched by the server in another goes on that one's spring,
            /// as the compositor's `desk_moved` would. Read where the
            /// screen shows it: the windows `LocalWindows::prims` draws.
            /// Inside `t32b`, for its session and swipes.
            mod t32c {
                use super::*;
                use crate::local::testkit::Mono;
                use nova_core::WindowId;
                use nova_paint::Prim;
                use nova_remote_protocol::scene::local::windows::{RestWindow, SurfaceAt};
                use nova_remote_protocol::scene::local::Look as Seen;
                use nova_remote_protocol::surface::SurfaceId;
                use nova_theme::{Mode, Theme};

                /// Where the one window of each desktop rests.
                const FRAME: RectF = RectF { x: 300.0, y: 150.0, w: 600.0, h: 400.0 };

                /// The one window of desktop `desk`: window `10 + desk`.
                fn window(desk: usize) -> RestWindow {
                    let id = 10 + desk as u64;
                    RestWindow {
                        id: WindowId(id),
                        frame: FRAME,
                        title: format!("Окно {id}"),
                        app_id: "foot".into(),
                        focused: false,
                        maximized: false,
                        fullscreen: false,
                        decorated: true,
                        strip: None,
                        clear: false,
                        shadow: true,
                        input: FRAME,
                        dialog: false,
                        scale: 1.0,
                        alpha: 1.0,
                        shade: 0.0,
                        tabs: vec![],
                        content: (0.0, 44.0),
                        surfaces: vec![SurfaceAt { surface: SurfaceId(id), at: (0.0, 0.0), size: (FRAME.w, FRAME.h - 44.0), root: true }],
                        spark: false,
                        parent: None,
                        modal: false,
                    }
                }

                /// The screen's model on desktop `shown` of [`COUNT`], each
                /// desktop with its one window, switched as `look`.
                fn screen(shown: usize, look: DeskLook, starts: Vec<(u64, WinStart)>) -> Model {
                    let others = (0..COUNT).filter(|d| *d != shown).map(|d| (d, vec![window(d)])).collect();
                    let desks = Desks { shown, count: COUNT, others, look: Some(look) };
                    Model::Windows(Box::new(WindowsModel { zone: RectF::new(0.0, 32.0, 1280.0, 768.0), windows: vec![window(shown)], starts, spark: false, desks }))
                }

                fn seen(motion: bool) -> Seen {
                    let theme = Theme::from_json(include_str!("../../../../../design/tokens.json")).unwrap();
                    Seen { theme, mode: Mode::Dark, blur: true, solid: false, motion, recolor: None }
                }

                /// The desktops whose windows the screen draws now, and
                /// where (each window's frame: its shadow's).
                fn on_screen(w: &mut LocalWindows, look: &Seen, now: Instant) -> Vec<(usize, RectF)> {
                    let prims = w.prims(look, &mut Mono, &mut |_| None, now);
                    let frame_of = |id: u64| {
                        prims.iter().find_map(|p| match p {
                            Prim::Shadow { id: name, frame, .. } if name.starts_with(&format!("w{id}-")) => Some(*frame),
                            _ => None,
                        })
                    };
                    (0..COUNT).filter_map(|d| frame_of(10 + d as u64).map(|f| (d, f))).collect()
                }

                /// One frame: whether the strip still moves, what the
                /// screen draws, when the windows ask to be woken.
                struct Frame {
                    moving: bool,
                    drawn: Vec<(usize, RectF)>,
                    next: Option<Instant>,
                }

                /// `n` frames every 8 ms from `t1`; `answers`: the models
                /// the server sends, each on its frame before that frame's step.
                fn run(w: &mut LocalWindows, look: &Seen, t1: Instant, n: u64, mut answers: Vec<(u64, Model)>) -> Vec<Frame> {
                    (0..n)
                        .map(|k| {
                            let now = t1 + ms(8 * k);
                            while answers.first().is_some_and(|(at, _)| *at == k) {
                                let (_, m) = answers.remove(0);
                                w.model(m, now);
                            }
                            let moving = w.desk_slide.step(now);
                            let drawn = on_screen(w, look, now);
                            Frame { moving, drawn, next: Drawn::next(w, now) }
                        })
                        .collect()
                }

                /// A swipe 1 → 2 on desktop 1 in `look`, let go at
                /// `t0`; its frames run from `t0` + 600 ms. The windows
                /// and the frame the compositor's strip rests at.
                fn swiped_to_two(look: DeskLook, motion: bool, t0: Instant) -> (LocalWindows, usize) {
                    let mut w = session(screen(1, look, vec![]), motion, t0);
                    let (_, told) = swiped(&mut w, &past(), false, t0);
                    sent(told, 2, 1.61, &format!("{look:?}, motion {motion}: the swipe"));
                    let rest = compositor(look_of(look), 1, &past(), false, motion, t0 + ms(600)).len() - 1;
                    (w, rest)
                }

                const LOOKS: [(DeskLook, bool); 4] = [(DeskLook::Slide, true), (DeskLook::Slide, false), (DeskLook::Overview, true), (DeskLook::Overview, false)];

                /// (1) The strip rested on desktop 2, the server has not
                /// answered yet (1.9 s on): every frame shows desktop 2
                /// where it rests, alone — with «Меньше движения» too,
                /// whose dissolve rests in 120 ms — and asks for none.
                #[test]
                fn the_desktop_swiped_to_stays_on_screen_until_the_answer() {
                    for (look, motion) in LOOKS {
                        let t0 = Instant::now();
                        let (mut w, rest) = swiped_to_two(look, motion, t0);
                        let seen = run(&mut w, &self::seen(motion), t0 + ms(600), 238, vec![]);
                        for (k, f) in seen.iter().enumerate().skip(rest) {
                            let what = format!("{look:?}, motion {motion}: {} ms after the lift (the strip at rest from {} ms), no answer yet", 8 * k, 8 * rest);
                            assert_eq!(f.drawn, [(2, FRAME)], "{what}: desktop 2 where it rests, alone");
                            assert!(!f.moving, "{what}: nothing moves");
                        }
                    }
                }

                /// The answer comes 1.2 s after the lift (the model on
                /// desktop 2): the screen goes on showing desktop 2 just
                /// where it was, nothing moves.
                #[test]
                fn the_answer_after_the_strip_rested_changes_nothing_on_screen() {
                    for (look, motion) in LOOKS {
                        let t0 = Instant::now();
                        let (mut w, rest) = swiped_to_two(look, motion, t0);
                        let answer = screen(2, look, vec![(1, WinStart::Desk { from: 1, to: 2, look })]);
                        let seen = run(&mut w, &self::seen(motion), t0 + ms(600), 180, vec![(150, answer)]);
                        for (k, f) in seen.iter().enumerate().skip(rest) {
                            let what = format!("{look:?}, motion {motion}: {} ms after the lift, the answer at 1200 ms", 8 * k);
                            assert_eq!(f.drawn, [(2, FRAME)], "{what}: desktop 2 where it rests, alone");
                            assert!(!f.moving, "{what}: nothing moves");
                        }
                    }
                }

                /// Two swipes before any answer, 1 → 2, then 2 → 3 from
                /// the strip on its way: at rest the screen shows desktop
                /// 3. The answer to the first (the model on 2) leaves it
                /// there, not on 2; the answer to the second changes
                /// nothing.
                #[test]
                fn the_last_swipe_not_answered_is_the_desktop_shown() {
                    let t0 = Instant::now();
                    let mut w = session(screen(1, DeskLook::Slide, vec![]), true, t0);
                    two_swipes(&mut w, t0);
                    let first = (1, WinStart::Desk { from: 1, to: 2, look: DeskLook::Slide });
                    let second = (2, WinStart::Desk { from: 2, to: 3, look: DeskLook::Slide });
                    let answers = vec![(100, screen(2, DeskLook::Slide, vec![first.clone()])), (125, screen(3, DeskLook::Slide, vec![first, second]))];
                    let seen = run(&mut w, &seen(true), t0 + ms(1200), 140, answers);
                    // At rest 552 ms after the second lift (`second_lift`).
                    for (k, f) in seen.iter().enumerate().skip(69) {
                        let what = format!("{} ms after the second lift, the answers at 800 and 1000 ms", 8 * k);
                        assert_eq!(f.drawn, [(3, FRAME)], "{what}: desktop 3 where it rests, alone");
                        assert!(!f.moving, "{what}: nothing moves");
                    }
                }

                /// No answer by [`ANSWER_WAIT`] from the first frame after
                /// the lift: till then desktop 2, the windows asking to be
                /// woken by then; after it, the screen is back on the
                /// model's desktop 1 and rests there.
                #[test]
                fn no_answer_by_the_deadline_goes_back_to_the_models_desktop() {
                    for motion in [true, false] {
                        let t0 = Instant::now();
                        let (mut w, rest) = swiped_to_two(DeskLook::Slide, motion, t0);
                        let t1 = t0 + ms(600);
                        let deadline = t1 + ANSWER_WAIT;
                        let seen = run(&mut w, &seen(motion), t1, 438, vec![]);
                        let before = (ANSWER_WAIT.as_millis() / 8) as usize;
                        for (k, f) in seen.iter().enumerate().take(before).skip(rest) {
                            let what = format!("motion {motion}: {} ms after the lift, no answer", 8 * k);
                            assert_eq!(f.drawn, [(2, FRAME)], "{what}: desktop 2 until the deadline");
                            assert!(f.next.is_some_and(|at| at <= deadline), "{what}: woken by the deadline, not {:?}", f.next.map(|at| at.saturating_duration_since(t1)));
                        }
                        for (k, f) in seen.iter().enumerate().skip(418) {
                            let what = format!("motion {motion}: {} ms after the lift, past the deadline", 8 * k);
                            assert_eq!(f.drawn, [(1, FRAME)], "{what}: the model's desktop 1 where it rests, alone");
                            assert!(!f.moving, "{what}: at rest");
                        }
                    }
                }

                /// (2) Let go in the strip look; the server switched in
                /// the overview (the setting changed before `Input::Desk`
                /// reached it), told in the answer's model, or in a model
                /// before it: from the answer on, the strip goes on the
                /// overview's spring from where it is, as the compositor's
                /// `desk_moved` sends its own on the look of the switch.
                #[test]
                fn an_answer_in_a_look_changed_since_the_lift_takes_its_spring() {
                    for early in [false, true] {
                        let what = if early { "the look told before the answer" } else { "the look told with the answer" };
                        let t0 = Instant::now();
                        let (mut w, _) = swiped_to_two(DeskLook::Slide, true, t0);
                        // The strip the client let go, then the compositor's switch in the overview.
                        let mut r = Recognizer::default();
                        r.begin(3);
                        let (mut tracker, mut strip) = (Tracker::default(), Strip::new(1));
                        for &(dx, dy, t) in &past() {
                            if let Swipe::Start { dx } | Swipe::Move { dx } = r.update(dx, dy) {
                                strip.hold(follow(&mut tracker, dx, ms(t), 1.0, 1, COUNT));
                            }
                        }
                        assert_eq!(release(&mut strip, &tracker, 1, COUNT, false, true), 2);
                        strip.aim(2, true, Look::Slide.spring());
                        let answer = screen(2, DeskLook::Overview, vec![(1, WinStart::Desk { from: 1, to: 2, look: DeskLook::Overview })]);
                        let mut answers = if early { vec![(1, screen(1, DeskLook::Overview, vec![])), (3, answer)] } else { vec![(3, answer)] };
                        let t1 = t0 + ms(600);
                        let mut last = None;
                        let mut compared = 0;
                        for k in 0..400u64 {
                            let now = t1 + ms(8 * k);
                            while answers.first().is_some_and(|(at, _)| *at == k) {
                                let (_, m) = answers.remove(0);
                                w.model(m, now);
                            }
                            if k == 3 {
                                strip.aim(2, true, Look::Overview.spring());
                            }
                            let dt = f64::from(nova_anim::clock::since(last, now));
                            let moving = strip.step(dt);
                            last = moving.then_some(now);
                            let want = moving.then(|| Look::Overview.pose(strip.shown(COUNT, false)));
                            let got = if w.desk_slide.step(now) { shows(&w) } else { None };
                            if k >= 3 {
                                same(&[got], &[want], &format!("{what}: frame {k}"));
                                compared += 1;
                            }
                            if !moving {
                                break;
                            }
                        }
                        assert!(compared > 80, "{what}: the overview's spring runs long ({compared} frames)");
                    }
                }
            }
        }
    }
}
