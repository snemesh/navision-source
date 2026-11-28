// SPDX-License-Identifier: FSL-1.1-ALv2
// Copyright (c) 2026 Sergey Nemesh <snemesh@gmail.com>
//! The panel's glass buttons held down (close, and «Снять» or
//! «Показать»), by the pointer or by a key (Esc, Enter): as the shell's
//! ([`crate::chrome::press`]), they light up from where they are pressed (a key
//! lights them from the middle), act when let go over them and let go
//! when left. Their springs move with the shell's
//! ([`NovaState::press_tick`]).

use crate::frame::clock::Redraw;
use crate::input::SwallowedKeys;
use super::*;
use nova_paint::press::{share, KEY_POINT};
use nova_paint::{Press, Presses};

/// The panel's buttons of Liquid Glass; the others (modes, options) act
/// on press.
fn pressable(hit: ShotHit) -> bool {
    matches!(hit, ShotHit::Close | ShotHit::Capture)
}

/// The panel's buttons pressed or springing back, and the key (evdev
/// code) holding one down. While a key holds a button, the pointer
/// neither moves its light nor lets it go; a press of the pointer takes
/// the button over, and the key's release is then only kept from
/// clients.
#[derive(Debug, Default)]
pub(super) struct ShotPresses {
    glows: Presses<ShotHit>,
    key: Option<(u32, ShotHit)>,
    /// When that key went down.
    key_since: Option<Instant>,
}

impl ShotPresses {
    /// The pointer pressed `hit` at `at`.
    fn press(&mut self, hit: ShotHit, at: (f32, f32), now: Instant, motion: bool) {
        self.key = None;
        self.glows.press(hit, at, now, motion);
    }

    /// Key `evdev` pressed `hit`: lit from the middle.
    fn press_key(&mut self, hit: ShotHit, evdev: u32, now: Instant, motion: bool) {
        self.key = Some((evdev, hit));
        self.key_since = Some(now);
        self.glows.press(hit, KEY_POINT, now, motion);
    }

    /// The pointer let go: the button it held, unless a key holds one.
    fn release(&mut self, now: Instant, motion: bool) -> Option<ShotHit> {
        if self.key.is_some() {
            return None;
        }
        self.glows.release(now, motion)
    }

    /// Key `evdev` went up: the button it held, springing back.
    fn release_key(&mut self, evdev: u32, now: Instant, motion: bool) -> Option<ShotHit> {
        let (_, hit) = self.key.take_if(|(k, _)| *k == evdev)?;
        if self.glows.held() == Some(&hit) {
            self.glows.release(now, motion);
        }
        Some(hit)
    }

    /// Let go of the held button without a release (the keys or the
    /// pointer that held it went away): it springs back and does nothing.
    /// Returns the key that held it, whose release will not come.
    fn let_go(&mut self, now: Instant, motion: bool) -> Option<u32> {
        self.key_since = None;
        self.glows.release(now, motion);
        self.key.take().map(|(evdev, _)| evdev)
    }

    /// Every key and the pointer went away at once: the held button lets
    /// go without acting, and every press kept from clients (`keys`) is
    /// forgotten, its release will not come (as the lock does).
    /// Returns whether a button was held.
    fn let_go_all(&mut self, keys: &mut SwallowedKeys, now: Instant, motion: bool) -> bool {
        let held = self.glows.held().is_some();
        let key = self.let_go(now, motion);
        *keys = SwallowedKeys::default();
        held || key.is_some()
    }

    /// The button the pointer holds, which follows it.
    fn held(&self) -> Option<ShotHit> {
        self.glows.held().copied().filter(|_| self.key.is_none())
    }
}

impl NovaState {
    /// The panel's button a key holds down and when the key went down: a
    /// Remote Navision client that draws the overlay presses it the same way.
    pub(crate) fn shot_key_press(&self) -> Option<(ShotHit, Instant)> {
        let p = &self.shot.presses;
        p.key.zip(p.key_since).map(|((_, hit), since)| (hit, since))
    }

    /// A left press on the panel's `hit` at `pos`: a glass button lights
    /// up and waits for the release; `false` for the others.
    pub(super) fn shot_press_button(&mut self, hit: ShotHit, pos: Point<f64, Logical>) -> bool {
        if !pressable(hit) {
            return false;
        }
        let at = self.shot_hit_at(pos).filter(|(_, h, _)| *h == hit).map_or(KEY_POINT, |(r, _, p)| share(r, p));
        self.shot.presses.press(hit, at, Instant::now(), self.settings.motion());
        self.frame.redraw(Redraw::Shot);
        true
    }

    /// The left button went up: the held button springs back and acts if
    /// the pointer is still on it. Returns whether one was held.
    pub(super) fn shot_release_button(&mut self, pos: Point<f64, Logical>) -> bool {
        let Some(held) = self.shot.presses.release(Instant::now(), self.settings.motion()) else { return false };
        self.frame.redraw(Redraw::Shot);
        if self.shot_hit(pos) == Some(held) {
            self.shot_act(held);
        }
        true
    }

    /// The pointer moved while it holds a button: off it, the button
    /// springs back; back on, it goes in again, its light where the
    /// pointer is. A key's press does not follow the pointer.
    pub(super) fn shot_press_follow(&mut self, pos: Point<f64, Logical>) {
        let Some(held) = self.shot.presses.held() else { return };
        let at = self.shot_hit_at(pos).filter(|(_, h, _)| *h == held).map(|(r, _, p)| share(r, p));
        if self.shot.presses.glows.over(at, Instant::now(), self.settings.motion()) {
            self.frame.redraw(Redraw::Shot);
        }
    }

    /// Key `evdev` went down on the picker for `hit` (Esc: close, Enter:
    /// «Снять» or «Показать»). The panel's button lights up from the
    /// middle, as the kit's buttons do under Enter, and acts when the key
    /// goes up ([`Self::shot_key_up`]); ⇧⊞4 has no panel and acts at once.
    pub(super) fn shot_key_down(&mut self, hit: ShotHit, evdev: u32) {
        if self.shot.picker.as_ref().is_none_or(|p| p.kind == ShotKind::Quick) {
            return self.shot_act(hit);
        }
        self.shot.presses.press_key(hit, evdev, Instant::now(), self.settings.motion());
        self.frame.redraw(Redraw::Shot);
    }

    /// Key `evdev` went up. If it held a button of the panel, the button
    /// springs back and acts if the panel is still open, and the key's
    /// release is used here, whatever path it took: a key left holding
    /// the button would take the next release of that key from a window.
    pub fn shot_key_up(&mut self, evdev: u32) -> bool {
        let Some(hit) = self.shot.presses.release_key(evdev, Instant::now(), self.settings.motion()) else { return false };
        // Its press was kept from clients.
        self.input.swallowed_keys_mut().release(evdev);
        self.frame.redraw(Redraw::Shot);
        if !self.lock.hides_desktop() && self.shot.picker.is_some() {
            self.shot_act(hit);
        }
        true
    }

    /// The keys and the pointer of a Remote Navision client went away (its
    /// window lost focus, or it left): the panel's button they held lets
    /// go without acting, and the panel stays.
    /// Every press kept from clients is forgotten, as their releases will
    /// not come, so those keys' next presses reach them.
    pub(crate) fn shot_let_go(&mut self) {
        let motion = self.settings.motion();
        if self.shot.presses.let_go_all(self.input.swallowed_keys_mut(), Instant::now(), motion) {
            self.frame.redraw(Redraw::Shot);
        }
    }

    /// What the panel's glass button `hit` does.
    fn shot_act(&mut self, hit: ShotHit) {
        match hit {
            ShotHit::Capture => self.shot_commit(),
            ShotHit::Close => self.shot_close(),
            _ => {}
        }
    }

    /// The panel's springs move to `now`; those of a panel gone stop.
    /// Returns whether any still moves.
    pub(crate) fn shot_press_tick(&mut self, now: Instant) -> bool {
        let open = self.shot.picker.is_some();
        let hits = self.shot.hits.borrow();
        let shown = |hit: &ShotHit| open && hits.values().any(|on| on.iter().any(|(_, h)| h == hit));
        self.shot.presses.glows.tick(now, shown)
    }

    /// The panel's buttons pressed, to draw.
    pub(super) fn shot_pressed(&self) -> Vec<(ShotHit, Press)> {
        self.shot.presses.glows.view()
    }
}

#[cfg(test)]
mod tests {
    use super::*;

    const ESC: u32 = 1;
    const ENTER: u32 = 28;

    #[test]
    fn only_the_glass_buttons_wait_for_the_release() {
        assert!(pressable(ShotHit::Close) && pressable(ShotHit::Capture));
        assert!(!pressable(ShotHit::Mode(ShotMode::Area)) && !pressable(ShotHit::Timer) && !pressable(ShotHit::Bar));
    }

    #[test]
    fn a_key_lights_its_button_from_the_middle_until_it_goes_up() {
        let (now, mut p) = (Instant::now(), ShotPresses::default());
        p.press_key(ShotHit::Capture, ENTER, now, false);
        assert_eq!(p.key, Some((ENTER, ShotHit::Capture)));
        assert_eq!(p.glows.look(&ShotHit::Capture), Some(Press { depth: 1.0, light: 1.0, at: KEY_POINT }));
        assert_eq!(p.held(), None, "the pointer does not move a key's press");
        assert_eq!(p.release(now, false), None, "nor lets it go");
        assert_eq!(p.release_key(ESC, now, false), None, "another key is not this one");
        assert_eq!(p.release_key(ENTER, now, false), Some(ShotHit::Capture));
        assert!(p.key.is_none() && p.glows.held().is_none(), "let go");
        assert_eq!(p.release_key(ENTER, now, false), None, "once");
    }

    #[test]
    fn the_pointer_takes_over_a_key_and_a_key_the_pointer() {
        let (now, mut p) = (Instant::now(), ShotPresses::default());
        p.press_key(ShotHit::Close, ESC, now, false);
        p.press(ShotHit::Capture, (0.2, 0.3), now, false);
        assert_eq!(p.key, None, "Esc's release is only kept from clients now");
        assert_eq!(p.held(), Some(ShotHit::Capture));
        assert_eq!(p.release_key(ESC, now, false), None);
        assert_eq!(p.glows.held(), Some(&ShotHit::Capture), "the pointer still holds it");
        // A key pressed while the pointer holds a button: the key's now.
        p.press_key(ShotHit::Close, ESC, now, false);
        assert_eq!(p.release(now, false), None, "the pointer's release is not the key's");
        assert_eq!(p.release_key(ESC, now, false), Some(ShotHit::Close));
    }

    #[test]
    fn a_second_key_takes_the_button_over() {
        let (now, mut p) = (Instant::now(), ShotPresses::default());
        p.press_key(ShotHit::Capture, ENTER, now, false);
        p.press_key(ShotHit::Close, ESC, now, false);
        assert_eq!(p.glows.look(&ShotHit::Capture).map(|l| l.depth), Some(0.0), "«Снять» let go");
        assert_eq!(p.release_key(ENTER, now, false), None, "Enter's release does nothing");
        assert_eq!(p.release_key(ESC, now, false), Some(ShotHit::Close));
    }

    // T67: a client's window that loses focus lets go of every key at once,
    // and a client that leaves lets go of everything: the panel's button
    // they held springs back without acting (no screenshot, the panel
    // stays), and a session that comes in later sees it at rest.

    /// What a client is shown of a key's press (`NovaState::shot_key_press`).
    fn key_shown(p: &ShotPresses) -> Option<(ShotHit, Instant)> {
        p.key.zip(p.key_since).map(|((_, hit), since)| (hit, since))
    }

    #[test]
    fn t67_letting_go_of_enter_without_its_release_takes_nothing() {
        let (now, mut p) = (Instant::now(), ShotPresses::default());
        p.press_key(ShotHit::Capture, ENTER, now, false);
        assert_eq!(p.let_go(now, false), Some(ENTER), "Enter's press was kept from clients: its release is to be forgotten");
        assert_eq!(key_shown(&p), None, "a client coming in later sees no key holding «Снять»");
        assert!(p.key.is_none() && p.key_since.is_none(), "no key holds a button");
        assert_eq!(p.glows.held(), None, "nothing is held");
        assert_eq!(p.glows.look(&ShotHit::Capture).map(|l| l.depth), Some(0.0), "«Снять» sprang back");
        assert_eq!(p.release_key(ENTER, now, false), None, "a later release of Enter takes no screenshot");
        assert_eq!(p.release(now, false), None, "nor does the pointer's");
    }

    #[test]
    fn t67_letting_go_of_esc_without_its_release_leaves_the_panel_open() {
        let (now, mut p) = (Instant::now(), ShotPresses::default());
        p.press_key(ShotHit::Close, ESC, now, false);
        assert_eq!(p.let_go(now, false), Some(ESC));
        assert_eq!(key_shown(&p), None);
        assert_eq!(p.glows.look(&ShotHit::Close).map(|l| l.depth), Some(0.0), "close sprang back");
        assert_eq!(p.release_key(ESC, now, false), None, "a later release of Esc closes nothing");
    }

    #[test]
    fn t67_letting_go_of_the_pointers_press_takes_nothing() {
        let (now, mut p) = (Instant::now(), ShotPresses::default());
        p.press(ShotHit::Capture, (0.2, 0.3), now, false);
        assert_eq!(p.let_go(now, false), None, "no key held it");
        assert_eq!(p.held(), None, "the pointer holds nothing");
        assert_eq!(p.glows.held(), None);
        assert_eq!(p.glows.look(&ShotHit::Capture).map(|l| l.depth), Some(0.0), "«Снять» sprang back");
        assert_eq!(p.release(now, false), None, "a later release of the button takes no screenshot");
    }

    #[test]
    fn t67_letting_go_of_a_press_the_pointer_took_over_from_a_key() {
        let (now, mut p) = (Instant::now(), ShotPresses::default());
        p.press_key(ShotHit::Close, ESC, now, false);
        p.press(ShotHit::Capture, (0.2, 0.3), now, false);
        p.let_go(now, false);
        assert_eq!(p.glows.held(), None, "the pointer's press is let go too");
        assert_eq!(p.release(now, false), None);
        assert_eq!(p.release_key(ESC, now, false), None);
    }

    #[test]
    fn t67_letting_go_with_nothing_held_does_nothing() {
        let (now, mut p) = (Instant::now(), ShotPresses::default());
        assert_eq!(p.let_go(now, false), None);
        assert!(p.glows.view().is_empty() && p.key.is_none());
        p.press_key(ShotHit::Capture, ENTER, now, false);
        p.let_go(now, false);
        assert_eq!(p.let_go(now, false), None, "once");
    }

    #[test]
    fn t67_a_new_press_after_letting_go_acts_as_before() {
        let (now, mut p) = (Instant::now(), ShotPresses::default());
        p.press_key(ShotHit::Capture, ENTER, now, false);
        p.let_go(now, false);
        p.press_key(ShotHit::Capture, ENTER, now, false);
        assert_eq!(key_shown(&p), Some((ShotHit::Capture, now)));
        assert_eq!(p.release_key(ENTER, now, false), Some(ShotHit::Capture), "Enter pressed again takes");
        p.press(ShotHit::Capture, (0.5, 0.5), now, false);
        p.let_go(now, false);
        p.press(ShotHit::Capture, (0.5, 0.5), now, false);
        assert_eq!(p.release(now, false), Some(ShotHit::Capture), "the pointer pressed again takes");
    }

    #[test]
    fn t67_the_button_let_go_comes_to_rest_with_motion() {
        let (t0, mut p) = (Instant::now(), ShotPresses::default());
        p.press_key(ShotHit::Capture, ENTER, t0, true);
        p.press(ShotHit::Close, (0.5, 0.5), t0, true);
        p.let_go(t0 + Duration::from_millis(100), true);
        assert_eq!(p.glows.held(), None);
        p.glows.tick(t0 + Duration::from_secs(10), |_| true);
        assert!(p.glows.view().is_empty(), "both buttons at rest, drawn unpressed: {:?}", p.glows.view());
    }

    // T67b: while the panel is open it takes every key, so presses that
    // never reached the session's keyboard wait for their release only in
    // the swallowed keys. When every key goes away at once (a client's
    // window loses focus, the client leaves), none of those releases will
    // come: all of them are forgotten, as the lock does
    // (`InputState::forget_held`), not only the key holding the button.
    // A press still in the swallowed keys is used up by `capture_key`
    // (`intercept`), so `release` answering false below is the next press
    // of that key going on past it.

    use crate::keyboard::mackeys::ev;

    #[test]
    fn t67b_cmd_swallowed_by_the_panel_reaches_clients_after_letting_go() {
        // ⌘Tab on the client: ⌘ goes down on the open panel, then every
        // key is let go; the release of ⌘ never comes.
        let (now, mut p, mut keys) = (Instant::now(), ShotPresses::default(), SwallowedKeys::default());
        keys.press(ev::LEFTMETA);
        assert!(!p.let_go_all(&mut keys, now, false), "no button was held");
        assert!(!keys.release(ev::LEFTMETA), "the next ⌘ goes on past capture_key: ⌘C copies instead of typing «c»");
    }

    #[test]
    fn t67b_enter_the_pointer_took_over_is_not_lost_after_letting_go() {
        // Enter holds «Снять», the pointer presses it and takes it over
        // (no key holds it now), then every key is let go.
        let (now, mut p, mut keys) = (Instant::now(), ShotPresses::default(), SwallowedKeys::default());
        keys.press(ENTER);
        p.press_key(ShotHit::Capture, ENTER, now, false);
        p.press(ShotHit::Capture, (0.2, 0.3), now, false);
        assert!(p.let_go_all(&mut keys, now, false), "the pointer held «Снять»");
        assert!(!keys.release(ENTER), "the next Enter on the panel is not used up as a stale press");
        assert_eq!(p.release_key(ENTER, now, false), None, "a later release of Enter takes no screenshot");
        assert_eq!(p.release(now, false), None, "nor does the pointer's");
    }

    #[test]
    fn t67b_every_swallowed_key_is_forgotten_not_only_the_buttons() {
        let (now, mut p, mut keys) = (Instant::now(), ShotPresses::default(), SwallowedKeys::default());
        keys.press(ev::LEFTMETA);
        keys.press(ev::LEFTSHIFT);
        keys.press(ESC);
        keys.press(ENTER);
        p.press_key(ShotHit::Capture, ENTER, now, false);
        assert!(p.let_go_all(&mut keys, now, false), "Enter held «Снять»");
        for (key, name) in [(ev::LEFTMETA, "⌘"), (ev::LEFTSHIFT, "Shift"), (ESC, "Esc"), (ENTER, "Enter")] {
            assert!(!keys.release(key), "{name} is forgotten: its next press reaches clients");
        }
    }

    #[test]
    fn t67b_letting_go_of_everything_still_lets_go_of_the_button() {
        let (now, mut p, mut keys) = (Instant::now(), ShotPresses::default(), SwallowedKeys::default());
        keys.press(ENTER);
        p.press_key(ShotHit::Capture, ENTER, now, false);
        assert!(p.let_go_all(&mut keys, now, false));
        assert_eq!(key_shown(&p), None, "a client coming in later sees no key holding «Снять»");
        assert_eq!(p.glows.held(), None, "nothing is held");
        assert_eq!(p.glows.look(&ShotHit::Capture).map(|l| l.depth), Some(0.0), "«Снять» sprang back");
        assert_eq!(p.release_key(ENTER, now, false), None, "a later release of Enter takes no screenshot");
    }

    #[test]
    fn t67b_letting_go_with_nothing_held_or_swallowed_does_nothing() {
        let (now, mut p, mut keys) = (Instant::now(), ShotPresses::default(), SwallowedKeys::default());
        assert!(!p.let_go_all(&mut keys, now, false), "nothing to redraw");
        assert!(p.glows.view().is_empty() && p.key.is_none());
        p.press_key(ShotHit::Close, ESC, now, false);
        assert!(p.let_go_all(&mut keys, now, false));
        assert!(!p.let_go_all(&mut keys, now, false), "once");
    }

    #[test]
    fn t67b_a_key_swallowed_after_letting_go_is_kept_as_before() {
        let (now, mut p, mut keys) = (Instant::now(), ShotPresses::default(), SwallowedKeys::default());
        keys.press(ev::LEFTMETA);
        p.let_go_all(&mut keys, now, false);
        keys.press(ENTER);
        p.press_key(ShotHit::Capture, ENTER, now, false);
        assert!(keys.release(ENTER), "a press taken by the panel after it keeps its release from clients");
        assert_eq!(p.release_key(ENTER, now, false), Some(ShotHit::Capture), "and Enter takes the screenshot");
    }

    /// The body of `NovaState::shot_let_go` in this file.
    fn shot_let_go_body() -> &'static str {
        let source = include_str!("press.rs");
        let start = source.find("pub(crate) fn shot_let_go(").expect("shot_let_go is here");
        let body = &source[start..];
        // Up to the brace that closes it, at the indent of `impl NovaState`'s items.
        let end = body.find("\n    }\n").expect("shot_let_go ends");
        &body[..end + 6]
    }

    #[test]
    fn t67b_shot_let_go_forgets_every_swallowed_key() {
        // The adapter calls `shot_let_go` on «let go of every key», a
        // client detached and the daemon gone (T67): it is what lets go of
        // everything.
        let body = shot_let_go_body();
        assert!(body.contains("let_go_all("), "shot_let_go lets go of every swallowed key, not only the button's:\n{body}");
        assert!(body.contains("swallowed_keys_mut()"), "with the session's swallowed keys:\n{body}");
    }
}
