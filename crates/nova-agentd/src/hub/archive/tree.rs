// SPDX-License-Identifier: FSL-1.1-ALv2
// Copyright (c) 2026 Sergey Nemesh <snemesh@gmail.com>
//! The archive of a tree of sessions: a session goes with everything under
//! it, and «Вернуть» brings back all that went with it, at any depth.
//!
//! - **Going.** Before a session is archived, the sessions under it go too,
//!   the deepest first ([`Hub::close_under`]); each is written as gone with
//!   it (`journal::Meta::with`), and its worktree is tidied as any closed
//!   session's.
//! - **Coming back.** «Вернуть» on that session reads, on the writer's
//!   thread, the closed sessions gone with it ([`crate::journal::Store::closed_with`])
//!   and takes them back too, each after its parent ([`Hub::on_back_with`]):
//!   their parents, project and worktree as before. What the user archived
//!   on its own before is not gone «with» anything and stays in the archive;
//!   one brought back on its own leaves the group.
//!
//! Before 2026-11-11 «Вернуть» took back the session alone (or its direct
//! tasks by hand), and the tasks of its tasks stayed archived with their
//! worktrees tidied away (Диспетчер 195: 224 and 225–227 did not come back).

use super::super::Hub;
use crate::actor::Msg;
use nova_agent::wire::SessionInfo;
use std::time::Instant;

impl Hub {
    /// Before session `id` is archived: the sessions under it go too, the
    /// deepest first, as gone with `id`; their worktrees are tidied as any
    /// closed session's.
    pub(in crate::hub) fn close_under(&mut self, id: u64) {
        let mut under = self.under(id);
        under.reverse();
        for k in under {
            // Nobody waits for their worktrees' look: what stays is kept.
            let (tx, _) = std::sync::mpsc::channel();
            if let Err(err) = self.close_tidy(k, Some(id), &tx) {
                tracing::warn!(k, %err, "cannot archive a subtask");
            }
        }
    }

    /// Session `root` is back: what went to the archive with it is read,
    /// then brought back ([`Hub::on_back_with`]); `by`: the dispatcher who
    /// brought it.
    pub(in crate::hub) fn bring_back_with(&self, root: u64, by: Option<u64>) {
        let inbox = self.inbox.clone();
        self.store.closed_with(root, move |gone| {
            if !gone.is_empty() {
                let _ = inbox.send(Msg::BackWith(root, by, gone));
            }
        });
    }

    /// The sessions that went to the archive with `root` are read: each
    /// comes back after its parent, as it was.
    pub fn on_back_with(&mut self, root: u64, by: Option<u64>, gone: Vec<SessionInfo>, now: Instant) {
        if !self.sessions.contains_key(&root) {
            // Archived again meanwhile: they stay with it.
            return;
        }
        let ids: Vec<u64> = gone.iter().map(|i| i.id).collect();
        let mut left = gone;
        let mut taken = 0;
        // Parents first: one whose parent is still to come waits for it.
        while !left.is_empty() {
            let waits = |i: &SessionInfo| i.parent.is_some_and(|p| ids.contains(&p) && !self.sessions.contains_key(&p));
            let (wait, ready): (Vec<_>, Vec<_>) = left.into_iter().partition(waits);
            if ready.is_empty() {
                // A loop of parents (never made by the hub): back as they are.
                tracing::warn!(root, "archive: sessions gone with it name each other as parents");
                for info in wait {
                    taken += self.take_back_one(info, by, now);
                }
                break;
            }
            for info in ready {
                taken += self.take_back_one(info, by, now);
            }
            left = wait;
        }
        tracing::info!(root, taken, "archive: what went with it is back");
        self.tell_watchers();
    }

    /// `info`, gone with another session, is back unless it is open
    /// already or being erased: 1 when it came back.
    fn take_back_one(&mut self, info: SessionInfo, by: Option<u64>, now: Instant) -> usize {
        if self.sessions.contains_key(&info.id) || self.erasing(info.id) {
            return 0;
        }
        self.take_back(info, by, None, now);
        1
    }
}
