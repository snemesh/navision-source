// SPDX-License-Identifier: FSL-1.1-ALv2
// Copyright (c) 2026 Sergey Nemesh <snemesh@gmail.com>
//! A digest made is applied once its agent is not at work: the agent is
//! stopped (as at its sleep), its CLI session let go, and the next message
//! starts a new session that hears the digest and the journal after it
//! ([`super::super::handoff`], [`Handing::compacted`]). In a voice talk
//! that waits for the agent's sleep, unless the context is near its end
//! ([`policy::apply_now`]): the person talking should not wait for a new
//! CLI to start between two phrases.
//!
//! The dispatcher's tasks are told to the new session as the service
//! knows them ([`Hub::digest_tasks`]), not as a model retold them.

use super::super::Hub;
use nova_agent::{compact::policy, handoff::Handing, wire::State};

/// The dispatcher's tasks told to a new session at most: the ones at work
/// first, then the newest. Why: a dispatcher may have hundreds of tasks
/// open for days; the rest are in its tools' list.
const TASKS_MOST: usize = 40;

impl Hub {
    /// Apply session `id`'s digest made, if it waits and may be now.
    pub(in crate::hub) fn apply_compaction(&mut self, id: u64) {
        let Some(slot) = self.sessions.get_mut(&id) else { return };
        let Some(made) = slot.info.compaction.clone().filter(|c| c.due && c.any()) else { return };
        if slot.compact.running.is_some() || slot.compact_busy() {
            return;
        }
        if slot.agent.is_some() {
            if !policy::apply_now(slot.compact.fill, slot.talk.live()) {
                return;
            }
            slot.flush();
            slot.stop();
        }
        let before = slot.info.agent_session.take();
        // The other CLIs' sessions hold all the conversation before: coming
        // back to one goes on from the digest too.
        slot.info.legs.clear();
        // No session holds the conversation now: the new one is told it
        // from the start — by the digest up to its end, and part by part
        // where the digest does not read ([`super::super::handoff`], #1588).
        slot.info.handing = Some(Handing { after: Some(0), compacted: Some(made.digest), ..Handing::from(slot.info.provider) });
        slot.info.compaction = Some(nova_agent::compact::Compaction { due: false, ..made.clone() });
        slot.compact.fill = None;
        tracing::info!(id, digest = made.digest, upto = made.upto, ?before, "compact: applied, the next turn is a new session");
        self.store.save(&slot.info, false);
        slot.cool();
        self.tell_watchers();
    }

    /// Dispatcher `id`'s tasks not archived, a line each: number, name and
    /// what it does now; the ones at work first, at most [`TASKS_MOST`].
    pub(in crate::hub) fn digest_tasks(&self, id: u64) -> Vec<String> {
        let Some(slot) = self.sessions.get(&id).filter(|s| s.info.compaction.as_ref().is_some_and(|c| c.any())) else { return Vec::new() };
        // A project's dispatcher looks after its whole project ([`super::super::scope`]).
        let mut mine: Vec<&super::super::Slot> = match self.project_of_dispatcher(slot.info.id) {
            Some(project) => self.members(Some(project)).collect(),
            None => self.sessions.values().filter(|s| s.info.parent == Some(id)).collect(),
        };
        let at_work = |s: &super::super::Slot| matches!(s.info.state, State::Working | State::Waiting);
        mine.sort_by_key(|s| (!at_work(s), std::cmp::Reverse(s.info.updated)));
        mine.iter()
            .take(TASKS_MOST)
            .map(|s| {
                let state = match s.info.state {
                    State::Working => "working",
                    State::Waiting => "waits for the user's answer",
                    State::Idle => "idle, its agent running",
                    _ => "asleep",
                };
                format!("#{} «{}» — {state}", s.info.id, s.info.title)
            })
            .collect()
    }
}
