// SPDX-License-Identifier: FSL-1.1-ALv2
// Copyright (c) 2026 Sergey Nemesh <snemesh@gmail.com>
//! The user's archive of a tree where something works (2026-11-11: «×» on
//! a dispatcher closed the tasks at work under it): a session goes to the
//! archive with everything under it, and a turn, an approval waiting, a
//! place in a queue or a schedule in that tree is not cut short unasked.
//! [`Request::CloseTree`] answers such a tree with [`Message::AtWork`] —
//! the window's card asks the user — and archives it only `with_work`;
//! [`Request::Close`] (an older window, `nova-ctl`) is refused with words
//! saying who works. What counts as work is `hub/archivable`'s
//! ([`Slot::at_work_for_user`]): being open in the user's window is not,
//! they archive it there. The dispatcher's door lets neither in (#1102).
//!
//! [`Request::CloseTree`]: nova_agent::wire::Request::CloseTree
//! [`Request::Close`]: nova_agent::wire::Request::Close
//! [`Slot::at_work_for_user`]: super::super::Slot::at_work_for_user

use super::super::{no_session, Hub};
use nova_agent::at_work::Working;
use nova_agent::wire::Message;
use std::sync::mpsc::Sender;

/// How a close was asked.
#[derive(Debug, Clone, Copy, PartialEq, Eq)]
pub enum Asked {
    /// [`nova_agent::wire::Request::Close`]: work in the tree refuses it, in words.
    Close,
    /// [`nova_agent::wire::Request::CloseTree`]; `true`: the user said to archive the work too.
    Tree(bool),
}

impl Hub {
    /// The sessions of `id`'s tree (it, then all under it) that the user's
    /// archive would cut short, and why.
    pub(in crate::hub) fn working_in(&self, id: u64) -> Vec<Working> {
        std::iter::once(id)
            .chain(self.under(id))
            .filter_map(|k| {
                let slot = self.sessions.get(&k)?;
                slot.at_work_for_user().map(|why| Working { id: k, title: slot.info.title.clone(), why })
            })
            .collect()
    }

    /// Archive session `id` with everything under it, as `asked`.
    pub(in crate::hub) fn close_asked(&mut self, id: u64, asked: Asked, reply: &Sender<Message>) -> Result<Option<Message>, String> {
        if !self.sessions.contains_key(&id) {
            return Err(no_session(id));
        }
        let working = self.working_in(id);
        if !working.is_empty() && asked != Asked::Tree(true) {
            tracing::info!(id, working = working.len(), "archive: work in the tree, not closed unasked");
            return match asked {
                Asked::Tree(_) => Ok(Some(Message::AtWork { id, going: 1 + self.under(id).len(), working })),
                Asked::Close => Err(crate::words::chat::at_work_kept(&listed(&working))),
            };
        }
        if !working.is_empty() {
            tracing::info!(id, working = working.len(), "archive: the user archives the work in the tree too");
        }
        self.close_under(id);
        self.close_tidy(id, None, reply)
    }
}

/// «5 «README», 7» — who works, as the refusal names them.
fn listed(working: &[Working]) -> String {
    working
        .iter()
        .map(|w| nova_agent::archive_ask::named(&nova_agent::archive_ask::Asked { id: w.id, title: w.title.clone() }))
        .collect::<Vec<_>>()
        .join(", ")
}

#[cfg(test)]
mod tests {
    use crate::hub::world::World;
    use crate::journal::tests::scratch;
    use nova_agent::at_work::Why;
    use nova_agent::wire::{Message, Request};

    fn chat(w: &mut World, parent: Option<u64>) -> u64 {
        let id = w.create();
        w.hub.sessions.get_mut(&id).unwrap().info.parent = parent;
        id
    }

    #[test]
    fn a_tree_at_work_is_archived_only_when_the_user_says_so() {
        let mut w = World::new(scratch());
        let d = chat(&mut w, None);
        let task = chat(&mut w, Some(d));
        let sub = chat(&mut w, Some(task));
        let idle = chat(&mut w, Some(d));
        w.ask(Request::say(sub, "работай"));
        // The window's own close: the card, nothing closed.
        let Message::AtWork { id, going, working } = w.ask(Request::CloseTree { id: d, with_work: false }) else { panic!("asked first") };
        assert_eq!((id, going), (d, 4));
        assert_eq!(working.iter().map(|w| (w.id, w.why)).collect::<Vec<_>>(), [(sub, Why::Turn)]);
        assert!([d, task, sub, idle].iter().all(|k| w.hub.sessions.contains_key(k)), "nothing went");
        // An older window or nova-ctl: refused in words naming who works.
        let Message::Error { message } = w.ask(Request::Close { id: d }) else { panic!("refused") };
        assert!(message.contains(&sub.to_string()), "{message}");
        assert!(w.hub.sessions.contains_key(&sub));
        // «В архив» on the card.
        assert!(matches!(w.ask(Request::CloseTree { id: d, with_work: true }), Message::Ok | Message::Kept { .. }));
        assert!([d, task, sub, idle].iter().all(|k| !w.hub.sessions.contains_key(k)), "the whole tree went");
    }

    #[test]
    fn a_resting_tree_goes_at_once_and_being_open_is_no_work() {
        let mut w = World::new(scratch());
        let d = chat(&mut w, None);
        let task = chat(&mut w, Some(d));
        w.ask(Request::Attach { id: d, after: 0 });
        assert!(w.hub.working_in(d).is_empty(), "open in the user's window is not work");
        assert!(matches!(w.ask(Request::CloseTree { id: d, with_work: false }), Message::Ok | Message::Kept { .. }));
        assert!(!w.hub.sessions.contains_key(&task));
        let lone = chat(&mut w, None);
        assert!(matches!(w.ask(Request::Close { id: lone }), Message::Ok | Message::Kept { .. }), "a plain close of a resting chat as before");
    }
}
