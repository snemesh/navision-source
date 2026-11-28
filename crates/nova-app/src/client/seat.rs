// SPDX-License-Identifier: FSL-1.1-ALv2
// Copyright (c) 2026 Sergey Nemesh <snemesh@gmail.com>
//! The seat: keyboard and pointer as the app's [`Event`]s, and the
//! per-seat objects (clipboard device, text input) made with the first one.

use super::{text_input::TextInput, Client};
use crate::{input::{self, Mods}, Button, Event, ScrollSource};
use smithay_client_toolkit::{
    reexports::client::{
        protocol::{wl_keyboard::WlKeyboard, wl_pointer::WlPointer, wl_seat::WlSeat, wl_surface::WlSurface},
        protocol::wl_pointer::AxisSource,
        Connection, QueueHandle,
    },
    seat::{
        keyboard::{KeyEvent as XkbKeyEvent, KeyboardHandler, Keysym, Modifiers, RepeatInfo},
        pointer::{PointerEvent, PointerEventKind, PointerHandler, ThemeSpec},
        Capability, SeatHandler, SeatState,
    },
};

impl Client {
    pub(super) fn key(&mut self, event: XkbKeyEvent, repeat: bool) {
        let key = input::key_of(event.keysym);
        let text = input::typed(event.utf8);
        let key = crate::KeyEvent { key, mods: self.mods, text, repeat };
        if self.zoom_key(&key) {
            return;
        }
        self.event(Event::Key(key));
    }
}

impl SeatHandler for Client {
    fn seat_state(&mut self) -> &mut SeatState {
        &mut self.seat_state
    }

    fn new_seat(&mut self, _: &Connection, _: &QueueHandle<Self>, _: WlSeat) {}

    fn new_capability(&mut self, _: &Connection, qh: &QueueHandle<Self>, seat: WlSeat, capability: Capability) {
        if self.seat.is_none() {
            self.seat = Some(seat.clone());
            if let Some(manager) = &self.data_manager {
                self.data_device = Some(manager.get_data_device(qh, &seat));
            }
            if let Some(manager) = &self.text_manager {
                self.text_input = Some(TextInput::new(manager.get_text_input(&seat, qh, ())));
            }
        }
        match capability {
            Capability::Keyboard if self.keyboard.is_none() => {
                // Repeat is ours, by event times (`repeat.rs`), not sctk's timer.
                match self.seat_state.get_keyboard(qh, &seat, None) {
                    Ok(k) => self.keyboard = Some(k),
                    Err(err) => tracing::warn!(%err, "no keyboard"),
                }
            }
            Capability::Pointer if self.pointer.is_none() => {
                let cursor = self.compositor.create_surface(qh);
                match self.seat_state.get_pointer_with_theme(qh, &seat, self.shm.wl_shm(), cursor, ThemeSpec::default()) {
                    Ok(p) => self.pointer = Some(p),
                    Err(err) => tracing::warn!(%err, "no pointer"),
                }
            }
            _ => {}
        }
    }

    fn remove_capability(&mut self, _: &Connection, _: &QueueHandle<Self>, _: WlSeat, capability: Capability) {
        match capability {
            Capability::Keyboard => {
                if let Some(k) = self.keyboard.take() {
                    k.release();
                }
                self.repeat_stop();
            }
            Capability::Pointer => {
                if let Some(p) = self.pointer.take() {
                    p.pointer().release();
                }
            }
            _ => {}
        }
    }

    fn remove_seat(&mut self, _: &Connection, _: &QueueHandle<Self>, _: WlSeat) {}
}

impl KeyboardHandler for Client {
    fn enter(&mut self, _: &Connection, _: &QueueHandle<Self>, _: &WlKeyboard, surface: &WlSurface, serial: u32, _: &[u32], _: &[Keysym]) {
        if self.surface() == Some(surface) {
            self.serial = serial;
            self.focused = true;
            self.dirty = true;
            self.event(Event::Focus(true));
            self.access.window_focus(true);
        }
    }

    fn leave(&mut self, _: &Connection, _: &QueueHandle<Self>, _: &WlKeyboard, surface: &WlSurface, _: u32) {
        if self.surface() == Some(surface) {
            self.focused = false;
            self.mods = Mods::default();
            self.repeat_stop();
            self.dirty = true;
            self.event(Event::Focus(false));
            self.access.window_focus(false);
        }
    }

    fn press_key(&mut self, _: &Connection, _: &QueueHandle<Self>, _: &WlKeyboard, serial: u32, event: XkbKeyEvent) {
        self.serial = serial;
        self.repeat_press(&event);
        self.key(event, false);
    }

    fn release_key(&mut self, _: &Connection, _: &QueueHandle<Self>, _: &WlKeyboard, _: u32, event: XkbKeyEvent) {
        self.repeat_release(&event);
    }

    fn update_modifiers(&mut self, _: &Connection, _: &QueueHandle<Self>, _: &WlKeyboard, _: u32, modifiers: Modifiers, _: u32) {
        let mods = modifiers.into();
        // The held key's text was of the modifiers before: it stops, as on a Mac.
        if mods != self.mods {
            self.repeat_stop();
        }
        self.mods = mods;
    }

    fn update_repeat_info(&mut self, _: &Connection, _: &QueueHandle<Self>, _: &WlKeyboard, info: RepeatInfo) {
        self.repeat_info(info);
    }
}

impl PointerHandler for Client {
    fn pointer_frame(&mut self, conn: &Connection, _: &QueueHandle<Self>, _: &WlPointer, events: &[PointerEvent]) {
        for e in events {
            if self.surface() != Some(&e.surface) {
                continue;
            }
            // The window's px in `pointer_pos`, the app's in what it hears.
            let at = (e.position.0 as f32, e.position.1 as f32);
            let pos = self.to_app(at);
            match e.kind {
                PointerEventKind::Enter { .. } => {
                    self.pointer_icon = None;
                    self.pointer_pos = at;
                    self.event(Event::Motion { pos, mods: self.mods });
                }
                PointerEventKind::Leave { .. } => {
                    // Fingers that leave the window mid-scroll lift there: their
                    // stop goes to the window they are over now.
                    if let Some(time) = self.fingers.take() {
                        let pos = self.to_app(self.pointer_pos);
                        self.event(Event::Scroll { pos, dx: 0.0, dy: 0.0, mods: self.mods, source: ScrollSource::Finger, time, stop: true });
                    }
                    self.event(Event::Leave);
                }
                PointerEventKind::Motion { .. } => {
                    self.pointer_pos = at;
                    self.event(Event::Motion { pos, mods: self.mods });
                }
                PointerEventKind::Press { button, serial, time } => {
                    self.serial = serial;
                    self.button_serial = serial;
                    let clicks = self.clicks.press(button, at, time);
                    if Button::from_code(button) == Button::Left && self.strip_press(pos, clicks, serial) {
                        continue;
                    }
                    self.event(Event::Press { pos, button: Button::from_code(button), clicks, mods: self.mods });
                }
                PointerEventKind::Release { button, .. } => {
                    self.drag_refused();
                    self.event(Event::Release { pos, button: Button::from_code(button), mods: self.mods });
                }
                PointerEventKind::Axis { horizontal, vertical, source, time } => {
                    // In the app's px: what is under the fingers moves with them.
                    let z = self.zoom as f32;
                    let (dx, dy) = (horizontal.absolute as f32 / z, vertical.absolute as f32 / z);
                    let stop = horizontal.stop || vertical.stop;
                    if dx != 0.0 || dy != 0.0 || stop {
                        let source = scroll_source(source, stop);
                        self.fingers = (source == ScrollSource::Finger && !stop).then_some(time);
                        self.event(Event::Scroll { pos: self.to_app(self.pointer_pos), dx, dy, mods: self.mods, source, time, stop });
                    }
                }
            }
            if matches!(e.kind, PointerEventKind::Enter { .. } | PointerEventKind::Motion { .. }
                | PointerEventKind::Press { .. } | PointerEventKind::Release { .. }) {
                let icon = self.app.cursor(pos);
                if self.pointer_icon != Some(icon) {
                    if let Some(p) = &self.pointer {
                        if p.set_cursor(conn, icon).is_ok() {
                            self.pointer_icon = Some(icon);
                        }
                    }
                }
            }
        }
    }
}

/// How the app follows an axis frame: a wheel's notches glide, fingers
/// move one to one and coast on; an axis frame without a source is a
/// wheel's, unless it is the fingers' stop.
fn scroll_source(source: Option<AxisSource>, stop: bool) -> ScrollSource {
    match source {
        Some(AxisSource::Finger) => ScrollSource::Finger,
        Some(AxisSource::Continuous) => ScrollSource::Continuous,
        Some(AxisSource::Wheel | AxisSource::WheelTilt) => ScrollSource::Wheel,
        _ if stop => ScrollSource::Finger,
        _ => ScrollSource::Wheel,
    }
}

#[cfg(test)]
mod tests {
    use super::*;

    #[test]
    fn each_axis_source_scrolls_its_way() {
        assert_eq!(scroll_source(Some(AxisSource::Finger), false), ScrollSource::Finger);
        assert_eq!(scroll_source(Some(AxisSource::WheelTilt), false), ScrollSource::Wheel);
        assert_eq!(scroll_source(Some(AxisSource::Continuous), false), ScrollSource::Continuous);
        assert_eq!(scroll_source(None, false), ScrollSource::Wheel, "an old compositor's wheel");
        assert_eq!(scroll_source(None, true), ScrollSource::Finger, "a lone stop is the fingers'");
    }
}
