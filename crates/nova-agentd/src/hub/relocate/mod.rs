// SPDX-License-Identifier: FSL-1.1-ALv2
// Copyright (c) 2026 Sergey Nemesh <snemesh@gmail.com>
//! A chat moves to another folder (#1010, [`Request::Relocate`]): its own
//! went (Claude Desktop removed its worktree) and is made again where it
//! was, or the user chose another. The disk's part — git, looking at the
//! folder, carrying the CLIs' sessions — runs on a thread ([`work`]);
//! meanwhile the chat's messages wait, as for a worktree being made. Then
//! the chat works there from its agent's next start: a session its CLI
//! carried goes on; one it could not is lost there, and the chat goes on
//! in a new session that hears the chat, as any lost session does
//! ([`super::lost`]). The chat says which.
//!
//! [`Request::Relocate`]: nova_agent::wire::Request::Relocate

mod work;

pub use work::Done;

use super::{no_session, worktree::After, Hub};
use crate::actor::Msg;
use nova_agent::{
    handoff::Handing,
    wire::{Item, Message, State},
    Event, Tool,
};
use std::sync::mpsc::Sender;

/// A move's end, for the actor ([`Hub::on_relocated`]).
pub struct Relocated {
    pub cwd: String,
    pub done: Result<Done, String>,
    pub reply: Sender<Message>,
}

impl Hub {
    /// Request::Relocate: the reply waits for the thread.
    pub(super) fn relocate(&mut self, id: u64, cwd: String, remake: bool, reply: Sender<Message>) -> Result<Option<Message>, String> {
        let w = &crate::words::relocate::not_on_host;
        let slot = self.sessions.get(&id).ok_or_else(|| no_session(id))?;
        let old = slot.info.cwd.clone();
        let cwd = cwd.trim().trim_end_matches('/').to_string();
        if nova_agent::remote::of(&old).is_some() || nova_agent::remote::of(&cwd).is_some() {
            return Err(w().into());
        }
        if remake && cwd != old {
            return Err(crate::words::relocate::remake_own_only().into());
        }
        if !remake && cwd == old {
            return Ok(Some(Message::Ok));
        }
        if matches!(slot.info.state, State::Working | State::Waiting) {
            return Err(crate::words::relocate::agent_works().into());
        }
        if slot.background() > 0 {
            return Err(crate::words::relocate::commands_run().into());
        }
        if self.preparing.contains_key(&id) {
            return Err(crate::words::tree::preparing().into());
        }
        let info = &slot.info;
        let current = info.agent_session.clone().map(|s| (info.provider, s));
        let sessions = current.into_iter().chain(info.legs.iter().map(|l| (l.provider, l.session.clone()))).collect();
        let job = work::Job { old, cwd: cwd.clone(), remake, sessions, home: nova_paths::xdg::home() };
        let inbox = self.inbox.clone();
        let reply_later = reply.clone();
        let spawned = std::thread::Builder::new().name(format!("nova-agentd-move-{id}")).spawn(move || {
            let done = work::run(&job);
            let _ = inbox.send(Msg::Relocated(id, Box::new(Relocated { cwd: job.cwd, done, reply: reply_later })));
        });
        if let Err(err) = spawned {
            tracing::error!(id, %err, "relocate: cannot spawn");
            return Err(crate::words::relocate::no_thread(&err));
        }
        self.preparing.insert(id, After::Moving);
        Ok(None)
    }

    /// The thread is done: the chat works in `cwd` from now on, or the
    /// reply says why not.
    pub fn on_relocated(&mut self, id: u64, moved: Relocated) {
        let Relocated { cwd, done, reply } = moved;
        if matches!(self.preparing.get(&id), Some(After::Moving)) {
            self.preparing.remove(&id);
        }
        let done = match (done, self.sessions.contains_key(&id)) {
            (Ok(done), true) => done,
            (Err(message), _) => {
                tracing::warn!(id, cwd, %message, "relocate: not moved");
                let _ = reply.send(Message::Error { message });
                return;
            }
            (Ok(_), false) => {
                let _ = reply.send(Message::Error { message: crate::words::tree::closed_meanwhile(id) });
                return;
            }
        };
        let kept = |s: &Option<String>| s.as_ref().is_some_and(|s| done.carried.contains(s));
        let Some(slot) = self.sessions.get(&id) else { return };
        let (agent, had, goes_on) = (slot.info.provider, slot.info.agent_session.is_some(), kept(&slot.info.agent_session));
        tracing::info!(id, from = %slot.info.cwd, to = %cwd, goes_on, remade = done.remade.is_some(), "relocate: the chat moves");
        let changed = self.change(id, |info| {
            info.cwd = cwd.clone();
            // What its CLI cannot resume there is lost: the next start hears
            // the chat ([`Handing::lost`]), unless a switch already will.
            if !goes_on && info.agent_session.take().is_some() && info.handing.is_none() {
                info.handing = Some(Handing { after: Some(0), lost: true, ..Handing::from(info.provider) });
            }
            info.legs.retain(|l| done.carried.contains(&l.session));
        });
        if let Err(message) = changed {
            let _ = reply.send(Message::Error { message });
            return;
        }
        let Some(slot) = self.sessions.get_mut(&id) else { return };
        let shown = nova_paths::xdg::tilde(&cwd);
        let (command, output) = match done.remade {
            Some(remade) => remade,
            None if !had => (format!("cd {shown}"), crate::words::relocate::moved(&shown)),
            None if goes_on => (format!("cd {shown}"), crate::words::relocate::moved_on(&shown)),
            None => (format!("cd {shown}"), crate::words::relocate::moved_anew(&shown, agent.label())),
        };
        let call = format!("relocate-{id}-{}", slot.journal.last_seq());
        slot.record(Item::Agent { event: Event::ToolStarted { id: call.clone(), tool: Tool::Command { command, cwd: Some(cwd) } } });
        slot.record(Item::Agent { event: Event::ToolFinished { id: call, ok: true, output } });
        slot.flush();
        self.tell_watchers();
        let _ = reply.send(Message::Ok);
    }
}

#[cfg(test)]
mod tests;
