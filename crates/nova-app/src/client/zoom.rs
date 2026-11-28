// SPDX-License-Identifier: FSL-1.1-ALv2
// Copyright (c) 2026 Sergey Nemesh <snemesh@gmail.com>
//! The window's zoom ([`crate::zoom`]) on the Wayland side: the window's
//! logical px and the app's apart. The app lays out `size / zoom` and hears
//! positions divided by the zoom; the frame is drawn at `scale × zoom`, and
//! what goes out to the compositor (the title strip, the smallest size, the
//! field for the input method, the tree for agents) is multiplied back.
//! The zoom shown ([`Client::zoom`]) is the chosen one, lowered in a window
//! too narrow for it ([`zoom::fit`]).

use super::Client;
use crate::{zoom, Event, KeyEvent, RectF, Strip};
use smithay_client_toolkit::reexports::calloop::ping;
use std::sync::Arc;

/// The zoom chosen for the window and its way to and from the settings file.
pub(super) struct Zooming {
    chosen: f64,
    sync: zoom::Sync,
    /// Started with the first key ([`zoom::keeper`]).
    keeper: Option<zoom::keeper::Keeper>,
}

impl Default for Zooming {
    fn default() -> Self {
        Zooming { chosen: 1.0, sync: zoom::Sync::new(1.0), keeper: None }
    }
}

impl Client {
    /// The window zooms at all: the app takes part and its size is its own.
    fn zooms(&self) -> bool {
        self.app.zooms() && !self.config.fixed
    }

    /// The zoom of the settings file, as the window opens (read once,
    /// a small file, as the look is); or the old zoom file's, kept in the
    /// settings from now on ([`zoom::legacy`]).
    pub(super) fn load_zoom(&mut self) {
        if !self.zooms() {
            return;
        }
        let settings = std::fs::read_to_string(&self.settings).unwrap_or_default();
        let file = zoom::of(&settings, self.config.app_id);
        self.zooming.sync = zoom::Sync::new(file);
        self.zooming.chosen = file;
        if zoom::kept(&settings, self.config.app_id).is_none() {
            let old = std::fs::read_to_string(zoom::legacy::path(&self.settings)).ok();
            if let Some(old) = old.and_then(|t| zoom::legacy::of(&t, self.config.app_id)) {
                self.zooming.chosen = old;
                self.ask_to_keep(old);
            }
        }
        self.zoom = self.zooming.chosen;
    }

    /// The settings file was read anew: its zoom for the app, if Settings
    /// chose one ([`zoom::Sync::file`]).
    pub(super) fn follow_zoom(&mut self, settings: &str) {
        if !self.zooms() {
            return;
        }
        if let Some(next) = self.zooming.sync.file(zoom::of(settings, self.config.app_id)) {
            self.choose_zoom(next);
        }
    }

    /// A position in the window in the app's px.
    pub(super) fn to_app(&self, pos: (f32, f32)) -> (f32, f32) {
        let z = self.zoom as f32;
        (pos.0 / z, pos.1 / z)
    }

    /// A rect of the app's in the window's px.
    pub(super) fn to_window(&self, r: RectF) -> RectF {
        let z = self.zoom as f32;
        RectF { x: r.x * z, y: r.y * z, w: r.w * z, h: r.h * z }
    }

    /// The window's body size in the app's px.
    pub(super) fn app_size(&self) -> (f32, f32) {
        let z = self.zoom as f32;
        (self.size.0 as f32 / z, self.size.1 as f32 / z)
    }

    /// The title strip as the app sees it.
    pub(super) fn app_strip(&self) -> Option<Strip> {
        let z = self.zoom as f32;
        self.strip.map(|s| Strip { height: s.height / z, controls: s.controls / z })
    }

    /// The strip's height the compositor is asked for: the app's, zoomed.
    pub(super) fn strip_height(&self, asked: u32) -> u32 {
        (asked as f64 * self.zoom).round() as u32
    }

    /// The smallest window: the app's smallest body at the chosen zoom.
    pub(super) fn min_window(&self, min: (u32, u32)) -> (u32, u32) {
        let z = |v: u32| (v as f64 * self.zooming.chosen).ceil() as u32;
        (z(min.0), z(min.1))
    }

    /// ⌘+, ⌘− or ⌘0 in an app that zooms: whether the key was taken.
    pub(super) fn zoom_key(&mut self, key: &KeyEvent) -> bool {
        if !self.zooms() {
            return false;
        }
        let Some(step) = zoom::Step::of(key.key, key.mods) else { return false };
        let next = zoom::after(self.zooming.chosen, step);
        if (next - self.zooming.chosen).abs() > 1e-6 {
            self.choose_zoom(next);
            self.ask_to_keep(next);
        }
        true
    }

    /// Send `zoom` to be kept in the settings file; the answer comes back
    /// to the window's loop.
    fn ask_to_keep(&mut self, zoom: f64) {
        if self.zooming.keeper.is_none() {
            // Its own wake-up: the answers are the window's, not the app's.
            let made = ping::make_ping().map_err(|e| e.to_string()).and_then(|(ping, source)| {
                self.handle.insert_source(source, |_, _, c: &mut Client| c.zoom_answers()).map_err(|e| e.error.to_string())?;
                Ok(ping)
            });
            match made {
                Ok(ping) => {
                    let wake: crate::Waker = Arc::new(move || ping.ping());
                    let legacy = zoom::legacy::path(&self.settings);
                    self.zooming.keeper = Some(zoom::keeper::Keeper::new(self.config.app_id, legacy, wake));
                }
                Err(err) => {
                    tracing::warn!(%err, "zoom: not kept in the settings, no wake-up for the answers");
                    return;
                }
            }
        }
        if let Some(keeper) = &self.zooming.keeper {
            keeper.keep(zoom);
            self.zooming.sync.asked(zoom);
        }
    }

    /// The compositor answered for zooms sent ([`zoom::Sync::sent`]).
    fn zoom_answers(&mut self) {
        let answers = self.zooming.keeper.as_ref().map(|k| k.answers()).unwrap_or_default();
        for (zoom, kept) in answers {
            if let Some(next) = self.zooming.sync.sent(zoom, kept) {
                self.choose_zoom(next);
            }
        }
    }

    /// The window is to show `chosen` (as far as its size lets it).
    fn choose_zoom(&mut self, chosen: f64) {
        self.zooming.chosen = chosen;
        if let Some(window) = &self.window {
            let (min, _) = self.config.size_limits();
            // Goes with the next frame's commit.
            window.set_min_size(Some(self.min_window(min)));
        }
        self.fit_zoom();
    }

    /// The window's size or the chosen zoom changed: show the zoom that
    /// fits ([`zoom::fit`]). Called from the configure, before drawing.
    pub(super) fn fit_zoom(&mut self) {
        if !self.zooms() {
            return;
        }
        let (min, _) = self.config.size_limits();
        let next = zoom::fit(self.zooming.chosen, self.size, min);
        if (next - self.zoom).abs() > 1e-6 {
            self.show_zoom(next);
        }
    }

    /// Show the window at `zoom` from the next frame.
    fn show_zoom(&mut self, next: f64) {
        tracing::info!(zoom = next, chosen = self.zooming.chosen, app = self.config.app_id, "zoom");
        self.zoom = next;
        self.dirty = true;
        if let (Some(frame), Some(asked)) = (&self.frame, self.config.strip) {
            frame.set_strip(self.strip_height(asked));
        }
        // The app hears the pointer where it now is in its px.
        let pos = self.to_app(self.pointer_pos);
        self.event(Event::Motion { pos, mods: self.mods });
    }
}
