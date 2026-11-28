// SPDX-License-Identifier: FSL-1.1-ALv2
// Copyright (c) 2026 Sergey Nemesh <snemesh@gmail.com>
//! The wallpaper's clock, run by the client: the server says what may move
//! on its screen ([`Runs`]: someone sees the stars, the open desktop for
//! the waves) and sends no frame for a twinkle or a drift step; this ticks
//! the compositor's own clock ([`nova_shell_live::Ambient`]) at its pace on
//! this side, and holds it still as the compositor would: the waves wait
//! for this side's input to be quiet, and after [`REST`] without input all
//! of it rests until the next. Nothing ticks while nothing can move.
//!
//! A new wallpaper ([`Wall::change`]) dissolves in over the one before it
//! ([`Wall::before`]) on this side's clock too, from where the server's is
//! ([`Wall::ago_ms`]), as the compositor's `chrome::wallpaper::Dissolve`
//! runs it on the server's.

use nova_anim::Fade;
use nova_paint::WallpaperLook;
use nova_remote_protocol::scene::{Runs, Wall};
use nova_shell_live::ambient::{Ambient, QUIET, REST, TICK};
use std::time::Instant;

#[derive(Debug)]
pub struct LocalWall {
    ambient: Ambient,
    /// Where the server's clock stood when this one took over: its phase
    /// and time, under this one's own.
    from: Option<(f32, f32)>,
    /// The last input this side sent, and the last frame the server drew
    /// something in: the waves wait for both to be quiet.
    input: Instant,
    busy: Option<Instant>,
    /// The last change of the wallpaper told; `None` before the first.
    change: Option<u64>,
    /// The look a new one dissolves in over, when it was told, how long
    /// (motion time) the server was into it then, on which fade.
    dissolving: Option<(WallpaperLook, Instant, u32, Fade)>,
    /// A change told in the middle of the one before it: what showed
    /// under that one's look then, at that one's opacity ([`Self::under`]).
    under: Option<(WallpaperLook, f32)>,
    /// The server's «Меньше движения» is off.
    motion: bool,
}

impl LocalWall {
    pub fn new(now: Instant) -> Self {
        Self { ambient: Ambient::new(now), from: None, input: now, busy: None, change: None, dissolving: None, under: None, motion: true }
    }

    /// Whether this side moves with less motion off: a new wallpaper then
    /// dissolves in [`nova_shell_live::wallpaper::CHANGE`], else quickly.
    pub fn motion(&mut self, on: bool) {
        self.motion = on;
    }

    /// The user did something here.
    pub fn input(&mut self, now: Instant) {
        self.input = self.input.max(now);
    }

    /// The server drew something besides the wallpaper.
    pub fn busy(&mut self, now: Instant) {
        self.busy = Some(self.busy.map_or(now, |b| b.max(now)));
    }

    /// When input and the screen will have been quiet long enough for the waves.
    fn quiet_at(&self) -> Instant {
        self.busy.map_or(self.input, |b| b.max(self.input)) + QUIET
    }

    /// The user is away: no input for [`REST`] (a drift step under way is finished first).
    fn resting(&self, now: Instant) -> bool {
        now >= self.input + REST && self.ambient.settled()
    }

    /// The server's wallpaper with this side's clock at `now`, a tick
    /// taken if one is due. A wallpaper the server runs is as it is.
    pub fn wall(&mut self, wall: Wall, now: Instant) -> Wall {
        self.changed(&wall, now);
        let runs = wall.runs;
        if runs == Runs::default() {
            self.from = None;
            return wall;
        }
        let (phase, time) = *self.from.get_or_insert((wall.phase, wall.time));
        if self.ambient.due(now) && !self.resting(now) {
            let drift = runs.drift && now >= self.quiet_at();
            if runs.twinkle || drift {
                self.ambient.tick(now, drift);
            }
        }
        let time = if wall.dust { time + self.ambient.time() } else { 0.0 };
        Wall { phase: phase + self.ambient.phase(), time, ..wall }
    }

    /// A change of the wallpaper told now dissolves in over the look before
    /// it from where the server is into it ([`Wall::ago_ms`]); one long in
    /// there is in here at once. One told in the middle of the one before
    /// it keeps what showed under it when the server made it, `ago_ms`
    /// before ([`Self::under`]); none if that was before this side's clock.
    pub fn changed(&mut self, wall: &Wall, now: Instant) {
        if self.change.replace(wall.change) == Some(wall.change) {
            return;
        }
        self.under = now.checked_sub(nova_shell_live::wallpaper::told_ago(wall.ago_ms)).and_then(|made| self.dissolve(made));
        let fade = nova_shell_live::wallpaper::fade(self.motion);
        self.dissolving = wall.before.map(|before| (before, now, wall.ago_ms, fade));
    }

    /// While a new wallpaper dissolves in over the one before it
    /// ([`Wall::change`], [`Wall::before`]): that one, and the new one's
    /// opacity over it at `now`; none at rest.
    pub fn dissolve(&self, now: Instant) -> Option<(WallpaperLook, f32)> {
        let (before, told, ago_ms, fade) = self.dissolving?;
        let alpha = nova_shell_live::wallpaper::alpha_told(fade, ago_ms, now.saturating_duration_since(told));
        (alpha < 1.0).then_some((before, alpha))
    }

    /// A change told in the middle of the one before it: under
    /// [`Self::dissolve`]'s look, the one that look was dissolving in over
    /// and its opacity then, held still, as NovaOS flattens what showed at
    /// the change; none otherwise.
    pub fn under(&self, now: Instant) -> Option<(WallpaperLook, f32)> {
        self.under.filter(|_| self.dissolve(now).is_some())
    }

    /// A new session (connected again, or to another server): what the
    /// last one told is forgotten.
    pub fn new_session(&mut self) {
        self.change = None;
        self.dissolving = None;
        self.under = None;
    }

    /// When the next tick is due for `runs`; `None` while nothing can move
    /// or the user is away (their next input brings it back).
    pub fn next(&self, runs: Runs, now: Instant) -> Option<Instant> {
        // A dissolve wants a frame each refresh, the user here or not.
        if self.dissolve(now).is_some() {
            return Some(now);
        }
        if self.resting(now) {
            return None;
        }
        let tick = self.ambient.last() + TICK;
        if runs.twinkle {
            Some(tick)
        } else if runs.drift {
            Some(self.quiet_at().max(tick))
        } else {
            None
        }
    }
}

#[cfg(test)]
mod tests {
    use super::*;
    use nova_paint::WallpaperLook;
    use nova_theme::{Color, WallStyle};
    use nova_shell_live::ambient::{DRIFT_STEP, DRIFT_TICKS};
    use std::time::Duration;

    fn wall(runs: Runs) -> Wall {
        let look = WallpaperLook::new(WallStyle::Satin, Color::hex(0x101020), &[Color::hex(0x202040); 3], true);
        Wall { look, phase: 1.5, dust: true, time: 10.0, runs, change: 0, before: None, ago_ms: 0 }
    }

    const BOTH: Runs = Runs { twinkle: true, drift: true };

    #[test]
    fn a_wallpaper_the_server_runs_is_as_it_sends_it() {
        let t0 = Instant::now();
        let mut w = LocalWall::new(t0);
        let sent = wall(Runs::default());
        assert_eq!(w.wall(sent, t0 + TICK * 10), sent);
        assert_eq!(w.next(Runs::default(), t0), None, "nothing to tick");
    }

    #[test]
    fn the_stars_twinkle_on_this_clock_from_where_the_servers_stood() {
        let t0 = Instant::now();
        let mut w = LocalWall::new(t0);
        let first = w.wall(wall(BOTH), t0);
        assert_eq!((first.phase, first.time), (1.5, 10.0), "it starts where the server's clock stood");
        assert_eq!(w.next(BOTH, t0), Some(t0 + TICK), "the stars keep the tick");
        let mut at = t0;
        for _ in 0..DRIFT_TICKS {
            at += TICK;
            w.wall(wall(BOTH), at);
        }
        let later = w.wall(wall(BOTH), at);
        assert!((later.time - (10.0 + DRIFT_TICKS as f32 / 15.0 / nova_anim::clock::slowdown())).abs() < 1e-4, "{}", later.time);
        assert_eq!(later.phase, 1.5, "input was not quiet yet: the waves held still");
    }

    #[test]
    fn the_waves_drift_only_while_this_sides_input_is_quiet() {
        let t0 = Instant::now();
        let mut w = LocalWall::new(t0);
        let waves = Runs { twinkle: false, drift: true };
        w.wall(wall(waves), t0);
        assert_eq!(w.next(waves, t0), Some(t0 + QUIET), "the waves wait for quiet input");
        let mut at = t0 + QUIET;
        for _ in 0..DRIFT_TICKS {
            w.wall(wall(waves), at);
            at += TICK;
        }
        let drifted = w.wall(wall(waves), at);
        assert!((drifted.phase - (1.5 + DRIFT_STEP / nova_anim::clock::slowdown())).abs() < 1e-5, "{}", drifted.phase);
        w.input(at);
        assert_eq!(w.next(waves, at), Some(at + QUIET), "input: they wait again");
    }

    #[test]
    fn nothing_ticks_while_the_user_is_away() {
        let t0 = Instant::now();
        let mut w = LocalWall::new(t0);
        w.wall(wall(BOTH), t0);
        let away = t0 + REST + Duration::from_secs(1);
        assert_eq!(w.next(BOTH, away), None, "away: the wallpaper holds still and nothing wakes for it");
        let still = w.wall(wall(BOTH), away);
        assert_eq!(still.time, 10.0, "no tick");
        w.input(away);
        assert_eq!(w.next(BOTH, away), Some(t0 + TICK), "back: the next tick at once");
    }

    // T41: a new wallpaper dissolves in over the one before it on this
    // side's clock, from when the change is told, as the compositor's
    // `chrome::wallpaper::Dissolve` runs it on the server's.

    fn before() -> WallpaperLook {
        WallpaperLook::new(WallStyle::Hills, Color::hex(0x302010), &[Color::hex(0x604020); 3], false)
    }

    /// The server's wallpaper with its `change` and the look it dissolves from.
    fn changed(change: u64, before: Option<WallpaperLook>) -> Wall {
        Wall { change, before, ..wall(Runs::default()) }
    }

    /// The compositor's opacity of the new wallpaper `ms` into its change:
    /// `Dissolve`'s tween from 0 run to 1 on the shared `CHANGE`.
    fn servers(ms: u64) -> f32 {
        let mut way = nova_anim::Tween::new(0.0);
        nova_shell_live::wallpaper::CHANGE.run(&mut way, 1.0);
        way.step(nova_anim::clock::span(Duration::from_millis(ms)).as_secs_f32());
        way.value()
    }

    fn ms(n: u64) -> Duration {
        Duration::from_millis(n)
    }

    /// A client at rest on change 0, then told of change 1 from [`before`] at `start`.
    fn told(t0: Instant, start: Instant) -> LocalWall {
        let mut w = LocalWall::new(t0);
        w.wall(changed(0, None), t0);
        assert_eq!(w.dissolve(t0), None, "at rest nothing dissolves");
        w.wall(changed(1, Some(before())), start);
        w
    }

    #[test]
    fn dissolves_like_the_server() {
        let t0 = Instant::now();
        let start = t0 + Duration::from_secs(1);
        let mut w = told(t0, start);
        assert_eq!(w.dissolve(start), Some((before(), 0.0)), "at 0: the new one unseen over the one before it");
        for n in [16, 100, 225, 300, 400, 449] {
            let at = start + ms(n);
            // The server sends its wallpaper with every frame while it dissolves.
            w.wall(changed(1, Some(before())), at);
            let (under, alpha) = w.dissolve(at).unwrap_or_else(|| panic!("still dissolving at {n} ms"));
            assert_eq!(under, before(), "at {n} ms: the one before it is under it");
            assert!((alpha - servers(n)).abs() < 1e-4, "at {n} ms: {alpha}, the server's {}", servers(n));
        }
        let (_, half) = w.dissolve(start + ms(225)).expect("dissolving half way");
        assert!((half - 0.5).abs() < 1e-3, "half way at half time ({half})");
        assert_eq!(w.dissolve(start + ms(450)), None, "in at 450 ms: the one before it is gone");
        w.wall(changed(1, Some(before())), start + ms(600));
        assert_eq!(w.dissolve(start + ms(600)), None, "and the same change told again later does not dissolve it again");
    }

    #[test]
    fn the_same_change_told_again_does_not_start_over() {
        let t0 = Instant::now();
        let start = t0 + Duration::from_secs(1);
        let mut w = told(t0, start);
        // A whole frame again (a resync) at half time: the same change, the same look before it.
        w.wall(changed(1, Some(before())), start + ms(225));
        let (_, alpha) = w.dissolve(start + ms(225)).expect("still dissolving");
        assert!((alpha - servers(225)).abs() < 1e-4, "it goes on from where it is, not from 0: {alpha}");
    }

    // T51 (rewritten from T41's): a change in the middle of the one before
    // it dissolves in over what showed then, as NovaOS flattens it: the
    // second wallpaper over the first at its opacity then, held still.
    #[test]
    fn a_new_change_on_its_way_starts_again_from_its_own_before() {
        let t0 = Instant::now();
        let start = t0 + Duration::from_secs(1);
        let mut w = told(t0, start);
        // Change 1: from `before()` (A) to the satin (B); change 2 at 300 ms: B to C.
        let (a, b) = (before(), wall(Runs::default()).look);
        let c = WallpaperLook::new(WallStyle::Satin, Color::hex(0x204030), &[Color::hex(0x40a060); 3], true);
        let again = start + ms(300);
        w.wall(changed(1, Some(a)), again);
        assert_eq!(w.under(again), None, "one change on its way: nothing under the one before it");
        w.wall(Wall { look: c, ..changed(2, Some(b)) }, again);
        assert_eq!(w.dissolve(again), Some((b, 0.0)), "the third one from none of it, over what the server says showed before it");
        let (first, held) = w.under(again).expect("under B: A, as it showed at the change");
        assert_eq!(first, a, "the first wallpaper under the second");
        assert!((held - servers(300)).abs() < 1e-4, "B at its opacity at the change ({held}), the server's {}", servers(300));
        let (_, alpha) = w.dissolve(again + ms(100)).expect("its own 450 ms");
        assert!((alpha - servers(100)).abs() < 1e-4, "{alpha}");
        let (_, still) = w.under(again + ms(100)).expect("still under it");
        assert!((still - held).abs() < 1e-6, "B's opacity is held still: {still}, at the change {held}");
        assert!(w.dissolve(again + ms(449)).is_some(), "its own 450 ms");
        assert_eq!(w.dissolve(again + ms(450)), None);
        assert_eq!(w.under(again + ms(450)), None, "once in, nothing is under it");
    }

    // T51: the server tells how long ago its change began (`Wall::ago_ms`,
    // motion time): the client goes on from there, so a client that comes
    // in (or a frame that comes late) shows what the server shows.

    /// The server's opacity `ago_ms` of motion into its change, and
    /// `wall_ms` of wall time on: `ago_ms` is motion time already, only
    /// the time since is slowed (`NOVA_SLOW_MOTION`).
    fn servers_from(fade: Fade, ago_ms: u32, wall_ms: u64) -> f32 {
        let mut way = nova_anim::Tween::new(0.0);
        fade.run(&mut way, 1.0);
        let motion = Duration::from_millis(u64::from(ago_ms)) + nova_anim::clock::span(ms(wall_ms));
        way.step(motion.as_secs_f32());
        way.value()
    }

    /// `changed` with the change's time.
    fn changed_ago(change: u64, before: Option<WallpaperLook>, ago_ms: u32) -> Wall {
        Wall { ago_ms, ..changed(change, before) }
    }

    #[test]
    fn a_change_told_late_goes_on_from_the_servers_time() {
        let t0 = Instant::now();
        let start = t0 + Duration::from_secs(1);
        let mut w = LocalWall::new(t0);
        w.wall(changed(0, None), t0);
        w.wall(changed_ago(1, Some(before()), 200), start);
        let (under, alpha) = w.dissolve(start).expect("200 ms in: still dissolving");
        assert_eq!(under, before());
        assert!((alpha - servers_from(nova_shell_live::wallpaper::CHANGE, 200, 0)).abs() < 1e-4, "from the server's 200 ms, not from 0: {alpha}, the server's {}", servers_from(nova_shell_live::wallpaper::CHANGE, 200, 0));
        let (_, later) = w.dissolve(start + ms(100)).expect("300 ms in");
        assert!((later - servers_from(nova_shell_live::wallpaper::CHANGE, 200, 100)).abs() < 1e-4, "{later}, the server's {}", servers_from(nova_shell_live::wallpaper::CHANGE, 200, 100));
        assert_eq!(w.dissolve(start + ms(250)), None, "in at the server's 450 ms");
        assert_eq!(w.next(Runs::default(), start + ms(250)), None, "and nothing wakes for it");
    }

    #[test]
    fn the_same_change_told_again_with_its_time_is_not_counted_twice() {
        let t0 = Instant::now();
        let start = t0 + Duration::from_secs(1);
        let mut w = LocalWall::new(t0);
        w.wall(changed(0, None), t0);
        w.wall(changed_ago(1, Some(before()), 0), start);
        // Every frame while it dissolves tells the change's time again.
        w.wall(changed_ago(1, Some(before()), 225), start + ms(225));
        let (_, alpha) = w.dissolve(start + ms(225)).expect("half way");
        assert!((alpha - servers(225)).abs() < 1e-4, "225 ms in, not 450: {alpha}");
    }

    #[test]
    fn a_change_long_ago_is_there_at_once() {
        // The observer's case (T41): change 5 seen, then a new session's
        // change 0 with the look before it, long done on the server.
        let t0 = Instant::now();
        let start = t0 + Duration::from_secs(1);
        let mut w = LocalWall::new(t0);
        w.wall(changed(5, None), t0);
        w.wall(changed_ago(0, Some(before()), 5000), start);
        assert_eq!(w.dissolve(start), None, "long in on the server: in here too");
        assert_eq!(w.next(Runs::default(), start), None, "and no frame is wanted for it");
    }

    #[test]
    fn the_first_wallpaper_of_a_session_goes_on_dissolving_from_the_servers_time() {
        let t0 = Instant::now();
        let mut w = LocalWall::new(t0);
        w.wall(changed_ago(3, Some(before()), 100), t0);
        let (under, alpha) = w.dissolve(t0).expect("the server is 100 ms into it: so is this side");
        assert_eq!(under, before());
        assert!((alpha - servers_from(nova_shell_live::wallpaper::CHANGE, 100, 0)).abs() < 1e-4, "{alpha}");
        assert!(w.next(Runs::default(), t0).is_some(), "a frame each refresh while it dissolves");
    }

    #[test]
    fn with_less_motion_it_goes_on_on_the_short_dissolve() {
        let t0 = Instant::now();
        let mut w = LocalWall::new(t0);
        w.motion(false);
        w.wall(changed_ago(3, Some(before()), 60), t0);
        let (_, alpha) = w.dissolve(t0).expect("60 ms into 120");
        assert!((alpha - servers_from(Fade::DISSOLVE, 60, 0)).abs() < 1e-4, "{alpha}, the server's {}", servers_from(Fade::DISSOLVE, 60, 0));
        assert_eq!(w.dissolve(t0 + ms(60)), None, "in at 120 ms");
    }

    #[test]
    fn a_new_session_forgets_the_last_ones_change() {
        let t0 = Instant::now();
        let start = t0 + Duration::from_secs(1);
        let mut w = LocalWall::new(t0);
        w.wall(changed(1, None), t0);
        // Another server (or this one started again) on the same number,
        // 100 ms into a change of its own.
        w.new_session();
        w.wall(changed_ago(1, Some(before()), 100), start);
        let (_, alpha) = w.dissolve(start).expect("the new session's change dissolves, though its number is the last one's");
        assert!((alpha - servers_from(nova_shell_live::wallpaper::CHANGE, 100, 0)).abs() < 1e-4, "{alpha}");
    }

    #[test]
    fn a_change_without_the_look_before_it_is_there_at_once() {
        let t0 = Instant::now();
        let start = t0 + Duration::from_secs(1);
        let mut w = LocalWall::new(t0);
        w.wall(changed(0, None), t0);
        w.wall(changed(1, None), start);
        assert_eq!(w.dissolve(start), None, "nothing to dissolve from: the new one at once");
        assert_eq!(w.next(Runs::default(), start), None, "and no frame is wanted for it");
    }

    #[test]
    fn a_frame_is_wanted_each_refresh_while_it_dissolves_even_with_the_user_away() {
        let t0 = Instant::now();
        // The user has been away for longer than REST: the wallpaper's own clock rests.
        let start = t0 + REST + Duration::from_secs(1);
        let mut w = told(t0, start);
        let runs = Runs::default();
        for n in [0, 100, 225, 440] {
            let at = start + ms(n);
            w.wall(changed(1, Some(before())), at);
            let next = w.next(runs, at);
            assert!(next.is_some_and(|t| t <= at + nova_shell_live::FRAME), "at {n} ms: the next frame by the next refresh, not {next:?}");
        }
        assert_eq!(w.next(runs, start + ms(450)), None, "once in, nothing wakes for it");
    }

    #[test]
    fn this_client_asks_to_dissolve_the_wallpaper_itself() {
        // The server leaves the dissolve to a client that asks for it (`Draws::wall_change`).
        const { assert!(nova_remote_protocol::scene::local::Draws::ALL.wall_change, "Draws::ALL.wall_change: this client dissolves a new wallpaper itself") };
    }

    // T51b(2): a change told late (`ago_ms` after it was made on the
    // server) in the middle of the one before it: what showed under it is
    // held as it was when the server made the change, at now − ago_ms, not
    // as it is when the frame comes (it would be higher by the delay).

    #[test]
    fn t51b_a_change_told_late_holds_what_showed_when_the_server_made_it() {
        let t0 = Instant::now();
        let start = t0 + Duration::from_secs(1);
        let mut w = told(t0, start);
        let (a, b) = (before(), wall(Runs::default()).look);
        let c = WallpaperLook::new(WallStyle::Satin, Color::hex(0x204030), &[Color::hex(0x40a060); 3], true);
        // Change 2 comes 300 ms into change 1, made on the server 150 ms (motion) before.
        let came = start + ms(300);
        let made = came - nova_anim::clock::stretch(ms(150));
        let (_, then) = w.dissolve(made).expect("change 1 dissolving when the server made change 2");
        let (_, at_came) = w.dissolve(came).expect("and when its frame came");
        assert!(at_came - then > 0.05, "the numbers tell the two apart: {then} then, {at_came} when it came");
        w.wall(Wall { look: c, ..changed_ago(2, Some(b), 150) }, came);
        let (first, held) = w.under(came).expect("under B: A, as it showed at the change");
        assert_eq!(first, a);
        assert!((held - then).abs() < 1e-4, "B held at its opacity when the server made the change ({then}), not when the frame came ({at_came}): {held}");
        let (_, still) = w.under(came + ms(100)).expect("still under it");
        assert!((still - held).abs() < 1e-6, "and held still: {still}");
        let (_, alpha) = w.dissolve(came).expect("change 2 dissolving");
        assert!((alpha - servers_from(nova_shell_live::wallpaper::CHANGE, 150, 0)).abs() < 1e-4, "change 2 goes on from the server's 150 ms: {alpha}");
    }

    #[test]
    fn t51b_a_change_told_longer_ago_than_anything_here_does_not_break() {
        let t0 = Instant::now();
        let start = t0 + Duration::from_secs(1);
        for ago in [400, 5_000, u32::MAX] {
            let mut w = told(t0, start);
            let came = start + ms(300);
            w.wall(Wall { look: before(), ..changed_ago(2, Some(wall(Runs::default()).look), ago) }, came);
            if let Some((_, held)) = w.under(came) {
                assert!((0.0..=1.0).contains(&held), "ago {ago}: an opacity, {held}");
                assert!(held < 1e-4, "ago {ago}: made before change 1 began here, it held none of it yet: {held}");
            }
        }
    }
}
