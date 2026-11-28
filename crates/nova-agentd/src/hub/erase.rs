// SPDX-License-Identifier: FSL-1.1-ALv2
// Copyright (c) 2026 Sergey Nemesh <snemesh@gmail.com>
//! «Удалить навсегда» ([`Request::Delete`]): a chat or task erased for
//! good — `docs/brain-ui/sessions.md`, «Удалить навсегда».
//!
//! - **Closed first.** An open session is closed as [`Request::Close`]
//!   closes it (its dispatcher's tasks go to the archive, not away); a
//!   closed one is read on the journal writer's thread, as the archive is.
//! - **What goes.** Its journal, description and folder ([`Store::erase`],
//!   on the writer thread after the writes before, so nothing late makes a
//!   file of it again; its id is never given again); the CLI's own session
//!   when the Помощник started it ([`History::erase`]); its worktree and
//!   branch `nova/sNNN` by the rules of «Освободить место»
//!   ([`reclaim::one`]): one that holds work found nowhere else stays, and
//!   the answer says why.
//! - **Off the actor.** git, the CLI's folders and sizing run on a thread
//!   of their own; the worktree and its branch are removed under a lease
//!   from the hub (`worktree/lease`). No timeout: a worktree with a 20 GB
//!   `target/` takes as long as the disk takes, and the asker waits.
//! - **One or the other.** «Вернуть» and «Удалить навсегда» at once: the
//!   first the hub takes wins. A chat being erased does not come back
//!   ([`Hub::erasing`] until [`Msg::Erased`]): a reopen read before the
//!   erase would otherwise write its description again.
//!
//! [`Request::Delete`]: nova_agent::wire::Request::Delete
//! [`Request::Close`]: nova_agent::wire::Request::Close
//! [`Store::erase`]: crate::journal::Store::erase
//! [`History::erase`]: nova_agent::history::History::erase

use super::{no_session, reclaim, worktree::lease, Hub};
use crate::{actor::Msg, journal::Gone, words::reclaim as w};
use nova_agent::{
    erase::Erased,
    history::History,
    wire::{Message, SessionInfo},
    worktree::Tree,
};
use std::{path::Path, sync::mpsc::Sender};

impl Hub {
    /// Request::Delete: an open session is closed and erased; a closed one
    /// is read first ([`Hub::on_erasing`]). The reply comes once all went.
    pub(super) fn delete(&mut self, id: u64, reply: Sender<Message>) -> Result<Option<Message>, String> {
        if self.settling.has(id) {
            return Err(w::settling().into());
        }
        if self.erasing.contains(&id) {
            return Err(w::being_erased().into());
        }
        if !self.sessions.contains_key(&id) {
            let inbox = self.inbox.clone();
            self.store.closed_one(id, move |info| {
                let _ = inbox.send(Msg::Erasing(id, info.map(Box::new), reply));
            });
            return Ok(None);
        }
        self.close_under(id);
        let info = self.close(id, None)?.info;
        // Its CLI session is no longer open here.
        self.tell_history();
        self.tell_watchers();
        self.erase(info, reply);
        Ok(None)
    }

    /// Closed session `id` was read to be erased (`None`: there is none).
    pub fn on_erasing(&mut self, id: u64, info: Option<SessionInfo>, reply: Sender<Message>) {
        let refused = match info {
            // Reopened meanwhile: it is the user's chat again.
            _ if self.sessions.contains_key(&id) => w::reopened().to_string(),
            _ if self.settling.has(id) => w::settling().to_string(),
            _ if self.erasing.contains(&id) => w::being_erased().to_string(),
            None => no_session(id),
            Some(info) => return self.erase(info, reply),
        };
        let _ = reply.send(Message::Error { message: refused });
    }

    /// Erase closed session `info`: its files at once (on the writer
    /// thread), then what it left outside them on a thread of its own.
    fn erase(&mut self, info: SessionInfo, reply: Sender<Message>) {
        let tree = Tree::of(Path::new(&info.cwd));
        let scope = self.reclaim_scope();
        // Held from now on: nothing opens there while the erase goes on.
        let lease = tree.as_ref().map(|t| self.lease(&lease::branch_home(&t.repo, &t.branch())));
        self.erasing.insert(info.id);
        let erased = Done(self.inbox.clone(), info.id);
        let mut report = Erased { id: info.id, title: info.title.clone(), ..Erased::default() };
        self.store.erase(info.id, move |gone: Gone| {
            report.removed.extend(gone.paths.iter().map(|p| p.to_string_lossy().into_owned()));
            report.freed += gone.bytes;
            let work = move || {
                let _erased = erased;
                if let (Some(tree), Some(lease)) = (&tree, lease) {
                    reclaim::one::leftovers(tree, &reclaim::with_disk(scope), lease, &mut report);
                }
                cli_sessions(&info, &mut report);
                tracing::info!(id = report.id, removed = report.removed.len(), kept = report.kept.len(), freed = report.freed, "deleted for good");
                let _ = reply.send(Message::Deleted { report: Box::new(report) });
            };
            // On the writer's thread only if no thread can be had: late, not lost.
            let (tx, rx) = std::sync::mpsc::channel::<Box<dyn FnOnce() + Send>>();
            let spawned = std::thread::Builder::new().name("nova-agentd-erase".into()).spawn(move || {
                if let Ok(work) = rx.recv() {
                    work();
                }
            });
            if let Err(err) = &spawned {
                tracing::warn!(%err, "erase: no thread, erasing on the writer's");
            }
            if let Err(back) = tx.send(Box::new(work)) {
                (back.0)();
            }
        });
    }
}

/// Tells the hub the erase is over when dropped, also by a panic on its
/// thread: a session never stays «being erased» for nothing.
struct Done(Sender<Msg>, u64);

impl Drop for Done {
    fn drop(&mut self) {
        let _ = self.0.send(Msg::Erased(self.1));
    }
}

impl Hub {
    /// Session `id` is erased for good, all of it: nothing is left to come back.
    pub fn on_erased(&mut self, id: u64) {
        self.erasing.remove(&id);
    }

    /// Whether session `id` is being erased: it does not come back.
    pub(super) fn erasing(&self, id: u64) -> bool {
        self.erasing.contains(&id)
    }
}

/// The CLI sessions the chat had — its own and those of the agents it
/// was handed to — erased when the Помощник started them.
fn cli_sessions(info: &SessionInfo, out: &mut Erased) {
    let own = info.agent_session.iter().map(|s| (info.provider, s.clone()));
    let legs = info.legs.iter().map(|l| (l.provider, l.session.clone()));
    let mut history = History::of_user();
    for (provider, session) in own.chain(legs) {
        for (path, bytes) in history.erase(provider, &session) {
            out.removed.push(path.to_string_lossy().into_owned());
            out.freed += bytes;
        }
    }
}

#[cfg(test)]
mod tests {
    use super::super::world::World;
    use crate::journal::tests::scratch;
    use nova_agent::wire::{Message, Request};

    fn deleted(m: Message) -> nova_agent::erase::Erased {
        match m {
            Message::Deleted { report } => *report,
            other => panic!("{other:?}"),
        }
    }

    fn archived(w: &mut World) -> Vec<u64> {
        match w.ask(Request::Archive) {
            Message::Archive { sessions, .. } => sessions.into_iter().map(|s| s.id).collect(),
            other => panic!("{other:?}"),
        }
    }

    #[test]
    fn an_archived_or_open_chat_goes_for_good_and_its_id_is_not_given_again() {
        let dir = scratch();
        let mut w = World::new(dir.clone());
        let kept = w.create();
        let closed = w.create();
        w.hub.sessions.get_mut(&closed).unwrap().info.title = "Логи nginx".into();
        assert_eq!(w.ask(Request::Close { id: closed }), Message::Ok);
        let report = deleted(w.ask(Request::Delete { id: closed }));
        assert_eq!((report.id, report.title.as_str()), (closed, "Логи nginx"));
        assert!(report.removed.iter().any(|p| p.ends_with(&format!("{closed}.json"))), "{report:?}");
        assert!(report.kept.is_empty());
        assert!(!dir.join(format!("{closed}.json")).exists() && !dir.join(format!("{closed}.jsonl")).exists());
        assert!(archived(&mut w).is_empty(), "out of the archive");
        assert!(matches!(w.ask(Request::reopen(closed)), Message::Error { .. }), "nothing to bring back");
        assert!(matches!(w.ask(Request::Delete { id: closed }), Message::Error { .. }), "nothing to delete twice");

        let open = w.create();
        deleted(w.ask(Request::Delete { id: open }));
        assert!(w.hub.list().iter().all(|s| s.id != open), "closed first");
        assert!(archived(&mut w).is_empty(), "and not in the archive either");
        assert!(w.hub.list().iter().any(|s| s.id == kept));
        let next = w.create();
        assert!(next > open, "an erased id is not given again: {next} after {open}");
        drop(w);
        let w = World::new(dir);
        assert!(w.hub.next_id > open, "nor after a restart");
    }
}
