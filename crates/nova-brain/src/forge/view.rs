// SPDX-License-Identifier: FSL-1.1-ALv2
// Copyright (c) 2026 Sergey Nemesh <snemesh@gmail.com>
//! The panes' side of the branch: what is shown of the shown session's
//! repository and pull request, what is being done, what failed, and the
//! commit message or pull request the agent was asked for.
//!
//! When it is read: never on a clock. The «Изменения» and «PR» panes ask
//! ([`BrainApp::want_forge`]) each time they are drawn, and a read starts
//! only when what is shown is not of the shown session, of its last turn
//! (`TurnFinished`), of the last «Обновить», of the last commit or push —
//! so a closed pane reads nothing and a hundred frames are one read. While
//! a pull request's checks run, the forge's own waiting process is the
//! clock ([`super::watch`]); its end reads once more. Each job runs on a
//! short thread of its own, one at a time; its answer comes through a
//! channel and wakes the window.

use super::author::{Author, AuthorForm, Scope};
use super::{appear::{self, Appear, Next}, ask, watch::Watch, Check, Fault, PrDraft, PrState, PullRequest, Repo, Tools};
use crate::words::forge as w;
use crate::BrainApp;
use std::path::PathBuf;
use std::sync::mpsc::{channel, Receiver, Sender};

/// What the pane is doing, or what failed and its button repeats.
#[derive(Debug, Clone, PartialEq, Eq)]
pub enum Op {
    Read,
    Commit,
    Publish,
    Push,
    /// Reading the log of the failed check of this name.
    Fix(String),
    /// Writing who commits, then committing ([`super::author`]).
    Author,
    Merge,
    Ready,
}

impl Op {
    /// What the pane says meanwhile.
    pub fn doing(&self) -> &'static str {
        match self {
            Op::Read => w::reading(),
            Op::Commit => w::committing(),
            Op::Publish => w::publishing(),
            Op::Push => w::pushing(),
            Op::Fix(_) => w::reading_log(),
            Op::Author => w::setting_author(),
            Op::Merge => w::merging(),
            Op::Ready => w::marking_ready(),
        }
    }
}

/// What the agent was asked to write.
#[derive(Debug, Clone, Copy, PartialEq, Eq)]
pub enum Asked {
    Commit,
    Pr,
    /// A review of the branch's changes ([`crate::changes::review`]).
    Review,
}

#[derive(Debug, Clone, PartialEq, Eq)]
struct Waiting {
    session: u64,
    what: Asked,
    /// The transcript's last seq when it was asked: its answer comes after.
    after: u64,
    /// What was asked, to know it if it comes back unsent.
    text: String,
}

/// What was read of a session's work tree.
#[derive(Debug, Clone, PartialEq)]
pub struct Shown {
    pub repo: Repo,
    /// The branch's pull request; why the forge did not answer.
    pub pr: Result<Option<PullRequest>, Fault>,
    /// The repository declares checks ([`super::ForgeProvider::expects_checks`]).
    pub expects_checks: bool,
}

/// A job for the worker.
#[derive(Debug, Clone)]
pub(super) enum Job {
    Read,
    Commit(String),
    Publish(PrDraft),
    Push(String),
    Log(Check),
    /// Who commits as git's config says, and as the forge's sign-in.
    Who,
    /// Write the author where chosen, then commit with the message, if any.
    SetAuthor(Author, Scope, Option<String>),
    /// Merge the pull request of this number.
    Merge(u64),
    /// Mark the draft pull request of this number ready for review.
    Ready(u64),
}

impl Job {
    fn op(&self) -> Op {
        match self {
            Job::Read => Op::Read,
            Job::Commit(_) => Op::Commit,
            Job::Publish(_) => Op::Publish,
            Job::Push(_) => Op::Push,
            Job::Log(c) => Op::Fix(c.name.clone()),
            Job::Who => Op::Read,
            Job::SetAuthor(..) => Op::Author,
            Job::Merge(_) => Op::Merge,
            Job::Ready(_) => Op::Ready,
        }
    }
}

enum Answer {
    /// A job ended: what it said when it worked, the work tree after it.
    Done { session: u64, job: Job, outcome: Result<Option<String>, Fault>, read: Option<Box<Result<Shown, Fault>>> },
    /// The log of a failed check, for the agent.
    Log { session: u64, check: Check, log: Result<String, Fault>, command: Option<String> },
    /// The wait for the checks of the pull request ended.
    Watched { session: u64, failed: Option<String> },
    /// Time to look again for the checks of a push ([`appear`]).
    Appear { session: u64 },
    /// Who commits, as known: git's config, the forge's sign-in.
    Who { session: u64, known: Author, signed_in: Option<Author> },
}

/// What a read was for: the session, the reasons to read again so far.
type Key = (u64, u64, u64);

pub struct Forge {
    shown: Option<(u64, Shown)>,
    /// What is being done now.
    pub busy: Option<Op>,
    /// What failed last, in words; its button repeats it.
    pub error: Option<(Op, String)>,
    /// What the last job did («Закоммичено 1a2b3c»).
    pub note: Option<String>,
    /// The «PR» pane's scroll from the top.
    pub scroll: f32,
    /// The author's form, open after a commit git refused for want of one.
    pub author: Option<AuthorForm>,
    pub(super) retry: Option<Job>,
    waiting: Option<Waiting>,
    /// Turns ended, «Обновить» pressed, jobs done: reasons to read and to
    /// wait for the checks again.
    epoch: u64,
    /// Reads asked by the end of a wait for the checks (no new wait).
    rereads: u64,
    asked: Option<Key>,
    watch: Option<Watch>,
    /// The epoch a wait was started in: one per epoch, so a `gh` that ends
    /// at once does not start the next one in a loop.
    watched: Option<(u64, u64)>,
    /// Checks of our own push not posted yet.
    appear: Option<Appear>,
    /// What goes by itself: the merge, the fixes ([`super::autopilot`]).
    pub autopilot: super::autopilot::Autopilot,
    tx: Sender<Answer>,
    rx: Receiver<Answer>,
    tools: Tools,
}

impl Default for Forge {
    fn default() -> Self {
        Self::over(Tools::standard())
    }
}

impl Forge {
    pub fn over(tools: Tools) -> Self {
        let (tx, rx) = channel();
        Forge { shown: None, busy: None, error: None, note: None, scroll: 0.0, author: None, retry: None, waiting: None, epoch: 0, rereads: 0, asked: None, watch: None, watched: None, appear: None, autopilot: Default::default(), tx, rx, tools }
    }

    /// What is shown of `session`'s work tree.
    pub fn shown(&self, session: Option<u64>) -> Option<&Shown> {
        self.shown.as_ref().filter(|(s, _)| Some(*s) == session).map(|(_, s)| s)
    }

    /// The forge's name («GitHub»).
    pub fn name(&self) -> &'static str {
        self.tools.forge.name()
    }

    /// The agent was asked to write `what` for `session` and its block is awaited.
    pub fn asked(&self, session: Option<u64>) -> Option<Asked> {
        self.waiting.as_ref().filter(|w| Some(w.session) == session).map(|w| w.what)
    }

    /// A wait for the checks runs.
    pub fn watching(&self) -> bool {
        self.watch.is_some()
    }

    /// The agent ended a turn: it may have committed, pushed or opened a PR.
    pub(crate) fn stale(&mut self) {
        self.epoch += 1;
    }

    fn key(&self, session: u64) -> Key {
        (session, self.epoch, self.rereads)
    }
}

impl BrainApp {
    /// A pane that shows the branch is drawn: read it if what is shown is
    /// old. Never waits.
    pub fn want_forge(&mut self) {
        let Some(id) = self.current else { return };
        if self.forge.shown.as_ref().is_some_and(|(s, _)| *s != id) {
            self.forge.shown = None;
            self.forge.watch = None;
            self.forge.appear = None;
            self.forge.error = None;
            self.forge.note = None;
            self.forge.author = None;
            self.forge.scroll = 0.0;
        }
        let key = self.forge.key(id);
        if self.forge.busy.is_none() && self.forge.asked != Some(key) {
            self.forge.asked = Some(key);
            self.forge_job(Job::Read);
        }
    }

    /// «Обновить».
    pub fn forge_refresh(&mut self) {
        self.forge.stale();
        self.want_forge();
    }

    /// The commit message the agent wrote, awaiting the user's button.
    pub fn commit_message(&self) -> Option<String> {
        self.asked_block(Asked::Commit, ask::COMMIT)
    }

    /// The pull request the agent wrote, awaiting the user's button.
    pub fn pr_text(&self) -> Option<ask::PrText> {
        ask::pr_text(&self.asked_block(Asked::Pr, ask::PR)?)
    }

    /// The latest block `lang` the shown session's agent wrote since it was
    /// asked for `what`.
    pub(crate) fn asked_block(&self, what: Asked, lang: &str) -> Option<String> {
        let w = self.forge.waiting.as_ref().filter(|w| Some(w.session) == self.current && w.what == what)?;
        ask::latest(&self.transcript, w.after, lang)
    }

    /// The agent's turn after it was asked for `what` has ended (answered,
    /// stopped or failed).
    pub(crate) fn asked_turn_ended(&self, what: Asked) -> bool {
        let Some(w) = self.forge.waiting.as_ref().filter(|w| Some(w.session) == self.current && w.what == what) else { return false };
        self.transcript.iter().rev().take_while(|e| e.seq > w.after).any(|e| matches!(e.item, crate::Item::Agent { event: crate::Event::TurnFinished { .. } }))
    }

    /// The answer the pane waited for is taken.
    pub(crate) fn forge_answered(&mut self) {
        self.forge.waiting = None;
    }

    /// «Влить»: merge the shown pull request.
    pub fn forge_merge(&mut self) {
        if let Some(pr) = self.forge.shown(self.current).and_then(|s| s.pr.as_ref().ok()?.clone()) {
            self.forge_job(Job::Merge(pr.number));
        }
    }

    /// «Готов к ревью»: the shown draft pull request is ready.
    pub fn forge_ready(&mut self) {
        if let Some(pr) = self.forge.shown(self.current).and_then(|s| s.pr.as_ref().ok()?.clone()) {
            self.forge_job(Job::Ready(pr.number));
        }
    }

    /// «Коммит»: commit with the agent's message if it wrote one; else ask
    /// it to.
    pub fn forge_commit(&mut self) {
        if let Some(message) = self.commit_message() {
            self.forge.waiting = None;
            return self.forge_job(Job::Commit(message));
        }
        self.ask_agent(Asked::Commit, ask::commit_request());
    }

    /// «Создать PR»: push and open the pull request the agent wrote; else
    /// ask it to write one.
    pub fn forge_publish(&mut self) {
        let Some(repo) = self.forge.shown(self.current).map(|s| s.repo.clone()) else { return };
        let base = repo.base.clone().unwrap_or_else(|| "main".into());
        if let Some(t) = self.pr_text() {
            self.forge.waiting = None;
            let branch = if repo.on_base() { t.branch.clone().unwrap_or_else(|| ask::branch_for(&t.title)) } else { repo.branch.clone() };
            return self.forge_job(Job::Publish(PrDraft { title: t.title, body: t.body, branch, base }));
        }
        self.ask_agent(Asked::Pr, ask::pr_request(&base, &repo.branch, repo.on_base()));
    }

    /// «Отправить»: push the commits the pull request does not have yet.
    pub fn forge_push(&mut self) {
        if let Some(branch) = self.forge.shown(self.current).map(|s| s.repo.branch.clone()) {
            self.forge_job(Job::Push(branch));
        }
    }

    /// «Починить»: give the agent the failed check's log and ask it to fix it.
    pub fn forge_fix(&mut self, name: &str) {
        let check = self.forge.shown(self.current).and_then(|s| s.pr.as_ref().ok()?.as_ref()?.checks.iter().find(|c| c.name == name).cloned());
        if let Some(check) = check {
            self.forge_job(Job::Log(check));
        }
    }

    /// The draft's «Отмена»: the agent's block is not used.
    pub fn forge_cancel(&mut self) {
        self.forge.waiting = None;
    }

    /// «Повторить» what failed.
    pub fn forge_retry(&mut self) {
        if let Some(job) = self.forge.retry.take() {
            self.forge.error = None;
            self.forge_job(job);
        }
    }

    /// `text` did not reach the service: if it was the pane's request, the
    /// pane stops waiting for its answer and says so. True when it was.
    pub(crate) fn forge_unsent(&mut self, text: &str) -> bool {
        let ours = self.forge.waiting.as_ref().is_some_and(|w| w.text == text);
        if ours {
            self.forge.waiting = None;
            self.forge.note = Some(w::ask_unsent().into());
        }
        ours
    }

    /// Ask the session's agent for `what`, in its transcript.
    pub(crate) fn ask_agent(&mut self, what: Asked, text: String) {
        let Some(id) = self.current else { return };
        if self.working() {
            self.forge.note = Some(w::agent_busy().into());
            return;
        }
        let after = self.transcript.last().map_or(0, |e| e.seq);
        self.forge.waiting = Some(Waiting { session: id, what, after, text: text.clone() });
        self.forge.error = None;
        // What the last job did is old news once a new one is asked for.
        self.forge.note = None;
        self.scroll.stick = true;
        self.say_plain(id, text);
    }

    /// Run `job` for the shown session on a thread of its own.
    pub(super) fn forge_job(&mut self, job: Job) {
        let (Some(id), Some(cwd)) = (self.current, self.current_info().map(|s| PathBuf::from(&s.cwd))) else { return };
        // A host's branch: its agent commits and pushes there ([`super::git`]).
        if self.forge.busy.is_some() || cwd.to_str().and_then(crate::remote::of).is_some() {
            return;
        }
        let (tools, tx, wake) = (self.forge.tools.clone(), self.forge.tx.clone(), self.wake.clone());
        self.forge.busy = Some(job.op());
        if !matches!(job, Job::Read) {
            self.forge.note = None;
        }
        let spawned = nova_jobs::spawn("nova-brain-forge", wake, move || {
            let _ = tx.send(run(&tools, &cwd, id, job));
        });
        if let Err(err) = spawned {
            tracing::error!(%err, "forge: cannot start a job");
            self.forge.busy = None;
        }
    }

    /// Take the jobs' answers in; true when something changed.
    pub(crate) fn take_forge(&mut self) -> bool {
        let mut changed = false;
        while let Ok(answer) = self.forge.rx.try_recv() {
            changed = true;
            match answer {
                Answer::Done { session, job, outcome, read } => {
                    self.forge.busy = None;
                    let read_only = matches!(job, Job::Read);
                    match outcome {
                        Ok(note) => {
                            if note.is_some() {
                                self.forge.note = note;
                            }
                            if !read_only {
                                // Committed or pushed: new checks, a new wait.
                                self.forge.stale();
                                self.forge.asked = Some(self.forge.key(session));
                            }
                            if matches!(job, Job::Publish(_) | Job::Push(_)) {
                                self.forge.appear = Some(Appear::after_push(session));
                            }
                        }
                        Err(f) => {
                            self.forge.error = Some((job.op(), f.to_string()));
                            self.forge.retry = Some(job);
                        }
                    }
                    match read.map(|r| *r) {
                        Some(Ok(shown)) if Some(session) == self.current => {
                            self.forge.shown = Some((session, shown));
                            self.forge_wait_checks(session);
                            self.forge_wait_appear(session);
                            self.autopilot_step(session);
                        }
                        Some(Err(f)) if Some(session) == self.current && read_only => {
                            self.forge.shown = None;
                            if f != Fault::NotHere {
                                self.forge.error = Some((Op::Read, f.to_string()));
                                self.forge.retry = Some(Job::Read);
                            }
                        }
                        _ => {}
                    }
                }
                Answer::Log { session, check, log, command } => {
                    self.forge.busy = None;
                    if Some(session) != self.current {
                        continue;
                    }
                    let text = match log {
                        Ok(log) => ask::fix_request(&check.name, &check.link, &log, command.as_deref()),
                        Err(f) => ask::fix_without_log(&check.name, &check.link, &f.to_string()),
                    };
                    self.scroll.stick = true;
                    self.say_plain(session, text);
                    self.forge.note = Some(w::log_given(&check.name));
                }
                Answer::Who { session, known, signed_in } => {
                    self.forge.busy = None;
                    if Some(session) == self.current {
                        self.author_known(known, signed_in);
                    }
                }
                Answer::Watched { session, failed } => {
                    if self.forge.watch.as_ref().is_some_and(|w| w.of.0 == session) {
                        self.forge.watch = None;
                    }
                    if Some(session) != self.current {
                        continue;
                    }
                    if let Some(why) = failed {
                        tracing::info!(%why, "forge: the wait for the checks failed");
                        self.forge.note = Some(w::checks_not_waited(&why));
                    }
                    self.forge.rereads += 1;
                }
                // The next draw of an open pane reads; a closed one does not.
                // A wait for the checks may have run on the commit before in this epoch:
                // the pushed commit's checks get one of their own.
                Answer::Appear { session } if Some(session) == self.current && self.forge.appear.as_ref().is_some_and(|a| a.session == session) => {
                    self.forge.rereads += 1;
                    self.forge.watched = None;
                }
                Answer::Appear { .. } => {}
            }
        }
        changed
    }

    /// Our push's checks are not on the pull request yet: look again later
    /// ([`appear`]), until they come or the tries end.
    fn forge_wait_appear(&mut self, session: u64) {
        let Some(mut a) = self.forge.appear.clone().filter(|a| a.session == session) else { return };
        let Some((_, shown)) = &self.forge.shown else { return };
        // The read right after the push says which commit went.
        let ours = a.commit.get_or_insert_with(|| shown.repo.commit.clone()).clone();
        let came = match &shown.pr {
            Ok(Some(pr)) => appear::came(pr, &ours),
            // No pull request (yet) or the forge did not answer: nothing to wait on.
            _ => return self.forge.appear = None,
        };
        match a.next(came, shown.expects_checks) {
            Next::After(delay) => {
                self.forge.appear = Some(a);
                self.forge.note = Some(appear::waiting().into());
                // The commit before's checks are not ours: not shown, no «Починить» for them.
                if let Some((_, Shown { pr: Ok(Some(pr)), .. })) = &mut self.forge.shown {
                    if !pr.commit.is_empty() && !ours.is_empty() && pr.commit != ours {
                        pr.checks.clear();
                    }
                }
                let (tx, wake) = (self.forge.tx.clone(), self.wake.clone());
                if let Err(err) = appear::later(delay, move || {
                    let _ = tx.send(Answer::Appear { session });
                    wake();
                }) {
                    tracing::warn!(%err, "forge: cannot wait for the checks to appear");
                    self.forge.appear = None;
                }
            }
            Next::Done => {
                self.forge.appear = None;
                if self.forge.note.as_deref() == Some(appear::waiting()) {
                    self.forge.note = None;
                }
            }
            Next::GaveUp => {
                self.forge.appear = None;
                self.forge.note = Some(appear::not_yet().into());
            }
        }
    }

    /// Checks run on the shown pull request: wait for their end, once per
    /// epoch, with the forge's own waiting process.
    fn forge_wait_checks(&mut self, session: u64) {
        let epoch = self.forge.epoch;
        let Some((_, shown)) = &self.forge.shown else { return };
        let Ok(Some(pr)) = &shown.pr else { return };
        let open = matches!(pr.state, PrState::Open | PrState::Draft);
        if !open || !pr.pending() || self.forge.watched == Some((session, epoch)) || self.forge.watch.is_some() {
            return;
        }
        let Some(command) = self.forge.tools.forge.watch(&shown.repo.root, pr.number) else { return };
        self.forge.watched = Some((session, epoch));
        let (tx, wake) = (self.forge.tx.clone(), self.wake.clone());
        match Watch::start((session, pr.number), command, move |failed| {
            let _ = tx.send(Answer::Watched { session, failed });
            wake();
        }) {
            Ok(w) => self.forge.watch = Some(w),
            Err(err) => tracing::warn!(%err, "forge: cannot wait for the checks"),
        }
    }
}

/// Do `job` in `cwd`, then read the work tree again.
fn run(tools: &Tools, cwd: &std::path::Path, session: u64, job: Job) -> Answer {
    let root = match tools.vcs.repo(cwd) {
        Ok(r) => r,
        Err(f) => return Answer::Done { session, job, outcome: Err(f.clone()), read: Some(Box::new(Err(f))) },
    };
    let outcome = match &job {
        Job::Read => Ok(None),
        Job::Commit(message) => tools.vcs.commit(&root.root, message).map(|id| Some(w::committed(&id))),
        Job::Push(branch) => tools.vcs.push(&root.root, branch).map(|()| Some(w::pushed().to_string())),
        Job::Publish(d) => publish(tools, &root, d),
        Job::Log(check) => {
            let log = tools.forge.failed_log(&root.root, check);
            return Answer::Log { session, check: check.clone(), log, command: tools.forge.log_command(check) };
        }
        Job::Who => return Answer::Who { session, known: tools.vcs.author(&root.root), signed_in: tools.forge.who(&root.root) },
        Job::SetAuthor(author, scope, message) => super::author::set_and_commit(tools.vcs.as_ref(), &root.root, author, *scope, message.as_deref()),
        Job::Merge(n) => tools.forge.merge(&root.root, *n).map(|()| Some(w::merged_now(*n))),
        Job::Ready(n) => tools.forge.ready(&root.root, *n).map(|()| Some(w::ready_now().into())),
    };
    Answer::Done { session, job, outcome, read: Some(Box::new(read(tools, cwd))) }
}

/// The branch (made first on the base), pushed, and its pull request
/// opened unless there is one. Each step is safe to repeat: «Повторить»
/// after a push without the network goes on from where it stopped.
fn publish(tools: &Tools, repo: &Repo, d: &PrDraft) -> Result<Option<String>, Fault> {
    if repo.branch != d.branch {
        tools.vcs.branch(&repo.root, &d.branch)?;
    }
    tools.vcs.push(&repo.root, &d.branch)?;
    if tools.forge.find(&repo.root, &d.branch)?.is_none() {
        tools.forge.create(&repo.root, d)?;
    }
    Ok(Some(w::pr_opened().into()))
}

fn read(tools: &Tools, cwd: &std::path::Path) -> Result<Shown, Fault> {
    let repo = tools.vcs.repo(cwd)?;
    let pr = if repo.remote && !repo.detached { tools.forge.find(&repo.root, &repo.branch) } else { Ok(None) };
    let expects_checks = matches!(pr, Ok(Some(_))) && tools.forge.expects_checks(&repo.root);
    Ok(Shown { repo, pr, expects_checks })
}

#[cfg(test)]
mod tests {
    use super::super::{Bucket, ForgeProvider, Vcs};
    use super::*;
    use crate::{Autonomy, Entry, Event, Item, NewChat, Provider, Role, SessionInfo, State};
    use std::path::Path;
    use std::sync::{Arc, Mutex};
    use std::time::{Duration, Instant};

    /// What the fakes were asked, in order, and what they answer.
    #[derive(Default)]
    struct World {
        calls: Vec<String>,
        repo: Repo,
        pr: Option<PullRequest>,
        offline: bool,
        expects: bool,
    }

    #[derive(Clone, Default)]
    struct Fake(Arc<Mutex<World>>);

    impl Fake {
        fn calls(&self) -> Vec<String> {
            self.0.lock().unwrap().calls.clone()
        }
        fn log(&self, call: String) {
            self.0.lock().unwrap().calls.push(call);
        }
    }

    impl Vcs for Fake {
        fn repo(&self, _: &Path) -> Result<Repo, Fault> {
            Ok(self.0.lock().unwrap().repo.clone())
        }
        fn commit(&self, _: &Path, message: &str) -> Result<String, Fault> {
            self.log(format!("commit {message}"));
            self.0.lock().unwrap().repo.dirty = 0;
            Ok("1a2b3c".into())
        }
        fn branch(&self, _: &Path, name: &str) -> Result<(), Fault> {
            self.log(format!("branch {name}"));
            self.0.lock().unwrap().repo.branch = name.into();
            Ok(())
        }
        fn push(&self, _: &Path, branch: &str) -> Result<(), Fault> {
            self.log(format!("push {branch}"));
            if self.0.lock().unwrap().offline {
                return Err(Fault::Offline("Could not resolve host: github.com".into()));
            }
            Ok(())
        }
    }

    impl ForgeProvider for Fake {
        fn name(&self) -> &'static str {
            "Fake"
        }
        fn find(&self, _: &Path, branch: &str) -> Result<Option<PullRequest>, Fault> {
            self.log(format!("find {branch}"));
            Ok(self.0.lock().unwrap().pr.clone())
        }
        fn create(&self, _: &Path, d: &PrDraft) -> Result<(), Fault> {
            self.log(format!("create {} {}→{}", d.title, d.branch, d.base));
            let mut w = self.0.lock().unwrap();
            w.pr = Some(PullRequest { number: 9, title: d.title.clone(), head: d.branch.clone(), base: d.base.clone(), ..PullRequest::default() });
            Ok(())
        }
        fn failed_log(&self, _: &Path, check: &Check) -> Result<String, Fault> {
            self.log(format!("log {}", check.name));
            Ok("error[E0425]: cannot find value `x`".into())
        }
        fn log_command(&self, _: &Check) -> Option<String> {
            Some("gh run view 1 --log-failed".into())
        }
        fn watch(&self, _: &Path, number: u64) -> Option<std::process::Command> {
            self.log(format!("watch {number}"));
            Some(std::process::Command::new("true"))
        }
        fn expects_checks(&self, _: &Path) -> bool {
            self.0.lock().unwrap().expects
        }
    }

    fn app(fake: &Fake) -> BrainApp {
        let chat = NewChat { provider: Provider::CLAUDE, model: None, autonomy: Autonomy::Ask, cwd: "/".into(), profile: None };
        let mut a = BrainApp::new("/nonexistent/nova-brain-forge.sock".into(), chat, Arc::new(|| {}));
        a.forge = Forge::over(Tools { vcs: Arc::new(fake.clone()), forge: Arc::new(fake.clone()) });
        a.sessions.push(SessionInfo { goal: None, talk: false, remote: None, account: None, id: 4, provider: Provider::CLAUDE, cwd: "/p".into(), model: None, autonomy: Autonomy::Ask, effort: None, profile: None, title: String::new(), state: State::Idle, agent_session: None, created: 0, updated: 0, plan: None, role: Role::Chat, parent: None, voice_of: None, project: None, rest: false, repeat: None, queued: Vec::new(), queue_held: false, judging: 0, snoozed: None, person_at: None, resume_at: None, legs: Vec::new(), handing: None, compaction: None, past_only: false, user_desk: None, asks: None, autopilot: false });
        a.current = Some(4);
        a
    }

    /// Take answers in until no job runs and no wait for the checks is left.
    fn settle(a: &mut BrainApp) {
        // A job of the fakes ends at once; a loaded machine may take seconds to
        // start its thread (or `true` for the wait).
        let until = Instant::now() + Duration::from_secs(30);
        while (a.forge.busy.is_some() || a.forge.watching()) && Instant::now() < until {
            a.take_forge();
            std::thread::sleep(Duration::from_millis(2));
        }
        a.take_forge();
    }

    fn agent_says(a: &mut BrainApp, text: &str) {
        let seq = a.transcript.last().map_or(0, |e| e.seq) + 1;
        a.transcript.push(Entry { seq, at: 0, item: Item::Agent { event: Event::Text { id: format!("m{seq}"), delta: text.into() } } });
    }

    fn repo(branch: &str) -> Repo {
        Repo { root: "/p".into(), branch: branch.into(), base: Some("main".into()), dirty: 2, remote: true, ..Repo::default() }
    }

    #[test]
    fn reads_come_with_a_pane_a_turn_and_a_button_and_not_by_themselves() {
        let fake = Fake::default();
        fake.0.lock().unwrap().repo = repo("sn/x");
        let mut a = app(&fake);
        a.want_forge();
        settle(&mut a);
        assert_eq!(fake.calls(), ["find sn/x"]);
        assert_eq!(a.forge.shown(Some(4)).map(|s| s.repo.branch.as_str()), Some("sn/x"));
        for _ in 0..100 {
            a.want_forge();
        }
        settle(&mut a);
        assert_eq!(fake.calls().len(), 1, "a hundred frames are no read");
        a.forge.stale();
        a.want_forge();
        settle(&mut a);
        assert_eq!(fake.calls().len(), 2, "a turn's end reads again");
        a.forge_refresh();
        settle(&mut a);
        assert_eq!(fake.calls().len(), 3, "and «Обновить»");
        assert!(a.forge.shown(Some(5)).is_none(), "another session's is not shown");
    }

    #[test]
    fn the_agent_writes_the_message_and_the_button_commits() {
        let fake = Fake::default();
        fake.0.lock().unwrap().repo = repo("sn/x");
        let mut a = app(&fake);
        a.want_forge();
        settle(&mut a);
        a.forge_commit();
        assert_eq!(a.forge.asked(Some(4)), Some(Asked::Commit), "asked the agent, committed nothing");
        assert!(a.commit_message().is_none());
        agent_says(&mut a, "Вот:\n```nova-commit\nPane: commit and PR\n```");
        assert_eq!(a.commit_message().as_deref(), Some("Pane: commit and PR"));
        agent_says(&mut a, "Короче:\n```nova-commit\nCommit button\n```");
        assert_eq!(a.commit_message().as_deref(), Some("Commit button"), "a rewrite replaces it");
        a.forge_commit();
        settle(&mut a);
        assert!(fake.calls().contains(&"commit Commit button".to_string()));
        assert_eq!(a.forge.note.as_deref(), Some("Закоммичено: 1a2b3c"));
        assert_eq!(a.forge.asked(Some(4)), None);
        assert_eq!(a.forge.shown(Some(4)).unwrap().repo.dirty, 0, "read again after it");
    }

    #[test]
    fn a_pr_from_the_base_gets_a_branch_and_a_push_without_the_network_is_tried_again() {
        let fake = Fake::default();
        {
            let mut w = fake.0.lock().unwrap();
            w.repo = repo("main");
            w.offline = true;
        }
        let mut a = app(&fake);
        a.want_forge();
        settle(&mut a);
        a.forge_publish();
        assert_eq!(a.forge.asked(Some(4)), Some(Asked::Pr));
        agent_says(&mut a, "```nova-pr\nbranch: sn/forge\nКоммит и PR\n\nКнопки над diff.\n```");
        a.forge_publish();
        settle(&mut a);
        let (op, why) = a.forge.error.clone().expect("offline");
        assert_eq!(op, Op::Publish);
        assert!(why.starts_with("Нет связи"), "{why}");
        fake.0.lock().unwrap().offline = false;
        a.forge_retry();
        settle(&mut a);
        let calls = fake.calls();
        assert_eq!(calls.iter().filter(|c| c.starts_with("branch")).count(), 1, "the branch is made once: {calls:?}");
        assert!(calls.contains(&"create Коммит и PR sn/forge→main".to_string()), "{calls:?}");
        assert_eq!(a.forge.error, None);
        let pr = a.forge.shown(Some(4)).unwrap().pr.clone().unwrap().unwrap();
        assert_eq!(pr.number, 9);
    }

    #[test]
    fn a_failed_check_s_log_goes_to_the_agent_and_pending_checks_are_waited_for_once() {
        let fake = Fake::default();
        {
            let mut w = fake.0.lock().unwrap();
            w.repo = repo("sn/x");
            w.pr = Some(PullRequest {
                number: 7,
                checks: vec![Check { name: "clippy".into(), bucket: Bucket::Fail, ..Check::default() }, Check { name: "test".into(), bucket: Bucket::Pending, ..Check::default() }],
                ..PullRequest::default()
            });
        }
        let mut a = app(&fake);
        a.want_forge();
        settle(&mut a);
        a.want_forge();
        settle(&mut a);
        let calls = fake.calls();
        assert_eq!(calls.iter().filter(|c| *c == "watch 7").count(), 1, "one wait per epoch: {calls:?}");
        assert_eq!(calls.iter().filter(|c| c.starts_with("find")).count(), 2, "its end read once more: {calls:?}");
        a.forge_fix("clippy");
        settle(&mut a);
        assert!(fake.calls().contains(&"log clippy".to_string()));
        assert_eq!(a.forge.note.as_deref(), Some("Агенту отдан журнал «clippy»"));
    }

    #[test]
    fn checks_github_has_yet_to_post_after_our_push_are_looked_for_again() {
        let fake = Fake::default();
        {
            let mut w = fake.0.lock().unwrap();
            w.repo = repo("sn/x");
            w.repo.dirty = 0;
            w.expects = true;
        }
        let mut a = app(&fake);
        a.want_forge();
        settle(&mut a);
        assert_eq!(a.forge.appear, None, "no push of ours: nothing to look for");
        a.forge_publish();
        agent_says(&mut a, "```nova-pr\nКоммит и PR\n\nКнопки.\n```");
        a.forge_publish();
        settle(&mut a);
        assert_eq!(a.forge.appear, Some(Appear { session: 4, tries: 1, commit: Some(String::new()) }), "read with no checks yet: the first try waits");
        assert_eq!(a.forge.note.as_deref(), Some(appear::waiting()));
        let finds = |f: &Fake| f.calls().iter().filter(|c| c.starts_with("find")).count();
        let before = finds(&fake);
        // The try's time came while the pane was closed: no read.
        a.forge.tx.send(Answer::Appear { session: 4 }).unwrap();
        a.take_forge();
        assert_eq!(finds(&fake), before);
        // GitHub posted the check meanwhile; the pane is drawn again.
        fake.0.lock().unwrap().pr.as_mut().unwrap().checks = vec![Check { name: "test".into(), bucket: Bucket::Pending, ..Check::default() }];
        a.want_forge();
        settle(&mut a);
        assert_eq!((a.forge.appear.as_ref(), a.forge.note.as_deref()), (None, None), "they came: no more «Жду…»");
        assert!(fake.calls().contains(&"watch 9".to_string()), "the usual wait takes over: {:?}", fake.calls());
    }

    #[test]
    fn checks_of_the_commit_before_are_not_the_pushed_one_s() {
        let fake = Fake::default();
        {
            let mut w = fake.0.lock().unwrap();
            w.repo = Repo { commit: "new".into(), unpushed: Some(1), ..repo("sn/x") };
            // GitHub still has the pull request at the commit before, its CI passed.
            w.pr = Some(PullRequest { number: 5, commit: "old".into(), checks: vec![Check { name: "test".into(), bucket: Bucket::Pass, ..Check::default() }], ..PullRequest::default() });
            w.expects = true;
        }
        let mut a = app(&fake);
        a.want_forge();
        settle(&mut a);
        a.forge_push();
        settle(&mut a);
        assert_eq!(a.forge.appear.as_ref().map(|x| (x.tries, x.commit.as_deref())), Some((1, Some("new"))), "the old commit's pass is no news of ours");
        assert!(a.forge.shown(Some(4)).unwrap().pr.as_ref().unwrap().as_ref().unwrap().checks.is_empty(), "nor shown");
        a.forge.watched = Some((4, a.forge.epoch));
        {
            let mut w = fake.0.lock().unwrap();
            let pr = w.pr.as_mut().unwrap();
            pr.commit = "new".into();
            pr.checks[0].bucket = Bucket::Pending;
        }
        a.forge.tx.send(Answer::Appear { session: 4 }).unwrap();
        a.take_forge();
        a.want_forge();
        settle(&mut a);
        assert_eq!(a.forge.appear, None);
        assert!(fake.calls().contains(&"watch 5".to_string()), "{:?}", fake.calls());
    }

    #[test]
    fn checks_that_never_come_end_the_tries_with_words() {
        let fake = Fake::default();
        {
            let mut w = fake.0.lock().unwrap();
            w.repo = repo("sn/x");
            w.pr = Some(PullRequest { number: 3, ..PullRequest::default() });
            w.expects = true;
        }
        let mut a = app(&fake);
        a.want_forge();
        settle(&mut a);
        a.forge.appear = Some(Appear { tries: appear::TRIES.len(), ..Appear::after_push(4) });
        a.forge_refresh();
        settle(&mut a);
        assert_eq!((a.forge.appear, a.forge.note.as_deref()), (None, Some(appear::not_yet())));
        fake.0.lock().unwrap().expects = false;
        a.forge.appear = Some(Appear::after_push(4));
        a.forge_refresh();
        settle(&mut a);
        assert_eq!(a.forge.appear, None, "a repository without checks waits for none");
    }

    #[test]
    fn a_request_that_did_not_reach_the_service_is_not_awaited() {
        let fake = Fake::default();
        fake.0.lock().unwrap().repo = repo("sn/x");
        let mut a = app(&fake);
        a.want_forge();
        settle(&mut a);
        a.forge_commit();
        assert!(!a.forge_unsent("другое сообщение"), "the user's own message goes back to the draft");
        assert!(a.forge_unsent(&ask::commit_request()));
        assert_eq!(a.forge.asked(Some(4)), None);
        assert!(a.forge.note.as_ref().is_some_and(|n| n.contains("не дошла")));
    }

    #[test]
    fn a_busy_agent_is_not_asked() {
        let fake = Fake::default();
        fake.0.lock().unwrap().repo = repo("sn/x");
        let mut a = app(&fake);
        a.sessions[0].state = State::Working;
        a.want_forge();
        settle(&mut a);
        a.forge_commit();
        assert_eq!(a.forge.asked(Some(4)), None);
        assert!(a.forge.note.as_ref().is_some_and(|w| w.contains("занят")));
    }
}
