// SPDX-License-Identifier: FSL-1.1-ALv2
// Copyright (c) 2026 Sergey Nemesh <snemesh@gmail.com>
use crate::{doors::Door, hub::world::World, journal::tests::scratch, server::Client};
use nova_agent::{
    board::{
        stand::Stand,
        store::{BoardStore, FileStore},
        view::{Ask, NoteChange, PlanChange, View},
        Board, Kind, Plan,
    },
    ledger::{Change, Status},
    projects::{Catalog, FileStore as ProjectFileStore, MemoryStore, Project, ProjectStore},
    wire::{Message, Request, Role},
    Autonomy, Provider,
};
use std::time::Duration;

mod delivery;
mod reopen;

/// The pid of the agent whose tools ask by a task's door.
const TASK_PID: u32 = 4242;

/// A world with project «Веб» over a folder of its own: its dispatcher, its folder and its id.
fn project() -> (World, u64, String, String) {
    let mut w = World::new(scratch());
    w.hub.set_projects(Box::new(MemoryStore::default()));
    let dir = w.dir.join("web");
    std::fs::create_dir_all(&dir).unwrap();
    let folder = dir.to_string_lossy().into_owned();
    let made = Project { name: "Веб".into(), folders: vec![folder.clone()], ..Project::default() };
    let Message::Project { project } = w.ask(Request::SaveProject { project: Box::new(made) }) else { panic!() };
    let d = w.hub.list().into_iter().find(|i| i.role == Role::Dispatcher && i.project.as_deref() == Some(project.id.as_str())).unwrap().id;
    (w, d, folder, project.id)
}

/// A session in `cwd` under `parent` (none: the user's own chat).
fn session(w: &mut World, cwd: &str, parent: Option<u64>) -> u64 {
    let (provider, autonomy) = (Provider::CLAUDE, Autonomy::Auto);
    let create = Request::Create { provider, cwd: cwd.into(), model: None, autonomy, profile: None, role: Role::Chat, parent };
    let Message::Created { id } = w.ask(create) else { panic!() };
    id
}

fn seen(message: Message) -> (View, String) {
    match message {
        Message::Board { board, wrote } => (*board, wrote),
        other => panic!("{other:?}"),
    }
}

fn refused(message: Message) -> String {
    match message {
        Message::Error { message } => message,
        other => panic!("{other:?}"),
    }
}

fn work(title: &str, goal: &str, after: &[&str]) -> Request {
    let item = Plan {
        title: Some(title.into()),
        goal: Some(goal.into()).filter(|g: &String| !g.is_empty()),
        done_when: Some("тест зелёный".into()),
        after: Some(after.iter().map(|s| s.to_string()).collect()),
        ..Plan::default()
    };
    plan(None, PlanChange { item: Some(item), ..PlanChange::default() })
}

fn read(project: Option<String>) -> Request {
    Request::Board { project, ask: Ask::Read }
}

fn plan(project: Option<String>, change: PlanChange) -> Request {
    Request::Board { project, ask: Ask::Plan(change) }
}

fn start(item: &str, id: u64) -> Request {
    Request::Board { project: None, ask: Ask::Start { item: item.into(), id } }
}

fn settle(id: u64, why: &str, kept: Option<&str>) -> Request {
    Request::Board { project: None, ask: Ask::Settle { id, why: why.into(), kept: kept.map(String::from) } }
}

fn note(kind: Kind, text: &str) -> Request {
    Request::Board { project: None, ask: Ask::Note(NoteChange { kind, text: text.into(), ..NoteChange::default() }) }
}

fn tools(w: &World) -> Client {
    w.client.clone().behind(Door::Dispatcher)
}

#[test]
fn the_dispatcher_plans_its_projects_work_and_its_task_starts_it_with_the_goal_in_its_ledger() {
    let (mut w, d, folder, _) = project();
    let tools = tools(&w);
    let goal = plan(None, PlanChange { goal: Some("Сайт открывается за секунду".into()), ..PlanChange::default() });
    assert_eq!(seen(w.ask_as(&tools, goal)).0.goal, "Сайт открывается за секунду");
    assert_eq!(seen(w.ask_as(&tools, work("кэш", "Страница берётся из кэша", &[]))).1, "w1");
    let (board, wrote) = seen(w.ask_as(&tools, work("замер", "", &["w1"])));
    assert_eq!((wrote.as_str(), board.name.as_str(), board.works.len()), ("w2", "Веб", 2));
    assert_eq!((board.works[0].stand, board.works[1].stand), (Stand::Ready, Stand::Planned));

    let task = session(&mut w, &folder, Some(d));
    let (board, wrote) = seen(w.ask_as(&tools, start("W1", task)));
    assert_eq!((wrote.as_str(), board.works[0].item.session, board.works[0].stand), ("W1", Some(task), Stand::Rests));
    assert!(board.works[0].item.goal.is_empty(), "the goal left the board: {:?}", board.works[0].item);
    let entry = w.hub.list().into_iter().find(|i| i.id == task).unwrap().goal.unwrap();
    assert_eq!((entry.goal.as_str(), entry.done_when.as_str(), entry.status), ("Страница берётся из кэша", "тест зелёный", Status::Open));
    assert!(refused(w.ask_as(&tools, start("w1", task))).contains("already does work w1"));

    let reached = Change { status: Some(Status::Reached), note: Some("проверено на стенде".into()), ..Change::default() };
    assert_eq!(w.ask_as(&tools, Request::Goal { id: task, change: reached }), Message::Ok);
    let (board, _) = seen(w.ask_as(&tools, read(None)));
    assert_eq!((board.works[0].stand, board.works[1].stand), (Stand::Reached, Stand::Ready), "the work after it may start");
}

#[test]
fn starting_work_by_uppercase_id_uses_its_title_as_the_ledger_goal() {
    let (mut w, d, folder, project) = project();
    let tools = tools(&w);
    seen(w.ask_as(&tools, work("Проверить кэш", "", &[])));
    let task = session(&mut w, &folder, Some(d));
    let ask = Ask::Start { item: "W1".into(), id: task };
    let (board, _) = seen(w.ask(Request::Board { project: Some(project), ask }));
    assert_eq!(board.works[0].item.session, Some(task));

    let Message::Ledger { entries } = w.ask_as(&tools, Request::Ledger) else { panic!() };
    let goal = entries.into_iter().find(|e| e.id == task).unwrap().goal.unwrap();
    assert_eq!((goal.goal.as_str(), goal.done_when.as_str()), ("Проверить кэш", "тест зелёный"));
}

#[test]
fn a_work_is_started_only_by_a_task_of_the_projects_dispatcher() {
    let (mut w, _, folder, _) = project();
    let tools = tools(&w);
    seen(w.ask_as(&tools, work("кэш", "цель", &[])));
    let chat = session(&mut w, &folder, None);
    refused(w.ask_as(&tools, start("w1", chat)));
    let elsewhere = session(&mut w, "/", None);
    assert!(refused(w.ask(start("w1", elsewhere))).contains("of no project"));
    let (board, _) = seen(w.ask(start("w1", chat)));
    assert_eq!(board.works[0].item.session, Some(chat), "the user may give a work to their own chat");
}

#[test]
fn a_session_notes_on_its_projects_board_and_settles_only_its_own() {
    let (mut w, d, folder, project) = project();
    let tools = tools(&w);
    w.fakes.lock().unwrap().pid = Some(TASK_PID);
    let task = session(&mut w, &folder, Some(d));
    assert_eq!(w.ask(Request::say(task, "сделай кэш")), Message::Ok);
    w.fakes.lock().unwrap().pid = None;
    let door = w.client.clone().behind(Door::Task).with_chain(vec![TASK_PID + 1, TASK_PID, 1]);

    let (board, wrote) = seen(w.ask_as(&door, note(Kind::Contract, "ключ кэша — путь без параметров")));
    assert_eq!((wrote.as_str(), board.project.as_str(), board.notes[0].note.author.session), ("#1", project.as_str(), Some(task)));
    assert_eq!(seen(w.ask_as(&tools, note(Kind::Decision, "кэш на диске, не в памяти"))).1, "#2");
    assert!(refused(w.ask_as(&door, settle(2, "мешает", None))).contains("not this session's"));
    let (board, _) = seen(w.ask_as(&door, settle(1, "устарело", None)));
    assert_eq!(board.notes.iter().map(|n| n.note.id).collect::<Vec<_>>(), [2]);
    let (board, _) = seen(w.ask_as(&tools, settle(2, "", Some("docs/CACHE.md"))));
    assert!(board.notes.is_empty(), "the dispatcher settles any note of its project");

    assert!(refused(w.ask_as(&door, work("ещё", "", &[]))).contains("dispatcher's"));
    assert!(refused(w.ask_as(&door, read(Some("p-other".into())))).contains("another project's"));
    assert!(seen(w.ask_as(&door, read(None))).0.digest.contains("Веб"), "it reads its own project's board");
}

#[test]
fn the_user_names_the_project_and_a_session_of_none_has_no_board() {
    let (mut w, _, _, project) = project();
    assert!(refused(w.ask(read(None))).contains("name the project"));
    assert!(refused(w.ask(read(Some("nowhere".into())))).contains("no project nowhere"));
    let (board, wrote) = seen(w.ask(read(Some(project.clone()))));
    assert_eq!((board.project, board.revision, wrote.as_str()), (project, 0, ""), "a project with no board yet reads as an empty one");
    assert!(refused(w.ask(plan(None, PlanChange::default()))).contains("name the project"));

    w.fakes.lock().unwrap().pid = Some(TASK_PID);
    let chat = session(&mut w, "/", None);
    assert_eq!(w.ask(Request::say(chat, "привет")), Message::Ok);
    w.fakes.lock().unwrap().pid = None;
    let door = w.client.clone().behind(Door::Task).with_chain(vec![TASK_PID]);
    assert!(refused(w.ask_as(&door, read(None))).contains("of no project"));
}

#[test]
fn a_change_is_whole_or_not_at_all() {
    let (mut w, _, _, project) = project();
    let both = PlanChange { goal: Some("Новая цель".into()), drop: Some("w9".into()), why: "не нужно".into(), ..PlanChange::default() };
    assert!(refused(w.ask(plan(Some(project.clone()), both))).contains("no work w9"));
    let (board, _) = seen(w.ask(read(Some(project.clone()))));
    assert_eq!((board.goal.as_str(), board.revision), ("", 0), "the goal written before the refusal is not kept");
    assert!(refused(w.ask(plan(Some(project), PlanChange::default()))).contains("nothing to write"));
}

#[test]
fn boards_are_read_as_the_service_starts_and_written_after_a_change() {
    let (mut w, _, _, project) = project();
    let state = w.dir.join("state");
    let mut kept = Board::of(&project);
    kept.set_goal("Старая цель").unwrap();
    FileStore::beside(&state).save(&kept).unwrap();
    w.hub.set_boards(Box::new(FileStore::beside(&state)));
    assert_eq!(seen(w.ask(read(Some(project.clone())))).0.goal, "Старая цель");

    let goal = PlanChange { goal: Some("Новая цель".into()), ..PlanChange::default() };
    assert_eq!(seen(w.ask(plan(Some(project.clone()), goal))).0.goal, "Новая цель", "answered from memory at once");
    // The writer's thread is its own: the file is looked at until it holds the change.
    let written = || FileStore::beside(&state).load(&project).is_ok_and(|b| b.goal == "Новая цель");
    for _ in 0..200 {
        if written() {
            break;
        }
        w.next_for(Duration::from_millis(50));
    }
    assert!(written(), "the board was not written");
}

#[test]
fn an_archived_task_ends_its_work_as_its_ledger_said() {
    let (mut w, d, folder, _) = project();
    let tools = tools(&w);
    seen(w.ask_as(&tools, work("кэш", "Страница берётся из кэша", &[])));
    seen(w.ask_as(&tools, work("замер", "", &["w1"])));
    let task = session(&mut w, &folder, Some(d));
    seen(w.ask_as(&tools, start("w1", task)));
    let reached = Change { status: Some(Status::Reached), note: Some("проверено".into()), ..Change::default() };
    assert_eq!(w.ask_as(&tools, Request::Goal { id: task, change: reached }), Message::Ok);
    let closed = w.ask(Request::Close { id: task });
    assert!(!matches!(closed, Message::Error { .. }), "{closed:?}");
    let (board, _) = seen(w.ask_as(&tools, read(None)));
    assert_eq!(board.works[0].item.end.as_ref().map(|e| e.status), Some(Status::Reached));
    assert_eq!((board.works[0].stand, board.works[1].stand), (Stand::Reached, Stand::Ready), "the archive keeps how it ended");
}

// Review 23.11, P2 #9: a task archived with its goal open ended its work «dropped», silently, and the work after it never started.
#[test]
fn a_task_archived_with_its_goal_open_leaves_its_work_to_the_dispatchers_decision() {
    let (mut w, d, folder, _) = project();
    let tools = tools(&w);
    seen(w.ask_as(&tools, work("кэш", "Страница берётся из кэша", &[])));
    seen(w.ask_as(&tools, work("замер", "", &["w1"])));
    let task = session(&mut w, &folder, Some(d));
    seen(w.ask_as(&tools, start("w1", task)));
    let closed = w.ask(Request::Close { id: task });
    assert!(!matches!(closed, Message::Error { .. }), "{closed:?}");
    let (board, _) = seen(w.ask_as(&tools, read(None)));
    assert_eq!(board.works[0].item.end.as_ref().map(|e| e.status), Some(Status::Open), "the store keeps what the ledger said");
    assert_eq!((board.works[0].stand, board.works[1].stand), (Stand::Gone, Stand::Planned), "not dropped: waits for a decision");
    assert_eq!(board.works[0].item.goal, "Страница берётся из кэша", "its goal is back on the board");
    let told = format!("{}{:?}", queued(&w, d), said(&w, "ушла в архив"));
    assert!(told.contains(&format!("задача {task} ушла в архив")) && told.contains("w1 «кэш»"), "{told}");

    // Started again: a new task with the same goal.
    let again = session(&mut w, &folder, Some(d));
    let (board, _) = seen(w.ask_as(&tools, start("w1", again)));
    assert_eq!((board.works[0].item.session, board.works[0].item.end.is_none()), (Some(again), true));
    assert_eq!(w.hub.sessions[&again].info.goal.as_ref().map(|g| g.goal.as_str()), Some("Страница берётся из кэша"));
    w.ask(Request::Close { id: again });

    // Dropped: the work after it may start.
    let drop = PlanChange { drop: Some("w1".into()), why: "кэш не нужен".into(), ..PlanChange::default() };
    let (board, _) = seen(w.ask_as(&tools, plan(None, drop)));
    assert_eq!((board.works[0].stand, board.works[1].stand), (Stand::Dropped, Stand::Ready));
}

/// What the agents were told that holds `what`.
fn said(w: &World, what: &str) -> Vec<String> {
    w.fakes.lock().unwrap().said.iter().filter(|s| s.contains(what)).cloned().collect()
}

/// What waits in session `id`'s updates to be told, as the service keeps it.
fn queued(w: &World, id: u64) -> String {
    serde_json::to_string(&w.hub.sessions[&id].updates).unwrap()
}

#[test]
fn a_task_hears_its_projects_board_ahead_of_its_first_word_and_never_again() {
    let (mut w, d, folder, _) = project();
    let tools = tools(&w);
    seen(w.ask_as(&tools, work("кэш", "Страница берётся из кэша", &[])));
    seen(w.ask_as(&tools, work("замер", "", &["w1"])));
    let task = session(&mut w, &folder, Some(d));
    seen(w.ask_as(&tools, start("w1", task)));
    assert_eq!(w.ask(Request::say(task, "сделай кэш страницы")), Message::Ok);
    let first = said(&w, "сделай кэш страницы");
    assert_eq!(first.len(), 1, "{first:?}");
    let head = nova_agent::words::board::head("Веб");
    assert!(first[0].starts_with(&head) && first[0].ends_with("сделай кэш страницы"), "the digest goes ahead of its word: {}", first[0]);
    assert!(first[0].contains("w1 «кэш»") && first[0].contains("w2 «замер»"), "its own work and the one beside it: {}", first[0]);
    assert!(!w.hub.sessions[&task].info.title.contains("NovaOS"), "it is named by its word, not by the digest");

    w.agent(nova_agent::Event::TurnFinished { ok: true, error: None });
    assert_eq!(w.ask(Request::say(task, "и проверь её")), Message::Ok);
    assert!(said(&w, "и проверь её").iter().all(|s| !s.contains(&head)), "once, at its first word");

    let plain = session(&mut w, "/", None);
    assert_eq!(w.ask(Request::say(plain, "привет вне проекта")), Message::Ok);
    assert_eq!(said(&w, "привет вне проекта"), ["привет вне проекта"], "a session of no project hears no board");
}

#[test]
fn a_note_is_told_to_the_projects_dispatcher_and_to_the_work_it_is_for() {
    let (mut w, d, folder, project) = project();
    let tools = tools(&w);
    seen(w.ask_as(&tools, work("кэш", "цель", &[])));
    seen(w.ask_as(&tools, work("клиент", "цель", &[])));
    seen(w.ask_as(&tools, work("замер", "цель", &[])));
    let (cache, client, untold) = (session(&mut w, &folder, Some(d)), session(&mut w, &folder, Some(d)), session(&mut w, &folder, Some(d)));
    for (item, task) in [("w1", cache), ("w2", client), ("w3", untold)] {
        seen(w.ask_as(&tools, start(item, task)));
    }
    // Both at work: what is told to them waits for the end of their turn.
    assert_eq!(w.ask(Request::say(cache, "делай кэш")), Message::Ok);
    assert_eq!(w.ask(Request::say(client, "делай клиента")), Message::Ok);

    // The dispatcher writes a contract for w2 and w3: w2's task hears; its author does not.
    let for_items = vec!["w2".into(), "w3".into()];
    let contract = NoteChange { kind: Kind::Contract, text: "ключ кэша — путь без параметров".into(), for_items, ..NoteChange::default() };
    seen(w.ask_as(&tools, Request::Board { project: None, ask: Ask::Note(contract) }));
    assert!(queued(&w, client).contains("ключ кэша") && queued(&w, client).contains("#1"), "{}", queued(&w, client));
    assert!(w.hub.sessions[&client].updates.wakes(), "a contract wakes the work it is for, once its turn is over");
    assert!(!queued(&w, cache).contains("ключ кэша"), "not the work it is not for");
    assert!(!queued(&w, untold).contains("ключ кэша"), "a task not yet told its first word reads it in its digest");
    assert!(!queued(&w, d).contains("ключ кэша") && said(&w, "ключ кэша").is_empty(), "nor its author; and nobody is cut into");

    // The user writes a decision for w1: it goes with the work's next news, and the dispatcher hears.
    let decided = NoteChange { kind: Kind::Decision, text: "кэш на диске".into(), for_items: vec!["w1".into()], ..NoteChange::default() };
    seen(w.ask(Request::Board { project: Some(project), ask: Ask::Note(decided) }));
    assert!(queued(&w, cache).contains("кэш на диске") && !w.hub.sessions[&cache].updates.wakes(), "{}", queued(&w, cache));
    assert!(queued(&w, d).contains("кэш на диске") || !said(&w, "кэш на диске").is_empty(), "the project's dispatcher hears what its board holds");
    assert!(!queued(&w, client).contains("кэш на диске"));
}

#[test]
fn the_dispatcher_hears_of_a_work_that_may_start_once_the_one_before_it_is_reached() {
    let (mut w, d, folder, _) = project();
    let tools = tools(&w);
    seen(w.ask_as(&tools, work("кэш", "Страница берётся из кэша", &[])));
    seen(w.ask_as(&tools, work("замер", "", &["w1"])));
    let task = session(&mut w, &folder, Some(d));
    seen(w.ask_as(&tools, start("w1", task)));
    let told = |w: &World| queued(w, d).contains("w2 «замер»") || !said(w, "w2 «замер»").is_empty();
    assert!(!told(&w), "planning and starting are its own writes: no news of them");
    let reached = Change { status: Some(Status::Reached), note: Some("проверено".into()), ..Change::default() };
    assert_eq!(w.ask_as(&tools, Request::Goal { id: task, change: reached }), Message::Ok);
    assert!(told(&w), "w2 may start now: {}", queued(&w, d));
    let again = Change { note: Some("и ещё раз проверено".into()), ..Change::default() };
    assert_eq!(w.ask_as(&tools, Request::Goal { id: task, change: again }), Message::Ok);
    w.later(crate::hub::updates::GAP * 2);
    let times = said(&w, "w2 «замер»").len() + queued(&w, d).matches("w2 «замер»").count();
    assert_eq!(times, 1, "told once, not at every write of the goal: {}", queued(&w, d));
}

#[test]
fn review_first_goal_change_after_restart_notifies_dispatcher_of_newly_ready_work() {
    let (mut w, d, folder, project) = project();
    let task = session(&mut w, &folder, Some(d));
    let projects = w.dir.join("restart-projects.json");
    let catalog = Catalog { projects: w.hub.catalog.clone(), ..Catalog::default() };
    ProjectFileStore::at(&projects).save(&catalog).unwrap();
    let state = w.dir.join("restart-state");
    let store = FileStore::beside(&state);
    let mut board = Board::of(&project);
    board.plan(Plan { title: Some("Кэш".into()), ..Plan::default() }, Default::default(), 1).unwrap();
    let next = Plan { title: Some("Замер".into()), after: Some(vec!["w1".into()]), ..Plan::default() };
    board.plan(next, Default::default(), 2).unwrap();
    board.start("w1", task).unwrap();
    store.save(&board).unwrap();

    let mut w = w.restart();
    w.hub.set_projects(Box::new(ProjectFileStore::at(projects)));
    w.hub.set_boards(Box::new(store));
    let tools = tools(&w);

    assert_eq!(seen(w.ask_as(&tools, read(None))).0.works[1].stand, Stand::Planned);
    let reached = Change { goal: Some("Кэш готов".into()), status: Some(Status::Reached), ..Change::default() };
    assert_eq!(w.ask_as(&tools, Request::Goal { id: task, change: reached }), Message::Ok);
    assert_eq!(seen(w.ask_as(&tools, read(None))).0.works[1].stand, Stand::Ready);
    let title = "w2 «Замер»";
    assert!(queued(&w, d).contains(title) || !said(&w, title).is_empty(), "newly ready work must be announced after restart");
}

#[test]
fn review_contract_to_dropped_work_does_not_follow_its_previous_session() {
    let (mut w, d, folder, project) = project();
    let tools = tools(&w);
    seen(w.ask_as(&tools, work("Старый клиент", "", &[])));
    seen(w.ask_as(&tools, work("Новый клиент", "", &[])));
    let task = session(&mut w, &folder, Some(d));
    seen(w.ask_as(&tools, start("w1", task)));
    let change = PlanChange { drop: Some("w1".into()), why: "Сменили задачу".into(), ..PlanChange::default() };
    seen(w.ask_as(&tools, plan(None, change)));
    seen(w.ask_as(&tools, start("w2", task)));
    assert_eq!(w.ask(Request::say(task, "Делай новый клиент")), Message::Ok);

    let text = "Схема старого клиента";
    let contract = NoteChange { kind: Kind::Contract, text: text.into(), for_items: vec!["w1".into()], ..NoteChange::default() };
    seen(w.ask(Request::Board { project: Some(project), ask: Ask::Note(contract) }));
    let pending = queued(&w, task);
    assert!(!pending.contains(text), "w2 was not a recipient, but its task queued: {pending}");
}

#[test]
fn review_linking_work_transfers_its_goal_to_session_with_an_existing_goal() {
    let (mut w, d, folder, _) = project();
    let tools = tools(&w);
    let task = session(&mut w, &folder, Some(d));
    let previous = Change { goal: Some("Собрать черновик".into()), status: Some(Status::Reached), ..Change::default() };
    assert_eq!(w.ask_as(&tools, Request::Goal { id: task, change: previous }), Message::Ok);
    seen(w.ask_as(&tools, work("Кэш", "Реализовать кэш", &[])));

    seen(w.ask_as(&tools, start("w1", task)));
    let goal = w.hub.sessions[&task].info.goal.as_ref().unwrap();
    assert_eq!((goal.goal.as_str(), goal.done_when.as_str(), goal.status), ("Реализовать кэш", "тест зелёный", Status::Open));
}

#[test]
fn a_started_work_never_stands_on_the_sessions_old_goal() {
    let (mut w, d, folder, _) = project();
    let tools = tools(&w);
    // A work planned with a title only, on a session whose old goal is reached: not reached at once.
    let done = session(&mut w, &folder, Some(d));
    let reached = Change { goal: Some("Собрать черновик".into()), status: Some(Status::Reached), ..Change::default() };
    assert_eq!(w.ask_as(&tools, Request::Goal { id: done, change: reached }), Message::Ok);
    let item = Plan { title: Some("Замер".into()), ..Plan::default() };
    seen(w.ask_as(&tools, plan(None, PlanChange { item: Some(item), ..PlanChange::default() })));
    seen(w.ask_as(&tools, start("w1", done)));
    let goal = w.hub.sessions[&done].info.goal.as_ref().unwrap();
    assert_eq!((goal.goal.as_str(), goal.status), ("Замер", Status::Open), "its title for a goal, open");
    assert_eq!(goal.history.last().map(|j| j.status), Some(Status::Reached));
    // On a session whose old goal is still open: the old one goes to the history with its notes.
    let busy = session(&mut w, &folder, Some(d));
    let open = Change { goal: Some("Собрать черновик".into()), note: Some("ждём макет".into()), ..Change::default() };
    assert_eq!(w.ask_as(&tools, Request::Goal { id: busy, change: open }), Message::Ok);
    seen(w.ask_as(&tools, work("Кэш", "Реализовать кэш", &[])));
    seen(w.ask_as(&tools, start("w2", busy)));
    let goal = w.hub.sessions[&busy].info.goal.as_ref().unwrap();
    assert_eq!((goal.goal.as_str(), goal.status, goal.notes.len()), ("Реализовать кэш", Status::Open, 0));
    let [before] = goal.history.as_slice() else { panic!("{:?}", goal.history) };
    assert_eq!((before.goal.as_str(), before.status, before.notes[0].text.as_str()), ("Собрать черновик", Status::Open, "ждём макет"));
}

#[test]
fn assignment_with_the_same_goal_and_no_criterion_preserves_the_previous_acceptance() {
    let (mut w, d, folder, _) = project();
    let tools = tools(&w);
    let task = session(&mut w, &folder, Some(d));
    let goal = "Проверить кэш";
    let previous = Change {
        goal: Some(goal.into()),
        done_when: Some("Старый тест прошёл".into()),
        status: Some(Status::Reached),
        note: Some("Проверено на стенде".into()),
    };
    assert_eq!(w.ask_as(&tools, Request::Goal { id: task, change: previous }), Message::Ok);
    let item = Plan { title: Some("Повторная проверка".into()), goal: Some(goal.into()), ..Plan::default() };
    seen(w.ask_as(&tools, plan(None, PlanChange { item: Some(item), ..PlanChange::default() })));

    seen(w.ask_as(&tools, start("w1", task)));
    let w = w.restart();
    let current = w.hub.sessions[&task].info.goal.as_ref().unwrap();
    assert_eq!((current.goal.as_str(), current.done_when.as_str(), current.status), (goal, "", Status::Open));
    let [previous] = current.history.as_slice() else { panic!("{:?}", current.history) };
    assert_eq!((previous.goal.as_str(), previous.done_when.as_str(), previous.status), (goal, "Старый тест прошёл", Status::Reached));
    assert_eq!(previous.notes[0].text, "Проверено на стенде");
    assert!(current.notes.is_empty());
}

#[test]
fn loading_an_already_ready_work_does_not_announce_it_on_the_next_goal_write() {
    let (mut w, d, folder, project) = project();
    let tools = tools(&w);
    let task = session(&mut w, &folder, Some(d));
    let state = w.dir.join("state");
    let store = FileStore::beside(&state);
    let mut board = Board::of(&project);
    board.plan(Plan { title: Some("Замер".into()), ..Plan::default() }, Default::default(), 1).unwrap();
    store.save(&board).unwrap();
    w.hub.set_boards(Box::new(store));

    assert_eq!(seen(w.ask_as(&tools, read(None))).0.works[0].stand, Stand::Ready);
    assert_eq!(w.hub.boards.ready[&project], ["w1"]);
    let change = Change { goal: Some("Кэш".into()), ..Change::default() };
    assert_eq!(w.ask_as(&tools, Request::Goal { id: task, change }), Message::Ok);
    let title = "w1 «Замер»";
    assert!(!queued(&w, d).contains(title) && said(&w, title).is_empty());
}

#[test]
fn the_users_change_of_the_plan_is_told_to_the_dispatcher_and_to_the_task_of_that_work() {
    let (mut w, d, folder, project) = project();
    let tools = tools(&w);
    seen(w.ask_as(&tools, work("кэш", "цель", &[])));
    let task = session(&mut w, &folder, Some(d));
    seen(w.ask_as(&tools, start("w1", task)));
    assert_eq!(w.ask(Request::say(task, "делай кэш")), Message::Ok);
    // An idle dispatcher is told at once, a busy one after its turn.
    let heard = |w: &World, what: &str| queued(w, d).contains(what) || !said(w, what).is_empty();
    assert!(!heard(&w, "человек поправил"), "the dispatcher's own plan is no news to it");

    let mine = |change: PlanChange| plan(Some(project.clone()), change);
    let goal = PlanChange { goal: Some("Сайт быстрый".into()), ..PlanChange::default() };
    seen(w.ask(mine(goal)));
    assert!(heard(&w, "цель проекта: «Сайт быстрый»"), "{}", queued(&w, d));

    let added = Plan { title: Some("замер".into()), after: Some(vec!["w1".into()]), ..Plan::default() };
    assert_eq!(seen(w.ask(mine(PlanChange { item: Some(added), ..PlanChange::default() }))).1, "w2");
    assert!(heard(&w, "новая работа w2 «замер»"), "{}", queued(&w, d));
    assert!(!queued(&w, task).contains("замер"), "a work added is the dispatcher's news, not the task's");

    let renamed = Plan { id: Some("w1".into()), title: Some("кэш страниц".into()), ..Plan::default() };
    seen(w.ask(mine(PlanChange { item: Some(renamed), ..PlanChange::default() })));
    assert!(queued(&w, task).contains("w1 «кэш страниц»") && !w.hub.sessions[&task].updates.wakes(), "its task hears with its next news: {}", queued(&w, task));

    let dropped = PlanChange { drop: Some("w1".into()), why: "кэш не нужен".into(), ..PlanChange::default() };
    seen(w.ask(mine(dropped)));
    assert!(queued(&w, task).contains("кэш не нужен") && w.hub.sessions[&task].updates.wakes(), "a dropped work wakes its task: {}", queued(&w, task));
    assert!(heard(&w, "снята работа w1"));
}

#[test]
fn the_windows_hear_every_board_after_the_list_and_each_one_that_changes() {
    let (mut w, d, folder, project) = project();
    let tools = tools(&w);
    seen(w.ask_as(&tools, work("кэш", "цель", &[])));
    let (tx, rx) = std::sync::mpsc::sync_channel(64);
    let window = Client::new(60, tx, None);
    assert_eq!(w.ask_as(&window, Request::FollowSessions), Message::Ok);
    let heard = || -> Vec<Message> { rx.try_iter().map(|l| serde_json::from_str(&l).unwrap()).collect() };
    let boards = |got: &[Message]| -> Vec<nova_agent::board::view::Tally> {
        got.iter().filter_map(|m| match m { Message::Boards { boards } => Some(boards.clone()), _ => None }).flatten().collect()
    };
    let got = heard();
    assert!(matches!(got.first(), Some(Message::Sessions { .. })), "{got:?}");
    let first = boards(&got);
    assert_eq!(first.iter().map(|t| (t.project.as_str(), t.works, t.reached)).collect::<Vec<_>>(), [(project.as_str(), 1, 0)]);

    seen(w.ask(plan(Some(project.clone()), PlanChange { goal: Some("Быстро".into()), ..PlanChange::default() })));
    let now = boards(&heard());
    assert_eq!(now.len(), 1, "the change, once");
    assert!(now[0].revision > first[0].revision);

    let task = session(&mut w, &folder, Some(d));
    seen(w.ask_as(&tools, start("w1", task)));
    heard();
    assert_eq!(w.ask(Request::say(task, "делай кэш")), Message::Ok);
    let moved = boards(&heard());
    assert_eq!(moved.last().map(|t| t.stands.clone()), Some(vec![Stand::AtWork]), "its session at work moves the board's line");
    w.create();
    assert!(boards(&heard()).is_empty(), "nothing told of a board that did not change");
}

// ---- Review 2 (25.11): findings, each test fails on eb9b56f13 ----

/// A store whose first write waits until the test lets it go: a write that
/// is still going when the next change comes, as on a slow or busy disk.
struct Gated {
    kept: std::sync::Arc<std::sync::Mutex<std::collections::HashMap<String, Board>>>,
    gate: std::sync::Mutex<Option<std::sync::mpsc::Receiver<()>>>,
}

impl BoardStore for Gated {
    fn load(&self, project: &str) -> Result<Board, nova_agent::projects::StoreError> {
        Ok(self.kept.lock().unwrap().get(project).cloned().unwrap_or_else(|| Board::of(project)))
    }

    fn save(&self, board: &Board) -> Result<(), nova_agent::projects::StoreError> {
        if let Some(gate) = self.gate.lock().unwrap().take() {
            let _ = gate.recv();
        }
        self.kept.lock().unwrap().insert(board.project.clone(), board.clone());
        Ok(())
    }
}

// Finding R2-1: the service stops (Msg::Stop → Hub::shutdown) while a board's
// write is going; a change made after it waits in `unsaved` and is never
// written — `shutdown` does not hand the boards to the disk. After the
// restart the note is gone from the board.
#[test]
fn review2_a_change_queued_behind_a_write_survives_the_services_stop() {
    let (mut w, _, _, project) = project();
    let kept = std::sync::Arc::new(std::sync::Mutex::new(std::collections::HashMap::new()));
    let (open, gate) = std::sync::mpsc::channel();
    w.hub.set_boards(Box::new(Gated { kept: kept.clone(), gate: std::sync::Mutex::new(Some(gate)) }));
    let goal = PlanChange { goal: Some("Сайт за секунду".into()), ..PlanChange::default() };
    seen(w.ask(plan(Some(project.clone()), goal)));
    let contract = NoteChange { kind: Kind::Contract, text: "ключ кэша — путь".into(), ..NoteChange::default() };
    seen(w.ask(Request::Board { project: Some(project.clone()), ask: Ask::Note(contract) }));
    // The service is told to stop, as systemd does on a restart for a release;
    // the write that was going ends meanwhile (the stop waits for it).
    let older = w.hub.boards.held[&project].clone();
    let started = w.hub.boards.stops.load(std::sync::atomic::Ordering::SeqCst);
    open.send(()).unwrap();
    w.hub.shutdown();
    // The stop wrote the boards itself, behind the write that was going or ahead of it: whichever came to the
    // store's lock first, the disk has the latest state once the stop is over — nothing to wait for.
    let before_the_note = Board { notes: Vec::new(), ..older };
    assert_eq!(super::write(&w.hub.boards.store, &before_the_note, &w.hub.boards.stops, started), None);
    // (That was a writer's thread that came to the lock only after the stop, with the board it was started with:
    // it writes nothing over the stop's.)
    let on_disk = kept.lock().unwrap().get(&project).cloned().unwrap_or_default();
    assert_eq!(on_disk.goal, "Сайт за секунду");
    assert_eq!(on_disk.notes.len(), 1, "the note written before the stop is lost over the restart: {:?}", on_disk.notes);
}

// Finding R2-2: a task archived with its goal open, then brought back from
// the archive («Вернуть»): the board never takes it back. Its work stays
// «gone» while the task works on, and once the task reaches its goal and is
// archived again, the work still waits for a decision and the work after it
// never starts.
#[test]
fn review2_a_task_back_from_the_archive_takes_its_work_back() {
    let (mut w, d, folder, _) = project();
    let tools = tools(&w);
    seen(w.ask_as(&tools, work("кэш", "Страница берётся из кэша", &[])));
    seen(w.ask_as(&tools, work("замер", "", &["w1"])));
    let task = session(&mut w, &folder, Some(d));
    seen(w.ask_as(&tools, start("w1", task)));
    assert!(!matches!(w.ask(Request::Close { id: task }), Message::Error { .. }));
    assert_eq!(w.ask(Request::reopen(task)), Message::Ok);
    while w.hub.preparing.contains_key(&task) {
        w.next();
    }
    assert!(w.hub.sessions.contains_key(&task), "the task is open again");
    let reached = Change { status: Some(Status::Reached), note: Some("проверено".into()), ..Change::default() };
    assert_eq!(w.ask(Request::Goal { id: task, change: reached }), Message::Ok);
    let (board, _) = seen(w.ask_as(&tools, read(None)));
    let stands = (board.works[0].stand, board.works[1].stand);
    assert!(!matches!(w.ask(Request::Close { id: task }), Message::Error { .. }));
    let (after, _) = seen(w.ask_as(&tools, read(None)));
    assert_eq!(
        (stands, (after.works[0].stand, after.works[1].stand)),
        ((Stand::Reached, Stand::Ready), (Stand::Reached, Stand::Ready)),
        "the reopened task reached its work's goal, yet the board keeps the work «gone» and the next one held"
    );
}

// Finding R2-4: a task's finding is kept in its dispatcher's news under the
// task's own number («kept while its author is open»); the task is then
// archived before the dispatcher's turn is over, and `closed_ending` forgets
// every line of that number — the finding never reaches the dispatcher.
#[test]
fn review2_a_finding_reaches_the_dispatcher_though_its_author_is_archived_first() {
    let (mut w, d, folder, _) = project();
    // The dispatcher is in the middle of its turn: its news waits for the end of it.
    assert_eq!(w.ask(Request::say(d, "как дела у задач?")), Message::Ok);
    w.fakes.lock().unwrap().pid = Some(TASK_PID);
    let task = session(&mut w, &folder, Some(d));
    assert_eq!(w.ask(Request::say(task, "проверь кэш")), Message::Ok);
    w.fakes.lock().unwrap().pid = None;
    let door = w.client.clone().behind(Door::Task).with_chain(vec![TASK_PID + 1, TASK_PID, 1]);
    seen(w.ask_as(&door, note(Kind::Finding, "тест клиента падает на пустом кэше")));
    assert!(queued(&w, d).contains("тест клиента падает"), "{}", queued(&w, d));
    // The user archives the task with its work («архивировать с работой»).
    let closed = w.ask(Request::CloseTree { id: task, with_work: true });
    assert!(!matches!(closed, Message::Error { .. }), "{closed:?}");
    assert!(
        queued(&w, d).contains("тест клиента падает") || !said(&w, "тест клиента падает").is_empty(),
        "the finding was dropped from the dispatcher's news with its author's archive: {}",
        queued(&w, d)
    );
}
