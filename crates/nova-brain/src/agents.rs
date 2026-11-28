// SPDX-License-Identifier: FSL-1.1-ALv2
// Copyright (c) 2026 Sergey Nemesh <snemesh@gmail.com>
//! The agents a new chat can run on, as the model chip's «Агент ›» lists
//! them (Claude Code lets a chat pick its model; NovaOS also its agent):
//! every adapter of the registry (`nova_agent::providers::all` — the
//! built-in CLIs and the ACP agents of `agents.json`), in its order, each
//! with whether it is installed and signed in. Whether is asked of the CLIs
//! themselves (`nova_agent::detect::all`, which runs each one) on a thread
//! of its own each time the menu opens on a new chat, so a CLI installed or
//! signed in since shows at once. The window asks too as it opens, as it
//! comes forward while the chat's subscription is signed out (the user may
//! have signed in meanwhile), and when a turn ends on «Not logged in»: the
//! composer then says so with «Войти» before anything is sent.
//!
//! The subscriptions of the CLIs' own (`nova_agent::accounts`) are read on
//! the same thread, each asked who is signed in in its folder, for «Кто
//! делает» ([`crate::who`]).
//!
//! A choice is the new chat's alone: the next new chat starts from
//! Settings' role «Чаты» again, and Settings are not written. An open
//! chat's agent is its session's ([`nova_agent::wire::SessionInfo::provider`])
//! and is not changed, as Claude Code does not move a chat to another CLI.

use crate::{BrainApp, Provider, Waker};
use nova_agent::{accounts::Account, detect::Status};
use std::sync::{
    mpsc::{self, Receiver, Sender},
    Arc,
};

/// Asks every CLI how it is (tests give a stand-in).
pub type Loader = Arc<dyn Fn() -> Vec<Status> + Send + Sync>;

/// Reads the subscriptions and asks each how it is (tests give a stand-in).
pub type LoginsLoader = Arc<dyn Fn() -> Logins + Send + Sync>;

/// The subscriptions of the CLIs' own, as last read.
#[derive(Debug, Clone, Default, PartialEq)]
pub struct Logins {
    /// Each with who is signed in to it, in the order they were added.
    pub list: Vec<(Account, Status)>,
    /// The subscription new chats of a CLI start on; none listed: the
    /// user's own login.
    pub main: Vec<(Provider, u32)>,
    /// The user's names for the CLIs' own logins, those that have one.
    pub own: Vec<(Provider, String)>,
}

impl Logins {
    /// The user's: `accounts.json`, each asked at once.
    pub fn read() -> Logins {
        let file = nova_agent::accounts::Accounts::user();
        let list = file.list().unwrap_or_default();
        let mut main: Vec<(Provider, u32)> = Vec::new();
        for p in list.iter().map(|a| a.provider) {
            if let Ok(Some(id)) = file.main_of(p).inspect_err(|error| tracing::warn!(%error, "the main subscription is not read")) {
                if !main.contains(&(p, id)) {
                    main.push((p, id));
                }
            }
        }
        let own = file.own_names().unwrap_or_default();
        Logins { list: nova_agent::accounts::statuses(list), main, own }
    }

    /// `provider`'s subscriptions of its own.
    pub fn of(&self, provider: Provider) -> impl Iterator<Item = &(Account, Status)> {
        self.list.iter().filter(move |(a, _)| a.provider == provider)
    }

    /// The subscription new chats of `provider` start on.
    pub fn main_of(&self, provider: Provider) -> Option<u32> {
        self.main.iter().find(|(p, _)| *p == provider).map(|(_, id)| *id)
    }

    /// `provider`'s own login as the user named it: «Claude · Личная»,
    /// else the CLI's name.
    pub fn own_label(&self, provider: Provider) -> String {
        match self.own.iter().find(|(p, _)| *p == provider) {
            Some((_, name)) => format!("{} · {name}", provider.label()),
            None => provider.label().to_string(),
        }
    }

    /// Subscription `id`'s name; `None`: not listed.
    pub fn name(&self, id: u32) -> Option<&str> {
        self.list.iter().find(|(a, _)| a.id == id).map(|(a, _)| a.name.as_str())
    }
}

/// How an agent is, as last asked.
#[derive(Debug, Clone, Copy, PartialEq, Eq)]
pub enum Ready {
    /// Not asked yet, or the answer is on its way.
    Checking,
    Yes,
    /// Its program is nowhere on `PATH` or in `~/.local/bin`.
    Missing,
    SignedOut,
    /// It did not answer (`nova_agent::providers::STATUS_WAIT`) or did not
    /// start: it may still work, so it can be picked.
    Silent,
}

/// One agent of the list.
#[derive(Debug, Clone, PartialEq)]
pub struct Agent {
    pub provider: Provider,
    pub ready: Ready,
}

impl Agent {
    /// Its name for people, as its adapter says («Claude», «OpenCode»).
    pub fn label(&self) -> &'static str {
        self.provider.label()
    }

    /// A chat can start on it: it is installed and not known to be
    /// signed out (one being asked can be picked; its start says).
    pub fn usable(&self) -> bool {
        !matches!(self.ready, Ready::Missing | Ready::SignedOut)
    }

    /// A model server needs its CLI installed. The profile supplies its own credentials.
    pub fn server_unavailable(&self) -> Option<String> {
        if self.ready == Ready::Missing { self.hint() } else { None }
    }

    /// What to do before it can run, for a row that is not usable.
    pub fn hint(&self) -> Option<String> {
        let adapter = self.provider.adapter();
        match self.ready {
            Ready::Missing => Some(match adapter.and_then(|a| a.install_hint()) {
                Some(cmd) => crate::words::chat::not_installed(cmd),
                None => crate::words::chat::no_program(self.provider.program()),
            }),
            Ready::SignedOut => Some(match adapter.and_then(|a| a.login_hint()) {
                Some(cmd) => crate::words::chat::signed_out_do(cmd),
                None => crate::words::chat::signed_out().into(),
            }),
            Ready::Silent => Some(crate::words::chat::silent().into()),
            Ready::Checking | Ready::Yes => None,
        }
    }
}

/// Whether a turn's error is the CLI's «Not logged in · Please run /login»
/// (Claude Code) or «Not logged in» (Codex).
pub fn says_signed_out(error: &str) -> bool {
    error.to_lowercase().contains("not logged in")
}

/// One answer of the asking thread: the CLIs, then the subscriptions.
type Told = (Vec<Status>, Logins);

/// The list and its asking.
pub struct Agents {
    /// The last answers; empty before the first.
    told: Vec<Status>,
    /// The subscriptions, as last read with the answers.
    logins: Logins,
    asking: bool,
    done: (Sender<Told>, Receiver<Told>),
    loader: Loader,
    logins_loader: LoginsLoader,
}

impl Default for Agents {
    fn default() -> Self {
        let (loader, logins_loader) = (Arc::new(nova_agent::detect::all), Arc::new(Logins::read));
        Self { told: Vec::new(), logins: Logins::default(), asking: false, done: mpsc::channel(), loader, logins_loader }
    }
}

impl Agents {
    /// Ask with `loader` from now on, with no subscriptions of their own
    /// unless [`Agents::set_logins_loader`] gives them (a stand-in never
    /// reads the user's).
    pub fn set_loader(&mut self, loader: Loader) {
        self.loader = loader;
        self.logins_loader = Arc::new(Logins::default);
        self.told.clear();
        self.logins = Logins::default();
        self.done = mpsc::channel();
        self.asking = false;
    }

    /// Read the subscriptions with `loader` from now on.
    pub fn set_logins_loader(&mut self, loader: LoginsLoader) {
        self.logins_loader = loader;
    }

    /// The subscriptions of the CLIs' own, as last read.
    pub fn logins(&self) -> &Logins {
        &self.logins
    }

    /// Every agent of the registry, as last told.
    pub fn list(&self) -> Vec<Agent> {
        nova_agent::providers::all().into_iter().map(|a| self.agent(a.id())).collect()
    }

    /// `provider` as last told; one the registry has no adapter for is
    /// missing (a journal's CLI removed since).
    pub fn agent(&self, provider: Provider) -> Agent {
        let ready = match self.told.iter().find(|s| s.provider == provider) {
            _ if provider.adapter().is_none() => Ready::Missing,
            None => Ready::Checking,
            Some(s) if s.program.is_none() => Ready::Missing,
            Some(s) if s.error.is_some() => Ready::Silent,
            Some(s) if !s.signed_in => Ready::SignedOut,
            Some(_) => Ready::Yes,
        };
        Agent { provider, ready }
    }

    /// Ask the CLIs again, unless an answer is on its way: one thread, which
    /// runs them all at once and ends with its answer.
    pub(crate) fn ask(&mut self, wake: &Waker) {
        if self.asking {
            return;
        }
        let (tx, loader, logins, wake) = (self.done.0.clone(), self.loader.clone(), self.logins_loader.clone(), wake.clone());
        let spawned = nova_jobs::spawn("nova-brain-agents", wake, move || {
            // The subscriptions are asked beside the CLIs, not after them.
            let read = std::thread::Builder::new().name("nova-brain-logins".into()).spawn(move || logins());
            let told = loader();
            let logins = read.ok().and_then(|t| t.join().ok()).unwrap_or_default();
            let _ = tx.send((told, logins));
        });
        match spawned {
            Ok(_) => self.asking = true,
            // Not asked: the rows stay «being checked» and can be picked.
            Err(err) => tracing::error!(%err, "cannot ask the agents how they are"),
        }
    }

    /// No answer came yet.
    pub fn unknown(&self) -> bool {
        self.told.is_empty()
    }

    /// Take in an answer. True when one came.
    pub(crate) fn take(&mut self) -> bool {
        let mut got = false;
        while let Ok((told, logins)) = self.done.1.try_recv() {
            self.told = told;
            self.logins = logins;
            self.asking = false;
            got = true;
        }
        got
    }
}

impl BrainApp {
    /// The shown chat's agent, else the next new chat's.
    pub fn agent(&self) -> Agent {
        self.menu.agents.agent(self.menu_provider())
    }

    /// The shown chat (else the next new one) runs on a CLI's subscription
    /// the CLI says is signed out: that agent, for the composer's «Войти».
    pub fn signed_out(&self) -> Option<Agent> {
        let (provider, profile) = self.who_now();
        if profile.is_some() { return None }
        let mut agent = self.menu.agents.agent(provider);
        if let Some(id) = self.who_login() {
            let (_, status) = self.menu.agents.logins().of(provider).find(|(a, _)| a.id == id)?;
            if status.signed_in { return None }
            agent.ready = Ready::SignedOut;
        }
        (agent.ready == Ready::SignedOut).then_some(agent)
    }

    /// The window opened or came forward: ask the CLIs how they are when
    /// nothing is known yet, or when the chat's subscription was signed
    /// out (a sign-in since shows at once); otherwise nothing is run.
    pub fn recheck_sign_in(&mut self) {
        if self.menu.agents.unknown() || self.signed_out().is_some() {
            self.menu.agents.ask(&self.wake);
        }
    }

    /// «Войти» of Claude Code: it signs in in a terminal, as Settings →
    /// Аккаунты's «Войти» does; back in the window,
    /// [`BrainApp::recheck_sign_in`] sees the sign-in.
    pub fn sign_in_claude(&mut self) {
        use nova_ipc::{AccountsAction, SettingsAction};
        self.ask_desk(nova_ipc::Request::SettingsAction { action: SettingsAction::from(AccountsAction::SignIn) });
    }

    /// The agent can be chosen here: a new chat, before its first message.
    pub fn can_pick_agent(&self) -> bool {
        self.current.is_none() && !self.starting
    }

    /// Run the new chat on `provider` with `model` (Settings' «Чаты» model
    /// of that CLI; `None`: its default) and its own effort. Only this
    /// chat: the next one starts from Settings again ([`BrainApp::start_new`]),
    /// and Settings are not written. A chosen LLM profile gives way, as its
    /// CLI is the profile's.
    pub fn pick_agent(&mut self, provider: Provider, model: Option<String>) {
        self.menu.open = false;
        if !self.can_pick_agent() || (provider == self.chat().provider && self.chosen.is_none()) {
            return;
        }
        self.inherit_task_executor = false;
        if self.before_choice.is_none() {
            self.before_choice = Some((self.new_chat.clone(), self.menu.new_effort.clone(), self.chosen.clone()));
        }
        self.chosen = None;
        self.new_chat.provider = provider;
        self.new_chat.model = model;
        self.menu.new_effort = None;
    }
}

#[cfg(test)]
mod tests {
    use super::*;
    use crate::{Autonomy, NewChat};
    use std::path::PathBuf;

    fn app() -> BrainApp {
        let chat = NewChat { provider: Provider::CLAUDE, model: Some("opus".into()), autonomy: Autonomy::Ask, cwd: "/p".into(), profile: None };
        BrainApp::new("/nonexistent/nova-brain-agents.sock".into(), chat, Arc::new(|| {}))
    }

    fn status(provider: Provider, installed: bool, signed_in: bool) -> Status {
        Status { provider, program: installed.then(|| PathBuf::from("/bin/true")), signed_in, account: String::new(), error: None }
    }

    /// The agents' answer, once the window's jobs are done.
    fn answered(a: &mut BrainApp) {
        nova_jobs::rest(&a.wake);
        assert!(a.menu.agents.take(), "the agents answer");
    }

    #[test]
    fn the_new_chats_agent_is_settings_until_one_is_picked() {
        let a = app();
        assert_eq!(a.chat().provider, Provider::CLAUDE, "Settings' role «Чаты»");
        assert_eq!(a.agent().provider, Provider::CLAUDE);
        assert!(a.can_pick_agent());
    }

    #[test]
    fn a_picked_agent_goes_to_the_new_chat_alone() {
        let mut a = app();
        a.menu.new_effort = Some("high".into());
        a.pick_agent(Provider::CODEX, Some("gpt-5".into()));
        let chat = a.chat();
        assert_eq!((chat.provider, chat.model.as_deref(), a.menu.new_effort.as_deref()), (Provider::CODEX, Some("gpt-5"), None), "its own model and effort");
        assert_eq!(chat.cwd, "/p", "the folder stays");
        // Settings change meanwhile: this chat keeps the pick, the next takes them.
        a.settings_chat(NewChat { provider: Provider::CLAUDE, model: Some("sonnet".into()), autonomy: Autonomy::Ask, cwd: "/x".into(), profile: None });
        assert_eq!(a.chat().provider, Provider::CODEX, "the pick holds");
        a.start_new(None);
        let next = a.chat();
        assert_eq!((next.provider, next.model.as_deref(), a.menu.new_effort.as_deref()), (Provider::CLAUDE, Some("sonnet"), Some("high")), "the next chat: Settings again");
    }

    #[test]
    fn an_open_chats_agent_is_its_sessions() {
        use crate::{SessionInfo, State};
        let mut a = app();
        let s = SessionInfo { goal: None, talk: false, remote: None, account: None, id: 3, provider: Provider::CODEX, cwd: "/".into(), model: None, autonomy: Autonomy::Ask, effort: None, profile: None, title: String::new(), state: State::Idle, agent_session: None, created: 0, updated: 0, plan: None, role: Default::default(), parent: None, voice_of: None, project: None, rest: false, repeat: None, queued: Vec::new(), queue_held: false, judging: 0, snoozed: None, person_at: None, resume_at: None, legs: Vec::new(), handing: None, compaction: None, past_only: false, user_desk: None, asks: None, autopilot: false };
        a.sessions = vec![s];
        a.current = Some(3);
        assert_eq!(a.agent().provider, Provider::CODEX);
        assert!(!a.can_pick_agent());
        a.pick_agent(Provider::CLAUDE, None);
        assert_eq!((a.agent().provider, a.new_chat.provider), (Provider::CODEX, Provider::CLAUDE), "nothing changes");
    }

    #[test]
    fn the_list_says_which_can_run_and_how_to_get_the_others() {
        let mut a = app();
        a.menu.agents.set_loader(Arc::new(|| vec![status(Provider::CLAUDE, true, true), status(Provider::CODEX, false, false)]));
        let list = a.menu.agents.list();
        assert_eq!(list.iter().take(2).map(|g| g.provider).collect::<Vec<_>>(), [Provider::CLAUDE, Provider::CODEX], "the registry's order");
        assert!(list.iter().all(|g| g.ready == Ready::Checking), "not asked yet");
        a.toggle_menu();
        answered(&mut a);
        let claude = a.menu.agents.agent(Provider::CLAUDE);
        assert_eq!((claude.ready, claude.usable(), claude.hint()), (Ready::Yes, true, None));
        let codex = a.menu.agents.agent(Provider::CODEX);
        assert_eq!((codex.ready, codex.usable()), (Ready::Missing, false));
        assert_eq!(codex.hint().as_deref(), Some("Не установлен: curl -fsSL https://chatgpt.com/codex/install.sh | sh"));
        let out = Agent { provider: Provider::CLAUDE, ready: Ready::SignedOut };
        assert_eq!((out.usable(), out.hint().as_deref()), (false, Some("Не выполнен вход: claude auth login")));
        let gone = a.menu.agents.agent(Provider::named("gone-agent"));
        assert_eq!((gone.ready, gone.label()), (Ready::Missing, "gone-agent"), "an agent no longer known");
    }

    #[test]
    fn the_agents_are_asked_only_as_a_new_chats_menu_opens() {
        use std::sync::atomic::{AtomicUsize, Ordering};
        let mut a = app();
        let asked = Arc::new(AtomicUsize::new(0));
        let counted = asked.clone();
        a.menu.agents.set_loader(Arc::new(move || {
            counted.fetch_add(1, Ordering::SeqCst);
            Vec::new()
        }));
        a.toggle_chip(crate::models::Chip::Mode);
        assert_eq!(asked.load(Ordering::SeqCst), 0, "another chip's menu asks nothing");
        a.toggle_menu();
        answered(&mut a);
        a.toggle_menu();
        assert_eq!(asked.load(Ordering::SeqCst), 1, "closing asks nothing");
        a.toggle_menu();
        answered(&mut a);
        assert_eq!(asked.load(Ordering::SeqCst), 2, "opened again: asked again, a CLI may be in since");
    }

    /// The first message of a chat on a picked agent creates its session on
    /// that agent: what the service is asked, over a socket of its own.
    #[test]
    fn the_picked_agent_goes_to_the_services_create() {
        use nova_agent::wire::{Message, Request};
        use std::io::{BufRead, BufReader, Write};
        let dir = std::env::temp_dir().join(format!("nova-brain-agents-{}", std::process::id()));
        let _ = std::fs::remove_dir_all(&dir);
        std::fs::create_dir_all(&dir).unwrap();
        let socket = dir.join("agent.sock");
        let listener = std::os::unix::net::UnixListener::bind(&socket).unwrap();
        let (tx, created) = mpsc::channel();
        std::thread::spawn(move || {
            for stream in listener.incoming() {
                let Ok(stream) = stream else { return };
                let tx = tx.clone();
                std::thread::spawn(move || {
                    let mut out = stream.try_clone().unwrap();
                    for line in BufReader::new(stream).lines().map_while(Result::ok) {
                        let reply = match serde_json::from_str(&line).unwrap() {
                            Request::List => Message::Sessions { sessions: vec![], limits: vec![] },
                            create @ Request::CreateOn(_) => {
                                let _ = tx.send(create);
                                Message::Created { id: 9 }
                            }
                            _ => Message::Ok,
                        };
                        if writeln!(out, "{}", serde_json::to_string(&reply).unwrap()).is_err() {
                            return;
                        }
                    }
                });
            }
        });
        let chat = NewChat { provider: Provider::CLAUDE, model: Some("opus".into()), autonomy: Autonomy::Ask, cwd: "/p".into(), profile: None };
        let mut a = BrainApp::new(socket, chat, Arc::new(|| {}));
        a.pick_agent(Provider::CODEX, Some("gpt-5".into()));
        a.insert("привет");
        a.send();
        let create = created.recv_timeout(std::time::Duration::from_secs(30)).expect("the service is asked to create");
        let Request::CreateOn(nova_agent::wire::ChatOn { provider, model, cwd, .. }) = create else { unreachable!() };
        assert_eq!((provider, model.as_deref(), cwd.as_str()), (Provider::CODEX, Some("gpt-5"), "/p"));
        let _ = std::fs::remove_dir_all(&dir);
    }
}
