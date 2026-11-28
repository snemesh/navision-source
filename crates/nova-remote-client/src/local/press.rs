// SPDX-License-Identifier: FSL-1.1-ALv2
// Copyright (c) 2026 Sergey Nemesh <snemesh@gmail.com>
//! The glass buttons and the segment plates of a part the client draws
//! itself, on this side's clock: a glass button pressed lights up from
//! where the pointer went down and springs back when let go
//! ([`nova_paint::Presses`]), a segment plate slides to a new choice
//! ([`nova_paint::Slides`]) — the springs the compositor runs for its own
//! (`chrome/press.rs`, `chrome/segments.rs`), here under this pointer. The
//! press itself still goes to the server, which acts on the release as
//! its own glass buttons do; the light is only this side's. At rest
//! nothing here moves.

use nova_paint::press::share;
use nova_paint::{Presses, SlideAt, Slides};
use nova_shell_ui::{pressable, Action, Pressed, Scene};
use std::time::Instant;

/// A part's glass buttons held or springing back, and its segment plates.
#[derive(Debug, Default)]
pub struct Buttons {
    presses: Presses<Action>,
    plates: Slides<String>,
}

impl Buttons {
    /// The button went down at `at` on `laid`: a glass button there lights
    /// up from that point. Returns whether it looks different now.
    pub fn press(&mut self, laid: &Scene, at: (f32, f32), now: Instant, motion: bool) -> bool {
        let Some(hit) = laid.top_hit(at.0, at.1).filter(|h| pressable(&h.action)) else { return false };
        self.presses.press(hit.action.clone(), share(hit.rect, at), now, motion);
        true
    }

    /// The pointer is at `at` (`None`: off the window) while a button may
    /// be held: off it, it springs back; back on, it goes in again.
    /// Returns whether it looks different now.
    pub fn follow(&mut self, laid: &Scene, at: Option<(f32, f32)>, now: Instant, motion: bool) -> bool {
        let Some(held) = self.presses.held().cloned() else { return false };
        let on = at.and_then(|at| laid.top_hit(at.0, at.1).filter(|h| h.action == held).map(|h| share(h.rect, at)));
        self.presses.over(on, now, motion)
    }

    /// The button came up: a glass button held springs back. Returns
    /// whether one was held.
    pub fn release(&mut self, now: Instant, motion: bool) -> bool {
        self.presses.release(now, motion).is_some()
    }

    /// The part was laid out as `laid`: the plates of its segments head
    /// for the choices it shows, those of segments gone are forgotten.
    pub fn drawn(&mut self, laid: &Scene, now: Instant, motion: bool) {
        self.plates.keep(|id| laid.slides.iter().any(|(k, _)| k == id));
        for (id, chosen) in &laid.slides {
            self.plates.aim(id.clone(), *chosen, now, motion);
        }
    }

    /// Move to `now`; buttons `laid` no longer shows let go. Returns
    /// whether anything still moves.
    pub fn tick(&mut self, laid: &Scene, now: Instant) -> bool {
        let shown = |a: &Action| laid.hits.iter().any(|h| h.action == *a);
        self.presses.tick(now, shown) | self.plates.tick(now)
    }

    /// The presses to draw, as the compositor hands them to the shell.
    pub fn pressed(&self) -> Vec<Pressed> {
        self.presses.view().into_iter().map(|(action, press)| Pressed { action, press, by_key: false }).collect()
    }

    /// Where the plates are, as the compositor hands them to the shell.
    pub fn plates(&self) -> Vec<(String, SlideAt)> {
        self.plates.view()
    }
}

#[cfg(test)]
mod tests {
    use super::*;
    use nova_anim::RectF;
    use nova_shell_ui::{Hit, NovaAction};
    use std::time::Duration;

    fn laid() -> Scene {
        let rect = RectF::new(100.0, 100.0, 40.0, 40.0);
        Scene { hits: vec![Hit { rect, action: Action::Nova(NovaAction::Allow) }], slides: vec![("autonomy".into(), 0)], ..Scene::default() }
    }

    #[test]
    fn a_glass_button_lights_from_the_pointer_and_springs_back_at_rest() {
        let (laid, t0) = (laid(), Instant::now());
        let mut b = Buttons::default();
        assert!(!b.press(&laid, (10.0, 10.0), t0, true), "nothing under it");
        assert!(b.press(&laid, (110.0, 130.0), t0, true));
        let pressed = b.pressed();
        assert_eq!(pressed.len(), 1);
        assert_eq!(pressed[0].press.at, (0.25, 0.75), "lit where it went down");
        assert!(b.tick(&laid, t0 + Duration::from_millis(16)));
        assert!(b.release(t0 + Duration::from_millis(100), true));
        let mut now = t0 + Duration::from_millis(100);
        while b.tick(&laid, now) {
            now += Duration::from_millis(16);
            assert!(now < t0 + Duration::from_secs(5), "it comes to rest");
        }
        assert!(b.pressed().is_empty(), "at rest nothing is drawn of it");
    }

    #[test]
    fn off_the_button_it_springs_back_and_back_on_it_goes_in() {
        let (laid, t0) = (laid(), Instant::now());
        let mut b = Buttons::default();
        b.press(&laid, (120.0, 120.0), t0, true);
        assert!(b.follow(&laid, Some((300.0, 300.0)), t0, true), "off it");
        assert!(b.follow(&laid, Some((120.0, 120.0)), t0, true), "back on it");
    }

    #[test]
    fn a_plate_slides_to_a_new_choice() {
        let t0 = Instant::now();
        let mut b = Buttons::default();
        b.drawn(&laid(), t0, true);
        assert!(!b.tick(&laid(), t0), "seen first, its plate is simply there");
        let chose = Scene { slides: vec![("autonomy".into(), 1)], ..laid() };
        b.drawn(&chose, t0, true);
        assert!(b.tick(&chose, t0 + Duration::from_millis(16)), "it slides");
        b.drawn(&Scene::default(), t0, true);
        assert!(b.plates().is_empty(), "a segment gone is forgotten");
    }
}
