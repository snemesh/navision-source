// SPDX-License-Identifier: FSL-1.1-ALv2
// Copyright (c) 2026 Sergey Nemesh <snemesh@gmail.com>
//! A connection to the desktop made usable: the globals the app binds, and
//! the window opened on them. Done once at start and again each time the
//! app comes back after a compositor restart ([`super::reconnect`]).

use super::{parent, strip, Client};
use smithay_client_toolkit::{
    activation::ActivationState,
    compositor::CompositorState,
    data_device_manager::DataDeviceManagerState,
    output::OutputState,
    reexports::{
        client::{
            globals::{registry_queue_init, GlobalList},
            Connection, EventQueue, QueueHandle,
        },
        protocols::wp::{
            fractional_scale::v1::client::wp_fractional_scale_manager_v1::WpFractionalScaleManagerV1,
            text_input::zv3::client::zwp_text_input_manager_v3::ZwpTextInputManagerV3,
            viewporter::client::wp_viewporter::WpViewporter,
        },
    },
    registry::RegistryState,
    seat::SeatState,
    shell::{
        xdg::{window::WindowDecorations, XdgShell},
        WaylandSurface,
    },
    shm::Shm,
};
use std::{os::unix::net::UnixStream, path::Path};

/// A connection with its globals listed: what a reconnect's thread hands
/// to the loop.
pub(super) type Fresh = (Connection, GlobalList, EventQueue<Client>);

/// Connect to the socket at `path` and list its globals. Blocks until the
/// compositor answers, so it runs off the loop (see `reconnect`).
pub(super) fn connect(path: &Path) -> Result<Fresh, String> {
    let stream = UnixStream::connect(path).map_err(|e| format!("{}: {e}", path.display()))?;
    let conn = Connection::from_socket(stream).map_err(|e| format!("Wayland connection: {e}"))?;
    let (globals, queue) = registry_queue_init::<Client>(&conn).map_err(|e| format!("Wayland registry: {e}"))?;
    Ok((conn, globals, queue))
}

/// The globals the app keeps from one connection.
pub(super) struct Globals {
    pub(super) registry: RegistryState,
    pub(super) seat_state: SeatState,
    pub(super) output_state: OutputState,
    pub(super) compositor: CompositorState,
    pub(super) shm: Shm,
    pub(super) xdg_shell: XdgShell,
    pub(super) activation: Option<ActivationState>,
    pub(super) data_manager: Option<DataDeviceManagerState>,
    pub(super) text_manager: Option<ZwpTextInputManagerV3>,
}

/// Bind what the app needs (the compositor, xdg-shell, shm) and what it
/// can do without.
pub(super) fn bind(globals: &GlobalList, qh: &QueueHandle<Client>) -> Result<Globals, String> {
    Ok(Globals {
        compositor: CompositorState::bind(globals, qh).map_err(|e| format!("wl_compositor: {e}"))?,
        xdg_shell: XdgShell::bind(globals, qh).map_err(|e| format!("xdg_wm_base: {e}"))?,
        shm: Shm::bind(globals, qh).map_err(|e| format!("wl_shm: {e}"))?,
        registry: RegistryState::new(globals),
        seat_state: SeatState::new(globals, qh),
        output_state: OutputState::new(globals, qh),
        activation: ActivationState::bind(globals, qh).ok(),
        data_manager: DataDeviceManagerState::bind(globals, qh).ok(),
        text_manager: super::bind::<ZwpTextInputManagerV3>(globals, qh),
    })
}

impl Client {
    /// Take a new connection's globals in place of the last one's.
    pub(super) fn take_globals(&mut self, g: Globals) -> XdgShell {
        self.registry = g.registry;
        self.seat_state = g.seat_state;
        self.output_state = g.output_state;
        self.compositor = g.compositor;
        self.shm = g.shm;
        self.activation = g.activation;
        self.data_manager = g.data_manager;
        self.text_manager = g.text_manager;
        g.xdg_shell
    }

    /// Open the window: its surface with scale and viewport, the dialog's
    /// parent, the title strip, title, app id, size limits, and maximized
    /// or fullscreen as asked or as it was before a reconnect.
    pub(super) fn open_window(&mut self, globals: &GlobalList, xdg_shell: &XdgShell) {
        strip::listen(globals, &self.qh);
        if let Some(layer) = self.on_layer {
            if !self.open_layer(globals, layer) {
                self.exit = true;
            }
            return;
        }
        let qh = self.qh.clone();
        let surface = self.compositor.create_surface(&qh);
        let fractional = super::bind::<WpFractionalScaleManagerV1>(globals, &qh);
        let viewporter = super::bind::<WpViewporter>(globals, &qh);
        // A fractional scale needs a viewport to map the buffer onto the window.
        if let (Some(f), Some(v)) = (&fractional, &viewporter) {
            self.fraction = Some(f.get_fractional_scale(&surface, &qh, ()));
            self.viewport = Some(v.get_viewport(&surface, &qh, ()));
        }
        // Another app's dialog and a frameless window draw all of themselves;
        // other windows get the compositor's frame.
        let own = self.config.parent.is_some() || self.app.frameless();
        let decorations = if own { WindowDecorations::ClientOnly } else { WindowDecorations::RequestServer };
        let window = xdg_shell.create_window(surface, decorations, &qh);
        self.imported = self.config.parent.as_deref().and_then(|handle| parent::adopt(globals, &qh, handle, window.wl_surface()));
        self.frame = strip::take(globals, &qh, &self.config, self.config.strip.map(|h| self.strip_height(h)), window.wl_surface());
        window.set_title(self.title.clone());
        window.set_app_id(self.config.app_id);
        let (min, max) = self.config.size_limits();
        window.set_min_size(Some(self.min_window(min)));
        window.set_max_size(max);
        // Back after a reconnect: as the user left it, not as it started.
        let maximized = if self.again.is_some() { self.maximized } else { self.config.maximized };
        if maximized {
            window.set_maximized();
        }
        if self.fullscreen {
            window.set_fullscreen(None);
        }
        window.commit();
        self.window = Some(window);
    }
}
