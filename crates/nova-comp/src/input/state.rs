// SPDX-License-Identifier: FSL-1.1-ALv2
// Copyright (c) 2026 Sergey Nemesh <snemesh@gmail.com>
//! What [`InputState`] lends its neighbours: where the pointer is and what
//! it shows, the keys held, and the trackers other modules drive (presses
//! of glass buttons, what the pointer was given, the key that repeats).
//! Each tracker is a closed type, so `&mut` to it keeps its invariants.

use super::{pointer::PointerDevices, InputState, Keymap, SwallowedKeys};
use crate::{pointer::dnd_icon::DndIcon, pointer::focus::Pointed, chrome::press::ShellPresses, keyboard::system_keys::Repeat, keyboard::top_row::SleepKeyHold, dictation::trigger::KeyCapture};
use smithay::{input::pointer::CursorImageStatus, utils::{Logical, Point}};
use std::time::Instant;

impl InputState {
    pub fn pointer_pos(&self) -> Point<f64, Logical> {
        self.pointer_pos
    }

    /// The pointer is at `at` now (motion, a warp, an agent's hand).
    pub fn set_pointer_pos(&mut self, at: Point<f64, Logical>) {
        self.pointer_pos = at;
    }

    /// The cursor image the client under the pointer (or the shell) asked for.
    pub fn cursor_status(&self) -> &CursorImageStatus {
        &self.cursor_status
    }

    pub fn set_cursor_status(&mut self, status: CursorImageStatus) {
        self.cursor_status = status;
    }

    /// The icon of a Wayland app's drag, while it lasts.
    pub fn dnd_icon(&self) -> Option<&DndIcon> {
        self.dnd_icon.as_ref()
    }

    pub fn dnd_icon_mut(&mut self) -> Option<&mut DndIcon> {
        self.dnd_icon.as_mut()
    }

    /// A drag starts with `icon` (or none), or ends: returns the one before.
    pub fn set_dnd_icon(&mut self, icon: Option<DndIcon>) -> Option<DndIcon> {
        std::mem::replace(&mut self.dnd_icon, icon)
    }

    /// We draw our own cursor (backends with a real pointer).
    pub fn show_cursor(&self) -> bool {
        self.show_cursor
    }

    pub fn set_show_cursor(&mut self, show: bool) {
        self.show_cursor = show;
    }

    /// Last title-bar press, for double-click detection.
    pub fn last_click(&self) -> Option<(nova_core::WindowId, u32)> {
        self.last_click
    }

    pub fn set_last_click(&mut self, click: Option<(nova_core::WindowId, u32)>) {
        self.last_click = click;
    }

    /// How key presses count (`crate::keyboard::access`).
    pub fn access(&self) -> &crate::keyboard::access::Access {
        &self.access
    }

    pub fn access_mut(&mut self) -> &mut crate::keyboard::access::Access {
        &mut self.access
    }

    /// Last keyboard or pointer input.
    pub fn last_input(&self) -> Instant {
        self.last_input
    }

    /// Input came from a device that is not one of the session's own (a
    /// Remote Navision client): the session is in use, as with a key typed
    /// here, so it does not go idle and lock under the person's hands.
    pub fn note_input(&mut self) {
        self.last_input = Instant::now();
    }

    /// macOS mode: the physical ⌘ is held (or a dictation key acts as it).
    pub fn cmd_held(&self) -> bool {
        self.cmd_held
    }

    /// macOS mode: the physical Ctrl is held.
    pub fn ctrl_held(&self) -> bool {
        self.ctrl_held
    }

    /// Ctrl+Shift alone switching the layout ([`crate::keyboard::mod_switch`]).
    pub fn mod_switch_mut(&mut self) -> &mut crate::keyboard::mod_switch::ModSwitch {
        &mut self.mod_switch
    }

    /// An Apple keyboard is connected (drives the automatic Mac layout).
    pub fn apple_keyboard(&self) -> bool {
        self.apple_keyboard
    }

    pub fn set_apple_keyboard(&mut self, connected: bool) {
        self.apple_keyboard = connected;
    }

    /// Settings wait for a key press to assign as the dictation key.
    pub fn capturing_voice_key(&self) -> bool {
        self.voice_capture.is_some()
    }

    /// Start waiting for the dictation key (`Some`), or stop: returns the capture before.
    pub fn set_voice_capture(&mut self, capture: Option<KeyCapture>) -> Option<KeyCapture> {
        std::mem::replace(&mut self.voice_capture, capture)
    }

    /// Keys whose press the compositor kept from clients; their releases are kept too.
    pub fn swallowed_keys_mut(&mut self) -> &mut SwallowedKeys {
        &mut self.swallowed_keys
    }

    /// Shell shortcuts in effect (defaults and `settings.json`).
    pub fn keymap(&self) -> &Keymap {
        &self.keymap
    }

    pub fn set_keymap(&mut self, keymap: Keymap) {
        self.keymap = keymap;
    }

    /// What the pointer was last given (`crate::pointer::focus`).
    pub fn pointed(&self) -> &Pointed {
        &self.pointed
    }

    pub fn pointed_mut(&mut self) -> &mut Pointed {
        &mut self.pointed
    }

    /// Glass buttons held down or springing back (`crate::chrome::press`).
    pub fn presses(&self) -> &ShellPresses {
        &self.press
    }

    pub fn presses_mut(&mut self) -> &mut ShellPresses {
        &mut self.press
    }

    /// The level key held down, repeating (`crate::keyboard::system_keys`).
    pub fn repeat(&self) -> Option<&Repeat> {
        self.repeat.as_ref()
    }

    /// A key starts repeating (`Some`) or stops: returns the one before.
    pub fn set_repeat(&mut self, repeat: Option<Repeat>) -> Option<Repeat> {
        std::mem::replace(&mut self.repeat, repeat)
    }

    /// logind held off the sleep key while F6 is «Не беспокоить» (`crate::keyboard::top_row`).
    pub fn sleep_key_mut(&mut self) -> &mut SleepKeyHold {
        &mut self.sleep_key
    }

    /// The mice and trackpads that take Settings → Мышь и трекпад.
    pub fn pointer_devices_mut(&mut self) -> &mut PointerDevices {
        &mut self.pointer_devices
    }
}

