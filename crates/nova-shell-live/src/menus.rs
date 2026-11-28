// SPDX-License-Identifier: FSL-1.1-ALv2
// Copyright (c) 2026 Sergey Nemesh <snemesh@gmail.com>
//! The shell's menus and popovers coming in and going: one that opens
//! grows out of its top middle from 96 % on the popover's spring and fades
//! in ([`Role::POPOVER`]); one that closes fades out as the last scene drew
//! it, shrinking a little ([`Role::PANEL_CLOSE`]). With «Меньше движения»
//! both only dissolve. The shell draws them so ([`nova_shell_ui::Appear`]);
//! while nothing comes or goes a step is a look at two empty lists.
//!
//! NovaOS's compositor steps it after each dispatch (`chrome/menus.rs`),
//! a Remote Navision client that draws the menus itself on its own frames.

use nova_anim::{Animated, Role, Tween};
use nova_shell_ui::{Appear, Leaving, MenuKind};
use std::time::Instant;

/// The size a menu grows from and shrinks to, against its own.
const SMALL: f32 = 0.96;

/// One coming in or going: its size and opacity.
#[derive(Debug)]
struct Way {
    scale: Animated,
    alpha: Tween,
}

impl Way {
    fn pose(&self) -> Appear {
        Appear { alpha: self.alpha.value().clamp(0.0, 1.0), scale: self.scale.value() }
    }

    fn step(&mut self, dt: f32) -> bool {
        self.scale.step(dt) | self.alpha.step(dt)
    }

    fn settled(&self) -> bool {
        self.scale.is_settled() && self.alpha.is_settled()
    }
}

/// The menus coming in and going, by the output (or screen) `O` each that
/// closed was drawn on.
#[derive(Debug)]
pub struct Menus<O> {
    /// The kinds open after the last step.
    open: Vec<MenuKind>,
    /// Those coming in.
    coming: Vec<(MenuKind, Way)>,
    /// Those that closed, as last drawn on their output, going.
    going: Vec<(MenuKind, O, Leaving, Way)>,
    /// The poses of those coming in, for the scene.
    poses: Vec<(MenuKind, Appear)>,
    /// The time of the last step that moved; none at rest.
    last: Option<Instant>,
}

impl<O> Default for Menus<O> {
    fn default() -> Self {
        Self { open: Vec::new(), coming: Vec::new(), going: Vec::new(), poses: Vec::new(), last: None }
    }
}

impl<O: Copy + PartialEq> Menus<O> {
    /// `now_open` are the kinds open at `now`; `drawn` finds where the last
    /// scene drew one that closed. True while one moves; with nothing
    /// opened or closed and nothing moving, it costs nothing.
    pub fn step(&mut self, now_open: &[MenuKind], drawn: impl Fn(MenuKind) -> Option<(O, Leaving)>, now: Instant, motion: bool) -> bool {
        if now_open == self.open && self.still() {
            self.last = None;
            return false;
        }
        let dt = nova_anim::clock::since(self.last, now);
        self.last = Some(now);
        self.advance(now_open, drawn, dt, motion)
    }

    /// The same by `dt` seconds.
    fn advance(&mut self, now_open: &[MenuKind], drawn: impl Fn(MenuKind) -> Option<(O, Leaving)>, dt: f32, motion: bool) -> bool {
        for &kind in now_open.iter().filter(|k| !self.open.contains(k)) {
            // Opened again on its way out: from where it is, at its speed.
            let way = match self.going.iter().position(|g| g.0 == kind) {
                Some(i) => self.going.remove(i).3,
                None => Way { scale: Animated::new(SMALL, Role::POPOVER.spring), alpha: Tween::new(0.0) },
            };
            let mut way = way;
            Role::POPOVER.go(&mut way.scale, 1.0, motion);
            Role::POPOVER.fade_to(&mut way.alpha, 1.0, motion);
            self.coming.retain(|c| c.0 != kind);
            self.coming.push((kind, way));
        }
        for &kind in self.open.iter().filter(|k| !now_open.contains(k)) {
            let way = self.coming.iter().position(|c| c.0 == kind).map(|i| self.coming.remove(i).1);
            let Some((output, leaving)) = drawn(kind) else { continue };
            let mut way = way.unwrap_or(Way { scale: Animated::new(1.0, Role::PANEL_CLOSE.spring), alpha: Tween::new(1.0) });
            Role::PANEL_CLOSE.go(&mut way.scale, SMALL, motion);
            Role::PANEL_CLOSE.fade_to(&mut way.alpha, 0.0, motion);
            self.going.push((kind, output, leaving, way));
        }
        self.open = now_open.to_vec();
        let mut moving = false;
        for (_, way) in &mut self.coming {
            moving |= way.step(dt);
        }
        for (.., way) in &mut self.going {
            moving |= way.step(dt);
        }
        self.coming.retain(|(_, w)| !w.settled());
        self.going.retain(|(.., w)| !(w.settled() || w.alpha.value() <= 0.0));
        self.poses = self.coming.iter().map(|(k, w)| (*k, w.pose())).collect();
        for (.., leaving, way) in &mut self.going {
            leaving.pose = way.pose();
        }
        moving
    }

    /// Nothing comes or goes.
    pub fn still(&self) -> bool {
        self.coming.is_empty() && self.going.is_empty()
    }

    /// The kinds open after the last step.
    pub fn open(&self) -> &[MenuKind] {
        &self.open
    }

    /// How the open menus are drawn now; one not here is at rest.
    pub fn poses(&self) -> &[(MenuKind, Appear)] {
        &self.poses
    }

    /// The menus that closed on `output`, going.
    pub fn leaving(&self, output: O) -> Vec<Leaving> {
        self.going.iter().filter(|g| g.1 == output).map(|g| g.2.clone()).collect()
    }

    /// What is open is taken as it is, at rest: nothing comes or goes
    /// (another draws the menus, a Remote Navision client).
    pub fn rest(&mut self, now_open: &[MenuKind]) {
        if now_open != self.open || !self.still() {
            *self = Self { open: now_open.to_vec(), ..Self::default() };
        }
    }
}

#[cfg(test)]
mod tests {
    use super::*;
    use nova_paint::Prim;

    /// An output, as the compositor names them.
    type O = u32;

    const O: O = 1;

    fn shown(_: MenuKind) -> Option<(O, Leaving)> {
        Some((O, Leaving { prims: vec![Prim::Opacity(1.0)], origin: (10.0, 10.0), pose: Appear::REST }))
    }

    fn run(m: &mut Menus<O>, open: &[MenuKind], secs: f32) -> bool {
        let mut moving = m.advance(open, shown, 0.0, true);
        for _ in 0..(secs * 120.0) as usize {
            moving = m.advance(open, shown, 1.0 / 120.0, true);
        }
        moving
    }

    #[test]
    fn a_menu_that_opens_grows_and_fades_in_then_rests() {
        let mut m = Menus::<O>::default();
        m.advance(&[MenuKind::Pop], shown, 0.0, true);
        assert_eq!(m.poses(), [(MenuKind::Pop, Appear { alpha: 0.0, scale: SMALL })], "the first frame: not seen yet, small");
        run(&mut m, &[MenuKind::Pop], 0.08);
        let (_, p) = m.poses()[0];
        assert!(p.alpha > 0.2 && p.alpha < 1.0 && p.scale > SMALL && p.scale < 1.01, "{p:?}");
        assert!(!run(&mut m, &[MenuKind::Pop], 1.0), "it rests");
        assert!(m.poses().is_empty() && m.still(), "at rest: drawn as laid out");
    }

    #[test]
    fn a_menu_that_closes_fades_out_as_it_was_drawn_and_is_let_go() {
        let mut m = Menus::<O>::default();
        run(&mut m, &[MenuKind::Window], 1.0);
        m.advance(&[], shown, 0.0, true);
        assert_eq!(m.leaving(O).len(), 1, "drawn again where it was");
        assert!(m.leaving(2).is_empty(), "only on its output");
        run(&mut m, &[], 0.08);
        let p = m.leaving(O)[0].pose;
        assert!(p.alpha < 1.0 && p.alpha > 0.0 && p.scale < 1.0, "{p:?}");
        assert!(!run(&mut m, &[], 1.0) && m.leaving(O).is_empty() && m.still(), "gone and let go");
    }

    #[test]
    fn opened_again_on_its_way_out_it_comes_back_from_where_it_is() {
        let mut m = Menus::<O>::default();
        run(&mut m, &[MenuKind::Pop], 1.0);
        m.advance(&[], shown, 0.0, true);
        run(&mut m, &[], 0.06);
        let was = m.leaving(O)[0].pose;
        m.advance(&[MenuKind::Pop], shown, 1.0 / 120.0, true);
        assert!(m.leaving(O).is_empty());
        let (_, now) = m.poses()[0];
        assert!((now.alpha - was.alpha).abs() < 0.15, "no jump to nothing: {was:?} → {now:?}");
    }

    #[test]
    fn with_less_motion_it_only_dissolves() {
        let mut m = Menus::<O>::default();
        m.advance(&[MenuKind::Tray], shown, 0.0, false);
        let (_, p) = m.poses()[0];
        assert_eq!(p.scale, 1.0, "no growing");
        m.advance(&[MenuKind::Tray], shown, 0.06, false);
        assert!(m.poses()[0].1.alpha > 0.0 && m.poses()[0].1.alpha < 1.0);
    }

    #[test]
    fn nothing_open_and_nothing_moving_costs_nothing() {
        let mut m = Menus::<O>::default();
        assert!(!m.advance(&[], shown, 0.0, true) && m.still());
        let now = Instant::now();
        assert!(m.step(&[MenuKind::Pop], shown, now, true), "opened: it moves");
        assert!(m.step(&[MenuKind::Pop], shown, now + std::time::Duration::from_secs(2), true) || m.still());
        let later = now + std::time::Duration::from_secs(3);
        assert!(!m.step(&[MenuKind::Pop], shown, later, true) && m.last.is_none(), "at rest the clock is let go");
    }

    #[test]
    fn at_rest_by_request_nothing_comes_or_goes() {
        let mut m = Menus::<O>::default();
        m.rest(&[MenuKind::Power]);
        assert!(m.still() && m.poses().is_empty() && m.open() == [MenuKind::Power]);
        assert!(!m.step(&[MenuKind::Power], shown, Instant::now(), true), "taken as open already");
    }
}
