// SPDX-License-Identifier: FSL-1.1-ALv2
// Copyright (c) 2026 Sergey Nemesh <snemesh@gmail.com>
//! System Brain's chat window, as a model: the sessions of nova-agentd, the
//! transcript of the one shown, the message being typed.
//!
//! No drawing and no waiting here: the Помощник window (`nova-brain`, crate
//! nova-brain-app) renders [`BrainApp`] and turns clicks and keys into
//! calls on it. Every request to the service runs on a worker thread (see
//! `io`); [`BrainApp::pump`] takes the answers and the journal entries in
//! without blocking, and the waker wakes the window's event loop to call
//! it. The «Профили» page (the user's own model servers) is [`profiles`];
//! its file and keyring work runs on threads of its own the same way. Files
//! given with the draft are [`attach`]; a pasted picture is written down on
//! a short thread too. What new chats start with, from Settings, is
//! [`settings`]. «Разговор» — talking by voice, through the compositor's
//! one voice — is [`talk`]; the dispatcher's journal it follows,
//! [`follow`]; the sidebar's order (the dispatcher and its tasks, the chats
//! by project), [`tree`]; the sidebar and the panes around the transcript,
//! [`layout`]; what the shown session changed in its files, [`changes`];
//! its branch on the way out — commit, pull request, CI — [`forge`], and
//! the page to look at, [`preview`].
//! The header's menu of models and autonomy is [`models`], the agent's
//! plan per turn [`plan`]. Answering approvals from the keyboard and how
//! risky they are is [`approve`], reading a shell command line [`cmdline`];
//! the draft's `/` commands and `@` files, [`complete`]; a chat's title
//! as shown, [`title`]; the sidebar's search, [`search`]; an empty chat's
//! hints from the machine, [`hints`]. Every dispatcher's tasks at once,
//! «Задачи», is [`tasks`]. The project page (a project's
//! folders, instructions and the agents of its roles) is [`project`]. Taking in what the service and the
//! workers sent (`pump`) is `intake`; the subscription limits of each
//! account, [`limits`].

pub mod agents;
pub mod aim;
pub mod answers;
pub mod approve;
pub mod armed;
pub mod archive_work;
pub mod aside;
pub mod autopilot;
pub mod beside;
pub mod kit;
pub mod attach;
pub mod changes;
pub mod composer;
pub mod terminal;
pub mod cloud;
pub mod cmdline;
pub mod complete;
pub mod context;
pub mod erase;
pub mod follow;
pub mod history;
pub mod forge;
pub mod gone;
mod io;
pub use nova_highlight as highlight;
pub mod hints;
mod intake;
pub mod limits;
mod listing;
pub mod markdown;
pub mod pass_cache;
pub mod models;
pub mod plan;
pub mod preview;
pub mod profiles;
pub mod repeat;
pub mod resume;
pub mod running;
pub mod scroll;
pub mod full_access;
pub mod who;
pub mod project;
pub mod question;
pub mod queue;
pub mod react;
pub mod reclaim;
pub mod board;
pub mod rename;
mod rest;
mod note;
pub mod remote;
pub mod search;
pub mod settings;
pub mod dispatcher_settings;
pub mod dispatcher_page;
pub mod dispatcher_settings_history;
pub mod shelf;
pub mod side;
mod not_question;
pub mod snooze;
pub mod summary;
pub mod talk;
pub mod tasks;
pub mod tidy;
pub mod title;
pub mod task_cards;
pub mod voiced_tasks;
pub mod tree;
pub mod layout;
pub mod work;
pub mod words;

pub use nova_agent::archive_ask;
pub use nova_agent::elicit;
pub use nova_agent::inner;
pub use nova_agent::publish;
pub use nova_agent::step;
pub use nova_agent::{
    effort, guard, handoff, providers, said, tool_failure,
    wire::{socket_path, AccountLimits, Entry, Item, Role, SessionInfo, State, RESUMED, UPDATES},
    sniff, sniff_file, Installed, McpAction, McpServer, McpState, Approval, Autonomy, ChangeKind, Decision, DiffLine, Event, FileDiff, JobKind, JobState, Limits, PlanItem, PlanStatus, Progress, Provider, Rewound, Tool, Waker, PAUSE_MICROPHONE, PLAN_TOOL, QUESTION_TOOL,
    SUBAGENT_TOOL,
};
/// The message being typed is a text field; keys reach it as a field takes them.
pub use nova_edit::{Field as Draft, Key, Layout, Lines, Mods};

use io::{Req, Res};
use nova_agent::profiles::Profiles;
use profiles::{Done, Job, Profile, ProfilesPage};
use std::{
    collections::{HashMap, HashSet},
    path::PathBuf,
    sync::{
        atomic::AtomicU64,
        mpsc::{Receiver, Sender},
        Arc,
    },
};

/// A pasted picture written down: its path, or why not.
type Written = Result<PathBuf, String>;

/// What a new chat starts with (from Settings, or an LLM profile).
#[derive(Debug, Clone, PartialEq)]
pub struct NewChat {
    pub provider: Provider,
    pub model: Option<String>,
    pub autonomy: Autonomy,
    pub cwd: String,
    /// The LLM profile to run on instead of the subscription.
    pub profile: Option<String>,
}

/// What the window must do for the model.
#[derive(Debug, Clone, PartialEq, Eq)]
pub enum Effect {
    /// Read the clipboard and give it to [`BrainApp::insert`].
    Paste,
    /// Put this text on the clipboard (copied or cut from the draft).
    Copy(String),
}

/// A text field's clipboard request, as the window carries it out.
impl From<nova_edit::Clip> for Effect {
    fn from(clip: nova_edit::Clip) -> Self {
        match clip {
            nova_edit::Clip::Copy(text) => Effect::Copy(text),
            nova_edit::Clip::Paste => Effect::Paste,
        }
    }
}

pub struct BrainApp {
    reqs: io::Requests,
    res: Receiver<Res>,
    entries: Option<Receiver<(u64, Entry)>>,
    pub sessions: Vec<SessionInfo>,
    /// The service's word on the list as it changes ([`listing`]).
    listing: listing::Follow,
    /// The session shown; `None`: a new chat, created by its first message.
    pub current: Option<u64>,
    /// Journal of the shown session; streamed pieces already joined.
    pub transcript: Vec<Entry>,
    /// The last seq in the transcript, for the worker: after a lost
    /// connection it asks only for the entries after it.
    seen: Arc<AtomicU64>,
    /// Approvals of the shown session still waiting for an answer.
    pub pending: HashSet<String>,
    /// The journal was sent up to here when the session was attached;
    /// approvals after it are new. `None` until the service says.
    attached_seq: Option<u64>,
    /// Pending approvals the service listed on attach.
    attached_pending: HashSet<String>,
    /// Answered here, before the journal says so: the approval and the
    /// seq of the card answered ([`answers`]).
    answered: HashMap<String, u64>,
    /// Since when each waiting card is shown here ([`armed`]).
    armed: armed::Armed,
    /// The shown chat's waiting subtasks' cards ([`task_cards`]).
    task_cards: task_cards::TaskCards,
    /// The options chosen for questions, and the answers given ([`question`]).
    asking: question::Asking,
    /// Entries of a session the window is about to show (they can arrive
    /// before the window knows the new session's id).
    stray: Vec<(u64, Entry)>,
    /// The message being typed and what goes with it ([`composer`]).
    pub composer: composer::Composer,
    /// Where pasted pictures are written, and what the writing threads say.
    pastes_dir: PathBuf,
    pastes: (Sender<Written>, Receiver<Written>),
    /// How far the transcript and the sidebar are scrolled ([`scroll`]).
    pub scroll: scroll::Scroll,
    /// A message is on its way to a new session.
    pub starting: bool,
    /// Latest subscription limits and model seen.
    pub limits: Vec<nova_agent::wire::AccountLimits>,
    /// Reading them from the providers ([`limits`]).
    refresh: limits::Refresh,
    /// The model the shown chat's CLI told at its last start ([`running`]).
    pub model: String,
    /// The CLI session that told [`BrainApp::model`]: a session of a leg
    /// the chat left for another CLI told a model it no longer runs.
    pub(crate) model_session: String,
    /// A problem to show above the composer.
    pub status: Option<String>,
    /// What just became of a chat, no trouble: archived, back ([`note`]).
    note: Option<String>,
    /// The shown chat's folder that went, and its move ([`gone`]).
    folder: gone::Folder,
    pub new_chat: NewChat,
    list_wanted: bool,
    /// The «Профили» page.
    pub profiles: ProfilesPage,
    /// «Sudo без пароля» on that page (Settings → Помощник's full access).
    pub full_access: full_access::FullAccess,
    /// The project page.
    pub projects: project::ProjectPage,
    /// The project the next new chat joins (it was started in its group).
    pub new_project: Option<String>,
    inherit_task_executor: bool,
    /// What new chats started with before this one took another agent (a
    /// project's tasks role, «Агент ›» in the model menu): the next new
    /// chat starts from it again.
    before_choice: Option<(NewChat, Option<String>, Option<nova_agent::profiles::Profile>)>,
    /// The profile new chats run on; `None`: the subscription of Settings.
    pub chosen: Option<Profile>,
    /// The login the next new chat runs on, chosen in «Кто делает»
    /// (`Some(None)`: its CLI's user's own, `Some(Some(id))`: subscription
    /// `id`); `None`: as the service picks («Роли», the main one).
    new_login: Option<Option<u32>>,
    /// The header's menu: models and autonomy.
    pub menu: models::ModelMenu,
    /// Diffs shown whole («Показать всё»), by tool call or approval id.
    pub expanded: HashSet<String>,
    /// What an empty chat offers to ask, from the machine ([`hints`]).
    pub hints: hints::Hints,
    /// The sidebar's search while it is open (⌘K).
    pub search: Option<search::Search>,
    store: Profiles,
    done: (Sender<Done>, Receiver<Done>),
    /// «Разговор».
    pub talk: talk::app::Conversation,
    /// How the sidebar groups the chats ([`tree::Grouping`]).
    pub grouping: Box<dyn tree::Grouping>,
    /// What the sidebar folded and marked ([`side`]).
    pub sidebar: tree::Sidebar,
    /// The sidebar and the panes shown around the transcript ([`layout`]).
    pub layout: layout::Layout,
    /// What the shown session changed in its files («Изменения», [`changes`]).
    pub changes: changes::Changes,
    /// The CLIs' own sessions, and a new chat's worktree ([`history`]).
    pub pasts: history::Pasts,
    /// The shown session's branch, commit, pull request and checks ([`forge`]).
    pub forge: forge::Forge,
    /// Local servers seen in the shown session, for «Превью» ([`preview`]).
    pub preview: preview::Preview,
    /// The terminals of the session's folder («Терминал», [`terminal`]).
    pub terminals: terminal::Terminals,
    /// «Задачи» ([`tasks`]).
    pub tasks: tasks::TasksPage,
    /// The cloud sessions started here ([`cloud`], [`Self::cloud`]).
    cloud: cloud::Clouds,
    /// «Освободить место» and «Архивировать завершённые» ([`tidy`]).
    tidy: tidy::Tidy,
    /// The settings panel of the shown task that repeats ([`repeat`]).
    pub repeat: repeat::RepeatPanel,
    /// The «Освободить место» page ([`reclaim`]).
    reclaim: reclaim::Reclaim,
    /// The «Доска проекта» page and every project's board in a line ([`board`]).
    board: board::BoardPage,
    /// «Удалить навсегда»'s card and the deletions asked ([`erase`]).
    erase: erase::Erase,
    /// The card that asks before a dispatcher's autopilot turns on ([`autopilot`]).
    autopilot: Option<autopilot::Asking>,
    /// The card before archiving work ([`archive_work`]).
    archive_work: archive_work::Card,
    /// The CLIs' sessions put away from the sidebar ([`shelf`]).
    shelf: shelf::Shelf,
    wake: Waker,
}

impl BrainApp {
    /// Connect to the service at `socket` ([`nova_agent::wire::socket_path`]).
    pub fn new(socket: PathBuf, new_chat: NewChat, wake: Waker) -> Self {
        Self::with_profiles(socket, new_chat, wake, Profiles::user())
    }

    /// The same over the profiles in `store`.
    pub fn with_profiles(socket: PathBuf, new_chat: NewChat, wake: Waker, store: Profiles) -> Self {
        let seen = Arc::new(AtomicU64::new(0));
        let (reqs, res) = io::start(socket.clone(), wake.clone(), seen.clone());
        let grouping = tree::ByProjects::of_user();
        let known = grouping.known();
        let app = Self {
            reqs,
            res,
            entries: None,
            sessions: Vec::new(),
            listing: listing::Follow::start(socket.clone(), wake.clone()),
            current: None,
            transcript: Vec::new(),
            seen,
            pending: HashSet::new(),
            attached_seq: None,
            attached_pending: HashSet::new(),
            answered: HashMap::new(),
            armed: Default::default(),
            task_cards: Default::default(),
            asking: Default::default(),
            stray: Vec::new(),
            composer: composer::Composer { side: aside::Side::new(socket.clone()), ..Default::default() },
            refresh: limits::Refresh::new(socket.clone()),
            pastes_dir: attach::pastes_dir(),
            pastes: std::sync::mpsc::channel(),
            scroll: Default::default(),
            starting: false,
            limits: Vec::new(),
            model: String::new(),
            model_session: String::new(),
            status: None,
            note: None,
            folder: Default::default(),
            new_chat,
            list_wanted: false,
            profiles: ProfilesPage::default(),
            full_access: Default::default(),
            projects: project::ProjectPage::new(known),
            new_project: None,
            inherit_task_executor: false,
            before_choice: None,
            new_login: None,
            chosen: None,
            menu: models::ModelMenu::default(),
            expanded: HashSet::new(),
            search: None,
            hints: Default::default(),
            store,
            done: std::sync::mpsc::channel(),
            pasts: history::Pasts::follow(socket.clone(), wake.clone()),
            talk: talk::app::Conversation::new(socket.clone(), wake.clone()),
            grouping: Box::new(grouping),
            sidebar: tree::Sidebar::default(),
            layout: layout::Layout::default(),
            changes: Default::default(),
            forge: Default::default(),
            preview: Default::default(),
            terminals: Default::default(),
            tasks: Default::default(),
            cloud: Default::default(),
            tidy: Default::default(),
            repeat: Default::default(),
            erase: erase::Erase::new(socket.clone()),
            autopilot: None,
            archive_work: Default::default(),
            board: board::BoardPage::new(socket.clone()),
            reclaim: reclaim::Reclaim::new(socket),
            shelf: Default::default(),
            wake,
        };
        app.ask(Req::List);
        // The profiles, for the choice of a new chat.
        app.run(Job::List);
        app
    }

    /// Keep profiles in `store` from now on (tests: a file of their own and
    /// a keyring in memory).
    pub fn set_profiles_store(&mut self, store: Profiles) {
        self.store = store;
        // What the old store still answers goes nowhere.
        self.done = std::sync::mpsc::channel();
    }

    /// Run a profiles job on a thread; its end wakes the window.
    pub fn run(&self, job: Job) {
        let (store, tx) = (self.store.clone(), self.done.0.clone());
        let spawned = nova_jobs::spawn("nova-brain-profiles", self.wake.clone(), move || {
            let _ = tx.send(profiles::run(&store, job));
        });
        if let Err(err) = spawned {
            tracing::error!(%err, "cannot run a profiles job");
        }
    }

    /// Show the «Профили» page.
    pub fn open_profiles(&mut self) {
        self.close_kit();
        let job = self.profiles.show();
        self.run(job);
        self.full_access.look();
    }

    /// What new chats run on: profile `name`, or the subscription (`None`).
    pub fn choose(&mut self, name: Option<&str>) {
        self.new_chat.profile = None;
        self.chosen = name.and_then(|n| self.profiles.list.iter().find(|p| p.named(n)).cloned());
    }

    /// What the next new chat starts with: Settings' subscription, or the
    /// chosen profile's CLI and model.
    pub fn chat(&self) -> NewChat {
        match &self.chosen {
            Some(p) => NewChat { provider: p.kind.provider(), model: p.model.clone(), profile: Some(p.name.clone()), ..self.new_chat.clone() },
            None => self.new_chat.clone(),
        }
    }

    /// What the shown chat runs on, for its header: the profile's name or
    /// the subscription's agent.
    pub fn runs_on(&self) -> String {
        match self.current_info() {
            Some(s) => s.profile.clone().unwrap_or_else(|| s.provider.label().to_string()),
            None => { let (provider, profile) = self.who_now(); profile.unwrap_or_else(|| provider.label().to_string()) }
        }
    }

    fn ask(&self, req: Req) {
        let _ = self.reqs.send(req);
    }

    /// What the window asks of the service from now on, for a test to read
    /// instead of the service.
    #[cfg(test)]
    pub(crate) fn tap_requests(&mut self) -> Receiver<io::Asked> {
        let (reqs, rx) = io::Requests::tapped(self.wake.clone());
        self.reqs = reqs;
        rx
    }

    /// Window title: the chat's title (the title bar names the app).
    pub fn title(&self) -> String {
        if let Some(t) = self.cloud_shown() {
            return t.title.clone();
        }
        match self.current_info() {
            Some(s) if !s.title.is_empty() => s.title.clone(),
            _ => words::chat::new_chat().into(),
        }
    }

    pub fn current_info(&self) -> Option<&SessionInfo> {
        self.sessions.iter().find(|s| Some(s.id) == self.current)
    }

    /// The shown session is a CLI's whose folder is gone, opened to be read:
    /// nothing is sent to it ([`SessionInfo::past_only`]).
    pub fn read_only(&self) -> bool {
        self.current_info().is_some_and(|s| s.past_only)
    }

    /// The agent is busy with the shown session.
    pub fn working(&self) -> bool {
        self.starting || self.current_info().is_some_and(|s| matches!(s.state, State::Working | State::Waiting))
    }

    /// Start a new chat: the next message creates the session.
    pub fn start_new(&mut self, cwd: Option<String>) {
        self.current = None;
        self.armed.clear();
        self.clear_transcript();
        self.new_project = None;
        self.inherit_task_executor = false;
        self.new_login = None;
        if std::mem::take(&mut self.pasts.by_project) {
            self.pasts.isolate = false;
        }
        if let Some((chat, effort, profile)) = self.before_choice.take() {
            self.chosen = profile;
            self.new_chat = chat;
            self.menu.new_effort = effort;
        }
        if let Some(cwd) = cwd {
            self.new_chat.cwd = cwd;
        }
    }

    pub fn select(&mut self, id: u64) {
        if self.current == Some(id) {
            return;
        }
        self.current = Some(id);
        self.armed.clear();
        self.sidebar.unseen.seen(id);
        self.clear_transcript();
        self.ask(Req::Attach { id });
        self.look_at_folder();
        self.freshen_limits(crate::limits::now_ms());
        self.talk_follows_shown(id);
        self.task_cards_listed();
    }

    fn clear_transcript(&mut self) {
        // An edit of the queue is of the chat that was shown (#1139).
        self.drop_edit();
        self.transcript.clear();
        // A cloud session's page goes too ([`cloud`]).
        self.cloud.open = None;
        self.note_seen();
        self.pending.clear();
        self.attached_seq = None;
        self.attached_pending.clear();
        self.answered.clear();
        self.stray.clear();
        self.scroll.transcript = 0.0;
        self.scroll.stick = true;
        self.model.clear();
        self.model_session.clear();
        self.status = None;
        self.expanded.clear();
        self.menu.open = false;
    }

    /// Whether there is something to send: text or files, and no pasted
    /// picture still being written down.
    pub fn can_send(&self) -> bool {
        let something = !self.composer.draft.is_blank() || !self.composer.attachments.is_empty();
        something && !self.composer.attachments.writing() && !self.starting && !self.read_only()
    }

    /// Send the draft and its files; files alone go too. While the agent
    /// works it steers or queues as Settings chose ([`queue`]).
    pub fn send(&mut self) {
        self.send_following(false);
    }

    /// [`Self::send`]; `opposite`: the other way than Settings' (Ctrl+Enter).
    fn send_following(&mut self, opposite: bool) {
        // A queued message being edited: Enter keeps it, even emptied (removed).
        if self.save_edit() {
            return;
        }
        if !self.can_send() {
            return;
        }
        // «/btw вопрос»: asked on the side, the chat does not hear it — with «Своими словами» on for a task too.
        if let Some(question) = aside::btw(self.composer.draft.text()).map(String::from) {
            if !question.is_empty() {
                // Without a chat it cannot go: the question stays typed beside the reason.
                if self.current.is_some() {
                    self.composer.draft = Draft::default();
                }
                self.aside(&question);
            }
            return;
        }
        // An answer to the task named in the composer goes to it, its files too.
        if self.reply_task_with_draft() {
            return;
        }
        // What they did not hear of a speech just silenced goes ahead of what they typed.
        self.talk_owed_now();
        if self.reply_with_draft() || self.cloud_send() {
            return;
        }
        self.drop_next();
        let text = if self.composer.draft.is_blank() {
            self.composer.draft = Draft::default();
            String::new()
        } else {
            // Chats and projects mentioned with `@` are told after the words.
            let words = self.composer.draft.take();
            let mentioned = self.mentioned(&words);
            words + &mentioned
        };
        let attachments = self.composer.attachments.take();
        self.composer.preedit.clear();
        self.status = None;
        self.note = None;
        self.scroll.stick = true;
        match self.current {
            Some(id) => {
                let follow = self.follow(opposite);
                let aside = self.take_carried(id);
                let look = self.look_before_saying(id);
                self.ask(Req::Say { id, text, attachments, follow, aside, look })
            }
            None => {
                self.starting = true;
                let project = self.new_project.clone();
                // «Повторять» chosen: a task of the dispatcher that repeats what it is told first.
                let repeat = self.repeat.new.take().map(|every| repeat::fresh(every, text.trim()));
                let parent = repeat.as_ref().and_then(|_| self.own_dispatcher());
                let (chat, effort, login, isolate) = (self.chat(), self.menu.new_effort.clone(), self.new_login, self.isolate());
                let exact = self.before_choice.is_some() && !self.inherit_task_executor;
                self.ask(Req::Start(Box::new(io::Start { exact, chat, effort, login, project, text, attachments, isolate, repeat, parent })));
            }
        }
    }

    /// A message that did not reach the service goes back to the draft:
    /// its text before whatever was typed since, its files with the rest.
    fn restore(&mut self, text: String, attachments: Vec<String>) {
        // The words alone: what `@` mentioned is told anew when it is sent again.
        let text = said::words(&text).to_string();
        if !text.is_empty() {
            let typed = if self.composer.draft.is_blank() { String::new() } else { self.composer.draft.take() };
            let joined = if typed.is_empty() { text } else { format!("{text}\n{typed}") };
            self.composer.draft = Draft::new(&joined);
        }
        for path in attachments {
            self.composer.attachments.add(path.into());
        }
    }

    /// Put `text` in the draft and send it (suggestions of an empty chat).
    pub fn say(&mut self, text: &str) {
        self.composer.draft = Draft::new(text);
        self.send();
    }

    pub fn answer(&mut self, approval: &str, decision: Decision) {
        let Some(id) = self.current else { return };
        // A program's own question takes «Разрешить» only once it could be read ([`armed`]).
        if decision != Decision::Deny && self.asks_person(approval) && !self.armed.ready(approval, std::time::Instant::now()) {
            tracing::info!(approval, "a press on a program's question before it could be read: nothing done");
            return;
        }
        if self.pending.remove(approval) {
            self.note_answered(approval);
            self.ask(Req::Answer { id, approval: approval.into(), decision });
        }
    }

    pub fn interrupt(&mut self) {
        if let Some(id) = self.current {
            self.ask(Req::Interrupt { id });
        }
    }

    /// Ask the service for the sessions again.
    pub fn refresh(&mut self) {
        self.ask(Req::List);
    }

    /// Pasted text goes in over the selection.
    pub fn insert(&mut self, text: &str) {
        self.composer.draft.paste(text);
    }

    /// Dictation: `commit` goes into the draft, `preedit` replaces the text
    /// still being recognised.
    pub fn dictate(&mut self, commit: &str, preedit: &str) {
        if !commit.is_empty() {
            self.composer.draft.paste(commit);
        }
        self.composer.preedit = preedit.to_string();
    }

    /// A key for the chat: Enter sends (or allows the approval waiting over
    /// a blank draft), Ctrl+Enter sends the other way while the agent works
    /// ([`queue`]), Shift+Enter breaks the line, Esc silences an answer
    /// read aloud, then denies the approval waiting, then stops the agent, ⌘N starts a new
    /// chat, ⌘⇧R turns «Разговор» on and off, and the rest edits the draft
    /// as a text field does (`nova_edit`), over `layout`, its lines as drawn.
    pub fn key(&mut self, key: Key, mods: Mods, layout: &dyn Layout) -> Option<Effect> {
        match key {
            Key::Char(c) if mods.cmd && nova_edit::latin(c) == 'n' => self.new_here(),
            Key::Char(c) if mods.cmd && mods.shift && nova_edit::latin(c) == 'r' => self.toggle_talk(),
            Key::Char(c) if !mods.cmd => self.composer.draft.type_text(c.encode_utf8(&mut [0; 4])),
            Key::Enter if mods.shift => self.composer.draft.type_text("\n"),
            // ⏎ over a blank draft allows what the agent waits for, if it is safe to.
            Key::Enter if self.answer_key(true) => {}
            // Ctrl+Enter: the other way than Settings' while the agent works ([`queue`]).
            Key::Enter if mods.cmd => self.send_opposite(),
            Key::Enter => self.send(),
            // Esc leaves a queued message being edited as it was, silences an
            // answer being read, then denies what the agent asks, then stops the agent.
            Key::Escape if self.cancel_edit() => {}
            Key::Escape if self.talk_escape() => {}
            Key::Escape if self.answer_key(false) => {}
            Key::Escape if self.working() => self.interrupt(),
            _ => {
                let command = nova_edit::command(key, mods)?;
                return self.composer.draft.apply(&command, layout).map(Effect::from);
            }
        }
        None
    }
}

#[cfg(test)]
mod tests {
    use std::sync::atomic::Ordering;
    use super::*;

    fn entry(seq: u64, item: Item) -> Entry {
        Entry { seq, at: 0, item }
    }
    fn text(seq: u64, id: &str, delta: &str) -> Entry {
        entry(seq, Item::Agent { event: Event::Text { id: id.into(), delta: delta.into() } })
    }
    fn approval(seq: u64, id: &str) -> Entry {
        entry(seq, Item::Agent { event: Event::Approval(Approval { id: id.into(), tool: Tool::Command { command: "ls".into(), cwd: None }, reason: None }) })
    }

    /// An app whose worker talks to nothing: requests fail quietly.
    pub(crate) fn app() -> BrainApp {
        let chat = NewChat { provider: Provider::CLAUDE, model: None, autonomy: Autonomy::Ask, cwd: "/".into(), profile: None };
        let store = Profiles::new("/nonexistent/nova-brain-test-profiles.json".into(), Arc::new(nova_agent::profiles::MemoryKeyring::default()));
        let mut a = BrainApp::with_profiles("/nonexistent/nova-brain-test.sock".into(), chat, std::sync::Arc::new(|| {}), store);
        a.current = Some(7);
        a
    }

    #[test]
    fn pieces_join_and_replays_are_not_doubled() {
        let mut a = app();
        a.on_entry(7, entry(1, Item::user("hi")));
        a.on_entry(7, text(2, "m", "Hel"));
        a.on_entry(7, text(2, "m", "lo"));
        a.on_entry(7, text(1, "x", "old"));
        a.on_entry(9, text(3, "m", "other session"));
        assert_eq!(a.transcript.len(), 2);
        assert_eq!(a.transcript[1].item, Item::Agent { event: Event::Text { id: "m".into(), delta: "Hello".into() } });
    }

    #[test]
    fn a_reconnect_keeps_the_transcript_and_takes_the_last_entry_again_whole() {
        let mut a = app();
        a.on_entry(7, entry(1, Item::user("hi")));
        a.on_entry(7, text(2, "m", "Hel"));
        a.composer.draft.paste("typing");
        assert_eq!(a.seen.load(Ordering::Relaxed), 2);
        // The worker asks for the entries after seq 1: entry 2 comes whole,
        // on the new connection, maybe before the window looks.
        let (tx, entries) = std::sync::mpsc::channel();
        tx.send((7, text(2, "m", "Hello"))).unwrap();
        tx.send((7, text(3, "n", "!"))).unwrap();
        a.on_res(Res::Connected { entries, pushes: std::sync::mpsc::channel().1, reset: Some((7, 1)), rewound: false });
        assert_eq!((a.transcript.len(), a.seen.load(Ordering::Relaxed)), (1, 1));
        a.pump();
        let texts: Vec<&str> = a.transcript.iter().filter_map(|e| e.item.piece().map(|p| p.2)).collect();
        assert_eq!(texts, ["Hello", "!"]);
        assert_eq!((a.composer.draft.text(), a.transcript.len()), ("typing", 3), "the draft and the earlier entries stay");
    }

    #[test]
    fn only_new_or_listed_approvals_wait() {
        let mut a = app();
        a.on_entry(7, approval(1, "old"));
        a.on_entry(7, entry(2, Item::Answered { approval: "old".into(), decision: Decision::Allow }));
        a.on_entry(7, approval(3, "stale"));
        a.on_res(Res::Attached { id: 7, last_seq: 3, pending: vec![] });
        a.on_entry(7, approval(4, "new"));
        a.update_pending();
        assert_eq!(a.pending, HashSet::from(["new".to_string()]));
        a.answer("new", Decision::Deny);
        a.update_pending();
        assert!(a.pending.is_empty(), "answered here: no second answer");
    }

    /// #1506: a press that lands on a program's question as soon as it is shown allows nothing.
    #[test]
    fn a_programs_question_is_not_allowed_before_it_could_be_read() {
        let mut a = app();
        let asked = a.tap_requests();
        let schema = serde_json::json!({"type": "object", "properties": {"confirm": {"type": "boolean"}}});
        let (tool, _) = crate::elicit::confirmation("tg", "Отправить в «Избранное» от вашего имени?\n\nпроверка", "form", &schema).unwrap();
        a.on_res(Res::Attached { id: 7, last_seq: 0, pending: vec![] });
        a.on_entry(7, entry(1, Item::Agent { event: Event::Approval(crate::Approval { id: "e1".into(), tool, reason: None }) }));
        a.on_entry(7, approval(2, "c1"));
        a.update_pending();
        a.answer("e1", Decision::Allow);
        a.answer("c1", Decision::Allow);
        let sent = |asked: &std::sync::mpsc::Receiver<io::Asked>| -> Vec<(String, Decision)> {
            asked.try_iter().filter_map(|(r, _)| match r { Req::Answer { approval, decision, .. } => Some((approval, decision)), _ => None }).collect()
        };
        assert_eq!(sent(&asked), [("c1".to_string(), Decision::Allow)], "a command's card as ever; the question waits");
        assert!(a.pending.contains("e1"), "still waiting for a press once it is read");
        a.answer("e1", Decision::Deny);
        assert_eq!(sent(&asked), [("e1".to_string(), Decision::Deny)], "refusing is never held back");
    }

    /// 2026-11-14: after a restart of the service its new `archive-1` met
    /// the answered `archive-1` of an earlier card in the dispatcher's chat,
    /// and the card for tasks 341 and 365 read as answered — never shown.
    #[test]
    fn a_new_card_with_an_old_cards_id_waits() {
        let mut a = app();
        a.on_entry(7, approval(1, "archive-1"));
        a.on_entry(7, entry(2, Item::Answered { approval: "archive-1".into(), decision: Decision::Allow }));
        a.on_entry(7, approval(3, "archive-1"));
        a.on_res(Res::Attached { id: 7, last_seq: 3, pending: vec!["archive-1".into()] });
        a.update_pending();
        assert!(a.waits("archive-1", 3) && !a.waits("archive-1", 1), "the new card waits, the old one is done");
        assert_eq!((a.answer_of("archive-1", 1), a.answer_of("archive-1", 3)), (Some(Decision::Allow), None));
        assert_eq!(a.waiting().map(|w| w.id.as_str()), Some("archive-1"));
        a.answer("archive-1", Decision::Allow);
        a.update_pending();
        assert!(a.pending.is_empty(), "answered here");
        // The CLI restarts and asks again under the same id: a new card.
        a.on_entry(7, approval(4, "archive-1"));
        a.update_pending();
        assert!(a.waits("archive-1", 4), "an answer given here is to its own card only");
    }

    /// #1102: a dispatcher's ask to archive is answered by the user after
    /// the dispatcher's turn ended; the CLI's own question ends with it.
    #[test]
    fn a_dispatchers_ask_to_archive_stays_answerable_after_its_turn() {
        let mut a = app();
        a.on_res(Res::Attached { id: 7, last_seq: 0, pending: vec![] });
        a.on_entry(7, approval(1, "toolu_1"));
        a.on_entry(7, approval(2, "archive-3"));
        a.on_entry(7, entry(3, Item::Agent { event: Event::TurnFinished { ok: true, error: None } }));
        a.update_pending();
        assert_eq!(a.pending, HashSet::from(["archive-3".to_string()]));
    }

    #[test]
    fn a_new_session_takes_entries_that_came_before_its_id() {
        let mut a = app();
        a.start_new(Some("/home".into()));
        a.composer.draft.paste("Поставь Docker");
        a.send();
        assert!(a.starting && a.composer.draft.is_blank());
        a.on_entry(12, entry(1, Item::user("Поставь Docker")));
        a.on_res(Res::Created(12));
        assert_eq!((a.current, a.transcript.len(), a.starting), (Some(12), 1, false));
        assert_eq!(a.new_chat.cwd, "/home");
    }

    #[test]
    fn a_new_chat_keeps_its_explicit_target_when_the_profile_is_deleted() {
        use profiles::ApiKind;
        let mut a = app();
        a.current = None;
        let p = Profile { aliases: Vec::new(), window: None, name: "vLLM".into(), kind: ApiKind::OpenAi, base_url: "http://gpu:8000/v1".into(), model: Some("qwen3".into()), runner: Default::default() };
        a.profiles.done(Done::Listed(Ok(vec![p])));
        assert_eq!(a.runs_on(), "Claude", "the subscription of Settings");
        a.choose(Some("vLLM"));
        let chat = a.chat();
        assert_eq!((chat.provider, chat.model.as_deref(), chat.profile.as_deref(), chat.cwd.as_str()), (Provider::CODEX, Some("qwen3"), Some("vLLM"), "/"));
        assert_eq!(a.runs_on(), "vLLM");
        a.done.0.send(Done::Deleted(Ok("vLLM".into()))).unwrap();
        a.done.0.send(Done::Listed(Ok(vec![]))).unwrap();
        a.pump();
        assert_eq!(a.chat().profile.as_deref(), Some("vLLM"));
        assert!(a.whos().iter().any(|w| w.on && w.why_not.is_some()), "the missing profile stays visible until replaced");
        a.sessions.push(SessionInfo { goal: None, talk: false, remote: None, account: None, id: 7, provider: Provider::CLAUDE, cwd: "/".into(), model: None, autonomy: Autonomy::Ask, effort: None, profile: Some("Шлюз".into()), title: String::new(), state: State::Idle, agent_session: None, created: 0, updated: 0, plan: None, role: Default::default(), parent: None, voice_of: None, project: None, rest: false, repeat: None, queued: Vec::new(), queue_held: false, judging: 0, snoozed: None, person_at: None, resume_at: None, legs: Vec::new(), handing: None, compaction: None, past_only: false, user_desk: None, asks: None, autopilot: false });
        a.current = Some(7);
        assert_eq!(a.runs_on(), "Шлюз", "a session names its profile");
    }

    #[test]
    fn files_go_with_the_message_and_alone_too() {
        let mut a = app();
        let dir = std::env::temp_dir().join(format!("nova-brain-attach-{}", std::process::id()));
        a.set_pastes_dir(dir.clone());
        assert!(!a.can_send(), "nothing to send");
        a.attach_files(vec!["/home/u/notes.txt".into()]);
        a.paste_image("image/png", b"\x89PNG".to_vec());
        assert!(!a.can_send(), "the pasted picture is still being written");
        let until = std::time::Instant::now() + std::time::Duration::from_secs(5);
        while a.composer.attachments.writing() && std::time::Instant::now() < until {
            a.pump();
            std::thread::sleep(std::time::Duration::from_millis(5));
        }
        let list = a.composer.attachments.list().to_vec();
        assert_eq!(list.len(), 2);
        assert_eq!(list[1].kind, attach::Kind::Image);
        assert!(list[1].path.starts_with(&dir) && list[1].path.extension().is_some_and(|e| e == "png"));
        // A lost connection keeps the draft's files.
        a.on_res(Res::Connected { entries: std::sync::mpsc::channel().1, pushes: std::sync::mpsc::channel().1, reset: Some((7, 0)), rewound: true });
        assert_eq!(a.composer.attachments.list().len(), 2);
        a.composer.attachments.remove(0);
        assert!(a.can_send(), "a picture alone is a message");
        a.send();
        assert!(a.composer.attachments.is_empty() && a.composer.draft.is_blank(), "sent: the draft is empty");
        let _ = std::fs::remove_dir_all(dir);
    }

    #[test]
    fn a_message_that_did_not_go_comes_back_to_the_draft() {
        let mut a = app();
        a.composer.draft.paste("собери проект");
        a.attach_files(vec!["/home/u/log.txt".into()]);
        a.send();
        assert!(a.composer.draft.is_blank() && a.composer.attachments.is_empty());
        a.composer.draft.paste("и тесты");
        a.on_res(Res::Unsent { text: "собери проект".into(), attachments: vec!["/home/u/log.txt".into()] });
        a.on_res(Res::Failed("Служба помощника не запущена".into()));
        assert_eq!(a.composer.draft.text(), "собери проект\nи тесты", "what was typed since stays after it");
        assert_eq!(a.composer.attachments.list().iter().map(|f| f.path.to_str().unwrap()).collect::<Vec<_>>(), ["/home/u/log.txt"]);
        assert!(a.status.is_some() && a.can_send());
    }

    #[test]
    fn keys_edit_send_and_paste() {
        let mut a = app();
        let cmd = Mods { cmd: true, ..Mods::default() };
        let key = |a: &mut BrainApp, k, m| {
            let lines = Lines::plain(a.composer.draft.text());
            a.key(k, m, &lines)
        };
        assert_eq!(key(&mut a, Key::Char('v'), cmd), Some(Effect::Paste));
        key(&mut a, Key::Char('l'), Mods::default());
        key(&mut a, Key::Char('s'), Mods::default());
        key(&mut a, Key::Enter, Mods { shift: true, ..Mods::default() });
        key(&mut a, Key::Char('x'), Mods::default());
        assert_eq!(a.composer.draft.text(), "ls\nx");
        // ⌘A on a Russian layout, then ⌘C and typing over the selection.
        key(&mut a, Key::Char('ф'), cmd);
        assert_eq!(key(&mut a, Key::Char('c'), cmd), Some(Effect::Copy("ls\nx".into())));
        key(&mut a, Key::Char('p'), Mods::default());
        key(&mut a, Key::Char('s'), Mods::default());
        assert_eq!(a.composer.draft.text(), "ps");
        key(&mut a, Key::Char('z'), cmd);
        assert_eq!(a.composer.draft.text(), "ls\nx", "⌘Z brings the text back");
        assert_eq!(key(&mut a, Key::Char('q'), cmd), None, "a shortcut nobody has");
        key(&mut a, Key::Enter, Mods::default());
        assert!(a.composer.draft.is_blank(), "Enter sends");
    }

    /// Ratchet on the window's model, as `the_whole_state_does_not_grow` in
    /// nova-comp: how many public fields `BrainApp` has. The window
    /// (nova-brain-app) reaches into them directly, so each new one is one
    /// more place whose invariant only the callers keep. It only goes
    /// down: new state gets a type of its own behind a field `BrainApp`
    /// already has (as `profiles`, `forge`, `talk`) or a private field with
    /// methods; a change that folds a field away lowers the number here.
    const PUB_FIELDS: usize = 31;

    #[test]
    fn the_window_model_does_not_grow() {
        let lib = include_str!("lib.rs");
        let body = lib.split("pub struct BrainApp {").nth(1).and_then(|b| b.split("\n}").next()).expect("the struct");
        let fields = body.lines().filter(|l| l.starts_with("    pub ") && l.contains(':')).count();
        assert!(fields <= PUB_FIELDS, "BrainApp has {fields} public fields, at most {PUB_FIELDS}: give the new state a type of its own behind a field it has");
        if fields < PUB_FIELDS {
            println!("BrainApp narrowed to {fields} public fields: lower PUB_FIELDS to that");
        }
    }

    /// Ревью-2: «/btw вопрос» без открытого чата не может уйти, и вопрос
    /// не должен пропадать из поля ввода вместе с отказом.
    #[test]
    fn review2_btw_without_a_chat_keeps_the_question_in_the_draft() {
        let mut a = app();
        a.current = None;
        a.composer.draft = Draft::new("/btw что такое PTY?");
        a.send();
        assert!(a.status.is_some(), "told it needs a chat");
        assert_eq!(a.composer.draft.text(), "/btw что такое PTY?", "the typed question is kept");
    }

    /// Ревью-2: чат, выбранный в боковой панели, пока новый чат ещё
    /// создаётся, остаётся выбранным, а не перебивается ответом `Created`.
    #[test]
    fn review2_a_chat_picked_while_a_new_one_starts_stays_picked() {
        let mut a = app();
        a.current = None;
        a.composer.draft.paste("Поставь Docker");
        a.send();
        assert!(a.starting);
        a.select(5);
        assert_eq!(a.current, Some(5));
        // The worker made the new chat (it had the Start before the click's Attach).
        a.on_res(Res::Created(9));
        assert_eq!(a.current, Some(5), "the user's click is not undone by the new chat's id");
    }

    fn review2_chat(id: u64) -> SessionInfo {
        let mut i: SessionInfo = serde_json::from_str(&format!(r#"{{"id":{id},"provider":"claude","cwd":"/p","state":"idle"}}"#)).unwrap();
        (i.title, i.updated) = (format!("Чат {id}"), 1_800_000_000_000 - id as i64);
        i
    }

    /// Ревью-2: Ctrl+Tab над страницей «Задачи» показывает следующий чат, а
    /// не переключает его невидимо под страницей.
    #[test]
    fn review2_ctrl_tab_over_the_tasks_page_shows_the_chat_it_goes_to() {
        let mut a = app();
        a.sessions = vec![review2_chat(3), review2_chat(4)];
        a.select(3);
        a.open_tasks_page();
        a.step_chat(&crate::tree::Clock { now_ms: 1_800_000_000_000, offset_s: 0 }, false);
        assert!(a.current == Some(3) || !a.tasks_page_open(),
            "the chat changed to {:?} under the still open «Задачи» page", a.current);
    }

}
