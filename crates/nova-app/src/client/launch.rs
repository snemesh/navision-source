// SPDX-License-Identifier: FSL-1.1-ALv2
// Copyright (c) 2026 Sergey Nemesh <snemesh@gmail.com>
//! Launches: apps this one starts (with an activation token when the
//! compositor gives one), and later launches of this app handed over to
//! the running window.

use super::Client;
use crate::{instance::Forward, Event};
use smithay_client_toolkit::{
    activation::{ActivationHandler, RequestDataExt},
    reexports::{
        calloop,
        client::protocol::{wl_seat::WlSeat, wl_surface::WlSurface},
    },
    shell::WaylandSurface,
};
use std::{ffi::OsString, sync::Mutex};

impl Client {
    /// Launches the instance's thread has answered come to the window
    /// through a ping: the window takes them when it is free.
    pub(super) fn listen_for_launches(&mut self) {
        let Some(instance) = self.instance.as_ref() else { return };
        let (ping, source) = match calloop::ping::make_ping() {
            Ok(p) => p,
            Err(err) => {
                tracing::warn!(%err, "cannot listen for launches");
                return;
            }
        };
        let inserted = self.handle.insert_source(source, |_, _, c: &mut Client| {
            let launches = c.instance.as_ref().map(|p| p.take()).unwrap_or_default();
            for launch in launches {
                c.remote(launch);
            }
        });
        match inserted {
            Ok(token) => {
                instance.wake_with(move || ping.ping());
                self.launches = Some(token);
            }
            Err(err) => tracing::warn!(error = %err.error, "cannot listen for launches"),
        }
    }

    /// The window is going: no more launches here. Those answered and not
    /// yet taken each start the app again, which opens a new window.
    pub(super) fn stop_launches(&mut self) {
        if let Some(token) = self.launches.take() {
            self.handle.remove(token);
        }
        let Some(instance) = self.instance.take() else { return };
        let Some(program) = std::env::args_os().next() else { return };
        for launch in instance.close() {
            let argv: Vec<OsString> = std::iter::once(program.clone()).chain(launch.args.into_iter().map(OsString::from)).collect();
            let env = nova_launch::Env { socket: None, workspace: None, activation: launch.token.as_deref() };
            match nova_launch::launch(&argv, &env) {
                Ok(pid) => tracing::info!(pid, ?argv, "a launch came as the window closed; started again"),
                Err(err) => tracing::warn!(%err, ?argv, "a launch came as the window closed; cannot start again"),
            }
        }
    }

    /// Another launch: its arguments to the app, and the window forward.
    fn remote(&mut self, launch: Forward) {
        tracing::info!(args = ?launch.args, token = launch.token.is_some(), "launched again");
        self.call(|app, cx| app.remote(cx, launch.args));
        match (launch.token, &self.activation, self.window.as_ref()) {
            (Some(token), Some(activation), Some(w)) => activation.activate::<Client>(w.wl_surface(), token),
            // Started by hand, without a token: ask the compositor directly.
            _ => focus_over_ipc(self.config.app_id),
        }
    }

    pub(super) fn launch(&mut self, argv: Vec<OsString>) {
        match (&self.activation, &self.seat, self.surface()) {
            (Some(activation), Some(seat), Some(surface)) => {
                let data = LaunchData { seat: seat.clone(), serial: self.serial, surface: surface.clone(), argv: Mutex::new(Some(argv)) };
                activation.request_token_with_data::<Client, LaunchData>(&self.qh, data);
            }
            _ => self.start(argv, None),
        }
    }

    fn start(&mut self, argv: Vec<OsString>, token: Option<&str>) {
        let env = nova_launch::Env { socket: None, workspace: None, activation: token };
        match nova_launch::launch(&argv, &env) {
            Ok(pid) => tracing::info!(pid, ?argv, "launched"),
            Err(err) => {
                tracing::warn!(%err, ?argv, "cannot launch");
                self.event(Event::LaunchFailed(err.to_string()));
            }
        }
    }
}

/// Ask the compositor to focus the app's window, for a launch without an
/// activation token (from a shell). Off the event loop: it waits for an answer.
/// No thread to be had (the system is short of them) leaves the window
/// where it is, with a line in the log.
fn focus_over_ipc(app_id: &'static str) {
    let spawned = std::thread::Builder::new().name("focus-over-ipc".into()).spawn(move || {
        let Ok(mut c) = nova_ipc::Client::connect() else { return };
        let Ok(windows) = c.windows() else { return };
        if let Some(w) = windows.iter().find(|w| w.app_id == app_id) {
            let _ = c.act(&nova_ipc::Request::Focus { id: w.id });
        }
    });
    if let Err(err) = spawned {
        tracing::warn!(%err, "cannot ask for the window to be focused");
    }
}

/// An activation token asked for to launch `argv`.
pub(super) struct LaunchData {
    seat: WlSeat,
    serial: u32,
    surface: WlSurface,
    argv: Mutex<Option<Vec<OsString>>>,
}

impl RequestDataExt for LaunchData {
    fn app_id(&self) -> Option<&str> {
        None
    }
    fn seat_and_serial(&self) -> Option<(&WlSeat, u32)> {
        Some((&self.seat, self.serial))
    }
    fn surface(&self) -> Option<&WlSurface> {
        Some(&self.surface)
    }
}

impl ActivationHandler for Client {
    type RequestData = LaunchData;

    fn new_token(&mut self, token: String, data: &LaunchData) {
        let argv = data.argv.lock().ok().and_then(|mut a| a.take());
        if let Some(argv) = argv {
            self.start(argv, Some(&token));
        }
    }
}
