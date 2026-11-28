// SPDX-License-Identifier: FSL-1.1-ALv2
// Copyright (c) 2026 Sergey Nemesh <snemesh@gmail.com>
use super::*;
use crate::{actor, hub::world::World, journal::tests::scratch};
use nova_agent::wire::{Message, Request, Role, State};
use nova_agent::{projects::AgentChoice, Provider};
use nova_agent::dispatcher_settings::store::Store;
use std::{sync::mpsc, time::Duration};

// Limits only a broken unit test waiting for its completion event. It
// cannot interrupt production discovery, a large folder or a loaded hub;
// a failure names the test for the developer to fix.
pub(super) const TEST_EVENT_WAIT: Duration = Duration::from_secs(5);

fn project(w: &mut World) -> u64 {
    let id = w.create();
    let slot = w.hub.sessions.get_mut(&id).unwrap();
    slot.info.role = Role::Dispatcher;
    slot.project = Some(Project { id: "p".into(), name: "Project".into(), folders: vec![w.dir.to_string_lossy().into()],
        instructions: "Keep the project rules".into(), ..Project::default() });
    id
}

fn prepared(rx: &mpsc::Receiver<Msg>) -> Msg {
    // A bound on a broken test, never on legitimate discovery work.
    rx.recv_timeout(TEST_EVENT_WAIT).unwrap()
}

#[test]
fn blocked_discovery_does_not_block_other_hub_requests_and_has_no_idle_poll() {
    let (mut w, rx) = World::detached(scratch());
    let id = project(&mut w);
    let (release, gate) = mpsc::channel();
    DISCOVERY.with(|d| *d.borrow_mut() = Some(Box::new(move |_| {
        gate.recv().unwrap();
        Ok(vec!["/project/AGENTS.md".into()])
    })));
    assert_eq!(w.ask(Request::say(id, "first")), Message::Ok);
    assert_eq!(w.ask(Request::say(id, "second")), Message::Ok);
    assert_eq!(w.hub.next_deadline(), None, "no timer waits for discovery");
    let other = w.create();
    assert_eq!(w.ask(Request::say(other, "independent")), Message::Ok);
    actor::dispatch(&mut w.hub, prepared(&rx), w.now);
    assert_eq!(w.fakes.lock().unwrap().said, ["independent"]);
    // Minutes of legal work are not a reason to abandon discovery.
    w.hub.tick(w.now + Duration::from_secs(3600));
    assert!(w.hub.sessions[&id].agent.as_ref().unwrap().preparing());
    release.send(()).unwrap();
    actor::dispatch(&mut w.hub, prepared(&rx), w.now);
    let f = w.fakes.lock().unwrap();
    assert_eq!(f.said, ["independent", "first", "second"]);
    let words = f.configs.last().unwrap().instructions.as_deref().unwrap();
    assert!(words.contains("Keep the project rules") && words.contains("/project/AGENTS.md"), "{words}");
}

#[test]
fn stopped_start_cannot_apply_its_result_to_the_next_start() {
    let (mut w, rx) = World::detached(scratch());
    let id = project(&mut w);
    let settings = w.hub.dispatcher_settings_store();
    let (release, gate) = mpsc::channel();
    w.hub.sessions.get_mut(&id).unwrap().prepare_using(&w.hub.models, &w.inbox, settings.clone(), &w.hub.ready.clone(), move |_| {
        gate.recv().unwrap();
        Ok(vec!["/old".into()])
    }).unwrap();
    w.ask(Request::say(id, "old"));
    assert_eq!(w.ask(Request::Interrupt { id }), Message::Ok);
    assert_eq!(w.hub.sessions[&id].info.state, State::Asleep);
    release.send(()).unwrap();
    let old = prepared(&rx);
    w.hub.sessions.get_mut(&id).unwrap().prepare_using(&w.hub.models, &w.inbox, settings.clone(), &w.hub.ready.clone(), |_| Ok(vec!["/new".into()])).unwrap();
    w.ask(Request::say(id, "new"));
    actor::dispatch(&mut w.hub, old, w.now);
    assert!(w.fakes.lock().unwrap().configs.is_empty());
    actor::dispatch(&mut w.hub, prepared(&rx), w.now);
    let f = w.fakes.lock().unwrap();
    assert_eq!(f.said, ["new"]);
    assert!(f.configs[0].instructions.as_deref().unwrap().contains("/new"));
}

#[test]
fn configuration_changes_and_discovery_errors_end_the_pending_turn() {
    for changed in [false, true] {
        let (mut w, rx) = World::detached(scratch());
        let id = project(&mut w);
        let settings = w.hub.dispatcher_settings_store();
        w.hub.sessions.get_mut(&id).unwrap().prepare_using(&w.hub.models, &w.inbox, settings.clone(), &w.hub.ready.clone(), move |_| {
            if changed { Ok(vec![]) } else { Err("discovery failed".into()) }
        }).unwrap();
        w.ask(Request::Attach { id, after: 0 });
        w.ask(Request::say(id, "start"));
        if changed {
            w.ask(Request::Configure { id, model: Some("another".into()), autonomy: None });
        }
        actor::dispatch(&mut w.hub, prepared(&rx), w.now);
        assert!(w.fakes.lock().unwrap().configs.is_empty());
        assert_eq!(w.hub.sessions[&id].info.state, State::Asleep);
        assert_eq!(w.hub.next_deadline(), None);
        assert!(w.hub.sessions[&id].journal.entries().iter().any(|e| matches!(e.item,
            Item::Agent { event: Event::TurnFinished { ok: false, error: Some(_) } })));
    }
}

#[test]
fn discovery_keeps_task_roles_instructions_and_the_background_question_rule() {
    let (mut w, rx) = World::detached(scratch());
    let id = project(&mut w);
    std::fs::create_dir_all(w.dir.join("docs")).unwrap();
    std::fs::write(w.dir.join("AGENTS.md"), "rules").unwrap();
    let slot = w.hub.sessions.get_mut(&id).unwrap();
    slot.info.role = Role::Chat;
    slot.info.parent = Some(9999);
    let project = slot.project.as_mut().unwrap();
    project.roles.tasks = Some(AgentChoice {
        model: Some("task-model".into()), effort: Some("high".into()), ..AgentChoice::new(Provider::CLAUDE)
    });
    project.roles.subtasks = Some(AgentChoice {
        model: Some("sub-model".into()), ..AgentChoice::new(Provider::CLAUDE)
    });
    w.ask(Request::say(id, "work"));
    actor::dispatch(&mut w.hub, prepared(&rx), w.now);
    let f = w.fakes.lock().unwrap();
    let config = &f.configs[0];
    assert_eq!((config.model.as_deref(), config.effort.as_deref()), (Some("task-model"), Some("high")));
    assert_eq!(config.subagent_model.as_deref(), Some("sub-model"));
    let words = config.instructions.as_deref().unwrap();
    for expected in ["Keep the project rules", "Before you change anything", "AGENTS.md", "docs/", nova_agent::asks::TOLD.trim()] {
        assert!(words.contains(expected), "missing {expected}: {words}");
    }
    assert_eq!(f.said, ["work"]);
}

#[test]
fn a_changed_project_and_a_panicking_executor_cannot_start_a_cli() {
    for panics in [false, true] {
        let (mut w, rx) = World::detached(scratch());
        let id = project(&mut w);
        let settings = w.hub.dispatcher_settings_store();
        w.hub.sessions.get_mut(&id).unwrap().prepare_using(&w.hub.models, &w.inbox, settings.clone(), &w.hub.ready.clone(), move |_| {
            assert!(!panics, "failed discovery");
            Ok(vec![])
        }).unwrap();
        w.ask(Request::say(id, "work"));
        w.hub.sessions.get_mut(&id).unwrap().project.as_mut().unwrap().instructions = "new rules".into();
        actor::dispatch(&mut w.hub, prepared(&rx), w.now);
        assert!(w.fakes.lock().unwrap().configs.is_empty());
        assert_eq!(w.hub.sessions[&id].info.state, State::Asleep);
    }
}

#[test]
fn a_start_without_a_message_stays_idle_when_discovery_finishes() {
    let (mut w, rx) = World::detached(scratch());
    let id = project(&mut w);
    let settings = w.hub.dispatcher_settings_store();
    w.hub.sessions.get_mut(&id).unwrap().wake(&w.hub.models, &w.inbox, settings, &w.hub.ready).unwrap();
    actor::dispatch(&mut w.hub, prepared(&rx), w.now);
    assert_eq!(w.hub.sessions[&id].info.state, State::Idle);
    assert!(w.fakes.lock().unwrap().said.is_empty());
    assert_eq!(w.hub.next_deadline(), Some(w.now + super::super::IDLE_SLEEP));
}

#[test]
fn closing_a_session_discards_the_discovery_result() {
    let (mut w, rx) = World::detached(scratch());
    let id = project(&mut w);
    let settings = w.hub.dispatcher_settings_store();
    w.hub.sessions.get_mut(&id).unwrap().prepare_using(&w.hub.models, &w.inbox, settings.clone(), &w.hub.ready.clone(), |_| Ok(vec![])).unwrap();
    w.ask(Request::say(id, "start"));
    let done = prepared(&rx);
    assert_eq!(w.ask(Request::CloseTree { id, with_work: true }), Message::Ok);
    actor::dispatch(&mut w.hub, done, w.now);
    assert!(w.fakes.lock().unwrap().configs.is_empty());
}

#[test]
fn pending_discovery_applies_byte_backpressure_before_cloning_or_journaling() {
    let pending = Pending::default();
    let big = Picture { path: "/unused.png".into(), media_type: "image/png",
        bytes: vec![0; crate::server::QUEUE_BYTES as usize] };
    pending.say("one oversized message is accepted alone", &[big]).unwrap();
    let before = pending.messages.borrow().bytes;
    let err = pending.say("refused", &[]).unwrap_err();
    assert_eq!(err.kind(), io::ErrorKind::WouldBlock);
    assert_eq!(pending.messages.borrow().items.len(), 1);
    assert_eq!(pending.messages.borrow().bytes, before, "refusal changes no queue state");
    drop(pending.prepared_input());
    pending.say("free again", &[]).unwrap();
    assert!(matches!(&pending.prepared_input()[0], StartingInput::Message(text, _) if text == "free again"));
}

#[test]
fn ordinary_and_system_starts_read_models_and_settings_off_hub() {
    for dispatcher in [false, true] {
        let (mut w, rx) = World::detached(scratch());
        let id = if dispatcher {
            let Message::Created { id } = w.ask(Request::Dispatcher {
                provider: None, model: None, autonomy: None, project: None,
            }) else { panic!() };
            id
        } else { w.create() };
        let owner = std::thread::current().id();
        w.hub.set_models(Arc::new(move || {
            assert_ne!(std::thread::current().id(), owner, "startup models read on hub");
            nova_agent::roles::RoleModels::default()
        }));
        assert_eq!(w.ask(Request::say(id, "work")), Message::Ok);
        assert!(w.fakes.lock().unwrap().configs.is_empty(), "start waits for its executor result");
        actor::dispatch(&mut w.hub, prepared(&rx), w.now);
        assert_eq!(w.fakes.lock().unwrap().said, ["work"]);
        assert_eq!(w.hub.dispatcher_applied.contains_key(&id), dispatcher);
    }
}

struct MemorySettings {
    owner: std::thread::ThreadId,
    catalog: std::sync::Mutex<nova_agent::dispatcher_settings::Catalog>,
    failed: std::sync::atomic::AtomicBool,
}

impl Store for MemorySettings {
    fn execute(&self, command: Command, _: i64) -> Result<nova_agent::dispatcher_settings::Snapshot, String> {
        assert_ne!(std::thread::current().id(), self.owner, "settings execute on hub");
        if self.failed.load(std::sync::atomic::Ordering::Acquire) { return Err("settings unavailable".into()); }
        Ok(self.catalog.lock().unwrap().snapshot(command.scope()))
    }
}

#[test]
fn settings_changed_during_discovery_or_unreadable_settings_cannot_launch_or_ack() {
    for changed in [false, true] {
        let (mut w, rx) = World::detached(scratch());
        let id = project(&mut w);
        let store = Arc::new(MemorySettings { owner: std::thread::current().id(), catalog: Default::default(),
            failed: std::sync::atomic::AtomicBool::new(!changed) });
        w.hub.set_dispatcher_settings_store(store.clone());
        let (entered, ready) = mpsc::channel();
        let (release, gate) = mpsc::channel();
        DISCOVERY.with(|d| *d.borrow_mut() = Some(Box::new(move |_| {
            entered.send(()).unwrap();
            gate.recv().unwrap();
            Ok(vec![])
        })));
        assert_eq!(w.ask(Request::say(id, "work")), Message::Ok);
        if changed {
            ready.recv_timeout(TEST_EVENT_WAIT).unwrap();
            store.catalog.lock().unwrap().save(Scope::Project { id: "p".into() }, 0,
                nova_agent::dispatcher_settings::Settings { instructions: "new rules".into(), ..Default::default() }, "change".into(), 0).unwrap();
            release.send(()).unwrap();
        }
        actor::dispatch(&mut w.hub, prepared(&rx), w.now);
        assert!(w.fakes.lock().unwrap().configs.is_empty());
        assert!(!w.hub.dispatcher_applied.contains_key(&id));
        assert_eq!(w.hub.sessions[&id].info.state, State::Asleep);
    }
}

#[test]
fn failed_or_cancelled_preparation_finishes_the_repeat_obligation_through_rested() {
    use nova_agent::repeat::{Every, Repeat};
    for stop in [false, true] {
        let (mut w, rx) = World::detached(scratch());
        let id = project(&mut w);
        let (release, gate) = mpsc::channel();
        DISCOVERY.with(|d| *d.borrow_mut() = Some(Box::new(move |_| {
            gate.recv().unwrap();
            Err("discovery failed".into())
        })));
        assert_eq!(w.ask(Request::say(id, "work")), Message::Ok);
        assert_eq!(w.ask(Request::Repeat { id, repeat: Some(Repeat::new(Every::Hour, "work")) }), Message::Ok);
        assert!(w.hub.repeats.runs(id));
        if stop {
            assert_eq!(w.ask(Request::Interrupt { id }), Message::Ok);
        }
        release.send(()).unwrap();
        actor::dispatch(&mut w.hub, prepared(&rx), w.now);
        assert!(!w.hub.repeats.runs(id), "rested must release the repeat run, stop={stop}");
        assert!(w.hub.sessions[&id].info.repeat.as_ref().unwrap().last().unwrap().ended.is_some());
        assert!(w.hub.unsettled().is_empty());
        assert!(w.fakes.lock().unwrap().configs.is_empty());
    }
}

#[test]
fn a_save_after_worker_completion_invalidates_the_queued_revision_before_launch() {
    let (mut w, rx) = World::detached(scratch());
    let id = project(&mut w);
    w.ask(Request::say(id, "work"));
    let completed = prepared(&rx);
    let store = w.hub.dispatcher_settings_store();
    std::thread::spawn(move || store.execute(Command::Save { scope: Scope::Defaults, expected_revision: 0,
        settings: nova_agent::dispatcher_settings::Settings { instructions: "new defaults".into(), ..Default::default() },
        reason: "changed after completion".into() }, 0)).join().unwrap().unwrap();
    actor::dispatch(&mut w.hub, completed, w.now);
    assert!(w.fakes.lock().unwrap().configs.is_empty());
    assert!(!w.hub.dispatcher_applied.contains_key(&id));
    assert_eq!(w.hub.sessions[&id].info.state, State::Asleep);
}

#[test]
fn remote_cwd_is_forwarded_without_requiring_a_local_directory_or_worktree() {
    let (mut w, rx) = World::detached(scratch());
    let id = w.create();
    let cwd = "ssh://example.invalid/project";
    assert!(nova_agent::remote::of(cwd).is_some());
    assert!(!std::path::Path::new(cwd).is_dir());
    w.hub.sessions.get_mut(&id).unwrap().info.cwd = cwd.into();
    assert_eq!(w.ask(Request::say(id, "work remotely")), Message::Ok);
    actor::dispatch(&mut w.hub, prepared(&rx), w.now);
    let f = w.fakes.lock().unwrap();
    assert_eq!(f.configs.len(), 1, "the executor must not reject a remote cwd as a missing local folder");
    assert_eq!(f.configs[0].cwd, PathBuf::from(cwd));
    assert_eq!(f.said, ["work remotely"]);
}

#[test]
fn tasks_receive_effective_skill_roots_without_dispatcher_text_or_manager_powers() {
    let (mut w, rx) = World::detached(scratch());
    let id = project(&mut w);
    let slot = w.hub.sessions.get_mut(&id).unwrap();
    slot.info.provider = Provider::CODEX;
    slot.info.role = Role::Chat;
    slot.info.parent = Some(9999);
    let store = w.hub.dispatcher_settings_store();
    std::thread::spawn(move || store.execute(Command::Save { scope: Scope::Project { id: "p".into() }, expected_revision: 0,
        settings: nova_agent::dispatcher_settings::Settings { instructions: "MANAGER_ONLY_RULE".into(),
            skill_roots: vec!["/project/explicit-skills".into()], ..Default::default() }, reason: "sources".into() }, 0))
        .join().unwrap().unwrap();
    w.ask(Request::say(id, "work"));
    actor::dispatch(&mut w.hub, prepared(&rx), w.now);
    let f = w.fakes.lock().unwrap();
    let config = &f.configs[0];
    assert!(config.skills.roots.contains(&PathBuf::from("/project/explicit-skills")));
    assert_eq!(config.skills.folders, [w.dir.clone()]);
    assert!(config.skills.packs.is_empty());
    assert!(!config.allowed.iter().any(|(_, tool)| tool == hub::dispatch_skills::TOOL));
    assert!(!config.instructions.as_deref().unwrap().contains("MANAGER_ONLY_RULE"));
    assert!(!w.hub.dispatcher_applied.contains_key(&id));
}

#[test]
fn failed_cli_preparation_or_failed_starter_never_acknowledges_settings() {
    for failed_skills in [false, true] {
        let (mut w, rx) = World::detached(scratch());
        let id = project(&mut w);
        if failed_skills {
            let file = w.dir.join("not-a-skill-directory");
            std::fs::write(&file, "file").unwrap();
            let store = w.hub.dispatcher_settings_store();
            std::thread::spawn(move || store.execute(Command::Save {
                scope: Scope::Project { id: "p".into() }, expected_revision: 0,
                settings: nova_agent::dispatcher_settings::Settings { skill_roots: vec![file.to_string_lossy().into()], ..Default::default() },
                reason: "broken root".into(),
            }, 0)).join().unwrap().unwrap();
        } else {
            w.hub.start = std::sync::Arc::new(|_, _| Err(io::Error::other("fake CLI cannot start")));
        }
        w.ask(Request::say(id, "work"));
        actor::dispatch(&mut w.hub, prepared(&rx), w.now);
        assert!(!w.hub.dispatcher_applied.contains_key(&id));
        assert!(w.fakes.lock().unwrap().configs.is_empty());
        assert_eq!(w.hub.sessions[&id].info.state, State::Asleep);
    }
}

/// The last word on the config ([`Ready`]: tools, cage, account, the CLI's
/// own files) is said on the startup executor, never the actor, after the
/// rest of the preparation; its refusal (goose's file NovaOS cannot prove
/// safe, #1715) stops the start, and the chat says why.
#[test]
fn the_last_word_on_the_config_is_said_off_the_actor_and_its_refusal_stops_the_start() {
    for refuses in [false, true] {
        let (mut w, rx) = World::detached(scratch());
        let id = w.create();
        let actor = std::thread::current().id();
        let seen = std::sync::Arc::new(std::sync::Mutex::new(None));
        let s = seen.clone();
        w.hub.set_ready(std::sync::Arc::new(move |config, _| {
            *s.lock().unwrap() = Some(std::thread::current().id());
            config.env.push(("HOME".into(), "/cage/home".into()));
            if refuses { Err("goose: в permission.yaml nova__call_tool — не проверить".into()) } else { Ok(()) }
        }));
        assert!(matches!(w.ask(Request::Attach { id, after: 0 }), Message::Attached { .. }));
        w.ask(Request::say(id, "work"));
        actor::dispatch(&mut w.hub, prepared(&rx), w.now);
        assert!(seen.lock().unwrap().is_some_and(|t| t != actor), "said on the startup executor");
        let configs = w.fakes.lock().unwrap().configs.clone();
        if refuses {
            assert!(configs.is_empty(), "the CLI never started");
            let told = format!("{:?}", w.seen());
            assert!(told.contains("nova__call_tool"), "the chat says why: {told}");
        } else {
            assert_eq!(configs.len(), 1);
            assert_eq!(configs[0].env.last(), Some(&("HOME".to_string(), "/cage/home".to_string())), "started on what it was readied for");
        }
    }
}

// #1716: the dispatcher's news went to a CLI that then could not start, and was never told.
#[test]
fn news_handed_to_a_cli_that_cannot_start_is_told_with_the_next_event() {
    let (mut w, rx) = World::detached(scratch());
    let id = project(&mut w);
    w.hub.start = std::sync::Arc::new(|_, _| Err(io::Error::other("fake CLI cannot start")));
    w.hub.tell_dispatcher(id, 999, "task 999 finished".into(), None);
    w.hub.deliver(w.now);
    assert!(w.hub.sessions[&id].agent.as_ref().is_some_and(|a| a.preparing()), "handed to a CLI still starting");
    actor::dispatch(&mut w.hub, prepared(&rx), w.now);
    assert_eq!(w.hub.sessions[&id].info.state, State::Asleep);
    let kept = serde_json::to_string(&w.hub.sessions[&id].updates).unwrap();
    assert!(kept.contains("task 999 finished"), "kept for the next news: {kept}");
    assert_eq!(w.hub.next_deadline(), None, "no timer tries again: the next event does");
}

#[test]
fn news_heard_by_a_cli_that_starts_is_not_told_again() {
    let (mut w, rx) = World::detached(scratch());
    let id = project(&mut w);
    w.hub.tell_dispatcher(id, 999, "task 999 finished".into(), None);
    w.hub.deliver(w.now);
    actor::dispatch(&mut w.hub, prepared(&rx), w.now);
    assert!(w.fakes.lock().unwrap().said.iter().any(|s| s.contains("task 999 finished")));
    let slot = w.hub.sessions.get_mut(&id).unwrap();
    assert!(!slot.updates.unheard(), "heard once it started");
}

/// #1821: the voice of «Разговор» is the Dispatcher's secretary, and it speaks with the soul of its Dispatcher — of the
/// system's scope, or of the project the Dispatcher runs — never with none.
#[test]
fn a_secretary_speaks_with_its_dispatchers_soul() {
    use nova_agent::dispatcher_settings::{store::FileStore, Scope, Settings};
    use nova_agent::soul::{Profile, Soul};
    use nova_agent::Autonomy;
    let mut academic = Soul::default();
    academic.choose(Profile::Academic);
    for project in [None, Some("p")] {
        let mut w = World::new(scratch());
        w.hub.set_dispatcher_settings_store(std::sync::Arc::new(FileStore::at(w.dir.join("dispatcher-settings.json"))));
        // Straight into the store: the hub saves a project's settings only for a project of its catalog.
        let command = Command::Save { scope: Scope::Project { id: "p".into() }, expected_revision: 0,
            settings: Settings { soul: Some(academic.clone()), ..Settings::default() }, reason: "душа".into() };
        w.hub.dispatcher_settings_store().execute(command, 0).unwrap();
        let Message::Created { id: d } = w.ask(Request::Dispatcher { provider: None, model: None, autonomy: Some(Autonomy::Auto), project: None })
        else { panic!() };
        w.hub.sessions.get_mut(&d).unwrap().info.project = project.map(String::from);
        let Message::Created { id: secretary } = w.ask(Request::Companion { of: d }) else { panic!() };
        assert_eq!(w.hub.sessions[&secretary].info.project.as_deref(), project);
        w.ask(Request::say(secretary, "как дела?"));
        let f = w.fakes.lock().unwrap();
        let config = f.configs.last().unwrap();
        assert!(config.env.contains(&(nova_agent::wire::SECRETARY_VAR.into(), "1".into())), "the secretary's launch");
        // The service's tools ([`crate::companion::give`]) put it among the secretary's words; the fake ones, ahead.
        let words = config.instructions.as_deref().unwrap_or_default();
        assert!(words.contains("YOUR MANNER"), "{project:?}: the secretary speaks with its Dispatcher's soul: {words}");
        let (mine, other) = match project {
            None => (Profile::Playful, Profile::Academic),
            Some(_) => (Profile::Academic, Profile::Playful),
        };
        assert!(words.contains(mine.text()) && !words.contains(other.text()), "{project:?}: its Dispatcher's soul: {words}");
    }
}
