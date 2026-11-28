// SPDX-License-Identifier: FSL-1.1-ALv2
// Copyright (c) 2026 Sergey Nemesh <snemesh@gmail.com>
use super::*;
use nova_agent::{dispatcher_settings::{Catalog, Command, Settings}, wire::{Message, Request}};
use nova_settings::dispatcher::DispatcherAction as A;

fn loaded(page: &mut Page, scope: Scope, instructions: &str) {
    let mut catalog = Catalog::default();
    let snapshot = catalog.save(scope, 0, Settings { instructions: instructions.into(), ..Default::default() }, "initial".into(), 1).unwrap();
    page.pending += 1;
    page.receive(worker::Reply { scope: page.key(), seq: page.draft().seq, kind: Kind::LoadRules,
        result: Ok(Answer::Agent(Box::new(Message::DispatcherSettings { snapshot: Box::new(snapshot) }), vec![])) });
}

#[test]
fn scope_switch_and_refresh_keep_unsaved_rules_and_require_reason() {
    let mut page = Page::default();
    loaded(&mut page, Scope::Defaults, "saved");
    page.action(A::Caret(Input::Rules, 5)); page.paste(" draft");
    page.action(A::Scope(1));
    loaded(&mut page, Scope::System, "system");
    page.action(A::Scope(0));
    loaded(&mut page, Scope::Defaults, "saved");
    assert_eq!(page.draft().text(Input::Rules), "saved draft");
    page.action(A::SaveRules);
    assert!(page.model().error.contains("почему меняете"), "the reason is asked in plain words");
    page.action(A::Caret(Input::Reason, 0)); page.paste("policy"); page.action(A::SaveRules);
    assert!(page.take_jobs().iter().any(|job| matches!(&job.work, Work::Agent(Request::DispatcherSettings { command })
        if matches!(command.as_ref(), Command::Save { settings, .. } if settings.instructions == "saved draft"))));
}

#[test]
fn delayed_save_ack_does_not_replace_newer_typing() {
    let mut page = Page::default(); loaded(&mut page, Scope::Defaults, "saved");
    let seq = page.draft().seq;
    page.action(A::Caret(Input::Rules, 5)); page.paste(" newer");
    let snapshot = Catalog::default().snapshot(&Scope::Defaults);
    page.pending += 1;
    page.receive(worker::Reply { scope: page.key(), seq, kind: Kind::SaveRules,
        result: Ok(Answer::Agent(Box::new(Message::DispatcherSettings { snapshot: Box::new(snapshot) }), vec![])) });
    assert_eq!(page.draft().text(Input::Rules), "saved newer");
}

fn project_page() -> Page {
    let mut page = Page::default();
    page.scopes.push((Scope::Project { id: "p".into() }, "Project".into()));
    page.scope = 2; page.ensure();
    loaded(&mut page, Scope::Project { id: "p".into() }, "role");
    page.draft_mut().backend.project = Some(Project { id: "p".into(), revision: 7,
        instructions: "shared".into(), knowledge_auto: Some(true), ..Default::default() });
    page.draft_mut().set(Input::ProjectInstructions, "shared");
    page.draft_mut().set(Input::Reason, "policy");
    page
}

#[test]
fn manual_empty_knowledge_uses_narrow_protocol_and_project_revision() {
    let mut page = project_page();
    page.action(A::Auto(false)); page.action(A::SaveKnowledge);
    assert!(page.take_jobs().iter().any(|job| matches!(&job.work, Work::Agent(Request::DispatcherSettings { command })
        if matches!(command.as_ref(), Command::ProjectSave { expected_revision: 7,
            edit: nova_agent::dispatcher_settings::project::Edit::Knowledge { auto: false, paths }, .. } if paths.is_empty()))));
}

#[test]
fn project_instruction_ack_preserves_unsaved_knowledge_and_failure_preserves_text() {
    let mut page = project_page();
    page.action(A::Auto(false));
    page.draft_mut().set(Input::ProjectInstructions, "new instructions");
    let mut snapshot = Catalog::default().snapshot(&page.scope());
    snapshot.project = Some(nova_agent::dispatcher_settings::project::Snapshot {
        project: Project { id: "p".into(), revision: 8, instructions: "new instructions".into(),
            knowledge_auto: Some(true), ..Default::default() }, history: None });
    page.pending += 1;
    page.receive(worker::Reply { scope: page.key(), seq: page.draft().seq, kind: Kind::SaveProject,
        result: Ok(Answer::Agent(Box::new(Message::DispatcherSettings { snapshot: Box::new(snapshot) }), vec![])) });
    assert!(!page.draft().auto);
    assert_eq!(page.draft().backend.project.as_ref().unwrap().revision, 8);
    page.pending += 1;
    page.receive(worker::Reply { scope: page.key(), seq: page.draft().seq, kind: Kind::SaveKnowledge,
        result: Err("revision conflict".into()) });
    assert!(!page.draft().auto);
    assert_eq!(page.draft().text(Input::ProjectInstructions), "new instructions");
    assert_eq!(page.model().error, "revision conflict");
}

#[test]
fn reopening_goal_requires_reason_and_preserves_goal_and_criterion() {
    let mut page = Page::default();
    page.draft_mut().goals.push(nova_settings::dispatcher::GoalRow { id: 42, title: "Task".into(),
        goal: "goal".into(), criterion: "criterion".into(), status: "Достигнута".into(), ..Default::default() });
    page.action(A::SelectGoal(42)); page.action(A::ReopenGoal);
    assert!(page.model().error.contains("причину"));
    assert!(page.take_jobs().is_empty());
    page.action(A::Caret(Input::GoalReason, 0)); page.paste("new evidence"); page.action(A::ReopenGoal);
    assert!(page.take_jobs().iter().any(|job| matches!(&job.work, Work::Agent(Request::Goal { id: 42, change })
        if change.status == Some(nova_agent::ledger::Status::Open) && change.note.as_deref() == Some("new evidence")
            && change.goal.as_deref() == Some("goal") && change.done_when.as_deref() == Some("criterion"))));
}

#[test]
fn a_successful_save_clears_its_reason_but_not_newer_typing() {
    let mut page = Page::default(); loaded(&mut page, Scope::Defaults, "saved");
    page.action(A::Caret(Input::Reason, 0)); page.paste("policy");
    let snapshot = Catalog::default().snapshot(&Scope::Defaults);
    let ack = |page: &mut Page, seq| { page.pending += 1; page.receive(worker::Reply { scope: page.key(), seq, kind: Kind::SaveRules,
        result: Ok(Answer::Agent(Box::new(Message::DispatcherSettings { snapshot: Box::new(snapshot.clone()) }), vec![])) }); };
    let seq = page.draft().seq;
    page.paste(" more");
    ack(&mut page, seq);
    assert_eq!(page.draft().text(Input::Reason), "policy more", "typing after the save stays");
    let now = page.draft().seq;
    ack(&mut page, now);
    assert_eq!(page.draft().text(Input::Reason), "");
}

fn refused(page: &mut Page) {
    page.pending += 1;
    let message = "bad request: unknown variant `dispatcher_settings`, expected one of `list`, `create` at line 1 column 27";
    page.receive(worker::Reply { scope: page.key(), seq: page.draft().seq, kind: Kind::LoadRules,
        result: Ok(Answer::Agent(Box::new(Message::Error { message: message.into() }), vec![])) });
}

#[test]
fn an_older_service_is_explained_and_the_typed_rules_are_neither_lost_nor_typed_over() {
    let mut page = Page::default();
    page.receive(worker::Reply { scope: "defaults".into(), seq: 0, kind: Kind::Drafts,
        result: Ok(Answer::Drafts([("defaults".to_string(),
            worker::drafts::Kept { at_ms: 1, rules: Some("мой текст".into()), project: None, ..Default::default() })].into())) });
    page.take_jobs();
    refused(&mut page);
    let model = page.model();
    assert!(matches!(page.service, Service::Old(_)));
    assert!(model.error.is_empty(), "no protocol words in the error line");
    let banner = model.banner.expect("the service's state is said");
    assert!(banner.title.contains("старее"));
    assert!(model.locked);
    assert_eq!(page.draft().text(Input::Rules), "мой текст", "the kept draft is shown while the service cannot load");
    assert!(page.take_jobs().iter().any(|j| matches!(j.work, Work::Service)), "the install log is read to explain it");
    page.action(A::Caret(Input::Rules, 0)); page.paste("чужое ");
    assert_eq!(page.draft().text(Input::Rules), "мой текст", "a field that cannot be saved is not typed into");
    page.action(A::Save);
    assert!(page.model().error.contains("служба не готова"));
    page.action(A::RestartService(false));
    assert!(page.model().banner.unwrap().actions.iter().any(|(_, a)| *a == A::RestartService(true)), "a restart is confirmed first");
    assert!(!page.restart);
    page.action(A::RestartService(true));
    assert!(page.restart, "the window asks the compositor");
    // The new service answers: the saved text comes, the kept draft goes over it and says so.
    page.take_jobs();
    page.action(A::Retry);
    loaded(&mut page, Scope::Defaults, "сохранённое");
    assert!(page.service.usable());
    assert_eq!(page.draft().text(Input::Rules), "мой текст");
    assert!(page.model().note.contains("Восстановлен"));
    assert!(page.model().unsaved.contains("правила Диспетчера"));
}

#[test]
fn the_two_old_rule_fields_are_one_and_save_as_one() {
    let mut page = Page::default();
    let mut catalog = Catalog::default();
    let settings = Settings { instructions: "Первое".into(), manager_additions: "Второе".into(), ..Default::default() };
    let snapshot = catalog.save(Scope::Defaults, 0, settings, "initial".into(), 1).unwrap();
    page.pending += 1;
    page.receive(worker::Reply { scope: page.key(), seq: page.draft().seq, kind: Kind::LoadRules,
        result: Ok(Answer::Agent(Box::new(Message::DispatcherSettings { snapshot: Box::new(snapshot) }), vec![])) });
    assert_eq!(page.draft().text(Input::Rules), "Первое\n\nВторое");
    assert!(page.model().unsaved.is_empty(), "joining is not a change");
    page.action(A::Caret(Input::Rules, page.draft().text(Input::Rules).len())); page.paste("\nТретье");
    page.action(A::Reason(usize::MAX));
    assert!(page.draft().text(Input::Reason).starts_with("Правила Диспетчера: +1 строка"), "{}", page.draft().text(Input::Reason));
    page.action(A::Reason(0));
    assert_eq!(page.draft().text(Input::Reason), "Уточнение после ошибки: ");
    page.paste("CI");
    page.take_jobs();
    page.action(A::Save);
    assert!(page.take_jobs().iter().any(|job| matches!(&job.work, Work::Agent(Request::DispatcherSettings { command })
        if matches!(command.as_ref(), Command::Save { settings, reason, .. }
            if settings.instructions == "Первое\n\nВторое\nТретье" && settings.manager_additions.is_empty() && reason == "Уточнение после ошибки: CI"))));
}

#[test]
fn a_service_that_does_not_answer_is_down_with_a_retry() {
    let mut page = Page::default();
    page.pending += 1;
    page.receive(worker::Reply { scope: page.key(), seq: 0, kind: Kind::LoadRules, result: Err("Служба Диспетчера недоступна: нет сокета".into()) });
    let banner = page.model().banner.unwrap();
    assert!(banner.title.contains("не ответила") && banner.actions.iter().any(|(_, a)| *a == A::Retry));
    assert!(page.model().locked);
}

#[test]
fn a_refusal_that_comes_as_a_request_error_is_an_older_service_too() {
    let mut page = Page::default();
    page.pending += 1;
    page.receive(worker::Reply { scope: page.key(), seq: 0, kind: Kind::LoadRules,
        result: Err("bad request: unknown variant `dispatcher_settings`, expected one of `list`".into()) });
    assert!(matches!(page.service, Service::Old(_)));
    assert!(!page.model().banner.unwrap().lines.join(" ").contains("unknown variant"));
}

/// The soul `Save` the page asked for, if any.
fn soul_saved(page: &mut Page) -> Option<(nova_agent::soul::Soul, String, String)> {
    page.take_jobs().into_iter().find_map(|job| match job.work {
        Work::Agent(Request::DispatcherSettings { command }) => match *command {
            Command::Save { settings, reason, .. } => Some((settings.soul?, reason, settings.instructions)),
            _ => None,
        },
        _ => None,
    })
}

#[test]
fn the_soul_starts_filled_in_and_a_switch_saves_at_once_without_the_unsaved_rules() {
    use nova_agent::soul::{Humor, Profile};
    let mut page = Page::default(); loaded(&mut page, Scope::Defaults, "saved rules");
    page.action(A::Tab(TAB_SOUL));
    let view = page.model().soul;
    assert!(view.ready && view.on && view.profile == 0 && view.dark && view.feminine, "the playful soul, chosen");
    assert!(page.draft().text(Input::SoulText).contains("игривая"), "its description is in the field");
    page.action(A::Caret(Input::Rules, 0)); page.paste("unsaved ");
    page.take_jobs();
    page.action(A::SoulProfile(2));
    let (soul, reason, rules) = soul_saved(&mut page).expect("saved at once");
    assert_eq!((soul.profile, soul.humor, soul.dark), (Profile::Academic, Humor::Little, false));
    assert!(reason.contains("Настройка души") && reason.contains("Серьёзный академик"), "{reason}");
    assert_eq!(rules, "saved rules", "the unsaved rules stay unsaved");
    assert!(page.draft().text(Input::SoulText).contains("учёный"));
    assert_eq!(page.draft().text(Input::Rules), "unsaved saved rules");
}

#[test]
fn the_description_goes_through_the_save_row_with_a_reason_and_can_go_back() {
    let mut page = Page::default(); loaded(&mut page, Scope::Defaults, "");
    page.action(A::Caret(Input::SoulText, 0)); page.paste("На «ты». ");
    assert!(page.model().unsaved.contains("описание души"), "{}", page.model().unsaved);
    page.action(A::Caret(Input::Reason, 0)); page.paste("хочу на ты");
    page.take_jobs();
    page.action(A::Save);
    let (soul, reason, _) = soul_saved(&mut page).expect("saved with the row");
    assert!(soul.text.as_deref().is_some_and(|t| t.starts_with("На «ты».")) && reason == "хочу на ты");
    page.action(A::SoulTextBack);
    let (soul, _, _) = soul_saved(&mut page).expect("back to the profile's text");
    assert!(soul.text.is_none());
}

#[test]
fn examples_are_added_hidden_and_removed_and_a_page_is_only_http_s() {
    let mut page = Page::default(); loaded(&mut page, Scope::Defaults, "");
    page.action(A::Caret(Input::SoulExample, 0)); page.paste("Понедельник — это пятница наоборот.");
    page.action(A::SoulAdd);
    let (soul, _, _) = soul_saved(&mut page).unwrap();
    assert_eq!(soul.own[0].source, "добавлено вами");
    page.action(A::SoulHide(0));
    let (soul, _, _) = soul_saved(&mut page).unwrap();
    assert_eq!(soul.hidden, vec![nova_agent::soul::pack::of(nova_agent::soul::Profile::Playful).next().unwrap().id.to_string()]);
    page.action(A::SoulSheet(true));
    page.action(A::Caret(Input::SoulLink, 0)); page.paste("http://example.com");
    page.action(A::SoulFetch);
    assert!(page.model().error.contains("https://"));
    page.draft_mut().set(Input::SoulLink, "https://example.com/jokes");
    page.action(A::SoulFetch);
    assert!(page.take_jobs().iter().any(|j| matches!(&j.work, Work::Fetch(u) if u == "https://example.com/jokes")), "fetched off the loop");
    let found = vec![nova_settings::dispatcher::Found { text: "Это не баг, а недокументированная возможность.".into(), ..Default::default() }];
    page.pending += 1;
    page.receive(worker::Reply { scope: page.key(), seq: page.draft().seq, kind: Kind::Found, result: Ok(Answer::Found(found)) });
    page.action(A::SoulPick(0)); page.action(A::SoulTake);
    let (soul, _, _) = soul_saved(&mut page).unwrap();
    assert_eq!(soul.own.last().unwrap().source, "со страницы example.com");
}

#[test]
fn review_clearing_all_rules_is_kept_as_an_unsaved_draft() {
    let mut page = Page::default();
    loaded(&mut page, Scope::Defaults, "saved rules");
    page.take_jobs();
    page.draft_mut().set(Input::Rules, "");
    page.hidden();

    let kept = page.take_jobs().into_iter().find_map(|job| match job.work {
        Work::Keep(scope, Some(draft)) if scope == "defaults" => draft.rules,
        _ => None,
    });
    assert_eq!(kept.as_deref(), Some(""), "closing must keep an intentional deletion of all rules");
}

#[test]
fn review_saving_project_instructions_and_knowledge_uses_successive_revisions() {
    let mut page = project_page();
    page.take_jobs();
    page.draft_mut().set(Input::ProjectInstructions, "new instructions");
    page.action(A::Auto(false));
    page.action(A::Save);

    let mut projects = nova_agent::projects::Catalog {
        projects: vec![page.draft().backend.project.clone().unwrap()],
        ..Default::default()
    };
    let mut saved = Vec::new();
    let mut next = page.take_jobs();
    while !next.is_empty() {
        for job in next {
            let Work::Agent(Request::DispatcherSettings { command }) = job.work else { continue };
            let Command::ProjectSave { expected_revision, edit, reason, .. } = *command else { continue };
            let result = projects.edit_settings("p", expected_revision, edit, &reason, "user", 2).map(|project| {
                saved.push(expected_revision);
                let mut snapshot = Catalog::default().snapshot(&page.scope());
                snapshot.project = Some(nova_agent::dispatcher_settings::project::Snapshot { project, history: None });
                Answer::Agent(Box::new(Message::DispatcherSettings { snapshot: Box::new(snapshot) }), vec![])
            });
            page.receive(worker::Reply { scope: job.scope, seq: job.seq, kind: job.kind, result });
        }
        next = page.take_jobs();
    }
    assert_eq!(saved, [7, 8], "one click should save both edits: {}", page.model().error);
}

fn take_project_save(page: &mut Page) -> Option<(Job, Command)> {
    page.take_jobs().into_iter().find_map(|job| match &job.work {
        Work::Agent(Request::DispatcherSettings { command }) if matches!(command.as_ref(), Command::ProjectSave { .. }) => {
            let command = *command.clone();
            Some((job, command))
        }
        _ => None,
    })
}

fn project_reply(page: &mut Page, job: Job, result: Result<Project, String>) {
    let result = result.map(|project| {
        let mut snapshot = Catalog::default().snapshot(&Scope::Project { id: project.id.clone() });
        snapshot.project = Some(nova_agent::dispatcher_settings::project::Snapshot { project, history: None });
        Answer::Agent(Box::new(Message::DispatcherSettings { snapshot: Box::new(snapshot) }), vec![])
    });
    page.receive(worker::Reply { scope: job.scope, seq: job.seq, kind: job.kind, result });
}

#[test]
fn review_project_save_uses_confirmed_revision_even_if_instructions_normalize_to_a_noop() {
    let mut page = project_page();
    let project = page.draft().backend.project.clone().unwrap();
    page.draft_mut().set(Input::ProjectInstructions, " shared ");
    page.action(A::Auto(false));
    page.action(A::Save);
    let (first, _) = take_project_save(&mut page).unwrap();

    page.action(A::Save);
    assert!(take_project_save(&mut page).is_none(), "a second click must not queue a stale project save");
    assert!(page.project_saving());

    project_reply(&mut page, first, Ok(project));
    let (second, command) = take_project_save(&mut page).unwrap();
    assert!(matches!(command, Command::ProjectSave { expected_revision: 7, .. }));
    assert_eq!(page.draft().text(Input::ProjectInstructions), "shared");

    project_reply(&mut page, second, Err("disk full".into()));
    assert!(!page.project_saving());
    assert!(page.draft().knowledge_dirty());
    assert_eq!(page.draft().text(Input::Reason), "policy");
    assert_eq!(page.model().error, "disk full");
}

#[test]
fn review_project_save_keeps_the_failed_edit_and_reason_after_an_external_write() {
    use nova_agent::dispatcher_settings::project::Edit;
    let mut page = project_page();
    let mut projects = nova_agent::projects::Catalog {
        projects: vec![page.draft().backend.project.clone().unwrap()], ..Default::default()
    };
    page.draft_mut().set(Input::ProjectInstructions, "confirmed");
    page.action(A::Auto(false));
    page.action(A::Save);
    let (first, Command::ProjectSave { expected_revision, edit, reason, .. }) = take_project_save(&mut page).unwrap()
        else { panic!("expected instructions save") };
    let result = projects.edit_settings("p", expected_revision, edit, &reason, "user", 2);
    project_reply(&mut page, first, result);

    let external = projects.edit_settings("p", 8, Edit::Instructions { text: "external".into() }, "other", "other", 3).unwrap();
    let (second, Command::ProjectSave { expected_revision, edit, reason, .. }) = take_project_save(&mut page).unwrap()
        else { panic!("expected knowledge save") };
    let result = projects.edit_settings("p", expected_revision, edit, &reason, "user", 4);
    assert!(result.is_err());
    project_reply(&mut page, second, result);

    assert!(!page.draft().instructions_dirty());
    assert!(page.draft().knowledge_dirty());
    assert_eq!(page.draft().text(Input::Reason), "policy");
    assert!(page.model().error.contains("Проект уже изменён"));
    assert_eq!(projects.get("p").unwrap(), &external);
    page.refresh();
    let reload = page.take_jobs().into_iter().find(|job| matches!(job.kind, Kind::LoadProject)).unwrap();
    project_reply(&mut page, reload, Ok(external));
    assert_eq!(page.draft().text(Input::ProjectInstructions), "external");
    assert!(!page.draft().instructions_dirty());
    assert!(page.draft().knowledge_dirty());
}

#[test]
fn review_project_save_does_not_send_knowledge_after_refused_instructions() {
    let mut page = project_page();
    page.draft_mut().set(Input::ProjectInstructions, "changed");
    page.action(A::Auto(false));
    page.action(A::Save);
    let (first, _) = take_project_save(&mut page).unwrap();
    page.receive(worker::Reply { scope: first.scope, seq: first.seq, kind: first.kind,
        result: Ok(Answer::Agent(Box::new(Message::Error { message: "refused".into() }), vec![])) });

    assert!(!page.project_saving());
    assert!(take_project_save(&mut page).is_none());
    assert!(page.draft().instructions_dirty() && page.draft().knowledge_dirty());
    assert_eq!(page.draft().text(Input::Reason), "policy");
    assert_eq!(page.model().error, "refused");
}

#[test]
fn review_empty_rules_draft_round_trips_through_disk_and_loading() {
    let dir = std::env::temp_dir().join(format!("nova-empty-rules-{}", std::process::id()));
    let file = dir.join("drafts.json");
    let draft = worker::drafts::Kept { at_ms: 1, rules: Some(String::new()), project: None, ..Default::default() };
    worker::drafts::keep(&file, "defaults", Some(draft)).unwrap();

    let kept = worker::drafts::read(&file).unwrap();
    std::fs::remove_dir_all(dir).unwrap();
    let mut reopened = Page::default();
    reopened.receive(worker::Reply { scope: reopened.key(), seq: 0, kind: Kind::Drafts,
        result: Ok(Answer::Drafts(kept)) });
    reopened.hidden();
    assert!(reopened.take_jobs().into_iter().all(|job| !matches!(job.work, Work::Keep(_, None))));
    loaded(&mut reopened, Scope::Defaults, "previous rules");
    assert_eq!(reopened.draft().text(Input::Rules), "");
    assert!(reopened.draft().rules_dirty());
}

#[test]
fn review_project_save_keeps_confirmed_scope_and_payload_after_more_edits() {
    use nova_agent::dispatcher_settings::project::Edit;
    let mut page = project_page();
    let mut project = page.draft().backend.project.clone().unwrap();
    page.draft_mut().set(Input::ProjectInstructions, "confirmed");
    page.action(A::Auto(false));
    page.action(A::Save);
    let (first, _) = take_project_save(&mut page).unwrap();
    page.draft_mut().set(Input::KnowledgePath, "newly typed");
    page.action(A::AddKnowledge);
    page.action(A::Scope(0));

    project.instructions = "confirmed".into();
    project.revision = 8;
    project_reply(&mut page, first, Ok(project.clone()));
    let (second, command) = take_project_save(&mut page).unwrap();
    assert_eq!(second.scope, "project:p");
    assert!(matches!(command, Command::ProjectSave {
        expected_revision: 8, edit: Edit::Knowledge { auto: false, paths }, ..
    } if paths.is_empty()));

    project.revision = 9;
    project.knowledge_auto = Some(false);
    project_reply(&mut page, second, Ok(project));
    assert!(!page.project_saving());
    assert_eq!(page.key(), "defaults");
    assert_eq!(page.drafts["project:p"].paths, ["newly typed"]);
    assert!(page.drafts["project:p"].knowledge_dirty());
}

/// The project saves among `jobs`, each as the service gets it.
fn project_saves(jobs: Vec<Job>) -> Vec<(u64, nova_agent::dispatcher_settings::project::Edit, String)> {
    jobs.into_iter().filter_map(|job| match job.work {
        Work::Agent(Request::DispatcherSettings { command }) => match *command {
            Command::ProjectSave { expected_revision, edit, reason, .. } => Some((expected_revision, edit, reason)),
            _ => None,
        },
        _ => None,
    }).collect()
}

/// The service's answer to a project save: its project as `catalog` holds it now.
fn project_ack(page: &mut Page, kind: Kind, project: Project) {
    let mut snapshot = Catalog::default().snapshot(&page.scope());
    snapshot.project = Some(nova_agent::dispatcher_settings::project::Snapshot { project, history: None });
    page.pending += 1;
    page.receive(worker::Reply { scope: page.key(), seq: page.draft().seq, kind,
        result: Ok(Answer::Agent(Box::new(Message::DispatcherSettings { snapshot: Box::new(snapshot) }), vec![])) });
}

// #1719: one «Сохранить» with the project's instructions and its knowledge changed met a revision conflict of its own making.
#[test]
fn one_save_of_project_instructions_and_knowledge_writes_both_without_a_conflict() {
    let mut page = project_page();
    let mut catalog = nova_agent::projects::Catalog::default();
    catalog.projects.push(page.draft().backend.project.clone().unwrap());
    page.action(A::Auto(false));
    page.draft_mut().set(Input::ProjectInstructions, "new instructions");
    page.action(A::Save);
    for _ in 0..2 {
        let saves = project_saves(page.take_jobs());
        assert_eq!(saves.len(), 1, "one project save at a time: {saves:?}");
        let (expected, edit, reason) = saves.into_iter().next().unwrap();
        assert_eq!(reason, "policy", "the reason goes with every part");
        let kind = match edit { nova_agent::dispatcher_settings::project::Edit::Instructions { .. } => Kind::SaveProject, _ => Kind::SaveKnowledge };
        let project = catalog.edit_settings("p", expected, edit, &reason, "user", 1).expect("no conflict of its own making");
        project_ack(&mut page, kind, project);
    }
    let kept = catalog.get("p").unwrap();
    assert_eq!((kept.instructions.as_str(), kept.knowledge_auto, kept.revision), ("new instructions", Some(false), 9));
    assert!(project_saves(page.take_jobs()).is_empty(), "nothing more to save");
    assert_eq!((page.draft().changes().len(), page.model().error.as_str()), (0, ""));
}

/// The project «p» as the service answers it now.
fn project_now(revision: u64, instructions: &str) -> Project {
    Project { id: "p".into(), revision, instructions: instructions.into(), knowledge_auto: Some(true), ..Default::default() }
}

// #1720: a draft kept when the window closed was saved over the Dispatcher's later lesson, silently.
#[test]
fn a_restored_draft_over_a_newer_text_is_a_conflict_shown_with_both_texts() {
    let mut page = Page::default();
    page.scopes.push((Scope::Project { id: "p".into() }, "Project".into()));
    page.scope = 2; page.ensure();
    let kept = worker::drafts::Kept { at_ms: 1, project: Some("old draft".into()), project_base: Some("shared".into()), ..Default::default() };
    page.receive(worker::Reply { scope: page.key(), seq: 0, kind: Kind::Drafts, result: Ok(Answer::Drafts([(page.key(), kept)].into())) });
    loaded(&mut page, Scope::Project { id: "p".into() }, "role");
    project_ack(&mut page, Kind::LoadProject, project_now(9, "lesson"));
    assert_eq!(page.draft().text(Input::ProjectInstructions), "old draft", "the kept text is restored");
    page.take_jobs();
    page.draft_mut().set(Input::Reason, "policy");
    page.action(A::Save);
    assert!(project_saves(page.take_jobs()).is_empty(), "nothing written over the lesson unseen");
    assert!(page.model().error.contains("изменились"), "{}", page.model().error);
    assert_eq!(page.draft().panel.1, ["lesson"], "the saved text is shown beside the user's");
    assert_eq!(page.draft().text(Input::ProjectInstructions), "old draft", "the user's text stays");
    page.action(A::Save);
    let saves = project_saves(page.take_jobs());
    assert!(matches!(saves.as_slice(), [(9, nova_agent::dispatcher_settings::project::Edit::Instructions { text }, _)] if text == "old draft"),
        "a second «Сохранить» writes it over, knowingly: {saves:?}");
}

#[test]
fn a_draft_over_the_text_it_started_from_saves_at_once_and_is_kept_with_its_start() {
    let mut page = project_page();
    page.draft_mut().bases.project = Some("shared".into());
    page.draft_mut().set(Input::ProjectInstructions, "mine");
    page.keep();
    let kept = page.take_jobs().into_iter().find_map(|job| match job.work { Work::Keep(_, kept) => kept, _ => None }).unwrap();
    assert_eq!((kept.project.as_deref(), kept.project_base.as_deref()), (Some("mine"), Some("shared")));
    page.action(A::Save);
    assert_eq!(project_saves(page.take_jobs()).len(), 1);
}

#[test]
fn a_lesson_written_while_the_user_edits_is_not_saved_over_unseen() {
    let mut page = project_page();
    project_ack(&mut page, Kind::LoadProject, project_now(7, "shared"));
    page.draft_mut().set(Input::ProjectInstructions, "mine");
    project_ack(&mut page, Kind::LoadProject, project_now(8, "lesson"));
    page.action(A::Save);
    assert!(project_saves(page.take_jobs()).is_empty() && page.model().error.contains("изменились"));
}

/// Ревью-2: what the worker answers for every «Знания» facts job asked so far (each path a row).
fn answer_facts(page: &mut Page) {
    for job in page.take_jobs() {
        if let Work::Facts(_, paths) = job.work {
            let rows = paths.iter().map(|p| nova_settings::dispatcher::PathRow { path: p.clone(), detail: String::new(), found: true }).collect();
            page.pending += 1;
            page.receive(worker::Reply { scope: job.scope, seq: job.seq, kind: Kind::Facts, result: Ok(Answer::Facts(paths, rows)) });
        }
    }
}

fn shown_knowledge(page: &Page) -> Vec<String> {
    page.model().knowledge.iter().map(|r| r.path.clone()).collect()
}

/// Ревью-2: путь, добавленный в «Знания» кнопкой «Добавить», появляется в списке.
#[test]
fn review2_an_added_knowledge_path_is_shown_in_the_list() {
    let mut page = project_page();
    page.action(A::Auto(false));
    answer_facts(&mut page);
    page.draft_mut().set(Input::KnowledgePath, "docs/RULES.md");
    page.action(A::AddKnowledge);
    answer_facts(&mut page);
    assert_eq!(page.draft().paths, ["docs/RULES.md"], "the draft has it");
    assert_eq!(shown_knowledge(&page), ["docs/RULES.md"], "the list shows what «Добавить» added");
}

/// Ревью-2: после «Отменить правки» «Убрать» на строке убирает тот путь, что в ней показан.
#[test]
fn review2_remove_after_discard_removes_the_row_it_is_pressed_on() {
    let mut page = project_page();
    let paths: Vec<String> = ["a.md", "b.md", "c.md"].map(String::from).to_vec();
    if let Some(p) = page.draft_mut().backend.project.as_mut() { p.knowledge = paths.clone(); p.knowledge_auto = Some(false); }
    page.action(A::Discard);
    page.action(A::Auto(false));
    answer_facts(&mut page);
    assert_eq!(shown_knowledge(&page), paths);
    page.action(A::RemoveKnowledge(1));
    answer_facts(&mut page);
    assert_eq!(shown_knowledge(&page), ["a.md", "c.md"]);
    page.action(A::Discard);
    answer_facts(&mut page);
    let shown = shown_knowledge(&page);
    assert_eq!(page.draft().paths, paths, "«Отменить правки» brings b.md back");
    // The user presses «Убрать» on the second row they see.
    let pressed = shown[1].clone();
    page.action(A::RemoveKnowledge(1));
    answer_facts(&mut page);
    assert!(!page.draft().paths.contains(&pressed), "«Убрать» on «{pressed}» (shown {shown:?}) left paths {:?}", page.draft().paths);
}

/// Ревью-2: «Общие правила всех проектов (N знаков)» — N в знаках, а не в байтах UTF-8.
#[test]
fn review2_inherited_rules_are_counted_in_characters() {
    let mut page = Page::default();
    page.scopes.push((Scope::Project { id: "p".into() }, "Project".into()));
    page.scope = 2; page.ensure();
    let mut catalog = Catalog::default();
    catalog.save(Scope::Defaults, 0, Settings { instructions: "Правило".into(), ..Default::default() }, "общие".into(), 1).unwrap();
    let scope = Scope::Project { id: "p".into() };
    let snapshot = catalog.save(scope, 0, Settings { instructions: "role".into(), inherit_defaults: true, ..Default::default() }, "свои".into(), 2).unwrap();
    page.pending += 1;
    page.receive(worker::Reply { scope: page.key(), seq: page.draft().seq, kind: Kind::LoadRules,
        result: Ok(Answer::Agent(Box::new(Message::DispatcherSettings { snapshot: Box::new(snapshot) }), vec![])) });
    assert_eq!(page.model().inherited, "Правило".chars().count(), "«Правило» is 7 знаков");
}
