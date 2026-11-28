// SPDX-License-Identifier: FSL-1.1-ALv2
// Copyright (c) 2026 Sergey Nemesh <snemesh@gmail.com>
//! What a click on the shell's chrome does: a window's title bar, buttons
//! and edges, the desktops, the dock, the top bar and the panels; and the
//! headless backend's virtual pointer that clicks there in checks.

use crate::{
    input::{BTN_LEFT, BTN_RIGHT, DOUBLE_CLICK_MS},
    state::NovaState,
};
use crate::frame::clock::Redraw;
use nova_core::Command;
use nova_shell_ui::Action;
use smithay::{
    backend::input::ButtonState,
    input::pointer::{ButtonEvent, GrabStartData},
    utils::{Logical, Point},
};

impl NovaState {
    /// Returns `true` when a pointer grab was started.
    pub fn shell_action(&mut self, action: Action, event: &ButtonEvent) -> bool {
        let start = GrabStartData { focus: None, button: event.button, location: self.input.pointer_pos() };
        // A dock icon minimizes its app's window in front, or brings back
        // the minimized window of an app with nothing on screen.
        if let Some(sound) = crate::chrome::sounds::press_sound(&action) {
            self.ui_sound(sound, 0);
        }
        if self.minimize_click(&action) {
            return false;
        }
        match action {
            Action::Close(id) => self.exec(Command::Close(id)),
            Action::ToggleMaximize(id) => self.exec(Command::ToggleMaximize(id)),
            Action::Minimize(id) => self.exec(Command::Minimize(id)),
            Action::Grab(id) => {
                let double = self.input.last_click().is_some_and(|(w, t)| w == id && event.time.wrapping_sub(t) < DOUBLE_CLICK_MS);
                self.input.set_last_click(Some((id, event.time)));
                if double {
                    self.input.set_last_click(None);
                    self.exec(Command::ToggleMaximize(id));
                    return false;
                }
                self.exec(Command::Focus(id));
                self.begin_move(id, start, event.serial);
                return true;
            }
            Action::Tab(id) => {
                self.begin_tab_drag(id, start, event.serial);
                return true;
            }
            Action::CloseTab(id) => self.exec(Command::Close(id)),
            Action::NewTab(id) => self.new_tab(id),
            Action::ShowTab(id, _) => self.exec(Command::SelectTab(id)),
            Action::Resize(id, edge) => {
                self.exec(Command::Focus(id));
                return self.begin_resize(id, edge, start, event.serial);
            }
            Action::SwitchWorkspace(i) => self.exec(Command::SwitchWorkspace(i)),
            Action::ShowGame => self.game_show(),
            Action::Launch(cmd) => self.open_or_launch(cmd),
            Action::OpenFiles => self.open_files(None),
            Action::OpenEditor => self.open_editor(),
            Action::OpenMonitor => self.open_monitor(),
            Action::OpenBrain => self.open_brain(&[]),
            Action::PasswordSubmit => self.submit_password(),
            Action::PasswordCancel => self.answer_password(None),
            Action::Lock(a) => self.own_lock_click(a),
            Action::LockScreen => {
                self.close_power();
                self.lock_own();
            }
            Action::DevBuild => self.toast(crate::session::dev_build::NOTE),
            Action::StopRecording => self.screencast_stop(),
            Action::Unavailable(name) => self.toast(format!("{name}: появится в следующих версиях")),
            Action::FocusApp(app_id) => self.focus_app(&app_id),
            Action::OpenApps => self.open_apps(),
            Action::ToggleCommandBar | Action::CloseCommandBar | Action::CommandRow(_) | Action::Nova(_) => self.command_click(action),
            Action::NextLayout => self.next_layout(),
            Action::Settings(a) => self.settings_action(a),
            Action::Slide(key, track) => return self.begin_slide(key, track, start, event.serial),
            Action::Toggle(key) => {
                let on = self.toggle_setting(key);
                self.switch_sound(on);
            }
            Action::ToggleControl
            | Action::CloseControl
            | Action::System(_)
            | Action::Focus(_)
            | Action::Round(_)
            | Action::OpenSheet(_)
            | Action::CloseSheet
            | Action::JoinNetwork(_)
            | Action::JoinHidden => self.control_click(action),
            Action::OpenPop(kind) => self.open_pop(kind),
            Action::Agents(a) => self.agents_action(a),
            Action::Notice(a) => self.notice_action(a),
            Action::LaunchCard(a) => self.launch_card_action(a),
            Action::Music(a) => self.music_action(a),
            Action::ClosePop => self.close_pop(),
            Action::OpenPower => self.open_power(),
            Action::ClosePower => self.close_power(),
            Action::PickPower(action) => self.pick_power(action),
            Action::ConfirmPower => self.confirm_power(),
            Action::CancelRestart => {
                self.cancel_restart();
                self.frame.redraw(Redraw::Pointer);
            }
            Action::OpenWindowMenu => self.open_window_menu(),
            Action::CloseWindowMenu => self.close_window_menu(),
            Action::WindowMenu(item) => self.window_menu_pick(item),
            Action::Tray(id) => self.tray_click(id),
            Action::TrayMore(hidden) => self.tray_turn(hidden),
            Action::Pin(i) => self.pin_go(i),
            Action::TrayMenuItem(line) => self.tray_menu_item(line),
            Action::CloseTrayMenu => self.tray_close_open_menu(),
            // «Программы» and Settings are apps now: no panel to press in.
            Action::CloseApps | Action::LaunchApp(_) | Action::Apps(_) | Action::SettingsNav(_) | Action::FieldMenu(_) | Action::Noop | Action::Client(_) | Action::Layers(_) | Action::PinDrop => {}
        }
        false
    }

    /// The headless backend's virtual pointer (`nova-ctl pointer`): it moves
    /// to `pos` as a mouse would, and with `click` presses and releases the
    /// left button there; `hold` only presses it (`true`) or only lets it
    /// go (`false`), so a drag can move in between. Like a mouse, it is
    /// drawn from then on (and in screenshots asked to show it).
    pub fn virtual_pointer(&mut self, pos: Point<f64, Logical>, click: bool, hold: Option<bool>, right: bool) {
        self.input.set_show_cursor(true);
        let time = self.start.elapsed().as_millis() as u32;
        self.pointer_moved(pos, time);
        let button = if right { BTN_RIGHT } else { BTN_LEFT };
        if click || hold == Some(true) {
            self.pointer_button(button, ButtonState::Pressed, time);
        }
        if click || hold == Some(false) {
            self.pointer_button(button, ButtonState::Released, time);
        }
    }

    /// The headless backend's virtual keyboard (`nova-ctl keyboard`): keys
    /// go the way a keyboard device's do, 20 ms apart in event time.
    pub fn virtual_keyboard(&mut self, keys: &[nova_ipc::KeyStep]) {
        use smithay::{backend::input::KeyState, input::keyboard::Keycode};
        let mut time = self.start.elapsed().as_millis() as u32;
        for step in keys {
            let code = Keycode::new(step.code + 8);
            for down in step.down.map_or(vec![true, false], |d| vec![d]) {
                self.device_key(code, if down { KeyState::Pressed } else { KeyState::Released }, time);
                time += 20;
            }
        }
    }

    /// A dock icon of an app the dock has no place for: its window on this
    /// desktop comes forward, else its newest one, with the desktop it is on.
    fn focus_app(&mut self, app_id: &str) {
        let output = self.wm.desktop().active_output();
        let here = self.wm.desktop().output_placements(output).iter().rev().map(|p| p.id).find(|&id| self.wm.app_id(id) == app_id);
        let Some(id) = here.or_else(|| self.wm.desktop().all_windows().filter(|&id| self.wm.app_id(id) == app_id).max()) else {
            tracing::info!(app_id, "dock: no window of the app to bring forward");
            return;
        };
        let cmds = crate::windows::activate::activate(self.wm.desktop(), id);
        for cmd in cmds.iter().cloned() {
            self.exec(cmd);
        }
        // One line a click: what a click on the dock did, for when it seems
        // to do nothing (Battle.net, 2026-10-31).
        tracing::info!(app_id, ?id, ?cmds, focused = ?self.wm.desktop().focused(), "dock: the app's window comes forward");
    }
}
