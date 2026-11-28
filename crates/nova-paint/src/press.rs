// SPDX-License-Identifier: FSL-1.1-ALv2
// Copyright (c) 2026 Sergey Nemesh <snemesh@gmail.com>
//! Glass buttons held down, after the kit's «Нажатие»: a button lights up
//! from within where it is pressed and swells on a short spring, springs
//! back when let go or left, and acts when let go over it, as on macOS.
//! Pressing and letting go only set targets; the springs move to the time
//! of each frame ([`Presses::tick`]), and whoever draws asks for frames
//! only while one moves. Buttons are told apart by a key of the caller's:
//! the shell's actions, the screenshot panel's buttons, an app's actions.

use crate::Press;
use nova_anim::{Animated, Role, Tween};
use std::time::Instant;

/// Where a key press lights its button from: the middle (the kit's
/// keydown sets `--mx` and `--my` to 50 %).
pub const KEY_POINT: (f32, f32) = (0.5, 0.5);

/// One button's press: going in, held, or springing back.
#[derive(Debug, Clone)]
struct Glow<K> {
    key: K,
    /// Where the light comes from, as shares of the button.
    at: (f32, f32),
    /// `--prs`: in on [`Role::PRESS`], back on [`Role::RELEASE`].
    depth: Animated,
    /// `--glow`: up in 90 ms, down in 460, easing out (the kit's
    /// transitions; the roles' fades).
    light: Tween,
}

impl<K> Glow<K> {
    fn new(key: K, at: (f32, f32)) -> Self {
        Self { key, at, depth: Animated::new(0.0, Role::PRESS.spring), light: Tween::new(0.0) }
    }

    fn held(&self) -> bool {
        self.depth.target() == 1.0
    }

    /// In, and its light up. With less motion, at once: a press is the
    /// answer to the finger, not a transition, and macOS lights a pressed
    /// control at once too.
    fn press(&mut self, motion: bool) {
        self.set(Role::PRESS, 1.0, motion);
    }

    /// Back out, and its light down.
    fn release(&mut self, motion: bool) {
        self.set(Role::RELEASE, 0.0, motion);
    }

    fn set(&mut self, role: Role, to: f32, motion: bool) {
        role.go(&mut self.depth, to, motion);
        if motion {
            role.fade.run(&mut self.light, to);
        } else {
            self.light.snap(to);
        }
    }

    /// `true` while it still moves.
    fn step(&mut self, dt: f32) -> bool {
        // Not short-circuiting: both advance.
        self.depth.step(dt) | self.light.step(dt)
    }

    fn moving(&self) -> bool {
        !self.depth.is_settled() || !self.light.is_settled()
    }

    fn at_rest(&self) -> bool {
        !self.held() && !self.moving() && self.light.value() == 0.0
    }

    fn look(&self) -> Press {
        Press { depth: self.depth.value(), light: self.light.value(), at: self.at }
    }
}

/// The glass buttons pressed or springing back, and the one held down.
#[derive(Debug)]
pub struct Presses<K> {
    glows: Vec<Glow<K>>,
    held: Option<K>,
    /// When the springs were last moved; none while nothing moves.
    stepped: Option<Instant>,
}

impl<K> Default for Presses<K> {
    fn default() -> Self {
        Self { glows: Vec::new(), held: None, stepped: None }
    }
}

impl<K: Clone + PartialEq> Presses<K> {
    /// The button held down, which acts if let go over it.
    pub fn held(&self) -> Option<&K> {
        self.held.as_ref()
    }

    /// `key` pressed at `at` (shares of the button; [`KEY_POINT`] for a
    /// key of the keyboard): it goes in and lights up there. One button is
    /// held at a time: another held one lets go.
    pub fn press(&mut self, key: K, at: (f32, f32), now: Instant, motion: bool) {
        self.advance(now);
        if self.held.as_ref().is_some_and(|h| *h != key) {
            self.release(now, motion);
        }
        let glow = self.glow(&key, at);
        glow.at = at;
        glow.press(motion);
        self.held = Some(key);
    }

    /// The pointer moved while a button is held: on it at `at`, the light
    /// comes from there and a button left goes in again; off it (`None`),
    /// it springs back. Returns whether it looks different.
    pub fn over(&mut self, at: Option<(f32, f32)>, now: Instant, motion: bool) -> bool {
        self.advance(now);
        let Some(held) = self.held.clone() else { return false };
        let glow = match at {
            // Left long enough to come to rest and go: it goes in afresh.
            Some(at) => self.glow(&held, at),
            None => match self.glows.iter_mut().find(|g| g.key == held) {
                Some(glow) => glow,
                None => return false,
            },
        };
        match at {
            Some(at) => {
                let changed = glow.at != at || !glow.held();
                glow.at = at;
                if !glow.held() {
                    glow.press(motion);
                }
                changed
            }
            None if glow.held() => {
                glow.release(motion);
                true
            }
            None => false,
        }
    }

    /// The button let go: it springs back. Returns it, if one was held.
    pub fn release(&mut self, now: Instant, motion: bool) -> Option<K> {
        self.advance(now);
        let key = self.held.take()?;
        if let Some(glow) = self.glows.iter_mut().find(|g| g.key == key) {
            glow.release(motion);
        }
        Some(key)
    }

    /// Move every spring to `now`, and let go those back at rest and those
    /// whose button is not `shown` any more (a window closed by its own
    /// button): nothing animates unseen. Returns whether any still moves.
    pub fn tick(&mut self, now: Instant, shown: impl Fn(&K) -> bool) -> bool {
        self.advance(now);
        let held = &self.held;
        self.glows.retain(|g| !g.at_rest() && (held.as_ref() == Some(&g.key) || shown(&g.key)));
        let moving = self.glows.iter().any(Glow::moving);
        if !moving {
            self.stepped = None;
        }
        moving
    }

    /// How `key`'s button is pressed now; `None` when it is at rest.
    pub fn look(&self, key: &K) -> Option<Press> {
        self.glows.iter().find(|g| g.key == *key).map(Glow::look)
    }

    /// The presses to draw.
    pub fn view(&self) -> Vec<(K, Press)> {
        self.glows.iter().map(|g| (g.key.clone(), g.look())).collect()
    }

    /// The glow of `key`'s button, a new one lit at `at` if it has none.
    fn glow(&mut self, key: &K, at: (f32, f32)) -> &mut Glow<K> {
        let i = match self.glows.iter().position(|g| g.key == *key) {
            Some(i) => i,
            None => {
                self.glows.push(Glow::new(key.clone(), at));
                self.glows.len() - 1
            }
        };
        &mut self.glows[i]
    }

    /// Step the springs from when they were last moved to `now`; a new
    /// press starts its time from now.
    fn advance(&mut self, now: Instant) {
        let dt = nova_anim::clock::since(self.stepped, now);
        self.stepped = Some(now);
        for g in &mut self.glows {
            g.step(dt);
        }
    }
}

/// Where `pos` is on `rect`, as shares of its width and height (clamped
/// to it); the middle of an empty one.
pub fn share(rect: nova_anim::RectF, pos: (f32, f32)) -> (f32, f32) {
    if rect.w <= 0.0 || rect.h <= 0.0 {
        return KEY_POINT;
    }
    (((pos.0 - rect.x) / rect.w).clamp(0.0, 1.0), ((pos.1 - rect.y) / rect.h).clamp(0.0, 1.0))
}

#[cfg(test)]
mod tests {
    use super::*;
    use std::time::Duration;

    const CLOSE: &str = "close";

    fn ms(t0: Instant, ms: u64) -> Instant {
        t0 + Duration::from_millis(ms)
    }

    /// Frames at 60 Hz from `from` to `to` ms, every button shown; whether
    /// the last one still moved.
    fn frames(p: &mut Presses<&'static str>, t0: Instant, from: u64, to: u64) -> bool {
        let mut moving = false;
        for t in (from..=to).step_by(16) {
            moving = p.tick(ms(t0, t), |_| true);
        }
        moving
    }

    fn look(p: &Presses<&'static str>) -> Press {
        p.view().first().map_or(Press::REST, |v| v.1)
    }

    #[test]
    fn a_press_lights_up_and_swells_then_rests_held() {
        let (t0, mut p) = (Instant::now(), Presses::default());
        p.press(CLOSE, (0.3, 0.6), t0, true);
        assert!(p.tick(t0, |_| true), "it starts moving");
        assert!(frames(&mut p, t0, 16, 64));
        let early = look(&p);
        // 64 ms in: the light (90 ms, ease-out) is ahead of the glass (FOCUS).
        assert!(early.light > 0.85 && early.light < 1.0 && early.depth > 0.5 && early.depth < early.light, "{early:?}");
        assert!(!frames(&mut p, t0, 80, 600), "held still, nothing moves");
        assert_eq!(look(&p), Press { depth: 1.0, light: 1.0, at: (0.3, 0.6) });
        assert_eq!(p.look(&CLOSE), Some(look(&p)));
        assert_eq!(p.look(&"other"), None);
        assert_eq!(p.held(), Some(&CLOSE));
    }

    #[test]
    fn let_go_it_springs_back_past_rest_and_goes() {
        let (t0, mut p) = (Instant::now(), Presses::default());
        p.press(CLOSE, (0.5, 0.5), t0, true);
        frames(&mut p, t0, 0, 400);
        assert_eq!(p.release(ms(t0, 400), true), Some(CLOSE));
        assert_eq!(p.held(), None);
        let mut lowest = 1.0f32;
        let mut t = 416;
        while p.tick(ms(t0, t), |_| true) {
            lowest = lowest.min(look(&p).depth);
            t += 16;
            assert!(t < 3000, "it settles");
        }
        assert!(lowest < -0.03, "BOUNCE overshoots: {lowest}");
        assert!(t - 400 >= 460, "the light takes its 460 ms");
        assert!(p.view().is_empty(), "at rest it is gone");
        assert!(!p.tick(ms(t0, t + 1000), |_| true), "and nothing wakes for it");
    }

    #[test]
    fn leaving_the_button_lets_it_go_and_coming_back_presses_it_again() {
        let (t0, mut p) = (Instant::now(), Presses::default());
        p.press(CLOSE, (0.5, 0.5), t0, true);
        frames(&mut p, t0, 0, 300);
        assert!(p.over(None, ms(t0, 300), true), "off it");
        frames(&mut p, t0, 316, 380);
        assert!(look(&p).depth < 1.0);
        assert!(p.over(Some((0.8, 0.2)), ms(t0, 400), true), "back on it");
        frames(&mut p, t0, 416, 1000);
        assert_eq!(look(&p), Press { depth: 1.0, light: 1.0, at: (0.8, 0.2) });
        assert!(!p.over(Some((0.8, 0.2)), ms(t0, 1000), true), "nothing new");
        assert_eq!(p.held(), Some(&CLOSE), "still held: it acts if let go here");
        // Off it long enough to come to rest, and back.
        assert!(p.over(None, ms(t0, 1000), true));
        frames(&mut p, t0, 1016, 3000);
        assert!(p.view().is_empty(), "at rest off the button");
        assert!(p.over(Some((0.4, 0.4)), ms(t0, 3000), true), "back on it, it goes in again");
        frames(&mut p, t0, 3016, 3600);
        assert_eq!(look(&p), Press { depth: 1.0, light: 1.0, at: (0.4, 0.4) });
    }

    #[test]
    fn reduced_motion_jumps() {
        let (t0, mut p) = (Instant::now(), Presses::default());
        p.press(CLOSE, (0.5, 0.5), t0, false);
        assert!(!p.tick(t0, |_| true), "no frames for it to move in");
        assert_eq!((look(&p).depth, look(&p).light), (1.0, 1.0));
        p.release(t0, false);
        assert!(!p.tick(t0, |_| true));
        assert!(p.view().is_empty());
    }

    #[test]
    fn a_button_gone_stops_moving() {
        // The window closed by its own button: its spring back is not seen.
        let (t0, mut p) = (Instant::now(), Presses::default());
        p.press(CLOSE, (0.5, 0.5), t0, true);
        frames(&mut p, t0, 0, 600);
        assert!(!p.tick(ms(t0, 616), |_| false));
        assert_eq!(p.view().len(), 1, "a button stays while it is held");
        p.release(ms(t0, 620), true);
        assert!(!p.tick(ms(t0, 636), |_| false), "gone with its window");
        assert!(p.view().is_empty());
    }

    #[test]
    fn a_second_button_presses_while_the_first_springs_back() {
        let (t0, mut p) = (Instant::now(), Presses::default());
        p.press(CLOSE, (0.5, 0.5), t0, true);
        frames(&mut p, t0, 0, 200);
        p.release(ms(t0, 200), true);
        p.press("maximize", (0.5, 0.5), ms(t0, 210), true);
        assert_eq!(p.view().len(), 2);
        assert_eq!(p.held(), Some(&"maximize"));
        frames(&mut p, t0, 226, 1200);
        let left: Vec<&str> = p.view().into_iter().map(|v| v.0).collect();
        assert_eq!(left, ["maximize"], "the first came to rest and went");
    }

    #[test]
    fn a_new_press_lets_the_held_one_go() {
        // Enter held on a dialog, then Esc: only «Отмена» stays in.
        let (t0, mut p) = (Instant::now(), Presses::default());
        p.press("confirm", KEY_POINT, t0, true);
        frames(&mut p, t0, 0, 200);
        p.press("cancel", KEY_POINT, ms(t0, 200), true);
        assert_eq!(p.held(), Some(&"cancel"));
        frames(&mut p, t0, 216, 1500);
        let left: Vec<&str> = p.view().into_iter().map(|v| v.0).collect();
        assert_eq!(left, ["cancel"], "the first sprang back and went");
    }

    #[test]
    fn shares_of_a_button() {
        let r = nova_anim::RectF::new(10.0, 20.0, 100.0, 40.0);
        assert_eq!(share(r, (35.0, 30.0)), (0.25, 0.25));
        assert_eq!(share(r, (500.0, 0.0)), (1.0, 0.0), "clamped to the button");
        assert_eq!(share(nova_anim::RectF::new(0.0, 0.0, 0.0, 10.0), (3.0, 3.0)), KEY_POINT);
    }
}
