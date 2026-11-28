// SPDX-License-Identifier: FSL-1.1-ALv2
// Copyright (c) 2026 Sergey Nemesh <snemesh@gmail.com>
//! Whether a session may go to the archive now: it and everything under
//! it, because a close takes its subtasks with it ([`Hub::close_under`]).
//! A task that ended its turn while a subtask of it still works is not
//! finished: on 2026-11-11 the dispatcher's tidying and its door judged
//! the task alone and would have killed the subtask mid-turn (#1121).
//! Every way to the archive but the user's own «×» asks here: the
//! dispatcher's ask and the user's answer to it (`hub/archive_ask`), its
//! door (`hub/door`), `tidy_project` (`hub/finished_tasks`) and the
//! window's «Архивировать завершённые» (`hub/finished`); the user's own
//! «×» asks only about work ([`Slot::at_work_for_user`], `hub/archive/at_work`).

use super::{Hub, Slot};
use nova_agent::{at_work::Why, wire::State};

impl Slot {
    /// Why archiving this session alone now would cut work short or take
    /// it from under the user; `None`: it may go.
    pub(super) fn not_to_archive(&self) -> Option<&'static str> {
        match self.at_work_for_user() {
            Some(why) => Some(match why {
                Why::Turn => "it is at work",
                Why::Waits => "it waits for the user",
                Why::Repeats => "it repeats on a schedule or on events",
                Why::Resumes => "it goes on by itself after the subscription's limit",
            }),
            // A question in words waits for the user as a card does (the user's own archive
            // hears of it from its close check, [`super::close_check`]).
            None if self.info.waits_for_user() => Some("it waits for the user"),
            None => (!self.subscribers.is_empty()).then_some("the user has it open"),
        }
    }

    /// Why the user's own archive of it would cut work short: as
    /// [`Slot::not_to_archive`], but being open in the user's window is no
    /// reason — they are archiving it there.
    pub(super) fn at_work_for_user(&self) -> Option<Why> {
        // A question or a permission first: what the user is to answer is the news.
        if !self.pending.is_empty() {
            Some(Why::Waits)
        } else if self.busy_for_archive() {
            Some(Why::Turn)
        } else if self.info.repeat.is_some() {
            Some(Why::Repeats)
        } else if self.info.resume_at.is_some() {
            Some(Why::Resumes)
        } else {
            None
        }
    }

    /// It works now, or is about to: a turn, an approval it waits for, a
    /// start being resolved, a place in a queue.
    fn busy_for_archive(&self) -> bool {
        !matches!(self.info.state, State::Idle | State::Asleep) || self.turn || self.resolving.is_some() || self.held
    }
}

impl Hub {
    /// Why archiving session `id` with everything under it would cut work
    /// short or take it from under the user; `None`: it may go (or there
    /// is no such session).
    pub(super) fn not_to_archive(&self, id: u64) -> Option<String> {
        if let Some(why) = self.sessions.get(&id)?.not_to_archive() {
            return Some(why.into());
        }
        self.under(id).into_iter().find_map(|k| self.sessions.get(&k)?.not_to_archive().map(|why| format!("its subtask {k}: {why}")))
    }

    /// The folders of the sessions at work outside `id`'s tree — a turn, a
    /// queue, a start, a question or permission for the user — where
    /// archiving `id` would cut into someone else's work. Its own subtasks
    /// go to the archive with it ([`Hub::close_under`]), and a session that
    /// sleeps or failed runs nothing there: neither holds it (#1277).
    pub(super) fn others_at_work(&self, id: u64) -> Vec<String> {
        let tree: Vec<u64> = std::iter::once(id).chain(self.under(id)).collect();
        let live = |s: &&Slot| s.busy_for_archive() || !s.pending.is_empty();
        self.sessions.values().filter(|s| !tree.contains(&s.info.id)).filter(live).map(|s| s.info.cwd.clone()).collect()
    }

    /// The session at work in `id`'s tree: `id` itself, else the first of
    /// its subtasks at any depth; `None`: all of it rests.
    pub(super) fn at_work_in(&self, id: u64) -> Option<u64> {
        std::iter::once(id).chain(self.under(id)).find(|k| self.sessions.get(k).is_some_and(Slot::busy_for_archive))
    }
}

#[cfg(test)]
mod tests {
    use crate::hub::world::World;
    use crate::journal::tests::scratch;
    use nova_agent::wire::Request;

    /// A chat under `parent`, as a task's door would make it.
    fn chat(w: &mut World, parent: Option<u64>) -> u64 {
        let id = w.create();
        w.hub.sessions.get_mut(&id).unwrap().info.parent = parent;
        id
    }

    #[test]
    fn a_task_whose_subtask_works_is_not_to_archive() {
        let mut w = World::new(scratch());
        let task = chat(&mut w, None);
        let sub = chat(&mut w, Some(task));
        let deeper = chat(&mut w, Some(sub));
        assert_eq!((w.hub.not_to_archive(task), w.hub.at_work_in(task)), (None, None), "all of it rests");
        w.ask(Request::say(deeper, "работай"));
        assert_eq!(w.hub.at_work_in(task), Some(deeper), "work two levels down counts");
        let why = w.hub.not_to_archive(task).expect("held back");
        assert!(why.contains(&deeper.to_string()) && why.contains("at work"), "{why}");
        assert_eq!(w.hub.not_to_archive(deeper).as_deref(), Some("it is at work"));
    }
}
