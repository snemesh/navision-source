// SPDX-License-Identifier: FSL-1.1-ALv2
// Copyright (c) 2026 Sergey Nemesh <snemesh@gmail.com>
//! Glass buttons of the shell held down ([`nova_shell_ui::pressable`]),
//! by the pointer or by a dialog's key: the springs of
//! [`nova_paint::Presses`] keyed by the shell's [`Action`]. A button
//! lights up from within where it is pressed (a key lights it from the
//! middle), acts when let go over it, as on macOS, and lets go when left.
//! The springs move to the time of each frame ([`NovaState::press_tick`]),
//! and the frame clock asks for frames only while one moves.

use crate::frame::clock::Redraw;
use crate::{frame::clock::Motion, state::NovaState};
use nova_paint::press::{share, KEY_POINT};
use nova_paint::Presses;
use nova_shell_ui::{pressable, Action, Pressed};
use smithay::input::pointer::ButtonEvent;
use std::time::Instant;

/// A dialog's button a key presses: Enter the main one, Esc «Отмена».
#[derive(Debug, Clone, Copy, PartialEq, Eq)]
pub enum KeyButton {
    ConfirmPower,
    ClosePower,
    PasswordSubmit,
    PasswordCancel,
}

impl KeyButton {
    fn action(self) -> Action {
        match self {
            KeyButton::ConfirmPower => Action::ConfirmPower,
            KeyButton::ClosePower => Action::ClosePower,
            KeyButton::PasswordSubmit => Action::PasswordSubmit,
            KeyButton::PasswordCancel => Action::PasswordCancel,
        }
    }
}

/// The shell's glass buttons pressed or springing back, and the key
/// (evdev code) holding a dialog's button down.
#[derive(Debug, Default)]
pub struct ShellPresses {
    glows: Presses<Action>,
    key: Option<(u32, KeyButton)>,
    /// When that key went down.
    key_since: Option<Instant>,
    /// The button a key pressed last: lit from the middle until it rests,
    /// or the pointer presses.
    by_key: Option<Action>,
}

impl ShellPresses {
    /// Key `evdev` holds a dialog's button down: its release is the
    /// button's.
    pub fn holds_key(&self, evdev: u32) -> bool {
        self.key.is_some_and(|(k, _)| k == evdev)
    }

    /// The button a key holds down and when the key went down: a Remote
    /// Navision client that draws the dialog presses it the same way.
    pub fn key_press(&self) -> Option<(Action, Instant)> {
        self.key.zip(self.key_since).map(|((_, button), since)| (button.action(), since))
    }
}

impl NovaState {
    /// A left press on the shell's `action`. A glass button lights up and
    /// waits for the release ([`Self::release_button`]); every other hit
    /// returns `false` and acts at once.
    pub fn press_button(&mut self, action: &Action) -> bool {
        if !pressable(action) {
            return false;
        }
        let at = self.press_point(action).unwrap_or(KEY_POINT);
        (self.input.presses_mut().key, self.input.presses_mut().by_key) = (None, None);
        self.input.presses_mut().glows.press(action.clone(), at, Instant::now(), self.settings.motion());
        self.frame.redraw(Redraw::Press);
        true
    }

    /// The left button let go. A glass button held down springs back and
    /// acts if the pointer is still on it; `false` when none was held.
    pub fn release_button(&mut self, event: &ButtonEvent) -> bool {
        if self.input.presses_mut().key.is_some() {
            return false;
        }
        let Some(action) = self.input.presses_mut().glows.held().cloned() else { return false };
        let over = !self.lock.hides_desktop() && self.press_point(&action).is_some();
        self.input.presses_mut().glows.release(Instant::now(), self.settings.motion());
        self.frame.redraw(Redraw::Press);
        if over {
            self.shell_action(action, event);
        }
        true
    }

    /// The pointer moved, or the scene under it changed, while a glass
    /// button is held: off it, the button springs back; back on, it goes
    /// in again. A key's press does not follow the pointer.
    pub fn press_follow(&mut self) {
        if self.input.presses_mut().key.is_some() {
            return;
        }
        let Some(action) = self.input.presses_mut().glows.held().cloned() else { return };
        let at = self.press_point(&action);
        if self.input.presses_mut().glows.over(at, Instant::now(), self.settings.motion()) {
            self.frame.redraw(Redraw::Press);
        }
    }

    /// Key `evdev` went down on a dialog: `button` lights up from the
    /// middle, as the kit's buttons do under Enter, and acts when the key
    /// goes up ([`Self::release_key`]).
    pub fn press_key(&mut self, button: KeyButton, evdev: u32) {
        let now = Instant::now();
        self.input.presses_mut().key = Some((evdev, button));
        self.input.presses_mut().key_since = Some(now);
        self.input.presses_mut().by_key = Some(button.action());
        self.input.presses_mut().glows.press(button.action(), KEY_POINT, now, self.settings.motion());
        self.frame.redraw(Redraw::Press);
    }

    /// Key `evdev` went up: the button it held springs back and acts if
    /// its dialog still shows it.
    pub fn release_key(&mut self, evdev: u32) {
        let Some((_, button)) = self.input.presses_mut().key.take_if(|(k, _)| *k == evdev) else { return };
        let action = button.action();
        if self.input.presses_mut().glows.held() == Some(&action) {
            self.input.presses_mut().glows.release(Instant::now(), self.settings.motion());
        }
        self.frame.redraw(Redraw::Press);
        if self.lock.hides_desktop() || !self.shell_shows(&action) {
            return;
        }
        match button {
            KeyButton::ConfirmPower => self.confirm_power(),
            KeyButton::ClosePower => self.close_power(),
            KeyButton::PasswordSubmit => self.submit_password(),
            KeyButton::PasswordCancel => self.answer_password(None),
        }
    }

    /// After dispatch: the springs move to `now`, with a frame per vblank
    /// while any does; the screenshot panel's buttons move with them.
    pub fn press_tick(&mut self, now: Instant) {
        let scenes = &self.shell.scenes();
        let shown = |a: &Action| scenes.iter().any(|(_, s)| s.hits.iter().any(|h| h.action == *a));
        let moving = self.input.presses_mut().glows.tick(now, shown);
        let shot = self.shot_press_tick(now);
        self.frame.animate(Motion::Press, moving || shot);
    }

    /// The presses to draw.
    pub fn press_view(&self) -> Vec<Pressed> {
        let by_key = self.input.presses().by_key.as_ref();
        self.input.presses().glows.view().into_iter().map(|(action, press)| Pressed { by_key: by_key == Some(&action), action, press }).collect()
    }

    /// Some output's last scene has a button for `action`.
    fn shell_shows(&self, action: &Action) -> bool {
        self.shell.scenes().iter().any(|(_, s)| s.hits.iter().any(|h| h.action == *action))
    }

    /// Where the pointer is on the button of `action`, as shares of it;
    /// `None` when the pointer is not on it.
    fn press_point(&self, action: &Action) -> Option<(f32, f32)> {
        let (output, hit) = self.input.pointed().lit()?;
        if hit.action != *action || hit.rect.w <= 0.0 || hit.rect.h <= 0.0 {
            return None;
        }
        let s = self.wm.screen(output);
        Some(share(hit.rect, (self.input.pointer_pos().x as f32 - s.x, self.input.pointer_pos().y as f32 - s.y)))
    }
}

#[cfg(test)]
mod tests {
    use super::*;

    #[test]
    fn a_key_holds_its_dialogs_button_until_it_goes_up() {
        let mut p = ShellPresses::default();
        assert!(!p.holds_key(28));
        p.key = Some((28, KeyButton::ConfirmPower));
        assert!(p.holds_key(28) && !p.holds_key(1), "only Enter's release is the button's");
        let actions = [KeyButton::ConfirmPower, KeyButton::ClosePower, KeyButton::PasswordSubmit, KeyButton::PasswordCancel].map(KeyButton::action);
        assert_eq!(actions, [Action::ConfirmPower, Action::ClosePower, Action::PasswordSubmit, Action::PasswordCancel]);
        assert!(actions.iter().all(pressable), "every one is a glass button of its dialog");
    }
}
