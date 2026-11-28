// SPDX-License-Identifier: FSL-1.1-ALv2
// Copyright (c) 2026 Sergey Nemesh <snemesh@gmail.com>
//! Where the dock and the top bar are on their way, and whether the hidden
//! dock is out: one closed type, moved only by its methods. Pure: the
//! modes, the pointer, the motion setting and the time come in; whether
//! anything changed or still moves goes out. What reads the settings, the
//! monitors and the last scene, and asks for frames, is the glue on
//! `NovaState` beside it ([`super`]).

use super::{magnify::Magnify, mode::DockMode, peek::Peek};
use nova_shell_live::shift::{self, Shift};
use nova_shell_ui::{Away, DockLens};
use std::time::Instant;

#[derive(Debug, Clone, Copy)]
pub struct DockBar {
    peek: Peek,
    dock: Shift,
    bar: Shift,
    magnify: Magnify,
}

impl DockBar {
    /// At rest: the dock gone or home, the top bar drawn in or out.
    pub fn new(dock_gone: bool, bar_min: bool) -> Self {
        Self { peek: Peek::Hidden, dock: Shift::new(dock_gone), bar: Shift::new(bar_min), magnify: Magnify::default() }
    }

    pub fn dock_away(&self) -> Away {
        self.dock.away()
    }

    pub fn bar_away(&self) -> Away {
        self.bar.away()
    }

    /// The dock's mode changed: an auto-hiding dock starts hidden.
    pub fn hide_peek(&mut self) {
        self.peek = Peek::Hidden;
    }

    /// The top bar heads in (`min`) or out.
    pub fn set_bar(&mut self, min: bool, now: Instant, motion: bool) {
        self.bar.set(min, &shift::BAR, now, motion);
    }

    /// The pointer is `above` px over the bottom of the dock's screen
    /// (`None`: elsewhere, or nothing there would show); the dock with the
    /// room round it reaches `band` px up. Returns whether the hidden dock
    /// came out or went.
    pub fn pointer(&mut self, above: Option<f32>, band: f32, now: Instant) -> bool {
        let was = self.peek.out();
        self.peek.pointer(above, band, now);
        self.peek.out() != was
    }

    /// The pointer is at `over` along the dock (`None`: off it, or
    /// «Увеличение» off). Returns whether the dock looks different now.
    pub fn magnify(&mut self, over: Option<f32>, now: Instant, motion: bool) -> bool {
        self.magnify.point(over, now, motion)
    }

    /// What the icons grow by, magnified up to `peak`.
    pub fn lens(&self, peak: f32) -> DockLens {
        self.magnify.lens(peak)
    }

    /// The dock heads where `mode` and the pointer put it; the open command
    /// bar tucks it away. Going, it lets its icons shrink: back, it grows
    /// under a pointer that moves.
    pub fn follow(&mut self, mode: DockMode, command_open: bool, now: Instant, motion: bool) {
        let gone = gone(mode, command_open, self.peek.out());
        self.dock.set(gone, &shift::DOCK, now, motion);
        if gone {
            self.magnify.point(None, now, motion);
        }
    }

    /// Time went on: a dock whose pointer left long enough goes. Returns
    /// whether it did (the dock then [`Self::follow`]s).
    pub fn peek_tick(&mut self, now: Instant) -> bool {
        let was = self.peek.out();
        self.peek.tick(now);
        self.peek.out() != was
    }

    /// The dock is where it heads at once, nothing left to move (a Remote
    /// Navision client slides its own).
    pub fn settle_dock(&mut self) {
        self.dock.settle();
    }

    /// The top bar is where it heads at once, nothing left to move (a
    /// Remote Navision client draws its own in).
    pub fn settle_bar(&mut self) {
        self.bar.settle();
    }

    /// The dock and the bar move to `now`. Returns whether each still
    /// moves: the dock (with its icons) and the bar.
    pub fn move_to(&mut self, now: Instant) -> (bool, bool) {
        // Not short-circuiting: both advance.
        let dock = self.dock.tick(now) | self.magnify.tick(now);
        (dock, self.bar.tick(now))
    }

    /// When the dock that is out goes, waking the loop.
    pub fn deadline(&self) -> Option<Instant> {
        self.peek.deadline()
    }
}

/// Whether the dock is away: the command bar is open, or its mode keeps it
/// off, or it hides and the pointer has not brought it out.
fn gone(mode: DockMode, command_open: bool, peek_out: bool) -> bool {
    command_open
        || match mode {
            DockMode::Always => false,
            DockMode::Auto => !peek_out,
            DockMode::Off => true,
        }
}

#[cfg(test)]
mod tests {
    use super::*;
    use std::time::Duration;

    #[test]
    fn the_dock_is_away_as_its_mode_the_pointer_and_the_command_bar_say() {
        assert!(!gone(DockMode::Always, false, false));
        assert!(gone(DockMode::Always, true, false), "the command bar tucks it away");
        assert!(gone(DockMode::Auto, false, false));
        assert!(!gone(DockMode::Auto, false, true), "out at the pointer");
        assert!(gone(DockMode::Off, false, true));
    }

    #[test]
    fn a_hidden_dock_comes_out_at_the_edge_follows_and_goes_after_it_lingers() {
        let t = Instant::now();
        let mut d = DockBar::new(true, false);
        assert!(d.pointer(Some(4.0), 100.0, t), "the bottom edge brings it out");
        d.follow(DockMode::Auto, false, t, true);
        assert!(d.move_to(t + Duration::from_millis(16)).0, "it moves in");
        assert!(!d.pointer(Some(50.0), 100.0, t), "over it, it stays");
        assert!(!d.pointer(Some(500.0), 100.0, t), "leaving, it lingers");
        let at = d.deadline().expect("it goes at a deadline");
        assert!(!d.peek_tick(at - Duration::from_millis(1)));
        assert!(d.peek_tick(at), "gone at its deadline");
        assert!(d.deadline().is_none(), "nothing more to wake for");
    }

    #[test]
    fn without_motion_it_is_there_at_once_and_a_new_mode_hides_the_peek() {
        let t = Instant::now();
        let mut d = DockBar::new(false, false);
        d.follow(DockMode::Off, false, t, false);
        assert_eq!(d.dock_away().way, 1.0, "gone at once");
        d.set_bar(true, t, false);
        assert_eq!(d.bar_away().way, 1.0, "drawn in at once");
        assert!(d.pointer(Some(0.0), 100.0, t));
        d.hide_peek();
        assert!(d.pointer(Some(0.0), 100.0, t), "hidden again: the edge brings it out anew");
    }

    #[test]
    fn a_dock_going_away_lets_its_icons_shrink_and_comes_to_rest() {
        let t = Instant::now();
        let mut d = DockBar::new(false, false);
        assert!(d.magnify(Some(300.0), t, true), "the pointer over it magnifies");
        d.follow(DockMode::Always, true, t, true);
        let mut now = t;
        let rest = (0..400).find(|_| {
            now += Duration::from_millis(16);
            d.move_to(now) == (false, false)
        });
        assert!(rest.is_some(), "it comes to rest, nothing due");
        assert_eq!(d.dock_away().way, 1.0, "tucked away");
        assert!(!d.magnify(None, now, true), "its icons are back at rest already");
    }

    #[test]
    fn a_dock_a_client_slides_is_where_it_goes_at_once_here() {
        let t = Instant::now();
        let mut d = DockBar::new(false, false);
        d.follow(DockMode::Always, true, t, true);
        d.settle_dock();
        assert_eq!(d.dock_away(), Away::GONE, "no frames of it to send");
        assert_eq!(d.move_to(t + Duration::from_millis(16)), (false, false));
    }
}
