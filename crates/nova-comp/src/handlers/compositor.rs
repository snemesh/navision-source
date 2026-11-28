// SPDX-License-Identifier: FSL-1.1-ALv2
// Copyright (c) 2026 Sergey Nemesh <snemesh@gmail.com>
use crate::{
    frame::profile::Stopwatch,
    state::{ClientState, NovaState},
    windows::wm::initial_configure_sent,
};
use smithay::{
    backend::renderer::utils::on_commit_buffer_handler,
    delegate_compositor, delegate_shm,
    desktop::PopupKind,
    input::pointer::CursorImageStatus,
    reexports::wayland_server::{
        protocol::{wl_buffer, wl_surface::WlSurface},
        Client,
    },
    wayland::{
        buffer::BufferHandler,
        compositor::{get_parent, is_sync_subsurface, CompositorClientState, CompositorHandler, CompositorState},
        shm::{ShmHandler, ShmState},
    },
    xwayland::XWaylandClientData,
};

impl CompositorHandler for NovaState {
    fn compositor_state(&mut self) -> &mut CompositorState {
        &mut self.protocols.compositor
    }

    fn client_compositor_state<'a>(&self, client: &'a Client) -> &'a CompositorClientState {
        if let Some(xwayland) = client.get_data::<XWaylandClientData>() {
            return &xwayland.compositor_state;
        }
        &client.get_data::<ClientState>().expect("every other client is inserted with ClientState").compositor_state
    }

    /// A new surface's commits of GPU buffers wait for their drawing
    /// ([`super::buffer_ready`]).
    fn new_surface(&mut self, surface: &WlSurface) {
        super::buffer_ready::wait_for_buffers(surface);
    }

    /// Runs for every frame of every client (video, a terminal printing), so
    /// the steady state, nothing changed but the buffer, stays cheap.
    fn commit(&mut self, surface: &WlSurface) {
        let mut watch = Stopwatch::start(self.frame.profile().is_some());
        on_commit_buffer_handler::<Self>(surface);
        // What the commit changes on screen: a window's content where it is
        // drawn, the pointer, or (when it cannot tell) everything.
        let mut redraw = Redraw::Everything;

        if is_sync_subsurface(surface) {
            // Its state waits for its parent's commit, which shows it.
            redraw = Redraw::Nothing;
        } else {
            let mut root = surface.clone();
            while let Some(parent) = get_parent(&root) {
                root = parent;
            }
            // Its time from its callback, for its early callbacks.
            super::presentation::client_committed(&root, std::time::Instant::now());
            if let Some(id) = self.wm.window_id(&root) {
                let window = self.wm.window(id).cloned().expect("a toplevel surface names a tracked window");
                window.on_commit();
                self.agent_window_drew(id, surface, *surface == root);
                if crate::xwayland::committed(&window) {
                    // An X11 app's first paint: its window shows now.
                    self.frame.redraw(crate::frame::clock::Redraw::Windows);
                }
                // Its first buffer: the focused window is given the keyboard now;
                // so is one behind a focused window yet to draw, if nobody has it (#953).
                let awaited = self.wm.desktop().focused() == Some(id) || self.seat.get_keyboard().is_some_and(|k| k.current_focus().is_none());
                if &root == surface && awaited && self.shows_unfocused(&root) {
                    self.refresh_keyboard_focus();
                }
                if let Some(toplevel) = window.toplevel() {
                    // The first commit of a toplevel must be answered with a configure.
                    if &root == surface && !initial_configure_sent(toplevel) {
                        let app_id = self.sync_app_id(id, toplevel);
                        if nova_apps::launched_by("claude", &app_id) {
                            self.claude_window(id, toplevel);
                        }
                        if app_id == crate::agent::desk::APP_ID {
                            self.agent_desk_mapped(id);
                        }
                        self.open_fixed_size(id, toplevel);
                        // A window that came back after a restart: its place now, before it draws.
                        self.layout_window(id, toplevel);
                        self.pins_window_opened(id);
                        toplevel.send_configure();
                    }
                }
                // Clients may commit a slightly different size (terminals snap to
                // their cell grid); the floating frame follows the real content.
                // The domain answers with no effects when it already has that size.
                // Content drawn before the size last asked for is not the
                // client's choice: the frame waits for its answer (`crate::windows::resize`).
                let sized = self.size_committed(id);
                let size = window.geometry().size;
                let decor = self.wm.decor(id, self.wm.desktop().window(id).is_some_and(|w| w.framed()));
                let mut fx = if size.w > 0 && size.h > 0 && !sized.stale {
                    let frame = crate::windows::decor::frame_size((size.w, size.h), decor);
                    let opening = !self.window_motion.shown_before(id);
                    self.content_resized(id, frame, sized.anchor, opening)
                } else {
                    Vec::new()
                };
                // The smallest it can be drawn in: a tile grows to it (the
                // domain answers nothing while it stays the same).
                if let Some(min) = window.toplevel().map(crate::windows::fixed_size::min_size).filter(|m| m.0 > 0 || m.1 > 0) {
                    let size = crate::windows::decor::frame_size(min, decor);
                    // A new minimum may move the tiles, or this window over
                    // them: they glide there. The same one changes nothing.
                    if self.wm.desktop().window(id).is_some_and(|w| w.own_min() != size) {
                        fx.extend(self.gliding(|s| s.wm.desktop_mut().apply(nova_core::Command::SetMinSize { id, size })));
                    }
                }
                if fx.is_empty() {
                    // Client-side geometry (e.g. CSD shadows) can shift the content origin;
                    // a window that stayed in place changes only its content where it is
                    // drawn (the frame finds out if its shadow or shape changed too).
                    // A frame drawn at the size of the content follows it.
                    if !self.wm.sync_space() && !sized.resized {
                        if let Some(outputs) = crate::render::outputs_drawing(self, id) {
                            redraw = Redraw::Content(id, outputs);
                        }
                    }
                } else {
                    // Also syncs the space.
                    self.run_effects(fx);
                }
            } else if matches!(self.input.cursor_status(), CursorImageStatus::Surface(s) if *s == root) {
                // A client's own pointer: drawn over the last frame like a moved one.
                if self.input.show_cursor() {
                    redraw = Redraw::Pointer;
                }
            } else if let Some(icon) = self.input.dnd_icon_mut().filter(|icon| *icon.surface() == root) {
                // A drag icon goes with the pointer, moved by its offsets.
                icon.committed();
                if self.input.show_cursor() {
                    redraw = Redraw::Pointer;
                }
            } else if &root == surface {
                // A panel, dock or wallpaper of another program (wlr-layer-shell).
                self.layer_commit(surface);
            }
        }

        self.protocols.popups.commit(surface);
        if let Some(PopupKind::Xdg(popup)) = self.protocols.popups.find_popup(surface) {
            if !popup.is_initial_configure_sent() {
                // The initial configure is always allowed, so this cannot fail.
                let _ = popup.send_configure();
            }
        }
        match redraw {
            Redraw::Content(id, outputs) => outputs.into_iter().for_each(|o| self.frame.content_changed_on(o, id)),
            Redraw::Nothing => {}
            Redraw::Pointer => self.frame.move_cursor(),
            Redraw::Everything => {
                self.frame.redraw(crate::frame::clock::Redraw::Windows);
                if let Some(stats) = self.frame.profile_mut() {
                    stats.scene_commit();
                    stats.marked("commit");
                }
            }
        }
        // The remote backend sends a window's new pixels to its client.
        if let Some(backend) = self.backend.clone() {
            backend.committed(self, surface);
        }
        if let Some(stats) = self.frame.profile_mut() {
            stats.commit(watch.lap());
        }
    }
}
delegate_compositor!(NovaState);

/// What a commit changes on screen.
enum Redraw {
    /// The content of a window, drawn on these outputs (none: it shows
    /// nowhere now).
    Content(nova_core::WindowId, Vec<nova_core::OutputId>),
    /// Nothing yet: a synchronized subsurface shows with its parent.
    Nothing,
    /// Only the pointer.
    Pointer,
    Everything,
}

impl BufferHandler for NovaState {
    fn buffer_destroyed(&mut self, _buffer: &wl_buffer::WlBuffer) {}
}

impl ShmHandler for NovaState {
    fn shm_state(&self) -> &ShmState {
        &self.protocols.shm
    }
}
delegate_shm!(NovaState);
