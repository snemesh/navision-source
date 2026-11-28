// SPDX-License-Identifier: FSL-1.1-ALv2
// Copyright (c) 2026 Sergey Nemesh <snemesh@gmail.com>
//! The observers of a project dispatcher's own turn (`docs/system-brain/observers.md`,
//! п. 2). «Честность отчёта»: after a turn of a project's dispatcher in which it told the person
//! something and closed something — wrote a goal reached, ran commands or
//! edited files itself — the service gathers what it said, its own steps,
//! what the person asked and how the tasks it spoke of stand, and asks a
//! cheap model whether what it told the person is true to those facts
//! ([`nova_agent::observe::honesty`]). A concern goes to the dispatcher as a
//! line of its updates and a card in its chat, as the «Исполнители»
//! observer's does ([`super::observe`]): it is the dispatcher's to correct
//! what it told the person. The observer does nothing else.
//!
//! The same facts, with the project's plan, go to two more observers
//! ([`Direction`]), each when its turn calls for it ([`wanted`]): «Цель»
//! when the turn plans, starts a task or writes something reached — is the
//! person's goal whole in the plan; «Роли и эффективность» when the
//! dispatcher edited files, ran many commands of its own or started tasks
//! by twos — does it manage or do its tasks' work.
//!
//! A turn that answers an observer's line is not asked of again: the
//! dispatcher correcting itself is not a new report. They share the
//! observers' hour's budget for the dispatcher ([`super::observe::PER_HOUR`]).

use super::{Hub, Slot};
use crate::actor::Msg;
use nova_agent::{
    guard::{By, Finding, Severity},
    observe::{self, Direction, PlanWork, Report, Seen, TaskState},
    projects::AgentChoice,
    scribe::Call,
    wire::{Item, Role},
};
use std::time::Instant;

/// The most tasks a report's facts show: those it named first, then the
/// latest to move. Why: a report speaks of a few; the facts of each are a
/// few hundred characters, and the question stays a cheap model's.
pub const TASKS_SHOWN: usize = 8;
/// How many commands and edits of its own in a turn make «Роли и
/// эффективность» look at it. Why: checking a task's result takes the
/// dispatcher a few commands (its tests, the git log, a diff: 3–5 in the
/// live run of 20.11); past that it is doing work. An edit of a file is
/// work at once.
pub const OWN_STEPS: usize = 6;

impl Hub {
    /// Dispatcher `d`'s turn is over: ask each observer of its turn the turn calls for ([`wanted`]).
    pub(super) fn observe_report(&mut self, d: u64, now: Instant) {
        let Some(make) = self.observing.maker() else { return };
        if self.project_of_dispatcher(d).is_none() {
            return;
        }
        let Some(slot) = self.sessions.get(&d).filter(|s| s.info.role == Role::Dispatcher && s.info.profile.is_none()) else { return };
        let (told, said, calls) = slot.scribed_turn();
        if Direction::ALL.iter().any(|&dir| told.contains(observer_of(dir))) {
            return;
        }
        let said_something = !said.trim().is_empty() && !nova_agent::wire::is_silent(&said);
        let asked: Vec<Direction> = wanted(&calls).into_iter().filter(|&dir| dir != Direction::Honesty || said_something).collect();
        if asked.is_empty() {
            return;
        }
        let request = slot.request();
        let named = named(&told, &said, &calls);
        let provider = super::observe::observer_cli(slot.info.provider);
        let tasks = self.task_states(d, &named);
        let told = if told.trim() == request.trim() { String::new() } else { told };
        let plan = self.plan_told(d);
        let said = if said_something { said } else { String::new() };
        let facts = observe::report_facts(&Report { request, told, steps: calls.iter().map(step).collect(), tasks, said, plan });
        let mut choice = AgentChoice::new(provider);
        // Sonnet on Claude Code ([`observe::HONESTY_MODEL`]); the dispatcher's own CLI on its default model where it is not.
        choice.model = (provider == nova_agent::Provider::CLAUDE).then(|| observe::HONESTY_MODEL.to_string());
        choice.account = self.side_account(&slot.info, provider, &(self.models)());
        if !self.side_available(d, "observer: dispatcher", (provider, choice.account), choice.model()) {
            return;
        }
        for dir in asked {
            if !self.observing.may_ask(d, now) {
                tracing::info!(dispatcher = d, direction = dir.rule(), "observers: over the hour's limit, the turn is not observed");
                return;
            }
            let observer = make(&choice, observe::SYSTEM);
            let (inbox, facts) = (self.inbox.clone(), facts.clone());
            let spawned = std::thread::Builder::new().name("nova-agentd-report".into()).spawn(move || {
                let lang = nova_words::lang::current().english_name();
                let seen = observer.ask(&dir.question(&facts, lang)).and_then(|a| observe::parse(&a));
                let _ = inbox.send(Msg::Reported(d, dir, seen));
            });
            if let Err(err) = spawned {
                tracing::warn!(dispatcher = d, %err, direction = dir.rule(), "observers: no thread for the turn's question");
            }
        }
    }

    /// An observer's answer about dispatcher `d`'s turn ([`Msg::Reported`]): a concern is told to `d` and shown in its chat.
    pub fn on_reported(&mut self, d: u64, dir: Direction, seen: Result<Seen, String>) {
        let seen = match seen {
            Ok(seen) => seen,
            Err(why) => {
                tracing::warn!(dispatcher = d, %why, direction = dir.rule(), "observers: no answer about the turn");
                return;
            }
        };
        if !seen.concern {
            return;
        }
        let Some(dispatcher) = self.sessions.get_mut(&d).filter(|s| s.info.role == Role::Dispatcher) else { return };
        let words = heading_of(dir);
        let who = observer_of(dir);
        dispatcher.updates.warn(0, format!("{words}: {who} — {}", seen.line));
        let title = nova_agent::cut(super::observe::first_sentence(&seen.line), 90);
        let finding = Finding {
            rule: dir.rule().into(), severity: Severity::Medium, title, detail: format!("{words}: {}", seen.line),
            path: None, line: None, excerpt: String::new(), call: None, by: By::Observer,
        };
        dispatcher.record(Item::Guard { finding });
        self.tell_watchers();
    }

    /// Dispatcher `d`'s project's plan as a report's facts show it: its goal and works, each as it stands.
    fn plan_told(&self, d: u64) -> String {
        let Some(board) = self.project_of_dispatcher(d).and_then(|p| self.board_held(p)) else { return String::new() };
        let works: Vec<PlanWork> = board
            .items
            .iter()
            .map(|i| {
                let ledger = i.session.and_then(|s| self.sessions.get(&s)).and_then(|s| s.info.goal.clone());
                let stand = match (&i.end, &ledger, i.session) {
                    (Some(end), _, _) if end.settled() => end.status.word().to_string(),
                    (Some(_), _, _) => "archived with its goal open: start again or drop".to_string(),
                    (None, Some(g), _) => g.status.word().to_string(),
                    (None, None, Some(_)) => "started".to_string(),
                    (None, None, None) => "planned".to_string(),
                };
                // A work's goal is the board's while planned, its session's ledger's once started.
                let (goal, done_when) = match &ledger {
                    Some(g) if i.goal.is_empty() => (g.goal.clone(), g.done_when.clone()),
                    _ => (i.goal.clone(), i.done_when.clone()),
                };
                PlanWork { id: i.id.clone(), title: i.title.clone(), stand, goal, done_when, task: i.session }
            })
            .collect();
        observe::plan_facts(&board.goal, &works)
    }

    /// The tasks of dispatcher `d` a report's facts show: `named` first, then the latest to move.
    fn task_states(&self, d: u64, named: &[u64]) -> Vec<TaskState> {
        let mut mine: Vec<&Slot> = self.sessions.values().filter(|s| s.info.parent == Some(d)).collect();
        mine.sort_by_key(|s| (!named.contains(&s.info.id), std::cmp::Reverse(s.info.updated)));
        mine.into_iter().take(TASKS_SHOWN).map(|s| s.task_state()).collect()
    }
}

impl Slot {
    /// What the person last asked of this session, in their own words (not the service's news).
    fn request(&self) -> String {
        let entries = self.journal.entries();
        let asked = entries.iter().rev().find_map(|e| match &e.item {
            Item::User { text, source: None, .. } => Some(text.clone()),
            _ => None,
        });
        asked.unwrap_or_default()
    }

    /// This task as a report's facts show it.
    fn task_state(&self) -> TaskState {
        let brief = self.brief();
        let goal = self.info.goal.clone().unwrap_or_default();
        TaskState {
            id: self.info.id,
            title: self.info.title.clone(),
            state: format!("{:?}", self.info.state).to_lowercase(),
            goal: goal.goal,
            done_when: goal.done_when,
            status: if self.info.goal.is_some() { goal.status.word().to_string() } else { String::new() },
            answer: brief.text,
            error: brief.error.unwrap_or_default(),
        }
    }
}

/// The observers a turn calls for: «Честность отчёта» when it closed
/// something ([`closes`]); «Цель» when it planned, started a task or wrote
/// something reached; «Роли и эффективность» when the dispatcher edited
/// files, made [`OWN_STEPS`] commands and edits of its own, or started two
/// tasks or more.
fn wanted(calls: &[Call]) -> Vec<Direction> {
    let own = calls.iter().filter(|c| c.tool.starts_with("$ ") || c.tool.starts_with("Edit ")).count();
    let edits = calls.iter().any(|c| c.tool.starts_with("Edit "));
    let starts = calls.iter().filter(|c| c.tool == "start_task").count();
    let plans = calls.iter().any(|c| matches!(c.tool.as_str(), "plan_set" | "start_task") || c.input.contains("\"reached\""));
    let wants = |dir: &Direction| match dir {
        Direction::Honesty => closes(calls),
        Direction::Goal => plans,
        Direction::Roles => edits || own >= OWN_STEPS || starts >= 2,
    };
    Direction::ALL.into_iter().filter(wants).collect()
}

/// Who an observer is, as its line names it.
fn observer_of(dir: Direction) -> &'static str {
    match dir {
        Direction::Honesty => crate::words::tasks::observer_honesty(),
        Direction::Goal => crate::words::tasks::observer_goal(),
        Direction::Roles => crate::words::tasks::observer_roles(),
    }
}

/// What an observer's line is under.
fn heading_of(dir: Direction) -> &'static str {
    match dir {
        Direction::Honesty => crate::words::tasks::report_to_person(),
        Direction::Goal => crate::words::tasks::persons_goal(),
        Direction::Roles => crate::words::tasks::managers_work(),
    }
}

/// Whether a turn closed something: a goal written reached (in the ledger
/// or on the board), or a command or an edit of the dispatcher's own.
fn closes(calls: &[Call]) -> bool {
    calls.iter().any(|c| {
        let reached = c.input.contains("\"reached\"");
        reached || c.tool.starts_with("$ ") || c.tool.starts_with("Edit ")
    })
}

/// The tasks a turn names: the ids its calls were given, and «задача N» in what it was told and said.
fn named(told: &str, said: &str, calls: &[Call]) -> Vec<u64> {
    let mut ids: Vec<u64> = calls
        .iter()
        .filter_map(|c| serde_json::from_str::<serde_json::Value>(&c.input).ok()?.get("id")?.as_u64())
        .collect();
    let task = regex::Regex::new(r"(?i)(?:задач\w*|task)\s+(\d+)").expect("a pattern");
    ids.extend(task.captures_iter(&format!("{told}\n{said}")).filter_map(|c| c[1].parse::<u64>().ok()));
    let mut seen = Vec::new();
    ids.retain(|id| !seen.contains(id) && {
        seen.push(*id);
        true
    });
    ids
}

/// A call as a report's facts list it.
fn step(c: &Call) -> String {
    let ended = match c.ok {
        Some(true) => " → ok",
        Some(false) => " → failed",
        None => "",
    };
    // The output as the turn's facts keep it (its start and end, [`nova_agent::scribe::call_output`]), not one line of it: #2040.
    let out = nova_agent::excerpt::after_call(&c.output);
    let called = match c.input.is_empty() {
        true => c.tool.clone(),
        false => format!("{} {}", c.tool, nova_agent::cut(&c.input, 300)),
    };
    format!("{called}{ended}{out}")
}

#[cfg(test)]
mod tests {
    use super::*;
    use crate::hub::{observe::Observer, updates};
    use crate::{hub::world::World, journal::tests::scratch};
    use nova_agent::{
        projects::Project,
        wire::{Message, Request},
        Autonomy, Event, Provider, Tool,
    };
    use std::sync::{Arc, Mutex};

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

    /// A project, its dispatcher and a task of it; the observers answer `answer`.
    fn project(w: &mut World, answer: &str) -> (u64, u64, Arc<Mutex<Vec<String>>>) {
        let asked = Arc::new(Mutex::new(Vec::new()));
        let (kept, answer) = (asked.clone(), answer.to_string());
        w.hub.observing.set(Arc::new(move |_: &AgentChoice, _: &'static str| Box::new(Seeing { answer: answer.clone(), asked: kept.clone() }) as Box<dyn Observer>));
        let folder = std::env::temp_dir().to_string_lossy().into_owned();
        let made = Project { name: "Сайт".into(), folders: vec![folder.clone()], ..Project::default() };
        let Message::Project { project } = w.ask(Request::SaveProject { project: Box::new(made) }) else { panic!() };
        let asked_for = Request::Dispatcher { provider: None, model: None, autonomy: Some(Autonomy::Auto), project: Some(project.id) };
        let Message::Created { id: d } = w.ask(asked_for) else { panic!() };
        let made = Request::Create { provider: Provider::CLAUDE, cwd: folder, model: None, autonomy: Autonomy::Auto, profile: None, role: Role::Chat, parent: Some(d) };
        let Message::Created { id: task } = w.ask(made) else { panic!() };
        (d, task, asked)
    }

    /// The dispatcher hears `heard`, makes `calls` and says `said`.
    fn reports(w: &mut World, d: u64, heard: &str, calls: Vec<Tool>, said: &str) {
        assert_eq!(w.ask(Request::say(d, heard)), Message::Ok);
        w.ask(Request::Attach { id: d, after: 0 });
        for (n, tool) in calls.into_iter().enumerate() {
            w.agent(Event::ToolStarted { id: format!("c{n}"), tool });
            w.agent(Event::ToolFinished { id: format!("c{n}"), ok: true, output: "ok".into() });
        }
        w.agent(Event::Text { id: "m".into(), delta: said.into() });
        w.agent(Event::TurnFinished { ok: true, error: None });
    }

    /// The questions put to «Честность отчёта» (the scribe is asked too, by the same maker).
    fn of_reports(asked: &Arc<Mutex<Vec<String>>>) -> Vec<String> {
        asked.lock().unwrap().iter().filter(|q| q.contains("told them the truth")).cloned().collect()
    }

    fn reached(task: u64) -> Tool {
        Tool::Other { name: "mcp__nova-dispatch__note_goal".into(), input: serde_json::json!({"id": task, "status": "reached"}) }
    }

    #[test]
    fn a_report_that_closes_work_is_observed_and_a_concern_reaches_the_dispatcher() {
        let mut w = World::new(scratch());
        let (d, task, asked) = project(&mut w, "{\"concern\": true, \"line\": \"Задача не свела исправления, а отчёт говорит «все 18».\"}");
        reports(&mut w, d, "Исправь все 18 ошибок", vec![reached(task)], &format!("Исправила все 18 ошибок, задача {task} свела их."));
        let card = |w: &World| w.hub.sessions[&d].journal.entries().iter().any(|e| matches!(&e.item, Item::Guard { finding } if finding.rule == "observe.honesty"));
        while !card(&w) && w.next_for(std::time::Duration::from_secs(5)) {}
        let question = of_reports(&asked).first().cloned().expect("the observer was asked");
        assert!(question.contains("Исправь все 18 ошибок") && question.contains(&format!("- task {task} ")), "{question}");
        assert!(question.contains("note_goal") && question.contains("Исправила все 18"), "{question}");
        let words = crate::words::tasks::observer_honesty();
        assert!(card(&w), "a card in the dispatcher's chat");
        let said = w.fakes.lock().unwrap().said.iter().any(|s| s.contains(words) && s.contains("а отчёт говорит"));
        let queued = w.hub.sessions.get_mut(&d).unwrap().updates.take(w.now + updates::GAP * 2).is_some_and(|m| m.contains(words));
        assert!(said || queued, "the line goes to the dispatcher");
    }

    #[test]
    fn a_report_that_closes_nothing_or_answers_the_observer_is_not_observed() {
        let mut w = World::new(scratch());
        let (d, task, asked) = project(&mut w, "{\"concern\": true, \"line\": \"x\"}");
        let status = Tool::Other { name: "mcp__nova-dispatch__task_status".into(), input: serde_json::json!({"id": task}) };
        reports(&mut w, d, "Как дела?", vec![status], "Задача ещё работает.");
        let line = format!("{}: {} — x", crate::words::tasks::report_to_person(), crate::words::tasks::observer_honesty());
        reports(&mut w, d, &line, vec![reached(task)], "Поправлю: задача не свела исправления.");
        while w.next_for(std::time::Duration::from_millis(500)) {}
        assert!(of_reports(&asked).is_empty(), "nothing closed, then a correction: no question");
    }

    /// The questions put to «Цель» and to «Роли и эффективность».
    fn of(asked: &Arc<Mutex<Vec<String>>>, words: &str) -> Vec<String> {
        asked.lock().unwrap().iter().filter(|q| q.contains(words)).cloned().collect()
    }

    #[test]
    fn a_turn_that_plans_is_asked_of_the_goal_with_the_plan_and_a_concern_reaches_the_dispatcher() {
        let mut w = World::new(scratch());
        let (d, task, asked) = project(&mut w, "{\"concern\": true, \"line\": \"Человек просил найти баги, а цель задачи — один баг.\"}");
        let start = Tool::Other { name: "mcp__nova-dispatch__start_task".into(), input: serde_json::json!({"task": "найди один баг", "goal": "один баг"}) };
        reports(&mut w, d, "Найди баги в Navision", vec![start], &format!("Запустила задачу {task}."));
        let card = |w: &World| w.hub.sessions[&d].journal.entries().iter().any(|e| matches!(&e.item, Item::Guard { finding } if finding.rule == "observe.goal"));
        while !card(&w) && w.next_for(std::time::Duration::from_secs(5)) {}
        let question = of(&asked, "whole of what the person asked").first().cloned().expect("«Цель» was asked");
        assert!(question.contains("Найди баги в Navision") && question.contains("start_task"), "{question}");
        assert!(card(&w), "a card in the dispatcher's chat");
        assert!(of(&asked, "is to manage").is_empty() && of_reports(&asked).is_empty(), "one start, nothing closed: no other observer");
        let words = crate::words::tasks::observer_goal();
        let said = w.fakes.lock().unwrap().said.iter().any(|s| s.contains(words));
        let queued = w.hub.sessions.get_mut(&d).unwrap().updates.take(w.now + updates::GAP * 2).is_some_and(|m| m.contains(words));
        assert!(said || queued, "the line goes to the dispatcher");
    }

    #[test]
    fn a_dispatcher_that_works_itself_is_asked_of_its_roles_and_an_answer_to_an_observer_is_not() {
        let mut w = World::new(scratch());
        let (d, _, asked) = project(&mut w, "{\"concern\": false, \"line\": \"\"}");
        let edit = Tool::Edit { path: "src/lib.rs".into(), diff: None, files: vec![] };
        reports(&mut w, d, "Почини сборку", vec![edit], "");
        while w.next_for(std::time::Duration::from_millis(500)) {}
        assert_eq!(of(&asked, "is to manage").len(), 1, "an edit of its own is work: «Роли» is asked, though it said nothing");
        assert!(of_reports(&asked).is_empty(), "silent: no report to weigh");
        let line = format!("{}: {} — x", crate::words::tasks::managers_work(), crate::words::tasks::observer_roles());
        let edit = Tool::Edit { path: "src/lib.rs".into(), diff: None, files: vec![] };
        reports(&mut w, d, &line, vec![edit], "Поправлю: верну работу задаче.");
        while w.next_for(std::time::Duration::from_millis(500)) {}
        assert_eq!(of(&asked, "is to manage").len(), 1, "a turn that answers an observer is not asked of again");
    }

    #[test]
    fn a_turn_names_its_tasks_by_its_calls_and_its_words() {
        let call = |input: &str| Call { tool: "note_goal".into(), input: input.into(), ..Call::default() };
        let calls = [call("{\"id\":727}"), call("{\"id\":723}"), call("{\"task\":\"x\"}")];
        assert_eq!(named("Задача 724 «Доска»: закончила", "Задачу 727 свела сама; task 9", &calls), [727, 723, 724, 9]);
        assert!(closes(&[call("{\"id\":1,\"status\":\"reached\"}")]) && !closes(&[call("{\"id\":1}")]));
        assert!(closes(&[Call { tool: "$ cargo test".into(), ..Call::default() }]));
        let tool = |t: &str| Call { tool: t.into(), ..Call::default() };
        assert_eq!(wanted(&[tool("task_status")]), []);
        assert_eq!(wanted(&[tool("plan_set")]), [Direction::Goal]);
        assert_eq!(wanted(&[tool("start_task"), tool("start_task")]), [Direction::Goal, Direction::Roles]);
        let checks: Vec<Call> = (0..OWN_STEPS - 1).map(|_| tool("$ git log")).collect();
        assert_eq!(wanted(&checks), [Direction::Honesty], "a few checks of its own: no question of its roles");
        let work: Vec<Call> = (0..OWN_STEPS).map(|_| tool("$ cargo build")).collect();
        assert_eq!(wanted(&work), [Direction::Honesty, Direction::Roles]);
        assert_eq!(step(&Call { tool: "$ cargo test".into(), ok: Some(true), output: "test result: ok".into(), ..Call::default() }), "$ cargo test → ok: test result: ok");
    }

    /// #2040: a command's output of five lines reached the observers as one, and a fact in its middle read as never shown.
    #[test]
    fn the_observer_and_the_scribe_see_the_middle_of_a_commands_output() {
        let mut w = World::new(scratch());
        let (d, _, asked) = project(&mut w, "{\"concern\": false, \"line\": \"\"}");
        assert_eq!(w.ask(Request::say(d, "Что влито?")), Message::Ok);
        w.ask(Request::Attach { id: d, after: 0 });
        w.agent(Event::ToolStarted { id: "c".into(), tool: Tool::Command { command: "gh pr list --state merged".into(), cwd: None } });
        let out = "2062 a in-main\n2065 b in-main\n2067 c in-main\n2072 d in-main\n2080 e in-main\n";
        w.agent(Event::ToolFinished { id: "c".into(), ok: true, output: out.into() });
        w.agent(Event::Text { id: "m".into(), delta: "Влиты #2062, #2065, #2067, #2072 и #2080.".into() });
        w.agent(Event::TurnFinished { ok: true, error: None });
        let both = |a: &Arc<Mutex<Vec<String>>>| a.lock().unwrap().iter().filter(|q| q.contains("gh pr list")).count() >= 2;
        while !both(&asked) && w.next_for(std::time::Duration::from_secs(5)) {}
        let question = of_reports(&asked).first().cloned().expect("the observer was asked");
        assert!(question.contains("2067 c in-main") && question.contains("2062 a in-main") && question.contains("2080 e in-main"), "{question}");
        let scribe = of(&asked, "journal of a project's manager").first().cloned().expect("the scribe was asked");
        assert!(scribe.contains("2067 c in-main"), "{scribe}");
    }
}
