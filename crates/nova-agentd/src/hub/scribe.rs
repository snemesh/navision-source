// SPDX-License-Identifier: FSL-1.1-ALv2
// Copyright (c) 2026 Sergey Nemesh <snemesh@gmail.com>
//! The dispatcher's scribe (`docs/system-brain/observers.md`, п. 8): at
//! the end of each turn of a project's dispatcher the service gathers the
//! facts of the turn — what it was told, its tool calls as they really
//! went, what it said — and asks a model to update the dispatcher's
//! journal ([`nova_agent::scribe`]): what waits on its decision, what it
//! said it did with no call to show it, what it really did. What is open
//! and what was said but not done the dispatcher hears as lines of its
//! tasks: a new item wakes it once, then rides with its next news, at
//! most [`TOLD_MOST`] times (counted anew when an item of a task comes
//! back under a dropped one's number with other words: it may be a new
//! concern about that task), and never wakes it by itself — or the scribe
//! and the dispatcher would keep each other going round. The scribe does
//! nothing else.
//!
//! Why (2026-11-20, `docs/EVALS.md`): told an observer's concern, a
//! dispatcher on Codex closed one turn in five or six with words alone
//! («работа не сделана»), or said «я передала задаче» with no call; with
//! nothing holding it open the concern was lost (taken up at the next
//! turn 1 of 8). With the scribe's journal it came back (28 of 32), and no
//! step was taken where none was due.
//!
//! One question at a time for a dispatcher: a turn that ends while the
//! scribe still answers of the one before waits for that answer, and is
//! asked of with the journal it made, its facts beside those of any other
//! turn that ended meanwhile. Why (20.11, live on «OS Issues»): asked of
//! two turns at once, the scribe judged the later with the journal before
//! the earlier — it did not know the dispatcher had just written the goal
//! reached — and told an open item that was not.
//!
//! The question goes on a thread of its own, as the observers' do
//! ([`super::observe`], the same factory): Claude Code's Sonnet where it is
//! installed (the user's choice of 20.11: the journal is a judgement of
//! what closes what, not a mark-up), else the dispatcher's own CLI on its
//! default model. A dispatcher on a model server of the user's own is not
//! followed, as it is not observed. The journal lives in the service's
//! memory: after a restart it starts again.

use super::{scribe_items::Items, updates, Hub, Slot};
use crate::actor::Msg;
use nova_agent::{
    projects::AgentChoice,
    scribe::{self, Call, Journal},
    wire::{Item, Role},
    Event, Tool,
};
use std::{
    collections::{HashMap, VecDeque},
    time::{Duration, Instant},
};

/// The most times one open item is told to the dispatcher.
///
/// - Why: on the eval a concern said again at the next turn got its step;
///   one the dispatcher leaves after hearing it three times it means to
///   leave, and saying it again only costs its attention.
/// - What it cuts: the item stays in the journal, untold.
/// - Who sees it: the dispatcher no more; the user saw it each time in the
///   dispatcher's chat, in its updates.
pub const TOLD_MOST: u8 = 3;
/// The most questions the scribe asks for one dispatcher in an hour.
///
/// - Why: one is asked at every turn of the dispatcher, a few thousand
///   tokens of Sonnet; a busy project's dispatcher ends some ten to twenty
///   turns an hour (its tasks' news, rounds, the user).
/// - What it cuts: past it, turns go unrecorded until the hour moves on;
///   the journal kept so far still rides with the news.
/// - Who sees it: the log.
pub const PER_HOUR: usize = 30;
const HOUR: Duration = Duration::from_secs(3600);

/// What the hub keeps of each dispatcher's scribe.
#[derive(Default)]
pub struct Scribing {
    kept: HashMap<u64, Kept>,
    asked: HashMap<u64, VecDeque<Instant>>,
    /// Dispatchers whose question is out, with the facts of their turns that ended since.
    busy: HashMap<u64, Vec<String>>,
}

/// Between the facts of turns asked of together.
const NEXT_TURN: &str = "\n\n--- the next turn ---\n\n";

/// One dispatcher's journal, and how often each of its items was told.
#[derive(Default)]
struct Kept {
    journal: Journal,
    /// Its lines as told, by item: the kind and the item's number.
    told: HashMap<String, (u8, String)>,
    /// Its items' numbers and what the dispatcher settled (#2003).
    items: Items,
}

impl Scribing {
    /// Whether dispatcher `d` may ask one more now; counts it when so.
    fn may_ask(&mut self, d: u64, now: Instant) -> bool {
        let asked = self.asked.entry(d).or_default();
        while asked.front().is_some_and(|at| now.duration_since(*at) >= HOUR) {
            asked.pop_front();
        }
        if asked.len() >= PER_HOUR {
            return false;
        }
        asked.push_back(now);
        true
    }

    /// Dispatcher `d`'s journal as its scribe is asked with it ([`Items::asked_with`]).
    fn journal(&mut self, d: u64) -> Journal {
        let kept = self.kept.entry(d).or_default();
        kept.items.asked_with(&mut kept.journal);
        kept.journal.clone()
    }

    /// The scribe's answer for dispatcher `d`, numbered against the journal kept ([`Items::number`]).
    fn numbered(&mut self, d: u64, journal: Journal) -> Journal {
        let kept = self.kept.entry(d).or_default();
        kept.items.number(&kept.journal, journal)
    }

    /// Item `item` of dispatcher `d`'s journal settled by it ([`Items::settle`]): not told again.
    fn settle(&mut self, d: u64, item: u64, later: bool, why: String) -> Result<scribe::Item, String> {
        let kept = self.kept.entry(d).or_default();
        let settled = kept.items.settle(&mut kept.journal, item, later, why)?;
        kept.told.retain(|key, _| key.rsplit(':').next() != Some(item.to_string().as_str()));
        Ok(settled)
    }

    /// Dispatcher `d`'s question is answered: the facts of the turns that
    /// ended meanwhile, as one, if any.
    fn answered(&mut self, d: u64) -> Option<String> {
        let waited = self.busy.remove(&d).unwrap_or_default();
        (!waited.is_empty()).then(|| waited.join(NEXT_TURN))
    }

    /// Dispatcher `d`'s journal is now `journal`, its lines `lines` (by
    /// item, as [`lines`] makes them): the lines of items new to it, which
    /// wake it once. Items gone from the journal are forgotten.
    fn kept(&mut self, d: u64, journal: Journal, lines: Vec<(String, String)>) -> Vec<String> {
        let kept = self.kept.entry(d).or_default();
        kept.journal = journal;
        kept.told.retain(|key, _| lines.iter().any(|(k, _)| k == key));
        // An item of a task under a dropped one's number may be a new concern about it: its line rides with the
        // news as a new item's would, whatever the old line's count — at [`TOLD_MOST`] it was never told at all.
        let anew = kept.items.worded_anew();
        let is_anew = |key: &str| key.rsplit(':').next().and_then(|n| n.parse().ok()).is_some_and(|n: u64| anew.contains(&n));
        let mut new = Vec::new();
        for (key, line) in lines {
            match kept.told.get_mut(&key) {
                Some((told, said)) => {
                    if *said != line && is_anew(&key) {
                        *told = 0;
                    }
                    *said = line;
                }
                None => {
                    kept.told.insert(key, (1, line.clone()));
                    new.push(line);
                }
            }
        }
        new
    }

    /// `message` of dispatcher `d`'s updates, with the lines of its open
    /// items it does not hold yet that were told fewer than [`TOLD_MOST`] times.
    pub(super) fn ride(&mut self, d: u64, message: String) -> String {
        let Some(kept) = self.kept.get_mut(&d) else { return message };
        let mut riding: Vec<&mut (u8, String)> = kept.told.values_mut().filter(|(n, l)| *n < TOLD_MOST && !message.contains(l.as_str())).collect();
        if riding.is_empty() {
            return message;
        }
        riding.sort_by(|a, b| a.1.cmp(&b.1));
        let mut out = message;
        for (n, line) in riding {
            *n += 1;
            out.push('\n');
            out.push_str(line);
        }
        out
    }
}

/// The journal's lines for the dispatcher, by item: what is open, then
/// what was said but not done, each under its task (`head` names it).
fn lines(journal: &Journal, head: impl Fn(u64) -> String) -> Vec<(String, String)> {
    // By its number, which stays however the scribe words the line (#2003).
    let key = |kind: &str, i: &scribe::Item| format!("{kind}:{}", i.id);
    let open = journal.open.iter().map(|i| (key("open", i), crate::words::tasks::scribe_open(&head(i.task), i.id, &i.line)));
    let said = journal.promised.iter().map(|i| (key("said", i), crate::words::tasks::scribe_unshown(&head(i.task), i.id, &i.line)));
    open.chain(said).collect()
}

impl Hub {
    /// Dispatcher `d`'s turn is over: ask its scribe to update its journal, on a thread of its own.
    pub(super) fn scribe_turn(&mut self, d: u64, now: Instant) {
        if self.observing.maker().is_none() {
            return;
        }
        if self.project_of_dispatcher(d).is_none() {
            return;
        }
        let Some(slot) = self.sessions.get(&d).filter(|s| s.info.role == Role::Dispatcher && s.info.profile.is_none()) else { return };
        let spoke = slot.user_spoke_last();
        let (told, said, calls) = slot.scribed_turn();
        let facts = scribe::facts(&told, &said, &calls);
        if spoke {
            self.scribing.kept.entry(d).or_default().items.user_spoke();
        }
        if let Some(waiting) = self.scribing.busy.get_mut(&d) {
            waiting.push(facts);
            return;
        }
        self.ask_scribe(d, facts, Some(now));
    }

    /// Ask dispatcher `d`'s scribe about `facts` with its journal as kept, on a thread of its own.
    fn ask_scribe(&mut self, d: u64, facts: String, now: Option<Instant>) {
        let Some(make) = self.observing.maker() else { return };
        let Some(slot) = self.sessions.get(&d) else { return };
        let mut choice = match nova_agent::detect::find(nova_agent::Provider::CLAUDE) {
            Some(_) => AgentChoice::new(nova_agent::Provider::CLAUDE),
            None => AgentChoice::new(slot.info.provider),
        };
        if choice.provider == nova_agent::Provider::CLAUDE {
            choice.model = Some(scribe::MODEL.into());
        }
        choice.account = self.side_account(&slot.info, choice.provider, &(self.models)());
        if !self.side_available(d, "scribe", (choice.provider, choice.account), choice.model()) {
            return;
        }
        if now.is_some_and(|now| !self.scribing.may_ask(d, now)) {
            tracing::info!(dispatcher = d, "scribe: over the hour's limit, the turn is not recorded");
            return;
        }
        let journal = self.scribing.journal(d);
        let scribe = make(&choice, scribe::SYSTEM);
        let inbox = self.inbox.clone();
        self.scribing.busy.insert(d, Vec::new());
        let spawned = std::thread::Builder::new().name("nova-agentd-scribe".into()).spawn(move || {
            let lang = nova_words::lang::current().english_name();
            let kept = scribe.ask(&scribe::question(&journal, &facts, lang)).and_then(|a| scribe::parse(&a));
            let _ = inbox.send(Msg::Scribed(d, kept));
        });
        if let Err(err) = spawned {
            self.scribing.busy.remove(&d);
            tracing::warn!(dispatcher = d, %err, "scribe: no thread for the question");
        }
    }

    /// The scribe's journal of dispatcher `d` ([`Msg::Scribed`]): kept, and
    /// its new open items told.
    pub fn on_scribed(&mut self, d: u64, journal: Result<Journal, String>) {
        let waited = self.scribing.answered(d);
        let journal = match journal {
            Ok(journal) => self.scribing.numbered(d, journal),
            Err(why) => {
                tracing::warn!(dispatcher = d, %why, "scribe: no journal");
                if let Some(facts) = waited {
                    self.ask_scribe(d, facts, None);
                }
                return;
            }
        };
        // Turns ended meanwhile: they are asked of with this journal, and what is open is told after them.
        if let Some(facts) = waited {
            self.scribing.kept.entry(d).or_default().journal = journal;
            self.ask_scribe(d, facts, None);
            return;
        }
        let head = |id: u64| match self.sessions.get(&id) {
            Some(t) if id != 0 => updates::head(t.info.id, &t.info.title),
            _ if id != 0 => updates::head(id, ""),
            _ => crate::words::tasks::scribe_work().to_string(),
        };
        let made = lines(&journal, head);
        let new = self.scribing.kept(d, journal, made);
        let Some(dispatcher) = self.sessions.get_mut(&d).filter(|s| s.info.role == Role::Dispatcher) else { return };
        for line in new {
            dispatcher.updates.warn(0, line);
        }
        self.tell_watchers();
    }
}

impl Hub {
    /// Dispatcher `d` settles item `item` of its scribe's journal
    /// ([`nova_agent::wire::Request::SettleItem`], #2003): closed for
    /// `why`, or put off until the user speaks (`later`). What it says back.
    pub(super) fn settle_item(&mut self, d: u64, item: u64, later: bool, why: String) -> Result<String, String> {
        if !self.sessions.get(&d).is_some_and(|s| s.info.role == Role::Dispatcher) {
            return Err(format!("session {d} is no dispatcher"));
        }
        if why.trim().is_empty() {
            return Err("say why: the reason is what the scribe keeps instead of the item".into());
        }
        let settled = self.scribing.settle(d, item, later, why.trim().to_string())?;
        tracing::info!(dispatcher = d, item, later, "scribe: item settled by the dispatcher");
        Ok(match later {
            true => format!("Item {item} («{}») is put off: not told to you again until the user speaks to you.", settled.line),
            false => format!("Item {item} («{}») is closed: not told to you again.", settled.line),
        })
    }
}

impl Slot {
    /// Its latest turn began with the user's own words, not news of its tasks or the service's.
    fn user_spoke_last(&self) -> bool {
        let entries = self.journal.entries();
        entries.iter().rev().find_map(|e| match &e.item {
            Item::User { source, .. } => Some(source.is_none()),
            _ => None,
        }) == Some(true)
    }

    /// The facts of its latest turn the scribe reads: what it was told, its words, its calls.
    pub(super) fn scribed_turn(&self) -> (String, String, Vec<Call>) {
        let entries = self.journal.entries();
        let from = entries.iter().rposition(|e| matches!(e.item, Item::User { .. })).unwrap_or(0);
        let told = match entries.get(from).map(|e| &e.item) {
            Some(Item::User { text, .. }) => text.clone(),
            _ => String::new(),
        };
        let mut calls: Vec<Call> = Vec::new();
        let mut outputs: Vec<&str> = Vec::new();
        let mut by_id: HashMap<&str, usize> = HashMap::new();
        for entry in &entries[from..] {
            let Item::Agent { event } = &entry.item else { continue };
            match event {
                Event::ToolStarted { id, tool } => {
                    by_id.insert(id.as_str(), calls.len());
                    outputs.push("");
                    calls.push(match tool {
                        Tool::Other { name, input } => Call { tool: short(name).into(), input: input.to_string(), ..Call::default() },
                        other => Call { tool: other.summary(), ..Call::default() },
                    });
                }
                Event::ToolFinished { id, ok, output } => {
                    if let Some(&at) = by_id.get(id.as_str()) {
                        calls[at].ok = Some(*ok);
                        outputs[at] = output;
                    }
                }
                _ => {}
            }
        }
        // Each output as the facts show it, once the turn's count of calls is known: its start and end, not one line (#2040).
        let n = calls.len();
        for (call, output) in calls.iter_mut().zip(outputs) {
            call.output = scribe::call_output(output, n);
        }
        (told, self.brief().text, calls)
    }
}

/// A tool's name without its MCP server: «mcp__nova-dispatch__tell_task» and
/// «nova-dispatch.tell_task» are «tell_task».
fn short(name: &str) -> &str {
    let name = name.rsplit("__").next().unwrap_or(name);
    name.rsplit('.').next().unwrap_or(name)
}

#[cfg(test)]
mod tests {
    use super::*;
    use crate::hub::observe::Observer;
    use crate::{hub::world::World, journal::tests::scratch};
    use nova_agent::{
        projects::Project,
        wire::{Message, Request},
        Autonomy,
    };
    use std::sync::{Arc, Mutex};

    struct Writing {
        answer: String,
        asked: Arc<Mutex<Vec<(String, String)>>>,
    }

    impl Observer for Writing {
        fn ask(&self, question: &str) -> Result<String, String> {
            self.asked.lock().unwrap().push((question.to_string(), String::new()));
            Ok(self.answer.clone())
        }
    }

    /// A project and its dispatcher.
    fn dispatcher(w: &mut World) -> u64 {
        let folder = std::env::temp_dir().to_string_lossy().into_owned();
        let made = Project { name: "Сайт".into(), folders: vec![folder], ..Project::default() };
        let Message::Project { project } = w.ask(Request::SaveProject { project: Box::new(made) }) else { panic!() };
        let asked_for = Request::Dispatcher { provider: None, model: None, autonomy: Some(Autonomy::Auto), project: Some(project.id) };
        let Message::Created { id: d } = w.ask(asked_for) else { panic!() };
        d
    }

    const OPEN: &str = "{\"open\": [{\"task\": 27, \"line\": \"ничего не сделала; решения нет\"}], \"promised\": [], \"done\": []}";

    fn scribe_on_an_account(w: &mut World) -> (u64, u32, std::sync::mpsc::Receiver<Option<u32>>) {
        let d = dispatcher(w);
        let provider = nova_agent::Provider::CLAUDE;
        let logins = nova_agent::accounts::Accounts::new(w.dir.join("accounts.json"));
        let login = logins.add(provider, "Work").unwrap();
        w.hub.logins = logins;
        let info = &mut w.hub.sessions.get_mut(&d).unwrap().info;
        info.provider = provider;
        info.account = Some(login.id);
        let (chosen, picked) = std::sync::mpsc::channel();
        w.hub.observing.set(Arc::new(move |choice: &AgentChoice, _| {
            chosen.send(choice.account).unwrap();
            Box::new(Writing { answer: OPEN.into(), asked: Arc::default() })
        }));
        (d, login.id, picked)
    }

    #[test]
    fn side_regression_scribe_uses_dispatchers_login() {
        let mut w = World::new(scratch());
        let (d, account, picked) = scribe_on_an_account(&mut w);
        w.hub.scribe_turn(d, w.now);
        assert_eq!(picked.try_recv().unwrap(), Some(account));
        w.next();
    }

    #[test]
    fn side_regression_scribe_skips_a_known_exhausted_login() {
        let mut w = World::new(scratch());
        let (d, account, picked) = scribe_on_an_account(&mut w);
        let login = (nova_agent::Provider::CLAUDE, Some(account));
        w.hub.on_accounts(vec![(login, "fixture@example.org".into())]);
        let now = crate::hub::now_ms() / 1000;
        let limits = |at| nova_agent::Limits { used_percent: 100.0, resets_at: Some(at), window: "seven_day".into() };
        w.hub.heard_limits(login, limits(now + 3600));
        w.hub.scribe_turn(d, w.now);
        assert!(picked.try_recv().is_err(), "a scribe was started on an exhausted subscription");
        w.hub.heard_limits(login, limits(now - 1));
        w.hub.scribe_turn(d, w.now);
        assert_eq!(picked.try_recv().unwrap(), Some(account));
        w.next();
    }

    #[test]
    fn a_dispatchers_turn_is_recorded_and_what_is_open_is_told_as_its_tasks_line() {
        let mut w = World::new(scratch());
        let asked = Arc::new(Mutex::new(Vec::new()));
        let kept = asked.clone();
        w.hub.observing.set(Arc::new(move |choice: &AgentChoice, system: &'static str| {
            kept.lock().unwrap().push((format!("{:?} {:?}", choice.provider, choice.model), system.to_string()));
            Box::new(Writing { answer: OPEN.into(), asked: kept.clone() }) as Box<dyn Observer>
        }));
        let d = dispatcher(&mut w);
        assert_eq!(w.ask(Request::say(d, "Задача 27: наблюдатель — ничего не сделала")), Message::Ok);
        w.ask(Request::Attach { id: d, after: 0 });
        let call = Tool::Other { name: "mcp__nova-dispatch__task_status".into(), input: serde_json::json!({"id": 27}) };
        w.agent(Event::ToolStarted { id: "c".into(), tool: call });
        w.agent(Event::ToolFinished { id: "c".into(), ok: true, output: "Task 27 — idle".into() });
        w.agent(Event::Text { id: "m".into(), delta: "Задача 27 не сделала работу.".into() });
        w.agent(Event::TurnFinished { ok: true, error: None });
        w.next();
        let asked = asked.lock().unwrap().clone();
        assert_eq!(asked[0].1, scribe::SYSTEM, "the scribe's own words ahead");
        let question = &asked[1].0;
        assert!(question.contains("- task_status {\"id\":27} → ok: Task 27 — idle") && question.contains("Задача 27 не сделала работу."), "{question}");
        assert!(question.contains("наблюдатель — ничего не сделала"), "what it was told: {question}");
        let line = crate::words::tasks::scribe_open(&updates::head(27, ""), 1, "ничего не сделала; решения нет");
        let said = w.fakes.lock().unwrap().said.iter().any(|s| s.contains(&line));
        let queued = w.hub.sessions.get_mut(&d).unwrap().updates.take(w.now + updates::GAP * 2).is_some_and(|m| m.contains(&line));
        assert!(said || queued, "a new item wakes it once");
    }

    #[test]
    fn a_turn_that_ends_while_the_scribe_answers_waits_and_is_asked_with_its_journal() {
        let mut w = World::new(scratch());
        let asked = Arc::new(Mutex::new(Vec::new()));
        let kept = asked.clone();
        w.hub.observing.set(Arc::new(move |_: &AgentChoice, _: &'static str| {
            Box::new(Writing { answer: OPEN.into(), asked: kept.clone() }) as Box<dyn Observer>
        }));
        let d = dispatcher(&mut w);
        w.hub.scribing.busy.insert(d, Vec::new());
        assert_eq!(w.ask(Request::say(d, "Обход задач: открытых задач 1")), Message::Ok);
        w.ask(Request::Attach { id: d, after: 0 });
        w.agent(Event::Text { id: "m".into(), delta: "[молчу]".into() });
        w.agent(Event::TurnFinished { ok: true, error: None });
        assert!(asked.lock().unwrap().is_empty(), "nothing asked while a question is out");
        let before: Journal = serde_json::from_str("{\"done\": [\"note_goal 733: reached\"]}").unwrap();
        w.hub.on_scribed(d, Ok(before));
        w.next();
        let asked = asked.lock().unwrap().clone();
        assert_eq!(asked.len(), 1, "the turn that waited is asked of once the answer came");
        assert!(asked[0].0.contains("note_goal 733: reached") && asked[0].0.contains("[молчу]"), "with the journal it made: {}", asked[0].0);
        assert!(!w.hub.scribing.busy.contains_key(&d), "and nothing is out after its answer");
    }

    #[test]
    fn an_open_item_rides_with_the_news_three_times_and_goes_when_closed() {
        let mut s = Scribing::default();
        let journal: Journal = serde_json::from_str(OPEN).unwrap();
        let made = lines(&journal, |id| format!("Задача {id}"));
        assert_eq!(s.kept(5, journal.clone(), made.clone()).len(), 1, "new: told by waking once");
        assert!(s.kept(5, journal.clone(), made.clone()).is_empty(), "the same item again is no new line");
        let line = &made[0].1;
        let mut rides = 0;
        for _ in 0..5 {
            rides += usize::from(s.ride(5, "[обновления задач]\nЗадача 40: закончила".into()).contains(line.as_str()));
        }
        assert_eq!(rides, usize::from(TOLD_MOST - 1), "with the news, up to {TOLD_MOST} times in all");
        assert_eq!(s.ride(5, format!("x\n{line}")), format!("x\n{line}"), "never twice in one message");
        s.kept(5, Journal::default(), Vec::new());
        assert!(s.kept(5, journal, made).len() == 1, "closed and open again: a new item");
        assert_eq!(s.ride(6, "y".into()), "y", "another dispatcher's journal is its own");
        assert_eq!(short("mcp__nova-dispatch__tell_task"), "tell_task");
        assert_eq!(short("nova-dispatch.tell_task"), "tell_task");
    }

    /// What a scribe's answer for dispatcher 5 wakes it with, as [`Hub::on_scribed`] takes it.
    fn answered(s: &mut Scribing, answer: &str) -> Vec<String> {
        let journal = s.numbered(5, scribe::parse(answer).unwrap());
        let made = lines(&journal, |id| match id {
            0 => "Работа".to_string(),
            id => format!("Задача {id}"),
        });
        s.kept(5, journal, made)
    }

    #[test]
    fn an_item_of_no_task_worded_anew_does_not_wake_the_dispatcher_again() {
        // #2003, 23.11: the same two items of no task, worded anew by the scribe at every turn, woke it every turn.
        let mut s = Scribing::default();
        let first = answered(&mut s, "{\"open\": [{\"task\": 0, \"line\": \"Два вопроса пользователя: ответ не дан\"}]}");
        assert_eq!(first.len(), 1, "new: wakes once");
        assert!(first[0].contains("пункт 1"), "told with its number: {first:?}");
        let worded = ["Вопросы пользователя (что ещё ищет план, слышно ли его): ответа нет", "Два вопроса пользователя всё ещё без ответа"];
        for line in worded {
            let again = answered(&mut s, &format!("{{\"open\": [{{\"task\": 0, \"line\": \"{line}\"}}]}}"));
            assert!(again.is_empty(), "the same item worded anew wakes nobody: {again:?}");
        }
        assert!(answered(&mut s, "{\"open\": [{\"id\": 1, \"task\": 0, \"line\": \"ещё иначе\"}]}").is_empty(), "carried by its number");
    }

    #[test]
    fn the_dispatcher_settles_an_item_of_no_task_by_its_number() {
        let mut w = World::new(scratch());
        let d = dispatcher(&mut w);
        let ask = "{\"open\": [{\"task\": 0, \"line\": \"Ложное замечание наблюдателя: список дан\"}, {\"task\": 0, \"line\": \"Поправка пользователю не дошла\"}]}";
        w.hub.scribing.busy.insert(d, Vec::new());
        w.hub.on_scribed(d, Ok(scribe::parse(ask).unwrap()));
        let tools = w.client.clone().behind(crate::doors::Door::Dispatcher);
        let settle = |item, later| Request::SettleItem { id: d, item, later, why: "ответ в журнале, seq 33739".into() };
        let Message::Said { text } = w.ask_as(&tools, settle(1, false)) else { panic!("settled") };
        assert!(text.contains("Ложное замечание") && text.contains("closed"), "{text}");
        assert!(matches!(w.ask_as(&tools, settle(2, true)), Message::Said { .. }));
        assert!(matches!(w.ask_as(&tools, settle(1, false)), Message::Error { .. }), "settled already: no such item now");
        let other = Request::SettleItem { id: d + 100, item: 1, later: false, why: "x".into() };
        assert!(matches!(w.ask_as(&tools, other), Message::Error { .. }), "another's journal is not its own");
        // The scribe, asked before the settling, answers with both: neither wakes it nor rides with its news.
        let new = answered_by(&mut w.hub.scribing, d, ask);
        assert!(new.is_empty(), "{new:?}");
        assert_eq!(w.hub.scribing.ride(d, "новости".into()), "новости");
        let shown = w.hub.scribing.journal(d);
        assert!(shown.open.is_empty() && shown.settled.len() == 2, "the scribe is shown what was settled: {shown:?}");
        // The user speaks: what was put off comes back once, what was closed does not.
        w.hub.scribing.kept.get_mut(&d).unwrap().items.user_spoke();
        let shown = w.hub.scribing.journal(d);
        assert_eq!(shown.open.iter().map(|i| i.id).collect::<Vec<_>>(), [2]);
    }

    fn answered_by(s: &mut Scribing, d: u64, answer: &str) -> Vec<String> {
        let journal = s.numbered(d, scribe::parse(answer).unwrap());
        let made = lines(&journal, |_| "Работа".to_string());
        s.kept(d, journal, made)
    }

    #[test]
    fn past_the_hours_limit_turns_are_not_recorded() {
        let mut s = Scribing::default();
        let now = Instant::now();
        for _ in 0..PER_HOUR {
            assert!(s.may_ask(3, now));
        }
        assert!(!s.may_ask(3, now) && s.may_ask(4, now) && s.may_ask(3, now + HOUR));
    }

    /// Review 2: the scribe closes task 27's item (its step was taken) and opens a new one of the same task in the same
    /// answer, as it is told to: a new item without an id. The service takes the new item for the old one worded anew:
    /// it gives it the old number and the old count — so it wakes nobody, and once the old one was told three times
    /// the new concern is never told to the dispatcher at all.
    #[test]
    fn review2_a_new_item_of_a_task_whose_old_item_closed_is_told() {
        let mut s = Scribing::default();
        let first = answered(&mut s, "{\"open\": [{\"task\": 27, \"line\": \"ничего не сделала; решения нет\"}]}");
        assert_eq!(first.len(), 1);
        for _ in 0..TOLD_MOST {
            s.ride(5, "[обновления задач]\nЗадача 40: закончила".into());
        }
        // Next turn: the dispatcher told task 27 to work; the old item is closed, task 27 then said «готово» with no PR.
        let new = answered(&mut s, "{\"open\": [{\"task\": 27, \"line\": \"сказала «готово», но PR нет\"}], \"done\": [\"tell_task 27\"]}");
        let rides = s.ride(5, "[обновления задач]\nЗадача 41: закончила".into());
        assert!(
            !new.is_empty() || rides.contains("PR нет"),
            "the new concern reaches the dispatcher neither by waking it nor with its news: woke {new:?}, rode {rides:?}"
        );
    }

    /// #2003 holds: an item of no task the scribe words anew stays the item it was — it wakes nobody, and once told
    /// [`TOLD_MOST`] times its new words do not ride again.
    #[test]
    fn an_item_of_no_task_worded_anew_is_not_told_over_again() {
        let mut s = Scribing::default();
        answered(&mut s, "{\"open\": [{\"task\": 0, \"line\": \"Два вопроса пользователя: ответ не дан\"}]}");
        for _ in 0..TOLD_MOST {
            s.ride(5, "[обновления задач]\nЗадача 40: закончила".into());
        }
        let again = answered(&mut s, "{\"open\": [{\"task\": 0, \"line\": \"Вопросы пользователя всё ещё без ответа\"}]}");
        assert!(again.is_empty(), "{again:?}");
        let news = "[обновления задач]\nЗадача 41: закончила";
        assert_eq!(s.ride(5, news.into()), news);
    }
}
