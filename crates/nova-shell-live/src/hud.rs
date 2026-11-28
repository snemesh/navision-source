// SPDX-License-Identifier: FSL-1.1-ALv2
// Copyright (c) 2026 Sergey Nemesh <snemesh@gmail.com>
//! The glass indicator of a key that changed the system — the volume, the
//! brightness, the player — as it moves: it comes in once the value is
//! known ([`Role::NOTICE_IN`]), its bar runs to each new level
//! ([`Role::LEVEL`]), it stays a moment after the last key ([`STAY`]) and
//! fades ([`Role::NOTICE_OUT`]). All of it is on springs: a key held down
//! runs the bar on without a stop at each step, and a key pressed as it
//! fades brings it back from where it is. It has no opacity apart from
//! coming in, so with less motion it is simply there and gone. What a key
//! changed (`K`) and what the indicator says are its owner's: the
//! compositor's (`nova-comp/src/chrome/hud.rs`) or Remote Navision's client.

use crate::Live;
use nova_anim::{Animated, Role};
use std::time::{Duration, Instant};

/// How long it stays after the last key (macOS: about a second and a half).
pub const STAY: Duration = Duration::from_millis(1500);
/// A value the service never tells (it did not start): the key is dropped.
pub const GIVE_UP: Duration = Duration::from_secs(4);

#[derive(Debug, Clone, PartialEq)]
pub struct Hud<K> {
    kind: K,
    /// The key that brought it.
    asked: Instant,
    /// When its value came to be known; `None` before.
    since: Option<Instant>,
    /// The last key.
    touched: Instant,
    /// How far in it is, 0 to 1.
    shown: Animated,
    /// Where its bar stands.
    bar: Animated,
    /// The next value sets the bar without a run (another kind took over).
    fresh: bool,
    motion: bool,
    /// When its springs were last moved; none while they rest.
    stepped: Option<Instant>,
}

impl<K: Copy + PartialEq> Hud<K> {
    pub fn kind(&self) -> K {
        self.kind
    }

    pub fn new(kind: K, now: Instant, motion: bool) -> Self {
        let rest = |at| Animated::new(at, Role::NOTICE_IN.spring);
        Self { kind, asked: now, since: None, touched: now, shown: rest(0.0), bar: rest(0.0), fresh: true, motion, stepped: None }
    }

    /// Another key: it stays longer, and one fading comes back from where
    /// it is; another kind shows in its place.
    pub fn poke(&mut self, kind: K, now: Instant) {
        self.step(now);
        if self.kind != kind {
            // Still in, it stays in; the new bar does not run from the old one's level.
            self.since = self.since.filter(|_| self.shown.value() > 0.0);
            self.fresh = true;
            self.kind = kind;
            if self.since.is_none() {
                self.asked = now;
            }
        }
        self.touched = now;
        if self.since.is_some() {
            self.head(Role::NOTICE_IN, 1.0, now);
        }
    }

    /// Its value is known now (`level`, the bar's): it comes in, or its bar
    /// runs on to it.
    pub fn known(&mut self, level: Option<f32>, now: Instant) {
        self.step(now);
        let level = level.unwrap_or(0.0);
        if self.since.is_none() {
            self.since = Some(now);
            self.touched = now;
            self.head(Role::NOTICE_IN, 1.0, now);
        }
        if std::mem::take(&mut self.fresh) {
            self.bar.snap(level);
        } else if (level - self.bar.target()).abs() > f32::EPSILON {
            Role::LEVEL.go(&mut self.bar, level, self.motion);
            self.stepped.get_or_insert(now);
        }
    }

    /// It shows heading for `to` on `role`.
    fn head(&mut self, role: Role, to: f32, now: Instant) {
        if self.shown.target() != to {
            role.go(&mut self.shown, to, self.motion);
            self.stepped.get_or_insert(now);
        }
    }

    /// Move to `now`: past its stay it starts to fade.
    pub fn step(&mut self, now: Instant) {
        if self.since.is_some() && now >= self.touched + STAY {
            self.head(Role::NOTICE_OUT, 0.0, now);
        }
        let Some(at) = self.stepped else { return };
        let dt = nova_anim::clock::between(at, now);
        // Not short-circuiting: both advance.
        let moving = self.shown.step(dt) | self.bar.step(dt);
        self.stepped = moving.then_some(now);
    }

    /// When the last key came.
    pub fn touched(&self) -> Instant {
        self.touched
    }

    /// Waited too long for its value.
    pub fn stale(&self, now: Instant) -> bool {
        self.since.is_none() && now.saturating_duration_since(self.asked) >= GIVE_UP
    }

    /// How far in it is (0 to 1): coming in, there, fading.
    pub fn shown(&self) -> f32 {
        if self.since.is_none() {
            return 0.0;
        }
        self.shown.value().clamp(0.0, 1.0)
    }

    /// Where the bar stands now.
    pub fn bar(&self) -> f32 {
        self.bar.value()
    }

    /// Faded out.
    pub fn gone(&self) -> bool {
        self.since.is_some() && self.shown.target() == 0.0 && self.shown.is_settled()
    }

    /// It moves now: comes in, fades, or its bar runs.
    pub fn moving(&self) -> bool {
        self.since.is_some() && self.stepped.is_some()
    }

    /// When it starts to fade, while it stays.
    pub fn next(&self, now: Instant) -> Option<Instant> {
        let leaves = self.touched + STAY;
        match self.since {
            Some(_) if now < leaves => Some(leaves),
            Some(_) => None,
            None => Some(self.asked + GIVE_UP),
        }
    }
}

impl<K: Copy + PartialEq> Live for Hud<K> {
    fn step(&mut self, now: Instant) -> bool {
        Hud::step(self, now);
        self.moving()
    }
}

#[cfg(test)]
mod tests {
    use super::*;

    /// What a key changed, as the tests' owner tells it.
    #[derive(Debug, Clone, Copy, PartialEq)]
    enum Kind {
        Volume,
        Brightness,
    }

    fn ms(t0: Instant, n: u64) -> Instant {
        t0 + Duration::from_millis(n)
    }

    /// Frames every 16 ms from `from` to `to` ms; whether it still moves at `to`.
    fn frames(hud: &mut Hud<Kind>, t0: Instant, from: u64, to: u64) -> bool {
        for n in (from..=to).step_by(16) {
            hud.step(ms(t0, n));
        }
        hud.moving()
    }

    #[test]
    fn it_waits_for_its_value_comes_in_stays_and_fades() {
        let t0 = Instant::now();
        let mut hud = Hud::new(Kind::Volume, t0, true);
        assert_eq!(hud.shown(), 0.0, "not before the value is known");
        assert_eq!(hud.next(t0), Some(t0 + GIVE_UP));
        hud.known(Some(0.4), ms(t0, 80));
        assert_eq!(hud.bar(), 0.4, "the first value: no run from nothing");
        assert!(hud.moving() && hud.shown() == 0.0);
        assert!(!frames(&mut hud, t0, 96, 800), "no frames while it just stays");
        assert_eq!(hud.shown(), 1.0);
        assert_eq!(hud.next(ms(t0, 800)), Some(ms(t0, 80) + STAY));
        assert!(frames(&mut hud, t0, 1580, 1700));
        assert!(hud.shown() > 0.0 && hud.shown() < 1.0, "fading: {}", hud.shown());
        frames(&mut hud, t0, 1716, 2600);
        assert!(hud.gone() && !hud.moving());
        assert_eq!(hud.next(ms(t0, 2600)), None);
    }

    #[test]
    fn the_bar_runs_and_every_key_keeps_it() {
        let t0 = Instant::now();
        let mut hud = Hud::new(Kind::Volume, t0, true);
        hud.known(Some(0.4), t0);
        frames(&mut hud, t0, 16, 1000);
        hud.poke(Kind::Volume, ms(t0, 1000));
        hud.known(Some(0.45), ms(t0, 1000));
        frames(&mut hud, t0, 1016, 1064);
        let mid = hud.bar();
        assert!(mid > 0.4 && mid < 0.45, "{mid}");
        frames(&mut hud, t0, 1080, 1600);
        assert!((hud.bar() - 0.45).abs() < 0.01, "{}", hud.bar());
        assert!(!hud.gone(), "the second key keeps it");
        // Another kind takes its place at its own level, already in.
        hud.poke(Kind::Brightness, ms(t0, 1600));
        hud.known(Some(0.8), ms(t0, 1600));
        assert_eq!(hud.shown(), 1.0);
        assert_eq!(hud.bar(), 0.8, "no run from the volume's level");
    }

    #[test]
    fn a_key_held_down_runs_the_bar_on_without_stopping_at_each_step() {
        let t0 = Instant::now();
        let mut hud = Hud::new(Kind::Volume, t0, true);
        hud.known(Some(0.4), t0);
        frames(&mut hud, t0, 16, 400);
        // Key repeat: a new level every 64 ms, each before the bar gets there.
        let mut speeds = Vec::new();
        for (i, n) in (400..800).step_by(64).enumerate() {
            hud.poke(Kind::Volume, ms(t0, n));
            hud.known(Some(0.42 + 0.02 * i as f32), ms(t0, n));
            speeds.push(hud.bar.velocity());
            frames(&mut hud, t0, n + 16, n + 48);
        }
        assert!(speeds[1..].iter().all(|v| *v > 0.0), "each new level picks the bar up at its speed: {speeds:?}");
    }

    #[test]
    fn a_key_pressed_as_it_fades_brings_it_back_from_where_it_is() {
        let t0 = Instant::now();
        let mut hud = Hud::new(Kind::Volume, t0, true);
        hud.known(Some(0.4), t0);
        frames(&mut hud, t0, 16, 1600);
        let fading = hud.shown();
        assert!(fading > 0.0 && fading < 1.0, "{fading}");
        hud.poke(Kind::Volume, ms(t0, 1600));
        assert_eq!(hud.shown(), fading, "no jump");
        frames(&mut hud, t0, 1616, 2200);
        assert_eq!(hud.shown(), 1.0, "back in");
    }

    #[test]
    fn reduced_motion_and_a_value_never_told() {
        let t0 = Instant::now();
        let mut still = Hud::new(Kind::Brightness, t0, false);
        still.known(Some(0.5), t0);
        assert_eq!(still.shown(), 1.0);
        still.step(ms(t0, 16));
        assert!(!still.moving());
        still.known(Some(0.7), t0);
        assert_eq!(still.bar(), 0.7);
        still.step(t0 + STAY);
        assert!(still.gone());
        let waiting = Hud::new(Kind::Volume, t0, true);
        assert!(!waiting.stale(t0 + GIVE_UP / 2));
        assert!(waiting.stale(t0 + GIVE_UP));
    }
}
