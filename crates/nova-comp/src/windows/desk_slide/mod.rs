// SPDX-License-Identifier: FSL-1.1-ALv2
// Copyright (c) 2026 Sergey Nemesh <snemesh@gmail.com>
//! Desktops sliding sideways as a strip, as macOS Spaces do: a switch —
//! a key, a click on the desktops in the top bar, the socket — slides the
//! old desktop out and the new one in on a spring; another switch mid-way
//! goes on from where the strip is; fingers on a touchpad (three or four,
//! sideways) carry it one to one and hand it their speed as they lift; a
//! desktop past the end gives a little and comes back. The top bar, the
//! dock and the wallpaper stay; with «Меньше движения» one desktop fades
//! into the other in place.
//!
//! The domain switches at once ([`nova_core::Command::SwitchWorkspace`]):
//! focus, the keyboard and the pointer belong to the new desktop from the
//! first frame, and only the picture slides. The windows of both desktops
//! are drawn live where the strip puts them ([`crate::render`]'s window
//! list asks [`NovaState::desk_shown`]); a desktop going out shows its
//! windows' last buffers, since they get no frame callbacks off screen.
//! Their glass is not blurred again each frame where it lies over the
//! wallpaper alone: it shows its part of one blur of the whole wallpaper
//! (`render/glass.rs`, as Hyprland's `blur:new_optimizations`).
//! How the desktops look on the way is a setting ([`Look`]): the strip,
//! or cards that step back into the screen and come forward again.
//! While nothing slides nothing here runs: the strips at rest are dropped,
//! and the frame clock hears `Motion::Desk` only while one moves.
//!
//! Made after niri (its workspace switch gesture, `SwipeTracker` and
//! rubber band), GNOME Shell (`SwipeTracker`) and Apple's projection of a
//! released gesture; see [`track`] and [`recognize`].

mod recognize;
mod slides;
mod track;

pub use nova_shell_live::desks::{Look, Shown};
pub use slides::Slides;

use crate::{frame::clock::Motion, state::NovaState};
use nova_shell_live::windows::Start;
use nova_core::OutputId;
use std::time::{Duration, Instant};

/// How this shows on a Remote Navision client ([`crate::backend::remote::registry`]):
/// the client leads the strip of its touchpad's swipe itself and lets go
/// with `Input::Desk` ([`NovaState::desk_let_go`]).
pub(crate) const ON_CLIENT: crate::backend::remote::registry::OnClient = crate::backend::remote::registry::OnClient::Shared { flag: "swipe" };

/// Whether a monitor shows the new desktop at once, with no strip of the
/// server's, when its desktop changed: a Remote Navision client slides
/// its own — the strip it led and let go on (`by_client`, `Input::Desk`),
/// or the switch it is told of when it draws the windows and the
/// desktops ([`Start::Desk`]). Otherwise the server's strip slides.
pub(crate) fn strip_rests(draws: nova_remote_protocol::scene::local::Draws, by_client: bool) -> bool {
    by_client || (draws.windows && draws.desks)
}

impl NovaState {
    /// The monitor the user works on and the desktop it shows, before a
    /// command; [`Self::desk_moved`] compares after it.
    pub(crate) fn desk_here(&self) -> (OutputId, usize) {
        (self.wm.desktop().active_output(), self.wm.desktop().active_workspace())
    }

    /// A command ran: if the monitor that was active shows another desktop
    /// now, its strip slides there.
    pub(crate) fn desk_moved(&mut self, here: (OutputId, usize)) {
        self.desk_moved_by(here, false);
    }

    /// As [`Self::desk_moved`]; `by_client`: a Remote Navision client's
    /// strip let go there, and the server slides none of its own.
    fn desk_moved_by(&mut self, (output, from): (OutputId, usize), by_client: bool) {
        let Some(to) = self.wm.desktop().output(output).map(|o| o.active_workspace()) else { return };
        if to != from {
            self.desk_sound(from, to);
            let look = self.settings.desk_look();
            self.desk_slide.switched(output, from, to, self.settings.motion(), look.spring());
            self.window_motion.note(Start::Desk { output, from, to, look });
            self.desk_set_off(output, by_client);
        }
    }

    /// A Remote Navision client's strip of desktops on `output` let go on
    /// desktop `to` (`Input::Desk`): that monitor shows it at once, as a
    /// switch by its keys would, with no strip of the server's. The domain
    /// switches the active monitor's desktop: `output` becomes it, as when
    /// the pointer goes there.
    pub(crate) fn desk_let_go(&mut self, output: OutputId, to: usize) {
        self.exec(nova_core::Command::FocusOutput(output));
        // As `exec` does a switch, with the client's strip.
        let here = self.desk_here();
        let fx = self.wm.desktop_mut().apply(nova_core::Command::SwitchWorkspace(to));
        self.desk_moved_by(here, true);
        self.run_effects(fx);
    }

    /// `output` shows what it shows now, at once: a slide under way there
    /// stops, and a still output costs nothing ([`Self::exec_still`]).
    pub(crate) fn desk_still(&mut self, output: OutputId) {
        if self.desk_slide.still(output) {
            self.frame.scene_changed_on(output);
        }
    }

    /// A desktop next to the shown one was asked for, `toward_right` or
    /// left: switch there, or at the end, knock the strip against it.
    pub(crate) fn desk_step(&mut self, toward_right: bool) {
        let (output, at) = self.desk_here();
        let count = self.wm.desktop().workspace_count();
        let next = if toward_right { at + 1 } else { at.wrapping_sub(1) };
        if next < count {
            self.exec(nova_core::Command::SwitchWorkspace(next));
        } else if self.settings.motion() {
            self.desk_slide.bump(output, at, toward_right);
            self.window_motion.note(Start::DeskBump { output, at, toward_right });
            self.desk_set_off(output, false);
        }
    }

    /// The strip of `output` sets off. A Remote Navision client that draws
    /// the windows slides its own ([`Start::Desk`]), or let its own go
    /// (`by_client`): here the monitor shows the desktop at once, so the
    /// windows go to it at rest, once ([`strip_rests`]).
    fn desk_set_off(&mut self, output: OutputId, by_client: bool) {
        if strip_rests(self.remote_draws(), by_client) && self.desk_slide.still(output) {
            self.frame.scene_changed_on(output);
            return;
        }
        let at = self.outputs_where([output]);
        self.frame.animate_on(Motion::Desk, at, true);
    }

    /// Three or four fingers touched the touchpad (or the agent's hands).
    pub(crate) fn desk_swipe_begin(&mut self, fingers: u32) {
        self.desk_slide.swipe_begin(fingers);
    }

    /// The fingers moved by `(dx, dy)` touchpad units; `time` is the
    /// event's, in milliseconds.
    pub(crate) fn desk_swipe_update(&mut self, dx: f64, dy: f64, time: u32) {
        if self.lock.hides_desktop() {
            return;
        }
        let (output, at) = self.desk_here();
        let here = (output, at, self.wm.desktop().workspace_count());
        if let Some(output) = self.desk_slide.swipe_update(dx, dy, Duration::from_millis(u64::from(time)), here) {
            self.frame.scene_changed_on(output);
        }
    }

    /// The fingers lifted: the desktop the strip settles on is shown.
    pub(crate) fn desk_swipe_end(&mut self, cancelled: bool) {
        let Some((output, to)) = self.desk_slide.swipe_end(cancelled, self.settings.motion()) else { return };
        if self.wm.desktop().active_output() == output && self.wm.desktop().active_workspace() != to {
            self.exec(nova_core::Command::SwitchWorkspace(to));
        }
        self.desk_set_off(output, false);
    }

    /// After dispatch: the strips move a frame per vblank; at rest this
    /// is a look at an empty map.
    pub fn desk_slide_tick(&mut self, now: Instant) {
        let moving = self.desk_slide.tick(now);
        let at = self.outputs_where(self.desk_slide.outputs());
        self.frame.animate_on(Motion::Desk, at, moving);
    }

    /// What `output` shows while its strip is off its desktop; `None` at rest.
    pub fn desk_shown(&self, output: OutputId) -> Option<Vec<Shown>> {
        let shown = self.desk_slide.shown(output, self.wm.desktop().workspace_count(), !self.settings.motion())?;
        Some(self.settings.desk_look().pose(shown))
    }
}

/// The touchpad swipe as it was before its recognizer and tracker went to
/// `nova-shell-live` (T23): the same events put the strip in the same
/// places at the same moments and settle it on the same desktop. The
/// numbers were taken from the compositor's own code before the move;
/// Remote Navision's client steps those shared types and must match them.
/// T33: the server half of the swipe from the Mac's touchpad.
#[cfg(test)]
mod client_swipe {
    use super::{strip_rests, ON_CLIENT};
    use crate::backend::remote::registry::OnClient;
    use nova_remote_protocol::scene::local::Draws;

    /// A client that leads the strip itself (`Draws.swipe`, not in
    /// `Draws::ALL` until the client's half turns it on).
    const SWIPES: Draws = Draws { swipe: true, ..Draws::ALL };

    #[test]
    fn desk_is_shared_swipe() {
        assert_eq!(ON_CLIENT, OnClient::Shared { flag: "swipe" });
    }

    #[test]
    fn desk_input_switches_without_a_strip_of_the_server() {
        for (draws, what) in [(SWIPES, "a client that swipes"), (Draws { desks: false, ..SWIPES }, "a client that swipes, not drawing the desktops")] {
            assert!(strip_rests(draws, true), "{what}: its strip let go — the server shows the desktop at once");
        }
    }

    #[test]
    fn a_switch_of_the_server_slides_as_before() {
        // A key, a click on the bar, the socket: the server's own switch.
        assert!(strip_rests(SWIPES, false), "a client drawing the windows and the desktops slides its own strip");
        assert!(strip_rests(Draws::ALL, false), "as before T33");
        // An older client, or none: the server's strip.
        assert!(!strip_rests(Draws::default(), false), "an old client: the server's strip, as before");
        assert!(!strip_rests(Draws { desks: false, ..Draws::ALL }, false), "the client does not draw the desktops");
    }
}

#[cfg(test)]
mod tests {
    use super::Slides;
    use nova_core::OutputId;
    use std::time::{Duration, Instant};

    const O: OutputId = OutputId(1);
    /// The ticks after the fingers lift, ms from the first.
    const AFTER: [u64; 7] = [0, 8, 16, 24, 50, 100, 200];

    /// What the screen shows: (desktop, shift in screens).
    type Place = Vec<(usize, f32)>;

    struct Run {
        /// Whether each update moved the strip.
        moved: Vec<bool>,
        /// What shows after each update.
        at: Vec<Option<Place>>,
        end: Option<(OutputId, usize)>,
        /// What shows at each of [`AFTER`].
        after: Vec<Option<Place>>,
        /// When the strip came to rest, ms after the fingers lifted (8 ms frames past the last of [`AFTER`]).
        rest: u64,
    }

    fn place(s: &Slides) -> Option<Place> {
        s.shown(O, 4, false).map(|v| v.iter().map(|x| (x.workspace, x.shift)).collect())
    }

    /// `(dx, dy, ms)` touchpad updates on monitor `O` showing `start` of 4.
    fn swipe(start: usize, fingers: u32, events: &[(f64, f64, u64)], cancelled: bool) -> Run {
        let mut s = Slides::default();
        s.swipe_begin(fingers);
        let (mut moved, mut at) = (Vec::new(), Vec::new());
        for &(dx, dy, t) in events {
            moved.push(s.swipe_update(dx, dy, Duration::from_millis(t), (O, start, 4)).is_some());
            at.push(place(&s));
        }
        let end = s.swipe_end(cancelled, true);
        let t0 = Instant::now();
        let after = AFTER.iter().map(|&k| {
            s.tick(t0 + Duration::from_millis(k));
            place(&s)
        });
        let after: Vec<_> = after.collect();
        let mut now = t0 + Duration::from_millis(*AFTER.last().unwrap());
        let mut frames = 0;
        while s.tick(now) && frames < 1000 {
            now += Duration::from_millis(8);
            frames += 1;
        }
        Run { moved, at, end, after, rest: (now - t0).as_millis() as u64 }
    }

    fn near(got: &Option<Place>, want: &[(usize, f32)], what: &str) {
        let got = got.as_ref().unwrap_or_else(|| panic!("{what}: the strip is at rest, wanted {want:?}"));
        let same = got.len() == want.len() && got.iter().zip(want).all(|(g, w)| g.0 == w.0 && (g.1 - w.1).abs() < 1e-5);
        assert!(same, "{what}: {got:?}, was {want:?}");
    }

    /// The strip follows from update `first` on, and shows `want[i]` after update `i`.
    fn follows(r: &Run, first: usize, want: &[(usize, &[(usize, f32)])]) {
        let moved: Vec<bool> = (0..r.moved.len()).map(|i| i >= first).collect();
        assert_eq!(r.moved, moved, "the moments the strip follows the fingers");
        for (i, w) in want {
            near(&r.at[*i], w, &format!("after update {i}"));
        }
    }

    fn lifted(r: &Run, want: [&[(usize, f32)]; 7], rest: u64) {
        for (k, (got, w)) in AFTER.iter().zip(r.after.iter().zip(want)) {
            near(got, w, &format!("{k} ms after the lift"));
        }
        assert_eq!(r.rest, rest, "the moment the strip comes to rest");
    }

    fn by(n: std::ops::Range<u64>, dx: f64) -> impl Iterator<Item = (f64, f64, u64)> {
        n.map(move |i| (dx, 0.0, i * 8))
    }

    #[test]
    fn a_slow_release_past_the_middle_goes_on_as_before() {
        let events: Vec<_> = [(-10.0, 0.0, 0), (-10.0, 0.0, 8)].into_iter().chain(by(2..30, -8.0)).chain(by(30..60, 0.0)).collect();
        let r = swipe(1, 3, &events, false);
        follows(&r, 1, &[(1, &[(1, -0.05), (2, 0.95)]), (15, &[(1, -0.33), (2, 0.67)]), (29, &[(1, -0.61), (2, 0.39)]), (59, &[(1, -0.61), (2, 0.39)])]);
        assert_eq!(r.end, Some((O, 2)), "past the middle: the next desktop");
        lifted(
            &r,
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
        );
    }

    #[test]
    fn a_slow_release_short_of_the_middle_comes_back_as_before() {
        let events: Vec<_> = by(0..20, -8.0).chain(by(20..50, 0.0)).collect();
        let r = swipe(1, 3, &events, false);
        follows(&r, 1, &[(1, &[(1, -0.04), (2, 0.96)]), (19, &[(1, -0.4), (2, 0.6)]), (49, &[(1, -0.4), (2, 0.6)])]);
        assert_eq!(r.end, Some((O, 1)), "short of the middle: home");
        lifted(
            &r,
            [
                &[(1, -0.4), (2, 0.6)],
                &[(1, -0.389_506_82), (2, 0.610_493_2)],
                &[(1, -0.369_559_76), (2, 0.630_440_24)],
                &[(1, -0.344_133_62), (2, 0.655_866_4)],
                &[(1, -0.251_511_57), (2, 0.748_488_4)],
                &[(1, -0.116_105_914), (2, 0.883_894_1)],
                &[(1, -0.020_095_468), (2, 0.979_904_53)],
            ],
            512,
        );
    }

    #[test]
    fn a_short_flick_turns_the_page_and_carries_its_speed_as_before() {
        let r = swipe(1, 4, &by(0..8, 12.0).collect::<Vec<_>>(), false);
        follows(&r, 1, &[(1, &[(0, -0.94), (1, 0.06)]), (7, &[(0, -0.76), (1, 0.24)])]);
        assert_eq!(r.end, Some((O, 0)), "a flick: the fingers' way");
        lifted(
            &r,
            [
                &[(0, -0.76), (1, 0.24)],
                &[(0, -0.718_338_43), (1, 0.281_661_57)],
                &[(0, -0.667_035_9), (1, 0.332_964_12)],
                &[(0, -0.611_188_3), (1, 0.388_811_7)],
                &[(0, -0.432_711_24), (1, 0.567_288_76)],
                &[(0, -0.194_903_67), (1, 0.805_096_3)],
                &[(0, -0.033_331_625), (1, 0.966_668_37)],
            ],
            544,
        );
    }

    #[test]
    fn fingers_turning_back_too_late_still_go_on_as_before() {
        // The speed is of the last moments: five updates back are not yet enough to turn it.
        let events: Vec<_> = by(0..25, -12.0).chain(by(25..30, 15.0)).collect();
        let r = swipe(1, 3, &events, false);
        follows(&r, 1, &[(24, &[(1, -0.75), (2, 0.25)]), (29, &[(1, -0.5625), (2, 0.4375)])]);
        assert_eq!(r.end, Some((O, 2)));
        lifted(
            &r,
            [
                &[(1, -0.5625), (2, 0.4375)],
                &[(1, -0.582_123_64), (2, 0.417_876_36)],
                &[(1, -0.608_966_8), (2, 0.391_033_17)],
                &[(1, -0.639_603_5), (2, 0.360_396_5)],
                &[(1, -0.741_844_4), (2, 0.258_155_58)],
                &[(1, -0.882_645_7), (2, 0.117_354_274)],
                &[(1, -0.979_839_2), (2, 0.020_160_794)],
            ],
            512,
        );
    }

    #[test]
    fn a_flick_back_goes_home_as_before() {
        let events: Vec<_> = by(0..25, -12.0).chain(by(25..37, 15.0)).collect();
        let r = swipe(1, 3, &events, false);
        follows(&r, 1, &[(36, &[(1, -0.3), (2, 0.7)])]);
        assert_eq!(r.end, Some((O, 1)), "flicked back: home");
        lifted(
            &r,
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
        );
    }

    #[test]
    fn a_cancelled_swipe_goes_home_from_past_the_neighbour_as_before() {
        let r = swipe(1, 3, &by(0..40, -12.0).collect::<Vec<_>>(), true);
        follows(&r, 1, &[(19, &[(1, -0.6), (2, 0.4)]), (39, &[(2, -0.037_5), (3, 0.962_5)])]);
        assert_eq!(r.end, Some((O, 1)), "given up: home, whatever the fingers did");
        lifted(
            &r,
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
        );
    }

    #[test]
    fn past_the_first_desktop_the_band_gives_and_comes_back_as_before() {
        let r = swipe(0, 3, &by(0..100, 20.0).collect::<Vec<_>>(), false);
        follows(&r, 0, &[(0, &[(0, 0.017_647_061)]), (10, &[(0, 0.049_253_732)]), (50, &[(0, 0.057_303_37)]), (99, &[(0, 0.058_593_75)])]);
        assert_eq!(r.end, Some((O, 0)));
        lifted(
            &r,
            [
                &[(0, 0.058_593_75)],
                &[(0, 0.093_264_06)],
                &[(0, 0.112_681_06)],
                &[(0, 0.121_519_44)],
                &[(0, 0.112_110_615)],
                &[(0, 0.059_837_133)],
                &[(0, 0.011_026_628)],
            ],
            480,
        );
    }

    #[test]
    fn up_and_down_or_two_fingers_leave_the_desktops_alone_as_before() {
        for (fingers, events) in [(3, [(3.0, -20.0, 0), (-60.0, 0.0, 8)]), (2, [(40.0, 0.0, 0), (40.0, 0.0, 8)])] {
            let r = swipe(1, fingers, &events, false);
            assert_eq!(r.moved, [false, false], "{fingers} fingers");
            assert!(r.at.iter().chain(&r.after).all(Option::is_none), "{fingers} fingers: nothing moves");
            assert_eq!(r.end, None);
        }
    }

    #[test]
    fn a_glide_just_under_a_flick_comes_back_and_just_over_turns_the_page_as_before() {
        // 4 units per 8 ms is 1.25 desktops a second, 5 is 1.5625: either side of what makes a flick.
        let r = swipe(1, 3, &by(0..30, -4.0).collect::<Vec<_>>(), false);
        follows(&r, 3, &[(29, &[(1, -0.3), (2, 0.7)])]);
        assert_eq!(r.end, Some((O, 1)), "slower than a flick, short of the middle: home");
        lifted(
            &r,
            [
                &[(1, -0.3), (2, 0.7)],
                &[(1, -0.299_371_48), (2, 0.700_628_5)],
                &[(1, -0.288_879_16), (2, 0.711_120_84)],
                &[(1, -0.272_322_06), (2, 0.727_677_94)],
                &[(1, -0.203_687_31), (2, 0.796_312_7)],
                &[(1, -0.095_645_31), (2, 0.904_354_7)],
                &[(1, -0.016_688_228), (2, 0.983_311_8)],
            ],
            504,
        );
        let r = swipe(1, 3, &by(0..30, -5.0).collect::<Vec<_>>(), false);
        follows(&r, 3, &[(29, &[(1, -0.375), (2, 0.625)])]);
        assert_eq!(r.end, Some((O, 2)), "a flick, short of the middle: the fingers' way");
        lifted(
            &r,
            [
                &[(1, -0.375), (2, 0.625)],
                &[(1, -0.400_447_5), (2, 0.599_552_5)],
                &[(1, -0.437_199_35), (2, 0.562_800_65)],
                &[(1, -0.480_068_56), (2, 0.519_931_44)],
                &[(1, -0.625_830_2), (2, 0.374_169_83)],
                &[(1, -0.829_291_8), (2, 0.170_708_18)],
                &[(1, -0.970_621_6), (2, 0.029_378_414)],
            ],
            536,
        );
    }
}
