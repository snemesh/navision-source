// SPDX-License-Identifier: FSL-1.1-ALv2
// Copyright (c) 2026 Sergey Nemesh <snemesh@gmail.com>
//! How freely a dispatcher and its tasks act: «Без вопросов» unless the
//! user picks another mode in the dispatcher's chat.
//!
//! The dispatcher's mode is its tasks' too: `start_task` gives a task the
//! dispatcher's own, and its door never lets it start one freer
//! ([`super::door`]). So a dispatcher made with no mode named (a
//! project's) acts on its own ([`DEFAULT`]) — the machine is the agents'
//! to manage — and the user turns that down per dispatcher, in its chat's
//! mode chip. In «Без вопросов» the dispatcher has hands of its own
//! ([`hands`]): commands and files, asking nothing; in any other mode it
//! only looks, since a card of its own nobody answers would stop it while
//! nobody listens. Moving across that line starts its agent again
//! ([`restarts`]): the CLI takes its tools and Claude its permission to
//! skip checks only at start.
//!
//! Before this, a project's dispatcher was made asking, so were its tasks,
//! and its chat could not go «Без вопросов» (its CLI started eyes only
//! refused it). [`Hub::free_dispatchers_once`] frees those once, at the
//! service's first start with this code; after it the user's picks stand.

use super::Hub;
use nova_agent::{wire::Role, Autonomy};
use std::collections::HashMap;

/// A dispatcher's mode when none is named, and so its tasks'.
pub const DEFAULT: Autonomy = Autonomy::Auto;

/// The marker of the one-time step beside the sessions ([`crate::journal::Store::done_once`]).
const STEP: &str = "dispatchers-free-1.done";

/// How far up a task's parents are followed to its dispatcher: deeper
/// than subtasks go ([`super::subtask::MAX_DEPTH`]), so a loop in a broken
/// description ends.
const MAX_CHAIN: usize = 8;

/// Whether a dispatcher in `mode` has hands of its own (not eyes only).
pub fn hands(mode: Autonomy) -> bool {
    mode == Autonomy::Auto
}

/// Whether a change of session `role`'s mode from `was` to `to` needs its
/// agent started again rather than switched as it runs.
pub(super) fn restarts(role: Role, was: Autonomy, to: Autonomy) -> bool {
    role == Role::Dispatcher && hands(was) != hands(to)
}

/// A session as the one-time step sees it.
#[derive(Debug, Clone, Copy)]
pub(super) struct Seen {
    pub id: u64,
    pub role: Role,
    pub parent: Option<u64>,
    pub autonomy: Autonomy,
}

/// The sessions the one-time step frees: every dispatcher that asks, and
/// every task (a subtask at any depth too) that asks under a dispatcher
/// that acts on its own after it. A task in plan mode or one the user let
/// edit alone keeps its mode; so does any chat of the user's.
pub(super) fn freed(sessions: &[Seen]) -> Vec<u64> {
    let by_id: HashMap<u64, &Seen> = sessions.iter().map(|s| (s.id, s)).collect();
    let free_after = |d: &Seen| d.autonomy == Autonomy::Ask || hands(d.autonomy);
    let dispatcher_of = |s: &Seen| {
        let mut at = s.parent?;
        for _ in 0..MAX_CHAIN {
            let up = by_id.get(&at)?;
            match (up.role, up.parent) {
                (Role::Dispatcher, _) => return Some(*up),
                (_, Some(parent)) => at = parent,
                (_, None) => return None,
            }
        }
        None
    };
    let mut out: Vec<u64> = sessions
        .iter()
        .filter(|s| s.autonomy == Autonomy::Ask)
        .filter(|s| match s.role {
            Role::Dispatcher => true,
            Role::Chat => dispatcher_of(s).is_some_and(free_after),
            _ => false,
        })
        .map(|s| s.id)
        .collect();
    out.sort_unstable();
    out
}

impl Hub {
    /// Free the dispatchers and their tasks that ask from the old default,
    /// once ([`freed`]); their agents are asleep at load and start so.
    pub(super) fn free_dispatchers_once(&mut self) {
        if self.store.done_once(STEP) {
            return;
        }
        let seen: Vec<Seen> =
            self.sessions.values().map(|s| Seen { id: s.info.id, role: s.info.role, parent: s.info.parent, autonomy: s.info.autonomy }).collect();
        for id in freed(&seen) {
            if let Some(slot) = self.sessions.get_mut(&id) {
                tracing::info!(id, role = ?slot.info.role, "a dispatcher's session acts on its own from now on (once, after the old default)");
                slot.info.autonomy = DEFAULT;
                self.store.save(&slot.info, false);
            }
        }
        self.store.mark_done(STEP);
    }
}

#[cfg(test)]
mod tests {
    use super::*;
    use crate::hub::world::World;
    use crate::journal::tests::scratch;
    use nova_agent::{
        wire::{Message, Request},
        Provider,
    };

    fn seen(id: u64, role: Role, parent: Option<u64>, autonomy: Autonomy) -> Seen {
        Seen { id, role, parent, autonomy }
    }

    #[test]
    fn dispatchers_have_hands_only_with_full_access() {
        assert!(hands(DEFAULT), "the default acts on its own");
        assert!(Autonomy::ALL.iter().filter(|m| hands(**m)).eq([Autonomy::Auto].iter()));
        assert!(restarts(Role::Dispatcher, Autonomy::Ask, Autonomy::Auto));
        assert!(restarts(Role::Dispatcher, Autonomy::Auto, Autonomy::Plan));
        assert!(!restarts(Role::Dispatcher, Autonomy::Ask, Autonomy::AcceptEdits), "eyes only either way: switched as it runs");
        assert!(!restarts(Role::Chat, Autonomy::Ask, Autonomy::Auto), "a chat's CLI switches as it runs");
    }

    #[test]
    fn the_old_default_is_freed_down_the_tree_and_the_users_picks_stay() {
        let (d, a) = (Role::Dispatcher, Role::Chat);
        let sessions = [
            seen(1, d, None, Autonomy::Ask),               // a project's dispatcher, made asking
            seen(2, a, Some(1), Autonomy::Ask),            // its task
            seen(3, a, Some(2), Autonomy::Ask),            // the task's subtask
            seen(4, a, Some(2), Autonomy::Plan),           // a review that only reads
            seen(5, a, Some(1), Autonomy::AcceptEdits),    // a task the user set so
            seen(6, a, None, Autonomy::Ask),               // the user's own chat
            seen(7, a, Some(6), Autonomy::Ask),            // and its subtask
            seen(8, d, None, Autonomy::Reviewed),          // a dispatcher the user set so
            seen(9, a, Some(8), Autonomy::Ask),            // its task stays as it was given
            seen(10, Role::Companion, Some(6), Autonomy::Ask),
            seen(11, a, Some(99), Autonomy::Ask),          // its parent is gone
        ];
        assert_eq!(freed(&sessions), [1, 2, 3]);
        // A loop in broken descriptions ends.
        assert!(freed(&[seen(1, a, Some(2), Autonomy::Ask), seen(2, a, Some(1), Autonomy::Ask)]).is_empty());
    }

    #[test]
    fn a_projects_dispatcher_and_its_tasks_act_on_their_own_and_its_chat_can_turn_it_down() {
        let mut w = World::new(scratch());
        let Message::Created { id: d } = w.ask(Request::Dispatcher { provider: None, model: None, autonomy: None, project: None }) else { panic!() };
        let info = |w: &World, id: u64| w.hub.list().into_iter().find(|i| i.id == id).unwrap();
        assert_eq!(info(&w, d).autonomy, Autonomy::Auto, "no mode named: full access");
        w.ask(Request::say(d, "привет"));
        let config = w.fakes.lock().unwrap().configs.last().unwrap().clone();
        assert_eq!((config.autonomy, config.read_only), (Autonomy::Auto, false), "hands of its own");
        // Its chat turns it down: eyes only from its next start, not switched as it runs.
        w.agent(nova_agent::Event::TurnFinished { ok: true, error: None });
        let before = w.fakes.lock().unwrap().controls.len();
        assert_eq!(w.ask(Request::Configure { id: d, model: None, autonomy: Some(Autonomy::Ask) }), Message::Ok);
        assert_eq!(w.fakes.lock().unwrap().controls.len(), before, "no live switch across eyes and hands");
        assert_eq!(info(&w, d).autonomy, Autonomy::Ask);
        w.ask(Request::say(d, "ещё"));
        let config = w.fakes.lock().unwrap().configs.last().unwrap().clone();
        assert_eq!((config.autonomy, config.read_only), (Autonomy::Ask, true));
        // And back to full access: it takes, from a fresh start.
        w.agent(nova_agent::Event::TurnFinished { ok: true, error: None });
        assert_eq!(w.ask(Request::Configure { id: d, model: None, autonomy: Some(Autonomy::Auto) }), Message::Ok);
        w.ask(Request::say(d, "и ещё"));
        let config = w.fakes.lock().unwrap().configs.last().unwrap().clone();
        assert_eq!((config.autonomy, config.read_only), (Autonomy::Auto, false));
        let n = w.fakes.lock().unwrap().configs.len();
        assert_eq!(n, 3, "started anew each time");
    }

    #[test]
    fn a_dispatcher_and_its_tasks_made_asking_are_freed_once_at_start() {
        let mut w = World::new(scratch());
        let Message::Created { id: d } = w.ask(Request::Dispatcher { provider: None, model: None, autonomy: Some(Autonomy::Ask), project: None }) else { panic!() };
        let cwd = std::env::temp_dir().to_string_lossy().into_owned();
        let task = Request::Create { provider: Provider::CLAUDE, cwd: cwd.clone(), model: None, autonomy: Autonomy::Ask, profile: None, role: Role::Chat, parent: Some(d) };
        let Message::Created { id: t } = w.ask(task) else { panic!() };
        let chat = w.create();
        // As a store written before this step.
        w.hub.store.sync();
        std::fs::remove_file(w.hub.store.dir().join(STEP)).unwrap();
        let mut w = w.restart();
        let mode = |w: &World, id: u64| w.hub.list().into_iter().find(|i| i.id == id).unwrap().autonomy;
        assert_eq!((mode(&w, d), mode(&w, t), mode(&w, chat)), (Autonomy::Auto, Autonomy::Auto, Autonomy::Ask));
        // Once: the user's pick after it stands over restarts.
        assert_eq!(w.ask(Request::Configure { id: d, model: None, autonomy: Some(Autonomy::Ask) }), Message::Ok);
        let w = w.restart();
        assert_eq!(mode(&w, d), Autonomy::Ask);
    }
}
