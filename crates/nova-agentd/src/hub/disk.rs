// SPDX-License-Identifier: FSL-1.1-ALv2
// Copyright (c) 2026 Sergey Nemesh <snemesh@gmail.com>
//! A disk that does not keep a chat: the writer thread says when a
//! session's file stops taking writes ([`crate::journal::Trouble`]: no
//! space left, a folder gone read-only, no descriptors left), and the chat
//! says so itself, once, where the user reads it. The chat goes on from
//! memory meanwhile; what is said in it is lost only if the service
//! restarts before the disk is well. When every refused file of the session
//! took a write again, the chat says that too ([`Event::Mended`]), and the
//! task's state has no error left (#1111). Told again only after that, when
//! the disk refuses anew.

use super::Hub;
use nova_agent::{wire::Item, Event};
use std::{
    collections::{HashMap, HashSet},
    path::{Path, PathBuf},
};

/// The sessions told that the disk does not keep them: what they were told
/// and the files still refused.
#[derive(Default)]
pub(super) struct Unwritten(HashMap<u64, (String, HashSet<PathBuf>)>);

impl Hub {
    /// The disk refused a write to `path` (`err`), or takes them again (`None`).
    pub fn on_disk(&mut self, path: &Path, err: Option<String>) {
        let Some(id) = self.store.session_of(path) else { return };
        let Some(err) = err else {
            let Some((_, refused)) = self.unwritten.0.get_mut(&id) else { return };
            refused.remove(path);
            if !refused.is_empty() {
                return;
            }
            let Some((said, _)) = self.unwritten.0.remove(&id) else { return };
            self.disk_said(id, Event::Mended { mends: said, text: crate::words::chat::written_again().into() });
            return;
        };
        if let Some((_, refused)) = self.unwritten.0.get_mut(&id) {
            refused.insert(path.to_path_buf());
            return;
        }
        let said = crate::words::chat::unwritten(&err);
        self.unwritten.0.insert(id, (said.clone(), HashSet::from([path.to_path_buf()])));
        self.disk_said(id, Event::Error(said));
    }

    /// Chat `id` tells of its disk.
    fn disk_said(&mut self, id: u64, event: Event) {
        let Some(slot) = self.sessions.get_mut(&id) else { return };
        slot.record(Item::Agent { event });
        self.tell_watchers();
    }
}

#[cfg(test)]
mod tests {
    use crate::hub::world::World;
    use crate::journal::tests::scratch;
    use nova_agent::{
        wire::{Item, Request},
        Event,
    };

    /// How many times the attached chat said so since last asked.
    fn warnings(w: &World) -> usize {
        let told = |e: &nova_agent::wire::Entry| matches!(&e.item, Item::Agent { event: Event::Error(text) } if text.contains("не записывается на диск"));
        w.seen().iter().filter(|e| told(e)).count()
    }

    #[test]
    fn a_chat_the_disk_refuses_says_so_once_and_again_after_the_disk_was_well() {
        let mut w = World::new(scratch());
        let (other, id) = (w.create(), w.create());
        w.ask(Request::Attach { id, after: 0 });
        let dir = w.hub.store.dir().to_path_buf();
        let full = || Some("No space left on device (os error 28)".to_string());
        w.hub.on_disk(&dir.join(format!("{id}.jsonl")), full());
        w.hub.on_disk(&dir.join(format!("{id}.json")), full());
        w.hub.on_disk(&dir.join(format!("{id}/out/7")), full());
        w.hub.on_disk(&dir.join("promises.json"), full());
        assert_eq!(warnings(&w), 1, "once, however many of its files are refused");
        for file in [format!("{id}.jsonl"), format!("{id}.json"), format!("{id}/out/7"), format!("{other}.jsonl")] {
            w.hub.on_disk(&dir.join(file), None);
        }
        assert_eq!(warnings(&w), 0, "no warning when the disk is well again");
        w.hub.on_disk(&dir.join(format!("{id}.jsonl")), full());
        assert_eq!(warnings(&w), 1, "refused anew after it was written");
    }

    /// Too many open files (#1111): the chat said it is not written, the
    /// disk took it again, and the task's state kept the error. It ends
    /// once every refused file of the chat was written.
    #[test]
    fn a_chat_the_disk_takes_again_says_so_and_its_task_has_no_error() {
        let mut w = World::new(scratch());
        let id = w.create();
        w.ask(Request::Attach { id, after: 0 });
        let dir = w.hub.store.dir().to_path_buf();
        let emfile = || Some("Too many open files (os error 24)".to_string());
        let (journal, info) = (dir.join(format!("{id}.jsonl")), dir.join(format!("{id}.json")));
        w.hub.on_disk(&journal, emfile());
        w.hub.on_disk(&info, emfile());
        assert_eq!(warnings(&w), 1);
        assert!(w.hub.sessions[&id].brief().error.is_some_and(|e| e.contains("не записывается")), "the task's state tells of it");
        w.hub.on_disk(&journal, None);
        assert_eq!(mended(&w), 0, "the chat's other file is still refused");
        w.hub.on_disk(&info, None);
        assert_eq!(mended(&w), 1, "every refused file was written: said once");
        assert_eq!(w.hub.sessions[&id].brief().error, None, "and the task's state has no error left");
        w.hub.on_disk(&journal, None);
        assert_eq!(mended(&w), 0, "said only after a refusal");
    }

    /// How many times the attached chat said its disk is well since last asked.
    fn mended(w: &World) -> usize {
        w.seen().iter().filter(|e| matches!(&e.item, Item::Agent { event: Event::Mended { .. } })).count()
    }
}
