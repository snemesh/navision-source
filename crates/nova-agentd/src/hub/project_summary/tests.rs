// SPDX-License-Identifier: FSL-1.1-ALv2
// Copyright (c) 2026 Sergey Nemesh <snemesh@gmail.com>
use crate::{doors::Door, hub::world::World, journal::tests::scratch, server::Client};
use nova_agent::{board::{view::{Ask, NoteChange, PlanChange}, Kind, Plan}, ledger::{Change, Status},
    project_summary::ProjectSummary, projects::{MemoryStore, Project}, wire::{Message, Request, Role, State}, Autonomy, Event, Provider, Tool};

fn project(w: &mut World, name: &str) -> (String, u64) {
    let folder = w.dir.join(name);
    std::fs::create_dir_all(&folder).unwrap();
    let project = Project { name: name.into(), folders: vec![folder.to_string_lossy().into_owned()], ..Default::default() };
    let Message::Project { project } = w.ask(Request::SaveProject { project: Box::new(project) }) else { panic!() };
    let id = w.hub.list().into_iter().find(|s| s.role == Role::Dispatcher && s.project.as_ref() == Some(&project.id)).unwrap().id;
    (project.id, id)
}

fn task(w: &mut World, parent: Option<u64>) -> u64 {
    let req = Request::Create { provider: Provider::CLAUDE, cwd: "/".into(), model: None, autonomy: Autonomy::Auto, profile: None, role: Role::Chat, parent };
    let Message::Created { id } = w.ask(req) else { panic!() };
    id
}

fn start(w: &mut World, id: u64, pid: u32) -> Client {
    w.fakes.lock().unwrap().pid = Some(pid);
    let _ = w.ask(Request::say(id, "hello"));
    let door = if w.hub.sessions[&id].info.role == Role::Dispatcher { Door::Dispatcher } else { Door::Task };
    w.client.clone().behind(door).with_chain(vec![pid])
}

fn query(w: &mut World, by: &Client, dispatcher: u64, since: Option<&str>) -> ProjectSummary {
    let msg = w.ask_as(by, Request::ProjectSummary { dispatcher, since: since.map(str::to_owned) });
    let Message::ProjectSummary { summary } = msg else { panic!("{msg:?}") };
    *summary
}

fn evidence(w: &mut World, by: &Client, dispatcher: u64, id: u64, seq: u64) -> Message {
    w.ask_as(by, Request::ProjectEvidence { dispatcher, id, seq })
}

fn agent(w: &mut World, id: u64, e: Event) {
    let generation = w.hub.sessions[&id].generation;
    w.hub.on_event(id, generation, e, w.now);
}

fn ok_board(w: &mut World, by: &Client, project: Option<&str>, ask: Ask) {
    let msg = w.ask_as(by, Request::Board { project: project.map(str::to_owned), ask });
    assert!(matches!(msg, Message::Board { .. }), "{msg:?}");
}

#[test]
fn both_readers_share_board_ledger_and_journal_changes_with_private_independent_versions() {
    let mut w = World::new(scratch());
    w.hub.set_projects(Box::new(MemoryStore::default()));
    let (p, d) = project(&mut w, "web");
    let (_, other) = project(&mut w, "other");
    let dispatcher = start(&mut w, d, 101);
    let Message::Created { id: voice } = w.ask(Request::Companion { of: d }) else { panic!() };
    let secretary = start(&mut w, voice, 102);
    let plain = task(&mut w, Some(d));
    let planned = task(&mut w, Some(d));
    let outside = task(&mut w, Some(other));
    let user = w.client.clone();
    let plan = |title: &str, after: Vec<String>| Plan {
        title: Some(title.into()), goal: Some("open a page".into()), done_when: Some("page loads".into()), after: Some(after), ..Default::default()
    };
    ok_board(&mut w, &dispatcher, None, Ask::Plan(PlanChange { goal: Some("Ship Web".into()), item: Some(plan("UI", vec![])), ..Default::default() }));
    ok_board(&mut w, &dispatcher, None, Ask::Plan(PlanChange { item: Some(plan("release", vec!["w1".into()])), ..Default::default() }));
    ok_board(&mut w, &dispatcher, None, Ask::Start { item: "w1".into(), id: planned });
    ok_board(&mut w, &dispatcher, None, Ask::Note(NoteChange { kind: Kind::Contract, text: "JSON input".into(), ..Default::default() }));
    let goal = Change { goal: Some("test pipeline".into()), done_when: Some("suite passes".into()), ..Default::default() };
    assert_eq!(w.ask(Request::Goal { id: plain, change: goal }), Message::Ok);
    let a = query(&mut w, &dispatcher, d, None);
    let v = query(&mut w, &secretary, d, None);
    assert!(a.full && v.full && a.tasks == v.tasks && a.works == v.works && a.notes == v.notes);
    assert_eq!(a.project.as_ref(), Some(&p));
    assert_eq!(a.board.as_ref().unwrap().goal, "Ship Web");
    assert!(a.works[0].goal.is_empty() && a.works[1].after == ["w1"]);
    assert_eq!(a.tasks.iter().find(|t| t.id == planned).unwrap().done_when, "page loads");
    assert_eq!(a.tasks.iter().find(|t| t.id == plain).unwrap().goal, "test pipeline");
    assert!(!a.tasks.iter().any(|t| t.id == outside));
    assert!(!a.tasks.iter().any(|t| t.id == voice));
    let same = query(&mut w, &secretary, d, Some(&v.version));
    assert!(!same.full && same.tasks.is_empty() && same.board.is_none() && same.version == v.version);
    // Ledger writes can share the journal position and wall-clock tick. Comparison uses the actual view.
    let judge = Change { status: Some(Status::Reached), note: Some("review complete".into()), ..Default::default() };
    assert_eq!(w.ask(Request::Goal { id: plain, change: judge }), Message::Ok);
    for (by, old) in [(&secretary, &v), (&dispatcher, &a)] {
        let update = query(&mut w, by, d, Some(&old.version));
        assert!(!update.full && update.board.is_none() && update.works.is_empty());
        assert_eq!(update.tasks.len(), 1);
        assert_eq!(update.tasks[0].judgment.as_ref().unwrap().text, "review complete");
    }
    let last = query(&mut w, &secretary, d, None);
    assert_eq!(w.ask(Request::Close { id: plain }), Message::Ok);
    let archive = query(&mut w, &secretary, d, Some(&last.version));
    assert!(!archive.full && archive.removed_tasks == [plain]);
    assert!(matches!(evidence(&mut w, &user, d, plain, 1), Message::Error { .. }));
    let req = Request::ProjectSummary { dispatcher: other, since: None };
    assert!(matches!(w.ask_as(&secretary, req.clone()), Message::Error { .. }));
    assert!(matches!(w.ask_as(&dispatcher, req), Message::Error { .. }));
    let ordinary = start(&mut w, planned, 103);
    assert!(matches!(w.ask_as(&ordinary, Request::ProjectSummary { dispatcher: d, since: None }), Message::Error { .. }));
    assert!(matches!(evidence(&mut w, &ordinary, d, planned, 1), Message::Error { .. }));
}

#[test]
fn profiles_filter_all_words_before_snapshots_and_before_each_drill_down() {
    let mut w = World::new(scratch());
    w.hub.set_projects(Box::new(MemoryStore::default()));
    let (p, d) = project(&mut w, "privacy");
    let dispatcher = start(&mut w, d, 410);
    let Message::Created { id: s } = w.ask(Request::Companion { of: d }) else { panic!() };
    let secretary = start(&mut w, s, 411);
    let other = task(&mut w, None);
    assert_eq!(w.ask(Request::JoinProject { id: other, project: p.clone() }), Message::Ok);
    let own = task(&mut w, Some(d));
    for id in [other, own] {
        let _ = start(&mut w, id, 500 + id as u32);
        agent(&mut w, id, Event::TurnStarted);
        agent(&mut w, id, Event::Text { id: "answer".into(), delta: "SECRET answer".into() });
        agent(&mut w, id, Event::TurnFinished { ok: true, error: None });
        let g = Change { goal: Some("SECRET goal".into()), done_when: Some("SECRET criterion".into()),
            note: Some("SECRET ledger".into()), ..Default::default() };
        assert_eq!(w.ask(Request::Goal { id, change: g }), Message::Ok);
        let info = &mut w.hub.sessions.get_mut(&id).unwrap().info;
        info.profile = Some("local".into());
        info.title = "SECRET title".into();
        info.asks = Some("SECRET question".into());
        info.cwd = "/p/.nova/worktrees/SECRET".into();
    }
    w.hub.sessions.get_mut(&d).unwrap().info.profile = Some("local".into());
    let item = Plan { title: Some("SECRET board title".into()), goal: Some("SECRET item".into()), owns: Some(vec!["SECRET path".into()]),
        ..Default::default() };
    ok_board(&mut w, &dispatcher, None, Ask::Plan(PlanChange { goal: Some("SECRET project".into()), item: Some(item), ..Default::default() }));
    ok_board(&mut w, &dispatcher, None, Ask::Note(NoteChange { text: "SECRET note".into(), ..Default::default() }));
    w.hub.sessions.get_mut(&d).unwrap().info.profile = None;
    let private = query(&mut w, &secretary, d, None);
    let serialized = serde_json::to_string(&private).unwrap();
    assert!(!serialized.contains("SECRET"), "{serialized}");
    assert!(private.board.unwrap().hidden && private.notes[0].hidden && private.works[0].hidden);
    assert!(private.tasks.iter().all(|t| t.hidden && t.waits));
    let managed = query(&mut w, &dispatcher, d, None);
    assert!(managed.tasks.iter().find(|t| t.id == other).unwrap().hidden);
    assert!(!managed.tasks.iter().find(|t| t.id == own).unwrap().hidden, "a dispatcher's own task stays in Brief scope");
    let user = w.client.clone();
    let whole = query(&mut w, &user, d, Some(&private.version));
    assert!(whole.full && whole.board.unwrap().goal == "SECRET project");
    let seq = w.hub.sessions[&other].journal.last_seq();
    assert!(matches!(evidence(&mut w, &secretary, d, other, seq), Message::Error { .. }));
    assert!(matches!(evidence(&mut w, &dispatcher, d, other, seq), Message::Error { .. }));
    assert!(matches!(evidence(&mut w, &user, d, other, seq), Message::Said { .. }));
}

#[test]
fn a_legacy_board_goal_remains_with_its_dispatcher_and_voice_on_the_same_server() {
    use nova_agent::board::{store::{BoardStore, MemoryStore as Boards}, Board};
    let mut w = World::new(scratch());
    w.hub.set_projects(Box::new(MemoryStore::default()));
    let (p, d) = project(&mut w, "legacy");
    let restored: Board = serde_json::from_value(serde_json::json!({"project":p, "goal":"existing goal", "revision":52})).unwrap();
    let boards = Boards::default();
    boards.save(&restored).unwrap();
    w.hub.set_boards(Box::new(boards));
    let dispatcher = start(&mut w, d, 600);
    let Message::Created { id: s } = w.ask(Request::Companion { of: d }) else { panic!() };
    let secretary = start(&mut w, s, 601);
    for by in [&dispatcher, &secretary] { assert_eq!(query(&mut w, by, d, None).board.unwrap().goal, "existing goal"); }
    w.hub.sessions.get_mut(&s).unwrap().info.profile = Some("remote".into());
    let board = query(&mut w, &secretary, d, None).board.unwrap();
    assert!(board.hidden && board.goal.is_empty());
}

#[test]
fn cold_system_tasks_keep_results_without_loading_and_recover_exact_records_on_demand() {
    let mut w = World::new(scratch());
    let Message::Created { id: d } = w.ask(Request::Dispatcher { provider: None, model: None, autonomy: None, project: None }) else { panic!() };
    let t = task(&mut w, Some(d));
    let unrelated = task(&mut w, None);
    let _ = start(&mut w, t, 742);
    agent(&mut w, t, Event::TurnStarted);
    agent(&mut w, t, Event::ToolStarted { id: "run".into(), tool: Tool::Command { command: "cargo test".into(), cwd: None } });
    agent(&mut w, t, Event::ToolFinished { id: "run".into(), ok: false, output: "details of test failure\n1 failed".into() });
    let checked = w.hub.sessions[&t].journal.last_seq();
    agent(&mut w, t, Event::ToolStarted { id: "edit".into(), tool: Tool::Edit { path: "fix.rs".into(), diff: Some("+fixed".into()), files: Vec::new() } });
    let diff = w.hub.sessions[&t].journal.last_seq();
    agent(&mut w, t, Event::Text { id: "m".into(), delta: "A proposed fix".into() });
    agent(&mut w, t, Event::TurnFinished { ok: true, error: None });
    let user = w.client.clone();
    let before = query(&mut w, &user, d, None);
    assert_eq!(before.tasks.len(), 1);
    assert_eq!(before.tasks[0].id, t);
    let record = before.tasks[0].command.clone().unwrap();
    assert_eq!((record.ok, record.seq), (Some(false), checked));
    assert!(before.tasks[0].turn.as_ref().unwrap().text.contains("proposed fix"));
    assert!(matches!(evidence(&mut w, &user, d, unrelated, checked), Message::Error { .. }));
    let mut w = w.restart();
    let user = w.client.clone();
    let loads = w.hub.loads;
    let after = query(&mut w, &user, d, Some(&before.version));
    assert!(after.full && after.tasks[0].state == State::Asleep);
    assert_eq!(after.tasks[0].command.as_ref(), Some(&record));
    assert!(!w.hub.sessions[&t].journal.is_loaded() && w.hub.loads == loads);
    let Message::Said { text } = evidence(&mut w, &user, d, t, checked) else { panic!() };
    assert!(text.contains("details of test failure") && text.contains("cargo test"), "{text}");
    assert!(w.hub.loads > loads && !w.hub.sessions[&t].journal.is_loaded());
    let Message::Said { text } = evidence(&mut w, &user, d, t, diff) else { panic!() };
    assert!(text.contains("+fixed"));
    assert!(matches!(evidence(&mut w, &user, d, t, 0), Message::Error { .. }));
    assert!(matches!(evidence(&mut w, &user, d, t, 1), Message::Error { .. }), "a journal is never exposed wholesale");
    // A task restored from an older daemon has a journal position but no cached command or outcome.
    std::fs::remove_file(w.dir.join(t.to_string()).join("summary.json")).unwrap();
    let mut w = w.restart();
    let user = w.client.clone();
    let snapshot = query(&mut w, &user, d, Some("unknown version"));
    assert!(snapshot.full && snapshot.tasks[0].journal_seq >= diff && snapshot.tasks[0].command.is_none());
    assert!(!w.hub.sessions[&t].journal.is_loaded());
}

#[test]
fn editing_one_board_field_keeps_the_readers_of_the_others_and_archive_keeps_the_judgment() {
    let mut w = World::new(scratch());
    w.hub.set_projects(Box::new(MemoryStore::default()));
    let (p, d) = project(&mut w, "mixed");
    let user = w.client.clone();
    let dispatcher = start(&mut w, d, 701);
    let Message::Created { id: v } = w.ask(Request::Companion { of: d }) else { panic!() };
    let secretary = start(&mut w, v, 702);
    let item = Plan { title: Some("public title".into()), goal: Some("public goal".into()),
        done_when: Some("public criterion".into()), ..Default::default() };
    ok_board(&mut w, &user, Some(&p), Ask::Plan(PlanChange { item: Some(item), ..Default::default() }));
    w.hub.sessions.get_mut(&d).unwrap().info.profile = Some("private".into());
    let change = Plan { id: Some("w1".into()), title: Some("private title".into()), owns: Some(vec!["private/path".into()]), ..Default::default() };
    ok_board(&mut w, &dispatcher, None, Ask::Plan(PlanChange { item: Some(change), ..Default::default() }));
    w.hub.sessions.get_mut(&d).unwrap().info.profile = None;
    let snap = query(&mut w, &secretary, d, None);
    let item = &snap.works[0];
    assert!(item.hidden && item.title.is_empty() && item.owns.is_empty());
    assert_eq!((item.goal.as_str(), item.done_when.as_str()), ("public goal", "public criterion"));
    let t = task(&mut w, Some(d));
    ok_board(&mut w, &dispatcher, None, Ask::Start { item: "w1".into(), id: t });
    let change = Change { status: Some(Status::Reached), note: Some("signed acceptance report 42".into()), ..Default::default() };
    assert_eq!(w.ask(Request::Goal { id: t, change }), Message::Ok);
    assert_eq!(w.ask(Request::Close { id: t }), Message::Ok);
    let snap = query(&mut w, &secretary, d, None);
    assert_eq!(snap.works[0].judgment.as_ref().unwrap().text, "signed acceptance report 42");
    assert!(snap.tasks.iter().all(|task| task.id != t));
    w.hub.sessions.get_mut(&v).unwrap().info.profile = Some("private".into());
    assert!(query(&mut w, &secretary, d, None).works[0].judgment.is_none());
    // The user can reopen an archived dispatcher after deleting its project. The daemon may still hold its old board.
    assert_eq!(w.ask(Request::DeleteProject { id: p }), Message::Ok);
    assert_eq!(w.ask(Request::reopen(d)), Message::Ok);
    assert!(matches!(w.ask(Request::ProjectSummary { dispatcher: d, since: None }), Message::Error { .. }));
}

#[test]
fn an_old_address_in_a_trimmed_warm_journal_is_read_and_authority_is_rechecked_on_return() {
    use nova_agent::wire::Item;
    let mut w = World::new(scratch());
    let Message::Created { id: d } = w.ask(Request::Dispatcher { provider: None, model: None, autonomy: None, project: None }) else { panic!() };
    let t = task(&mut w, Some(d));
    let Message::Created { id: v } = w.ask(Request::Companion { of: d }) else { panic!() };
    let voice = start(&mut w, v, 810);
    let _ = start(&mut w, t, 811);
    agent(&mut w, t, Event::TurnStarted);
    agent(&mut w, t, Event::ToolStarted { id: "check".into(), tool: Tool::Command { command: "verify".into(), cwd: None } });
    agent(&mut w, t, Event::ToolFinished { id: "check".into(), ok: true, output: "original output".into() });
    let seq = w.hub.sessions[&t].journal.last_seq();
    let slot = w.hub.sessions.get_mut(&t).unwrap();
    let piece = "x".repeat(64 * 1024);
    for i in 0..(crate::journal::WINDOW_BYTES / piece.len() + 2) {
        slot.record(Item::Agent { event: Event::Thinking { id: format!("step-{i}"), delta: piece.clone() } });
    }
    slot.flush();
    assert!(slot.journal.is_loaded() && !slot.journal.covers(seq - 1));
    let result = evidence(&mut w, &voice, d, t, seq);
    assert!(matches!(result, Message::Said { text } if text.contains("original output")));
    let now = w.now;
    let denied = w.ask_with(|hub, reply| {
        hub.handle(&voice, Request::ProjectEvidence { dispatcher: d, id: t, seq }, reply, now);
        assert!(hub.sessions[&t].loading.is_some());
        hub.sessions.get_mut(&v).unwrap().info.profile = Some("different server".into());
    });
    assert!(matches!(denied, Message::Error { .. }));
}
