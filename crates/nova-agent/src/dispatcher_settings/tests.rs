// SPDX-License-Identifier: FSL-1.1-ALv2
// Copyright (c) 2026 Sergey Nemesh <snemesh@gmail.com>
use super::*;
use super::store::{FileStore, Store};

fn settings(text: &str) -> Settings { Settings { instructions: text.into(), ..Settings::default() } }

#[test]
fn defaults_are_for_projects_and_never_for_the_system_or_all_agents() {
    let mut catalog = Catalog::default();
    catalog.save(Scope::Defaults, 0, settings("common"), "policy".into(), 1).unwrap();
    catalog.save(Scope::System, 0, settings("system"), "separate".into(), 2).unwrap();
    let scope = Scope::Project { id: "p1".into() };
    let snapshot = catalog.save(scope.clone(), 0, settings("project"), "lesson".into(), 3).unwrap();
    assert_eq!(snapshot.effective.instructions, "common\n\nproject");
    assert_eq!(snapshot.saved, Revision { own: 1, defaults: 1 });
    assert_eq!(catalog.snapshot(&Scope::System).effective.instructions, "system");
    let p = crate::projects::Project { instructions: "all agents".into(), ..Default::default() };
    assert!(!p.chat_context().contains("common"));
    assert!(p.chat_context().contains("all agents"));
    let mut off = settings("only project");
    off.inherit_defaults = false;
    assert_eq!(catalog.save(scope, 1, off, "override".into(), 4).unwrap().effective.instructions, "only project");
}

#[test]
fn reason_history_and_optimistic_revision_prevent_silent_overwrites() {
    let mut catalog = Catalog::default();
    assert!(catalog.save(Scope::System, 0, settings("a"), " ".into(), 1).is_err());
    let first = catalog.save(Scope::System, 0, settings("a"), "why a".into(), 1).unwrap();
    assert!(catalog.save(Scope::System, 0, settings("b"), "stale".into(), 2).is_err());
    catalog.save(Scope::System, 1, settings("b"), "why b".into(), 3).unwrap();
    assert_eq!(catalog.record(&Scope::System).history[1].before, first.record.settings);
    assert_eq!(catalog.record(&Scope::System).history[1].after.instructions, "b");
    assert_eq!(catalog.record(&Scope::System).history[1].reason, "why b");
}

#[test]
fn settings_scenario_survives_restart_and_broken_data_is_not_overwritten() {
    let dir = std::env::temp_dir().join(format!("nova-dispatch-settings-{}", std::process::id()));
    std::fs::create_dir_all(&dir).unwrap();
    let path = dir.join("settings.json");
    let _ = std::fs::remove_file(&path);
    let store = FileStore::at(&path);
    let scope = Scope::Project { id: "web".into() };
    let mut chosen = settings("Review by goal");
    chosen.skill_roots = vec!["/skills".into()];
    chosen.manager_additions = "Project-specific lesson".into();
    let command = Command::Save { scope: scope.clone(), expected_revision: 0, settings: chosen, reason: "user request".into() };
    let wire = crate::wire::Request::DispatcherSettings { command: Box::new(command.clone()) };
    assert_eq!(serde_json::from_str::<crate::wire::Request>(&serde_json::to_string(&wire).unwrap()).unwrap(), wire);
    let saved = store.execute(command, 42).unwrap();
    let restarted = FileStore::at(&path);
    assert_eq!(restarted.execute(Command::Get { scope: scope.clone() }, 43).unwrap(), saved);
    std::fs::write(&path, "{broken").unwrap();
    assert!(restarted.execute(Command::Save {
        scope, expected_revision: 1, settings: settings("lost"), reason: "oops".into(),
    }, 44).is_err());
    assert_eq!(std::fs::read_to_string(&path).unwrap(), "{broken");
    std::fs::remove_dir_all(dir).unwrap();
}

#[test]
fn manual_empty_knowledge_does_not_scan_and_legacy_remains_auto() {
    let dir = std::env::temp_dir().join(format!("nova-dispatch-knowledge-{}", std::process::id()));
    std::fs::create_dir_all(&dir).unwrap();
    std::fs::write(dir.join("CLAUDE.md"), "rules").unwrap();
    let mut p = crate::projects::Project { folders: vec![dir.to_string_lossy().into()], ..Default::default() };
    assert!(!p.knowledge_base().is_empty());
    p.knowledge_auto = Some(false);
    assert!(p.knowledge_base().is_empty());
    let read: crate::projects::Project = serde_json::from_str(&serde_json::to_string(&p).unwrap()).unwrap();
    assert_eq!(read.knowledge_auto, Some(false));
    assert!(read.knowledge_base().is_empty());
    std::fs::remove_dir_all(dir).unwrap();
}

#[test]
fn startup_hook_keeps_role_only_text_out_of_tasks_and_returns_the_exact_revision() {
    let mut catalog = Catalog::default();
    let mut chosen = settings("dispatcher only");
    chosen.skill_roots.push("/shared/skills".into());
    let snapshot = catalog.save(Scope::System, 0, chosen, "new policy".into(), 1).unwrap();
    let mut task = crate::Config::new(crate::Provider::CODEX, "/project");
    snapshot.configure(&mut task, false);
    assert!(!task.instructions.as_deref().unwrap_or_default().contains("dispatcher only"));
    assert!(task.skills.roots.contains(&std::path::PathBuf::from("/shared/skills")));
    let mut dispatcher = crate::Config::new(crate::Provider::CODEX, "/project");
    assert_eq!(snapshot.configure(&mut dispatcher, true), snapshot.saved);
    assert!(dispatcher.instructions.unwrap().contains("dispatcher only"));
    let changed = catalog.save(Scope::System, 1, settings("changed"), "lesson".into(), 2).unwrap();
    assert!(catalog.record(&Scope::System).history[1].diff().hunks.contains("+changed"));
    assert!(changed.built_in_manager.contains("name: manager"));
}

#[test]
fn the_dispatchers_own_skill_folder_reaches_the_dispatcher_alone() {
    let mut catalog = Catalog::default();
    let project = Scope::Project { id: "nova/../os".into() };
    let snapshot = catalog.save(project.clone(), 0, settings("rules"), "own skills".into(), 1).unwrap();
    let own = super::skills_dir(&project);
    assert!(own.ends_with("nova/dispatcher/project-nova____os/skills"), "{}", own.display());
    let mut task = crate::Config::new(crate::Provider::CLAUDE, "/project");
    snapshot.configure(&mut task, false);
    assert!(!task.skills.roots.contains(&own), "a task never gets the Dispatcher's own skills");
    let mut dispatcher = crate::Config::new(crate::Provider::CLAUDE, "/project");
    snapshot.configure(&mut dispatcher, true);
    assert!(dispatcher.skills.roots.contains(&own));
    assert!(dispatcher.skills.roots.contains(&super::skills_dir(&Scope::Defaults)), "inherited with the defaults");
    let mut alone = settings("rules");
    alone.inherit_defaults = false;
    let snapshot = catalog.save(project, 1, alone, "no defaults".into(), 2).unwrap();
    assert!(!snapshot.startup().dispatcher_roots.contains(&super::skills_dir(&Scope::Defaults)));
}

#[test]
fn project_settings_merge_one_field_preserve_roles_and_audit_reasons_with_revision() {
    use super::project::Edit;
    let project = crate::projects::Project {
        id: "p1".into(), name: "web".into(), folders: vec!["/project".into()], revision: 7,
        roles: crate::projects::Roles {
            dispatcher: Some(crate::projects::AgentChoice { effort: Some(" high ".into()),
                ..crate::projects::AgentChoice::new(crate::Provider::CODEX) }), ..Default::default()
        }, ..Default::default()
    };
    let mut catalog = crate::projects::Catalog { projects: vec![project.clone()], ..Default::default() };
    assert!(catalog.edit_settings("p1", 7, Edit::Instructions { text: "new".into() }, " ", "user", 1).is_err());
    let manual = catalog.edit_settings("p1", 7, Edit::Knowledge { auto: false, paths: vec![] }, "manual", "user", 2).unwrap();
    assert_eq!(manual.revision, 8);
    assert_eq!(manual.knowledge_auto, Some(false));
    assert!(manual.knowledge.is_empty());
    assert_eq!(manual.roles, project.roles, "even whitespace of an unrelated role stays untouched");
    assert!(catalog.replace_project(project, "stale full form", "user", 3).is_err());
    let updated = catalog.edit_settings("p1", 8, Edit::Instructions { text: "Read architecture\nCheck the goal".into() },
        "lesson from task 4", "dispatcher:3", 4).unwrap();
    let change = &catalog.instruction_history["p1"][0];
    assert_eq!(change.revision, updated.revision);
    assert_eq!(change.reason, "lesson from task 4");
    assert_eq!(change.author, "dispatcher:3");
    assert!(change.diff().hunks.contains("+Check the goal"));
    let bytes = serde_json::to_vec(&catalog).unwrap();
    let restored: crate::projects::Catalog = serde_json::from_slice(&bytes).unwrap();
    assert_eq!(restored.instruction_history, catalog.instruction_history);
}

#[test]
fn role_audit_is_complete_on_disk_but_read_in_explicit_byte_pages_not_startup() {
    let dir = std::env::temp_dir().join(format!("nova-settings-pages-{}", std::process::id()));
    std::fs::create_dir_all(&dir).unwrap();
    let path = dir.join("settings.json");
    let _ = std::fs::remove_file(&path);
    let store = FileStore::at(&path);
    for revision in 0..8 {
        let snapshot = store.execute(Command::Save { scope: Scope::System, expected_revision: revision,
            settings: settings(&format!("revision {revision}: {}", "а".repeat(20))), reason: "audit".into() }, revision as i64).unwrap();
        assert!(snapshot.record.history.is_empty(), "save does not copy the audit into its response");
    }
    let mut revisions = Vec::new();
    let mut after = 0;
    loop {
        let snapshot = store.execute(Command::History { scope: Scope::System, after_revision: after, max_bytes: Some(1100) }, 9).unwrap();
        let page = snapshot.history.unwrap();
        assert!(serde_json::to_vec(&page).unwrap().len() <= 1100);
        revisions.extend(page.items.iter().map(|item| item.revision));
        match page.next_revision { Some(next) => { assert!(next > after); after = next; }, None => break }
    }
    assert_eq!(revisions, (1..=8).collect::<Vec<_>>());
    let catalog = store.load().unwrap();
    assert_eq!(catalog.record(&Scope::System).history.len(), 8);
    let startup = store.startup(Scope::System, 9).unwrap();
    assert_eq!(startup.saved.own, 8);
    assert!(startup.effective.instructions.starts_with("revision 7"));
    assert!(store.execute(Command::History { scope: Scope::System, after_revision: 0, max_bytes: Some(1) }, 9).is_err());
    assert_eq!(store.load().unwrap(), catalog, "a too-small page cannot erase audit");
    std::fs::remove_dir_all(dir).unwrap();
}

#[test]
fn oversized_save_is_rejected_by_encoded_frame_size_without_changing_file_or_audit() {
    let dir = std::env::temp_dir().join(format!("nova-settings-frame-{}", std::process::id()));
    std::fs::create_dir_all(&dir).unwrap();
    let path = dir.join("settings.json");
    let _ = std::fs::remove_file(&path);
    let store = FileStore::at(&path);
    for revision in 0..3 {
        store.execute(Command::Save { scope: Scope::System, expected_revision: revision,
            settings: settings(&format!("{revision} {}", "я\n\"".repeat(20_000))), reason: "large allowed text".into(),
        }, revision as i64).unwrap();
    }
    let get = store.execute(Command::Get { scope: Scope::System }, 4).unwrap();
    assert!(get.wire_bytes().unwrap() <= crate::wire::MAX_LINE);
    assert!(get.record.history.is_empty());
    let before = std::fs::read(&path).unwrap();
    // The request fits MAX_LINE, but two copies (record/effective) cannot fit the reply.
    // Derived from the actual framing contract, not an arbitrary text quota.
    let mut huge = "x".repeat(crate::wire::MAX_LINE / 2);
    let command = Command::Save { scope: Scope::System, expected_revision: 3, settings: settings(&huge), reason: "oversize".into() };
    assert!(serde_json::to_vec(&command).unwrap().len() < crate::wire::MAX_LINE);
    let error = store.execute(command, 5).unwrap_err();
    assert!(error.contains("превышает размер строки протокола"), "{error}");
    assert_eq!(std::fs::read(&path).unwrap(), before);
    assert_eq!(store.load().unwrap().record(&Scope::System).history.len(), 3);
    assert_eq!(store.execute(Command::Get { scope: Scope::System }, 6).unwrap(), get);
    let mut near_limit = Catalog::default().snapshot(&Scope::System);
    let allowance = (crate::wire::MAX_LINE - near_limit.wire_bytes().unwrap()) / 2;
    huge.truncate(allowance);
    near_limit.record.settings.instructions = huge.clone();
    near_limit.effective.instructions = huge;
    near_limit.check_wire().unwrap();
    near_limit.attach_running(vec![Running { session: u64::MAX,
        revision: Some(Revision { own: u64::MAX, defaults: u64::MAX }) }]).unwrap();
    assert!(near_limit.running_unavailable, "status cannot make an otherwise valid projection unreadable");
    assert!(near_limit.running.is_empty());
    assert!(near_limit.wire_bytes().unwrap() <= crate::wire::MAX_LINE);
    std::fs::remove_dir_all(dir).unwrap();
}

#[test]
fn the_soul_is_one_for_both_voices_and_a_project_takes_the_general_one() {
    use crate::soul::{Profile, Soul};
    let mut catalog = Catalog::default();
    let mut general = settings("");
    let mut slacker = Soul::default();
    slacker.choose(Profile::Slacker);
    general.soul = Some(slacker.clone());
    catalog.save(Scope::Defaults, 0, general, "душа для всех".into(), 1).unwrap();
    let project = Scope::Project { id: "p".into() };
    assert_eq!(catalog.snapshot(&project).effective.soul_in_force(), slacker, "inherited");
    assert_eq!(catalog.snapshot(&Scope::System).effective.soul_in_force(), Soul::default(), "the system starts playful");
    let startup = catalog.snapshot(&project).startup();
    let mut config = crate::Config::new(crate::Provider::CLAUDE, "/p");
    startup.configure(&mut config, true);
    // Apart from the instructions: the one who writes the rules puts it among them (`Config::manner`).
    let told = config.manner.unwrap();
    assert!(told.contains("YOUR MANNER") && told.contains("Неформальный, на «ты»"));
    assert!(config.instructions.is_none_or(|t| !t.contains("YOUR MANNER")), "given once");
    assert!(startup.quick_manner().unwrap().contains("Неформальный, на «ты»"), "the quick voice has the same character");
    let mut task = crate::Config::new(crate::Provider::CLAUDE, "/p");
    startup.configure(&mut task, false);
    assert!(task.manner.is_none() && task.instructions.is_none_or(|t| !t.contains("YOUR MANNER")), "tasks do not get the soul");
    let mut long = settings("");
    long.soul = Some(Soul { text: Some("я".repeat(crate::soul::TEXT_MAX + 1)), ..Soul::default() });
    assert!(catalog.save(Scope::System, 0, long, "слишком".into(), 2).is_err());
}

fn wording(base: &str, from: &str, to: &str) -> built_in::Wording {
    let shown = built_in::lines(base).replace(from, to);
    built_in::Wording { base: base.into(), seen: Default::default(), edits: built_in::Wording::between(base, &shown, Default::default(), &[]) }
}

#[test]
fn built_in_edits_are_a_revision_with_a_reason_and_every_projects_dispatcher_has_the_defaults() {
    let base = "Ask once. Say the important thing first. This machine: box.";
    let mut catalog = Catalog::default();
    let edited = Settings { built_in: Box::new(wording(base, "Ask once.", "Ask twice.")), ..Settings::default() };
    let saved = catalog.save(Scope::Defaults, 0, edited.clone(), "Уточнение после ошибки: ".into(), 1).unwrap();
    assert_eq!(saved.record.revision, 1);
    assert_eq!(saved.record.settings.built_in.base, base, "the current record keeps the text it was made on");
    let history = &catalog.record(&Scope::Defaults).history[0];
    assert!(history.after.built_in.base.is_empty() && history.after.built_in.edits == edited.built_in.edits, "the history keeps the edits");
    assert!(history.diff().hunks.contains("Встроенные, стало: Ask twice."), "{}", history.diff().hunks);
    let project = Scope::Project { id: "p".into() };
    let own = Settings { inherit_defaults: false, ..Settings::default() };
    let p = catalog.save(project.clone(), 0, own, "без общих правил".into(), 2).unwrap();
    assert_eq!(p.effective.built_in.edits, edited.built_in.edits, "a project's Dispatcher has them whatever it inherits");
    assert_eq!(p.saved, Revision { own: 1, defaults: 1 });
    let mine = Settings { built_in: Box::new(wording(base, "Ask once.", "Ask never.")), ..Settings::default() };
    assert!(catalog.save(project, 1, mine, "своё".into(), 3).unwrap_err().contains("«Все проекты»"));
    let machine = Settings { built_in: Box::new(wording(base, "This machine: box.", "This machine: mine.")), ..Settings::default() };
    assert!(catalog.save(Scope::System, 0, machine, "машина".into(), 4).unwrap_err().contains("This machine"));
    // Back to the build's text: no edits is no wording at all.
    let back = Settings { built_in: Box::new(built_in::Wording { base: base.into(), ..Default::default() }), ..Settings::default() };
    let reset = catalog.save(Scope::Defaults, 1, back, "Вернул базовые правила сборки".into(), 5).unwrap();
    assert_eq!(*reset.record.settings.built_in, built_in::Wording::default());
    assert_eq!(reset.record.revision, 2);
    let json = serde_json::to_string(&reset.record.settings).unwrap();
    assert!(!json.contains("built_in"), "nothing written for the build's own text: {json}");
}

/// #1722: the audit keeps the newest changes and counts what went, for the rules and a project's instructions alike.
#[test]
fn the_audit_is_bounded_and_counts_what_it_dropped() {
    let mut catalog = Catalog::default();
    let edits = history::KEPT as u64 + 5;
    for n in 0..edits {
        catalog.save(Scope::System, n, settings(&format!("rule {n}")), format!("why {n}"), n as i64).unwrap();
    }
    let record = catalog.record(&Scope::System);
    assert_eq!(record.history.len(), history::KEPT);
    assert_eq!(record.dropped, 5);
    assert_eq!(record.history.last().unwrap().after.instructions, format!("rule {}", edits - 1), "the newest stay");
    assert_eq!(record.history[0].revision, 6, "the oldest went");
    assert_eq!(catalog.snapshot(&Scope::System).record.dropped, 5, "the count is seen");
    let project = crate::projects::Project { id: "p1".into(), name: "P".into(), revision: 0, ..Default::default() };
    let mut projects = crate::projects::Catalog { projects: vec![project], ..Default::default() };
    for n in 0..edits {
        projects.edit_settings("p1", n, project::Edit::Instructions { text: format!("text {n}") }, "why", "user", n as i64).unwrap();
    }
    assert_eq!(projects.instruction_history["p1"].len(), history::KEPT);
    assert_eq!(projects.instruction_dropped["p1"], 5);
}

/// Ревью-2: файл настроек, где есть запись незнакомой области (от более новой сборки,
/// после отката), не должен лишать правил всех Диспетчеров и задачи проектов:
/// служба читает его при каждом их запуске (`hub/agents/preparing.rs`).
#[test]
fn review2_a_record_of_an_unknown_scope_does_not_make_every_scope_unreadable() {
    let dir = std::env::temp_dir().join(format!("nova-dispatch-settings-review2-{}", std::process::id()));
    let _ = std::fs::remove_dir_all(&dir);
    std::fs::create_dir_all(&dir).unwrap();
    let path = dir.join("dispatcher-settings.json");
    let store = FileStore::at(&path);
    store.execute(Command::Save { scope: Scope::System, expected_revision: 0, settings: settings("мои правила"), reason: "r".into() }, 1).unwrap();
    let mut file: Value = serde_json::from_slice(&std::fs::read(&path).unwrap()).unwrap();
    let mut newer = file["records"][0].clone();
    newer["scope"] = serde_json::json!({ "kind": "team", "id": "t1" });
    file["records"].as_array_mut().unwrap().push(newer);
    std::fs::write(&path, serde_json::to_vec(&file).unwrap()).unwrap();
    let got = FileStore::at(&path).execute(Command::Get { scope: Scope::System }, 2);
    let _ = std::fs::remove_dir_all(&dir);
    assert_eq!(got.map(|s| s.record.settings.instructions), Ok("мои правила".to_string()),
        "the system Dispatcher's own rules are still read");
}
