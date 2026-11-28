// SPDX-License-Identifier: FSL-1.1-ALv2
// Copyright (c) 2026 Sergey Nemesh <snemesh@gmail.com>
//! A session: the process that holds one terminal's PTY and programs while
//! NovaOS comes and goes. Its main thread answers the socket; the pump
//! ([`pump`]) moves the bytes; the screen thread ([`shadow`]) keeps a copy
//! of the screen for redraws and dumps; a waiter waits for the program;
//! [`shell`] answers where the shell is and takes it to a clicked folder.
//! It lives until the program ends or the session is killed, and a crash
//! takes only this session with it.

pub mod child;
mod out;
mod pace;
mod pump;
pub(crate) use pump::SETTLE;
mod shadow;
mod shell;
mod tell;
mod typing;

use nova_keep::{encode, Reply, Request, SessionInfo};
use pump::{Cmd, Pump, Wake};
use shadow::{Shadow, ToScreen};
use std::{
    io::{self, Write},
    os::{
        fd::OwnedFd,
        unix::net::{UnixListener, UnixStream},
    },
    sync::{
        atomic::{AtomicBool, AtomicI32, Ordering},
        Arc,
    },
    time::Duration,
};

/// What the threads of a session read of each other.
pub struct Shared {
    pub attached: AtomicBool,
    /// The program's pid (its process group), 0 before it starts.
    pub child: AtomicI32,
    /// The PTY's master.
    pub master: AtomicI32,
    /// Whose session it is (`nova-keeper new --owner`).
    pub owner: String,
    /// The command it runs, words joined; empty for a shell.
    pub command: String,
}

/// Serve session `id` on its socket; `ready` hears one line once it
/// listens.
pub fn run(id: u32, program: child::Program, owner: String, mut ready: impl Write) -> io::Result<()> {
    let path = nova_keep::socket(&nova_keep::checked_dir()?, id);
    let listener = UnixListener::bind(&path)?;
    let shared = Arc::new(Shared { attached: AtomicBool::new(false), child: AtomicI32::new(0), master: AtomicI32::new(-1), command: program.argv.iter().map(|a| a.to_string_lossy()).collect::<Vec<_>>().join(" "), owner });
    let shadow = Shadow::start(80, 24);
    let (wake, pump) = Pump::new(id, program, shadow.clone(), shared.clone())?;
    let pumped = shared.clone();
    std::thread::Builder::new().name("pump".into()).spawn(move || broken(id, &pumped, pump.run()))?;
    writeln!(ready, "ready")?;
    drop(ready);
    let report = |turn: nova_child::accept::Turn| match turn {
        nova_child::accept::Turn::Failing(e) => eprintln!("nova-keeper: cannot accept a client: {e}; trying again with a pause"),
        nova_child::accept::Turn::Again => eprintln!("nova-keeper: accepting clients again"),
    };
    nova_child::accept::serve(listener.incoming(), std::thread::sleep, report, |conn| {
        let _ = answer(conn, id, &wake, &shadow, &shared);
    });
    Ok(())
}

fn answer(mut conn: UnixStream, id: u32, wake: &Wake, shadow: &Shadow, shared: &Shared) -> io::Result<()> {
    // The folder is closed to others; another user's process is refused
    // all the same: an attach would hand it the PTY.
    if !nova_keep::trusted(nova_keep::peer_uid(&conn)?) {
        return Ok(());
    }
    // A client that says nothing does not hold the session up.
    conn.set_read_timeout(Some(Duration::from_secs(2)))?;
    let (line, tty) = request(&conn)?;
    let reply = match nova_keep::decode::<Request>(&line) {
        Ok(Request::Attach) => match tty {
            Some(tty) => {
                wake.send(Cmd::Attach { conn, tty });
                return Ok(());
            }
            None => Reply::Error { message: "attach needs the terminal's tty".into() },
        },
        Ok(Request::Dump { history }) => Reply::Screen { text: shadow.ask(|tx| ToScreen::Dump(history, tx)).unwrap_or_default() },
        Ok(Request::Info) => Reply::Info(SessionInfo {
            id,
            pid: std::process::id(),
            attached: shared.attached.load(Ordering::Acquire),
            title: shadow.ask(ToScreen::Title).unwrap_or_default(),
            owner: shared.owner.clone(),
            command: shared.command.clone(),
        }),
        Ok(Request::Kill) => {
            let _ = conn.write_all(&encode(&Reply::Done));
            hang_up(shared);
            leave(id);
        }
        Ok(Request::Shell) => {
            let (master, child) = (shared.master.load(Ordering::Acquire), shared.child.load(Ordering::Acquire));
            let cwd = shell::cwd(master, child).map(|p| p.to_string_lossy().into_owned()).unwrap_or_default();
            Reply::Shell { cwd, at_prompt: shell::at_prompt(master, child) }
        }
        Ok(Request::Cd { dir }) => {
            let (master, child) = (shared.master.load(Ordering::Acquire), shared.child.load(Ordering::Acquire));
            match shell::cd(master, child, &nova_keep::cd_file(&nova_keep::dir(), id), &dir) {
                Ok(()) => Reply::Done,
                Err(message) => Reply::Error { message },
            }
        }
        Ok(Request::Resize) => Reply::Error { message: "resize comes from an attached terminal".into() },
        Err(e) => Reply::Error { message: e.to_string() },
    };
    conn.write_all(&encode(&reply))
}

/// The request line, and the descriptor sent with it.
fn request(conn: &UnixStream) -> io::Result<(Vec<u8>, Option<OwnedFd>)> {
    let mut line = Vec::new();
    let mut fd = None;
    let mut buf = [0u8; 1024];
    while !line.contains(&b'\n') {
        let (n, got) = crate::sys::recv_fd(conn, &mut buf)?;
        if n == 0 {
            break;
        }
        fd = fd.or(got);
        line.extend_from_slice(&buf[..n]);
        if line.len() > 64 * 1024 {
            return Err(io::Error::new(io::ErrorKind::InvalidData, "request too long"));
        }
    }
    Ok((line, fd))
}

/// As when a terminal closes: the program and the job in front get SIGHUP.
fn hang_up(shared: &Shared) {
    let master = shared.master.load(Ordering::Acquire);
    if master >= 0 {
        pump::signal_foreground(master, libc::SIGHUP);
    }
    let child = shared.child.load(Ordering::Acquire);
    if child > 0 {
        unsafe { libc::kill(-child, libc::SIGHUP) };
    }
}

/// The pump cannot go on: the session's log keeps the reason, the
/// programs are hung up and the session goes.
fn broken(id: u32, shared: &Shared, e: io::Error) -> ! {
    eprintln!("nova-keeper: session {id}: the pump stopped: {e}");
    hang_up(shared);
    let _ = std::fs::remove_file(nova_keep::socket(&nova_keep::dir(), id));
    std::process::exit(1)
}

/// End the session process; closing the PTY hangs up whatever is left.
pub fn leave(id: u32) -> ! {
    let dir = nova_keep::dir();
    let _ = std::fs::remove_file(nova_keep::socket(&dir, id));
    let _ = std::fs::remove_file(dir.join(format!("{id}.log")));
    let _ = std::fs::remove_file(nova_keep::cd_file(&dir, id));
    std::process::exit(0)
}
