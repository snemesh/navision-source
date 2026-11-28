// SPDX-License-Identifier: FSL-1.1-ALv2
// Copyright (c) 2026 Sergey Nemesh <snemesh@gmail.com>
//! A `nova-keeper` session shown in an app: the programs live in the
//! keeper (they outlive the window and NovaOS), this side is a terminal in
//! foot's place ([`nova_keep::embed`]). One thread a session reads the
//! output, parses it into the [`Screen`] and writes the keys; the window
//! only takes the view. It sleeps in `poll` until the programs write, the
//! window sends keys or a size, or the session ends; it wakes the window
//! once per batch of output (a flood is one wake a frame, not one a read).

use crate::screen::Screen;
use nova_keep::embed::{self, Attached};
use std::{
    ffi::OsString,
    io,
    os::fd::{AsRawFd, FromRawFd, OwnedFd, RawFd},
    path::PathBuf,
    sync::{
        atomic::{AtomicBool, AtomicI64, Ordering},
        mpsc::{self, Receiver, Sender, TryRecvError},
        Arc, Mutex, MutexGuard,
    },
};

/// Wakes the window's event loop from the reader thread.
pub type Wake = Arc<dyn Fn() + Send + Sync>;

/// Where a session comes from.
#[derive(Debug, Clone)]
pub enum Source {
    /// A new session of `owner` running `argv` (a login shell when empty)
    /// in `cwd`, started with the keeper at `exe`.
    Start { exe: PathBuf, dir: PathBuf, owner: String, cwd: PathBuf, argv: Vec<OsString> },
    /// Session `id` of `dir`, already running.
    Attach { dir: PathBuf, id: u32 },
}

/// How a session stopped being shown here.
#[derive(Debug, Clone, PartialEq, Eq)]
pub enum Ending {
    /// Its program ended with this status.
    Exited(i32),
    /// Another terminal took it (it lives on there).
    Taken,
    /// It could not be started or shown, or went without a word.
    Lost(String),
}

#[derive(Debug, Clone, PartialEq, Eq)]
pub enum State {
    Starting,
    Running,
    Ended(Ending),
}

enum Cmd {
    Input(Vec<u8>),
    Resize(u16, u16),
    Kill,
}

struct Shared {
    screen: Mutex<Box<dyn Screen>>,
    state: Mutex<State>,
    /// The keeper's id, -1 until a new session has one.
    id: AtomicI64,
    /// The screen changed since the window last drew it.
    dirty: AtomicBool,
    /// The size asked for last, taken when the session is attached.
    size: Mutex<(u16, u16)>,
}

/// A session on view. Dropping it lets the session go on in the keeper.
pub struct Session {
    shared: Arc<Shared>,
    tx: Sender<Cmd>,
    /// Writing to it wakes the reader.
    poke: OwnedFd,
}

impl Session {
    /// Show `source` in `screen`, `cols`×`rows`; `wake` is called when
    /// there is something new to draw.
    pub fn open(source: Source, screen: Box<dyn Screen>, cols: u16, rows: u16, wake: Wake) -> io::Result<Self> {
        let (poked, poke) = pipe()?;
        let (tx, rx) = mpsc::channel();
        let id = match &source {
            Source::Attach { id, .. } => *id as i64,
            Source::Start { .. } => -1,
        };
        let shared = Arc::new(Shared { screen: Mutex::new(screen), state: Mutex::new(State::Starting), id: AtomicI64::new(id), dirty: AtomicBool::new(false), size: Mutex::new((cols, rows)) });
        let reader = Reader { shared: shared.clone(), rx, poked, wake, pending: Vec::new() };
        std::thread::Builder::new().name("nova-term".into()).spawn(move || reader.run(source))?;
        Ok(Self { shared, tx, poke })
    }

    /// The keeper's id of the session, once it has one.
    pub fn id(&self) -> Option<u32> {
        u32::try_from(self.shared.id.load(Ordering::Acquire)).ok()
    }

    pub fn state(&self) -> State {
        lock(&self.shared.state).clone()
    }

    /// Whether there is something new to draw; clears it.
    pub fn take_dirty(&self) -> bool {
        self.shared.dirty.swap(false, Ordering::AcqRel)
    }

    /// The screen, for the time of a draw or a question.
    pub fn screen(&self) -> MutexGuard<'_, Box<dyn Screen>> {
        lock(&self.shared.screen)
    }

    /// Keys, a paste or a mouse report for the programs.
    pub fn send(&self, bytes: Vec<u8>) {
        if !bytes.is_empty() {
            self.command(Cmd::Input(bytes));
        }
    }

    /// The pane is `cols`×`rows` now; nothing is sent when it was already.
    pub fn resize(&self, cols: u16, rows: u16) {
        let mut size = lock(&self.shared.size);
        if *size != (cols, rows) {
            *size = (cols, rows);
            drop(size);
            self.command(Cmd::Resize(cols, rows));
        }
    }

    /// End the session: its programs get SIGHUP, as when a window closes.
    pub fn kill(&self) {
        self.command(Cmd::Kill);
    }

    fn command(&self, cmd: Cmd) {
        if self.tx.send(cmd).is_ok() {
            // A full pipe already wakes the reader.
            let _ = write(self.poke.as_raw_fd(), b"!");
        }
    }
}

struct Reader {
    shared: Arc<Shared>,
    rx: Receiver<Cmd>,
    poked: OwnedFd,
    wake: Wake,
    /// Bytes for the session's PTY that it has not taken yet: keys, pastes
    /// and the terminal's answers, in order.
    pending: Vec<u8>,
}

/// Read this much of the output at most before the screen is drawn from
/// it: a flood is parsed in big pieces, and a small write is not waited on.
const CHUNK: usize = 64 * 1024;

impl Reader {
    fn run(mut self, source: Source) {
        let ending = match self.show(source) {
            Ok(ending) => ending,
            Err(e) => Ending::Lost(e.to_string()),
        };
        *lock(&self.shared.state) = State::Ended(ending);
        self.changed();
    }

    fn show(&mut self, source: Source) -> io::Result<Ending> {
        let (dir, id) = match source {
            Source::Attach { dir, id } => (dir, id),
            Source::Start { exe, dir, owner, cwd, argv } => {
                let id = embed::spawn(&exe, &dir, &owner, &cwd, &argv)?;
                self.shared.id.store(id as i64, Ordering::Release);
                (dir, id)
            }
        };
        let (cols, rows) = *lock(&self.shared.size);
        let attached = embed::attach(&dir, id, cols, rows)?;
        lock(&self.shared.screen).resize(cols, rows);
        // The size is settled: the keeper starts the program (or draws the
        // screen again) without waiting.
        attached.resize(cols, rows)?;
        set_nonblocking(attached.screen.as_raw_fd())?;
        attached.conn.set_nonblocking(true)?;
        *lock(&self.shared.state) = State::Running;
        self.changed();
        self.pump(&dir, id, &attached)
    }

    /// Move the bytes until the session is over for this window.
    fn pump(&mut self, dir: &std::path::Path, id: u32, a: &Attached) -> io::Result<Ending> {
        let mut buf = vec![0u8; CHUNK];
        let mut said = Vec::new();
        let mut output = true;
        loop {
            let keys = if self.pending.is_empty() { -1 } else { a.keys.as_raw_fd() };
            let screen = if output { a.screen.as_raw_fd() } else { -1 };
            let mut fds = [pollfd(self.poked.as_raw_fd(), libc::POLLIN), pollfd(screen, libc::POLLIN), pollfd(a.conn.as_raw_fd(), libc::POLLIN), pollfd(keys, libc::POLLOUT)];
            poll(&mut fds)?;
            if fds[1].revents != 0 {
                output = self.output(a.screen.as_raw_fd(), &mut buf).0;
            }
            if fds[3].revents != 0 {
                self.flush(a.keys.as_raw_fd());
            }
            if fds[0].revents != 0 {
                let mut drain = [0u8; 64];
                while matches!(read(self.poked.as_raw_fd(), &mut drain), Ok(n) if n > 0) {}
                loop {
                    match self.rx.try_recv() {
                        Ok(Cmd::Input(bytes)) => self.pending.extend_from_slice(&bytes),
                        Ok(Cmd::Resize(cols, rows)) => {
                            lock(&self.shared.screen).resize(cols, rows);
                            let _ = a.resize(cols, rows);
                            self.changed();
                        }
                        Ok(Cmd::Kill) => {
                            // The session answers at once; it then says
                            // `Exited` on this connection and goes.
                            if let Err(e) = nova_keep::request(dir, id, &nova_keep::Request::Kill) {
                                tracing::warn!(id, %e, "cannot end the terminal session");
                            }
                        }
                        // The window let the session go: it lives on.
                        Err(TryRecvError::Disconnected) => return Ok(Ending::Taken),
                        Err(TryRecvError::Empty) => break,
                    }
                }
                if !self.pending.is_empty() {
                    self.flush(a.keys.as_raw_fd());
                }
            }
            if fds[2].revents != 0 {
                let mut line = [0u8; 1024];
                match read(a.conn.as_raw_fd(), &mut line) {
                    Ok(0) => return Ok(Ending::Lost(format!("terminal session {id} went without a word"))),
                    Ok(n) => said.extend_from_slice(&line[..n]),
                    Err(e) if e.kind() == io::ErrorKind::WouldBlock => {}
                    Err(e) => return Ok(Ending::Lost(format!("terminal session {id}: {e}"))),
                }
                if let Some(end) = embed::ending(&mut said) {
                    // Its last words may already wait in the PTY.
                    while output {
                        let (open, got) = self.output(a.screen.as_raw_fd(), &mut buf);
                        output = open && got;
                    }
                    return Ok(end.map_or(Ending::Taken, Ending::Exited));
                }
            }
        }
    }

    /// Parse what the programs wrote: whether more may come, and whether
    /// anything came now.
    fn output(&mut self, fd: RawFd, buf: &mut [u8]) -> (bool, bool) {
        let (n, open) = match read(fd, buf) {
            Ok(0) => (0, false),
            Ok(n) => (n, true),
            Err(e) if e.kind() == io::ErrorKind::WouldBlock => (0, true),
            // EIO: the session let this terminal go.
            Err(_) => (0, false),
        };
        if n > 0 {
            let mut screen = lock(&self.shared.screen);
            screen.feed(&buf[..n]);
            let replies = screen.take_replies();
            drop(screen);
            self.pending.extend_from_slice(&replies);
            self.changed();
        }
        (open, n > 0)
    }

    /// Write what waits for the session's PTY, as much as it takes now.
    fn flush(&mut self, fd: RawFd) {
        match write(fd, &self.pending) {
            Ok(n) => {
                self.pending.drain(..n);
            }
            Err(e) if e.kind() == io::ErrorKind::WouldBlock => {}
            // The PTY is gone; the connection says why.
            Err(_) => self.pending.clear(),
        }
    }

    /// Something new to draw: wake the window, unless a wake it has not
    /// drawn yet is on its way.
    fn changed(&self) {
        if !self.shared.dirty.swap(true, Ordering::AcqRel) {
            (self.wake)();
        }
    }
}

fn lock<T>(m: &Mutex<T>) -> MutexGuard<'_, T> {
    m.lock().unwrap_or_else(|e| e.into_inner())
}

fn pollfd(fd: RawFd, events: libc::c_short) -> libc::pollfd {
    libc::pollfd { fd, events, revents: 0 }
}

/// Sleep until one of `fds` is ready; no timeout: a session is shown for
/// as long as it lives, and every way it ends wakes this.
fn poll(fds: &mut [libc::pollfd]) -> io::Result<()> {
    loop {
        // SAFETY: `fds` is a live slice of pollfds of its own length.
        if unsafe { libc::poll(fds.as_mut_ptr(), fds.len() as libc::nfds_t, -1) } >= 0 {
            return Ok(());
        }
        let err = io::Error::last_os_error();
        if err.kind() != io::ErrorKind::Interrupted {
            return Err(err);
        }
    }
}

fn read(fd: RawFd, buf: &mut [u8]) -> io::Result<usize> {
    loop {
        // SAFETY: `buf` is writable for its length.
        let n = unsafe { libc::read(fd, buf.as_mut_ptr().cast(), buf.len()) };
        if n >= 0 {
            return Ok(n as usize);
        }
        let err = io::Error::last_os_error();
        if err.kind() != io::ErrorKind::Interrupted {
            return Err(err);
        }
    }
}

fn write(fd: RawFd, buf: &[u8]) -> io::Result<usize> {
    loop {
        // SAFETY: `buf` is readable for its length.
        let n = unsafe { libc::write(fd, buf.as_ptr().cast(), buf.len()) };
        if n >= 0 {
            return Ok(n as usize);
        }
        let err = io::Error::last_os_error();
        if err.kind() != io::ErrorKind::Interrupted {
            return Err(err);
        }
    }
}

fn set_nonblocking(fd: RawFd) -> io::Result<()> {
    // SAFETY: fcntl on a descriptor the caller owns.
    unsafe {
        let flags = libc::fcntl(fd, libc::F_GETFL);
        if flags < 0 || libc::fcntl(fd, libc::F_SETFL, flags | libc::O_NONBLOCK) < 0 {
            return Err(io::Error::last_os_error());
        }
    }
    Ok(())
}

/// A pipe that wakes the reader: both ends close on exec and never block.
fn pipe() -> io::Result<(OwnedFd, OwnedFd)> {
    let mut fds = [0; 2];
    // SAFETY: pipe2 fills both descriptors on success.
    if unsafe { libc::pipe2(fds.as_mut_ptr(), libc::O_CLOEXEC | libc::O_NONBLOCK) } < 0 {
        return Err(io::Error::last_os_error());
    }
    Ok(unsafe { (OwnedFd::from_raw_fd(fds[0]), OwnedFd::from_raw_fd(fds[1])) })
}
