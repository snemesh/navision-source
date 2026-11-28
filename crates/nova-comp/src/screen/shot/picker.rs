// SPDX-License-Identifier: FSL-1.1-ALv2
// Copyright (c) 2026 Sergey Nemesh <snemesh@gmail.com>
//! The picker: opening and closing it, its keys and modes, and what a
//! pick does (a capture now or after the timer, or the share answer).

use crate::frame::clock::Redraw;
use super::*;

use super::geometry::default_area;
use smithay::{desktop::PopupPointerGrab, input::pointer::PointerHandle};

/// The pointer is held by a window's open menu (an xdg popup's grab), not
/// by a drag or a held click.
fn holds_menu(pointer: &PointerHandle<NovaState>) -> bool {
    pointer.with_grab(|_, grab| grab.downcast_ref::<PopupPointerGrab<NovaState>>().is_some()).unwrap_or(false)
}

impl NovaState {
    /// ⇧⊞4 ([`ShotKind::Quick`]) and ⇧⊞5 ([`ShotKind::Panel`]): the picker
    /// over every screen.
    pub fn shot_open(&mut self, kind: ShotKind) {
        if self.lock.hides_desktop() || self.shot.picker.as_ref().is_some_and(|p| p.kind == kind) {
            return;
        }
        // Before the crosshair: what the user pointed at. Another picker
        // open already keeps it from its own start.
        let pointed = match &self.shot.picker {
            Some(p) => p.pointed.clone(),
            None => self.input.show_cursor().then(|| Pointed::now(self)),
        };
        self.shot_close();
        self.shot.countdown = None;
        self.shot.hot = None;
        // A button held as the last panel closed (Esc) is not held in this
        // one; a key that held it only has its release kept from clients.
        self.shot.presses = Default::default();
        let output = self.wm.desktop().active_output();
        let (mode, area) = match kind {
            ShotKind::Quick => (ShotMode::Area, None),
            ShotKind::Panel => {
                let last = self.shot.last_area.filter(|(o, _)| self.wm.head(*o).is_some());
                (self.shot.last_mode.unwrap_or(ShotMode::Area), Some(last.unwrap_or_else(|| (output, default_area(self.wm.screen(output))))))
            }
            ShotKind::Share => (ShotMode::Screen, None),
        };
        self.shot.picker = Some(Picker { kind, mode, area, window: None, output, client: None, hint: None, max_size: None, drag: None, pointed, text: false, record: kind == ShotKind::Panel && self.shot.last_record });
        // The windows lose the pointer: what is under it is the picker's now.
        // A window holding it (a drag, a held click) lets go, or it would
        // keep the pointer, and its cursor, from the picker. An open menu
        // keeps its grab, so it stays open and gets into the picture: the
        // picker takes the buttons over it ([`Self::shot_picking`]).
        if let Some(pointer) = self.seat.get_pointer().filter(|p| p.is_grabbed() && !holds_menu(p)) {
            let time = self.start.elapsed().as_millis() as u32;
            pointer.unset_grab(self, smithay::utils::SERIAL_COUNTER.next_serial(), time);
        }
        self.input.set_cursor_status(CursorImageStatus::default_named());
        self.repick_pointer();
        self.frame.redraw(Redraw::Shot);
    }

    /// The picker is open: it has the buttons, under a menu's grab too.
    pub(crate) fn shot_picking(&self) -> bool {
        self.shot.picker.is_some()
    }

    /// The share picker for a client of the control socket (the portal's
    /// chooser): the answer goes to it.
    pub fn shot_share(&mut self, client: u64) -> Result<(), String> {
        if self.lock.hides_desktop() {
            return Err("the session is locked".into());
        }
        if self.shot.picker.as_ref().is_some_and(|p| p.client.is_some()) {
            return Err("another program is choosing what to share".into());
        }
        self.shot_open(ShotKind::Share);
        match &mut self.shot.picker {
            Some(p) => {
                p.client = Some(client);
                Ok(())
            }
            None => Err("the picker cannot be shown".into()),
        }
    }

    /// An agent asks the user to capture something (`pick_shot`): the
    /// picker as ⇧⊞4 opens it, with `hint` on top; the capture is kept as
    /// the user's and goes back to the agent.
    pub fn shot_ask(&mut self, client: u64, mode: nova_ipc::PickMode, hint: Option<String>, max_size: Option<u32>) -> Result<(), String> {
        if self.lock.hides_desktop() {
            return Err("the session is locked".into());
        }
        if self.shot.picker.as_ref().is_some_and(|p| p.client.is_some()) {
            return Err("the user is already picking something for another program".into());
        }
        self.shot_open(ShotKind::Quick);
        let Some(p) = &mut self.shot.picker else { return Err("the picker cannot be shown".into()) };
        p.mode = match mode {
            nova_ipc::PickMode::Area => ShotMode::Area,
            nova_ipc::PickMode::Window => ShotMode::Window,
            nova_ipc::PickMode::Screen => ShotMode::Screen,
        };
        p.client = Some(client);
        p.hint = hint.map(|h| h.trim().chars().take(160).collect()).filter(|h: &String| !h.is_empty());
        p.max_size = max_size;
        self.shot_motion(self.input.pointer_pos());
        Ok(())
    }

    /// The share picker waits to answer this client.
    pub fn shot_waits_for(&self, client: u64) -> bool {
        self.shot.picker.as_ref().is_some_and(|p| p.client == Some(client))
    }

    /// The client of the share picker went away: so does the picker.
    pub fn shot_forget(&mut self, client: u64) {
        if self.shot.picker.as_ref().is_some_and(|p| p.client == Some(client)) {
            self.shot.picker = None;
            self.frame.redraw(Redraw::Shot);
            self.shot_release_hover();
        }
    }

    /// Close the picker; a program waiting for the share picker hears that
    /// the user cancelled.
    pub fn shot_close(&mut self) {
        let Some(p) = self.shot.picker.take() else { return };
        self.shot.hot = None;
        self.shot_loupe_reset();
        if p.kind == ShotKind::Panel {
            self.shot.last_mode = Some(p.mode);
            self.shot.last_record = p.record;
        }
        if p.kind != ShotKind::Share {
            self.shot.last_area = p.area.filter(|(_, r)| r.w >= AREA_MIN && r.h >= AREA_MIN).or(self.shot.last_area);
        }
        if let Some(client) = p.client {
            self.ipc_reply(client, Message::Error { message: "the user cancelled".into() });
        }
        self.frame.redraw(Redraw::Shot);
        if !self.shot.held {
            self.shot_release_hover();
        }
    }

    /// A key press while the picker or a countdown is on: Esc closes (or
    /// stops the countdown), Space switches between an area (or the
    /// screen) and a window, Enter takes. Esc and Enter press the panel's
    /// close and «Снять» (or «Показать»), which act when the key goes up
    /// ([`Self::shot_key_up`]). The picker takes every key; a countdown
    /// only Esc. Returns whether the key was used.
    pub fn shot_key(&mut self, evdev: u32) -> bool {
        const ESC: u32 = 1;
        const ENTER: u32 = 28;
        const SPACE: u32 = 57;
        const KP_ENTER: u32 = 96;
        if self.shot.picker.is_none() {
            if evdev == ESC && self.shot.countdown.take().is_some() {
                self.frame.redraw(Redraw::Shot);
                return true;
            }
            return false;
        }
        match evdev {
            ESC => self.shot_key_down(ShotHit::Close, evdev),
            SPACE => self.shot_toggle_mode(),
            ENTER | KP_ENTER => self.shot_key_down(ShotHit::Capture, evdev),
            _ => {}
        }
        true
    }

    /// A key that skips the steps of physical keyboards (an agent's): the
    /// picker takes it as it takes a keyboard's, and keeps its release
    /// from clients. Returns whether the key was used.
    pub fn shot_takes_key(&mut self, evdev: u32, pressed: bool) -> bool {
        if !pressed {
            return self.shot_key_up(evdev) || self.input.swallowed_keys_mut().release(evdev);
        }
        if self.lock.hides_desktop() || self.password_shown() || !self.shot_key(evdev) {
            return false;
        }
        self.input.swallowed_keys_mut().press(evdev);
        true
    }

    pub(super) fn shot_toggle_mode(&mut self) {
        let Some(p) = &mut self.shot.picker else { return };
        if p.drag.is_some() {
            return;
        }
        p.mode = match (p.kind, p.mode) {
            (ShotKind::Share, ShotMode::Window) => ShotMode::Screen,
            (ShotKind::Share, _) => ShotMode::Window,
            (_, ShotMode::Window) => ShotMode::Area,
            _ => ShotMode::Window,
        };
        self.shot_motion(self.input.pointer_pos());
        self.frame.redraw(Redraw::Shot);
    }

    /// A mode of the panel: a picture's, or a recording's (`record`).
    pub(super) fn shot_set_mode(&mut self, mode: ShotMode, record: bool) {
        let Some(p) = &mut self.shot.picker else { return };
        p.mode = mode;
        p.record = record;
        if mode == ShotMode::Area && p.area.is_none() {
            let output = p.output;
            p.area = Some((output, default_area(self.wm.screen(output))));
        }
        self.shot_motion(self.input.pointer_pos());
        self.frame.redraw(Redraw::Shot);
    }

    /// Enter or «Снять»: what the mode points at.
    pub(super) fn shot_commit(&mut self) {
        let Some(p) = &self.shot.picker else { return };
        let pos = self.input.pointer_pos();
        let take = match p.mode {
            ShotMode::Screen => Some(Take::Output(self.wm.desktop().output_at(pos.x, pos.y).unwrap_or(p.output))),
            ShotMode::Window => p.window.or_else(|| self.wm.desktop().focused()).map(|id| self.shot_window_take(id)),
            ShotMode::Area => p.area.filter(|(_, r)| r.w >= 1.0 && r.h >= 1.0).map(|(o, r)| Take::Region(o, r)),
        };
        if let Some(take) = take {
            self.shot_pick(take);
        }
    }

    /// The picker picked: share it, or take it now or after the panel's timer.
    pub(super) fn shot_pick(&mut self, take: Take) {
        let Some(p) = &self.shot.picker else { return };
        if p.kind == ShotKind::Share {
            return self.shot_answer(take);
        }
        if p.text {
            self.shot_close();
            return self.shot_read_area(take);
        }
        let record = p.record;
        let timer = match (record, p.kind) {
            (true, _) => self.settings.recording().timer,
            (false, ShotKind::Panel) => self.settings.screenshots().timer,
            _ => 0,
        };
        if record && timer == 0 {
            self.shot_close();
            return self.screencast_start(take);
        }
        // After a countdown the pointer is wherever the user moved it.
        let pointer = if timer > 0 { None } else { p.pointed.clone() };
        if let Take::Region(o, r) = take {
            self.shot.last_area = Some((o, r));
        }
        // An agent waits for this capture: it hears of it once it is saved.
        let reply = self.shot.picker.as_mut().filter(|_| !record).and_then(|p| p.client.take().map(|c| (c, p.max_size.unwrap_or(REPLY_SIZE))));
        // Taken now, it shows what the picker kept as it was.
        self.shot.held = reply.is_some() || timer == 0;
        self.shot_close();
        if reply.is_some() {
            self.shot_take(take, true, None, reply, pointer);
            return self.shot_hold_nothing_coming();
        }
        if timer > 0 {
            let output = self.take_output(take).unwrap_or_else(|| self.wm.desktop().active_output());
            let total = Duration::from_secs(timer.into());
            self.shot.countdown = Some(Countdown { take, output, total, until: Instant::now() + total, shown: timer, record });
            self.frame.redraw(Redraw::Shot);
            return;
        }
        self.shot_take(take, true, None, None, pointer);
        self.shot_hold_nothing_coming();
    }

    /// The capture was refused: nothing will end the hold.
    fn shot_hold_nothing_coming(&mut self) {
        if self.shot.held && self.shot.pending.is_empty() {
            self.shot_release_hover();
        }
    }

    /// The share picker's answer: a monitor's name or a window's handle in
    /// ext-foreign-toplevel-list, which the portal shares by.
    pub(super) fn shot_answer(&mut self, take: Take) {
        let Some(p) = self.shot.picker.take() else { return };
        let picked = match take {
            Take::Output(o) => self.wm.head(o).map(|h| Message::Picked { output: Some(h.output.name()), window: None }),
            Take::Window { id, .. } => self.toplevel_identifier(id).map(|w| Message::Picked { output: None, window: Some(w) }),
            Take::Region(..) => None,
        };
        let msg = picked.unwrap_or_else(|| Message::Error { message: "nothing to share there".into() });
        if let Some(client) = p.client {
            self.ipc_reply(client, msg);
        }
        self.frame.redraw(Redraw::Shot);
        self.repick_pointer();
    }
}
