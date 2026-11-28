// SPDX-License-Identifier: FSL-1.1-ALv2
// Copyright (c) 2026 Sergey Nemesh <snemesh@gmail.com>
//! Sessions in git worktrees of their own, made by the service the same
//! way for every agent (Claude Code, Codex, any next CLI), not by a CLI's
//! own flag (`claude -w`): two sessions in one repository edit two
//! checkouts and never each other's files.
//!
//! - **When.** A chat asks before its first message ([`Request::Isolate`]:
//!   the «Рабочее дерево» chip). A dispatcher's task in a git folder gets
//!   one by itself: tasks run in parallel in the background, unwatched,
//!   which is what worktrees are for; its `Created` waits until it is made.
//!   A task outside git, or whose worktree cannot be made, runs in its
//!   folder as before (said in the log): the dispatcher's work goes on.
//! - **From where.** One place says it for every worktree ([`start`]): a
//!   task's from the remote's main line fetched just now, never from the
//!   main checkout's own `main`, which only moves when someone pulls it
//!   (#1292). A fetch that failed is said in the chat and to the agent.
//! - **Off the actor.** git runs on a short thread ([`git`]); the answer
//!   comes back as [`Msg::Isolated`] and only then does the session's
//!   folder change. Messages to a session whose worktree is being made are
//!   refused meanwhile (the window and the dispatcher wait for the reply).
//! - **Close** (the archive, [`settle`]). A closed session's worktree is
//!   looked into on a thread: no work — it goes, with its branch; work — it
//!   stays, and the reply says so ([`Message::Kept`]), for the user to keep
//!   or remove it ([`Request::RemoveWorktree`]). The project may run a
//!   command in it first (`cargo clean`) and remove one whose commits are
//!   all pushed. Resuming the session's CLI session goes on in its folder,
//!   the worktree: reopened from the archive, a chat whose worktree went
//!   gets it made again where it was ([`restore`]).
//! - **Never under an open session** ([`lease`]): whatever removes a
//!   worktree, its branch or its build asks the hub for a lease on it
//!   right before, and the hub grants none where an open session works.
//!   While one is held, no session is created there and a reopened chat's
//!   worktree waits for it to be let go.
//! - **The agent is told** where it is: a worktree, its branch, the main
//!   folder it must leave alone ([`tell`]).
//!
//! [`Request::Isolate`]: nova_agent::wire::Request::Isolate
//! [`Request::RemoveWorktree`]: nova_agent::wire::Request::RemoveWorktree

pub(super) mod clean;
pub(super) mod git;
pub(super) mod lease;
mod restore;
mod settle;
pub(super) mod start;

pub use lease::{Gate, Lease, Leases};
pub use restore::Restore;
pub use settle::Settling;

use super::{no_session, Hub};
use crate::actor::Msg;
use nova_agent::{
    wire::{Base, Item, Message, Request},
    worktree::Tree,
    Config, Event,
};
use std::{
    path::Path,
    sync::mpsc::Sender,
};

/// Who waits for a worktree being made.
pub(super) enum After {
    /// A chat's [`Request::Isolate`]: `Ok`, or the error.
    Reply(Sender<Message>),
    /// A task's create: `Created` either way.
    Created(Sender<Message>),
    /// A subtask's start ([`super::subtask`]): it is told its task, then
    /// `Created`, either way.
    Subtask(Sender<Message>, String),
    /// A chat reopened from the archive ([`restore`]): its messages wait,
    /// and the dispatcher's `reopen_task` when it asked for the answer
    /// ([`nova_agent::wire::Message::Reopened`]).
    Restore(Option<Sender<Message>>),
    /// A chat moving to another folder ([`super::relocate`]): its reply
    /// waits on the move's thread.
    Moving,
}

/// A worktree made for session `.0` and where it started, `None` when its
/// folder is in no git repository, or why it was not made.
pub type Isolated = Result<Option<(Tree, start::Start)>, String>;

impl Hub {
    /// Request::Isolate: make the worktree; the reply waits for it.
    pub(super) fn isolate(&mut self, id: u64, base: Base, reply: Sender<Message>) -> Result<Option<Message>, String> {
        let slot = self.sessions.get(&id).ok_or_else(|| no_session(id))?;
        if Tree::of(Path::new(&slot.info.cwd)).is_some() {
            return Ok(Some(Message::Ok));
        }
        if slot.agent.is_some() || slot.info.agent_session.is_some() || !slot.info.title.is_empty() {
            return Err(crate::words::tree::too_late().into());
        }
        if self.preparing.contains_key(&id) {
            return Err(crate::words::tree::preparing().into());
        }
        self.prepare(id, base, After::Reply(reply));
        Ok(None)
    }

    /// A task just created under a dispatcher: in a worktree of its own
    /// when its folder is in git. `Some(Created)` at once when nothing is
    /// to be made; `None`: the reply waits.
    pub(super) fn task_tree(&mut self, id: u64, parent: Option<u64>, reply: &Sender<Message>) -> Option<Message> {
        // A task in «План» only reads: it edits nothing for others to run into.
        let reads_only = |s: &super::Slot| s.info.autonomy == nova_agent::Autonomy::Plan;
        if parent.is_none() || self.sessions.get(&id).is_none_or(|s| reads_only(s) || Tree::of(Path::new(&s.info.cwd)).is_some()) {
            return Some(Message::Created { id });
        }
        // The remote's line fetched now, not the main checkout's `main` (#1292).
        self.prepare(id, Base::Remote, After::Created(reply.clone()));
        None
    }

    pub(super) fn prepare(&mut self, id: u64, base: Base, after: After) {
        let Some(slot) = self.sessions.get(&id) else { return };
        let cwd = slot.info.cwd.clone();
        let inbox = self.inbox.clone();
        let spawned = std::thread::Builder::new().name(format!("nova-agentd-worktree-{id}")).spawn(move || {
            let made = git::repo(Path::new(&cwd)).and_then(|repo| repo.map(|r| git::made(Path::new(&cwd), &r, &format!("s{id}"), base)).transpose());
            let _ = inbox.send(Msg::Isolated(id, made));
        });
        match spawned {
            Ok(_) => drop(self.preparing.insert(id, after)),
            Err(err) => {
                let why = crate::words::tree::no_thread(&err);
                tracing::error!(id, %err, "worktree: cannot spawn");
                answer(id, after, &Err(why));
            }
        }
    }

    /// Session `id`'s worktree is made (or not): it works there from now on.
    pub fn on_isolated(&mut self, id: u64, made: Isolated) {
        if let Ok(Some((tree, _))) = &made { self.phone_cwd_changing(id, &tree.path.to_string_lossy()); }
        let Some(after) = self.preparing.remove(&id) else { return };
        let Some(slot) = self.sessions.get_mut(&id) else {
            // Closed meanwhile: the new worktree holds nothing yet, and
            // who waits is told so.
            if let Ok(Some((tree, _))) = made {
                settle::drop_unused(tree, self.gate());
            }
            if let After::Reply(reply) | After::Created(reply) | After::Subtask(reply, _) = after {
                let _ = reply.send(Message::Error { message: crate::words::tree::closed_meanwhile(id) });
            }
            return;
        };
        match &made {
            Ok(Some((tree, start))) => {
                slot.info.cwd = tree.path.to_string_lossy().into_owned();
                self.store.save(&slot.info, false);
                // Its base may be old: said in the chat, before its task.
                if let Some(why) = &start.stale {
                    slot.record(Item::Agent { event: Event::Error(crate::words::tree::stale_start(&start.shown(), why)) });
                    slot.flush();
                }
            }
            Ok(None) => tracing::info!(id, cwd = %slot.info.cwd, "worktree: the folder is in no git repository"),
            Err(err) => tracing::warn!(id, %err, "worktree: not made"),
        }
        match after {
            After::Subtask(reply, task) => self.subtask_ready(id, &task, reply),
            after => answer(id, after, &made),
        }
    }

    /// Messages to a session wait until its worktree is made; a session
    /// is not created in a worktree being removed.
    pub(super) fn preparing_refusal(&self, req: &Request) -> Option<String> {
        match req {
            Request::Say { id, .. } | Request::Resume { id, .. } if self.preparing.contains_key(id) => Some(crate::words::tree::still_preparing().into()),
            Request::Create { cwd, .. } | Request::CreateTask { cwd, .. }
                if self.leases.paths().any(|t| Path::new(cwd).starts_with(t)) => Some(crate::words::tree::being_removed(cwd)),
            _ => None,
        }
    }

    /// What the threads that destroy ask before they do ([`lease`]).
    pub(super) fn gate(&self) -> Gate {
        Gate::new(self.inbox.clone())
    }

    /// Request::RemoveWorktree: the user dropped what a closed session left.
    pub(super) fn remove_worktree(&mut self, path: &str, reply: Sender<Message>) -> Result<Option<Message>, String> {
        let tree = Tree::of(Path::new(path)).filter(|t| t.path == Path::new(path)).ok_or_else(|| crate::words::tree::not_ours(path))?;
        if self.sessions.values().any(|s| Tree::of(Path::new(&s.info.cwd)).is_some_and(|t| t.path == tree.path)) {
            return Err(crate::words::tree::in_use().into());
        }
        self.reread_history();
        // Held from the request on: no session starts there while git works.
        let lease = self.lease(&tree.path)?;
        thread("remove", move || {
            let done = if git::ours(&tree) {
                git::remove(&lease, &tree, git::Branch::Delete)
            } else {
                Err(crate::words::tree::made_by_others(&tree.path.display()))
            };
            let _ = reply.send(done.map_or_else(|message| Message::Error { message }, |()| Message::Ok));
        })?;
        Ok(None)
    }
}

fn kept(tree: &Tree, why: String) -> Message {
    tracing::info!(path = %tree.path.display(), %why, "worktree kept");
    Message::Kept { path: tree.path.to_string_lossy().into_owned(), branch: tree.branch(), why }
}

fn thread(what: &str, f: impl FnOnce() + Send + 'static) -> Result<(), String> {
    std::thread::Builder::new().name(format!("nova-agentd-wt-{what}")).spawn(f).map(drop).map_err(|e| crate::words::tree::thread_failed(&e))
}

fn answer(id: u64, after: After, made: &Isolated) {
    let message = match (after, made) {
        (After::Restore(_) | After::Moving, _) => return,
        (After::Created(reply), _) => (reply, Message::Created { id }),
        (After::Reply(reply), Ok(Some(_))) => (reply, Message::Ok),
        (After::Reply(reply), Ok(None)) => (reply, Message::Error { message: crate::words::tree::not_in_git().into() }),
        (After::Reply(reply), Err(why)) => (reply, Message::Error { message: crate::words::tree::not_made(why) }),
        // Told its task first ([`Hub::subtask_ready`]).
        (After::Subtask(reply, _), _) => (reply, Message::Created { id }),
    };
    let _ = message.0.send(message.1);
}

/// An agent in a worktree is told so, with its branch and the folder it
/// came from: it commits there and leaves the main checkout alone.
pub(super) fn tell(cwd: &str, config: &mut Config) {
    let Some(tree) = Tree::of(Path::new(cwd)) else { return };
    let mut note = format!(
        "You work in a git worktree of your own: {} on branch {}. It is a separate checkout of the repository at {}; other sessions may be working there and in other worktrees in parallel. Make and commit your changes here, on your branch; do not change files in {} itself. The user merges your branch when the work is done.",
        tree.path.display(),
        tree.branch(),
        tree.repo.display(),
        tree.repo.display()
    );
    // Where it started ([`start`]): an old base is the agent's to know.
    if let Some(started) = start::told(&tree) {
        note = format!("{note} {started}");
    }
    config.instructions = Some(match config.instructions.take() {
        Some(before) => format!("{before}\n\n{note}"),
        None => note,
    });
}

#[cfg(test)]
mod tests;
#[cfg(test)]
mod invariant_tests;
