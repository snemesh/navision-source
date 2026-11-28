// SPDX-License-Identifier: FSL-1.1-ALv2
// Copyright (c) 2026 Sergey Nemesh <snemesh@gmail.com>
//! What the pointer lights up and presses in the shell, and how (the
//! prototype's `:hover` and `:active`): the compositor passes the hit under
//! the pointer in [`ShellInput::hover`], and [`highlights`] tells it which
//! hits look different there, so moving over the others needs no new
//! frame; [`pressable`] glass buttons come in [`ShellInput::pressed`].

use super::*;
use settings::PageAction;
use nova_paint::Press;

/// Whether the shell looks different while the pointer is on this action:
/// window controls, the buttons of the top bar, the dock and dialogs. The
/// title bar, resize bands and panels look the same.
pub fn highlights(action: &Action) -> bool {
    if let Action::Settings(a) = action {
        return a.highlights();
    }
    matches!(
        action,
        Action::Close(_)
            | Action::ToggleMaximize(_)
            | Action::Minimize(_)
            // A tab's pill, its × and the «+» after the tabs.
            | Action::Tab(_)
            | Action::CloseTab(_)
            | Action::NewTab(_)
            | Action::ShowTab(..)
            | Action::SwitchWorkspace(_)
            | Action::ShowGame
            | Action::NextLayout
            | Action::OpenPower
            | Action::OpenWindowMenu
            | Action::OpenPop(_)
            // The control centre's speaker: a disc of `--hover`.
            | Action::OpenSheet(ControlSheet::Sound)
            | Action::ToggleControl
            // The centre pill's search button; the command bar's rows (the
            // selection follows the pointer).
            | Action::ToggleCommandBar
            | Action::CommandRow(_)
            | Action::Nova(_)
            | Action::CloseSheet
            | Action::JoinNetwork(_)
            | Action::JoinHidden
            | Action::Focus(_)
            | Action::System(_)
            | Action::Round(_)
            | Action::Launch(_)
            | Action::OpenFiles
            | Action::OpenEditor
            | Action::OpenMonitor
            | Action::OpenBrain
            | Action::OpenApps
            | Action::Unavailable(_)
            | Action::FocusApp(_)
            | Action::Tray(_)
            | Action::TrayMore(_)
            | Action::Pin(_)
            | Action::DevBuild
            | Action::StopRecording
            | Action::Music(_)
            // Lines of a menu: the strong tile.
            | Action::TrayMenuItem(_)
            | Action::WindowMenu(_)
            // A program in «Программы»: `--hover` round its icon and name.
            | Action::LaunchApp(_)
            // The rows of an app's menu.
            | Action::Apps(AppsAction::Hide(_) | AppsAction::Unhide(_) | AppsAction::ShowHidden(_) | AppsAction::AskRemove(_))
            // Dialog buttons: the glass brightens.
            | Action::Agents(_)
            | Action::ConfirmPower
            | Action::ClosePower
            | Action::PasswordSubmit
            | Action::PasswordCancel
            | Action::Apps(AppsAction::ConfirmRemove | AppsAction::CancelRemove)
    )
}

// Settings' own say for themselves ([`SettingsAction::highlights`]).

/// Buttons lit by their action wherever they are laid: the dock's icons,
/// which a magnified dock lays out anew under the pointer each frame. The
/// same one lit at another place needs no new frame. Settings and Nova are
/// not: the top bar has buttons of them too, lit by their place.
pub fn lit_by_action(action: &Action) -> bool {
    matches!(
        action,
        Action::Launch(_) | Action::OpenFiles | Action::OpenEditor | Action::OpenMonitor | Action::OpenApps | Action::Unavailable(_) | Action::FocusApp(_)
    )
}

/// Glass buttons that light up from within while held and act when let go
/// over them, as on macOS (the kit's «Нажатие»): window controls and the
/// buttons of dialogs. Their light follows the pointer on them. Each action
/// names one button, so its light stays with it if the button moves (a
/// window maximized by its own button). Every other hit acts on press.
pub fn pressable(action: &Action) -> bool {
    if let Action::Settings(a) = action {
        return a.pressable();
    }
    matches!(
        action,
        Action::Close(_)
            | Action::CloseTab(_)
            | Action::NewTab(_)
            | Action::ToggleMaximize(_)
            | Action::Agents(_)
            | Action::Music(MusicAction::Previous | MusicAction::Next)
            | Action::ConfirmPower
            | Action::ClosePower
            | Action::PasswordSubmit
            | Action::PasswordCancel
            | Action::Apps(AppsAction::ConfirmRemove | AppsAction::CancelRemove)
            | Action::Nova(_)
    )
}

/// A [`pressable`] button held down or springing back.
#[derive(Debug, Clone, PartialEq)]
pub struct Pressed {
    pub action: Action,
    pub press: Press,
    /// A key pressed it (Enter, Esc): its light stays in the middle,
    /// wherever the pointer is.
    pub by_key: bool,
}

impl Ctx<'_, '_> {
    /// A glass button at `rect` right now: whether the pointer is on it,
    /// and how it is pressed, its light coming from the pointer while the
    /// pointer is on it, else from where it was last (a key's press, from
    /// the middle).
    pub(super) fn touch(&self, rect: RectF, action: &Action) -> (bool, Press) {
        let hovered = self.hovered(rect, action);
        let pressed = self.input.pressed.iter().find(|p| p.action == *action);
        let mut press = pressed.map_or(Press::REST, |p| p.press);
        if hovered && rect.w > 0.0 && rect.h > 0.0 && !pressed.is_some_and(|p| p.by_key) {
            let (x, y) = self.input.pointer;
            press.at = (((x - rect.x) / rect.w).clamp(0.0, 1.0), ((y - rect.y) / rect.h).clamp(0.0, 1.0));
        }
        (hovered, press)
    }

    /// The pointer is on this hit. The place tells apart two buttons of the
    /// same action (Settings in the top bar and in the dock).
    pub(super) fn hovered(&self, rect: RectF, action: &Action) -> bool {
        self.input.hover.is_some_and(|h| is_hit(h, rect, action))
    }

    /// `--hover` behind a hovered button of a bar: a capsule of `rect`.
    pub(super) fn hover_plate(&mut self, id: impl Into<String>, rect: RectF) {
        let fill = self.pal().hover;
        self.plate(id, rect, PlateStyle::fill(rect.h / 2.0, fill, fill));
    }
}


/// `h` is the hit of `action` at `rect` as laid out: the same place but for
/// how far its part has scrolled since (`chrome::scrolled` moves hits up and
/// down, and a menu over it, `chrome::popup`, moves too) — a hover there is
/// on the hit drawn, not on the layout's rect.
pub(super) fn is_hit(h: &Hit, rect: RectF, action: &Action) -> bool {
    h.action == *action && h.rect.x == rect.x && h.rect.w == rect.w && h.rect.h == rect.h
}

#[cfg(test)]
mod tests {
    use super::super::testkit::*;
    use super::*;

    #[test]
    fn dock_icons_are_lit_by_their_action_and_buttons_the_top_bar_shares_by_their_place() {
        let t = theme();
        let s = build(&input(&t, &[]), &mut Mono);
        for action in [Action::Settings(SettingsAction::Open), Action::OpenBrain] {
            assert!(!lit_by_action(&action), "{action:?}");
        }
        assert!(lit_by_action(&Action::OpenFiles) && lit_by_action(&Action::Launch("terminal")));
        // No button lit by its action has a second place.
        for h in s.hits.iter().filter(|h| lit_by_action(&h.action)) {
            assert_eq!(s.hits.iter().filter(|o| o.action == h.action).count(), 1, "{:?}", h.action);
        }
    }

    #[test]
    fn a_pressed_control_lights_up_under_the_pointer() {
        let t = theme();
        let ws = [win(1, true)];
        let close = build(&input(&t, &ws), &mut Mono).hits.into_iter().find(|h| h.action == Action::Close(WindowId(1))).unwrap();
        let pressed = [Pressed { action: close.action.clone(), press: Press { depth: 1.0, light: 1.0, at: (0.9, 0.9) }, by_key: false }];
        // The pointer a quarter of the way into the control.
        let pointer = (close.rect.x + close.rect.w / 4.0, close.rect.y + close.rect.h / 4.0);
        let held = build(&ShellInput { hover: Some(&close), pointer, pressed: &pressed, ..input(&t, &ws) }, &mut Mono);
        let style = plate_style(&held, "w1-close");
        assert_eq!(style.spot_at, (0.25, 0.25));
        assert!(style.grow > 1.0 && style.spot.a > 0.42, "pressed and hovered: {style:?}");
        assert!(held.hits.contains(&close), "it is hit where it was laid out");
        // The pointer went off it: the light stays where it last was.
        let off = build(&ShellInput { pressed: &pressed, ..input(&t, &ws) }, &mut Mono);
        assert_eq!(plate_style(&off, "w1-close").spot_at, (0.9, 0.9));
        // Only the button pressed changes.
        assert_eq!(plate_style(&off, "w1-max"), plate_style(&build(&input(&t, &ws), &mut Mono), "w1-max"));
        // Pressed by a key, it is lit from the middle under the pointer too.
        let key = [Pressed { press: Press { at: (0.5, 0.5), ..pressed[0].press }, by_key: true, ..pressed[0].clone() }];
        let keyed = build(&ShellInput { hover: Some(&close), pointer, pressed: &key, ..input(&t, &ws) }, &mut Mono);
        assert_eq!(plate_style(&keyed, "w1-close").spot_at, (0.5, 0.5));
    }

    #[test]
    fn only_glass_buttons_wait_for_the_release() {
        assert!(pressable(&Action::Close(WindowId(1))) && pressable(&Action::ConfirmPower));
        assert!(!pressable(&Action::Grab(WindowId(1))), "a title bar drags at once");
        assert!(!pressable(&settings::KeyboardAction::Layout(0).into()) && !pressable(&Action::Settings(SettingsAction::Open)));
        for a in [Action::Close(WindowId(1)), Action::ToggleMaximize(WindowId(1)), Action::ClosePower, Action::ConfirmPower, Action::PasswordSubmit, Action::PasswordCancel, settings::MonitorAction::Keep.into(), settings::MonitorAction::Revert.into(), Action::Apps(AppsAction::ConfirmRemove), Action::Apps(AppsAction::CancelRemove)] {
            assert!(pressable(&a), "{a:?} waits for the release");
            assert!(highlights(&a), "{a:?} lights up under the pointer too, or its release is never over it");
        }
    }
}
