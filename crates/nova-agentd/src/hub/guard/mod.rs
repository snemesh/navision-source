// SPDX-License-Identifier: FSL-1.1-ALv2
// Copyright (c) 2026 Sergey Nemesh <snemesh@gmail.com>
//! «Охрана»: security agents beside the agents' work. Every step of every
//! agent the service runs already passes the hub ([`super::agents`]); the
//! guard looks at each command and each file change as it happens with
//! fast rules ([`rule`]: secrets — [`secrets`], dangerous commands —
//! [`shell`], the trusted base — [`tcb`], risky code — [`code`]), and at
//! the end of a turn of a project whose «Охрана» role names an agent, it
//! hands the turn's changes to that reviewer ([`review`]) on a thread of
//! its own. What either finds is journaled after the step
//! ([`nova_agent::wire::Item::Guard`]: a card in the transcript) and, for a
//! task, queued for its dispatcher ([`super::updates`]), who says it aloud.
//!
//! It warns and decides nothing: the agent's full access is the point
//! (`docs/ROOT.md`), so no step is held, denied or slowed. A rule says a
//! file (or the words of a command) once a session, as Anthropic's
//! `security-guidance` does. Nothing here runs on its own: the rules run
//! on an agent's event, the reviewer at a turn's end, and a session's
//! state goes with it. Settings → Помощник → «Охрана» turns the rules off
//! ([`nova_agent::roles::RoleModels::guard_off`]), read as each agent
//! starts. `docs/BRAIN-UI.md`, «Охрана».

mod code;
mod review;
mod rule;
mod secrets;
mod shell;
mod tcb;

pub(crate) use secrets::masked;
pub(in crate::hub) use shell::invokes_with;

use super::{Hub, Models};
use crate::actor::Msg;
use crate::words::tasks as say;
use nova_agent::{
    guard::{By, Finding, Severity},
    projects::{AgentChoice, Project},
    wire::{Item, Role, SessionInfo},
    ChangeKind, Event, Tool,
};
pub(super) use review::with_model;
use review::Reviewers;
use rule::{Act, Rule, Scope};
use std::collections::{HashMap, HashSet};
use std::sync::mpsc::Sender;

/// The guard of every session.
pub struct Guard {
    rules: Vec<Box<dyn Rule>>,
    watches: HashMap<u64, Watch>,
    reviewers: Reviewers,
    /// The user's home and the scratch places of their programs, read once.
    home: String,
    scratch: Vec<String>,
}

/// What the guard keeps of one session, while it lives.
struct Watch {
    /// The rules look at its steps (Settings, as its agent started).
    on: bool,
    /// Its checkout's trusted base, if it keeps a list.
    tcb: Option<tcb::Tcb>,
    /// What was said already: one warning per rule and file a session.
    /// It grows only with what is found, never with the work.
    told: HashSet<String>,
    /// What the agent made itself this session ([`shell::made`]): a path
    /// for each folder it made and file it wrote anew, outside what is its
    /// own already (its folders, scratch places, a folder it made), so it
    /// grows with the places it made, not with the files in them; at most
    /// [`MADE_MAX`].
    made: HashSet<String>,
    /// The changes not reviewed yet, while the project has a reviewer.
    work: review::Work,
    /// A review of this session runs: the next waits for it.
    reviewing: bool,
    /// The agent's turn is over: a review may start.
    resting: bool,
}

impl Default for Guard {
    fn default() -> Self {
        let home = std::env::var("HOME").unwrap_or_default();
        Guard { rules: rule::all(), watches: HashMap::new(), reviewers: review::cli(), scratch: rule::scratch(&home), home }
    }
}

/// How many paths [`Watch::made`] keeps at most: past it, what the agent
/// makes is not remembered (removing it is warned about, as anything else).
const MADE_MAX: usize = 4096;

/// What a look at one event found, for the hub to tell.
#[derive(Default)]
pub struct Seen {
    pub found: Vec<Finding>,
    /// A review is due: the reviewer and the changes.
    pub review: Option<(AgentChoice, String, bool)>,
}

impl Guard {
    /// Reviews are made by `reviewers` from now on (tests).
    #[cfg(test)]
    pub fn set_reviewers(&mut self, reviewers: Reviewers) {
        self.reviewers = reviewers;
    }

    /// Look at `event` of session `info` (in `project`, if any), before it
    /// is journaled. `models` is read when its agent starts.
    pub fn look(&mut self, info: &SessionInfo, project: Option<&Project>, event: &Event, models: &Models) -> Seen {
        let mut seen = Seen::default();
        // The dispatcher only looks and talks: nothing of it to watch.
        if info.role == Role::Dispatcher {
            return seen;
        }
        let watch = self.watches.entry(info.id).or_insert_with(|| Watch::new(info, models));
        let reviewer = project.and_then(|p| p.roles.guard.as_ref());
        match event {
            Event::Started { .. } => *watch = Watch { told: std::mem::take(&mut watch.told), made: std::mem::take(&mut watch.made), work: std::mem::take(&mut watch.work), reviewing: watch.reviewing, ..Watch::new(info, models) },
            Event::TurnStarted => watch.resting = false,
            Event::TurnFinished { .. } | Event::Exited { .. } => {
                watch.resting = true;
                if let Some(choice) = reviewer {
                    seen.review = watch.take_work().map(|(text, cut)| (choice.clone(), text, cut));
                }
            }
            _ => {}
        }
        let Some((call, tool)) = step(event) else { return seen };
        if reviewer.is_some() {
            match tool {
                Tool::Command { command, .. } => watch.work.command(command),
                Tool::Edit { files, .. } => files.iter().for_each(|f| watch.work.edit(f)),
                _ => {}
            }
        }
        if !watch.on {
            return seen;
        }
        let folders = project.map_or(&[][..], |p| p.folders.as_slice());
        let cwd = match tool {
            Tool::Command { cwd: Some(cwd), .. } if cwd.starts_with('/') => cwd.as_str(),
            _ => info.cwd.as_str(),
        };
        // What the step makes is the agent's before the step is looked at
        // (`mkdir x && … && rm -rf x`); the step has not run yet, so what
        // is there already was not made by it (one look at each name).
        let exists = |p: &str| std::path::Path::new(p).exists();
        let mut made = HashSet::new();
        for act in Act::of(tool) {
            match act {
                Act::Command { line } => shell::made(line, cwd, &self.home, &exists, &mut made),
                Act::Edit { file } if matches!(file.kind, ChangeKind::Add) || (file.kind == ChangeKind::Write && !exists(&file.path)) => {
                    made.insert(file.path.clone());
                }
                Act::Edit { .. } => {}
            }
        }
        // The session's own folder, not this step's: a later step may run elsewhere.
        let own = Scope { cwd: &info.cwd, folders, home: &self.home, tcb: None, scratch: &self.scratch, made: &watch.made };
        let made: Vec<String> = made.into_iter().filter(|p| !own.owns(p)).collect();
        for path in made {
            if watch.made.len() >= MADE_MAX {
                tracing::debug!(id = info.id, "guard: too much made to remember");
                break;
            }
            watch.made.insert(path);
        }
        let scope = Scope { cwd, folders, home: &self.home, tcb: watch.tcb.as_ref(), scratch: &self.scratch, made: &watch.made };
        let mut hits = Vec::new();
        for act in Act::of(tool) {
            for rule in &self.rules {
                rule.check(&act, &scope, &mut hits);
            }
        }
        for hit in hits {
            if watch.told.insert(hit.key()) {
                seen.found.push(hit.finding(Some(call)));
            }
        }
        seen
    }

    /// Session `id` is gone.
    pub fn forget(&mut self, id: u64) {
        self.watches.remove(&id);
    }

    /// Session `id`'s review is in: findings not told before, and whether
    /// another is due now (changes made meanwhile, the turn over).
    fn reviewed(&mut self, id: u64, findings: Vec<Finding>) -> (Vec<Finding>, Option<(String, bool)>) {
        let Some(watch) = self.watches.get_mut(&id) else { return (Vec::new(), None) };
        watch.reviewing = false;
        let new = findings.into_iter().filter(|f| watch.told.insert(format!("{}\u{0}{}\u{0}{:?}", f.rule, f.path.as_deref().unwrap_or(&f.title), f.line))).collect();
        let next = if watch.resting { watch.take_work() } else { None };
        (new, next)
    }
}

impl Watch {
    fn new(info: &SessionInfo, models: &Models) -> Watch {
        let on = !models().guard_off;
        // One look up the folders and one small file, as the agent starts.
        let tcb = if on { tcb::Tcb::find(&info.cwd) } else { None };
        Watch { on, tcb, told: HashSet::new(), made: HashSet::new(), work: review::Work::default(), reviewing: false, resting: false }
    }

    /// The changes to review now, unless a review runs or there are none.
    fn take_work(&mut self) -> Option<(String, bool)> {
        if self.reviewing || self.work.is_empty() {
            return None;
        }
        self.reviewing = true;
        let work = std::mem::take(&mut self.work);
        Some((work.text, work.cut))
    }
}

/// The tool call `event` starts, a subagent's too: its id and tool.
fn step(event: &Event) -> Option<(&str, &Tool)> {
    match event {
        Event::ToolStarted { id, tool } => Some((id, tool)),
        Event::Sub { event, .. } => step(event),
        _ => None,
    }
}

impl Hub {
    /// Tell what «Охрана» saw in session `id`'s event: each finding after
    /// the step, and to its dispatcher; start a review that is due.
    pub(super) fn guarded(&mut self, id: u64, seen: Seen) {
        self.tell_found(id, seen.found);
        if let Some((choice, text, cut)) = seen.review {
            self.start_review(id, choice, text, cut);
        }
    }

    /// A review of session `id` is in ([`Msg::Reviewed`]).
    pub fn on_reviewed(&mut self, id: u64, result: Result<Vec<Finding>, String>) {
        let findings = match result {
            Ok(found) => found,
            Err(why) => {
                tracing::warn!(id, %why, "«Охрана»: the review failed");
                vec![Finding { rule: "review.failed".into(), severity: Severity::Note, title: say::review_failed().into(), detail: why, path: None, line: None, excerpt: String::new(), call: None, by: By::Review }]
            }
        };
        let (new, next) = self.guard.reviewed(id, findings);
        self.tell_found(id, new);
        let choice = self.sessions.get(&id).and_then(|s| s.project.as_ref()).and_then(|p| p.roles.guard.clone());
        match (next, choice) {
            (Some((text, cut)), Some(choice)) => self.start_review(id, choice, text, cut),
            // The project lost its reviewer meanwhile: nothing runs.
            (Some(_), None) => {
                if let Some(w) = self.guard.watches.get_mut(&id) {
                    w.reviewing = false;
                }
            }
            _ => {}
        }
        self.tell_watchers();
    }

    fn tell_found(&mut self, id: u64, found: Vec<Finding>) {
        if found.is_empty() {
            return;
        }
        let Some(slot) = self.sessions.get_mut(&id) else { return };
        let task = slot.info.parent.map(|parent| (parent, super::updates::head(slot.info.id, &slot.info.title)));
        let mut lines = Vec::new();
        for finding in found {
            if finding.severity != Severity::Note {
                let at = finding.path.as_deref().map_or(String::new(), |p| format!(" ({})", short(p, &slot.info.cwd)));
                lines.push(format!("{} — {}{at}", say::guard(), finding.title));
            }
            slot.record(Item::Guard { finding });
        }
        if let Some((parent, head)) = task {
            if let Some(dispatcher) = self.sessions.get_mut(&parent).filter(|s| s.info.role == Role::Dispatcher) {
                for line in lines {
                    dispatcher.updates.warn(id, format!("{head}: {line}"));
                }
            }
        }
    }

    /// Ask session `id`'s reviewer `choice` about `changes` on a thread of
    /// its own; the answer comes back to the actor ([`Msg::Reviewed`]).
    fn start_review(&mut self, id: u64, mut choice: AgentChoice, changes: String, cut: bool) {
        let Some(slot) = self.sessions.get(&id) else { return };
        if choice.account.is_none() && choice.profile().is_none() {
            choice.account = self.side_account(&slot.info, choice.provider, &(self.models)());
        }
        let model = choice.model().or_else(|| nova_agent::roles::fast_model(choice.provider));
        if !self.side_available(id, "guard reviewer", (choice.provider, choice.account()), model) {
            if let Some(watch) = self.guard.watches.get_mut(&id) {
                watch.reviewing = false;
            }
            return;
        }
        let reviewer = (self.guard.reviewers)(&choice);
        let inbox: Sender<Msg> = self.inbox.clone();
        let spawned = std::thread::Builder::new().name("nova-agentd-guard".into()).spawn(move || {
            let mut result = reviewer.review(&changes);
            if let (true, Ok(found)) = (cut, result.as_mut()) {
                let kb = review::REVIEW_BYTES / 1024;
                found.push(Finding { rule: "review.cut".into(), severity: Severity::Note, title: say::review_cut(kb), detail: say::review_cut_why().into(), path: None, line: None, excerpt: String::new(), call: None, by: By::Review });
            }
            let _ = inbox.send(Msg::Reviewed(id, result));
        });
        if let Err(err) = spawned {
            self.on_reviewed(id, Err(say::review_no_thread(&err)));
        }
    }
}

/// `path` as said aloud: from the session's folder when inside it.
fn short<'a>(path: &'a str, cwd: &str) -> &'a str {
    path.strip_prefix(cwd.trim_end_matches('/')).and_then(|r| r.strip_prefix('/')).unwrap_or(path)
}

#[cfg(test)]
mod replay;
#[cfg(test)]
mod tests;
