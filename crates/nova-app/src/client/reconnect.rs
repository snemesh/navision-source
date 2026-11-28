// SPDX-License-Identifier: FSL-1.1-ALv2
// Copyright (c) 2026 Sergey Nemesh <snemesh@gmail.com>
//! Surviving a compositor restart, as Qt's Wayland reconnect does: when
//! the connection breaks (the loop's own read of the socket ends), every
//! Wayland object is dropped while the app keeps its state, the runtime
//! folder is watched for the socket to appear again, and on a connection
//! the window is opened again at its size and drawn. The wait lasts until
//! the desktop is back or the session's mark goes ([`link`]: no time
//! limit, the wait costs nothing). Nothing of this exists while the window
//! is up: no heartbeat, no copies, no checks.
//!
//! Gone with the old connection: the clipboard the app offered, drags in
//! and out (the app hears they ended), keyboard focus, the input method's
//! composing and whatever was half drawn. The app's state, its instance
//! socket, its workers and the look's watch stay as they are.

use super::{
    connect::{self, Fresh},
    link::{self, Loss, Step},
    Client,
};
use crate::{DragOut, DragOver, Event};
use smithay_client_toolkit::reexports::{
    calloop::{
        self,
        channel::{self, Sender},
        generic::Generic,
        timer::{TimeoutAction, Timer},
        Interest, PostAction, RegistrationToken,
    },
    calloop_wayland_source::WaylandSource,
};
use std::{
    ffi::CString,
    io,
    os::{
        fd::{AsRawFd, FromRawFd, OwnedFd},
        unix::ffi::OsStrExt,
    },
    path::Path,
    time::{Duration, Instant},
};

/// What the app holds only while it waits for the desktop.
pub(super) struct Waiting {
    since: Instant,
    /// The runtime folder's watch, for the socket to appear and the
    /// session's mark to go.
    watch: Option<RegistrationToken>,
    /// The next try after a refused one.
    retry: Option<RegistrationToken>,
    /// Where the thread of a try sends what it got.
    tries: (Sender<Result<Fresh, String>>, RegistrationToken),
    /// A try is out, and another was asked for meanwhile.
    trying: bool,
    again: bool,
}

impl Client {
    /// The loop stopped on an error: the connection broke. Drop the window
    /// and wait for the desktop, or finish the work in progress and exit.
    pub(super) fn disconnected(&mut self, err: calloop::Error) {
        let loss = match self.conn.protocol_error() {
            Some(e) => Loss::Protocol(e.to_string()),
            None => Loss::Gone,
        };
        tracing::info!(%err, "the desktop went away");
        let stay = !self.closing && self.config.parent.is_none() && self.app.reconnects();
        let supervised = self.link.mark().is_some_and(|m| m.exists());
        self.lose();
        match self.link.lost(loss, stay, supervised) {
            Step::Connect => {
                if self.wait() {
                    self.try_connect();
                }
            }
            step => self.step(step),
        }
    }

    fn step(&mut self, step: Step) {
        match step {
            Step::Wait => {}
            Step::Connect => self.try_connect(),
            Step::Retry(after) => self.retry(after),
            Step::Up => self.back(),
            Step::Exit(why) => self.give_up(&why),
        }
    }

    /// Drop every Wayland object (EGL first, it draws into the surface) and
    /// tell the app what ended with them.
    fn lose(&mut self) {
        if self.drag.take().is_some() {
            self.call(|app, cx| app.drag_over(cx, DragOver::Leave));
        }
        if self.outgoing.take().is_some() {
            self.call(|app, cx| app.drag_out(cx, DragOut::Cancelled));
        }
        if std::mem::take(&mut self.focused) {
            self.event(Event::Focus(false));
            self.access.window_focus(false);
        }
        self.event(Event::Leave);
        self.event(Event::Preedit(String::new()));
        self.mods = Default::default();
        self.clicks = Default::default();
        if let Some(token) = self.wayland.take() {
            self.handle.remove(token);
        }
        // The scene object went with the connection: its socket closes
        // and the daemon's copy of the window is forgotten.
        self.scene.lost();
        self.stop_scene_watch();
        (self.scene_object, self.one_pixel) = (None, None);
        self.gl = None;
        if let Some(k) = self.keyboard.take() {
            k.release();
        }
        // The held key's repeat ends with the keyboard.
        self.repeat_stop();
        (self.pointer, self.seat, self.data_device, self.clipboard, self.text_input) = (None, None, None, None, None);
        (self.viewport, self.fraction, self.frame, self.imported, self.strip) = (None, None, None, None, None);
        self.window = None;
        (self.layer, self.input) = (None, None);
        (self.activation, self.data_manager, self.text_manager) = (None, None, None);
        self.again = (self.size.0 > 0).then_some(self.size);
        (self.configured, self.frame_pending, self.shown, self.fractional_scale) = (false, false, None, None);
        (self.startup_token, self.access_tree, self.serial, self.button_serial) = (None, None, 0, 0);
        self.dirty = true;
    }

    /// Start waiting: the try's channel and the folder's watch. False when
    /// the wait is over before it began (the app then exits).
    fn wait(&mut self) -> bool {
        let (tx, rx) = channel::channel::<Result<Fresh, String>>();
        let tries = match self.handle.insert_source(rx, |event, _, c: &mut Client| {
            if let channel::Event::Msg(got) = event {
                c.tried(got);
            }
        }) {
            Ok(token) => (tx, token),
            Err(err) => {
                self.give_up(&format!("cannot wait for the desktop: {}", err.error));
                return false;
            }
        };
        let watch = self.watch_socket();
        self.waiting = Some(Waiting { since: Instant::now(), watch, retry: None, tries, trying: false, again: false });
        tracing::info!(socket = ?self.link.socket(), "waiting for the desktop to come back");
        // The mark may have gone before the watch began.
        if !self.link.mark().is_some_and(|m| m.exists()) {
            let step = self.link.session_over();
            self.step(step);
            return false;
        }
        true
    }

    /// Watch the socket's folder for the socket to be made again and for
    /// the session's mark to go.
    fn watch_socket(&mut self) -> Option<RegistrationToken> {
        let socket = self.link.socket()?;
        let (dir, name) = (socket.parent()?, socket.file_name()?.to_owned());
        let mark = link::mark_of(socket).file_name()?.to_owned();
        let fd = match watch_folder(dir) {
            Ok(fd) => fd,
            Err(err) => {
                tracing::warn!(%err, dir = %dir.display(), "cannot watch for the desktop; only one already back is found");
                return None;
            }
        };
        let source = Generic::new(fd, Interest::READ, calloop::Mode::Level);
        let inserted = self.handle.insert_source(source, move |_, fd, c: &mut Client| {
            let mut buf = [0u8; 4096];
            let mut seen = link::Seen::default();
            loop {
                // Safety: reading into a buffer of the given size.
                let n = unsafe { libc::read(fd.as_raw_fd(), buf.as_mut_ptr().cast(), buf.len()) };
                if n <= 0 {
                    break;
                }
                let s = link::scan(&buf[..n as usize], &name, &mark);
                seen.socket |= s.socket;
                seen.mark_gone |= s.mark_gone;
            }
            if seen.mark_gone {
                // This source ends here, not in `end_wait`.
                if let Some(w) = c.waiting.as_mut() {
                    w.watch = None;
                }
                let step = c.link.session_over();
                c.step(step);
                return Ok(PostAction::Remove);
            }
            if seen.socket {
                let step = c.link.socket_seen();
                c.step(step);
            }
            Ok(PostAction::Continue)
        });
        inserted.map_err(|err| tracing::warn!(error = %err.error, "cannot watch for the desktop")).ok()
    }

    /// Connect on a thread of its own: a compositor that is still starting
    /// answers the registry only once its loop runs.
    fn try_connect(&mut self) {
        let (Some(w), Some(path)) = (self.waiting.as_mut(), self.link.socket()) else { return };
        if w.trying {
            w.again = true;
            return;
        }
        let (tx, path) = (w.tries.0.clone(), path.to_owned());
        let spawned = std::thread::Builder::new().name("nova-app-reconnect".into()).spawn(move || {
            let _ = tx.send(connect::connect(&path));
        });
        match spawned {
            Ok(_) => w.trying = true,
            Err(err) => tracing::warn!(%err, "no thread to connect with; the next sign of the desktop tries again"),
        }
    }

    /// What a try got: the window back, or another wait.
    fn tried(&mut self, got: Result<Fresh, String>) {
        let again = match self.waiting.as_mut() {
            Some(w) => {
                w.trying = false;
                std::mem::take(&mut w.again)
            }
            None => return,
        };
        let err = match got.and_then(|fresh| self.adopt(fresh)) {
            Ok(()) => {
                let step = self.link.connected();
                return self.step(step);
            }
            Err(err) => err,
        };
        tracing::debug!(%err, "the desktop is not back yet");
        let step = self.link.failed();
        if again {
            self.try_connect();
        } else {
            self.step(step);
        }
    }

    fn retry(&mut self, after: Duration) {
        let Some(w) = self.waiting.as_ref() else { return };
        if w.retry.is_some() {
            return;
        }
        let timer = self.handle.insert_source(Timer::from_duration(after), |_, _, c: &mut Client| {
            if let Some(w) = c.waiting.as_mut() {
                w.retry = None;
            }
            c.try_connect();
            TimeoutAction::Drop
        });
        if let (Some(w), Ok(token)) = (self.waiting.as_mut(), timer) {
            w.retry = Some(token);
        }
    }

    /// Take a new connection: its globals, the loop's source, the window.
    fn adopt(&mut self, (conn, globals, queue): Fresh) -> Result<(), String> {
        let qh = queue.handle();
        let bound = connect::bind(&globals, &qh)?;
        let token = WaylandSource::new(conn.clone(), queue).insert(self.handle.clone()).map_err(|e| format!("Wayland source: {}", e.error))?;
        (self.conn, self.qh, self.wayland) = (conn, qh, Some(token));
        let xdg_shell = self.take_globals(bound);
        self.open_window(&globals, &xdg_shell);
        self.take_scene(&globals);
        // The log's "first frame shown" counts from here.
        (self.start, self.first_frame) = (super::startup::Timeline::new(Instant::now()), true);
        let _ = self.conn.flush();
        Ok(())
    }

    /// The window is back: the wait's sources go.
    fn back(&mut self) {
        if let Some(w) = self.end_wait() {
            let s = w.since.elapsed().as_secs_f64();
            tracing::info!(after_s = format!("{s:.2}"), size = ?self.again, maximized = self.maximized, "back on the desktop");
        }
    }

    /// No desktop to come back to: finish the work in progress, then exit.
    fn give_up(&mut self, why: &str) {
        self.end_wait();
        self.stop_launches();
        if self.app.busy() {
            tracing::info!("{why}; exiting once the work in progress is done");
            self.closing = true;
        } else {
            tracing::info!("{why}; exiting");
            self.exit = true;
        }
    }

    fn end_wait(&mut self) -> Option<Waiting> {
        let mut w = self.waiting.take()?;
        for token in [w.watch.take(), w.retry.take(), Some(w.tries.1)].into_iter().flatten() {
            self.handle.remove(token);
        }
        Some(w)
    }
}

/// The window came back and the compositor placed it anew at `got`, a size
/// of its own (NovaOS sizes the windows it opens): ask it over its control
/// socket for the `had` body size again, where the window now is. Once per
/// reconnect, on a thread: it waits for answers (each within the socket's
/// reply limit). No thread, no answer: the window keeps the new size.
pub(super) fn ask_for_size(app_id: &'static str, had: (u32, u32), got: (u32, u32)) {
    let spawned = std::thread::Builder::new().name("nova-app-size".into()).spawn(move || {
        let Ok(mut c) = nova_ipc::Client::connect() else { return };
        let Ok(windows) = c.windows() else { return };
        let pid = std::process::id();
        let Some(w) = windows.iter().find(|w| w.pid == Some(pid) && w.app_id == app_id) else { return };
        // The frame around the body (a title bar) stays as it is.
        let f = w.frame;
        let frame = nova_ipc::Frame { w: f.w + had.0 as f32 - got.0 as f32, h: f.h + had.1 as f32 - got.1 as f32, ..f };
        if let Err(err) = c.act(&nova_ipc::Request::SetFrame { id: w.id, frame }) {
            tracing::info!(%err, "the window keeps the size the desktop gave it");
        }
    });
    if let Err(err) = spawned {
        tracing::info!(%err, "the window keeps the size the desktop gave it");
    }
}

/// An inotify descriptor on `dir` for files made, moved in, removed or
/// moved out. (A file's removal is told at once; the folder's own would
/// not be while any socket in it is open.)
fn watch_folder(dir: &Path) -> io::Result<OwnedFd> {
    let path = CString::new(dir.as_os_str().as_bytes()).map_err(io::Error::other)?;
    // Safety: plain system calls; the descriptor is owned from here on.
    unsafe {
        let fd = libc::inotify_init1(libc::IN_NONBLOCK | libc::IN_CLOEXEC);
        if fd < 0 {
            return Err(io::Error::last_os_error());
        }
        let fd = OwnedFd::from_raw_fd(fd);
        if libc::inotify_add_watch(fd.as_raw_fd(), path.as_ptr(), libc::IN_CREATE | libc::IN_MOVED_TO | libc::IN_DELETE | libc::IN_MOVED_FROM) < 0 {
            return Err(io::Error::last_os_error());
        }
        Ok(fd)
    }
}

#[cfg(test)]
mod tests {
    use super::*;
    use std::os::unix::net::UnixListener;

    fn seen(fd: &OwnedFd, name: &str) -> bool {
        let mut buf = [0u8; 4096];
        // Safety: reading into a buffer of the given size.
        let n = unsafe { libc::read(fd.as_raw_fd(), buf.as_mut_ptr().cast(), buf.len()) };
        link::scan(&buf[..n.max(0) as usize], std::ffi::OsStr::new(name), std::ffi::OsStr::new("wayland-t.alive")).socket
    }

    #[test]
    fn the_watch_sees_the_socket_come_back_and_the_mark_go() {
        let dir = std::env::temp_dir().join(format!("nova-app-watch-{}", std::process::id()));
        let _ = std::fs::remove_dir_all(&dir);
        std::fs::create_dir(&dir).unwrap();
        let fd = watch_folder(&dir).unwrap();
        assert!(!seen(&fd, "wayland-t"), "nothing yet, and no wait for it");
        std::fs::write(dir.join("wayland-t.alive"), "").unwrap();
        std::fs::write(dir.join("wayland-t.lock"), "").unwrap();
        assert!(!seen(&fd, "wayland-t"), "not the lock");
        let socket = UnixListener::bind(dir.join("wayland-t")).unwrap();
        assert!(seen(&fd, "wayland-t"));
        // The mark goes while a socket in the folder is still open.
        std::fs::remove_file(dir.join("wayland-t.alive")).unwrap();
        let mut buf = [0u8; 4096];
        // Safety: reading into a buffer of the given size.
        let n = unsafe { libc::read(fd.as_raw_fd(), buf.as_mut_ptr().cast(), buf.len()) };
        assert!(link::scan(&buf[..n.max(0) as usize], std::ffi::OsStr::new("wayland-t"), std::ffi::OsStr::new("wayland-t.alive")).mark_gone);
        drop(socket);
        std::fs::remove_dir_all(&dir).unwrap();
    }
}
