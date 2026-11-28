// SPDX-License-Identifier: FSL-1.1-ALv2
// Copyright (c) 2026 Sergey Nemesh <snemesh@gmail.com>
//! Archiving a session only once its work is done (`Request::CloseDone`):
//! how the dispatcher archives the user's chats and other dispatchers'
//! tasks when the user asks it to tidy up, with the guarantees of the
//! sidebar's archive — the conversation stays and `Reopen` brings it back,
//! and no work is lost or cut short.
//!
//! Done is: its turn is over and nothing of it waits for the user (a
//! question, a permission, a queue, a schedule, the limit's resume, the
//! user's open window — [`super::Slot::not_to_archive`]), every subtask
//! under it is so too, and its work holds nothing archiving would lose, by
//! the rule `tidy_project` keeps too ([`at_risk`]): no file uncommitted in
//! its folder, no commit unpushed and no pull request open or closed
//! unmerged on any branch it worked on. Git and GitHub are read on a
//! thread of their own; the answer comes back to the actor, which
//! looks at the session once more (it may have woken meanwhile) and only
//! then closes it the normal way (subtasks first, its worktree tidied as
//! its project says). Nothing is fetched: «pushed» and «merged» are as the
//! repository last heard of its remotes.

use super::at_risk::{self, Place, Risk};
use super::{no_session, Hub};
use crate::actor::Msg;
use nova_agent::{
    finished::DoneCheck,
    wire::{Message, Role},
    work::{Pull, PullState},
};
use std::{
    collections::{HashMap, HashSet},
    path::Path,
    sync::mpsc::Sender,
};

#[derive(PartialEq, Eq)]
struct Member {
    id: u64,
    turns: u64,
    cwd: String,
    repos: Vec<String>,
}

/// Exact user-visible tree the project menu offered.
pub(super) struct Offer {
    pub project: String,
    pub subtasks: Vec<u64>,
}

/// A check of session `id` read on its thread, for the actor to finish.
pub struct Checking {
    pub id: u64,
    pub check_only: bool,
    project: Option<Offer>,
    tree: Vec<Member>,
    /// What its folder holds back, and what was found of its work.
    pub holds: Vec<String>,
    pub facts: Vec<String>,
    pub reply: Sender<Message>,
}

impl Hub {
    /// Request::CloseDone: session `id` judged now on the actor, then its
    /// work on a thread ([`Hub::on_done_checked`] closes it or says why not).
    pub(super) fn close_done(&self, id: u64, check_only: bool, project: Option<Offer>, reply: Sender<Message>) -> Result<Option<Message>, String> {
        let slot = self.sessions.get(&id).ok_or_else(|| no_session(id))?;
        if matches!(slot.info.role, Role::Dispatcher | Role::Companion) {
            return Err(format!("session {id} is a dispatcher or a chat's voice: only the user archives it"));
        }
        let holds = self.holds_now(id, project.as_ref());
        if !holds.is_empty() {
            return Ok(Some(Message::DoneCheck { check: DoneCheck { id, done: false, holds, facts: Vec::new() } }));
        }
        let tree = self.done_tree(id);
        let others = self.others_at_work(id);
        let (source, inbox) = (self.pulls.0.clone(), self.inbox.clone());
        let spawned = std::thread::Builder::new().name("nova-agentd-close-done".into()).spawn(move || {
            let mut asked = HashMap::new();
            let mut pulls = |repo: &Path| asked.entry(repo.to_path_buf()).or_insert_with(|| source.pulls(repo)).clone();
            let (mut holds, mut facts, mut seen) = (Vec::new(), Vec::new(), HashSet::new());
            for member in &tree {
                if !seen.insert((&member.cwd, &member.repos)) {
                    continue;
                }
                let (blocked, found) = judge(&member.cwd, &member.repos, &others, &mut pulls);
                let label = |line: String| if member.id == id { line } else { format!("its subtask {}: {line}", member.id) };
                holds.extend(blocked.into_iter().map(label));
                facts.extend(found.into_iter().map(label));
            }
            let _ = inbox.send(Msg::DoneChecked(Box::new(Checking { id, check_only, project, tree, holds, facts, reply })));
        });
        spawned.map(|_| None).map_err(|e| crate::words::tree::thread_failed(&e))
    }

    /// Its work was read: looked at again, then closed or answered with why not.
    pub fn on_done_checked(&mut self, c: Checking) {
        let Checking { id, check_only, project, tree, mut holds, facts, reply } = c;
        if !self.sessions.contains_key(&id) {
            let _ = reply.send(Message::Error { message: no_session(id) });
            return;
        }
        // It may have been told something while git was read.
        let mut now = self.holds_now(id, project.as_ref());
        if self.done_tree(id) != tree {
            now.push("its session tree changed while checking its work: check again".into());
        }
        now.append(&mut holds);
        let done = now.is_empty();
        if check_only || !done {
            let _ = reply.send(Message::DoneCheck { check: DoneCheck { id, done, holds: now, facts } });
            return;
        }
        tracing::info!(id, ?facts, "a session whose work is done is archived");
        self.close_under(id);
        match self.close_tidy(id, None, &reply) {
            Ok(Some(message)) => drop(reply.send(message)),
            Ok(None) => {}
            Err(message) => drop(reply.send(Message::Error { message })),
        }
        self.tell_watchers();
    }

    /// Snapshot of the folders to check, and of the turns that could change them.
    fn done_tree(&self, id: u64) -> Vec<Member> {
        let mut children = self.under(id);
        children.sort_unstable();
        std::iter::once(id).chain(children).filter_map(|id| {
            let slot = self.sessions.get(&id)?;
            let repos = self.project_of(&slot.info).map(|p| self.folders_of_project(p)).unwrap_or_default();
            Some(Member { id, turns: slot.sub.turns(), cwd: slot.info.cwd.clone(), repos })
        }).collect()
    }

    /// What holds session `id` and the sessions under it on the actor:
    /// work under way, the user waited for, a schedule.
    fn holds_now(&self, id: u64, offer: Option<&Offer>) -> Vec<String> {
        if let Some(offer) = offer {
            let mut members: Vec<_> = self.under(id).into_iter().filter(|k| self.sessions[k].info.role != Role::Companion).collect();
            members.sort_unstable();
            let eligible = |k: &u64| {
                let s = &self.sessions[k];
                matches!(s.info.state, nova_agent::wire::State::Idle | nova_agent::wire::State::Asleep)
                    && !s.open_archive_goal() && self.project_of(&s.info) == Some(offer.project.as_str())
            };
            if members != offer.subtasks || !members.iter().chain([&id]).all(eligible) {
                return vec![crate::words::tree::offer_changed().into()];
            }
        }
        let mut holds: Vec<String> = self.sessions.get(&id).and_then(|s| s.not_to_archive()).map(String::from).into_iter().collect();
        for k in self.under(id) {
            if let Some(why) = self.sessions.get(&k).and_then(|s| s.not_to_archive().map(|why| (s.info.title.trim().to_string(), why))) {
                let named = if why.0.is_empty() { k.to_string() } else { format!("{k} «{}»", why.0) };
                holds.push(format!("its subtask {named}: {}", why.1));
            }
        }
        holds
    }
}

/// What the work of a session in folder `cwd` holds back and what was
/// found, by the rule of [`at_risk`]; `repos`: its project's folders,
/// `others`: the folders of the sessions at work outside its tree. Blocks on git and GitHub.
fn judge(cwd: &str, repos: &[String], others: &[String], pulls: &mut dyn FnMut(&Path) -> Result<Vec<Pull>, String>) -> (Vec<String>, Vec<String>) {
    let found = match at_risk::read::read(Path::new(cwd), repos, others, pulls) {
        Ok(found) => found,
        Err(why) => return (vec![format!("git could not tell what its folder holds: {why}")], Vec::new()),
    };
    let main = if found.main.is_empty() { "the main branch" } else { found.main.as_str() };
    let holds = found
        .risks()
        .into_iter()
        .map(|risk| match risk {
            Risk::Uncommitted { files } => format!("{files} files not committed in {cwd}"),
            Risk::Shared => "another open session works in its worktree".into(),
            Risk::Unpushed { branch, commits } if found.has_remote => format!("{commits} commits of {} are not pushed", named(&branch)),
            Risk::Unpushed { branch, commits } => format!("{commits} commits of {} are not in {main}, and the repository has no remote", named(&branch)),
            Risk::PullOpen { number, .. } => format!("its PR #{number} is open, not merged yet"),
            Risk::PullClosed { number, .. } => format!("its PR #{number} was closed without merging: whether that work is dropped is the user's call"),
            Risk::PullsUnknown { branch, commits, why } => {
                format!("whether the {commits} commits of {} not in {main} have a pull request is unknown: {why}", named(&branch))
            }
        })
        .collect();
    let mut facts = match found.place {
        Place::OutsideGit => vec!["it worked outside git: archiving changes no file".to_string()],
        Place::Gone if found.branches.is_empty() => vec![format!("its folder {cwd} is gone, and no branch named after it is left")],
        Place::Gone => vec![format!("its folder {cwd} is gone")],
        Place::Own { .. } | Place::Theirs => found.branches.first().map(|b| format!("{} in {cwd}", named(&b.name))).into_iter().collect(),
    };
    for b in &found.branches {
        let merged = b.pull.as_ref().filter(|p| p.state == PullState::Merged);
        match (b.left, merged) {
            (0, _) => facts.push(format!("{} has nothing outside {main}", named(&b.name))),
            (_, Some(p)) => facts.push(format!("its PR #{} is merged", p.number)),
            (n, None) if b.unpushed == 0 && b.pull.is_none() && found.pulls_unknown.is_empty() => {
                facts.push(format!("no pull request; {n} commits of {} not in {main}, all pushed", named(&b.name)))
            }
            _ => {}
        }
    }
    (holds, facts)
}

/// «branch nova/s5», or «a detached HEAD».
fn named(branch: &str) -> String {
    if branch == at_risk::read::DETACHED {
        "a detached HEAD".into()
    } else {
        format!("branch {branch}")
    }
}

#[cfg(test)]
mod tests;
