// SPDX-License-Identifier: FSL-1.1-ALv2
// Copyright (c) 2026 Sergey Nemesh <snemesh@gmail.com>
//! A window's size changes in one frame with its content: its frame,
//! shadow and glass are drawn at the size its client committed, not the
//! size the domain asked for, until the client answers that configure.
//! A client hears one new size at a time and at most one per frame on
//! screen (the next goes out with its frame callbacks), so a fast pointer
//! never buries it in configures, and a slow one keeps its old frame with
//! its last buffer instead of a stretched or cut one.
//!
//! This is the resize transaction of niri (`Mapped::configure_intent`,
//! rendering at the committed size) and Mutter/KWin (the frame follows
//! the buffer that answered the configure), for one window at a time; the
//! state is [`sizing`]'s, without Wayland. X11 windows go on as before:
//! Smithay's X11 window manager has no `_NET_WM_SYNC_REQUEST` to wait on.

mod sizing;

pub use sizing::{Anchor, Counts, Sizes};

use crate::{windows::decor, state::NovaState, windows::wm::WindowManager};
use nova_core::{Command, Effect, Placement, WindowId};
use nova_shell_ui::Edge;
use smithay::{desktop::Window, utils::Serial, wayland::compositor::with_states, wayland::shell::xdg::XdgToplevelSurfaceData};
use std::time::Instant;

pub type WindowSizes = Sizes<Serial>;

impl WindowManager {
    /// `p` as it is drawn: a window whose content is not yet the size
    /// asked keeps the frame that fits what it committed, at the sides
    /// that stay put.
    pub fn shown(&self, mut p: Placement) -> Placement {
        let Some(anchor) = self.sizes().unsynced(p.id) else { return p };
        let Some(size) = self.window(p.id).map(content_size).filter(|s| s.0 > 0 && s.1 > 0) else { return p };
        p.frame = sizing::shown(p.frame, decor::frame_size(size, self.decor(p.id, p.framed)), anchor);
        p
    }

    /// Whether a configure of content `size` (frame `frame`) may go to
    /// window `id` now; otherwise it goes once the window answered the
    /// one in flight.
    pub(crate) fn may_ask(&mut self, id: WindowId, size: (i32, i32), frame: (f32, f32)) -> bool {
        self.sizes_mut().want(id, size, frame)
    }

    /// A configure of content `size` went to window `id` as `serial`.
    pub(crate) fn asked(&mut self, id: WindowId, serial: Serial, size: (i32, i32)) {
        let Some(committed) = self.window(id).map(content_size) else { return };
        self.sizes_mut().sent(id, serial, size, committed, Instant::now());
    }
}

/// The size of what `w` committed (its window geometry).
fn content_size(w: &Window) -> (i32, i32) {
    let s = w.geometry().size;
    (s.w, s.h)
}

impl NovaState {
    /// The user started dragging `edge` of window `id`: its client hears
    /// it is being resized (xdg_toplevel's resizing state, so GTK and
    /// others skip work a final size needs) with the first new size.
    pub fn resize_began(&mut self, id: WindowId, edge: Edge) {
        self.wm.sizes_mut().begin(id, edge);
    }

    /// The drag ended: the client hears it is no longer being resized.
    pub fn resize_ended(&mut self, id: WindowId) {
        self.wm.sizes_mut().end(id);
        self.wm.reconfigure(id);
    }

    /// Window `id` committed: what that means for its size.
    pub fn size_committed(&mut self, id: WindowId) -> sizing::Committed {
        let Some(w) = self.wm.window(id) else { return sizing::Committed::default() };
        let Some(toplevel) = w.toplevel() else { return sizing::Committed::default() };
        let size = content_size(w);
        let current = with_states(toplevel.wl_surface(), |states| {
            states.data_map.get::<XdgToplevelSurfaceData>().and_then(|d| d.lock().ok().and_then(|d| d.current_serial))
        });
        self.wm.sizes_mut().committed(id, size, |asked| current.is_some_and(|c| c.is_no_older_than(asked)), Instant::now())
    }

    /// The client of floating window `id` committed content whose frame
    /// is `frame`: the frame follows it, the sides `anchor` names staying
    /// where they are (the right edge, while the left one is dragged).
    /// A window not shown yet (`opening`) keeps its middle instead: its app
    /// picked its own size for its first buffer.
    pub fn content_resized(&mut self, id: WindowId, frame: (f32, f32), anchor: Anchor, opening: bool) -> Vec<Effect> {
        let before = self.wm.desktop().frame(id);
        let mut fx = self.wm.desktop_mut().apply(Command::ContentResized { id, frame });
        let (Some(b), Some(a)) = (before, self.wm.desktop().frame(id)) else { return fx };
        let area = self.wm.desktop().window(id).and_then(|w| self.wm.desktop().output(w.output)).map(|o| o.config().work_area);
        let (dx, dy) = match area {
            Some(area) if opening => sizing::opening_shift(b, a, area),
            _ => (if anchor.right { (b.x + b.w) - (a.x + a.w) } else { 0.0 }, if anchor.bottom { (b.y + b.h) - (a.y + a.h) } else { 0.0 }),
        };
        if !fx.is_empty() && (dx.abs() >= 0.5 || dy.abs() >= 0.5) {
            fx.extend(self.wm.desktop_mut().apply(Command::MoveBy { id, dx, dy }));
        }
        fx
    }

    /// The sizes that waited for a frame go out: called with the frame
    /// callbacks, so each window hears at most one new size per frame.
    pub fn send_due_sizes(&mut self) {
        for (id, frame) in self.wm.sizes_mut().due() {
            self.wm.configure(id, frame);
            self.wm.sizes_mut().settle(id);
        }
    }
}
