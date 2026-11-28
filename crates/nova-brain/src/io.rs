// SPDX-License-Identifier: FSL-1.1-ALv2
// Copyright (c) 2026 Sergey Nemesh <snemesh@gmail.com>
//! Talking to nova-agentd on a thread of its own: the window's event loop
//! draws and takes input, and must never wait for the service.
//!
//! The worker owns the connection. It remembers which session the window
//! shows, so after a lost connection (the service restarted, or the window
//! fell behind and was cut off) it attaches again by itself and asks only
//! for what the window does not have yet. What the window is to keep comes
//! with the new connection's entries ([`Res::Connected`]), so no entry of
//! the new connection can be taken in before the transcript is trimmed.
//! A service that has fewer entries than the window (its journal lost its
//! end) is asked for the whole journal again, on a fresh connection.

use crate::project::{Ask, Reply};
use crate::NewChat;
use nova_agent::{
    client::Client,
    wire::{Entry, Message, Request, SessionInfo},
    Autonomy, Decision, Provider, Waker,
};
mod folder;
mod tidy;

use std::{
    collections::VecDeque,
    io,
    path::PathBuf,
    sync::{
        atomic::{AtomicU64, Ordering},
        mpsc::{self, Receiver, SendError, Sender},
        Arc,
    },
};
use nova_jobs::Job;

/// How long the worker waits for a lost service to come back before it
/// says so ([`crate::words::chat::service_off`]) and takes the next request.
/// - Why: a restart (`scripts/nova-agentd restart`) takes a few seconds,
///   and the wait is an inotify sleep that ends as the socket appears; the
///   worker is one thread, and a message sent meanwhile must fail where the
///   user sees it rather than wait unseen.
/// - What it cuts: nothing for good. The followed list comes back whole
///   when the service listens again, however late, and the window asks to
///   reconnect then (`crate::listing`, #1140).
/// - Who sees it: the user, as the red line until the service is back.
const COME_BACK: std::time::Duration = std::time::Duration::from_secs(30);

pub(crate) enum Req {
    List,
    /// The connection was lost: wait for the service to take connections
    /// again (at most [`COME_BACK`], then the list's return asks again),
    /// then attach again and list.
    Reconnect,
    /// Create a session, show it and send its first message (with the
    /// files at `attachments`).
    /// `effort`: the chat's own, set before its first message.
    /// `project`: the chat joins it before its first message;
    /// `isolate`: in a worktree of its own from that base.
    /// `repeat`: it repeats from its first message, a task of `parent`.
    Start(Box<Start>),
    /// A new chat that continues the CLI's own session `past`, shown.
    Resume { past: nova_agent::history::Past, autonomy: Autonomy },
    /// Remove the worktree a closed session left.
    RemoveWorktree { path: String },
    /// Session `id`'s own effort (`None`: Settings').
    Effort { id: u64, effort: Option<String> },
    /// Show session `id` (detaching from the one shown before).
    Attach { id: u64 },
    /// `aside`: a side answer brought back with it ([`crate::aside`]).
    /// `follow`: what it does while the agent works ([`crate::queue`]).
    /// `look`: the chat's folder, looked at first: gone, the message comes
    /// back to the draft ([`crate::gone`]).
    Say {
        id: u64,
        text: String,
        attachments: Vec<String>,
        follow: nova_agent::follow::Follow,
        aside: Option<nova_agent::aside::Carried>,
        look: Option<String>,
    },
    /// A phrase said in «Разговор», with the composer's files it took
    /// (`talk/field.rs`): as [`Req::Say`], but undelivered it comes
    /// back as [`Res::PhraseUnsent`], never into the draft (`look`: as
    /// [`Req::Say`]'s).
    Phrase { id: u64, text: String, attachments: Vec<String>, follow: nova_agent::follow::Follow, look: Option<String> },
    /// Whether chat `id`'s folder `cwd` is there ([`crate::gone`]).
    Look { id: u64, cwd: String },
    /// Chat `id` works in `cwd` from now on (`remake`: its own, made again).
    Relocate { id: u64, cwd: String, remake: bool },
    Answer { id: u64, approval: String, decision: Decision },
    /// The user answered a server's question aloud ([`crate::talk`]'s `consent`).
    AnswerSaid { id: u64, approval: String, decision: Decision, heard: String },
    /// What task `id` asks in words, for the voice to read ([`crate::voiced_tasks`]).
    Asked { id: u64 },
    /// Answers to a question with options, one per question.
    Reply { id: u64, approval: String, answers: Vec<String> },
    Interrupt { id: u64 },
    /// This window talks with session `id` by voice (`on`), its microphone
    /// `paused`: the service sends it quick phrases ([`Res::Connected`]'s
    /// pushes, `talk/quick.rs`); said again on a new connection.
    Talk { id: u64, on: bool, paused: bool },
    /// The quick phrase of `turn` was said.
    QuickSaid { id: u64, turn: u64, text: String },
    /// The user did not hear `text` of the answer of `id` (`talk/unheard.rs`).
    Unheard { id: u64, text: String, cut: bool, rest: bool },
    /// Archive `id` with its tree; `with_work`: the user said so on the card.
    Close { id: u64, with_work: bool },
    /// The session's model (empty: the CLI's default) or autonomy, from
    /// the agent's next start.
    Configure { id: u64, model: Option<String>, autonomy: Option<Autonomy> },
    /// The user's dispatcher, made on first use on `provider`; `autonomy`:
    /// that of the tasks it starts.
    Dispatcher { provider: Provider, autonomy: Autonomy },
    /// Chat `of`'s voice companion, made on first use ([`crate::talk::target`]).
    Companion { of: u64 },
    /// The project page's ([`crate::project`]).
    Project(Box<Ask>),
    /// Project `.0`'s dispatcher, made on first use on its role's agent.
    ProjectDispatcher(String),
    /// Find the dispatcher for a status request and return its project with the result.
    ProjectStatusDispatcher(String),
    /// Session `id`'s brief, for «Задачи» ([`crate::tasks`]).
    Brief { id: u64 },
    /// The closed sessions, for «Задачи»'s archive.
    Archive,
    /// Project `.0`'s finished sessions.
    Finished { project: String, scan: u64 },
    ArchiveFinished { project: String, scan: u64, sessions: Vec<nova_agent::finished::Done> },
    /// A read-only subtask of chat `parent` doing `task` (a review, «Можно
    /// закрывать?»), on agent and model `on` (`None`: the parent's).
    Review { parent: u64, task: String, on: Option<(Provider, String)> },
    /// «Проверить и закрыть» of chat `.0` ([`crate::tidy`]).
    CloseCheck(u64),
    /// The open sessions whose conversation has `text`, for the search.
    /// One waiting is replaced by a newer one: typing asks once per letter.
    Find { text: String },
    /// A request answered with `Ok` whose news comes as entries (stopping
    /// a job, a rewind); an error is shown.
    Plain(Request),
}

/// A new chat to start ([`Req::Start`]): made, put in its project, given
/// its effort and worktree, then told its first message and its repeat.
pub(crate) struct Start {
    pub exact: bool,
    pub chat: NewChat,
    pub effort: Option<String>,
    /// The login chosen for it (`BrainApp::new_login`).
    pub login: Option<Option<u32>>,
    pub project: Option<String>,
    pub text: String,
    pub attachments: Vec<String>,
    pub isolate: Option<nova_agent::wire::Base>,
    pub repeat: Option<nova_agent::repeat::Repeat>,
    pub parent: Option<u64>,
}

pub(crate) enum Res {
    /// The sessions and the limits of each account.
    Sessions(Vec<SessionInfo>, Vec<nova_agent::wire::AccountLimits>),
    Created(u64),
    /// The dispatcher's id.
    Dispatcher(u64),
    /// Chat `.0`'s voice companion `.1`.
    Companion(u64, u64),
    /// The service kept `id`'s tree: work in it ([`crate::archive_work`]).
    AtWork { id: u64, going: usize, working: Vec<nova_agent::at_work::Working> },
    /// The voice's dispatcher (`companion_of: None`) or chat's companion
    /// was not made, and why: the conversation waiting for it ends.
    NotMade { companion_of: Option<u64>, why: String },
    /// The journal of `id` up to `last_seq` is on its way; `pending`
    /// approvals still wait for an answer.
    Attached { id: u64, last_seq: u64, pending: Vec<String> },
    /// A new connection: its entries come on `entries` from now on. With
    /// `reset`, session `.0` is attached again: keep its transcript up to
    /// seq `.1`; the journal after it follows. The last entry the window had
    /// comes again whole, as pieces of it may have been lost.
    /// `pushes`: what the service sends by itself (a talk's quick phrases).
    /// `rewound`: the service had fewer entries than the window, and the
    /// journal is read from its start — its seqs began again (#1397).
    Connected { entries: Receiver<(u64, Entry)>, pushes: Receiver<Message>, reset: Option<(u64, u64)>, rewound: bool },
    /// A message did not reach the service: the draft gets it back (the
    /// [`Res::Failed`] after it says why).
    Unsent { text: String, attachments: Vec<String> },
    /// A phrase said did not reach the service ([`Req::Phrase`]): why, and
    /// the files it took from the composer.
    PhraseUnsent { text: String, attachments: Vec<String>, error: String },
    /// A closed session's worktree is kept: it holds work.
    Kept { branch: String, why: String },
    Failed(String),
    /// The service's answer to the project page.
    Project(Box<Reply>),
    /// The id of a project's dispatcher asked for.
    ProjectDispatcher(u64),
    /// Session `.0`'s brief; `None`: the service did not give it.
    Brief(u64, Option<Box<nova_agent::Brief>>),
    /// What task `.0` asks in words; `None`: nothing now, or an older service.
    Asked(u64, Option<crate::voiced_tasks::Asked>),
    /// The service wrote the answer said aloud to `approval` of `id`, or why not.
    AnsweredAloud { id: u64, approval: String, error: Option<String> },
    /// The closed sessions; `None`: the service did not give them (an
    /// older one).
    Archive(Option<Vec<SessionInfo>>),
    /// A project's finished sessions.
    Finished(u64, Result<crate::tidy::Found, String>),
    ArchivedFinished(u64, Vec<String>),
    /// The review subtask's id, or why it was not started.
    Review(Result<u64, String>),
    /// What «Проверить и закрыть» found and did.
    CloseChecked(Result<nova_agent::finished::Closing, String>),
    /// The sessions whose conversation has `.0` (none from an older service).
    Found(String, Vec<u64>),
    /// Chat `id`'s folder `cwd` looked at: `remake` is `None` when it is
    /// there, else whether it can be made again ([`crate::gone`]).
    Folder { id: u64, cwd: String, remake: Option<bool> },
    /// Chat `id` moved to the folder, or why not.
    Moved { id: u64, moved: Result<String, String> },
}

/// A request and the window's job it is ([`nova_jobs`]): counted from the
/// moment the window asks until its answer is sent and the window woken.
pub(crate) type Asked = (Req, Job);

/// The window's side of the worker's queue: each request goes as a job of
/// the window, so the window's tests wait for its answer, not for a clock.
pub(crate) struct Requests {
    tx: Sender<Asked>,
    wake: Waker,
}

impl Requests {
    /// Requests that go to the returned receiver instead of the worker, for
    /// a test to read what the window asked; each comes with its job.
    #[cfg(test)]
    pub(crate) fn tapped(wake: Waker) -> (Self, Receiver<Asked>) {
        let (tx, rx) = mpsc::channel();
        (Self { tx, wake }, rx)
    }

    /// Ask `req`; it comes back (boxed: a request is large) when the worker is gone.
    pub(crate) fn send(&self, req: Req) -> Result<(), Box<SendError<Req>>> {
        self.tx.send((req, Job::start(&self.wake))).map_err(|SendError((req, _))| Box::new(SendError(req)))
    }
}

/// `find`, or the newest search asked since: what waits in `reqs` is
/// queued, older searches dropped (their jobs with them: they get no
/// answer), the rest kept in order.
fn newest_find(find: Asked, queued: &mut VecDeque<Asked>, reqs: &Receiver<Asked>) -> Asked {
    queued.extend(reqs.try_iter());
    let mut newest = find;
    let mut rest = VecDeque::with_capacity(queued.len());
    for asked in queued.drain(..) {
        if matches!(asked.0, Req::Find { .. }) {
            newest = asked;
        } else {
            rest.push_back(asked);
        }
    }
    *queued = rest;
    newest
}

/// `seen`: the last seq of the shown session that the window holds.
pub(crate) fn start(socket: PathBuf, wake: Waker, seen: Arc<AtomicU64>) -> (Requests, Receiver<Res>) {
    let (req_tx, req_rx) = mpsc::channel();
    let (res_tx, res_rx) = mpsc::channel();
    let worker = Worker { socket, client: None, shown: None, talking: None, seen, out: res_tx, wake: wake.clone() };
    // The worker lives as long as the window: each request is its own job, not the thread.
    if let Err(err) = std::thread::Builder::new().name("nova-brain".into()).spawn(move || worker.run(req_rx)) {
        tracing::error!(%err, "cannot start the System Brain worker");
    }
    (Requests { tx: req_tx, wake }, res_rx)
}

struct Worker {
    socket: PathBuf,
    client: Option<Client>,
    shown: Option<u64>,
    /// The session this window talks with by voice, and whether paused.
    talking: Option<(u64, bool)>,
    seen: Arc<AtomicU64>,
    out: Sender<Res>,
    wake: Waker,
}

impl Worker {
    fn run(mut self, reqs: Receiver<Asked>) {
        let mut queued: VecDeque<Asked> = VecDeque::new();
        while let Some(asked) = queued.pop_front().or_else(|| reqs.recv().ok()) {
            let (req, job) = match asked.0 {
                Req::Find { .. } => newest_find(asked, &mut queued, &reqs),
                _ => asked,
            };
            if let Err(err) = self.handle(req) {
                self.send(Res::Failed(err));
            }
            (self.wake)();
            // Answered and woken: the window's job is done.
            drop(job);
        }
    }

    fn send(&self, res: Res) {
        let _ = self.out.send(res);
    }

    /// Connect anew; `reset` goes to the window with the new entries
    /// (`rewound`: the journal is read from its start, its seqs began again).
    fn connect(&mut self, reset: Option<(u64, u64)>, rewound: bool) -> Result<(), String> {
        let (client, entries, pushes) = Client::connect_with_pushes(&self.socket, Some(self.wake.clone())).map_err(|e| match e.kind() {
            io::ErrorKind::NotFound | io::ErrorKind::ConnectionRefused => crate::words::chat::service_off().to_string(),
            _ => crate::words::chat::service_silent(&e),
        })?;
        self.client = Some(client);
        self.send(Res::Connected { entries, pushes, reset, rewound });
        Ok(())
    }

    /// The connection, made anew when there is none. After a reconnect the
    /// shown session is attached again, unless `attaching` is about to.
    fn client(&mut self, attaching: bool) -> Result<&mut Client, String> {
        if self.client.is_none() {
            let reset = self.shown.filter(|_| !attaching).map(|id| (id, self.seen.load(Ordering::Relaxed).saturating_sub(1)));
            self.connect(reset, false)?;
            if let Some((id, keep)) = reset {
                self.attach(id, keep)?;
            }
            // The talk too: a new connection is a new client to the service.
            if let Some((id, paused)) = self.talking {
                self.talk(id, true, paused);
            }
        }
        self.client.as_mut().ok_or_else(|| "no connection".to_string())
    }

    /// One request; a broken connection is made again and the request
    /// retried once — unless it may have reached the service already (it
    /// was sent and the connection went before the reply) and doing it
    /// twice is not the same as once: a message would go to the agent twice.
    fn request(&mut self, req: Request, attaching: bool) -> Result<Message, String> {
        for retry in [false, true] {
            let client = self.client(attaching)?;
            match client.request(&req) {
                Ok(reply) => return Ok(reply),
                Err(err) if lost(&err) && !retry && (repeatable(&req) || !sent(&err)) => self.client = None,
                Err(err) => {
                    if lost(&err) {
                        self.client = None;
                    }
                    return Err(err.to_string());
                }
            }
        }
        unreachable!("the loop returns")
    }

    /// Show session `id`: its journal after `after`, then every new entry.
    fn attach(&mut self, id: u64, after: u64) -> Result<(), String> {
        if let Some(old) = self.shown.filter(|&old| old != id) {
            let _ = self.request(Request::Detach { id: old }, true);
        }
        self.shown = Some(id);
        let mut reply = self.request(Request::Attach { id, after }, true)?;
        if let Message::Attached { last_seq, .. } = reply {
            if last_seq < after {
                // The service lost entries the window has: its new ones
                // would reuse their seqs. Start over from the beginning.
                tracing::warn!(id, last_seq, after, "the journal is shorter than the window's; reading it whole");
                self.client = None;
                self.connect(Some((id, 0)), true)?;
                reply = self.request(Request::Attach { id, after: 0 }, true)?;
            }
        }
        if let Message::Attached { last_seq, pending, .. } = reply {
            self.send(Res::Attached { id, last_seq, pending });
        }
        Ok(())
    }

    fn handle(&mut self, req: Req) -> Result<(), String> {
        match req {
            Req::List => {
                if let Message::Sessions { sessions, limits } = self.request(Request::List, false)? {
                    self.send(Res::Sessions(sessions, limits));
                }
            }
            Req::Reconnect => {
                if !nova_agent::watch::wait_up(&self.socket, COME_BACK) {
                    return Err(crate::words::chat::service_off().into());
                }
                if let Message::Sessions { sessions, limits } = self.request(Request::List, false)? {
                    self.send(Res::Sessions(sessions, limits));
                }
            }
            Req::Start(start) => self.start(*start)?,
            Req::Attach { id } => {
                self.attach(id, 0)?;
                self.list();
            }
            Req::Say { id, look: Some(cwd), text, attachments, .. } if self.gone(id, &cwd) => self.send(Res::Unsent { text, attachments }),
            Req::Look { id, cwd } => drop(self.gone(id, &cwd)),
            Req::Relocate { id, cwd, remake } => self.relocate(id, cwd, remake),
            Req::Say { id, text, attachments, follow, aside, .. } => {
                let say = Request::Say { id, text: text.clone(), attachments: attachments.clone(), follow, aside, reaction: None, heard: false };
                if let Err(error) = self.request(say, false) {
                    return Err(self.unsent(text, attachments, error));
                }
            }
            Req::Phrase { id, look: Some(cwd), text, attachments, .. } if self.gone(id, &cwd) => {
                self.send(Res::PhraseUnsent { text, attachments, error: crate::words::talk::folder_went().into() });
            }
            Req::Phrase { id, text, attachments, follow, .. } => {
                // Heard by the talk's microphone: the service asks whom it was said to first (#1771).
                let say = Request::Say { id, text: text.clone(), attachments: attachments.clone(), follow, aside: None, reaction: None, heard: true };
                if let Err(error) = self.request(say, false) {
                    self.send(Res::PhraseUnsent { text, attachments, error });
                }
            }
            Req::Answer { id, approval, decision } => drop(self.request(Request::Answer { id, approval, decision }, false)?),
            Req::AnswerSaid { id, approval, decision, heard } => {
                // Whether the service wrote it: a task's answer said aloud is told so, or why not ([`crate::voiced_tasks`]).
                let written = self.request(Request::AnswerSaid { id, approval: approval.clone(), decision, heard }, false);
                if let Err(error) = &written {
                    tracing::info!(id, %approval, %error, "talk: the answer said aloud was not taken");
                }
                self.send(Res::AnsweredAloud { id, approval, error: written.err() });
            }
            Req::Asked { id } => {
                let asked = match self.request(Request::Asked { id }, false) {
                    Ok(Message::Asked { token, question, .. }) => Some(crate::voiced_tasks::Asked { token, question }),
                    Ok(_) | Err(_) => None,
                };
                self.send(Res::Asked(id, asked));
            }
            Req::Reply { id, approval, answers } => drop(self.request(Request::Reply { id, approval, answers }, false)?),
            Req::Interrupt { id } => drop(self.request(Request::Interrupt { id }, false)?),
            Req::Talk { id, on, paused } => {
                self.talking = on.then_some((id, paused));
                self.talk(id, on, paused);
            }
            Req::QuickSaid { id, turn, text } => drop(self.request(Request::QuickSaid { id, turn, text }, false)),
            // An older service does not know it: the agent goes on as before.
            Req::Unheard { id, text, cut, rest } => drop(self.request(Request::Unheard { id, text, cut, rest }, false)),
            // An edit of a queued message that went meanwhile: its words come back to the draft (#2276).
            Req::Plain(Request::Queued { id, n, action: nova_agent::follow::QueueAction::Edit { text } }) => {
                let edit = Request::Queued { id, n, action: nova_agent::follow::QueueAction::Edit { text: text.clone() } };
                drop(self.request(edit, false).map_err(|err| self.unsent(text, Vec::new(), err))?);
            }
            Req::Plain(request) => drop(self.request(request, false)?),
            Req::Brief { id } => {
                // A task closed meanwhile, or an older service: the page goes without its line.
                let brief = match self.request(Request::Brief { id }, false) {
                    Ok(Message::Brief { brief }) => Some(Box::new(brief)),
                    Ok(_) | Err(_) => None,
                };
                self.send(Res::Brief(id, brief));
            }
            Req::Find { text } => {
                let ids = match self.request(Request::Find { text: text.clone() }, false) {
                    Ok(Message::Found { ids, .. }) => ids,
                    Ok(_) | Err(_) => Vec::new(),
                };
                self.send(Res::Found(text, ids));
            }
            Req::Archive => {
                let archive = match self.request(Request::Archive, false) {
                    Ok(Message::Archive { sessions, .. }) => Some(sessions),
                    Ok(_) | Err(_) => None,
                };
                self.send(Res::Archive(archive));
            }
            Req::Effort { id, effort } => {
                self.request(Request::Effort { id, effort }, false)?;
                self.list();
            }
            Req::Configure { id, model, autonomy } => {
                self.request(Request::Configure { id, model, autonomy }, false)?;
                self.list();
            }
            Req::Dispatcher { provider, autonomy } => {
                // Its asker learns it was not made, not only the status line (#1136).
                match self.request(Request::Dispatcher { provider: Some(provider), model: None, autonomy: Some(autonomy), project: None }, false) {
                    Ok(Message::Created { id }) => self.send(Res::Dispatcher(id)),
                    Ok(other) => self.send(Res::NotMade { companion_of: None, why: format!("the dispatcher: unexpected reply {other:?}") }),
                    Err(why) => self.send(Res::NotMade { companion_of: None, why }),
                }
                self.list();
            }
            Req::Companion { of } => {
                match self.request(Request::Companion { of }, false) {
                    Ok(Message::Created { id }) => self.send(Res::Companion(of, id)),
                    Ok(other) => self.send(Res::NotMade { companion_of: Some(of), why: format!("the chat's voice: unexpected reply {other:?}") }),
                    Err(why) => self.send(Res::NotMade { companion_of: Some(of), why }),
                }
                self.list();
            }
            Req::Resume { past, autonomy } => self.resume(past, autonomy)?,
            Req::RemoveWorktree { path } => {
                self.request(Request::RemoveWorktree { path }, false)?;
            }
            Req::Project(ask) => self.project(*ask),
            Req::ProjectDispatcher(ref project) | Req::ProjectStatusDispatcher(ref project) => {
                let request = Request::Dispatcher { provider: None, model: None, autonomy: None, project: Some(project.clone()) };
                let result = self.request(request, false).and_then(|message| match message {
                    Message::Created { id } => Ok(id),
                    other => Err(format!("the project's dispatcher: unexpected reply {other:?}")),
                });
                if matches!(req, Req::ProjectStatusDispatcher(_)) {
                    self.send(Res::Project(Box::new(Reply::StatusDispatcher { project: project.clone(), id: result.as_ref().ok().copied() })));
                } else if let Ok(id) = result {
                    self.send(Res::ProjectDispatcher(id));
                }
                result?;
                self.list();
            }
            Req::Close { id, with_work } => self.close(id, with_work)?,
            Req::Finished { project, scan } => self.finished(project, scan),
            Req::ArchiveFinished { project, scan, sessions } => self.archive_finished(project, scan, sessions),
            Req::Review { parent, task, on } => self.review(parent, task, on),
            Req::CloseCheck(id) => self.close_check(id),
        }
        Ok(())
    }

    /// A new chat: made, then its first message said ([`Start`]). A chat
    /// that cannot have its worktree is closed; when the message does not
    /// go, it goes back to the draft and the chat stays to say it again.
    fn start(&mut self, start: Start) -> Result<(), String> {
        let Start { exact, chat, effort, login, project, text, attachments, isolate, repeat, parent } = start;
        let create = if project.is_some() || exact || login.is_some() || chat.profile.is_some() {
            let login = login.map(|id| id.map_or(nova_agent::wire::TaskLogin::Own, nova_agent::wire::TaskLogin::Account));
            Request::CreateOn(nova_agent::wire::ChatOn {
                provider: chat.provider, cwd: chat.cwd, model: chat.model, autonomy: chat.autonomy, profile: chat.profile, login, parent,
                inherit_tasks: project.is_some() && !exact, project: project.clone(),
            })
        } else {
            Request::Create { provider: chat.provider, cwd: chat.cwd, model: chat.model, autonomy: chat.autonomy, profile: None, role: Default::default(), parent }
        };
        let created = match self.request(create, true) {
            Ok(Message::Created { id }) => id,
            Ok(_) => return Err(self.unsent(text, attachments, "unexpected reply".into())),
            Err(error) => return Err(self.unsent(text, attachments, error)),
        };
        if let Some(base) = isolate {
            // Made before the first message; a chat that cannot have one is not started.
            match self.request(Request::Isolate { id: created, base }, false) {
                // A project's chat in a folder outside git (or on an older service): it runs in the folder.
                Err(error) if project.is_some() => tracing::info!(%error, "the project's chat has no worktree"),
                Err(error) => {
                    let _ = self.request(Request::Close { id: created }, false);
                    return Err(self.unsent(text, attachments, error));
                }
                Ok(_) => {}
            }
        }
        self.send(Res::Created(created));
        if let Some(effort) = effort {
            // An older service does not know it: the chat runs on Settings' effort.
            if let Err(error) = self.request(Request::Effort { id: created, effort: Some(effort) }, false) {
                tracing::warn!(%error, "the chat's effort was not taken");
            }
        }
        // A task by event does its work when an event comes, not now: it is
        // told what it waits for instead.
        let first = repeat.as_ref().and_then(|r| r.setup()).unwrap_or_else(|| text.clone());
        let say = Request::Say { id: created, text: first, attachments: attachments.clone(), follow: Default::default(),
            aside: None, reaction: None, heard: false };
        let said = self.attach(created, 0).and_then(|()| self.request(say, false));
        if let Err(error) = said {
            return Err(self.unsent(text, attachments, error));
        }
        // After its first message: that work is its first run (one by event has none).
        if let Some(repeat) = repeat {
            if let Err(error) = self.request(Request::Repeat { id: created, repeat: Some(repeat) }, false) {
                tracing::warn!(%error, "the chat's repeat was not taken");
                self.send(Res::Failed(crate::words::chat::repeat_not_set(&error)));
            }
        }
        self.list();
        Ok(())
    }

    /// A new chat that continues the CLI's own session `past`, shown.
    fn resume(&mut self, past: nova_agent::history::Past, autonomy: Autonomy) -> Result<(), String> {
        // A folder that is gone cannot hold a chat: the session opens only to be read, in the nearest folder there is.
        let read_only = past.gone;
        let cwd = if read_only { crate::history::nearest_folder(&past.cwd) } else { past.cwd.clone() };
        let create = Request::Create { provider: past.provider, cwd, model: None, autonomy, profile: None, role: Default::default(), parent: None };
        let Message::Created { id } = self.request(create, true)? else { return Err("unexpected reply".into()) };
        let resume = Request::Resume { id, session: past.id, title: past.title, read_only };
        if let Err(error) = self.request(resume, false) {
            let _ = self.request(Request::Close { id }, false);
            return Err(error);
        }
        self.send(Res::Created(id));
        self.attach(id, 0)?;
        self.list();
        Ok(())
    }

    /// Archive session `id` with its tree; a branch it kept is said, work
    /// the service kept is asked about ([`crate::archive_work`]).
    fn close(&mut self, id: u64, with_work: bool) -> Result<(), String> {
        match self.request(Request::CloseTree { id, with_work }, false)? {
            Message::Kept { branch, why, .. } => self.send(Res::Kept { branch, why }),
            Message::AtWork { id, going, working } => self.send(Res::AtWork { id, going, working }),
            _ => {}
        }
        if self.shown == Some(id) {
            self.shown = None;
        }
        self.list();
        Ok(())
    }

    /// Give a message that did not go back to the window; `error` is
    /// returned for the caller to report.
    fn unsent(&self, text: String, attachments: Vec<String>, error: String) -> String {
        self.send(Res::Unsent { text, attachments });
        error
    }

    /// A request of the project page; its answer, failed or not, goes to the page.
    fn project(&mut self, ask: Ask) {
        let reply = match ask {
            Ask::List => Reply::Listed(self.request(Request::Projects, false).and_then(|m| match m {
                Message::Projects { projects } => Ok(projects),
                other => Err(answer(other)),
            })),
            Ask::Save(project) => Reply::Saved(self.request(Request::SaveProject { project }, false).and_then(|m| match m {
                Message::Project { project } => Ok(project),
                other => Err(answer(other)),
            })),
            Ask::Delete(id) => Reply::Deleted(self.request(Request::DeleteProject { id: id.clone() }, false).and_then(|m| match m {
                Message::Ok => Ok(id),
                other => Err(answer(other)),
            })),
        };
        self.send(Res::Project(Box::new(reply)));
    }

    fn list(&mut self) {
        if let Ok(Message::Sessions { sessions, limits }) = self.request(Request::List, false) {
            self.send(Res::Sessions(sessions, limits));
        }
    }
}

impl Worker {
    /// Tell the service this window talks with `id` or no longer does; an
    /// older service does not know it: the talk goes on without quick phrases.
    fn talk(&mut self, id: u64, on: bool, paused: bool) {
        if let Err(err) = self.request(Request::Talk { id, on, paused }, true) {
            tracing::info!(id, %err, "talk: the service gives no quick phrases");
        }
    }
}

/// What the service said instead of the answer asked for.
fn answer(m: Message) -> String {
    format!("unexpected reply {m:?}")
}

/// Asking twice is asking once. A project saved in place is; a new one
/// would be made twice.
fn repeatable(req: &Request) -> bool {
    match req {
        Request::SaveProject { project } => !project.id.is_empty(),
        _ => matches!(req, Request::List | Request::Brief { .. } | Request::Attach { .. } | Request::Detach { .. } | Request::Interrupt { .. } | Request::Talk { .. } | Request::Configure { .. } | Request::Effort { .. } | Request::Watch | Request::Dispatcher { .. } | Request::Projects | Request::DeleteProject { .. } | Request::JoinProject { .. }),
    }
}

/// The request was written and the connection went before its reply
/// ([`Client::request`] says so with `ConnectionAborted`): the service may
/// have it.
fn sent(err: &io::Error) -> bool {
    err.kind() == io::ErrorKind::ConnectionAborted
}

fn lost(err: &io::Error) -> bool {
    matches!(err.kind(), io::ErrorKind::BrokenPipe | io::ErrorKind::ConnectionAborted | io::ErrorKind::ConnectionReset | io::ErrorKind::NotConnected)
}


#[cfg(test)]
mod tests {
    use super::*;
    use nova_agent::{
        wire::{Item, State},
        Autonomy, Provider,
    };
    use std::{
        io::{BufRead, BufReader, Write},
        os::unix::net::UnixListener,
        time::Duration,
    };

    /// A service whose journal of session 7 holds entries 1 and 2 only. It
    /// hangs up the first connection after its first `list`.
    fn fake_service(socket: PathBuf) {
        let listener = UnixListener::bind(&socket).unwrap();
        std::thread::spawn(move || {
            for (n, stream) in listener.incoming().enumerate() {
                let Ok(stream) = stream else { return };
                std::thread::spawn(move || {
                    let mut out = stream.try_clone().unwrap();
                    let mut say = |m: &Message| writeln!(out, "{}", serde_json::to_string(m).unwrap()).is_ok();
                    for line in BufReader::new(stream).lines().map_while(Result::ok) {                        match serde_json::from_str::<Request>(&line).unwrap() {
                            Request::Attach { id, after } => {
                                for seq in (after + 1)..=2 {
                                    say(&Message::Entry { id, entry: Entry { seq, at: 0, item: Item::user(format!("m{seq}")) } });
                                }
                                let info = SessionInfo { goal: None, talk: false, remote: None, account: None, id, provider: Provider::CLAUDE, cwd: "/".into(), model: None, autonomy: Autonomy::Ask, effort: None, profile: None, title: String::new(), state: State::Idle, agent_session: None, created: 0, updated: 0, plan: None, role: Default::default(), parent: None, voice_of: None, project: None, rest: false, repeat: None, queued: Vec::new(), queue_held: false, judging: 0, snoozed: None, person_at: None, resume_at: None, legs: Vec::new(), handing: None, compaction: None, past_only: false, user_desk: None, asks: None, autopilot: false };
                                say(&Message::Attached { info: Box::new(info), last_seq: 2, pending: vec![] });
                            }
                            Request::List => {
                                say(&Message::Sessions { sessions: vec![], limits: vec![] });
                                if n == 0 {
                                    return;
                                }
                            }
                            Request::Queued { .. } => drop(say(&Message::Error { message: "gone".into() })),
                            _ => drop(say(&Message::Ok)),
                        }
                    }
                });
            }
        });
    }

    #[test]
    fn an_edit_of_a_queued_message_that_went_gives_its_words_back() {
        let dir = std::env::temp_dir().join(format!("nova-brain-io-edit-{}", std::process::id()));
        let _ = std::fs::remove_dir_all(&dir);
        std::fs::create_dir_all(&dir).unwrap();
        let socket = dir.join("agent.sock");
        fake_service(socket.clone());
        let (woke_tx, woke) = std::sync::mpsc::channel();
        let wake: Waker = Arc::new(move || {
            let _ = woke_tx.send(());
        });
        let (reqs, res) = start(socket, wake.clone(), Arc::new(AtomicU64::new(0)));
        let edit = nova_agent::follow::QueueAction::Edit { text: "прогони все тесты".into() };
        reqs.send(Req::Plain(Request::Queued { id: 1, n: 1, action: edit })).unwrap();
        // The request's job ends once its answers are sent. A wake does not say so (#2477): the connection's reader wakes
        // the window too, when the service's reply comes in and before the worker has read it.
        nova_jobs::rest(&wake);
        assert!(woke.try_recv().is_ok(), "and the window was woken to read them");
        let got: Vec<Res> = res.try_iter().collect();
        let back = got.iter().find_map(|r| match r {
            Res::Unsent { text, .. } => Some(text.as_str()),
            _ => None,
        });
        assert_eq!(back, Some("прогони все тесты"), "what was typed into the edit is not lost (#2276)");
        assert!(got.iter().any(|r| matches!(r, Res::Failed(why) if why == "gone")), "and the window says why");
        let _ = std::fs::remove_dir_all(dir);
    }

    /// A service that takes a message and hangs up before it answers.
    fn hangs_up_after_a_message(socket: PathBuf, said: Arc<AtomicU64>) {
        let listener = UnixListener::bind(&socket).unwrap();
        std::thread::spawn(move || {
            for stream in listener.incoming() {
                let Ok(stream) = stream else { return };
                let said = said.clone();
                std::thread::spawn(move || {
                    let mut out = stream.try_clone().unwrap();
                    for line in BufReader::new(stream).lines().map_while(Result::ok) {
                        match serde_json::from_str::<Request>(&line).unwrap() {
                            Request::Say { .. } => {
                                said.fetch_add(1, Ordering::Relaxed);
                                return;
                            }
                            _ => drop(writeln!(out, "{}", serde_json::to_string(&Message::Ok).unwrap())),
                        }
                    }
                });
            }
        });
    }

    #[test]
    fn a_message_that_may_have_arrived_is_not_sent_again() {
        let dir = std::env::temp_dir().join(format!("nova-brain-io-say-{}", std::process::id()));
        let _ = std::fs::remove_dir_all(&dir);
        std::fs::create_dir_all(&dir).unwrap();
        let socket = dir.join("agent.sock");
        let said = Arc::new(AtomicU64::new(0));
        hangs_up_after_a_message(socket.clone(), said.clone());
        let (reqs, res) = start(socket, Arc::new(|| {}), Arc::new(AtomicU64::new(0)));
        reqs.send(Req::Say { id: 1, text: "привет".into(), attachments: vec![], follow: Default::default(), aside: None, look: None }).unwrap();
        let mut unsent = false;
        while let Ok(r) = res.recv_timeout(Duration::from_secs(5)) {
            match r {
                Res::Unsent { text, .. } => unsent = text == "привет",
                Res::Failed(_) => break,
                _ => {}
            }
        }
        assert_eq!(said.load(Ordering::Relaxed), 1, "the agent got it once, not again on a new connection");
        assert!(unsent, "the window has it back in the draft");
        assert!(repeatable(&Request::List) && !repeatable(&Request::Say { id: 1, text: String::new(), attachments: vec![], follow: Default::default(),
            aside: None, reaction: None, heard: false }));
        let _ = std::fs::remove_dir_all(dir);
    }

    #[test]
    fn a_service_that_lost_entries_is_read_again_from_the_start() {
        let dir = std::env::temp_dir().join(format!("nova-brain-io-{}", std::process::id()));
        let _ = std::fs::remove_dir_all(&dir);
        std::fs::create_dir_all(&dir).unwrap();
        let socket = dir.join("agent.sock");
        fake_service(socket.clone());
        let seen = Arc::new(AtomicU64::new(0));
        let (reqs, res) = start(socket, Arc::new(|| {}), seen.clone());
        let next = || res.recv_timeout(Duration::from_secs(5)).unwrap();
        reqs.send(Req::Attach { id: 7 }).unwrap();
        // The window keeps every connection's entries (a dropped receiver
        // ends the connection).
        let Res::Connected { entries: _first, reset: None, .. } = next() else { panic!() };
        assert!(matches!(next(), Res::Attached { id: 7, last_seq: 2, .. }));
        assert!(matches!(next(), Res::Sessions(..)));
        // The window had six entries; the service now has two.
        seen.store(6, Ordering::Relaxed);
        reqs.send(Req::List).unwrap();
        let Res::Connected { entries: _second, reset: Some((7, 5)), rewound: false, .. } = next() else { panic!("attached again after seq 5") };
        let Res::Connected { entries, reset: Some((7, 0)), rewound: true, .. } = next() else { panic!("the window starts over") };
        assert!(matches!(next(), Res::Attached { id: 7, last_seq: 2, .. }));
        assert!(matches!(next(), Res::Sessions(..)));
        let seqs: Vec<u64> = entries.try_iter().map(|(_, e)| e.seq).collect();
        assert_eq!(seqs, [1, 2], "the whole journal on the fresh connection");
        let _ = std::fs::remove_dir_all(dir);
    }
}
