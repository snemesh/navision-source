// SPDX-License-Identifier: FSL-1.1-ALv2
// Copyright (c) 2026 Sergey Nemesh <snemesh@gmail.com>
//! Windows flying into their dock icon and back out of it, with nothing of
//! the compositor in it: how far along the way each is, on a spring
//! ([`Role::MINIMIZE`] in, [`Role::RESTORE`] out), and how a share of the
//! way looks ([`Scale`], macOS's «Масштаб», fading over the last 40 %).
//! What flies is the caller's: `P` is the picture, [`Placed`] says where
//! it stands. The compositor flies it with its own drawing of the window
//! (`nova-comp/src/windows/minimize`); a Remote Navision client flies the
//! same with the window's texture, on its own clock.
//!
//! A window turned back on its way (minimized and at once shown again)
//! goes on from where it is drawn at the speed it had. With less motion
//! the picture dissolves where the window is, as macOS's «Reduce motion»
//! does.

use nova_anim::{Animated, RectF, Role, Tween};
use nova_core::WindowId;
use std::time::Instant;

/// Into the dock (minimizing) or out of it (shown again).
#[derive(Debug, Clone, Copy, PartialEq, Eq)]
pub enum Way {
    ToDock,
    FromDock,
}

impl Way {
    /// The spring it flies on.
    pub fn role(self) -> Role {
        match self {
            Way::ToDock => Role::MINIMIZE,
            Way::FromDock => Role::RESTORE,
        }
    }

    /// Where on the way it goes: 1 in the icon, 0 on its place.
    pub fn end(self) -> f32 {
        match self {
            Way::ToDock => 1.0,
            Way::FromDock => 0.0,
        }
    }
}

/// Where the flying picture is drawn, in the shared logical space, and how opaque.
#[derive(Debug, Clone, Copy, PartialEq)]
pub struct Pose {
    pub rect: RectF,
    pub alpha: f32,
}

/// A way of drawing a window between its place and its dock icon.
/// Another effect (macOS's «Джинн», the picture poured through a bent
/// mesh) is another adapter, with a pose that carries its mesh.
pub trait Effect {
    /// The pose `p` of the way along (0 at the window's place `window`, 1
    /// in the icon `icon`; a spring may take it a little past either end).
    /// The same `p` is the same pose whichever way it flies, so a window
    /// turned back on its way goes on from where it is drawn.
    fn pose(&self, window: RectF, icon: RectF, p: f32) -> Pose;
}

/// macOS's «Масштаб»: straight onto the icon, keeping its shape, fading
/// as it gets there.
#[derive(Debug, Clone, Copy, Default)]
pub struct Scale;

/// It shows whole until this share of the way, then fades into the icon.
const FADE_FROM: f32 = 0.6;

impl Effect for Scale {
    fn pose(&self, window: RectF, icon: RectF, p: f32) -> Pose {
        let p = p.clamp(0.0, 1.0);
        let small = shrunk(window, icon);
        let lerp = |a: f32, b: f32| a + (b - a) * p;
        let rect = RectF::new(lerp(window.x, small.x), lerp(window.y, small.y), lerp(window.w, small.w), lerp(window.h, small.h));
        Pose { rect, alpha: 1.0 - smoothstep(FADE_FROM, 1.0, p) }
    }
}

/// `window` scaled to fit inside `icon`, centred on it.
pub fn shrunk(window: RectF, icon: RectF) -> RectF {
    let s = (icon.w / window.w.max(1.0)).min(icon.h / window.h.max(1.0));
    let (w, h) = (window.w * s, window.h * s);
    RectF::new(icon.x + (icon.w - w) / 2.0, icon.y + (icon.h - h) / 2.0, w, h)
}

fn smoothstep(a: f32, b: f32, x: f32) -> f32 {
    let t = ((x - a) / (b - a)).clamp(0.0, 1.0);
    t * t * (3.0 - 2.0 * t)
}

/// A picture that flies: where it stands on the desktop, shadow included.
pub trait Placed {
    fn place(&self) -> RectF;
}

/// One window on its way.
#[derive(Debug, Clone)]
pub struct Flight<P> {
    pub id: WindowId,
    pub way: Way,
    /// The window as it is drawn alone, with its frame and shadow.
    pub picture: P,
    /// Tells this flight's picture from the next one's of the same window.
    pub key: u64,
    icon: RectF,
    /// How far along: 0 on its place, 1 in the icon.
    along: Animated,
    /// With less motion: its opacity dissolving where it is, instead.
    dissolve: Option<Tween>,
}

impl<P> Flight<P> {
    fn arrived(&self) -> bool {
        self.dissolve.as_ref().map_or_else(|| self.along.is_settled(), Tween::is_settled)
    }

    fn step(&mut self, dt: f32) {
        self.along.step(dt);
        if let Some(t) = &mut self.dissolve {
            t.step(dt);
        }
    }
}

/// The windows flying now, the latest last (drawn on top), and how they look.
pub struct Flights<P> {
    list: Vec<Flight<P>>,
    next: u64,
    effect: Box<dyn Effect>,
    /// When they were last moved; none while nothing flies.
    stepped: Option<Instant>,
}

impl<P> Default for Flights<P> {
    fn default() -> Self {
        Self { list: Vec::new(), next: 0, effect: Box::new(Scale), stepped: None }
    }
}

impl<P: std::fmt::Debug> std::fmt::Debug for Flights<P> {
    fn fmt(&self, f: &mut std::fmt::Formatter<'_>) -> std::fmt::Result {
        f.debug_struct("Flights").field("list", &self.list).finish_non_exhaustive()
    }
}

impl<P: Placed> Flights<P> {
    /// `id` sets off now with `picture`, to or from the dock icon at
    /// `icon`. One already on its way turns round from where it is, at
    /// the speed it has; `motion` off, it dissolves in place instead.
    pub fn launch(&mut self, id: WindowId, way: Way, picture: P, icon: RectF, now: Instant, motion: bool) {
        self.advance(now);
        let was = self.list.iter().position(|f| f.id == id).map(|i| self.list.remove(i));
        self.next += 1;
        let role = way.role();
        // From where the flight before it is, or from the other end.
        let along = was.filter(|w| w.dissolve.is_none()).map_or_else(|| Animated::new(1.0 - way.end(), role.spring), |w| w.along);
        let mut f = Flight { id, way, picture, key: self.next, icon, along, dissolve: None };
        // At rest within half a pixel of the longest way it goes.
        let (w, i) = (f.picture.place(), icon);
        let px = ((w.x - i.x).powi(2) + (w.y - i.y).powi(2)).sqrt().max(w.w).max(w.h);
        f.along = f.along.with_rest(0.5 / px.max(1.0));
        if motion {
            role.go(&mut f.along, way.end(), true);
        } else {
            let mut alpha = Tween::new(if way == Way::ToDock { 1.0 } else { 0.0 });
            role.fade_to(&mut alpha, 1.0 - way.end(), false);
            f.dissolve = Some(alpha);
        }
        self.list.push(f);
        self.stepped.get_or_insert(now);
    }

    /// How `f` is drawn now.
    pub fn pose(&self, f: &Flight<P>) -> Pose {
        match &f.dissolve {
            Some(alpha) => Pose { rect: f.picture.place(), alpha: alpha.value() },
            None => self.effect.pose(f.picture.place(), f.icon, f.along.value()),
        }
    }

    /// Whether `id` is on screen as its flying picture only: coming out of
    /// the dock, it shows where it lands once it is there.
    pub fn hides(&self, id: WindowId) -> bool {
        self.list.iter().any(|f| f.id == id && f.way == Way::FromDock)
    }

    /// Whether the picture `key` still flies.
    pub fn flying(&self, key: u64) -> bool {
        self.list.iter().any(|f| f.key == key)
    }

    /// The flights, bottom to top.
    pub fn iter(&self) -> impl DoubleEndedIterator<Item = &Flight<P>> {
        self.list.iter()
    }

    /// Move every flight to `now`; those that arrived end. Whether any is
    /// still on its way.
    pub fn tick(&mut self, now: Instant) -> bool {
        self.advance(now);
        self.list.retain(|f| !f.arrived());
        if self.list.is_empty() {
            self.stepped = None;
        }
        !self.list.is_empty()
    }

    fn advance(&mut self, now: Instant) {
        let Some(last) = self.stepped else { return };
        let dt = nova_anim::clock::between(last, now);
        for f in &mut self.list {
            f.step(dt);
        }
        self.stepped = Some(now);
    }
}

#[cfg(test)]
mod tests {
    //! The same flight as the compositor's, frame for frame: the numbers
    //! are the compositor's own before T22
    //! (`nova-comp/src/windows/minimize/mod.rs`, `flight_poses_unchanged`).

    use super::*;
    use std::time::Duration;

    const WINDOW: RectF = RectF { x: 400.0, y: 200.0, w: 800.0, h: 600.0 };
    const ICON: RectF = RectF { x: 900.0, y: 1010.0, w: 56.0, h: 56.0 };

    /// Nothing of the compositor's: a name and a place, not even `Clone`.
    struct Tex {
        name: &'static str,
        at: RectF,
    }

    impl Placed for Tex {
        fn place(&self) -> RectF {
            self.at
        }
    }

    fn tex(name: &'static str) -> Tex {
        Tex { name, at: WINDOW }
    }

    fn ms(t0: Instant, n: u64) -> Instant {
        t0 + Duration::from_millis(n)
    }

    /// A pose on frame `ms`: x, y, w, h, alpha.
    type At = (u64, [f32; 5]);

    /// Window 1 set off as `legs` say (at that many ms, that way), a
    /// frame every 16 ms: its pose on each frame while it flies.
    fn fly(legs: &[(u64, Way)], motion: bool) -> Vec<At> {
        let t0 = Instant::now();
        let mut f = Flights::default();
        let mut out = Vec::new();
        let mut n = 0;
        loop {
            let now = ms(t0, n);
            for (_, way) in legs.iter().filter(|(at, _)| *at == n) {
                f.launch(WindowId(1), *way, tex("w"), ICON, now, motion);
            }
            if n > 0 && !f.tick(now) {
                return out;
            }
            let p = f.pose(f.iter().next().expect("one flight"));
            out.push((n, [p.rect.x, p.rect.y, p.rect.w, p.rect.h, p.alpha]));
            n += 16;
            assert!(n < 3000, "it never lands");
        }
    }

    /// `got` flew `frames` frames and was drawn as `want` on each of its frames.
    fn unchanged(name: &str, got: &[At], frames: usize, want: &[At]) {
        assert_eq!(got.len(), frames, "{name}: it lands on another frame than the compositor's");
        for (ms, was) in want {
            let (_, p) = got.iter().find(|(n, _)| n == ms).unwrap_or_else(|| panic!("{name}: no frame at {ms} ms"));
            assert!(p.iter().zip(was).all(|(a, b)| (a - b).abs() < 1e-3), "{name} at {ms} ms: {p:?}, the compositor's {was:?}");
        }
    }

    #[test]
    fn it_flies_as_the_compositor_does() {
        let to = fly(&[(0, Way::ToDock)], true);
        unchanged("into the dock", &to, 40, &[
            (0, [400.0, 200.0, 800.0, 600.0, 1.0]),
            (160, [787.26514, 832.7913, 223.74939, 167.81207, 0.5949949]),
            (320, [886.29065, 994.599, 76.399475, 57.29956, 0.013451695]),
            (624, [899.78735, 1016.6525, 56.316467, 42.237366, 3.3974648e-6]),
        ]);
        let from = fly(&[(0, Way::FromDock)], true);
        unchanged("out of the dock", &from, 35, &[
            (0, [900.0, 1017.0, 56.0, 42.0, 0.0]),
            (160, [474.88458, 322.3614, 688.5718, 516.42883, 1.0]),
            (272, [412.8239, 220.95427, 780.918, 585.68854, 1.0]),
            (544, [400.15854, 200.25905, 799.7641, 599.82306, 1.0]),
        ]);
        let turned = fly(&[(0, Way::ToDock), (128, Way::FromDock)], true);
        unchanged("turned back at 128 ms", &turned, 42, &[
            (0, [400.0, 200.0, 800.0, 600.0, 1.0]),
            (160, [705.67566, 699.47406, 345.15457, 258.86594, 0.9976297]),
            (336, [428.07904, 245.88116, 758.2184, 568.66376, 1.0]),
            (656, [400.16333, 200.26688, 799.75696, 599.81775, 1.0]),
        ]);
        let dissolved = fly(&[(0, Way::ToDock)], false);
        unchanged("with less motion", &dissolved, 8, &[
            (0, [400.0, 200.0, 800.0, 600.0, 1.0]),
            (64, [400.0, 200.0, 800.0, 600.0, 0.16642892]),
            (112, [400.0, 200.0, 800.0, 600.0, 0.0024715066]),
        ]);
    }

    #[test]
    fn in_on_minimize_s_spring_out_on_restore_s() {
        assert_eq!((Way::ToDock.role(), Way::ToDock.end()), (Role::MINIMIZE, 1.0));
        assert_eq!((Way::FromDock.role(), Way::FromDock.end()), (Role::RESTORE, 0.0));
    }

    #[test]
    fn scale_shrinks_onto_the_icon_keeping_its_shape_and_fades_over_the_last_40_percent() {
        let small = RectF::new(900.0, 1017.0, 56.0, 42.0);
        assert_eq!(shrunk(WINDOW, ICON), small, "fitted in the icon, centred on it");
        assert_eq!(Scale.pose(WINDOW, ICON, 0.0), Pose { rect: WINDOW, alpha: 1.0 });
        assert_eq!(Scale.pose(WINDOW, ICON, 1.0), Pose { rect: small, alpha: 0.0 });
        assert_eq!(Scale.pose(WINDOW, ICON, 0.6).alpha, 1.0, "whole up to 60 % of the way");
        assert!((Scale.pose(WINDOW, ICON, 0.8).alpha - 0.5).abs() < 1e-6, "half gone half way through the fade");
        assert!(Scale.pose(WINDOW, ICON, 0.61).alpha < 1.0, "fading from 60 %");
        let mut last = 1.0;
        for i in 0..=100 {
            let p = Scale.pose(WINDOW, ICON, i as f32 / 100.0);
            assert!(p.alpha <= last && last - p.alpha < 0.05, "{i}: a step in the fade, {last} → {}", p.alpha);
            assert!(i > 60 || p.alpha == 1.0, "{i}: faded before 60 %");
            last = p.alpha;
        }
    }

    #[test]
    fn a_spring_past_either_end_draws_that_end() {
        assert_eq!(Scale.pose(WINDOW, ICON, 1.04), Scale.pose(WINDOW, ICON, 1.0));
        assert_eq!(Scale.pose(WINDOW, ICON, -0.03), Scale.pose(WINDOW, ICON, 0.0));
    }

    #[test]
    fn turned_back_on_its_way_it_goes_on_from_where_it_is_drawn() {
        let t0 = Instant::now();
        let mut f = Flights::default();
        f.launch(WindowId(1), Way::ToDock, tex("in"), ICON, t0, true);
        let first = f.iter().next().unwrap().key;
        for n in (16..=128).step_by(16) {
            f.tick(ms(t0, n));
        }
        let before = f.pose(f.iter().next().unwrap());
        f.launch(WindowId(1), Way::FromDock, tex("out"), ICON, ms(t0, 128), true);
        assert_eq!(f.iter().count(), 1, "one flight per window");
        let now = f.iter().next().unwrap();
        assert_eq!(f.pose(now), before, "no jump");
        assert_eq!(now.picture.name, "out", "the new picture flies");
        assert!(f.flying(now.key) && !f.flying(first), "a new key: the old picture can go");
        assert!(f.hides(WindowId(1)), "coming out: its place waits for it");
        f.tick(ms(t0, 132));
        assert!(f.pose(f.iter().next().unwrap()).rect.y > before.rect.y, "it still goes on into the dock a moment, slowing: no jump in speed");
    }

    #[test]
    fn the_picture_is_the_callers_and_only_one_coming_out_hides_its_window() {
        let t0 = Instant::now();
        let mut f = Flights::default();
        assert!(!f.tick(t0), "nothing flies: no frame asked");
        f.launch(WindowId(1), Way::ToDock, tex("one"), ICON, t0, true);
        f.launch(WindowId(2), Way::FromDock, tex("two"), ICON, t0, true);
        let names: Vec<_> = f.iter().map(|x| (x.id, x.way, x.picture.name)).collect();
        assert_eq!(names, [(WindowId(1), Way::ToDock, "one"), (WindowId(2), Way::FromDock, "two")], "the latest on top");
        assert!(!f.hides(WindowId(1)) && f.hides(WindowId(2)) && !f.hides(WindowId(3)));
        let keys: Vec<_> = f.iter().map(|x| x.key).collect();
        let mut n = 0;
        while f.tick(ms(t0, n)) {
            n += 16;
            assert!(n < 3000, "they never land");
        }
        assert_eq!(f.iter().count(), 0, "landed and let go");
        assert!(keys.iter().all(|k| !f.flying(*k)) && !f.hides(WindowId(2)));
        assert!(!f.tick(ms(t0, n + 16)), "at rest it asks for no frame");
    }

    #[test]
    fn out_of_the_dock_with_less_motion_it_dissolves_in_on_its_place() {
        let t0 = Instant::now();
        let mut f = Flights::default();
        f.launch(WindowId(1), Way::FromDock, tex("w"), ICON, t0, false);
        assert_eq!(f.pose(f.iter().next().unwrap()), Pose { rect: WINDOW, alpha: 0.0 });
        f.tick(ms(t0, 64));
        let p = f.pose(f.iter().next().unwrap());
        assert!(p.rect == WINDOW && p.alpha > 0.0 && p.alpha < 1.0, "{p:?}");
        assert!(!f.tick(ms(t0, 400)), "in by then");
    }

    #[test]
    fn a_window_with_no_size_or_on_its_icon_still_lands() {
        for at in [RectF::new(300.0, 300.0, 0.0, 0.0), ICON] {
            let t0 = Instant::now();
            let mut f = Flights::default();
            f.launch(WindowId(1), Way::ToDock, Tex { name: "odd", at }, ICON, t0, true);
            let mut n = 0;
            while f.tick(ms(t0, n)) {
                let p = f.pose(f.iter().next().unwrap());
                assert!([p.rect.x, p.rect.y, p.rect.w, p.rect.h, p.alpha].iter().all(|v| v.is_finite()), "{at:?} at {n} ms: {p:?}");
                n += 16;
                assert!(n < 3000, "{at:?}: it never lands");
            }
        }
    }

    #[test]
    fn a_clock_that_goes_back_moves_nothing() {
        let t0 = Instant::now();
        let mut f = Flights::default();
        f.launch(WindowId(1), Way::ToDock, tex("w"), ICON, ms(t0, 100), true);
        f.tick(ms(t0, 160));
        let at = f.pose(f.iter().next().unwrap());
        assert!(f.tick(ms(t0, 120)), "still on its way");
        assert_eq!(f.pose(f.iter().next().unwrap()), at, "an earlier time is no motion");
    }
}
