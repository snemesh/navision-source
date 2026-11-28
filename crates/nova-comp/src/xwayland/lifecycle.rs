// SPDX-License-Identifier: FSL-1.1-ALv2
// Copyright (c) 2026 Sergey Nemesh <snemesh@gmail.com>
//! Xwayland's lifecycle: listening on the X display, starting with the first
//! client, waiting for it to be ready, and ending or failing.

use super::{
    display::{export_display, XDisplay, DISPLAYS},
    launch::find_in_path,
};
use crate::state::NovaState;
use smithay::{
    reexports::{
        calloop::{
            generic::{FdWrapper, Generic},
            timer::{TimeoutAction, Timer},
            Interest, Mode, PostAction,
        },
        rustix,
    },
    xwayland::xwm::X11Wm,
};
use std::{os::fd::AsRawFd, path::Path, time::Duration};

impl NovaState {
    /// Take an X display and wait for X11 apps on it. `export` puts
    /// `DISPLAY` into the user's systemd and D-Bus activation environment
    /// (the real session; nested and headless runs keep away from it).
    pub fn listen_x11(&mut self, export: bool) {
        let Some(xwayland) = find_in_path("Xwayland") else {
            tracing::info!("Xwayland is not installed: no X11 apps");
            return;
        };
        let Some(runtime) = std::env::var_os("XDG_RUNTIME_DIR").filter(|r| !r.is_empty()) else {
            tracing::warn!("XDG_RUNTIME_DIR is not set: no X display for X11 apps");
            return;
        };
        let display = match XDisplay::bind(Path::new("/tmp"), DISPLAYS, xwayland, Path::new(&runtime)) {
            Ok(display) => display,
            Err(err) => {
                tracing::warn!(%err, "no X display for X11 apps");
                return;
            }
        };
        for socket in &display.sockets {
            // Safety: the sockets live in `display`, which outlives these sources.
            let fd = unsafe { FdWrapper::new(socket.as_raw_fd()) };
            let source = Generic::new(fd, Interest::READ, Mode::Level);
            match self.loop_handle.insert_source(source, |_, _, state| {
                state.x11_client_waiting();
                Ok(PostAction::Continue)
            }) {
                Ok(token) => self.xwayland.listeners.push(token),
                Err(err) => tracing::warn!(err = %err.error, "cannot wait for X11 apps"),
            }
        }
        self.xwayland.listening = true;
        let name = format!(":{}", display.number);
        tracing::info!(display = name, "X11 apps can connect; Xwayland starts with the first");
        nova_launch::set_x_display(name.clone(), display.auth.path.clone());
        if export {
            export_display(&name, &display.auth.path);
        }
        self.xwayland.display = Some(display);
    }

    fn set_listening(&mut self, on: bool) {
        if self.xwayland.listening == on {
            return;
        }
        self.xwayland.listening = on;
        for token in &self.xwayland.listeners {
            let done = if on { self.loop_handle.enable(token) } else { self.loop_handle.disable(token) };
            if let Err(err) = done {
                tracing::warn!(%err, on, "X display source");
            }
        }
    }

    /// An X client is connecting: start Xwayland for it.
    fn x11_client_waiting(&mut self) {
        self.set_listening(false);
        if self.xwayland.instance.is_some() {
            return;
        }
        if let Err(err) = self.spawn_xwayland() {
            tracing::warn!(%err, "cannot start Xwayland");
            self.xwayland_failed();
        }
    }

    /// Xwayland wrote to its display pipe: ready, or gone before it was.
    pub(super) fn xwayland_progress(&mut self) -> PostAction {
        let Some(instance) = self.xwayland.instance.as_mut() else { return PostAction::Remove };
        // Readable with nothing to read: the pipe's writer, Xwayland, is gone.
        let ended = rustix::io::ioctl_fionread(instance.xwayland.poll_fd()).map_or(true, |n| n == 0);
        let socket = match instance.xwayland.take_socket() {
            Ok(Some(socket)) => socket,
            Ok(None) if !ended => return PostAction::Continue,
            Ok(None) | Err(_) => {
                tracing::warn!("Xwayland exited while starting");
                instance.starting = None;
                // The instance (and the descriptor this source watches) goes
                // after this source has been removed.
                self.loop_handle.insert_idle(|state| state.xwayland_failed());
                return PostAction::Remove;
            }
        };
        instance.starting = None;
        let client = instance.client.clone();
        match X11Wm::start_wm(self.loop_handle.clone(), socket, client) {
            Ok(wm) => {
                self.xwayland.wms.start(wm.id(), wm);
                self.xwayland.failures = 0;
                self.xwayland_ready();
            }
            Err(err) => {
                tracing::warn!(%err, "cannot manage Xwayland's windows");
                self.loop_handle.insert_idle(|state| state.xwayland_failed());
            }
        }
        PostAction::Remove
    }

    /// Xwayland could not start: let waiting clients fail rather than hang,
    /// and listen again after a pause that grows with every failure.
    fn xwayland_failed(&mut self) {
        self.drop_xwayland();
        self.xwayland.failures += 1;
        if let Some(display) = &self.xwayland.display {
            display.refuse_waiting();
        }
        let pause = Duration::from_secs(1 << self.xwayland.failures.min(6));
        tracing::warn!(?pause, failures = self.xwayland.failures, "Xwayland failed; X11 apps are turned away until the pause is over");
        let timer = self.loop_handle.insert_source(Timer::from_duration(pause), |_, _, state| {
            if state.xwayland.instance.is_none() {
                state.set_listening(true);
            }
            TimeoutAction::Drop
        });
        if let Err(err) = timer {
            tracing::warn!(err = %err.error, "cannot schedule listening for X11 apps");
        }
    }

    /// Xwayland ended (stopped when idle, or a crash): its windows are
    /// gone and the next X client starts a new one.
    pub fn xwayland_exited(&mut self) {
        if self.xwayland.instance.is_none() {
            return;
        }
        let windows = self.forget_x11_windows();
        if windows > 0 {
            tracing::warn!(windows, "Xwayland ended with X11 windows open");
        }
        self.drop_xwayland();
        self.xwayland.windows.clear();
        self.set_listening(true);
    }

    fn drop_xwayland(&mut self) {
        self.xwayland.focused = None;
        self.x11_active_reset();
        // Its window manager is done; Smithay may still ask for it by id.
        self.xwayland.wms.retire();
        if let Some(instance) = self.xwayland.instance.take() {
            if let Some(token) = instance.starting {
                self.loop_handle.remove(token);
            }
            // Dropping it disconnects Xwayland, if it is still there.
            drop(instance.xwayland);
        }
    }
}
