// SPDX-License-Identifier: FSL-1.1-ALv2
// Copyright (c) 2026 Sergey Nemesh <snemesh@gmail.com>
//! EGL made ready on a thread while the window is still being asked for.
//! Loading the GPU driver and initializing EGL is the longest step of an
//! app's start (~25–35 ms of ~55 on this machine, `client::startup`), and
//! it needs only the connection: it runs beside listing the globals,
//! reading the look, making the app and waiting for the compositor's first
//! configure, instead of after them. Mesa's Wayland EGL talks to the
//! compositor on an event queue of its own, so the main thread's dispatch
//! goes on meanwhile.

use crate::gl::{self, GlError};
use smithay::backend::egl::{EGLContext, EGLDisplay};
use smithay_client_toolkit::reexports::client::Connection;
use std::{ffi::c_void, thread::JoinHandle};

type Ready = Result<(EGLDisplay, EGLContext), GlError>;

/// The `wl_display` pointer, for the thread.
struct Display(*mut c_void);

// Safety: libwayland-client's display may be used from any thread, and EGL
// takes it on its own queue.
unsafe impl Send for Display {}

/// EGL being made ready for one connection.
pub struct EglStart {
    thread: Option<JoinHandle<Ready>>,
    /// The connection it is made on: kept alive while the thread uses its
    /// display (dropped after the join, see `Drop`).
    conn: Connection,
}

impl EglStart {
    /// Start making EGL ready on `conn`; without a thread to be had, it is
    /// made when the window draws first, as before.
    pub fn begin(conn: &Connection) -> Self {
        let display = Display(conn.backend().display_ptr().cast());
        let spawned = std::thread::Builder::new().name("egl-start".into()).spawn(move || {
            let display = display;
            // Safety: `EglStart` keeps the connection alive until this thread is joined.
            unsafe { gl::egl(display.0) }
        });
        let thread = spawned.inspect_err(|err| tracing::debug!(%err, "EGL starts with the first frame")).ok();
        Self { thread, conn: conn.clone() }
    }

    /// EGL for `conn`, as the thread made it (waiting for what is left);
    /// made here when the thread is gone or was for another connection (the
    /// desktop came back in between).
    pub fn finish(mut self, conn: &Connection) -> Ready {
        let same = self.conn.backend().display_ptr() == conn.backend().display_ptr();
        match self.thread.take().map(JoinHandle::join) {
            Some(Ok(ready)) if same => ready,
            // Another connection's EGL goes with `self`, after its thread.
            _ => now(conn),
        }
    }
}

impl Drop for EglStart {
    /// Never let the connection go while the thread still uses its display.
    fn drop(&mut self) {
        if let Some(thread) = self.thread.take() {
            let _ = thread.join();
        }
    }
}

/// EGL for `conn`, made on this thread.
pub fn now(conn: &Connection) -> Ready {
    // Safety: the caller keeps the connection, whose display this is, alive
    // as long as the EGL made on it (the client drops `Gl` first).
    unsafe { gl::egl(conn.backend().display_ptr().cast()) }
}
