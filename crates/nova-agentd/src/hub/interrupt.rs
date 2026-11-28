// SPDX-License-Identifier: FSL-1.1-ALv2
// Copyright (c) 2026 Sergey Nemesh <snemesh@gmail.com>
//! «Стоп»: the running turn of a session stops. What has not started yet
//! (a profile being read, a worktree being prepared, a handoff, a wait for
//! the server) is dropped instead; an agent that reads nothing is stopped
//! with its process group. A Claude chat kept for Claude's apps comes back
//! idle after that ([`super::remote_keep`]): «Стоп» ends the work, not the access.
//! An agent that takes the stop and does not end its turn within
//! [`super::agents::STOP_ACK`] is stopped the same way ([`Hub::tick`]): a
//! stalled turn (task 541, 18.11) stays stoppable.

use super::{no_session, Hub};
use nova_agent::wire::{Item, State};
use std::time::Instant;

impl Hub {
    /// Stop the running turn; a turn still waiting for its profile is
    /// dropped before the agent starts ([`super::Slot::drop_resolving`]).
    pub(super) fn interrupt(&mut self, id: u64, now: Instant) -> Result<(), String> {
        self.unresume(id);
        self.hold_queue(id);
        // A run still reading its known issues: stopping it drops the wait.
        if self.drop_issues_wait(id) {
            self.repeat_over(id, now);
            return Ok(());
        }
        // Waiting for its server: nothing runs yet, the wait is what stops.
        if self.held.has(id) {
            self.drop_held(id);
            self.repeat_over(id, now);
            return Ok(());
        }
        let slot = self.sessions.get_mut(&id).ok_or_else(|| no_session(id))?;
        if slot.drop_preparing() || slot.drop_resolving(crate::words::chat::stopped_before_start())
            || slot.drop_handing(crate::words::chat::stopped_before_start())
        {
            self.store.save(&slot.info, false);
            slot.cool();
            self.rested(id, true, now);
            return Ok(());
        }
        match slot.agent.as_ref().map(|a| a.interrupt()) {
            // It reads nothing, so it cannot be asked to stop: its process
            // group is stopped instead, and the turn ends here. The next
            // message starts it again on its own session.
            Some(Err(err)) if err.kind() == std::io::ErrorKind::WouldBlock => {
                tracing::warn!(id, %err, "the agent reads nothing; stopping it");
                self.stop_agent(id, STOPPED_STUCK, now);
                Ok(())
            }
            Some(Err(err)) => Err(err.to_string()),
            Some(Ok(())) => {
                // Its turn's end answers the stop; until then the hub waits ([`super::agents::STOP_ACK`]).
                if matches!(slot.info.state, State::Working | State::Waiting) && slot.stop_asked.is_none() {
                    slot.stop_asked = Some(now);
                }
                Ok(())
            }
            None => Ok(()),
        }
    }

    /// «Стоп» on session `id` was not answered with its turn's end within
    /// [`super::agents::STOP_ACK`]: its agent is stopped, and the turn ends here.
    pub(super) fn stop_unanswered(&mut self, id: u64, now: Instant) {
        tracing::warn!(id, "the agent did not end its turn after a stop; stopping it");
        self.stop_agent(id, crate::words::chat::stop_unanswered(), now);
    }

    /// Stop session `id`'s agent with its process group and end the turn
    /// with `why`; the next message starts it again on its own session.
    fn stop_agent(&mut self, id: u64, why: &str, now: Instant) {
        let Some(slot) = self.sessions.get_mut(&id) else { return };
        slot.stop();
        // The user's own stop: the card that went with it leaves no wait behind ([`decisions`]).
        slot.answered();
        slot.record(Item::Agent { event: nova_agent::Event::TurnFinished { ok: false, error: Some(why.into()) } });
        self.store.save(&slot.info, false);
        slot.cool();
        self.rested(id, true, now);
    }
}

/// How a turn ends when «Стоп» had to stop an agent that read nothing.
const STOPPED_STUCK: &str = "Агент не читал сообщения и остановлен; следующее сообщение запустит его снова.";
