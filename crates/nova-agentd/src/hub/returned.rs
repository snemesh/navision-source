// SPDX-License-Identifier: FSL-1.1-ALv2
// Copyright (c) 2026 Sergey Nemesh <snemesh@gmail.com>
//! A pull request the merge train took off (`docs/TRAIN.md`) goes back to
//! whoever made it ([`Kind::PullReturned`]): that chat knows the change, so
//! it, not the next session to look, fixes it and puts it back on the train.
//!
//! Who made it is found on a thread of its own ([`find`]: git and the CLIs'
//! session files, which may wait on the disk), in this order:
//! 1. a chat here whose folder is a worktree of the repository on the pull
//!    request's branch (a dispatcher's task, a chat in its own worktree);
//! 2. the CLI session whose file holds the pull request's link first —
//!    `gh pr create` prints it when it is made: a chat here when it is that
//!    chat's session, else that session continued here as a new chat (one
//!    started in a terminal or Claude Desktop);
//! 3. nobody: a new chat in a folder of the repository (a project's, else
//!    a chat's), told to work on the branch in a worktree of its own.
//!
//! The chat is told at once when it rests, else when its turn is over
//! ([`Hub::deliver_returned`], each `tick`); a chat that goes meanwhile drops
//! it, with a line in the log. A return is told once ([`GithubEvent::key`]):
//! GitHub delivering the label again wakes nobody twice.
//!
//! What waits, and the returns told, outlive a restart of the service (a
//! new binary, a crash): they are kept with the hub's other promises in
//! `promises.json` ([`super::promises`], written on the writer thread when
//! they change, read as the service starts — [`Kept`], [`Returned::revive`]).
//! After the start the chat's agent is gone, so its turn is over: the first
//! tick tells it, unless it is at work again by then (it waits on), or it
//! was closed meanwhile (dropped, with a line in the log). A return still
//! being looked for ([`find`], on its thread) is not kept as told: a restart
//! then loses it, and GitHub delivering it again finds its maker anew.
//! The message is journaled before the promises without it are written
//! (both on the one writer thread, in this order): a stop between the two
//! writes tells it once more after the start, never not at all.
//!
//!
//! A return no longer standing wakes nobody ([`pull`], #1339): what GitHub
//! says of the pull request now is asked before its maker is looked for, and
//! again before a return that waited for its chat is told.
//!
//! [`Kind::PullReturned`]: nova_agent::trigger::Kind::PullReturned

use super::Hub;
use crate::actor::Msg;
use nova_agent::{
    history::{History, Past},
    role_agents::AgentRole,
    trigger::{frame_id, framed, repo::RepoSource, GithubEvent},
    wire::{Role, State, TRAIN},
    words::events as w,
    Autonomy, Provider,
};
use serde::{Deserialize, Serialize};
use pull::{Pull, PullRef};
use std::{
    collections::{HashSet, VecDeque},
    path::Path,
    time::Instant,
};

/// How many returns are remembered as told: GitHub delivers an event again
/// within minutes, never after dozens of others.
const REMEMBERED: usize = 64;

/// What [`find`] asks: git and the CLIs' sessions; tests give a stand-in.
pub trait Owners: Send + Sync {
    fn repo(&self, dir: &Path) -> Option<String>;
    fn branch(&self, dir: &Path) -> Option<String>;
    /// The CLI session that wrote `needle` first, of those alive at `since` (unix ms) or later.
    fn first_mention(&self, needle: &str, since: i64) -> Option<Past>;
    /// The pull request as GitHub has it now (`None`: GitHub does not answer).
    fn pull(&self, repo: &str, number: u64) -> Option<Pull>;
}

/// git ([`nova_agent::trigger::repo::Git`]) and the user's CLI sessions.
pub struct Real;

impl Owners for Real {
    fn repo(&self, dir: &Path) -> Option<String> {
        nova_agent::trigger::repo::Git.repo(dir)
    }

    fn branch(&self, dir: &Path) -> Option<String> {
        nova_agent::trigger::repo::Git.branch(dir)
    }

    fn first_mention(&self, needle: &str, since: i64) -> Option<Past> {
        History::of_user().first_mention(needle, since)
    }

    fn pull(&self, repo: &str, number: u64) -> Option<Pull> {
        pull::ask_github(repo, number)
    }
}

/// Returns told already, and messages waiting for their chat's turn to end.
#[derive(Default)]
pub struct Returned {
    told: VecDeque<String>,
    /// Keys in `told` whose maker is still looked for: not kept over a restart.
    finding: HashSet<String>,
    waiting: Vec<Waiting>,
}

/// A message waiting for its chat's turn to end.
#[derive(Debug, Clone, PartialEq, Serialize, Deserialize)]
pub(super) struct Waiting {
    id: u64,
    /// The return's [`GithubEvent::key`], for the log.
    #[serde(default)]
    key: String,
    text: String,
    /// What it is about, to ask GitHub whether it still stands before it is
    /// told (#1339); a return kept by an older service has none and is told.
    #[serde(default, skip_serializing_if = "Option::is_none")]
    pull: Option<PullRef>,
    /// GitHub was asked since its chat last worked: told without asking again.
    #[serde(skip)]
    checked: bool,
    /// GitHub is being asked now ([`Msg::ReturnedChecked`]).
    #[serde(skip)]
    checking: bool,
}

/// What [`Returned`] keeps over a restart, as written ([`super::promises`]).
#[derive(Serialize)]
pub(super) struct Kept<'a> {
    told: Vec<&'a str>,
    waiting: &'a [Waiting],
}

impl Kept<'_> {
    pub(super) fn is_empty(&self) -> bool {
        self.told.is_empty() && self.waiting.is_empty()
    }
}

/// What [`Returned`] kept, as read back.
#[derive(Default, Deserialize)]
pub(super) struct Revived {
    #[serde(default)]
    told: VecDeque<String>,
    #[serde(default)]
    waiting: Vec<Waiting>,
}

impl Returned {
    /// What is kept over a restart: the returns told and those waiting, not
    /// those whose maker is still looked for.
    pub(super) fn kept(&self) -> Kept<'_> {
        let told = self.told.iter().filter(|k| !self.finding.contains(*k)).map(String::as_str).collect();
        Kept { told, waiting: &self.waiting }
    }

    /// What the service kept before its restart. Returns how many wait.
    pub(super) fn revive(&mut self, kept: Revived) -> usize {
        self.told = kept.told;
        while self.told.len() > REMEMBERED {
            self.told.pop_front();
        }
        self.waiting = kept.waiting;
        self.waiting.len()
    }
}

/// Who made a pull request.
#[derive(Debug, Clone, PartialEq)]
pub enum Owner {
    Chat(u64),
    /// A CLI session no chat here runs: continued as a new chat.
    Past(Past),
    /// Nobody found: a new chat in this folder of the repository.
    New(String),
    Nobody,
    /// The return no longer stands (why, for the log): nobody is looked for.
    Stale(&'static str),
}

/// A chat here, as [`find`] needs it.
#[derive(Debug, Clone)]
pub struct Chat {
    pub id: u64,
    pub cwd: String,
    /// Its CLI sessions: the one it runs and those of its other CLIs.
    pub sessions: Vec<String>,
    pub updated: i64,
}

/// Who made `event`'s pull request, of `chats` and the CLIs' sessions;
/// `folders`: the projects' folders, for a new chat. Blocks on git and the disk.
pub fn find(owners: &dyn Owners, event: &GithubEvent, chats: &[Chat], folders: &[String]) -> Owner {
    let ours = |dir: &str| owners.repo(Path::new(dir)).is_some_and(|r| r.eq_ignore_ascii_case(&event.repo));
    if !event.branch.is_empty() {
        let on_branch = chats
            .iter()
            .filter(|c| owners.branch(Path::new(&c.cwd)).as_deref() == Some(event.branch.as_str()) && ours(&c.cwd))
            .max_by_key(|c| c.updated);
        if let Some(c) = on_branch {
            return Owner::Chat(c.id);
        }
    }
    if let Some(past) = owners.first_mention(&link(event), event.opened) {
        if let Some(c) = chats.iter().find(|c| c.sessions.contains(&past.id)) {
            return Owner::Chat(c.id);
        }
        // A worktree removed since: its session cannot go on there.
        if Path::new(&past.cwd).is_dir() {
            return Owner::Past(past);
        }
    }
    match folders.iter().chain(chats.iter().map(|c| &c.cwd)).find(|f| ours(f)) {
        Some(folder) => Owner::New(folder.clone()),
        None => Owner::Nobody,
    }
}

/// The pull request's link as `gh pr create` prints it.
fn link(event: &GithubEvent) -> String {
    match event.url.is_empty() {
        true => format!("https://github.com/{}/pull/{}", event.repo, event.number),
        false => event.url.clone(),
    }
}

/// What the chat is told; `new`: it did not make the pull request.
fn told(event: &GithubEvent, new: bool) -> String {
    let (why, todo) = match event.conflict() {
        true => (w::returned_conflict(), w::returned_fix_conflict()),
        false => (w::returned_red(), w::returned_fix_red()),
    };
    let text = w::returned(event.number, &event.repo, why, todo, &framed(event, &frame_id()));
    match new {
        true => format!("{text}\n\n{}", w::returned_new(&event.branch)),
        false => text,
    }
}

impl Hub {
    /// Tests: who [`find`] asks.
    #[cfg(test)]
    pub fn set_owners(&mut self, owners: std::sync::Arc<dyn Owners>) {
        self.owners = owners;
    }

    /// The train took `event`'s pull request off: its maker is looked for,
    /// off the actor, and comes back as [`Msg::Returned`].
    pub(super) fn on_pull_returned(&mut self, event: GithubEvent) {
        let key = event.key();
        if self.returned.told.contains(&key) {
            tracing::info!(key, "a returned pull request told already: delivered again");
            return;
        }
        if self.returned.told.len() >= REMEMBERED {
            self.returned.told.pop_front();
        }
        self.returned.told.push_back(key.clone());
        self.returned.finding.insert(key.clone());
        let chats: Vec<Chat> = self
            .sessions
            .values()
            .filter(|s| s.info.role != Role::Dispatcher)
            .map(|s| Chat {
                id: s.info.id,
                cwd: s.info.cwd.clone(),
                sessions: s.info.agent_session.iter().cloned().chain(s.info.legs.iter().map(|l| l.session.clone())).collect(),
                updated: s.info.updated,
            })
            .collect();
        let folders: Vec<String> = self.projects().unwrap_or_default().into_iter().flat_map(|p| p.folders).collect();
        let (owners, inbox) = (self.owners.clone(), self.inbox.clone());
        let spawned = std::thread::Builder::new().name("nova-agentd-returned".into()).spawn(move || {
            let now = owners.pull(&event.repo, event.number);
            let owner = match now.as_ref().and_then(|now| pull::stale(&PullRef::of(&event), now)) {
                Some(why) => Owner::Stale(why),
                None => find(owners.as_ref(), &event, &chats, &folders),
            };
            let _ = inbox.send(Msg::Returned(Box::new(event), Box::new(owner)));
        });
        if let Err(err) = spawned {
            self.returned.finding.remove(&key);
            tracing::warn!(%err, key, "no thread to find who made a returned pull request: it is not told");
        }
    }

    /// `owner` made `event`'s pull request: it is told.
    pub fn on_returned(&mut self, event: GithubEvent, owner: Owner, now: Instant) {
        let key = event.key();
        self.returned.finding.remove(&key);
        let made = match owner {
            Owner::Chat(id) if self.sessions.contains_key(&id) => Ok((id, false)),
            Owner::Chat(id) => Err(format!("chat {id} is gone")),
            Owner::Past(past) => self.continue_past(&past, event.number).map(|id| (id, false)),
            Owner::New(folder) => self.new_chat(&folder, event.number).map(|id| (id, true)),
            Owner::Nobody => Err("no chat made it and no folder is of its repository".into()),
            Owner::Stale(why) => return tracing::info!(key, why, "a returned pull request no longer stands: told to nobody"),
        };
        match made {
            Ok((id, new)) => {
                tracing::info!(key, id, new, "a returned pull request goes back to its chat");
                let pull = Some(PullRef::of(&event));
                // GitHub was asked just now, before its maker was looked for.
                self.returned.waiting.push(Waiting { id, key, text: told(&event, new), pull, checked: true, checking: false });
                self.deliver_returned(now);
            }
            Err(err) => tracing::warn!(key, %err, "a returned pull request is told to nobody"),
        }
    }

    /// The returns waiting for their chats that rest now go to them; those
    /// of chats gone are dropped.
    pub(super) fn deliver_returned(&mut self, now: Instant) {
        if self.returned.waiting.is_empty() {
            return;
        }
        let waiting = std::mem::take(&mut self.returned.waiting);
        for mut one in waiting {
            let (id, key) = (one.id, one.key.as_str());
            if !self.sessions.contains_key(&id) {
                tracing::warn!(id, key, "a returned pull request's chat went before it was told");
                continue;
            }
            if self.at_work(id) {
                // It may change while the chat works: asked again after.
                one.checked = false;
                self.returned.waiting.push(one);
                continue;
            }
            if one.checking {
                self.returned.waiting.push(one);
                continue;
            }
            if let (false, Some(pull)) = (one.checked, one.pull.clone()) {
                one.checking = self.check_returned(one.key.clone(), pull);
                one.checked = !one.checking;
                if one.checking {
                    self.returned.waiting.push(one);
                    continue;
                }
            }
            if let Err(err) = self.say_as(id, &one.text, &[], Some(TRAIN), now) {
                tracing::warn!(id, key, %err, "a returned pull request was not told to its chat");
            }
        }
    }

    /// Ask GitHub off the actor whether the return `key` still stands; it
    /// comes back as [`Msg::ReturnedChecked`]. Whether it is being asked.
    fn check_returned(&self, key: String, was: PullRef) -> bool {
        let (owners, inbox) = (self.owners.clone(), self.inbox.clone());
        let spawned = std::thread::Builder::new().name("nova-agentd-returned".into()).spawn(move || {
            let stale = owners.pull(&was.repo, was.number).and_then(|now| pull::stale(&was, &now));
            let _ = inbox.send(Msg::ReturnedChecked(key, stale));
        });
        if let Err(err) = &spawned {
            tracing::warn!(%err, "no thread to ask GitHub of a returned pull request: told unchecked");
        }
        spawned.is_ok()
    }

    /// GitHub said whether the waiting return `key` stands (`stale`: why not).
    pub fn on_returned_checked(&mut self, key: String, stale: Option<&'static str>, now: Instant) {
        let Some(at) = self.returned.waiting.iter().position(|w| w.key == key) else { return };
        if let Some(why) = stale {
            // Written down after this message, as every promise ([`Hub::keep_promises`]).
            let one = self.returned.waiting.remove(at);
            return tracing::info!(id = one.id, key, why, "a returned pull request no longer stands: not told");
        }
        let one = &mut self.returned.waiting[at];
        (one.checking, one.checked) = (false, true);
        self.deliver_returned(now);
    }

    /// Session `id` works (or waits for an answer, its profile or its server).
    fn at_work(&self, id: u64) -> bool {
        self.held.has(id) || self.sessions.get(&id).is_some_and(|s| matches!(s.info.state, State::Working | State::Waiting) || s.resolving.is_some())
    }

    /// CLI session `past` continued here as a new chat, as «История» does.
    fn continue_past(&mut self, past: &Past, number: u64) -> Result<u64, String> {
        // Nobody answers it meanwhile: no questions, in the cage (as a repeating task).
        let id = self.create(past.provider, &past.cwd, None, Autonomy::Auto, None, Role::Chat, None)?;
        let title = if past.title.trim().is_empty() { w::returned_title(number) } else { past.title.clone() };
        self.resume(id, past.id.clone(), title, false)?;
        Ok(id)
    }

    /// A new chat in `folder` for a pull request no chat here made.
    fn new_chat(&mut self, folder: &str, number: u64) -> Result<u64, String> {
        let place = self.place(Some(AgentRole::Chats), Provider::default(), None, None);
        let id = self.create_at(place, folder, Autonomy::Auto, Role::Chat, None)?;

        if let Some(slot) = self.sessions.get_mut(&id) {
            slot.info.title = w::returned_title(number);
            self.store.save(&slot.info, false);
        }
        Ok(id)
    }
}

pub mod pull;
#[cfg(test)]
mod tests;
