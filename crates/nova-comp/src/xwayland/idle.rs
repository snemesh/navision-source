// SPDX-License-Identifier: FSL-1.1-ALv2
// Copyright (c) 2026 Sergey Nemesh <snemesh@gmail.com>
//! Stopping Xwayland once it is idle: X11 windows counted, and the X server
//! asked who is still connected.

use crate::state::NovaState;
use smithay::reexports::{
    calloop::{
        channel,
        timer::{TimeoutAction, Timer},
    },
    rustix,
};
use std::time::Duration;

/// Xwayland is stopped when no X11 window has existed this long and no
/// client is connected…
pub(super) const IDLE_EXIT: Duration = Duration::from_secs(10);
/// … and asked again this often while a client without windows stays.
const IDLE_RECHECK: Duration = Duration::from_secs(60);

impl NovaState {
    /// An X11 window was created (mapped or not).
    pub fn x11_window_created(&mut self, window: &smithay::xwayland::X11Surface) {
        tracing::trace!(window = window.window_id(), "X11 window created");
        self.xwayland.windows.insert(window.window_id(), window.clone());
        self.xwayland.idle_check += 1;
    }

    /// An X11 window was destroyed: with the last one gone, Xwayland may
    /// soon be idle.
    pub fn x11_window_destroyed(&mut self, window: u32) {
        tracing::trace!(window, left = self.xwayland.windows.len(), "X11 window destroyed");
        if self.xwayland.windows.remove(&window).is_some() && self.xwayland.windows.is_empty() {
            self.check_x11_idle_in(IDLE_EXIT);
        }
    }

    pub(super) fn check_x11_idle_in(&mut self, after: Duration) {
        self.xwayland.idle_check += 1;
        let check = self.xwayland.idle_check;
        let timer = self.loop_handle.insert_source(Timer::from_duration(after), move |_, _, state| {
            state.check_x11_idle(check);
            TimeoutAction::Drop
        });
        if let Err(err) = timer {
            tracing::warn!(err = %err.error, "cannot schedule the Xwayland idle check");
        }
    }

    fn x11_idle(&self, check: u64) -> bool {
        check == self.xwayland.idle_check && self.xwayland.windows.is_empty()
    }

    /// No X11 window for a while. Clients without windows (xdotool, a
    /// clipboard tool) are only known to the X server, so it is asked —
    /// on a thread: the compositor must never wait for Xwayland, which may
    /// be waiting for it.
    fn check_x11_idle(&mut self, check: u64) {
        if !self.x11_idle(check) {
            return;
        }
        let Some((display, cookie)) = self.xwayland.ready_server() else {
            return;
        };
        let (sender, answer) = channel::channel();
        let source = self.loop_handle.insert_source(answer, move |event, _, state| {
            if let channel::Event::Msg(clients) = event {
                state.x11_clients_counted(check, clients);
            }
        });
        if let Err(err) = source {
            tracing::warn!(err = %err.error, "cannot check whether Xwayland is in use");
            return;
        }
        // Smithay's own socket of this Xwayland: when it is gone already,
        // asking must not wake ours and start a new one.
        let spawned = nova_panic::spawn("count-x11-clients", move || {
            let _ = sender.send(x11_clients(display, &cookie));
        });
        if let Err(err) = spawned {
            tracing::warn!(%err, "no thread to check whether Xwayland is in use");
            self.check_x11_idle_in(IDLE_RECHECK);
        }
    }

    fn x11_clients_counted(&mut self, check: u64, clients: Option<XClients>) {
        if !self.x11_idle(check) {
            return;
        }
        match clients {
            Some(XClients { others: 0, server }) => self.stop_xwayland(server),
            _ => {
                tracing::debug!(?clients, "X11 clients without windows keep Xwayland");
                self.check_x11_idle_in(IDLE_RECHECK);
            }
        }
    }

    /// No X11 app is left: stop Xwayland. Dropping its Wayland client takes
    /// effect only at the next dispatch, and until it does Xwayland would
    /// still accept X clients on NovaOS's sockets, so the process (`server`,
    /// as the X server itself told) is ended too — if it is our child.
    fn stop_xwayland(&mut self, server: Option<u32>) {
        tracing::info!("no X11 apps left: stopping Xwayland");
        let ours = server.filter(|pid| {
            crate::fs::procfs::parent_pid(&crate::fs::procfs::stat(*pid)) == Some(std::process::id())
        });
        match ours.and_then(|pid| rustix::process::Pid::from_raw(pid as i32)) {
            Some(pid) => {
                if let Err(err) = rustix::process::kill_process(pid, rustix::process::Signal::TERM) {
                    tracing::warn!(%err, "cannot stop Xwayland");
                }
            }
            None => tracing::warn!(?server, "Xwayland is not a child of NovaOS; only disconnected"),
        }
        self.xwayland_exited();
    }
}

/// Who is connected to an X server.
#[derive(Debug)]
struct XClients {
    /// Clients besides NovaOS's own connections (its window manager, and
    /// the one asking).
    others: usize,
    /// The X server's own process.
    server: Option<u32>,
}

/// Ask the X server of `display` who is connected (X-Resource).
fn x11_clients(display: u32, cookie: &[u8; 16]) -> Option<XClients> {
    use x11rb::protocol::res::{query_client_ids, query_clients, ClientIdMask, ClientIdSpec};
    let conn = super::auth::connect(display, cookie).ok()?;
    let clients = query_clients(&conn).ok()?.reply().ok()?.clients;
    let specs: Vec<ClientIdSpec> = clients
        .iter()
        .map(|c| ClientIdSpec { client: c.resource_base, mask: ClientIdMask::LOCAL_CLIENT_PID })
        .collect();
    let ids = query_client_ids(&conn, &specs).ok()?.reply().ok()?.ids;
    let pid = |base: u32| ids.iter().find(|id| id.spec.client == base).and_then(|id| id.value.first().copied());
    let me = std::process::id();
    // Resource base 0 is the server itself.
    let others = clients.iter().filter(|c| c.resource_base != 0 && pid(c.resource_base) != Some(me)).count();
    Some(XClients { others, server: pid(0) })
}
