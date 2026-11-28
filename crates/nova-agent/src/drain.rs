// SPDX-License-Identifier: FSL-1.1-ALv2
// Copyright (c) 2026 Sergey Nemesh <snemesh@gmail.com>
//! Making way for a restart of `nova-agentd` with no turn cut by it: the
//! client's side of [`Request::Drain`] (`nova-ctl agent when-idle`, which
//! `scripts/apply-release` restarts the service with).
//!
//! Looking whether the service is free and then restarting it is a race: a
//! message that comes between the two (a dispatcher telling its task, seen
//! 2026-11-17) starts a turn the restart cuts. So the service decides it
//! itself, in the one place that starts turns: once nothing holds it (no
//! agent at work or waiting for the person, no voice talk) it answers
//! [`Message::Drained`] and, from that same moment, starts no new turn
//! while the asking connection lasts. Messages to the agents meanwhile are
//! accepted and wait, kept over the restart, and go once the next service
//! is up. The connection is the lease: whoever asked restarts the service
//! while holding it; a waiter that dies, or a restart that fails, ends it,
//! and the messages go at once. Nothing polls and nothing times out: the
//! wait is as long as the agents' work.
//!
//! Work an idle agent's CLI runs on in the background (a command, a
//! subagent) holds the service too: its end would start a turn of the
//! CLI's own, which no gate holds back. What it still does not cover: a
//! turn the CLI starts from nothing the service can see — a timer of its
//! own (a scheduled wake-up), no process and no job told. Started between
//! [`Message::Drained`] and the stop, that turn is cut: the chat says so,
//! a task's dispatcher is told, and the conversation goes on from the
//! CLI's own transcript with the next message.

use crate::{
    client::Client,
    wire::{Message, Request},
};
use std::path::Path;

/// What the service said to [`drain`].
pub enum Drain {
    /// Nothing holds it, and no new turn starts while this is held: restart
    /// it now, and drop this once done (or once the restart failed).
    Drained(Held),
    /// A service older than [`Request::Drain`]: it can only be waited for
    /// ([`Request::Watch`]) and restarted after, a race as before.
    Older,
    /// Asked for `now`, and this many hold it.
    Busy(usize),
}

/// What a service answers a drain asked for `now` while something holds it.
pub const BUSY: &str = "busy now";

/// The connection that keeps the service from new turns.
pub struct Held {
    _client: Client,
}

/// Ask the service at `socket` to make way for its restart, and wait — as
/// long as its agents work — until it does. An error: it refused (an
/// agent's door), or it went away meanwhile (stopped or restarted by
/// someone else: what was waited for is not the service any more).
/// `now`: no wait — [`Drain::Busy`] if something holds it now.
pub fn drain(socket: &Path, now: bool) -> Result<Drain, String> {
    let (mut client, _entries, pushes) = Client::connect_with_pushes(socket, None).map_err(|e| format!("nova-agentd is not running: {e}"))?;
    match client.request(&Request::Drain { now }) {
        Ok(_) => {}
        Err(err) => {
            let err = err.to_string();
            if let Some(n) = err.strip_prefix(BUSY).and_then(|n| n.strip_prefix(": ")).and_then(|n| n.parse().ok()) {
                return Ok(Drain::Busy(n));
            }
            return if older(&err, "drain") { Ok(Drain::Older) } else { Err(err) };
        }
    }
    for push in pushes {
        if push == Message::Drained {
            return Ok(Drain::Drained(Held { _client: client }));
        }
    }
    Err("nova-agentd went away while waiting".into())
}

/// How many hold the service at `socket` from a restart now, in the
/// service's own count — the one [`drain`] waits on, background work of
/// idle CLIs included ([`Request::Holding`]): one look, nothing held.
/// `None`: a service older than that request, which only its states can
/// tell of (the caller counts them, background work unseen).
pub fn holding(socket: &Path) -> Result<Option<usize>, String> {
    let (mut client, _) = Client::connect(socket, None).map_err(|e| format!("nova-agentd is not running: {e}"))?;
    match client.request(&Request::Holding) {
        Ok(Message::Holding { holding }) => Ok(Some(holding)),
        Ok(other) => Err(format!("unexpected reply: {other:?}")),
        Err(err) => {
            let err = err.to_string();
            if older(&err, "holding") {
                Ok(None)
            } else {
                Err(err)
            }
        }
    }
}

/// The error an older service answers request `op` it does not know with.
pub(crate) fn older(error: &str, op: &str) -> bool {
    error.starts_with("bad request") && error.contains(&format!("`{op}`"))
}

#[cfg(test)]
pub(crate) mod tests {
    use super::*;
    use std::{
        io::{BufRead, BufReader, Read, Write},
        os::unix::net::{UnixListener, UnixStream},
        path::PathBuf,
    };

    pub(crate) fn socket(name: &str) -> (PathBuf, UnixListener) {
        let dir = std::env::temp_dir().join(format!("nova-drain-{name}-{}", std::process::id()));
        let _ = std::fs::remove_dir_all(&dir);
        std::fs::create_dir_all(&dir).unwrap();
        let path = dir.join("agent.sock");
        let listener = UnixListener::bind(&path).unwrap();
        (path, listener)
    }

    /// A service that reads one request and answers with `lines`, then
    /// waits for the client to end its connection.
    pub(crate) fn service(listener: UnixListener, lines: &'static [&'static str]) -> std::thread::JoinHandle<String> {
        std::thread::spawn(move || {
            let (stream, _) = listener.accept().unwrap();
            let mut asked = String::new();
            BufReader::new(stream.try_clone().unwrap()).read_line(&mut asked).unwrap();
            for line in lines {
                (&stream).write_all(format!("{line}\n").as_bytes()).unwrap();
            }
            let _ = (&stream).read_to_end(&mut Vec::new());
            asked
        })
    }

    #[test]
    fn drained_holds_the_connection_until_dropped() {
        let (path, listener) = socket("held");
        let service = service(listener, &[r#"{"kind":"ok"}"#, r#"{"kind":"drained"}"#]);
        let Ok(Drain::Drained(held)) = drain(&path, false) else { panic!("drained") };
        assert!(!service.is_finished(), "the lease lasts while held");
        drop(held);
        assert_eq!(service.join().unwrap().trim(), r#"{"op":"drain"}"#);
    }

    #[test]
    fn an_older_service_is_told_apart_from_a_refusal() {
        let (path, listener) = socket("older");
        const REFUSED: &[&str] = &[r#"{"kind":"error","message":"bad request: unknown variant `drain`, expected one of `list`, `create`"}"#];
        let older = service(listener, REFUSED);
        assert!(matches!(drain(&path, false), Ok(Drain::Older)));
        older.join().unwrap();
        let (path, listener) = socket("refused");
        let door = service(listener, &[r#"{"kind":"error","message":"refused: not by the dispatcher's tools"}"#]);
        assert_eq!(drain(&path, false).err().as_deref(), Some("refused: not by the dispatcher's tools"));
        door.join().unwrap();
        let (path, listener) = socket("busy");
        let busy = service(listener, &[r#"{"kind":"error","message":"busy now: 2"}"#]);
        assert!(matches!(drain(&path, true), Ok(Drain::Busy(2))));
        assert!(busy.join().unwrap().contains(r#""now":true"#));
    }

    /// #1824: `busy` takes the service's own count, background work
    /// included; an older service is told apart from a refusal.
    #[test]
    fn holding_is_the_services_word() {
        let (path, listener) = socket("holding");
        let told = service(listener, &[r#"{"kind":"holding","holding":1}"#]);
        assert_eq!(holding(&path), Ok(Some(1)));
        assert_eq!(told.join().unwrap().trim(), r#"{"op":"holding"}"#);
        let (path, listener) = socket("holding-older");
        let older = service(listener, &[r#"{"kind":"error","message":"bad request: unknown variant `holding`, expected one of `list`"}"#]);
        assert_eq!(holding(&path), Ok(None));
        older.join().unwrap();
        let (path, listener) = socket("holding-door");
        let door = service(listener, &[r#"{"kind":"error","message":"refused: the service's restart is the user's"}"#]);
        assert_eq!(holding(&path).err().as_deref(), Some("refused: the service's restart is the user's"));
        door.join().unwrap();
    }

    #[test]
    fn a_service_gone_before_it_drained_is_an_error() {
        let (path, listener) = socket("gone");
        let gone = std::thread::spawn(move || {
            let (stream, _) = listener.accept().unwrap();
            BufReader::new(stream.try_clone().unwrap()).read_line(&mut String::new()).unwrap();
            (&stream).write_all(b"{\"kind\":\"ok\"}\n").unwrap();
            drop::<UnixStream>(stream);
        });
        assert_eq!(drain(&path, false).err().as_deref(), Some("nova-agentd went away while waiting"));
        gone.join().unwrap();
    }
}
