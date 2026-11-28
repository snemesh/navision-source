// SPDX-License-Identifier: FSL-1.1-ALv2
// Copyright (c) 2026 Sergey Nemesh <snemesh@gmail.com>
//! A session that goes to the archive (closed) and ran in a worktree of
//! ours: the worktree is tidied on a thread of its own, as its project
//! says ([`Archive`], `docs/brain-ui/sessions.md`, «Уборка при архиве»).
//!
//! - **Under a lease** ([`super::lease`]): the look that decides and the
//!   removal it decides are made under one lease from the hub, never on a
//!   look made before the command: the chat may have come back meanwhile.
//!   A chat back from the archive stops the command ([`Stop`]), and nothing
//!   of its tree, branch or build is removed after.
//! - **Look.** git says what the worktree holds ([`git::held`]). Nothing —
//!   it goes, with its branch. Commits and nothing else, and the project
//!   removes pushed work ([`Archive::remove_pushed`]) — it goes when no
//!   commit is missing from the remote-tracking branches ([`git::unpushed`],
//!   nothing fetched); its branch stays. Anything else — it stays, and the
//!   close is answered [`Message::Kept`] with why.
//! - **The project's command** ([`Archive::command`], `cargo clean`) runs in
//!   the worktree after the look and before the removal, in the user's
//!   login shell, as the user and outside any cage: it comes from the
//!   user's `projects.json`, which no agent writes. The close is answered
//!   right after the look, so the window never waits for the command.
//! - **Nothing is lost.** The command shows in the archived chat as a
//!   command card — `$ cargo clean`, its output, how it ended and what
//!   became of the worktree ([`Msg::Settle`] → [`Hub::on_settle`] writes it
//!   to the session's journal, or to the chat itself if it was reopened
//!   meanwhile). A command that fails is a notice («Не получилось») and a
//!   line in the log.
//! - **No timeout** (rule 2 of `CLAUDE.md`): the command may clean 10 GB
//!   of `target`, it is waited for while it runs ([`run()`]).
//!
//! [`Archive`]: nova_agent::projects::Archive
//! [`Archive::command`]: nova_agent::projects::Archive::command
//! [`Archive::remove_pushed`]: nova_agent::projects::Archive::remove_pushed

mod run;

use super::git::{self, Branch, Held};
use super::{kept, thread, Gate};
use crate::hub::{Hub, Slot};
use crate::actor::Msg;
use nova_agent::{
    projects::Archive,
    wire::{Item, Message, Notice, NoticeKind, Role},
    worktree::Tree,
    Event, Tool,
};
use run::{run, Stop};
use std::{collections::HashMap, path::Path, sync::mpsc::Sender};

/// How much of the command a failure's notice names: a banner has two
/// lines ([`nova_agent::notice::NOTICE_TEXT`]), and what went wrong comes
/// after it.
const COMMAND_SHOWN: usize = 40;

/// What closed sessions whose command runs leave behind until it ends:
/// their journal (the window that reopens one gets it back) and what a
/// notice of them says.
#[derive(Default)]
pub struct Settling(HashMap<u64, Left>);

struct Left {
    journal: crate::journal::Journal,
    /// The worktree its command runs in.
    path: std::path::PathBuf,
    title: String,
    role: Role,
    task: bool,
    stop: Stop,
    /// The card of this run of the command ([`Plan::call`]): its end, not an earlier run's, ends the keeping.
    call: String,
}

impl Settling {
    /// Closed session `id`'s journal, while its command runs: the session
    /// is reopened and goes on writing it; the command is stopped, and
    /// nothing is removed after it.
    pub(in crate::hub) fn take(&mut self, id: u64) -> Option<crate::journal::Journal> {
        self.0.remove(&id).map(|l| {
            l.stop.stop();
            l.journal
        })
    }

    /// Closed session `id`'s command on archive still runs.
    pub(in crate::hub) fn has(&self, id: u64) -> bool {
        self.0.contains_key(&id)
    }

    /// The worktrees whose command runs: nothing else is to remove them meanwhile.
    pub(in crate::hub) fn paths(&self) -> impl Iterator<Item = std::path::PathBuf> + '_ {
        self.0.values().map(|l| l.path.clone())
    }

    /// Whether a command on archive, other than closed session `but`'s,
    /// runs at, in or around `path`.
    pub(in crate::hub) fn tidying(&self, path: &Path, but: Option<u64>) -> bool {
        self.0.iter().any(|(id, l)| Some(*id) != but && (l.path.starts_with(path) || path.starts_with(&l.path)))
    }
}

/// What the thread is to do with a worktree.
struct Plan {
    id: u64,
    tree: Tree,
    archive: Archive,
    stop: Stop,
    /// The id of the command's card in the chat: one per run. A chat brought back and archived again while its
    /// first command still ends (it takes its time to stop) has two, and each run's end closes its own.
    call: String,
}

impl Hub {
    /// Closed `slot`: tidy its worktree, if it ran in one of ours.
    /// `reply` (the close's) gets `Ok` or [`Message::Kept`] from the thread;
    /// false when the session had no worktree of ours (the caller replies).
    pub(in crate::hub) fn tidy_closed(&mut self, slot: Slot, reply: &Sender<Message>) -> bool {
        let Some(tree) = Tree::of(Path::new(&slot.info.cwd)).filter(git::ours) else { return false };
        // A review or a subtask works in its parent's worktree: while another open session is in it, it stays.
        let shared = self.sessions.values().any(|s| s.info.id != slot.info.id && Tree::of(Path::new(&s.info.cwd)).is_some_and(|t| t.path == tree.path));
        if shared {
            return false;
        }
        let archive = self.archive_of(&slot, &tree);
        let id = slot.info.id;
        let runs = archive.command().is_some();
        let path = tree.path.clone();
        let stop = Stop::default();
        let call = self.ask_ids.next(&format!("archive-{id}-"));
        let plan = Plan { id, tree, archive, stop: stop.clone(), call: call.clone() };
        if !tidy(plan, Some(reply.clone()), self.inbox.clone(), self.gate()) {
            return true;
        }
        if runs {
            let task = slot.info.parent.is_some();
            let title = untitled(&slot.info.title, &slot.info.cwd);
            let left = Left { journal: slot.journal, path, title, role: slot.info.role, task, stop, call };
            self.settling.0.insert(id, left);
        }
        true
    }

    /// What `slot`'s project does on archive: its own project's, else
    /// that of the project whose folder holds the repository (a chat
    /// continued from the history, which joined none).
    fn archive_of(&self, slot: &Slot, tree: &Tree) -> Archive {
        if let Some(project) = &slot.project {
            return project.archive.clone();
        }
        let repo = tree.repo.to_string_lossy();
        self.projects().ok().and_then(|all| all.into_iter().find(|p| p.contains(&repo))).map(|p| p.archive).unwrap_or_default()
    }

    /// A step of closed session `id`'s command on archive: into its
    /// journal; `failed`: it ended so, and the notice says this.
    pub fn on_settle(&mut self, id: u64, event: Event, failed: Option<String>) {
        let ends = matches!(event, Event::ToolFinished { .. });
        // The run that ended: an earlier one's end is written down, and the run kept now goes on.
        let ended = match &event {
            Event::ToolFinished { id, .. } => Some(id.clone()),
            _ => None,
        };
        let item = Item::Agent { event };
        let (title, role, task) = if let Some(slot) = self.sessions.get_mut(&id) {
            // Reopened meanwhile: the chat shows it as it comes.
            slot.record(item);
            let cwd = slot.info.cwd.clone();
            let said = (untitled(&slot.info.title, &cwd), slot.info.role, slot.info.parent.is_some());
            if ends {
                slot.flush();
            }
            said
        } else if let Some(left) = self.settling.0.get_mut(&id) {
            left.journal.push(item, super::super::now_ms());
            let said = (left.title.clone(), left.role, left.task);
            if ends {
                left.journal.flush();
            }
            if ended.as_deref() == Some(left.call.as_str()) {
                self.settling.0.remove(&id);
            }
            said
        } else {
            return;
        };
        if let Some(text) = failed {
            let text = nova_agent::cut(&text, nova_agent::notice::NOTICE_TEXT);
            // Sent, not kept as the session's news: the session is closed, and
            // nothing it does next would take the banner back.
            self.send_notice(&Notice { id, kind: NoticeKind::Failed, title, text, role, task, spoken: false, seen_by: Vec::new() });
        }
    }
}

/// Look into `plan`'s worktree, answer `reply`, run the project's command,
/// remove what goes — on a thread. False when no thread started: the
/// worktree is kept unexamined and `reply` told `Ok`.
fn tidy(plan: Plan, reply: Option<Sender<Message>>, inbox: Sender<Msg>, gate: Gate) -> bool {
    let answer = reply.clone();
    let spawned = thread("tidy", move || settle(plan, reply, &inbox, &gate));
    if let Err(err) = &spawned {
        tracing::warn!(%err, "worktree: kept unexamined");
        if let Some(reply) = answer {
            let _ = reply.send(Message::Ok);
        }
    }
    spawned.is_ok()
}

/// A worktree made for a session closed meanwhile: it holds nothing yet.
pub(super) fn drop_unused(tree: Tree, gate: Gate) {
    let (inbox, _) = std::sync::mpsc::channel();
    tidy(Plan { id: 0, tree, archive: Archive::default(), stop: Stop::default(), call: String::new() }, None, inbox, gate);
}

/// The thread's work ([`tidy`]).
fn settle(plan: Plan, reply: Option<Sender<Message>>, inbox: &Sender<Msg>, gate: &Gate) {
    let Plan { id, tree, archive, stop, call } = plan;
    let Some(command) = archive.command() else {
        // Nothing to run: the reply waits for the removal, as it always has.
        let (message, _) = act(gate, id, &tree, &archive);
        if let Some(reply) = reply {
            let _ = reply.send(message);
        }
        return;
    };
    // A first look answers the close at once; what is done after the
    // command is decided by another, under the lease.
    let (goes, why) = look(&tree, &archive);
    if let Some(reply) = reply {
        let _ = reply.send(match goes {
            Some(_) => Message::Ok,
            None => kept(&tree, why.unwrap_or_default()),
        });
    }
    let tool = Tool::Command { command: command.to_string(), cwd: Some(tree.path.to_string_lossy().into_owned()) };
    let _ = inbox.send(Msg::Settle(id, Event::ToolStarted { id: call.clone(), tool }, None));
    // The shell stays unreaped until the end ([`run::Leader`]): «Вернуть»
    // until then stops what it left running too.
    let (ended, mut output, _leader) = run(command, &tree, &stop);
    let ok = ended.is_none();
    // Read once: a reopen later than this is the lease's to see.
    let back = stop.stopped();
    // The command is cut so that the banner keeps room for what went wrong.
    let shown = nova_agent::cut(command, COMMAND_SHOWN);
    // A chat back from the archive stopped it: no failure to tell.
    let failed_how = ended.filter(|_| !back);
    let head = failed_how.as_ref().map(|how| crate::words::tree::archive_failed_head(&shown, how));
    let failed = failed_how.map(|how| {
        tracing::warn!(id, path = %tree.path.display(), command, %how, output = %last_line(&output), "worktree: the command on archive failed");
        crate::words::tree::archive_failed(&shown, &how, &last_line(&output))
    });
    if ok {
        tracing::info!(id, path = %tree.path.display(), command, "worktree: the command on archive ran");
    }
    // Back from the archive now: nothing after the command is done; the card
    // says whether it was stopped or had ended by then.
    let after = match (back, ok) {
        (true, false) => crate::words::tree::kept_because(crate::words::tree::stopped_reopened()),
        (true, true) => crate::words::tree::kept_because(crate::words::tree::reopened()),
        (false, _) => act(gate, id, &tree, &archive).1,
    };
    // What went wrong comes first: a failed card shows its first line,
    // and the output it ends with follows once.
    if let Some(head) = head {
        output = format!("{head}\n{output}");
    }
    output = format!("{}\n[{after}]", with_break(output));
    let _ = inbox.send(Msg::Settle(id, Event::ToolFinished { id: call, ok, output }, failed));
}

/// Look at `tree` and do what the look says, under one lease: removed
/// (its branch as the look says), or kept and its build removed as the
/// project says. What the close is answered and what the card says after
/// the command. No lease (a chat works there now): kept, nothing touched.
fn act(gate: &Gate, id: u64, tree: &Tree, archive: &Archive) -> (Message, String) {
    let keep = |why: String| (kept(tree, why.clone()), crate::words::tree::kept_because(&why));
    let lease = match gate.take_as(&tree.path, Some(id)) {
        Ok(lease) => lease,
        Err(why) => return keep(why),
    };
    if !tree.path.exists() {
        return (Message::Ok, crate::words::tree::removed().to_string());
    }
    match look(tree, archive) {
        (Some(branch), _) => match git::remove(&lease, tree, branch) {
            Ok(()) if branch == Branch::Keep => (Message::Ok, crate::words::tree::removed_branch_kept(&tree.branch())),
            Ok(()) => (Message::Ok, crate::words::tree::removed().to_string()),
            Err(err) => {
                tracing::warn!(%err, path = %tree.path.display(), "worktree: not removed on archive");
                keep(crate::words::tree::not_removed(&err))
            }
        },
        (None, why) => {
            tidy_build(&lease, tree, archive);
            keep(why.unwrap_or_default())
        }
    }
}

/// A worktree that stays loses its build, as the project says
/// ([`Archive::clean_build`]): the work is kept, `target/` is made again.
fn tidy_build(lease: &super::Lease, tree: &Tree, archive: &Archive) {
    if !archive.clean_build {
        return;
    }
    match super::clean::remove_build(lease, &tree.path) {
        Ok(0) => {}
        Ok(bytes) => tracing::info!(path = %tree.path.display(), bytes, "worktree: the build of a kept worktree removed"),
        Err(err) => tracing::warn!(path = %tree.path.display(), %err, "worktree: the build was not removed"),
    }
}

/// Whether the worktree goes (and its branch with it or not), else why it
/// stays.
fn look(tree: &Tree, archive: &Archive) -> (Option<Branch>, Option<String>) {
    match git::held(tree) {
        Held::Nothing => (Some(Branch::IfAtStart), None),
        held @ Held::Commits(_) if archive.remove_pushed => match git::unpushed(tree) {
            Ok(0) if archive.delete_branch && git::branch_is_safe(tree) => (Some(Branch::Delete), None),
            Ok(0) => (Some(Branch::Keep), None),
            Ok(n) => (None, Some(crate::words::tree::not_pushed(&held.why(tree).unwrap_or_default(), n))),
            Err(err) => (None, Some(crate::words::tree::commits_uncounted(&err))),
        },
        held => (None, held.why(tree)),
    }
}

/// `text` ending with a line break, unless it is empty.
fn with_break(mut text: String) -> String {
    if !text.is_empty() && !text.ends_with('\n') {
        text.push('\n');
    }
    text
}

/// What a notice calls a chat: its title, or its branch until it has one.
fn untitled(title: &str, cwd: &str) -> String {
    match Tree::of(Path::new(cwd)) {
        Some(tree) if title.is_empty() => crate::words::tree::chat_on(&tree.branch()),
        _ => title.to_string(),
    }
}

/// The last line with something in it: what a banner has room for.
fn last_line(output: &str) -> String {
    output.lines().rev().map(str::trim).find(|l| !l.is_empty()).unwrap_or_default().to_string()
}

#[cfg(test)]
mod tests;
