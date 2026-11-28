// SPDX-License-Identifier: FSL-1.1-ALv2
// Copyright (c) 2026 Sergey Nemesh <snemesh@gmail.com>
//! A hub for tests: stand-in agents, one client, and a clock the test moves.

use super::{Agent, Hub, Resolver, Starter};
use crate::{
    actor::{self, Msg},
    journal::Store,
    server::Client,
};
use nova_agent::{
    roles::RoleModels,
    wire::{Entry, Message, Request},
    ApiKind, Approval, Autonomy, Config, Decision, Endpoint, Event, Picture, Provider, Secret, Tool,
};
use std::{
    io,
    path::PathBuf,
    sync::{
        mpsc::{self, Receiver, Sender},
        Arc, Mutex,
    },
    time::{Duration, Instant},
};

/// How long the test world waits on threads' messages between looks at
/// the hub's answer (see [`World::ask`]): a step of the wait, not its limit.
const INBOX_STEP: Duration = Duration::from_millis(5);

/// How long the test world waits for the hub's answer or a thread's
/// message: the hub answers from memory at once, so the limit only catches
/// a broken test, which then fails here saying what never came.
const WAIT: Duration = Duration::from_secs(5);

/// What the stand-in agents were told, and a way to make them speak.
#[derive(Default)]
pub struct Fakes {
    pub configs: Vec<Config>,
    /// Event-driven startup barrier for socket tests with a detached actor.
    pub starts: Option<Sender<usize>>,
    pub said: Vec<String>,
    pub said_event: Option<Sender<String>>,
    /// How many messages were said in all when each agent started: one is
    /// told once [`Fakes::said`] grows past its number.
    pub said_at_start: Vec<usize>,
    /// The pictures of each message that had any: path and media type.
    pub pictures: Vec<Vec<(PathBuf, &'static str)>>,
    pub answers: Vec<(String, Decision)>,
    /// Questions answered with options ([`Agent::reply`]).
    pub replies: Vec<(String, Vec<String>)>,
    pub speak: Option<Sender<Event>>,
    /// The next this many messages fail as if the CLI had died.
    pub fail: usize,
    /// The process of the agents started from now on.
    pub pid: Option<u32>,
    /// Every agent's way to speak, the oldest first.
    pub voices: Vec<Sender<Event>>,
    /// The commands every agent has running under it.
    pub commands: usize,
    /// How many times an agent was asked for its commands: each is a read
    /// of `/proc` for a real CLI (#1854).
    pub commands_asked: usize,
    /// The agents read nothing: every write is refused as by a CLI that
    /// does not read its input.
    pub stuck: bool,
    /// What the agents were asked besides messages ([`Agent::control`]).
    pub controls: Vec<nova_agent::Control>,
    /// Messages steered into a running turn ([`Agent::steer`]).
    pub steered: Vec<String>,
    /// The agents cannot steer, as a CLI without it.
    pub no_steer: bool,
    /// The service's notes into a running turn ([`Agent::note`]).
    pub notes: Vec<String>,
    /// Every message is answered at once with «echo: <text>» and a finished turn (the D1 serve fixture).
    pub echo: bool,
}

fn stuck() -> io::Error {
    io::Error::new(io::ErrorKind::WouldBlock, "агент не читает сообщения")
}

struct Fake(Arc<Mutex<Fakes>>, Option<u32>, Sender<Event>);

impl Agent for Fake {
    fn say(&self, text: &str, pictures: &[Picture]) -> io::Result<()> {
        let mut fakes = self.0.lock().unwrap();
        if fakes.stuck {
            return Err(stuck());
        }
        if fakes.fail > 0 {
            fakes.fail -= 1;
            return Err(io::Error::new(io::ErrorKind::BrokenPipe, "Broken pipe"));
        }
        fakes.said.push(text.into());
        if let Some(event)=&fakes.said_event {let _=event.send(text.into());}
        if fakes.echo {
            for event in [Event::TurnStarted, Event::Text { id: "echo".into(), delta: format!("echo: {text}") },
                Event::TurnFinished { ok: true, error: None }] { let _ = self.2.send(event); }
        }
        if !pictures.is_empty() {
            fakes.pictures.push(pictures.iter().map(|p| (p.path.clone(), p.media_type)).collect());
        }
        Ok(())
    }
    fn steer(&self, text: &str, _pictures: &[Picture]) -> io::Result<bool> {
        let mut fakes = self.0.lock().unwrap();
        if fakes.stuck {
            return Err(stuck());
        }
        if fakes.no_steer {
            return Ok(false);
        }
        fakes.steered.push(text.into());
        Ok(true)
    }
    fn note(&self, text: &str) -> io::Result<bool> {
        let mut fakes = self.0.lock().unwrap();
        if fakes.no_steer {
            return Ok(false);
        }
        fakes.notes.push(text.into());
        Ok(true)
    }
    fn answer(&self, approval: &str, decision: Decision) -> io::Result<()> {
        self.0.lock().unwrap().answers.push((approval.into(), decision));
        Ok(())
    }
    fn reply(&self, approval: &str, answers: &[String]) -> io::Result<()> {
        self.0.lock().unwrap().replies.push((approval.into(), answers.to_vec()));
        Ok(())
    }
    fn interrupt(&self) -> io::Result<()> {
        if self.0.lock().unwrap().stuck {
            return Err(stuck());
        }
        Ok(())
    }
    fn pid(&self) -> Option<u32> {
        self.1
    }
    fn commands(&self) -> usize {
        let mut fakes = self.0.lock().unwrap();
        fakes.commands_asked += 1;
        fakes.commands
    }
    fn control(&self, control: &nova_agent::Control) -> io::Result<bool> {
        self.0.lock().unwrap().controls.push(control.clone());
        Ok(true)
    }
}

pub struct World {
    pub hub: Hub,
    pub fakes: Arc<Mutex<Fakes>>,
    pub inbox: Sender<Msg>,
    inbox_rx: Option<Receiver<Msg>>,
    deferred: std::collections::VecDeque<Msg>,
    pub client: Client,
    pub seen_rx: Receiver<String>,
    pub dir: PathBuf,
    /// The test's clock.
    pub now: Instant,
    /// What «Settings» chose for the voice and its tasks.
    pub models: Arc<Mutex<RoleModels>>,
}

impl World {
    pub fn new(dir: PathBuf) -> World {
        let (mut w, rx) = World::detached(dir);
        w.inbox_rx = Some(rx);
        w
    }

    /// Run the actual actor after deterministic isolated setup; receiver ownership is transferred once.
    pub fn into_actor(mut self)->(std::thread::JoinHandle<()>,std::sync::mpsc::Sender<Msg>,Arc<Mutex<Fakes>>) {
        let rx=self.inbox_rx.take().expect("attached fixture world");let hub=self.hub;
        (std::thread::spawn(move||actor::run(hub,rx)),self.inbox,self.fakes)
    }

    /// A world whose hub's queue the caller takes (to run a real actor).
    pub fn detached(dir: PathBuf) -> (World, Receiver<Msg>) {
        let fakes = Arc::new(Mutex::new(Fakes::default()));
        let f = fakes.clone();
        let start: Starter = Arc::new(move |mut config, _role| {
            // The real starter puts a chosen manner after the Dispatcher's rules (`Dispatch::give`); there are none here.
            if let Some(manner) = config.manner.take() {
                config.instructions = Some(crate::with_more(manner, config.instructions.take()));
            }
            let (tx, rx) = mpsc::channel();
            let mut fakes = f.lock().unwrap();
            fakes.configs.push(config);
            let said = fakes.said.len();
            fakes.said_at_start.push(said);
            fakes.voices.push(tx.clone());
            fakes.speak = Some(tx.clone());
            if let Some(starts) = &fakes.starts {
                let _ = starts.send(fakes.configs.len());
            }
            Ok((Box::new(Fake(f.clone(), fakes.pid, tx)) as Box<dyn Agent>, rx))
        });
        // One profile, «Шлюз»: an Anthropic-compatible server with a key.
        let resolver: Resolver = Arc::new(|name: &str| match name {
            "Шлюз" => {
                let key = Some(Secret::new("sk-test"));
                Ok(Endpoint { window: None, kind: ApiKind::Anthropic, base_url: "http://gw:4000".into(), model: None, key })
            }
            other => Err(format!("Профиль «{other}» не найден")),
        });
        let (inbox, inbox_rx) = mpsc::channel();
        let mut hub = Hub::new(Store::new_for_test(dir.clone()), start, resolver, inbox.clone());
        hub.set_dispatcher_settings_store(Arc::new(nova_agent::dispatcher_settings::store::FileStore::at(
            dir.join("dispatcher-settings.json"),
        )));
        // Not the user's Settings: the models a test chooses ([`World::choose_models`]).
        let models = Arc::new(Mutex::new(RoleModels::default()));
        let chosen = models.clone();
        hub.set_models(Arc::new(move || chosen.lock().unwrap().clone()));
        // Nor the user's subscriptions.
        hub.logins = nova_agent::accounts::Accounts::new(dir.join("accounts.json"));
        // Nor the CLIs of this machine: a test says who is signed in (`on_accounts`).
        hub.set_account_asker(Arc::new(|_| {}));
        // Never the network: a bug hunt's run is told no known issues.
        hub.set_issue_source(Arc::new(NoIssues));
        let (tx, seen_rx) = mpsc::sync_channel(1024);
        let world = World {
            hub, fakes, inbox, inbox_rx: None, deferred: Default::default(), client: Client::new(1, tx, None),
            seen_rx, dir, now: Instant::now(), models,
        };
        (world, inbox_rx)
    }

    /// The service restarted: a new hub over the same folder, once what
    /// this one wrote is on disk.
    pub fn restart(self) -> World {
        self.hub.store.sync();
        World::new(self.dir.clone())
    }

    pub fn ask(&mut self, req: Request) -> Message {
        let client = self.client.clone();
        self.ask_as(&client, req)
    }

    /// A request of `client`; a journal being read back is waited for.
    pub fn ask_as(&mut self, client: &Client, req: Request) -> Message {
        let now = self.now;
        self.ask_with(|hub, reply| hub.handle(client, req, reply, now))
    }

    /// What `asks` makes the hub answer on the reply it is given, as [`World::ask_as`] waits for a request's.
    pub fn ask_with(&mut self, asks: impl FnOnce(&mut Hub, mpsc::Sender<Message>)) -> Message {
        let (reply, answer) = mpsc::channel();
        asks(&mut self.hub, reply);
        // As the actor does after every message.
        self.tick();
        // The reply comes from the hub, or from a thread of its own (a
        // worktree looked into): wait for either.
        let until = Instant::now() + WAIT;
        loop {
            if let Ok(message) = answer.try_recv() {
                return message;
            }
            assert!(Instant::now() < until, "no reply to the request");
            // A short step, not a limit: between looks at the hub's own
            // answer the test takes in what threads sent (a worktree looked
            // into); the whole wait is bounded by `WAIT` above, and a reply
            // that never comes fails the test there, saying so.
            if let Some(msg) = self.deferred.pop_front().or_else(|| self.inbox_rx.as_ref().expect("an attached world").recv_timeout(INBOX_STEP).ok()) {
                actor::dispatch(&mut self.hub, msg, self.now);
                self.tick();
            }
        }
    }

    /// The agent sends `event`; the hub takes it in.
    pub fn agent(&mut self, event: Event) {
        self.fakes.lock().unwrap().speak.as_ref().unwrap().send(event).unwrap();
        self.next();
    }

    /// Wait until the stand-ins are as `done` says: a side agent is started
    /// and told on a thread of its own ([`Hub::on_the_side_then`]).
    pub fn until(&self, done: impl Fn(&Fakes) -> bool) {
        let deadline = Instant::now() + WAIT;
        while !done(&self.fakes.lock().unwrap()) {
            assert!(Instant::now() < deadline, "the stand-ins were not as awaited in {WAIT:?}");
            std::thread::sleep(INBOX_STEP);
        }
    }

    /// Take the next message of the hub's queue in, then do what is due,
    /// as the actor does.
    pub fn next(&mut self) {
        let msg = self.deferred.pop_front().unwrap_or_else(|| self.inbox_rx.as_ref().expect("an attached world").recv_timeout(WAIT).unwrap());
        actor::dispatch(&mut self.hub, msg, self.now);
        self.tick();
    }

    /// Take the next message in if one comes within `step` (a thread the
    /// test runs may send one or be done): whether one came.
    pub fn next_for(&mut self, step: Duration) -> bool {
        let Some(msg) = self.deferred.pop_front().or_else(|| self.inbox_rx.as_ref().expect("an attached world").recv_timeout(step).ok()) else { return false };
        actor::dispatch(&mut self.hub, msg, self.now);
        self.hub.tick(self.now);
        true
    }

    /// Move the clock on and let the hub do what is due.
    pub fn later(&mut self, by: Duration) {
        self.now += by;
        self.tick();
    }

    /// Do what is due, as the actor does after every message; then nothing
    /// may wait for a session's rest while the session rests
    /// ([`Hub::unsettled`]): every test of the hub checks it at every step.
    fn tick(&mut self) {
        self.hub.tick(self.now);
        // Ordinary scenario tests inspect a ready fake CLI. Drive completion
        // events, never sleeps or timing guesses. Detached worlds deliberately
        // keep preparation pending to test concurrency and cancellation.
        if let Some(inbox) = &self.inbox_rx {
            let until = Instant::now() + WAIT;
            while let Some((id, generation)) = self.hub.sessions.values().filter_map(|s| {
                let agent = s.agent.as_ref().filter(|a| a.preparing())?;
                Some((agent.preparation_order(), s.info.id, s.generation))
            }).min().map(|(_, id, generation)| (id, generation)) {
                assert!(Instant::now() < until, "agent preparation did not complete");
                // This scenario facade historically observes starts in request
                // order. Keep that guarantee without relying on worker timing.
                let wanted = |m: &Msg| matches!(m, Msg::Prepared(i, g, _) if (*i, *g) == (id, generation));
                let ready = self.deferred.iter().position(wanted).and_then(|n| self.deferred.remove(n));
                let msg = ready.unwrap_or_else(|| inbox.recv_timeout(until.saturating_duration_since(Instant::now()))
                    .expect("agent preparation did not complete"));
                if wanted(&msg) {
                    actor::dispatch(&mut self.hub, msg, self.now);
                    self.hub.tick(self.now);
                } else {
                    self.deferred.push_back(msg);
                }
            }
        }
        let wrong = self.hub.unsettled();
        assert!(wrong.is_empty(), "the hub did not settle: {wrong:?}");
    }

    pub fn create(&mut self) -> u64 {
        self.create_on(Provider::CLAUDE, None)
    }

    /// A session of `provider`, on LLM profile `profile` if given.
    pub fn create_on(&mut self, provider: Provider, profile: Option<&str>) -> u64 {
        let cwd = std::env::temp_dir().to_string_lossy().into_owned();
        match self.ask(Request::Create { provider, cwd, model: None, autonomy: Autonomy::Ask, profile: profile.map(String::from), role: Default::default(), parent: None }) {
            Message::Created { id } => id,
            other => panic!("{other:?}"),
        }
    }

    /// The profile being read is read: the hub takes it in.
    pub fn resolved(&mut self) {
        self.next();
    }

    /// Entries the client got since last asked (a replay is one queued line).
    pub fn seen(&self) -> Vec<Entry> {
        self.seen_rx
            .try_iter()
            .flat_map(|l| l.lines().map(String::from).collect::<Vec<_>>())
            .filter_map(|l| match serde_json::from_str(&l).unwrap() {
                Message::Entry { entry, .. } => Some(entry),
                _ => None,
            })
            .collect()
    }
}

/// A test's GitHub: no issues anywhere.
pub struct NoIssues;

impl nova_agent::known::IssueSource for NoIssues {
    fn issues(&self, _dir: &std::path::Path) -> Result<Vec<nova_agent::known::Issue>, String> {
        Ok(Vec::new())
    }
}

pub fn approval(id: &str) -> Event {
    Event::Approval(Approval { id: id.into(), tool: Tool::Command { command: "ls".into(), cwd: None }, reason: None })
}
