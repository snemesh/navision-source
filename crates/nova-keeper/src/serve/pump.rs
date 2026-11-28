// SPDX-License-Identifier: FSL-1.1-ALv2
// Copyright (c) 2026 Sergey Nemesh <snemesh@gmail.com>
//! The pump: the one thread on the way from the programs to foot. It reads
//! the PTY and writes the bytes, unchanged, to the tty of the attached foot
//! (passed over the socket), then hands a copy to the screen thread. The
//! keys go the other way without it: the attach client writes them to the
//! PTY itself. It sleeps in `poll` until the programs write, foot has room
//! for what waits ([`out`](super::out)), the client says something, the
//! control thread or the child's waiter wake it, or a new terminal's size
//! or a stalled one's deadline is due. It never waits for foot: a foot
//! that hangs is given up and the next terminal takes the session.

use super::{child, out::Out, pace::Pacer, shadow::{Shadow, ToScreen}, tell::Tell, typing::Choice, Shared};
use crate::sys::{self, pollfd};
use nova_keep::{encode, typing::Typing, Reply, Request};
use std::{
    fs::File,
    io::{self, Write},
    os::{
        fd::{AsRawFd, OwnedFd, RawFd},
        unix::net::UnixStream,
    },
    sync::{
        atomic::Ordering,
        mpsc::{self, Receiver, Sender},
        Arc,
    },
    time::{Duration, Instant},
};

pub enum Cmd {
    /// A terminal wants the session; `tty` is its terminal.
    Attach { conn: UnixStream, tty: OwnedFd },
    /// The session's program ended with this status.
    Exited(i32),
}

/// Sends the pump a command and wakes it.
#[derive(Clone)]
pub struct Wake {
    tx: Sender<Cmd>,
    pipe: Arc<OwnedFd>,
}

impl Wake {
    pub fn send(&self, cmd: Cmd) {
        if self.tx.send(cmd).is_ok() {
            // A full pipe already wakes the pump.
            let _ = sys::write(self.pipe.as_raw_fd(), b"!");
        }
    }
}

struct Client {
    conn: UnixStream,
    /// To its tty.
    out: Out,
    /// What the programs wrote on its way there, typed when chosen.
    pace: Pacer,
    said: Vec<u8>,
    /// foot starts its program before its window has a size and sets the
    /// real one a moment later. Until then (or [`SETTLE`]) the session
    /// waits: one size for the programs, one redraw, no reflow in between.
    settle_by: Option<Instant>,
}

/// How long a new terminal may take to get its real size. The attach
/// client holds foot's keys as long, so none reaches a program before the
/// size does.
pub(crate) const SETTLE: Duration = Duration::from_millis(60);

/// How long a terminal may take nothing before it is given up: foot hangs,
/// or is stopped, and the session must not hang with it.
const STALL: Duration = Duration::from_secs(5);

/// Read this much at most before passing it on: big enough that a flood
/// goes in few writes, and no waiting for more than is there.
const CHUNK: usize = 64 * 1024;

pub struct Pump {
    id: u32,
    program: child::Program,
    shadow: Shadow,
    shared: Arc<Shared>,
    rx: Receiver<Cmd>,
    woken: OwnedFd,
    wake: Wake,
    master: OwnedFd,
    /// The PTY's other end until the program starts on it.
    slave: Option<OwnedFd>,
    /// The PTY still has writers (false after EIO: nothing to poll for).
    open: bool,
    client: Option<Client>,
    stall: Duration,
    /// «Печать по буквам» as Settings has it now.
    choice: Choice,
    typing: Option<Typing>,
    /// The compositor hears when this session types, for its sound.
    tell: Tell,
}

impl Pump {
    pub fn new(id: u32, program: child::Program, shadow: Shadow, shared: Arc<Shared>) -> io::Result<(Wake, Self)> {
        let (woken, pipe) = sys::pipe()?;
        let (tx, rx) = mpsc::channel();
        let wake = Wake { tx, pipe: Arc::new(pipe) };
        let (master, slave) = child::open_pty()?;
        sys::set_nonblocking(master.as_raw_fd())?;
        shadow.send(ToScreen::Master(File::from(master.try_clone()?)));
        shared.master.store(master.as_raw_fd(), Ordering::Release);
        let (choice, typing) = Choice::new();
        let slave = Some(slave);
        let tell = Tell::new(id);
        let (wake2, open, client, stall) = (wake.clone(), false, None, STALL);
        let pump = Self { id, program, shadow, shared, rx, woken, wake: wake2, master, slave, open, client, stall, choice, typing, tell };
        Ok((wake, pump))
    }

    /// Move the bytes until the session ends; returns only when it cannot
    /// go on.
    pub fn run(mut self) -> io::Error {
        let mut buf = vec![0u8; CHUNK];
        loop {
            let settle_by = self.client.as_ref().and_then(|c| c.settle_by);
            let stall_by = self.client.as_ref().and_then(|c| c.out.stall_by());
            // A terminal that is settling gets nothing yet, nor one that
            // has not taken what came before; the programs wait.
            let master = if self.open && settle_by.is_none() && stall_by.is_none() { self.master.as_raw_fd() } else { -1 };
            let conn = self.client.as_ref().map_or(-1, |c| c.conn.as_raw_fd());
            let tty = self.client.as_ref().filter(|c| c.out.waiting()).map_or(-1, |c| c.out.fd());
            // Letters waiting to be typed are due when the terminal has
            // taken what came before them.
            let beat_by = self.client.as_ref().filter(|c| !c.out.waiting()).and_then(|c| c.pace.due());
            let mut fds = [
                pollfd(self.woken.as_raw_fd(), libc::POLLIN),
                pollfd(master, libc::POLLIN),
                pollfd(conn, libc::POLLIN),
                pollfd(tty, libc::POLLOUT),
                pollfd(self.choice.fd(), libc::POLLIN),
            ];
            let due = [settle_by, stall_by, beat_by].into_iter().flatten().min();
            let timeout = due.map_or(-1, |t| t.saturating_duration_since(Instant::now()).as_millis() as i32 + 1);
            // `sys::poll` goes on after a signal; any other error would come
            // back at once, for ever: the session ends instead of spinning.
            if let Err(e) = sys::poll(&mut fds, timeout) {
                return e;
            }
            if fds[3].revents != 0 {
                self.flush();
            }
            if fds[1].revents != 0 {
                self.pass_output(&mut buf);
            }
            if fds[2].revents != 0 {
                self.hear_client();
            }
            if fds[4].revents != 0 {
                if let Some(typing) = self.choice.changed() {
                    self.set_typing(typing);
                }
            }
            if beat_by.is_some_and(|t| Instant::now() >= t) {
                self.beat();
            }
            let typing = self.client.as_ref().is_some_and(|c| c.pace.due().is_some());
            self.tell.typing(typing, Instant::now());
            if fds[0].revents != 0 {
                let mut drain = [0u8; 64];
                while matches!(sys::read(self.woken.as_raw_fd(), &mut drain), Ok(n) if n > 0) {}
                while let Ok(cmd) = self.rx.try_recv() {
                    match cmd {
                        Cmd::Attach { conn, tty } => self.attach(conn, tty),
                        Cmd::Exited(status) => self.exited(status, &mut buf),
                    }
                }
            }
            if self.client.as_ref().and_then(|c| c.settle_by).is_some_and(|t| Instant::now() >= t) {
                self.settle();
            }
            if self.client.as_ref().is_some_and(|c| c.out.stalled(Instant::now())) {
                self.give_up();
            }
        }
    }

    /// Pass on what waits for the terminal, as much as it takes now.
    fn flush(&mut self) {
        let Some(c) = self.client.as_mut() else { return };
        if c.out.flush(Instant::now()).is_err() {
            // foot is gone; the client goes with it.
            self.detach();
        }
    }

    /// Pass on what the programs wrote; `false` when nothing was there.
    fn pass_output(&mut self, buf: &mut [u8]) -> bool {
        let master = self.master.as_raw_fd();
        let mut n = 0;
        while n < buf.len() {
            match sys::read(master, &mut buf[n..]) {
                Ok(0) => {
                    self.open = false;
                    break;
                }
                Ok(k) => n += k,
                Err(e) if e.kind() == io::ErrorKind::WouldBlock => break,
                // EIO: no program has the terminal open any more.
                Err(_) => {
                    self.open = false;
                    break;
                }
            }
        }
        if n == 0 {
            return false;
        }
        if let Some(c) = self.client.as_mut() {
            let now = Instant::now();
            let mut shown = Vec::new();
            c.pace.push(&buf[..n], now, &mut shown);
            if !shown.is_empty() && c.out.send(&shown, now).is_err() {
                // foot is gone; the client goes with it.
                self.detach();
            }
        }
        self.shadow.bytes(buf[..n].to_vec());
        true
    }

    /// Pass on the letters due now.
    fn beat(&mut self) {
        let Some(c) = self.client.as_mut() else { return };
        let now = Instant::now();
        let mut shown = Vec::new();
        c.pace.beat(now, &mut shown);
        if !shown.is_empty() && c.out.send(&shown, now).is_err() {
            self.detach();
        }
    }

    /// Settings changed «Печать по буквам»: off shows what waits at once.
    fn set_typing(&mut self, typing: Option<Typing>) {
        self.typing = typing;
        let Some(c) = self.client.as_mut() else { return };
        let mut shown = Vec::new();
        c.pace.set(typing, &mut shown);
        if !shown.is_empty() && c.out.send(&shown, Instant::now()).is_err() {
            self.detach();
        }
    }

    fn hear_client(&mut self) {
        let Some(c) = self.client.as_mut() else { return };
        let mut buf = [0u8; 512];
        match sys::read(c.conn.as_raw_fd(), &mut buf) {
            Ok(0) => return self.detach(),
            Ok(n) => c.said.extend_from_slice(&buf[..n]),
            Err(e) if e.kind() == io::ErrorKind::WouldBlock => return,
            Err(_) => return self.detach(),
        }
        let mut resized = false;
        while let Some(end) = c.said.iter().position(|&b| b == b'\n') {
            let line: Vec<u8> = c.said.drain(..=end).collect();
            resized |= nova_keep::decode::<Request>(&line).is_ok_and(|r| r == Request::Resize);
        }
        if c.said.len() > 4096 {
            return self.detach();
        }
        if !resized {
            return;
        }
        if c.settle_by.is_some() {
            // The real size has come: no need to wait any longer.
            self.settle();
        } else {
            self.resize();
        }
    }

    /// Take a new terminal: it gets the PTY for its keys at once, the
    /// screen once its size is settled.
    fn attach(&mut self, conn: UnixStream, tty: OwnedFd) {
        if let Some(mut old) = self.client.take() {
            let _ = old.conn.write_all(&encode(&Reply::Detached));
        }
        let out = match Out::new(tty, self.stall) {
            Ok(out) => out,
            Err(e) => {
                let _ = (&conn).write_all(&encode(&Reply::Error { message: format!("cannot write to the terminal: {e}") }));
                return;
            }
        };
        if sys::send_fd(&conn, &encode(&Reply::Attached), self.master.as_raw_fd()).is_err() || conn.set_nonblocking(true).is_err() {
            return;
        }
        // A new terminal starts from the screen's copy: what an old one had
        // still to type is in it.
        self.client = Some(Client { conn, out, pace: Pacer::new(self.typing), said: Vec::new(), settle_by: Some(Instant::now() + SETTLE) });
        self.shadow.send(ToScreen::Attached(true));
        self.shared.attached.store(true, Ordering::Release);
    }

    /// The terminal has its size: start the program at it, or draw the
    /// screen again in it.
    fn settle(&mut self) {
        let Some(c) = self.client.as_mut() else { return };
        c.settle_by = None;
        let ws = size_of(c.out.fd());
        let master = self.master.as_raw_fd();
        let before = sys::winsize(master).ok();
        let _ = sys::set_winsize(master, &ws);
        self.shadow.send(ToScreen::Resize(ws.ws_col, ws.ws_row));
        if let Some(slave) = self.slave.take() {
            if let Err(e) = self.start(slave) {
                if let Some(c) = self.client.as_mut() {
                    let _ = c.conn.set_nonblocking(false);
                    let _ = c.conn.write_all(&encode(&Reply::Error { message: format!("cannot start {:?}: {e}", self.program.argv) }));
                }
                // Nothing runs, nothing to keep.
                super::leave(self.id);
            }
            return;
        }
        let redraw = self.shadow.ask(ToScreen::Redraw).unwrap_or_default();
        if self.client.as_mut().is_some_and(|c| c.out.send(&redraw, Instant::now()).is_err()) {
            return self.detach();
        }
        // Full-screen programs draw themselves again, scroll regions and
        // all; a new size has told them already.
        if before.is_some_and(|b| (b.ws_col, b.ws_row) == (ws.ws_col, ws.ws_row)) {
            signal_foreground(master, libc::SIGWINCH);
        }
    }

    /// The first terminal starts the program.
    fn start(&mut self, slave: OwnedFd) -> io::Result<()> {
        let mut child = child::spawn(&self.program, self.id, slave)?;
        self.shared.child.store(child.id() as i32, Ordering::Release);
        let wake = self.wake.clone();
        std::thread::Builder::new()
            .name("waiter".into())
            .spawn(move || {
                let status = child.wait().map(child::status_code).unwrap_or(1);
                wake.send(Cmd::Exited(status));
            })?;
        self.open = true;
        Ok(())
    }

    fn resize(&mut self) {
        let Some(c) = &self.client else { return };
        let ws = size_of(c.out.fd());
        let _ = sys::set_winsize(self.master.as_raw_fd(), &ws);
        self.shadow.send(ToScreen::Resize(ws.ws_col, ws.ws_row));
    }

    /// The terminal took nothing for [`STALL`] (foot hangs or is stopped):
    /// it is let go as if another had taken the session, and the screen
    /// copy waits for the next one.
    fn give_up(&mut self) {
        if let Some(c) = self.client.as_ref() {
            let _ = (&c.conn).write_all(&encode(&Reply::Detached));
        }
        self.detach();
    }

    /// Wait until the terminal has taken what waits for it, or give it up.
    fn drain(&mut self) {
        while let Some(by) = self.client.as_ref().and_then(|c| c.out.stall_by()) {
            let Some(c) = self.client.as_ref() else { return };
            let wait = by.saturating_duration_since(Instant::now()).as_millis() as i32 + 1;
            let _ = sys::poll(&mut [pollfd(c.out.fd(), libc::POLLOUT)], wait);
            self.flush();
            if self.client.as_ref().is_some_and(|c| c.out.stalled(Instant::now())) {
                self.give_up();
            }
        }
    }

    fn detach(&mut self) {
        if self.client.take().is_some() {
            self.shadow.send(ToScreen::Attached(false));
            self.shared.attached.store(false, Ordering::Release);
        }
    }

    /// The program ended: pass on its last words, tell the client, and go.
    fn exited(&mut self, status: i32, buf: &mut [u8]) -> ! {
        // Its last writes may still be on their way through the PTY; what
        // waits to be typed goes at once.
        self.set_typing(None);
        while self.open {
            self.drain();
            let ready = matches!(sys::poll(&mut [pollfd(self.master.as_raw_fd(), libc::POLLIN)], 50), Ok(n) if n > 0);
            if !ready || !self.pass_output(buf) {
                break;
            }
        }
        self.drain();
        if let Some(c) = self.client.as_mut() {
            let _ = c.conn.set_nonblocking(false);
            let _ = c.conn.write_all(&encode(&Reply::Exited { status }));
        }
        super::leave(self.id)
    }
}

/// A terminal's size, or 80×24 when it has none yet.
fn size_of(tty: RawFd) -> libc::winsize {
    sys::winsize(tty).ok().filter(|w| w.ws_col > 0 && w.ws_row > 0).unwrap_or(libc::winsize { ws_row: 24, ws_col: 80, ws_xpixel: 0, ws_ypixel: 0 })
}

/// Signal the job in the foreground of the PTY.
pub fn signal_foreground(master: RawFd, signal: libc::c_int) {
    let pgrp = unsafe { libc::tcgetpgrp(master) };
    if pgrp > 0 {
        unsafe { libc::kill(-pgrp, signal) };
    }
}

#[cfg(test)]
mod tests {
    use super::*;
    use std::sync::atomic::{AtomicBool, AtomicI32};

    /// A terminal of the test in foot's place: the test holds foot's end of
    /// the tty (`master`) and the attach client's end of the socket.
    struct Term {
        master: OwnedFd,
        conn: UnixStream,
    }

    impl Term {
        fn attach(wake: &Wake) -> Self {
            let (master, tty) = child::open_pty().unwrap();
            sys::set_nonblocking(master.as_raw_fd()).unwrap();
            let (conn, theirs) = UnixStream::pair().unwrap();
            conn.set_read_timeout(Some(Duration::from_secs(10))).unwrap();
            wake.send(Cmd::Attach { conn: theirs, tty });
            let mut buf = [0; 256];
            let (n, pty) = sys::recv_fd(&conn, &mut buf).expect("the session answers");
            assert_eq!(nova_keep::decode::<Reply>(&buf[..n]).unwrap(), Reply::Attached);
            assert!(pty.is_some(), "the PTY for the keys");
            Self { master, conn }
        }

        /// Read the tty until `what` shows up.
        fn shows(&self, what: &str) {
            let until = Instant::now() + Duration::from_secs(10);
            let mut seen = Vec::new();
            while !String::from_utf8_lossy(&seen).contains(what) {
                assert!(Instant::now() < until, "{what:?} never came");
                let mut buf = [0; 4096];
                match sys::read(self.master.as_raw_fd(), &mut buf) {
                    Ok(n) if n > 0 => seen.extend_from_slice(&buf[..n]),
                    _ => std::thread::sleep(Duration::from_millis(5)),
                }
            }
        }

        /// The next line the session says.
        fn hears(&self) -> Reply {
            let mut line = Vec::new();
            let mut b = [0u8; 1];
            while line.last() != Some(&b'\n') {
                assert_eq!(sys::read(self.conn.as_raw_fd(), &mut b).expect("the session says something"), 1);
                line.push(b[0]);
            }
            nova_keep::decode(&line).unwrap()
        }
    }

    #[test]
    fn a_terminal_that_hangs_holds_up_neither_the_session_nor_the_next() {
        let shared = Arc::new(Shared { attached: AtomicBool::new(false), child: AtomicI32::new(0), master: AtomicI32::new(-1), owner: String::new(), command: String::new() });
        let program = child::Program { argv: vec!["yes".into(), "flood".into()], cwd: "/".into() };
        let (wake, mut pump) = Pump::new(7, program, Shadow::start(80, 24), shared.clone()).unwrap();
        pump.stall = Duration::from_millis(500);
        std::thread::spawn(move || pump.run());

        // The first terminal shows the start, then hangs: it reads no more,
        // and its tty is full in no time.
        let first = Term::attach(&wake);
        first.shows("flood");
        std::thread::sleep(Duration::from_millis(100));

        // The next one gets the session at once, its screen drawn again.
        let t = Instant::now();
        let second = Term::attach(&wake);
        assert!(t.elapsed() < Duration::from_millis(400), "no waiting for the hung one");
        assert_eq!(first.hears(), Reply::Detached);
        second.shows("flood");

        // It hangs too: given up after the stall, and the session is kept.
        assert_eq!(second.hears(), Reply::Detached);
        let until = Instant::now() + Duration::from_secs(10);
        while shared.attached.load(Ordering::Acquire) {
            assert!(Instant::now() < until, "the session shows as kept");
            std::thread::sleep(Duration::from_millis(5));
        }
        let third = Term::attach(&wake);
        third.shows("flood");

        // Stopped, not ended: an exit would end the session process, the
        // tests with it. The PTY's hang-up at the end takes it.
        unsafe { libc::kill(-shared.child.load(Ordering::Acquire), libc::SIGSTOP) };
    }

    #[test]
    fn chosen_typing_shows_the_output_a_letter_at_a_time() {
        let shared = Arc::new(Shared { attached: AtomicBool::new(false), child: AtomicI32::new(0), master: AtomicI32::new(-1), owner: String::new(), command: String::new() });
        let line = "typed out letter by letter, sixty a second";
        let program = child::Program { argv: vec!["sh".into(), "-c".into(), format!("sleep 0.2; printf '%s\\n' '{line}'; exec sleep 60").into()], cwd: "/".into() };
        let (wake, mut pump) = Pump::new(8, program, Shadow::start(80, 24), shared.clone()).unwrap();
        pump.typing = Some(nova_keep::typing::SPEEDS[0]);
        std::thread::spawn(move || pump.run());
        let term = Term::attach(&wake);

        // Read what reaches the terminal, and when.
        let mut seen = Vec::new();
        let mut first = None;
        let until = Instant::now() + Duration::from_secs(10);
        while !String::from_utf8_lossy(&seen).contains(line) {
            assert!(Instant::now() < until, "the line never came whole: {:?}", String::from_utf8_lossy(&seen));
            let mut buf = [0; 4096];
            match sys::read(term.master.as_raw_fd(), &mut buf) {
                Ok(n) if n > 0 => {
                    seen.extend_from_slice(&buf[..n]);
                    if first.is_none() && String::from_utf8_lossy(&seen).contains("typed") {
                        first = Some(Instant::now());
                    }
                }
                _ => std::thread::sleep(Duration::from_millis(2)),
            }
        }
        let took = first.unwrap().elapsed();
        // 43 letters at 60 a second: about 0.65 s from the first to the last.
        assert!(took > Duration::from_millis(450), "typed, not shown at once: {took:?}");
        assert!(took < Duration::from_millis(1600), "never later than the lag: {took:?}");
        unsafe { libc::kill(-shared.child.load(Ordering::Acquire), libc::SIGSTOP) };
    }
}
