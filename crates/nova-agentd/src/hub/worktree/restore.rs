// SPDX-License-Identifier: FSL-1.1-ALv2
// Copyright (c) 2026 Sergey Nemesh <snemesh@gmail.com>
//! A chat reopened from the archive gets its worktree back: the archive
//! may have removed it (nothing in it, or all its commits pushed), and a
//! chat whose folder is gone would fail at its next message. Made again
//! where it was, on a thread, from its branch when the archive left one;
//! said in the chat as a card. Should git fail, the chat goes on in the
//! repository's folder, in a new conversation of its agent, and says so.

use super::{git, git::Restored, thread, After};
use crate::{actor::Msg, hub::Hub};
use nova_agent::{
    wire::{Item, Message},
    worktree::{Back, Tree, TreeBack},
    Event, Tool,
};
use std::{path::Path, sync::mpsc::Sender};

/// Session `.0`'s worktree, made again or not ([`Hub::on_restored`]).
pub type Restore = (Tree, Result<Restored, String>);

impl Hub {
    /// Session `id`, just reopened, works in worktree `cwd` (if it does):
    /// its folder is looked at and made again if gone; messages wait.
    /// `report`: who waits for [`Message::Reopened`], answered once it is
    /// known what became of the worktree.
    pub(in crate::hub) fn restore_tree(&mut self, id: u64, cwd: &str, report: Option<Sender<Message>>) {
        let Some(tree) = Tree::of(Path::new(cwd)) else {
            if let Some(reply) = report {
                let _ = reply.send(Message::Reopened { id, tree: None });
            }
            return;
        };
        // One already being looked at keeps who waits for it.
        let report = match self.preparing.remove(&id) {
            Some(After::Restore(waits)) => report.or(waits),
            _ => report,
        };
        // Something of it is being removed under a lease ([`super::lease`]):
        // made again once that is over, its messages waiting meanwhile.
        if self.leases.holds(&tree.path) {
            tracing::info!(id, path = %tree.path.display(), "worktree: reopened while being removed; made again once that is over");
            self.preparing.insert(id, After::Restore(report));
            self.leases.park(id, tree.path);
            return;
        }
        let inbox = self.inbox.clone();
        let looked = tree.clone();
        let spawned = thread("restore", move || {
            let done = git::restore(&looked);
            let _ = inbox.send(Msg::Restored(id, (looked, done)));
        });
        match spawned {
            Ok(()) => drop(self.preparing.insert(id, After::Restore(report))),
            Err(err) => {
                tracing::warn!(id, %err, "worktree: not looked at on reopen");
                if let Some(reply) = report {
                    let _ = reply.send(Message::Reopened { id, tree: Some(back(&tree, Back::Unknown)) });
                }
            }
        }
    }

    /// Session `id`'s worktree is there again (or not).
    pub fn on_restored(&mut self, id: u64, (tree, done): Restore) {
        if done.is_err() { self.phone_cwd_changing(id, &tree.repo.to_string_lossy()); }
        let report = match self.preparing.get(&id) {
            Some(After::Restore(_)) => match self.preparing.remove(&id) {
                Some(After::Restore(report)) => report,
                _ => None,
            },
            _ => None,
        };
        let Some(slot) = self.sessions.get_mut(&id) else {
            // Closed again meanwhile: a worktree made for nothing goes.
            if matches!(done, Ok(Restored::FromBranch | Restored::Fresh(_))) {
                super::settle::drop_unused(tree, self.gate());
            }
            if let Some(reply) = report {
                let _ = reply.send(Message::Error { message: format!("session {id} was archived again meanwhile") });
            }
            return;
        };
        let how = match &done {
            Ok(Restored::There) => Back::There,
            Ok(Restored::FromBranch) => Back::FromBranch,
            Ok(Restored::Fresh(_)) => Back::Fresh,
            Err(why) => Back::Lost { why: why.clone(), cwd: tree.repo.to_string_lossy().into_owned() },
        };
        if let Some(reply) = report {
            let _ = reply.send(Message::Reopened { id, tree: Some(back(&tree, how)) });
        }
        let branch = tree.branch();
        let path = tree.path.to_string_lossy().into_owned();
        let said = match done {
            Ok(Restored::There) => return,
            Ok(how) => {
                tracing::info!(id, path, ?how, "worktree made again on reopen");
                let (command, output) = match &how {
                    Restored::Fresh(start) => {
                        (format!("git worktree add -b {branch} {path} {}", start.from), crate::words::tree::restored_fresh(&branch, &start.shown()))
                    }
                    _ => (format!("git worktree add {path} {branch}"), crate::words::tree::restored_from_branch(&branch)),
                };
                let call = format!("restore-{id}");
                let tool = Tool::Command { command, cwd: Some(tree.repo.to_string_lossy().into_owned()) };
                slot.record(Item::Agent { event: Event::ToolStarted { id: call.clone(), tool } });
                vec![Event::ToolFinished { id: call, ok: true, output }]
            }
            Err(why) => {
                tracing::warn!(id, path, %why, "worktree not made again on reopen: the chat goes on in the repository");
                slot.info.cwd = tree.repo.to_string_lossy().into_owned();
                // Claude keeps a session by its folder: in another one it starts anew.
                slot.info.agent_session = None;
                self.store.save(&slot.info, false);
                vec![Event::Error(crate::words::tree::not_restored(&why, &tree.repo.display()))]
            }
        };
        for event in said {
            slot.record(Item::Agent { event });
        }
        slot.flush();
        self.tell_watchers();
    }
}

/// What the dispatcher is told of worktree `tree`.
fn back(tree: &Tree, how: Back) -> TreeBack {
    TreeBack { path: tree.path.to_string_lossy().into_owned(), branch: tree.branch(), how }
}

#[cfg(test)]
mod tests;
