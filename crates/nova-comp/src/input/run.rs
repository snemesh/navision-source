// SPDX-License-Identifier: FSL-1.1-ALv2
// Copyright (c) 2026 Sergey Nemesh <snemesh@gmail.com>
//! What a shell shortcut does, once the keyboard path caught it.

use crate::frame::clock::Redraw;
use super::Shortcut;
use crate::state::NovaState;
use nova_core::{Command, WindowState};
use smithay::backend::session::Session;
use nova_shell_ui::ShotKind;
use nova_theme::Mode;

impl NovaState {
    pub fn run_shortcut(&mut self, s: Shortcut) {
        if !self.command_bar_gate(s) {
            return;
        }
        let focused = self.wm.desktop().focused();
        match s {
            Shortcut::VoiceSave => {
                if self.voice.store_typed_key() {
                    self.frame.redraw(Redraw::Keys);
                }
            }
            Shortcut::VoicePaste => self.paste_voice_key(),
            Shortcut::VoiceNoop => {}
            Shortcut::SpeechField => self.field_shortcut(),
            Shortcut::VoiceCancel => {
                if self.voice.editing_key() { self.voice.discard_key(); }
                else { self.voice.cancel(); }
                self.frame.redraw(Redraw::Keys);
            }
            Shortcut::Tile => self.exec(Command::ToggleTiling),
            Shortcut::Tiling(key) => self.tiling_key(key, focused),
            Shortcut::System(key, evdev) => self.system_key(key, evdev),
            Shortcut::TopRow(key) => self.top_key(key),
            Shortcut::Desk(i) => self.exec(Command::SwitchWorkspace(i)),
            Shortcut::Pin(i) => self.pin_go(i),
            Shortcut::DeskStep { right } => self.desk_step(right),
            Shortcut::MoveToDesk(i) => {
                if let Some(id) = focused {
                    self.exec(Command::MoveToWorkspace { id, workspace: i });
                }
            }
            Shortcut::Terminal => self.spawn("terminal"),
            Shortcut::NewTab => {
                if let Some(id) = focused {
                    self.new_tab(id);
                }
            }
            Shortcut::Tab { next } => {
                if let Some(id) = focused {
                    self.step_tab(id, next);
                }
            }
            Shortcut::Close => {
                if let Some(id) = focused {
                    self.exec(Command::Close(id));
                }
            }
            Shortcut::Maximize => {
                if let Some(id) = focused {
                    // A fullscreen window has no maximize of its own to show: leave fullscreen.
                    let fullscreen = self.wm.desktop().window(id).is_some_and(|w| w.state == WindowState::Fullscreen);
                    self.exec(if fullscreen { Command::ToggleFullscreen(id) } else { Command::ToggleMaximize(id) });
                }
            }
            Shortcut::Minimize => {
                if let Some(id) = focused {
                    self.exec(Command::Minimize(id));
                }
            }
            Shortcut::Fullscreen => {
                if let Some(id) = focused {
                    self.exec(Command::ToggleFullscreen(id));
                }
            }
            Shortcut::FocusNext => self.exec(Command::FocusNext),
            Shortcut::ToggleTheme => self.set_theme(if self.shell.mode() == Mode::Light { crate::settings::ThemeChoice::Dark } else { crate::settings::ThemeChoice::Light }),
            Shortcut::ClosePower => self.close_power(),
            Shortcut::CloseTrayMenu => self.tray_close_open_menu(),
            Shortcut::CloseWindowMenu => self.close_window_menu(),
            Shortcut::Quit => {
                tracing::info!("quit requested from keyboard");
                self.loop_signal.stop();
            }
            Shortcut::OpenSettings => self.open_settings(),
            Shortcut::NextLayout => self.next_layout(),
            Shortcut::ToggleControl => self.toggle_control(),
            Shortcut::Control(k) => self.control_key(k),
            Shortcut::OpenBrain => self.open_brain(&[]),
            Shortcut::CommandBar => self.toggle_command_bar(),
            Shortcut::PasswordNoop | Shortcut::CommandBarKey | Shortcut::KeyUp => {}
            Shortcut::ButtonDown(button, evdev) => self.press_key(button, evdev),
            Shortcut::ButtonUp(evdev) => self.release_key(evdev),
            Shortcut::ShotScreen => self.shot_screens(),
            Shortcut::ShotArea => self.shot_open(ShotKind::Quick),
            Shortcut::ShotText => self.shot_open_text(),
            Shortcut::ShotPanel => self.shot_open(ShotKind::Panel),
            Shortcut::Game => self.game_show(),
            Shortcut::Lock => self.lock_own(),
            Shortcut::Vt(n) => {
                if let Some(session) = self.session.libseat() {
                    if let Err(err) = session.change_vt(n) {
                        tracing::warn!(?err, n, "cannot switch VT");
                    }
                }
            }
        }
    }
}
