// SPDX-License-Identifier: FSL-1.1-ALv2
// Copyright (c) 2026 Sergey Nemesh <snemesh@gmail.com>
//! What the user asks of a session's work besides messages: a new
//! permission mode at once, stopping one of its jobs, putting its files
//! back as they were before a message ([`nova_agent::rewind`]).
//!
//! A mode the running CLI takes at once (Claude Code's
//! `set_permission_mode`, Codex's next turn) applies with no restart; any
//! other waits for the agent's next start ([`super::configure`]). A
//! checkpoint the CLI keeps itself is rewound by the CLI (woken for it if
//! asleep); one the session took in git is rewound here, on a thread of its
//! own: git reads the whole repository, and the hub never waits for it.

use super::{no_session, Hub};
use crate::actor::Msg;
use nova_agent::{
    rewind::{Git, Rewind},
    wire::{Item, State},
    Autonomy, Control, Event, Rewound,
};

impl Hub {
    /// Switch session `id`'s running agent to `mode` now. False: it has
    /// none running, or its CLI cannot switch while it runs.
    pub(super) fn switch_mode(&mut self, id: u64, mode: Autonomy) -> Result<bool, String> {
        let slot = self.sessions.get_mut(&id).ok_or_else(|| no_session(id))?;
        let Some(agent) = &slot.agent else { return Ok(false) };
        if agent.preparing() { return Ok(false); }
        if !agent.control(&Control::Mode(mode)).map_err(|e| e.to_string())? {
            return Ok(false);
        }
        slot.info.autonomy = mode;
        self.store.save(&slot.info, false);
        Ok(true)
    }

    /// Stop job `job` of session `id`; its end comes as its entry.
    pub(super) fn stop_job(&mut self, id: u64, job: &str) -> Result<(), String> {
        let slot = self.sessions.get_mut(&id).ok_or_else(|| no_session(id))?;
        let agent = slot.agent.as_ref().ok_or(crate::words::chat::asleep_jobs_stopped())?;
        match agent.control(&Control::StopJob(job.into())) {
            Ok(true) => Ok(()),
            Ok(false) => Err(crate::words::chat::job_not_running().into()),
            Err(err) => Err(err.to_string()),
        }
    }

    /// Put session `id`'s files back as they were at `checkpoint` (`dry`:
    /// only say which would change); the answer comes as an entry.
    pub(super) fn rewind(&mut self, id: u64, checkpoint: &str, dry: bool) -> Result<(), String> {
        let settings = self.dispatcher_settings_store();
        let slot = self.sessions.get_mut(&id).ok_or_else(|| no_session(id))?;
        // The agent's own edits would race the files going back.
        if !dry && matches!(slot.info.state, State::Working | State::Waiting) {
            return Err(crate::words::chat::busy_rewinding().into());
        }
        let git = Git::new(&slot.info.cwd);
        if git.owns(checkpoint) {
            let (inbox, checkpoint) = (self.inbox.clone(), checkpoint.to_string());
            std::thread::Builder::new()
                .name(format!("nova-agentd-rewind-{id}"))
                .spawn(move || drop(inbox.send(Msg::Rewound(id, git.rewind(&checkpoint, dry)))))
                .map_err(|e| e.to_string())?;
            return Ok(());
        }
        if slot.agent.is_none() && slot.needs_profile() {
            return Err(crate::words::chat::asleep_on_profile().into());
        }
        slot.wake(&self.models, &self.inbox, settings.clone(), &self.ready)?;
        let agent = slot.agent.as_ref().ok_or(crate::words::chat::did_not_start())?;
        match agent.control(&Control::Rewind { checkpoint: checkpoint.into(), dry }) {
            Ok(true) => Ok(()),
            Ok(false) => Err(crate::words::chat::cannot_rewind().into()),
            Err(err) => Err(err.to_string()),
        }
    }

    /// Do `action` with MCP server `server` of session `id`'s running agent;
    /// the outcome comes as entries. An asleep agent is not woken: what the
    /// user turns on or off then is kept by the window in the CLI's files.
    pub(super) fn mcp(&mut self, id: u64, server: &str, action: nova_agent::McpAction) -> Result<(), String> {
        let slot = self.sessions.get(&id).ok_or_else(|| no_session(id))?;
        let agent = slot.agent.as_ref().ok_or(crate::words::chat::asleep_mcp())?;
        match agent.control(&Control::Mcp { server: server.into(), action }) {
            Ok(true) => Ok(()),
            Ok(false) => Err(crate::words::chat::cannot_mcp().into()),
            Err(err) => Err(err.to_string()),
        }
    }

    /// A rewind done here ([`Hub::rewind`]): journaled like the CLI's.
    pub fn on_rewound(&mut self, id: u64, rewound: Rewound) {
        if let Some(slot) = self.sessions.get_mut(&id) {
            slot.record(Item::Agent { event: Event::Rewound(rewound) });
        }
    }
}

#[cfg(test)]
mod tests {
    use crate::hub::world::World;
    use crate::journal::tests::scratch;
    use nova_agent::{
        wire::{Item, Message, Request},
        Autonomy, Event,
    };

    #[test]
    fn a_mode_switches_a_running_agent_at_once_and_waits_for_a_sleeping_one() {
        let mut w = World::new(scratch());
        let id = w.create();
        assert_eq!(w.ask(Request::Configure { id, model: None, autonomy: Some(Autonomy::Plan) }), Message::Ok);
        assert_eq!(w.hub.list()[0].autonomy, Autonomy::Plan, "asleep: kept for its start");
        w.ask(Request::say(id, "план"));
        assert_eq!(w.fakes.lock().unwrap().configs[0].autonomy, Autonomy::Plan);
        assert_eq!(w.ask(Request::Configure { id, model: None, autonomy: Some(Autonomy::AcceptEdits) }), Message::Ok);
        assert_eq!(w.hub.list()[0].autonomy, Autonomy::AcceptEdits);
        assert_eq!(w.fakes.lock().unwrap().configs.len(), 1, "switched in place: not started again");
        assert!(w.fakes.lock().unwrap().controls.contains(&nova_agent::Control::Mode(Autonomy::AcceptEdits)));
        // The agent leaves plan mode by itself: the session follows.
        w.agent(Event::Mode { mode: Autonomy::Auto });
        assert_eq!(w.hub.list()[0].autonomy, Autonomy::Auto);
    }

    #[test]
    fn jobs_stop_through_the_agent_and_rewinds_wait_for_the_turn() {
        let mut w = World::new(scratch());
        let id = w.create();
        assert!(matches!(w.ask(Request::StopJob { id, job: "b1".into() }), Message::Error { .. }), "asleep: nothing runs");
        w.ask(Request::say(id, "работай"));
        assert_eq!(w.ask(Request::StopJob { id, job: "b1".into() }), Message::Ok);
        assert!(w.fakes.lock().unwrap().controls.contains(&nova_agent::Control::StopJob("b1".into())));
        let refused = w.ask(Request::Rewind { id, checkpoint: "u1".into(), dry: false });
        assert!(matches!(refused, Message::Error { message } if message.contains("работает")), "not under the agent's hands");
        assert_eq!(w.ask(Request::Rewind { id, checkpoint: "u1".into(), dry: true }), Message::Ok, "a look is fine");
        w.agent(Event::TurnFinished { ok: true, error: None });
        assert_eq!(w.ask(Request::Rewind { id, checkpoint: "u1".into(), dry: false }), Message::Ok);
        let rewinds = w.fakes.lock().unwrap().controls.iter().filter(|c| matches!(c, nova_agent::Control::Rewind { .. })).count();
        assert_eq!(rewinds, 2);
        // A git checkpoint is rewound by the service; its answer is journaled.
        assert!(matches!(w.ask(Request::Attach { id, after: 0 }), Message::Attached { .. }));
        w.seen();
        w.hub.on_rewound(id, nova_agent::Rewound { checkpoint: "git:ab".into(), dry: true, files: vec!["/p/a".into()], error: None, note: None });
        let journaled = w.seen().iter().any(|e| matches!(&e.item, Item::Agent { event: Event::Rewound(r) } if r.files.len() == 1));
        assert!(journaled);
    }

    #[test]
    fn mcp_servers_are_asked_of_a_running_agent_and_commands_are_kept_once() {
        let mut w = World::new(scratch());
        let id = w.create();
        let ask = |action| Request::Mcp { id, server: "plugin:engineering:linear".into(), action };
        assert!(matches!(w.ask(ask(nova_agent::McpAction::Reconnect)), Message::Error { .. }), "asleep: not woken for it");
        w.ask(Request::say(id, "работай"));
        assert_eq!(w.ask(ask(nova_agent::McpAction::Disable)), Message::Ok);
        let asked = nova_agent::Control::Mcp { server: "plugin:engineering:linear".into(), action: nova_agent::McpAction::Disable };
        assert!(w.fakes.lock().unwrap().controls.contains(&asked));
        // What the CLI offers, told at each of its starts, is journaled once while it stays the same.
        assert!(matches!(w.ask(Request::Attach { id, after: 0 }), Message::Attached { .. }));
        w.seen();
        let commands = vec![nova_agent::CliCommand { name: "simplify".into(), about: "x".into(), hint: String::new(), builtin: true, aliases: vec![], terminal: false }];
        w.agent(Event::Commands { commands: commands.clone() });
        w.agent(Event::Commands { commands: commands.clone() });
        let kept = w.seen().iter().filter(|e| matches!(&e.item, Item::Agent { event: Event::Commands { .. } })).count();
        assert_eq!(kept, 1);
    }
}
