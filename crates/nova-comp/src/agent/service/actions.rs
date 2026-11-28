// SPDX-License-Identifier: FSL-1.1-ALv2
// Copyright (c) 2026 Sergey Nemesh <snemesh@gmail.com>
//! What the System Brain service's popover and the control socket's
//! `restart_agents` do: a restart runs its command off the main thread
//! ([`super::restart`]) and ends when the watch sees the new service
//! answer, the command fails, or time runs out ([`super::service`]); then a
//! toast says how it went and clients that asked get their reply.

use crate::frame::clock::Redraw;
use super::service::{Outcome, Press};
use crate::state::NovaState;
use nova_ipc::Message;
use nova_shell_ui::AgentsAction;
use smithay::reexports::calloop::channel;
use std::time::Instant;

impl NovaState {
    /// A button of the service's popover.
    pub fn agents_action(&mut self, action: AgentsAction) {
        match action {
            AgentsAction::Restart => {
                let busy = self.shell.agents().busy();
                match self.shell.agents_mut().service.press(busy) {
                    Press::Start => self.agents_restart(None),
                    Press::Ask | Press::Nothing => self.frame.redraw(Redraw::Agents),
                }
            }
            AgentsAction::Confirm => self.agents_restart(None),
            AgentsAction::Cancel => {
                self.shell.agents_mut().service.cancel();
                self.frame.redraw(Redraw::Agents);
            }
            AgentsAction::Open => {
                self.close_pop();
                self.open_brain(&[]);
            }
        }
    }

    /// The control socket's `restart_agents` from `client`: its reply comes
    /// once the restart has ended (one under way answers it too).
    pub fn agents_restart_request(&mut self, client: u64) {
        self.agents_restart(Some(client));
    }

    fn agents_restart(&mut self, client: Option<u64>) {
        let now = Instant::now();
        let up = self.shell.agents().up().unwrap_or(false);
        let agents = self.shell.agents_mut();
        agents.service.waiters.extend(client);
        let fresh = agents.service.begin(now, up);
        agents.ring(now);
        self.frame.redraw(Redraw::Agents);
        if !fresh {
            return;
        }
        match self.agents_ended_sender() {
            Some(ended) => super::restart::run(super::restart::ours(), move |result| {
                let _ = ended.send(result);
            }),
            None => self.agents_script_ended(Err("Компоновщик не может дождаться перезапуска".into())),
        }
    }

    /// Where restarts' threads tell how their command ended: one channel
    /// into the event loop, made with the first restart.
    fn agents_ended_sender(&mut self) -> Option<channel::Sender<Result<(), String>>> {
        if let Some(sender) = &self.shell.agents().ended {
            return Some(sender.clone());
        }
        let (sender, ends) = channel::channel();
        let inserted = self.loop_handle.insert_source(ends, |event, _, state| {
            if let channel::Event::Msg(result) = event {
                state.agents_script_ended(result);
            }
        });
        match inserted {
            Ok(_) => {
                self.shell.agents_mut().ended = Some(sender.clone());
                Some(sender)
            }
            Err(err) => {
                tracing::warn!(error = %err.error, "cannot follow the restart of the System Brain service");
                None
            }
        }
    }

    fn agents_script_ended(&mut self, result: Result<(), String>) {
        if let Err(why) = &result {
            tracing::warn!(%why, "the restart command of the System Brain service failed");
        }
        if let Some(outcome) = self.shell.agents_mut().service.script_ended(result, Instant::now()) {
            self.agents_restarted(outcome, Instant::now());
        }
    }

    /// A restart ended: the ring stops, a toast says how, the clients that
    /// asked for it hear.
    pub(super) fn agents_restarted(&mut self, outcome: Outcome, now: Instant) {
        self.shell.agents_mut().ring(now);
        self.frame.redraw(Redraw::Agents);
        let reply = match outcome {
            Outcome::Back => {
                tracing::info!("the System Brain service answers again");
                self.toast("Служба помощника перезапущена");
                Message::Ok
            }
            Outcome::Failed(message) => {
                tracing::warn!(%message, "the System Brain service did not restart");
                self.toast("Служба помощника не перезапустилась");
                Message::Error { message }
            }
        };
        for client in std::mem::take(&mut self.shell.agents_mut().service.waiters) {
            self.ipc_reply(client, reply.clone());
        }
    }
}
