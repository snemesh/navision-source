// SPDX-License-Identifier: FSL-1.1-ALv2
// Copyright (c) 2026 Sergey Nemesh <snemesh@gmail.com>
//! Asking an X11 app to paint its window and say when it did
//! (`_NET_WM_SYNC_REQUEST`, <https://fishsoup.net/misc/wm-spec-synchronization.html>),
//! from a connection of NovaOS's own on a thread of its own: the
//! compositor never waits for Xwayland, which may be waiting for it.
//!
//! A window manager asks with a client message carrying a counter value
//! and a ConfigureNotify; the app sets its XSync counter to that value
//! once it has drawn the frame after them. An Expose makes sure such a
//! frame comes even when the app had drawn already. An XSync alarm on the
//! counter wakes the thread when it is set.

use std::{os::fd::AsRawFd, time::Instant};
use x11rb::{
    connection::{Connection, RequestConnection},
    protocol::{
        sync::{self, ConnectionExt as _, CreateAlarmAux, Int64, TESTTYPE, VALUETYPE},
        xproto::{
            AtomEnum, ChangeWindowAttributesAux, ClientMessageEvent, ConfigureNotifyEvent, ConnectionExt as _, EventMask, ExposeEvent,
            CONFIGURE_NOTIFY_EVENT, EXPOSE_EVENT,
        },
        Event,
    },
    rust_connection::RustConnection,
    CURRENT_TIME, NONE,
};

x11rb::atom_manager! {
    Atoms: AtomsCookie {
        WM_PROTOCOLS,
        _NET_WM_SYNC_REQUEST,
        _NET_WM_SYNC_REQUEST_COUNTER,
    }
}

/// How asking an app went.
#[derive(Debug, Clone, Copy, PartialEq, Eq)]
pub(super) enum Reply {
    /// It drew its window: what Xwayland commits for it from now on is the
    /// app's own drawing.
    Painted,
    /// It cannot be asked (no `_NET_WM_SYNC_REQUEST`, no XSync), or its
    /// window went away, or the X server did: what it has is what it shows.
    CannotAsk,
    /// It was asked and did not answer by the bound
    /// ([`NO_ANSWER`](super::first_paint)): what it has is what it shows.
    NoAnswer,
}

/// Ask the app of X11 window `window` on display `display` to paint and
/// wait until it did, the window went (unmapped or destroyed, also when
/// the app dies), the X server did, or `until` came.
pub(super) fn ask(display: u32, cookie: &[u8; 16], window: u32, until: Instant) -> Reply {
    match asked(display, cookie, window, until) {
        Ok(answer) => answer,
        Err(err) => {
            tracing::debug!(window, %err, "cannot ask an X11 app to paint");
            Reply::CannotAsk
        }
    }
}

type Error = Box<dyn std::error::Error>;

fn asked(display: u32, cookie: &[u8; 16], window: u32, until: Instant) -> Result<Reply, Error> {
    // Not reaching our own X server is no state of the app's: said aloud,
    // or every window silently shows unasked (#1237).
    let number = display;
    let conn = super::auth::connect(display, cookie)
        .inspect_err(|err| tracing::warn!(number, %err, "cannot reach Xwayland's display to ask an X11 app to paint"))?;
    let root = conn.setup().roots[0].root;
    let atoms = Atoms::new(&conn)?.reply()?;
    // Its going away ends the wait (a window already gone fails here).
    conn.change_window_attributes(window, &ChangeWindowAttributesAux::new().event_mask(EventMask::STRUCTURE_NOTIFY))?.check()?;
    let protocols = conn.get_property(false, window, atoms.WM_PROTOCOLS, AtomEnum::ATOM, 0, 32)?.reply()?;
    if !protocols.value32().into_iter().flatten().any(|a| a == atoms._NET_WM_SYNC_REQUEST) {
        return Ok(Reply::CannotAsk);
    }
    // The first counter is the basic one; a second, extended one is for
    // window managers that tell frames drawn, which NovaOS does not.
    let counter = conn.get_property(false, window, atoms._NET_WM_SYNC_REQUEST_COUNTER, AtomEnum::CARDINAL, 0, 2)?.reply()?;
    let Some(counter) = counter.value32().and_then(|mut v| v.next()) else { return Ok(Reply::CannotAsk) };
    if conn.extension_information(sync::X11_EXTENSION_NAME)?.is_none() {
        return Ok(Reply::CannotAsk);
    }
    conn.sync_initialize(3, 1)?.reply()?;
    let now = conn.sync_query_counter(counter)?.reply()?.counter_value;
    let want = next_value(now);
    let alarm = conn.generate_id()?;
    let aux = CreateAlarmAux::new()
        .counter(counter)
        .value_type(VALUETYPE::ABSOLUTE)
        .value(want)
        .test_type(TESTTYPE::POSITIVE_COMPARISON)
        .delta(Int64 { hi: 0, lo: 0 })
        .events(1);
    conn.sync_create_alarm(alarm, &aux)?.check()?;
    request(&conn, &atoms, root, window, want)?;
    loop {
        let Some(event) = next_event(&conn, until)? else { return Ok(Reply::NoAnswer) };
        match event {
            Event::SyncAlarmNotify(e) if e.alarm == alarm => {
                // One more frame for sure, so that a commit of the app's
                // drawing follows the answer even if Xwayland sent its
                // last one before (a flip that waits for no frame callback).
                expose(&conn, window)?;
                conn.flush()?;
                return Ok(Reply::Painted);
            }
            Event::DestroyNotify(e) if e.window == window => return Ok(Reply::CannotAsk),
            Event::UnmapNotify(e) if e.window == window => return Ok(Reply::CannotAsk),
            _ => {}
        }
    }
}

/// The next event of `conn`, or `None` once `until` came: the thread and
/// its connection end with the bound instead of staying with an app that
/// never answers.
fn next_event(conn: &RustConnection, until: Instant) -> Result<Option<Event>, Error> {
    loop {
        if let Some(event) = conn.poll_for_event()? {
            return Ok(Some(event));
        }
        let left = until.saturating_duration_since(Instant::now());
        if left.is_zero() {
            return Ok(None);
        }
        let mut fd = libc::pollfd { fd: conn.stream().as_raw_fd(), events: libc::POLLIN, revents: 0 };
        let ms = left.as_millis().clamp(1, i32::MAX as u128) as i32;
        // SAFETY: one valid pollfd, owned by this frame, for the call.
        if unsafe { libc::poll(&mut fd, 1, ms) } < 0 {
            let err = std::io::Error::last_os_error();
            if err.kind() != std::io::ErrorKind::Interrupted {
                return Err(err.into());
            }
        }
    }
}

/// The request itself: the client message, then a ConfigureNotify of where
/// the window is (apps take the value up with the next one), then an
/// Expose for a frame to come.
fn request(conn: &RustConnection, atoms: &Atoms, root: u32, window: u32, want: Int64) -> Result<(), Error> {
    let geo = conn.get_geometry(window)?.reply()?;
    let at = conn.translate_coordinates(window, root, 0, 0)?.reply()?;
    let message = ClientMessageEvent::new(32, window, atoms.WM_PROTOCOLS, [atoms._NET_WM_SYNC_REQUEST, CURRENT_TIME, want.lo, want.hi as u32, 0]);
    conn.send_event(false, window, EventMask::NO_EVENT, message)?;
    let configure = ConfigureNotifyEvent {
        response_type: CONFIGURE_NOTIFY_EVENT,
        sequence: 0,
        event: window,
        window,
        above_sibling: NONE,
        x: at.dst_x,
        y: at.dst_y,
        width: geo.width,
        height: geo.height,
        border_width: 0,
        override_redirect: false,
    };
    conn.send_event(false, window, EventMask::STRUCTURE_NOTIFY, configure)?;
    expose(conn, window)?;
    conn.flush()?;
    Ok(())
}

/// The whole of `window` is to be drawn again.
fn expose(conn: &RustConnection, window: u32) -> Result<(), Error> {
    let geo = conn.get_geometry(window)?.reply()?;
    let expose = ExposeEvent { response_type: EXPOSE_EVENT, sequence: 0, window, x: 0, y: 0, width: geo.width, height: geo.height, count: 0 };
    conn.send_event(false, window, EventMask::EXPOSURE, expose)?;
    Ok(())
}

/// The counter value to ask for: one past where it is.
fn next_value(now: Int64) -> Int64 {
    let next = ((i64::from(now.hi) << 32) | i64::from(now.lo)).wrapping_add(1);
    Int64 { hi: (next >> 32) as i32, lo: next as u32 }
}

#[cfg(test)]
mod tests {
    use super::*;

    #[test]
    fn the_value_asked_for_is_one_past_the_counter() {
        let next = |hi, lo| {
            let v = next_value(Int64 { hi, lo });
            (v.hi, v.lo)
        };
        assert_eq!(next(0, 0), (0, 1));
        assert_eq!(next(0, u32::MAX), (1, 0));
        assert_eq!(next(-1, u32::MAX), (0, 0));
        assert_eq!(next(i32::MAX, u32::MAX), (i32::MIN, 0));
    }
}
