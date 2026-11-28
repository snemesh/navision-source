// SPDX-License-Identifier: FSL-1.1-ALv2
// Copyright (c) 2026 Sergey Nemesh <snemesh@gmail.com>
//! The wallpaper the user chose (Settings → Обои, `nova-ctl wallpaper`):
//! kept in `settings.json` and given to the theme, whose palettes the
//! desktop and the glass over it are drawn from. A new one dissolves in
//! over the one before it on the frame clock, as the kit's «Смена обоев»;
//! the glass takes its tint at once.

use crate::frame::clock::Redraw;
use crate::{chrome::ambient::View, frame::clock::Motion};
use nova_anim::Tween;
use std::time::Instant;

/// How this shows on a Remote Navision client ([`crate::backend::remote::registry`]):
/// a client that asks for `wall_change` dissolves a new wallpaper itself,
/// from `Wall.change` and `Wall.before`, on the same numbers
/// ([`nova_shell_live::wallpaper`]).
pub(crate) const ON_CLIENT: crate::backend::remote::registry::OnClient = crate::backend::remote::registry::OnClient::Shared { flag: "wall_change" };

/// How far the chosen wallpaper has dissolved in over what showed before
/// it. The painter keeps that under it ([`nova_render::Painter::wallpaper`]).
#[derive(Debug, Clone, Copy)]
pub struct Dissolve {
    /// The chosen one's opacity, 1 at rest.
    way: Tween,
    stepped: Option<Instant>,
    /// Which change this is: one more per change, 0 before the first.
    change: u64,
    /// The look that showed when the change began ([`Self::over`]).
    before: Option<nova_paint::WallpaperLook>,
    /// When the change began, if it dissolves.
    began: Option<Instant>,
}

impl Default for Dissolve {
    fn default() -> Self {
        Self { way: Tween::new(1.0), stepped: None, change: 0, before: None, began: None }
    }
}

impl Dissolve {
    /// The chosen wallpaper's opacity over the one before it.
    pub fn alpha(&self) -> f32 {
        self.way.value()
    }

    /// A new wallpaper, from none of it on: a change on its way starts
    /// again from what shows now. Not `seen` by anyone: all of it at once;
    /// with less motion (`motion` off) the short dissolve every role has.
    pub fn start(&mut self, now: Instant, seen: bool, motion: bool) {
        self.way = Tween::new(0.0);
        self.change += 1;
        self.before = None;
        if seen {
            nova_shell_live::wallpaper::fade(motion).run(&mut self.way, 1.0);
            self.stepped = Some(now);
            self.began = Some(now);
        } else {
            self.way.snap(1.0);
            self.stepped = None;
            self.began = None;
        }
    }

    /// The look that showed when the change just started began (told
    /// right after [`Self::start`]).
    pub fn over(&mut self, before: nova_paint::WallpaperLook) {
        self.before = Some(before);
    }

    /// What a client that dissolves a new wallpaper itself is told at
    /// `now` (`Wall.change`, `Wall.before`, `Wall.ago_ms`): the change's
    /// number, one more per change, and while it dissolves the look before
    /// it and how long ago (motion time) it began.
    pub fn told(&self, now: Instant) -> (u64, Option<(nova_paint::WallpaperLook, std::time::Duration)>) {
        let dissolving = self.before.zip(self.began).filter(|_| self.alpha() < 1.0);
        (self.change, dissolving.map(|(look, began)| (look, nova_anim::clock::ago(began, now))))
    }

    /// Move to `now`. Returns whether it still moves.
    pub fn tick(&mut self, now: Instant) -> bool {
        let dt = nova_anim::clock::since(self.stepped, now);
        self.stepped = Some(now);
        let moving = self.way.step(dt);
        if !moving {
            self.stepped = None;
        }
        moving
    }
}

impl crate::state::NovaState {
    /// Show the wallpaper `id` from now on: one the tokens do not have
    /// shows the first of them, and that is what is kept. It dissolves in
    /// where someone can see it, with the waves' motion on.
    pub fn set_wallpaper(&mut self, id: &str) {
        let before = self.wallpaper_look();
        // The tokens' theme too: the user's look is drawn from it anew.
        self.shell.base_mut().choose_wallpaper(id);
        let theme = self.shell.theme_mut();
        let i = theme.choose_wallpaper(id);
        let id = theme.wallpapers[i].id.clone();
        if id == self.settings.wallpaper() {
            return;
        }
        tracing::info!(wallpaper = %id, "wallpaper changed");
        self.settings.set_wallpaper(id);
        self.settings.save();
        let seen = self.wallpaper_seen();
        let dissolve = self.shell.dissolve_mut();
        dissolve.start(Instant::now(), seen, self.settings.motion());
        dissolve.over(before);
        self.frame.redraw(Redraw::Look);
    }

    /// The desktop's wallpaper as it looks now: the chosen one's, in the
    /// palette's colors as the look styled them.
    pub(crate) fn wallpaper_look(&self) -> nova_paint::WallpaperLook {
        let (theme, mode) = (self.shell.theme(), self.shell.mode());
        let palette = theme.palette(mode);
        nova_paint::WallpaperLook::new(theme.chosen_wallpaper().style, palette.wallpaper_base, &palette.wallpaper, mode == nova_theme::Mode::Dark)
    }

    /// After dispatch: a new wallpaper dissolves on to `now`, with a frame
    /// per vblank while it does and none once it is in.
    pub fn wallpaper_tick(&mut self, now: Instant) {
        let moving = self.shell.dissolve_mut().tick(now);
        self.frame.animate(Motion::Wallpaper, moving);
    }

    /// Some output shows some of the wallpaper.
    fn wallpaper_seen(&self) -> bool {
        !self.lock.hides_desktop() && self.session.active() && self.wallpaper_views().iter().any(|(_, v)| *v != View::Hidden)
    }
}

#[cfg(test)]
mod tests {
    use super::*;
    use std::time::Duration;

    fn at(start: Instant, ms: u64) -> Instant {
        start + Duration::from_millis(ms)
    }

    #[test]
    fn it_dissolves_in_450_ms_along_the_kits_curve_and_rests() {
        let t0 = Instant::now();
        let mut d = Dissolve::default();
        assert_eq!(d.alpha(), 1.0, "at rest the chosen one is all there is");
        assert!(!d.tick(t0), "nothing moves at rest");
        d.start(t0, true, true);
        assert_eq!(d.alpha(), 0.0, "a new one starts unseen");
        assert!(d.tick(at(t0, 0)));
        assert!(d.tick(at(t0, 225)));
        assert!((d.alpha() - 0.5).abs() < 1e-3, "the curve is symmetric: half way at half time ({})", d.alpha());
        assert!(d.tick(at(t0, 100 + 225)) && d.alpha() > 0.5 && d.alpha() < 1.0);
        assert!(!d.tick(at(t0, 450)), "in at 450 ms");
        assert_eq!(d.alpha(), 1.0);
        assert!(!d.tick(at(t0, 2000)), "and nothing wakes after");
    }

    #[test]
    fn a_change_on_its_way_starts_again() {
        let t0 = Instant::now();
        let mut d = Dissolve::default();
        d.start(t0, true, true);
        d.tick(t0);
        d.tick(at(t0, 300));
        assert!(d.alpha() > 0.5);
        // The painter keeps what shows now under the third one.
        d.start(at(t0, 300), true, true);
        assert_eq!(d.alpha(), 0.0);
        d.tick(at(t0, 300));
        assert!(d.tick(at(t0, 700)), "its own 450 ms");
        assert!(!d.tick(at(t0, 750)));
        assert_eq!(d.alpha(), 1.0);
    }

    #[test]
    fn unseen_it_is_there_at_once_and_with_less_motion_it_dissolves_quickly() {
        let t0 = Instant::now();
        let mut d = Dissolve::default();
        d.start(t0, false, true);
        assert_eq!(d.alpha(), 1.0);
        assert!(!d.tick(t0));
        d.start(t0, true, false);
        assert!(d.tick(at(t0, 60)) && d.alpha() > 0.0 && d.alpha() < 1.0);
        assert!(!d.tick(at(t0, 130)), "in 120 ms");
    }

    // T41: the dissolve's number is the shell's shared one, which Remote
    // Navision's client dissolves with too (`nova_shell_live::wallpaper`);
    // on this screen it looks as before.

    #[test]
    fn the_dissolve_takes_its_number_from_the_shared_crate() {
        let code = include_str!("wallpaper.rs").split("#[cfg(test)]").next().unwrap_or_default();
        assert!(!code.contains("const CHANGE") && !code.contains("secs: 0.45"), "the compositor keeps a «Смена обоев» of its own");
        assert!(code.contains("nova_shell_live::wallpaper"), "the dissolve runs on nova_shell_live::wallpaper::CHANGE");
    }

    #[test]
    fn it_dissolves_as_the_client_does() {
        let t0 = Instant::now();
        let mut d = Dissolve::default();
        d.start(t0, true, true);
        d.tick(t0);
        for ms in [0, 16, 100, 225, 300, 449, 450] {
            d.tick(at(t0, ms));
            let shared = nova_shell_live::wallpaper::alpha(Duration::from_millis(ms));
            assert!((d.alpha() - shared).abs() < 1e-4, "at {ms} ms: {}, the client's {shared}", d.alpha());
        }
    }

    #[test]
    fn a_new_wallpaper_dissolves_on_the_client_by_wall_change() {
        // A client that asks for `Draws::wall_change` dissolves the change
        // itself, from `Wall.change` and `Wall.before`.
        use crate::backend::remote::registry::OnClient;
        assert_eq!(ON_CLIENT, OnClient::Shared { flag: "wall_change" });
    }

    // T51: the server tells a client that dissolves the wallpaper itself
    // which change it is (one more per change), the look before it and
    // how long ago it began — the look only while its own dissolve runs,
    // so a client that comes later does not dissolve a change long done.

    fn look(base: u32) -> nova_paint::WallpaperLook {
        nova_paint::WallpaperLook::new(nova_theme::WallStyle::Satin, nova_theme::Color::hex(base), &[nova_theme::Color::hex(0x202040); 3], true)
    }

    #[test]
    fn wall_change_counts() {
        let t0 = Instant::now();
        let mut d = Dissolve::default();
        assert_eq!(d.told(t0), (0, None), "no change yet: 0, nothing to dissolve from");
        d.start(t0, true, true);
        d.over(look(0x101020));
        assert_eq!(d.told(t0).0, 1, "one more per change");
        d.tick(t0);
        d.tick(at(t0, 500));
        d.start(at(t0, 500), false, true);
        d.over(look(0x302010));
        assert_eq!(d.told(at(t0, 500)), (2, None), "unseen it is there at once: counted, nothing to dissolve from");
        d.start(at(t0, 600), true, true);
        d.over(look(0x405060));
        assert_eq!(d.told(at(t0, 600)).0, 3);
    }

    #[test]
    fn the_look_before_goes_only_while_it_dissolves_with_how_long_ago() {
        let t0 = Instant::now();
        let mut d = Dissolve::default();
        let before = look(0x101020);
        d.start(t0, true, true);
        d.over(before);
        assert_eq!(d.told(t0), (1, Some((before, Duration::ZERO))), "it starts now, from the look before it");
        d.tick(t0);
        d.tick(at(t0, 200));
        // No `NOVA_SLOW_MOTION` here: motion time is wall time.
        assert_eq!(d.told(at(t0, 200)), (1, Some((before, Duration::from_millis(200)))), "200 ms of motion into it");
        assert!(!d.tick(at(t0, 450)), "in at 450 ms");
        assert_eq!(d.told(at(t0, 450)), (1, None), "once in, nothing to dissolve from: a client that comes now shows it at once");
        assert_eq!(d.told(at(t0, 5000)), (1, None));
    }

    #[test]
    fn a_change_on_its_way_is_told_from_the_look_that_was_coming_in() {
        let t0 = Instant::now();
        let mut d = Dissolve::default();
        let (first, second) = (look(0x101020), look(0x302010));
        d.start(t0, true, true);
        d.over(first);
        d.tick(t0);
        d.tick(at(t0, 300));
        d.start(at(t0, 300), true, true);
        d.over(second);
        assert_eq!(d.told(at(t0, 300)), (2, Some((second, Duration::ZERO))), "the third one over the second, from now");
    }

    #[test]
    fn with_less_motion_the_look_before_goes_for_the_short_dissolve() {
        let t0 = Instant::now();
        let mut d = Dissolve::default();
        let before = look(0x101020);
        d.start(t0, true, false);
        d.over(before);
        d.tick(t0);
        d.tick(at(t0, 60));
        assert_eq!(d.told(at(t0, 60)), (1, Some((before, Duration::from_millis(60)))));
        assert!(!d.tick(at(t0, 130)));
        assert_eq!(d.told(at(t0, 130)), (1, None), "in at 120 ms");
    }
}
