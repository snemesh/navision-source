// SPDX-License-Identifier: FSL-1.1-ALv2
// Copyright (c) 2026 Sergey Nemesh <snemesh@gmail.com>
//! X11 apps through Xwayland, which runs only while an X11 app needs it.
//!
//! NovaOS holds an X display of its own from the start: the lock file and
//! the two sockets X clients connect to (`DISPLAY=:N`, given to every app
//! NovaOS launches). Nothing runs behind them until a client connects. Then
//! Xwayland starts and listens on those very sockets, so the client that
//! woke it is served as if it had always been there. When no X11 window has
//! existed for a while ([`IDLE_EXIT`](idle::IDLE_EXIT)) and the X server says no client is
//! left but NovaOS's window manager, Xwayland is stopped, giving back its
//! ~40 MB, and NovaOS listens again. A crash of Xwayland takes its apps
//! along but not the compositor: the next X client starts a new one.
//!
//! Smithay's `XWayland::spawn` binds X sockets of its own and cannot take
//! ours, so it starts Xwayland through a wrapper ([`WRAPPER`](launch::WRAPPER)) that adds
//! ours. While Xwayland runs, Smithay's own sockets (another display
//! number) exist too; nothing is told about them.
//!
//! HiDPI: Xwayland's client scale is the primary output's (one for all X11
//! apps), so they draw at that monitor's own resolution and are as crisp
//! as Wayland ones. They learn the scale the way X11 desktops tell them: XSETTINGS (`Xft/DPI`,
//! `Gdk/WindowScalingFactor`: GTK, Chrome, Electron, Firefox) and the
//! screen's DPI (`-dpi`: Xft, Qt). Apps that ignore both (xterm with bitmap
//! fonts, Motif, old games) come out small; scaling them up instead would
//! make every X11 app blurry. The scale is Xwayland's for its whole life
//! (`scale.rs`): after a monitor's scale changes, X11 apps keep their size,
//! drawn at the old resolution, until the next Xwayland.
//!
//! A window shows once its app painted it, not Xwayland's empty buffer
//! before that (`first_paint.rs`).
//!
//! Only clients with the display's cookie get in (`auth.rs`).
//!
//! Window management of X11 windows is in `handlers/xwayland.rs`.

mod active;
mod auth;
mod coords;
mod display;
mod first_paint;
mod focus;
mod idle;
mod launch;
mod lifecycle;
mod managers;
mod ready;
mod scale;
mod sync_request;

pub use first_paint::{committed, drawn, hears_frames};

use crate::state::NovaState;
use display::XDisplay;
use smithay::{
    input::Seat,
    reexports::{calloop::RegistrationToken, wayland_server::Client},
    wayland::selection::SelectionTarget,
    xwayland::{
        xwm::{X11Wm, XwmId},
        X11Surface, XWayland,
    },
};
use std::{collections::HashMap, sync::Arc};

/// Xwayland and its window manager, from listening to running and back.
#[derive(Default)]
pub struct Xwayland {
    /// The X display NovaOS serves; `None` without Xwayland or a free display.
    display: Option<XDisplay>,
    /// The sources waiting for an X client on each socket.
    listeners: Vec<RegistrationToken>,
    listening: bool,
    /// The Xwayland started for the clients that came.
    instance: Option<Instance>,
    /// Smithay's X11 window managers: the running one, and those of ended
    /// Xwaylands while their late events and transfers may still ask for them.
    wms: managers::Managers<XwmId, X11Wm>,
    /// Starts of Xwayland in a row that never got ready.
    failures: u32,
    /// The X11 windows that exist (mapped or not, menus included), by their
    /// X id: while there are any, Xwayland is in use (`idle.rs`); whose they
    /// are tells which programs are X11 apps (`coords.rs`).
    windows: HashMap<u32, X11Surface>,
    /// Bumped by every start and every new window, so that an idle check
    /// armed before comes to nothing.
    idle_check: u64,
    /// Waits for an X11 app's first paint started, numbering them
    /// (`first_paint.rs`).
    paint_waits: u64,
    /// When each wait still going began, for the log.
    paint_asked: std::collections::HashMap<u64, std::time::Instant>,
    /// The X11 window with keyboard focus, and the seat that tells X about
    /// it (see [`NovaState::focus_x11`]).
    focused: Option<X11Surface>,
    focus_seat: Option<Seat<NovaState>>,
    /// The X11 window X11 apps were last told is active (`active.rs`).
    active_told: Option<u32>,
    /// What Wayland clients last offered as clipboard and primary
    /// selection (their mime types), handed to every new Xwayland.
    selections: [Option<Vec<String>>; 2],
    /// Marks the selections NovaOS offers on behalf of X11 apps.
    proxy: Arc<crate::handlers::Clip>,
}

struct Instance {
    xwayland: XWayland,
    client: Client,
    /// The source that waits for Xwayland to be ready; `None` once it is.
    starting: Option<RegistrationToken>,
    /// The scale it was started at: its X11 apps draw at it until it ends.
    scale: f64,
    /// The primary output's scale when it was last looked at (`scale.rs`).
    seen: f64,
}

impl Xwayland {
    /// The window manager of Xwayland `xwm`, running or ended (its late
    /// events still come).
    pub fn wm(&mut self, xwm: XwmId) -> Option<&mut X11Wm> {
        self.wms.get(xwm)
    }

    /// Xwayland `xwm` is gone: its window manager is dropped.
    pub fn wm_disconnected(&mut self, xwm: XwmId) {
        self.wms.disconnected(xwm);
    }

    pub fn running_wm(&mut self) -> Option<&mut X11Wm> {
        let ready = self.instance.as_ref().is_some_and(|i| i.starting.is_none());
        self.wms.running().filter(|_| ready)
    }

    /// Once the running Xwayland is ready: its own display (Smithay's
    /// sockets, so asking it never starts a new one) and the cookie it
    /// asks for, for NovaOS's own connections from a thread.
    fn ready_server(&self) -> Option<(u32, [u8; 16])> {
        let display = self.instance.as_ref().filter(|i| i.starting.is_none())?.xwayland.display_number();
        Some((display, self.display.as_ref()?.auth.cookie))
    }

    /// `client` is the running Xwayland.
    pub fn is_client(&self, client: &Client) -> bool {
        self.instance.as_ref().is_some_and(|i| i.client == *client)
    }

    /// A selection NovaOS offers Wayland clients on behalf of an X11 app.
    pub fn proxy(&self) -> Arc<crate::handlers::Clip> {
        self.proxy.clone()
    }

    pub fn is_proxy(&self, data: &Arc<crate::handlers::Clip>) -> bool {
        Arc::ptr_eq(&self.proxy, data)
    }

    /// A Wayland client offers a new selection (or none): remembered for
    /// the next Xwayland too.
    pub fn remember_selection(&mut self, target: SelectionTarget, mime_types: Option<Vec<String>>) {
        self.selections[slot(target)] = mime_types;
    }
}

fn slot(target: SelectionTarget) -> usize {
    match target {
        SelectionTarget::Clipboard => 0,
        SelectionTarget::Primary => 1,
    }
}
