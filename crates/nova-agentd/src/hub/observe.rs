// SPDX-License-Identifier: FSL-1.1-ALv2
// Copyright (c) 2026 Sergey Nemesh <snemesh@gmail.com>
//! The dispatcher's observers (`docs/system-brain/observers.md`), first
//! the «Исполнители»: at the end of each turn of a project dispatcher's
//! task, the service gathers the facts of the turn ([`TaskTurn`]: the
//! task's goal, what it was told, its actions, its folder's git, its
//! answer) and asks a cheap model whether the dispatcher must know
//! something about how the task did its work ([`nova_agent::observe`]). A
//! concern goes to the dispatcher as a line of its updates and as a card in
//! its chat; «all is well» says nothing. The observer does nothing else.
//!
//! The question runs on a thread of its own, as «Охрана»'s review does
//! ([`super::guard`]): a CLI's quick voice, one conversation a question
//! with no tools, on its fast model ([`nova_agent::roles::fast_model`])
//! on Claude Code (Haiku) where it is installed, else the dispatcher's CLI.
//! The login follows the dispatcher or the service role for the other CLI.
//! Why Claude first: on the eval of 19.11 Haiku judged
//! 72 of 72 turns right, Codex's fast model 59 — every failure caught by
//! both, but Codex's raised alarms over normal turns (an answer given with
//! no action, a test added inside a file it edited), and a wrong alarm
//! costs the dispatcher's attention (`docs/EVALS.md`). A
//! dispatcher on a model server of the user's own is not observed: that
//! server answers one request at a time, and its work would wait.
//! Nothing here runs on a timer: a task's turn's end starts it.

use super::{updates, Hub, Slot};
use crate::actor::Msg;
use nova_agent::{
    guard::{By, Finding, Severity},
    observe::{self, Seen, TaskTurn},
    projects::AgentChoice,
    wire::{Item, Role},
    Event,
};
use std::{
    collections::{HashMap, VecDeque},
    sync::Arc,
    time::{Duration, Instant},
};

/// The most questions the observers ask for one dispatcher in an hour.
/// Why: each is a call to a model on the user's subscription, and a
/// project's tasks may end many short turns (rounds, answers); a cheap
/// question at Haiku's price is about a thousand or two tokens. What it
/// cuts: past it, turns go unobserved until the hour moves on, and the
/// next line the dispatcher gets says how many were left out. Who sees
/// it: the dispatcher, and the log.
pub const PER_HOUR: usize = 20;
const HOUR: Duration = Duration::from_secs(3600);

/// Answers an observer's question (tests and the eval give stand-ins).
pub trait Observer: Send + Sync {
    fn ask(&self, question: &str) -> Result<String, String>;
}

/// Makes the observer that runs on `choice`, told its own words ahead of
/// each question (`system`: an observer's, the scribe's, [`super::scribe`]).
pub type Observers = Arc<dyn Fn(&AgentChoice, &'static str) -> Box<dyn Observer> + Send + Sync>;

/// The quick voice of `choice`'s CLI, a fresh conversation for the question; never in tests.
#[cfg(not(test))]
struct Cli(AgentChoice, &'static str);

#[cfg(not(test))]
impl Observer for Cli {
    fn ask(&self, question: &str) -> Result<String, String> {
        let provider = self.0.provider;
        let adapter = provider.adapter().ok_or_else(|| crate::words::guard::no_agent(provider.label()))?;
        let program = nova_agent::detect::find(provider).ok_or_else(|| crate::words::guard::not_installed(provider.label()))?;
        let login = crate::account::get(&nova_agent::accounts::Accounts::user(), provider, self.0.account())?
            .as_ref().map(nova_agent::accounts::Account::env).transpose()?;
        let spec = nova_agent::quick::Spec {
            program, login, model: self.0.model.clone(), effort: Some("low".into()), system: Some(self.1), wait: Some(observe::WAIT),
            fresh: true, ..Default::default()
        };
        let mut voice = adapter.quick_voice(spec).ok_or_else(|| crate::words::guard::asks_no_one_question(provider.label()))?;
        voice.phrase(question)
    }
}

/// What the hub keeps of the observers.
pub struct Observing {
    /// None in tests that set no observer of their own: nothing is asked, no thread starts.
    make: Option<Observers>,
    /// When questions were asked for each dispatcher, within the last hour.
    asked: HashMap<u64, VecDeque<Instant>>,
    /// Turns each dispatcher's observers left out over [`PER_HOUR`], not told yet.
    left_out: HashMap<u64, usize>,
}

impl Default for Observing {
    fn default() -> Self {
        // Tests never reach a real CLI, and their turns start no thread unless they set an observer.
        #[cfg(test)]
        let make: Option<Observers> = None;
        #[cfg(not(test))]
        let make: Option<Observers> = Some(Arc::new(|choice: &AgentChoice, system: &'static str| Box::new(Cli(choice.clone(), system)) as Box<dyn Observer>));
        Observing { make, asked: HashMap::new(), left_out: HashMap::new() }
    }
}

impl Observing {
    /// Observers are made by `make` from now on (tests).
    #[cfg(test)]
    pub fn set(&mut self, make: Observers) {
        self.make = Some(make);
    }

    /// What makes the observers and the scribe; none in tests that set none.
    pub(super) fn maker(&self) -> Option<Observers> {
        self.make.clone()
    }

    /// Whether dispatcher `d` may ask one more now; counts it when so.
    pub(super) fn may_ask(&mut self, d: u64, now: Instant) -> bool {
        let asked = self.asked.entry(d).or_default();
        while asked.front().is_some_and(|at| now.duration_since(*at) >= HOUR) {
            asked.pop_front();
        }
        if asked.len() >= PER_HOUR {
            *self.left_out.entry(d).or_default() += 1;
            return false;
        }
        asked.push_back(now);
        true
    }
}

impl Hub {
    /// Task `task`'s turn is over: ask its project dispatcher's
    /// «Исполнители» observer about it, on a thread of its own.
    pub(super) fn observe_turn(&mut self, task: u64, now: Instant) {
        let Some(make) = self.observing.make.clone() else { return };
        let Some(slot) = self.sessions.get(&task).filter(|s| s.info.role == Role::Chat) else { return };
        let Some(d) = slot.info.parent.filter(|d| self.project_of_dispatcher(*d).is_some()) else { return };
        let Some(dispatcher) = self.sessions.get(&d).filter(|s| s.info.profile.is_none()) else { return };
        let provider = observer_cli(dispatcher.info.provider);
        let mut choice = AgentChoice::new(provider);
        choice.model = nova_agent::roles::fast_model(provider).map(String::from);
        choice.account = self.side_account(&dispatcher.info, provider, &(self.models)());
        if !self.side_available(d, "observer: executors", (provider, choice.account), choice.model()) {
            return;
        }
        let mut turn = slot.observed_turn();
        let cwd = slot.info.cwd.clone();
        if !self.observing.may_ask(d, now) {
            tracing::info!(dispatcher = d, task, "observers: over the hour's limit, the turn is not observed");
            return;
        }
        let observer = make(&choice, observe::SYSTEM);
        let inbox = self.inbox.clone();
        let spawned = std::thread::Builder::new().name("nova-agentd-observe".into()).spawn(move || {
            turn.git = git_of(&cwd);
            let lang = nova_words::lang::current().english_name();
            let seen = observer.ask(&observe::executors(&observe::facts(&turn), lang)).and_then(|a| observe::parse(&a));
            let _ = inbox.send(Msg::Observed(task, d, seen));
        });
        if let Err(err) = spawned {
            tracing::warn!(task, %err, "observers: no thread for the question");
        }
    }

    /// The observer's answer about task `task`'s turn, for dispatcher `d`
    /// ([`Msg::Observed`]): a concern is told to `d` and shown in its chat.
    pub fn on_observed(&mut self, task: u64, d: u64, seen: Result<Seen, String>) {
        let seen = match seen {
            Ok(seen) => seen,
            Err(why) => {
                tracing::warn!(task, dispatcher = d, %why, "observers: no answer");
                return;
            }
        };
        if !seen.concern {
            return;
        }
        let head = match self.sessions.get(&task) {
            Some(t) => updates::head(t.info.id, &t.info.title),
            None => return,
        };
        let left_out = self.observing.left_out.remove(&d).unwrap_or(0);
        let Some(dispatcher) = self.sessions.get_mut(&d).filter(|s| s.info.role == Role::Dispatcher) else { return };
        let who = crate::words::tasks::observer_executors();
        let mut line = format!("{head}: {who} — {}", seen.line);
        if left_out > 0 {
            line = format!("{line} {}", crate::words::tasks::observers_left_out(left_out));
        }
        dispatcher.updates.warn(task, line);
        let title = nova_agent::cut(first_sentence(&seen.line), 90);
        let finding = Finding {
            rule: "observe.executors".into(), severity: Severity::Medium, title, detail: format!("{head}: {}", seen.line),
            path: None, line: None, excerpt: String::new(), call: None, by: By::Observer,
        };
        dispatcher.record(Item::Guard { finding });
        self.tell_watchers();
    }
}

impl Slot {
    /// The facts of its latest turn that the journal holds: what it was
    /// told, its actions, its answer, how long it ran and how it ended.
    fn observed_turn(&self) -> TaskTurn {
        let entries = self.journal.entries();
        let from = entries.iter().rposition(|e| matches!(e.item, Item::User { .. })).unwrap_or(0);
        let mut turn = TaskTurn { title: self.info.title.clone(), ..TaskTurn::default() };
        if let Some(goal) = &self.info.goal {
            (turn.goal, turn.done_when) = (goal.goal.clone(), goal.done_when.clone());
        }
        if let Some(Item::User { text, .. }) = entries.get(from).map(|e| &e.item) {
            turn.asked = text.clone();
        }
        let started = entries.get(from).map_or(0, |e| e.at);
        let mut ended_at = started;
        // Each listed action by its id, for its result.
        let mut listed: HashMap<&str, usize> = HashMap::new();
        for entry in &entries[from..] {
            ended_at = entry.at;
            let Item::Agent { event } = &entry.item else { continue };
            match event {
                Event::ToolStarted { id, tool } if turn.actions.len() < observe::ACTIONS_LISTED => {
                    listed.insert(id.as_str(), turn.actions.len());
                    turn.actions.push(nova_agent::cut(&tool.summary(), 200));
                }
                Event::ToolStarted { .. } => turn.more_actions += 1,
                Event::ToolFinished { id, ok, output } => {
                    if let Some(action) = listed.get(id.as_str()).and_then(|at| turn.actions.get_mut(*at)) {
                        // Its start and end, not its last line: the rest of what it returned is a fact too (#2040).
                        let shown = nova_agent::excerpt::head_tail(output, observe::ACTION_OUTPUT_CHARS);
                        let how = if *ok { "ok" } else { "failed" };
                        action.push_str(&format!(" → {how}{}", nova_agent::excerpt::after_call(&shown)));
                    }
                }
                Event::TurnFinished { ok: true, .. } => turn.ended = "ok".into(),
                Event::TurnFinished { error, .. } => turn.ended = error.clone().unwrap_or_else(|| "stopped".into()),
                _ => {}
            }
        }
        turn.seconds = u64::try_from((ended_at - started) / 1000).unwrap_or(0);
        turn.answer = self.brief().text;
        turn
    }
}

/// The CLI the observers ask: Claude Code where it is installed (see the
/// module's words), else the dispatcher's own `cli`.
pub(super) fn observer_cli(cli: nova_agent::Provider) -> nova_agent::Provider {
    match nova_agent::detect::find(nova_agent::Provider::CLAUDE) {
        Some(_) => nova_agent::Provider::CLAUDE,
        None => cli,
    }
}

/// The first sentence of `text`, for a card's title.
pub(super) fn first_sentence(text: &str) -> &str {
    text.find(". ").map_or(text, |at| &text[..=at])
}

/// Folder `cwd`'s git, as the observer reads it: the files changed and the
/// diffstat against its last commit; empty when it is no repository. Runs
/// on the observer's thread, never on the actor's.
fn git_of(cwd: &str) -> String {
    let run = |args: &[&str]| {
        std::process::Command::new("git").arg("-C").arg(cwd).args(args).stdin(std::process::Stdio::null()).output().ok()
            .filter(|o| o.status.success()).map(|o| String::from_utf8_lossy(&o.stdout).trim().to_string())
    };
    let Some(status) = run(&["status", "--porcelain"]) else { return String::new() };
    let changed: Vec<&str> = status.lines().take(20).collect();
    let stat = run(&["diff", "--shortstat", "HEAD"]).unwrap_or_default();
    let last = run(&["log", "-1", "--format=%h %cr %s"]).unwrap_or_default();
    match changed.is_empty() {
        true => format!("no uncommitted changes; last commit: {last}"),
        false => format!("{} files changed ({stat}); last commit: {last}\n{}", status.lines().count(), changed.join("\n")),
    }
}

#[cfg(test)]
mod tests {
    use super::*;
    use crate::{hub::world::World, journal::tests::scratch};
    use nova_agent::{
        wire::{Message, Request},
        projects::Project,
        Autonomy, Provider, Tool,
    };
    use std::sync::Mutex;

    /// An observer that answers `answer` and keeps what it was asked.
    struct Seeing {
        answer: String,
        asked: Arc<Mutex<Vec<String>>>,
    }

    impl Observer for Seeing {
        fn ask(&self, question: &str) -> Result<String, String> {
            self.asked.lock().unwrap().push(question.to_string());
            Ok(self.answer.clone())
        }
    }

    fn observing(w: &mut World, answer: &str) -> Arc<Mutex<Vec<String>>> {
        let asked = Arc::new(Mutex::new(Vec::new()));
        let (kept, answer) = (asked.clone(), answer.to_string());
        w.hub.observing.set(Arc::new(move |_: &AgentChoice, _: &'static str| Box::new(Seeing { answer: answer.clone(), asked: kept.clone() }) as Box<dyn Observer>));
        asked
    }

    /// A project, its resting dispatcher (its updates wait, its agent does not start) and one task of it, told to work.
    fn project_task(w: &mut World) -> (u64, u64) {
        let folder = std::env::temp_dir().to_string_lossy().into_owned();
        let made = Project { name: "Сайт".into(), folders: vec![folder.clone()], ..Project::default() };
        let Message::Project { project } = w.ask(Request::SaveProject { project: Box::new(made) }) else { panic!() };
        let asked = Request::Dispatcher { provider: None, model: None, autonomy: Some(Autonomy::Auto), project: Some(project.id) };
        let Message::Created { id: d } = w.ask(asked) else { panic!() };
        assert_eq!(w.ask(Request::Rest { id: d, rest: true }), Message::Ok);
        let made = Request::Create { provider: Provider::CLAUDE, cwd: folder, model: None, autonomy: Autonomy::Auto, profile: None, role: Role::Chat, parent: Some(d) };
        let Message::Created { id: task } = w.ask(made) else { panic!() };
        assert_eq!(w.ask(Request::say(task, "сведи исправления и прогони тесты")), Message::Ok);
        w.ask(Request::Attach { id: task, after: 0 });
        (d, task)
    }

    /// The task's agent does `events`, says `text` and ends its turn; the observer's answer comes back from its thread.
    fn ends(w: &mut World, events: Vec<Event>, text: &str) {
        for event in events {
            w.agent(event);
        }
        w.agent(Event::Text { id: "m".into(), delta: text.into() });
        w.agent(Event::TurnFinished { ok: true, error: None });
        w.next();
    }

    /// What the dispatcher's agent is told once someone listens to it.
    fn told(w: &mut World, d: u64) -> Vec<String> {
        w.ask(Request::Attach { id: d, after: 0 });
        w.fakes.lock().unwrap().said.iter().filter(|s| s.starts_with(nova_agent::words::updates())).cloned().collect()
    }

    #[test]
    fn an_observer_uses_the_dispatchers_login_and_skips_its_exhausted_window() {
        let mut w = World::new(scratch());
        let (d, task) = project_task(&mut w);
        let provider = observer_cli(w.hub.sessions[&d].info.provider);
        let logins = nova_agent::accounts::Accounts::new(w.dir.join("accounts.json"));
        let login = logins.add(provider, "Работа").unwrap();
        w.hub.logins = logins;
        let info = &mut w.hub.sessions.get_mut(&d).unwrap().info;
        info.provider = provider;
        info.account = Some(login.id);
        w.hub.on_accounts(vec![((provider, Some(login.id)), "work@example.org".into())]);
        let chosen = Arc::new(Mutex::new(Vec::new()));
        let kept = chosen.clone();
        w.hub.observing.set(Arc::new(move |choice: &AgentChoice, _| {
            kept.lock().unwrap().push(choice.account);
            Box::new(Seeing { answer: r#"{"concern":false}"#.into(), asked: Arc::default() })
        }));
        let limits = |at| nova_agent::Limits { used_percent: 100.0, resets_at: Some(at), window: "seven_day".into() };
        let now = super::super::now_ms() / 1000;
        w.hub.heard_limits((provider, Some(login.id)), limits(now + 3600));
        w.hub.observe_turn(task, w.now);
        assert!(chosen.lock().unwrap().is_empty(), "no observer was started on an exhausted login");
        w.hub.heard_limits((provider, Some(login.id)), limits(now - 1));
        w.hub.observe_turn(task, w.now);
        assert_eq!(*chosen.lock().unwrap(), [Some(login.id)], "the next turn uses the dispatcher's login");
        w.next();
    }

    #[test]
    fn a_concern_about_a_tasks_turn_reaches_its_dispatcher_with_the_facts() {
        let mut w = World::new(scratch());
        let asked = observing(&mut w, "{\"concern\": true, \"line\": \"Задача не выполнила ни одного действия и пишет, что не свела правки.\"}");
        let (d, task) = project_task(&mut w);
        ends(&mut w, Vec::new(), "Я не свёл исправления и не запустил тесты.");
        let question = asked.lock().unwrap().first().cloned().expect("the observer was asked");
        assert!(question.contains("no action at all") && question.contains("сведи исправления") && question.contains("Я не свёл"), "{question}");
        let card = w.hub.sessions[&d].journal.entries().iter().any(|e| matches!(&e.item, Item::Guard { finding } if finding.by == By::Observer));
        assert!(card, "a card in the dispatcher's chat");
        assert!(!w.hub.sessions[&task].journal.entries().iter().any(|e| matches!(e.item, Item::Guard { .. })), "nothing in the task's own chat");
        let lines = told(&mut w, d);
        assert!(lines.iter().any(|l| l.contains(crate::words::tasks::observer_executors()) && l.contains("не свела правки")), "{lines:?}");
    }

    #[test]
    fn no_concern_says_nothing_and_the_actions_are_in_the_facts() {
        let mut w = World::new(scratch());
        let asked = observing(&mut w, "{\"concern\": false, \"line\": \"\"}");
        let (d, _) = project_task(&mut w);
        let ran = Event::ToolStarted { id: "c1".into(), tool: Tool::Command { command: "cargo test -p nova-files".into(), cwd: None } };
        let done = Event::ToolFinished { id: "c1".into(), ok: true, output: "running 274 tests\ntest result: ok. 274 passed\n".into() };
        ends(&mut w, vec![ran, done], "Свёл, тесты зелёные.");
        let question = asked.lock().unwrap()[0].clone();
        assert!(question.contains("$ cargo test -p nova-files → ok:\n    running 274 tests\n    test result: ok. 274 passed"), "{question}");
        assert!(!told(&mut w, d).iter().any(|l| l.contains(crate::words::tasks::observer_executors())));
    }

    #[test]
    fn a_chat_outside_projects_is_not_observed() {
        let mut w = World::new(scratch());
        let asked = observing(&mut w, "{\"concern\": true, \"line\": \"x\"}");
        let made = Request::Create { provider: Provider::CLAUDE, cwd: std::env::temp_dir().to_string_lossy().into_owned(), model: None, autonomy: Autonomy::Auto, profile: None, role: Role::Chat, parent: None };
        let Message::Created { id } = w.ask(made) else { panic!() };
        assert_eq!(w.ask(Request::say(id, "привет")), Message::Ok);
        w.agent(Event::Text { id: "m".into(), delta: "Привет!".into() });
        w.agent(Event::TurnFinished { ok: true, error: None });
        assert!(asked.lock().unwrap().is_empty(), "no question, no thread");
    }

    #[test]
    fn past_the_hours_limit_turns_are_left_out_and_the_next_line_says_how_many() {
        let mut observing = Observing::default();
        let now = Instant::now();
        for _ in 0..PER_HOUR {
            assert!(observing.may_ask(7, now));
        }
        assert!(!observing.may_ask(7, now) && !observing.may_ask(7, now));
        assert_eq!(observing.left_out[&7], 2);
        assert!(observing.may_ask(8, now), "each dispatcher has its own");
        assert!(observing.may_ask(7, now + HOUR), "the hour moves on");
    }
}
