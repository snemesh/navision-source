// SPDX-License-Identifier: FSL-1.1-ALv2
// Copyright (c) 2026 Sergey Nemesh <snemesh@gmail.com>
//! Following the sessions of `nova-agentd` at a glance ([`Summary`]) for as
//! long as the process lives: what NovaOS's agent indicator shows; and
//! what to tell the person of them ([`Notice`], [`notices`]).
//!
//! A thread of its own holds a watching connection ([`Request::Watch`]).
//! When the service goes away (stopped, or restarted for a new build), the
//! thread sleeps until its socket appears again (inotify on the socket's
//! folder): nothing polls. A connection the running service cut off is
//! made again at once. [`wait_up`] is the same wait, bounded, for a
//! client that lost its connection and wants it back.

use crate::wire::{Message, Notice, Request, Summary};
use nova_watch::folder::{Changes, Folder};
use std::{
    io::{self, BufReader, Write},
    os::unix::net::UnixStream,
    path::{Path, PathBuf},
    time::{Duration, Instant},
};

/// A socket that just appeared may not be listened on yet: this many tries,
/// this long apart.
const LISTEN_WAIT: (u32, Duration) = (20, Duration::from_millis(50));

/// Follow the service at `socket` ([`crate::wire::socket_path`]) on a
/// thread of its own: `on` gets each new summary, and `None` while the
/// service is not there.
pub fn watch(socket: PathBuf, on: impl Fn(Option<Summary>) + Send + 'static) -> io::Result<()> {
    notices(socket, move |heard| {
        if let Heard::Summary(summary) = heard {
            on(summary);
        }
    })
}

/// What a watcher hears ([`notices`]).
#[derive(Debug, Clone, PartialEq)]
pub enum Heard {
    /// A new summary; `None` while the service is not there.
    Summary(Option<Summary>),
    /// A session finished, failed, asks, or that is over.
    Notice(Notice),
}

/// [`watch`], and the notices too: `on` gets both, in the order the service
/// said them.
pub fn notices(socket: PathBuf, on: impl Fn(Heard) + Send + 'static) -> io::Result<()> {
    let on = move |m: Option<Message>| match m {
        Some(Message::Summary { summary }) => on(Heard::Summary(Some(summary))),
        Some(Message::Notice { notice }) => on(Heard::Notice(notice)),
        Some(_) => {}
        None => on(Heard::Summary(None)),
    };
    std::thread::Builder::new().name("nova-agent-watch".into()).spawn(move || run(&socket, &Request::Watch, &on)).map(drop)
}

/// Follow the agent CLIs' own sessions ([`Request::History`]) the same way:
/// `on` gets each new list, and `None` while the service is not there.
/// The service reads them only while such a connection is open.
pub fn history(socket: PathBuf, on: impl Fn(Option<Vec<crate::history::Past>>) + Send + 'static) -> io::Result<()> {
    let on = move |m: Option<Message>| match m {
        Some(Message::History { sessions }) => on(Some(sessions)),
        Some(_) => {}
        None => on(None),
    };
    std::thread::Builder::new().name("nova-agent-history".into()).spawn(move || run(&socket, &Request::History, &on)).map(drop)
}

/// What a follower of the session list hears ([`sessions`]).
#[derive(Debug, Clone, PartialEq)]
pub enum Listing {
    /// The whole list and the accounts' limits: on every new connection.
    Whole { sessions: Vec<crate::wire::SessionInfo>, limits: Vec<crate::wire::AccountLimits> },
    /// What changed since ([`crate::listed`]).
    Changed { change: crate::listed::Change, limits: Option<Vec<crate::wire::AccountLimits>> },
    /// Projects' boards in a line: all of them after the whole list, then
    /// those that changed ([`crate::wire::Message::Boards`]).
    Boards(Vec<crate::board::view::Tally>),
    /// The projects as they are now, when they change (#1331: by a window, a
    /// tool or a hand in `projects.json`).
    Projects(Vec<crate::projects::Project>),
}

/// Follow the session list ([`Request::FollowSessions`]) the same way:
/// `on` gets the whole list on each connection, then its changes; `None`
/// while the service is not there. An older service, which does not know
/// the request, tells nothing: its client keeps asking [`Request::List`].
pub fn sessions(socket: PathBuf, on: impl Fn(Option<Listing>) + Send + 'static) -> io::Result<()> {
    let on = move |m: Option<Message>| match m {
        Some(Message::Sessions { sessions, limits }) => on(Some(Listing::Whole { sessions, limits })),
        Some(Message::Listed { changed, removed, limits }) => on(Some(Listing::Changed { change: crate::listed::Change { changed, removed }, limits })),
        Some(Message::Boards { boards }) => on(Some(Listing::Boards(boards))),
        Some(Message::Projects { projects }) => on(Some(Listing::Projects(projects))),
        Some(_) => {}
        None => on(None),
    };
    std::thread::Builder::new().name("nova-agent-sessions".into()).spawn(move || run(&socket, &Request::FollowSessions, &on)).map(drop)
}

/// Keep a watching connection asking `req` to the service at `socket`,
/// across its restarts: `on` gets every message, and `None` once each time it goes away (and when it is not there at first).
fn run(socket: &Path, req: &Request, on: &dyn Fn(Option<Message>)) {
    let (Some(dir), Some(name)) = (socket.parent(), socket.file_name()) else { return };
    // The service makes its folder too; watching needs it now.
    if let Err(err) = crate::wire::private_dir(dir) {
        tracing::warn!(%err, dir = %dir.display(), "cannot make the agent service's folder");
        return;
    }
    let appear = Folder::open(dir, Changes::Appear)
        .map_err(|err| tracing::warn!(%err, dir = %dir.display(), "cannot watch for the agent service: a restart of it goes unseen"))
        .ok();
    // One going away is told once (#2475): a service that stops ends its connections before its listener, so the
    // watcher cut off gets one more connection, which ends having said nothing. That is the same absence.
    let away = std::cell::Cell::new(false);
    let on = |m: Option<Message>| {
        if !(m.is_none() && away.get()) {
            away.set(m.is_none());
            on(m)
        }
    };
    loop {
        let mut stream = connect(socket);
        if stream.is_none() {
            on(None);
        }
        while let Some(live) = stream.take() {
            let said = std::cell::Cell::new(false);
            let heard = |m: Option<Message>| {
                said.set(true);
                on(m)
            };
            if let Err(err) = follow(live, req, &heard) {
                tracing::debug!(%err, "the agent service went away");
            }
            on(None);
            // A service that runs on may have cut this connection off (a client behind its queue: «the window
            // connects again», nova-agentd's server.rs), and its socket never appears anew: connect again at once.
            // Only after a connection that said something, so a service that takes connections and says nothing
            // is not asked in a loop; one that is gone refuses, and the wait below is for its socket.
            if said.get() {
                stream = connect(socket);
            }
        }
        match &appear {
            Some(appear) if appear.appeared(name, None).is_ok() => {}
            _ => return,
        }
    }
}

/// Wait until the service at `socket` takes connections, at most `within`:
/// whether it does. While its socket is not there the thread sleeps on
/// inotify; a service restarting comes back within seconds.
pub fn wait_up(socket: &Path, within: Duration) -> bool {
    let until = Instant::now() + within;
    // Watch before looking, so a socket made in between is not missed.
    let appear = socket.parent().and_then(|dir| Folder::open(dir, Changes::Appear).ok());
    let Some(name) = socket.file_name() else { return false };
    loop {
        if connect(socket).is_some() {
            return true;
        }
        let left = until.saturating_duration_since(Instant::now());
        match &appear {
            Some(appear) if !left.is_zero() && appear.appeared(name, Some(left)).unwrap_or(false) => {}
            _ => return false,
        }
    }
}

fn connect(socket: &Path) -> Option<UnixStream> {
    for _ in 0..LISTEN_WAIT.0 {
        match UnixStream::connect(socket) {
            Ok(stream) => return Some(stream),
            Err(err) if err.kind() == io::ErrorKind::ConnectionRefused => std::thread::sleep(LISTEN_WAIT.1),
            Err(_) => return None,
        }
    }
    None
}

/// Ask `req` and hand each message to `on` until the connection ends.
fn follow(stream: UnixStream, req: &Request, on: &dyn Fn(Option<Message>)) -> io::Result<()> {
    let mut line = serde_json::to_string(req).map_err(io::Error::other)?;
    line.push('\n');
    (&stream).write_all(line.as_bytes())?;
    for line in nova_child::read::lines(BufReader::new(stream), crate::wire::MAX_LINE) {
        let nova_child::read::Line::Text(line) = line else { break };
        if let Ok(message) = serde_json::from_str::<Message>(&line) {
            on(Some(message));
        }
    }
    Ok(())
}

#[cfg(test)]
mod tests {
    use super::*;
    use std::{os::unix::net::UnixListener, sync::mpsc, time::Duration};

    #[test]
    fn a_client_waits_for_a_service_that_comes_back_and_no_longer() {
        let dir = std::env::temp_dir().join(format!("nova-wait-up-{}", std::process::id()));
        let _ = std::fs::remove_dir_all(&dir);
        std::fs::create_dir_all(&dir).unwrap();
        let socket = dir.join("agent.sock");
        let t0 = Instant::now();
        assert!(!wait_up(&socket, Duration::from_millis(200)), "nothing comes");
        assert!(t0.elapsed() >= Duration::from_millis(200));
        let at = socket.clone();
        let service = std::thread::spawn(move || {
            std::thread::sleep(Duration::from_millis(150));
            let listener = UnixListener::bind(&at).unwrap();
            let _ = listener.accept();
        });
        assert!(wait_up(&socket, Duration::from_secs(5)), "the socket appears and answers");
        service.join().unwrap();
        let _ = std::fs::remove_dir_all(&dir);
    }

    #[test]
    fn a_service_that_comes_back_is_followed_again() {
        let dir = std::env::temp_dir().join(format!("nova-watch-{}", std::process::id()));
        let _ = std::fs::remove_dir_all(&dir);
        let socket = dir.join("agent.sock");
        let (tx, rx) = mpsc::channel();
        watch(socket.clone(), move |s| {
            let _ = tx.send(s);
        })
        .unwrap();
        let next = || rx.recv_timeout(Duration::from_secs(5)).expect("the watcher reports");
        assert_eq!(next(), None, "no service yet");
        for round in 1..=2 {
            let _ = std::fs::remove_file(&socket);
            let listener = UnixListener::bind(&socket).unwrap();
            let (mut conn, _) = listener.accept().unwrap();
            let mut req = String::new();
            std::io::BufRead::read_line(&mut BufReader::new(&conn), &mut req).unwrap();
            assert_eq!(serde_json::from_str::<Request>(&req).unwrap(), Request::Watch);
            let summary = Summary { sessions: round, working: 1, waiting: 0, user_desk: 0 };
            writeln!(conn, "{}", serde_json::to_string(&Message::Summary { summary }).unwrap()).unwrap();
            assert_eq!(next(), Some(summary));
            drop(conn);
            drop(listener);
            assert_eq!(next(), None, "the service stopped");
        }
        let _ = std::fs::remove_dir_all(&dir);
    }

    /// A request line of the watcher's on `conn`: it follows this connection.
    fn asked(conn: &UnixStream) {
        let mut req = String::new();
        std::io::BufRead::read_line(&mut BufReader::new(conn), &mut req).unwrap();
        assert_eq!(serde_json::from_str::<Request>(&req).unwrap(), Request::Watch);
    }

    #[test]
    fn a_service_that_goes_away_is_told_gone_once() {
        // #2475: a service that stops ends its connections before its listener. The watcher, cut off, connects again at
        // once, and that second connection ends having said nothing: one going away, one `None`.
        let dir = std::env::temp_dir().join(format!("nova-watch-once-{}", std::process::id()));
        let _ = std::fs::remove_dir_all(&dir);
        crate::wire::private_dir(&dir).unwrap();
        let socket = dir.join("agent.sock");
        let listener = UnixListener::bind(&socket).unwrap();
        let (tx, rx) = mpsc::channel();
        watch(socket.clone(), move |s| {
            let _ = tx.send(s);
        })
        .unwrap();
        let next = || rx.recv_timeout(Duration::from_secs(5)).expect("the watcher reports");
        let said = |mut conn: &UnixStream, sessions| {
            let summary = Summary { sessions, working: 0, waiting: 0, user_desk: 0 };
            writeln!(conn, "{}", serde_json::to_string(&Message::Summary { summary }).unwrap()).unwrap();
            summary
        };
        let (first, _) = listener.accept().unwrap();
        asked(&first);
        let summary = said(&first, 1);
        assert_eq!(next(), Some(summary));
        drop(first);
        assert_eq!(next(), None, "the service is stopping");
        // The listener still stands: the watcher is back on it, and is following when its request has come.
        let (second, _) = listener.accept().unwrap();
        asked(&second);
        drop(second);
        drop(listener);
        std::fs::remove_file(&socket).unwrap();
        let listener = UnixListener::bind(&socket).unwrap();
        let (third, _) = listener.accept().unwrap();
        asked(&third);
        let summary = said(&third, 2);
        assert_eq!(next(), Some(summary), "nothing more was told of the same going away");
        let _ = std::fs::remove_dir_all(&dir);
    }

    #[test]
    fn a_watcher_cut_off_by_a_service_that_runs_on_connects_again() {
        let dir = std::env::temp_dir().join(format!("nova-watch-cut-{}", std::process::id()));
        let _ = std::fs::remove_dir_all(&dir);
        crate::wire::private_dir(&dir).unwrap();
        let socket = dir.join("agent.sock");
        let listener = UnixListener::bind(&socket).unwrap();
        let (tx, rx) = mpsc::channel();
        watch(socket.clone(), move |s| {
            let _ = tx.send(s);
        })
        .unwrap();
        let next = || rx.recv_timeout(Duration::from_secs(5)).expect("the watcher reports");
        // The same listener throughout: the service never goes away, its socket never appears anew.
        let (taken, conns) = mpsc::channel();
        std::thread::spawn(move || {
            while let Ok((conn, _)) = listener.accept() {
                if taken.send(conn).is_err() {
                    break;
                }
            }
        });
        for round in 1..=2 {
            let mut conn = conns.recv_timeout(Duration::from_secs(5)).expect("the watcher connects, and again once cut off");
            let mut req = String::new();
            std::io::BufRead::read_line(&mut BufReader::new(&conn), &mut req).unwrap();
            let summary = Summary { sessions: round, working: 0, waiting: 0, user_desk: 0 };
            writeln!(conn, "{}", serde_json::to_string(&Message::Summary { summary }).unwrap()).unwrap();
            assert_eq!(next(), Some(summary));
            // The service cuts this client off (it fell behind) and runs on.
            drop(conn);
            assert_eq!(next(), None, "cut off");
        }
        let _ = std::fs::remove_dir_all(&dir);
    }
}
