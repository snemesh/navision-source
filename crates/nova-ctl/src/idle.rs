// SPDX-License-Identifier: FSL-1.1-ALv2
// Copyright (c) 2026 Sergey Nemesh <snemesh@gmail.com>
//! Whether the agents of `nova-agentd` leave it free to restart, asked of
//! the service itself: `nova-ctl agent busy`, `nova-ctl agent wait-idle`
//! and `nova-ctl agent when-idle CMD…` (scripts/apply-release brings a new
//! release to the service by the last).
//!
//! Busy is what a restart would cut: an agent at work, an approval waiting
//! for the person, a voice talk (on a dispatcher too, between its turns)
//! or a chat's voice awake. A session that only waits for a message, or
//! sleeps, is not: its CLI ends with the old service and the next message
//! picks the conversation up again. Counting the processes under the
//! service (what apply-release did) counts those idle CLIs and their MCP
//! servers too, so with any chat open the count never reached 0 and a new
//! release never came to the service (seen 2026-11-16: 33 processes, one
//! agent at work).
//!
//! `wait-idle` then a restart is a race: a message between the two starts
//! a turn the restart cuts (2026-11-17). `when-idle` runs the restart
//! itself while the service holds new turns back ([`nova_agent::drain`]);
//! with a service older than that it falls back to the race.
//!
//! The number `busy` says is the service's own ([`drain::holding`]), the
//! one `when-idle` waits on: an idle CLI's background work too, which the
//! sessions' states do not show (#1824: `busy` said 0 while `when-idle
//! --now` refused). Only a service older than that is counted here, from
//! its states ([`holding`]), and that count misses such work.

use nova_agent::{
    client::Client,
    drain::{self, Drain},
    watch,
    wire::{self, Message, Request, SessionInfo, State, Summary},
};
use std::{process::ExitCode, sync::mpsc};

pub const USAGE: &str = "       nova-ctl agent busy                what keeps nova-agentd from a restart now: agents at work or
                                          waiting for an answer, voice talks (0: nothing)
       nova-ctl agent wait-idle           wait, without a time limit, until nothing keeps it; fails
                                          when the service goes away meanwhile
       nova-ctl agent when-idle [--now] CMD [ARG...]  run CMD (the service's restart) once nothing
                                          keeps it, no new turn starting until CMD ends; messages meanwhile
                                          wait for the next service. --now: not if busy now (exit 3)";

/// What keeps an older service (one that cannot count it itself) from a
/// restart, as its states tell: agents at work or waiting for the person,
/// and voice companions awake (a talk going on; one asleep is a talk
/// over). 0: nothing — an idle CLI's background work is not seen.
pub fn holding(summary: &Summary, sessions: &[SessionInfo]) -> usize {
    // A talk on a dispatcher between its turns too (an older service tells no talk: false).
    let talks = |s: &&SessionInfo| s.talk || (s.role.is_companion() && s.state != State::Asleep);
    summary.working + summary.waiting + sessions.iter().filter(|s| !matches!(s.state, State::Working | State::Waiting)).filter(talks).count()
}

/// `nova-ctl agent busy`: the number, from one look — the service's own.
pub fn busy() -> Result<(), String> {
    let n = match drain::holding(&wire::socket_path())? {
        Some(n) => n,
        None => {
            eprintln!("nova-ctl: nova-agentd is older than `busy`'s count: background work of idle agents is not counted");
            older_busy_now()?
        }
    };
    println!("{n}");
    Ok(())
}

/// [`busy`] with a service older than [`drain::holding`]: counted here.
fn older_busy_now() -> Result<usize, String> {
    let (tx, rx) = mpsc::channel();
    follow(tx)?;
    match rx.recv() {
        Ok(Some(summary)) => Ok(holding(&summary, &sessions()?)),
        _ => Err("nova-agentd is not running".into()),
    }
}

/// `nova-ctl agent wait-idle`: back once nothing keeps the service. The
/// wait is as long as the agents' work: it sleeps on the service's watching
/// connection, woken only when its sessions change. The service gone
/// meanwhile (stopped, or restarted by someone else) is an error: whoever
/// waits must not restart what is no longer the service it waited for.
pub fn wait_idle() -> Result<(), String> {
    // The service itself says when, a talk's end too ([`nova_agent::drain`]);
    // held for no restart, so let go at once.
    match drain::drain(&wire::socket_path(), false)? {
        Drain::Drained(_) => Ok(()),
        Drain::Older => older_wait_idle(),
        Drain::Busy(n) => Err(format!("nova-agentd is busy: {n}")),
    }
}

/// [`wait_idle`] with a service older than [`drain`]: woken by its summaries.
fn older_wait_idle() -> Result<(), String> {
    let (tx, rx) = mpsc::channel();
    follow(tx)?;
    loop {
        match rx.recv() {
            Ok(Some(summary)) if !summary.busy() && holding(&summary, &sessions()?) == 0 => return Ok(()),
            Ok(Some(_)) => {}
            Ok(None) | Err(_) => return Err("nova-agentd went away while waiting".into()),
        }
    }
}

/// `nova-ctl agent when-idle [--now] CMD…`: CMD run once nothing keeps
/// the service, holding it from new turns until CMD ends (the restart; a
/// restart that fails lets the turns that waited go). `--now`: no wait —
/// busy now, CMD is not run, the number goes to stdout and the exit code
/// is [`BUSY_EXIT`]. CMD's failure is this command's.
pub fn when_idle(args: &[&str]) -> ExitCode {
    let (now, cmd) = match args {
        ["--now", cmd @ ..] => (true, cmd),
        cmd => (false, cmd),
    };
    let [program, args @ ..] = cmd else { return failed(USAGE.trim_start()) };
    let held = match drain::drain(&wire::socket_path(), now) {
        Ok(Drain::Drained(held)) => Some(held),
        Ok(Drain::Busy(n)) => {
            println!("{n}");
            return ExitCode::from(BUSY_EXIT);
        }
        Ok(Drain::Older) => match older_when_idle(now) {
            Ok(0) => None,
            Ok(n) => {
                println!("{n}");
                return ExitCode::from(BUSY_EXIT);
            }
            Err(err) => return failed(&err),
        },
        Err(err) => return failed(&err),
    };
    let status = std::process::Command::new(program).args(args).status();
    drop(held);
    match status {
        Ok(status) if status.success() => ExitCode::SUCCESS,
        Ok(status) => failed(&format!("{program}: {status}")),
        Err(err) => failed(&format!("{program}: {err}")),
    }
}

/// The exit code of `when-idle --now` when something holds the service.
pub const BUSY_EXIT: u8 = 3;

/// A service older than `when-idle`: one look for `--now` (how many hold
/// it), else waited for — and the restart after is the race it was.
fn older_when_idle(now: bool) -> Result<usize, String> {
    eprintln!("nova-ctl: nova-agentd is older than `when-idle`: a message just before its restart may be cut");
    if now {
        return older_busy_now();
    }
    older_wait_idle().map(|()| 0)
}

fn failed(err: &str) -> ExitCode {
    eprintln!("{err}");
    ExitCode::FAILURE
}

/// Summaries of the service on `tx`, `None` once it is not there. A
/// service that refuses to be watched (an agent's door: its shell has
/// `NOVA_AGENT_SOCKET`) is an error now, not a wait for ever: the watcher
/// takes no refusal for a summary.
fn follow(tx: mpsc::Sender<Option<Summary>>) -> Result<(), String> {
    let socket = wire::socket_path();
    let (mut client, _) = Client::connect(&socket, None).map_err(|e| format!("nova-agentd is not running: {e}"))?;
    client.request(&Request::Watch).map_err(|e| e.to_string())?;
    drop(client);
    watch::watch(socket, move |summary| {
        let _ = tx.send(summary);
    })
    .map_err(|e| e.to_string())
}

fn sessions() -> Result<Vec<SessionInfo>, String> {
    let (mut client, _) = Client::connect(&wire::socket_path(), None).map_err(|e| format!("nova-agentd is not running: {e}"))?;
    match client.request(&Request::List).map_err(|e| e.to_string())? {
        Message::Sessions { sessions, .. } => Ok(sessions),
        _ => Err("unexpected reply".into()),
    }
}

#[cfg(test)]
mod tests {
    use super::*;
    use nova_agent::wire::Role;

    fn session(role: Role, state: State) -> SessionInfo {
        let mut s: SessionInfo = serde_json::from_value(serde_json::json!({
            "id": 1, "provider": "claude", "cwd": "/", "title": "", "state": "idle", "created": 0, "updated": 0
        }))
        .unwrap();
        s.role = role;
        s.state = state;
        s
    }

    #[test]
    fn idle_and_sleeping_chats_do_not_keep_the_service() {
        // The case of 2026-11-16: many chats open, their CLIs alive, nobody at work.
        let sessions: Vec<_> = (0..20).map(|i| session(Role::Chat, if i % 2 == 0 { State::Idle } else { State::Asleep })).collect();
        let summary = Summary { sessions: 20, working: 0, waiting: 0, user_desk: 0 };
        assert_eq!(holding(&summary, &sessions), 0);
    }

    #[test]
    fn work_an_approval_or_a_voice_talk_keeps_it() {
        let chats = [session(Role::Chat, State::Idle)];
        assert_eq!(holding(&Summary { sessions: 1, working: 1, waiting: 0, user_desk: 0 }, &chats), 1);
        assert_eq!(holding(&Summary { sessions: 1, working: 0, waiting: 1, user_desk: 0 }, &chats), 1);
        let talk = [session(Role::Chat, State::Idle), session(Role::Companion, State::Idle)];
        assert_eq!(holding(&Summary { sessions: 2, working: 0, waiting: 0, user_desk: 0 }, &talk), 1);
        let over = [session(Role::Chat, State::Idle), session(Role::Companion, State::Asleep)];
        assert_eq!(holding(&Summary { sessions: 2, working: 0, waiting: 0, user_desk: 0 }, &over), 0, "a talk over keeps nothing");
    }

    /// Bug 2 of 2026-11-17: «Разговор» runs on the dispatcher's own session;
    /// between its turns only chats' voices were counted, and a restart
    /// could cut the talk.
    #[test]
    fn a_voice_talk_with_a_dispatcher_keeps_it_between_turns() {
        let mut dispatcher = session(Role::Dispatcher, State::Idle);
        assert_eq!(holding(&Summary { sessions: 1, working: 0, waiting: 0, user_desk: 0 }, std::slice::from_ref(&dispatcher)), 0);
        dispatcher.talk = true;
        assert_eq!(holding(&Summary { sessions: 1, working: 0, waiting: 0, user_desk: 0 }, std::slice::from_ref(&dispatcher)), 1);
        dispatcher.state = State::Working;
        assert_eq!(holding(&Summary { sessions: 1, working: 1, waiting: 0, user_desk: 0 }, &[dispatcher]), 1, "at work it counts once");
    }

    #[test]
    fn when_idle_needs_a_command() {
        assert_eq!(when_idle(&[]), ExitCode::FAILURE);
        assert_eq!(when_idle(&["--now"]), ExitCode::FAILURE);
    }
}
