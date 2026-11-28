// SPDX-License-Identifier: FSL-1.1-ALv2
// Copyright (c) 2026 Sergey Nemesh <snemesh@gmail.com>
use super::super::stand_in::Service;
use super::super::tests::{click_on, draw, window, window_on, SIZE};
use nova_agent::wire::Request;
use super::super::Launch;
use crate::ui::{BrainAction, ProjectAction};
use nova_app::{App, Button, Cx, Event, KeyEvent};
use nova_brain::project::roles::{Slot, Value};
use nova_brain::project::{Available, Popup, Project, Role};
use nova_brain::{Provider, SessionInfo};
use nova_app::prints::Frames;
use std::sync::Arc;

fn page(name: &str) -> (super::BrainWindow, Frames) {
    loaders(window(name, &Launch::default()))
}

/// The page's agents and models from memory, not the machine's CLIs.
fn loaders((mut w, f): (super::BrainWindow, Frames)) -> (super::BrainWindow, Frames) {
    w.app.projects.set_loader(Arc::new(|| [Provider::CLAUDE, Provider::CODEX].map(|p| Available { provider: p, label: p.label(), account: String::new(), subscription: None, own_name: String::new() }).to_vec()));
    w.app.menu.set_loader(Arc::new(|p| vec![nova_brain::models::Model { id: format!("{}-big", p.program()), label: "Большая".into(), ..Default::default() }]));
    (w, f)
}

fn type_text(w: &mut super::BrainWindow, text: &str) {
    for c in text.chars() {
        w.event(&mut Cx::default(), Event::Key(KeyEvent { key: nova_app::Key::Char(c), mods: Default::default(), text: None, repeat: false }));
    }
}

#[test]
fn the_sidebar_opens_a_new_project_and_its_fields_take_the_keys() {
    let (mut w, mut f) = page("pj-new");
    draw(&mut w, &f);
    click_on(&mut w, &BrainAction::Project(ProjectAction::New));
    assert!(w.app.projects.open && w.app.projects.form.as_ref().is_some_and(|f| f.is_new()));
    draw(&mut w, &f);
    type_text(&mut w, "Магазин");
    assert_eq!(w.app.projects.form.as_ref().unwrap().name.text(), "Магазин", "the name has the keys first");
    w.event(&mut Cx::default(), Event::Key(KeyEvent { key: nova_app::Key::Tab, mods: Default::default(), text: None, repeat: false }));
    type_text(&mut w, "Пиши тесты");
    w.event(&mut Cx::default(), Event::Paste("\nи доки".into()));
    assert_eq!(w.app.projects.form.as_ref().unwrap().instructions.text(), "Пиши тесты\nи доки");
    let prims = draw(&mut w, &f);
    let texts: Vec<&str> = prims.iter().filter_map(|p| if let nova_app::Prim::Text { text, .. } = p { Some(text.as_str()) } else { None }).collect();
    assert!(texts.contains(&"Новый проект") && texts.contains(&"и доки") && texts.contains(&"Добавить папку…"), "{texts:?}");
    assert!(!w.hits.iter().any(|h| matches!(h.action, BrainAction::Composer)), "the page is in place of the chat");
    click_on(&mut w, &BrainAction::Project(ProjectAction::Save));
    assert!(w.app.projects.status.as_deref().unwrap().contains("папку"), "a folder first");
    // The list asked for when the page opened fails after that (no service
    // here): the form's own word stays (#990).
    f.quiet(&mut w);
    assert!(w.app.projects.status.as_deref().unwrap().contains("папку"), "a folder first, still: {:?}", w.app.projects.status);
}

/// #990: the list asked for when the page opened fails after a save
/// said what the form is missing: the form's own word stays.
#[test]
fn a_list_that_fails_late_leaves_the_forms_word() {
    let service = Service::holding("pj-late", |r| matches!(r, Request::Projects), |_| None);
    let (mut w, mut f) = loaders(window_on("pj-late", &Launch::default(), SIZE, service.socket()));
    draw(&mut w, &f);
    click_on(&mut w, &BrainAction::Project(ProjectAction::New));
    type_text(&mut w, "Магазин");
    draw(&mut w, &f);
    click_on(&mut w, &BrainAction::Project(ProjectAction::Save));
    assert!(w.app.projects.status.as_deref().is_some_and(|s| s.contains("папку")), "a folder first: {:?}", w.app.projects.status);
    assert!(w.app.projects.listing, "the list is still on its way");
    service.answer();
    f.quiet(&mut w);
    assert!(!w.app.projects.listing, "the list's answer is in");
    assert!(w.app.projects.status.as_deref().is_some_and(|s| s.contains("папку")), "a folder first, still: {:?}", w.app.projects.status);
}

#[test]
fn a_roles_menus_pick_its_agent_model_and_effort() {
    let (mut w, mut f) = page("pj-roles");
    w.app.new_project(Some("/srv/web"));
    f.quiet(&mut w);
    assert!(w.app.projects.agents.is_some(), "the agents are read");
    // The roles are at the page's end: scrolled to.
    w.app.projects.scroll = 10_000.0;
    draw(&mut w, &f);
    click_on(&mut w, &BrainAction::Project(ProjectAction::Open(Role::Tasks, Slot::Agent)));
    assert_eq!(w.app.projects.popup, Some(Popup::Role(Role::Tasks, Slot::Agent)));
    draw(&mut w, &f);
    click_on(&mut w, &BrainAction::Project(ProjectAction::Pick(Role::Tasks, Value::Agent(Some(Provider::CODEX)))));
    assert!(w.app.projects.popup.is_none());
    draw(&mut w, &f);
    click_on(&mut w, &BrainAction::Project(ProjectAction::Open(Role::Tasks, Slot::Model)));
    f.quiet(&mut w);
    assert!(w.app.role_models().models(Provider::CODEX).is_some(), "the models are read");
    draw(&mut w, &f);
    click_on(&mut w, &BrainAction::Project(ProjectAction::Pick(Role::Tasks, Value::Model(Some("codex-big".into())))));
    draw(&mut w, &f);
    click_on(&mut w, &BrainAction::Project(ProjectAction::Open(Role::Tasks, Slot::Effort)));
    draw(&mut w, &f);
    click_on(&mut w, &BrainAction::Project(ProjectAction::Pick(Role::Tasks, Value::Effort(Some("high".into())))));
    let tasks = w.app.projects.form.as_ref().unwrap().roles.tasks.clone().unwrap();
    assert_eq!((tasks.provider, tasks.model.as_deref(), tasks.effort.as_deref()), (Provider::CODEX, Some("codex-big"), Some("high")));
    // Every control of the page has a name: the roles at its end…
    let prims = draw(&mut w, &f);
    let nodes = w.access(&prims);
    let find = |nodes: &[nova_app::access::Node], label: &str| nodes.iter().find(|n| n.label == label).cloned().unwrap_or_else(|| panic!("{label} in {:#?}", nodes.iter().map(|n| &n.label).collect::<Vec<_>>()));
    assert_eq!(find(&nodes, "Задачи: агент").value.as_deref(), Some("Codex"));
    assert_eq!(find(&nodes, "Задачи: модель").value.as_deref(), Some("Большая"));
    assert_eq!(find(&nodes, "Диспетчер: агент").value.as_deref(), Some("Как в Настройках"), "two subscriptions: the user picks");
    // …and the fields at its top.
    w.app.projects.scroll = 0.0;
    let prims = draw(&mut w, &f);
    let nodes = w.access(&prims);
    assert_eq!(find(&nodes, "Имя проекта").role, nova_app::access::Role::TextField);
    for label in ["Инструкции", "Сохранить", "Отмена", "Добавить папку", "Убрать папку /srv/web"] {
        find(&nodes, label);
    }
    let name = find(&nodes, "Имя проекта");
    assert!(w.access_act(&mut Cx::default(), &name, &nova_app::access::Act::SetValue("Веб".into())));
    assert_eq!(w.app.projects.form.as_ref().unwrap().name.text(), "Веб");
    // Esc closes the page.
    w.event(&mut Cx::default(), Event::Key(KeyEvent { key: nova_app::Key::Escape, mods: Default::default(), text: None, repeat: false }));
    assert!(!w.app.projects.open);
}

#[test]
fn a_projects_head_and_dispatcher_open_its_menu() {
    let (mut w, f) = page("pj-menu");
    let p = Project { id: "p1".into(), name: "Магазин".into(), folders: vec!["/srv/shop".into()], ..Project::default() };
    w.app.projects.list = vec![p.clone()];
    let grouping = nova_brain::tree::ByProjects::new("/home/u", nova_brain::tree::Known::default());
    grouping.known().set(vec![p]);
    w.app.grouping = Box::new(grouping);
    let d: SessionInfo = serde_json::from_value(serde_json::json!({ "id": 4, "provider": "claude", "cwd": "/srv/shop", "state": "idle", "role": "dispatcher", "project": "p1" })).unwrap();
    w.app.sessions = vec![d];
    draw(&mut w, &f);
    // «⋯» on the head.
    click_on(&mut w, &BrainAction::Project(ProjectAction::Menu("p1".into())));
    assert!(matches!(&w.app.projects.popup, Some(Popup::Project { id, .. }) if id == "p1"));
    draw(&mut w, &f);
    let Some(Popup::Project { at, .. }) = w.app.projects.popup else { panic!() };
    click_on(&mut w, &BrainAction::Tidy(crate::ui::tidy::TidyAct::Finished("p1".into())));
    assert_eq!(w.app.projects.popup, Some(Popup::Tidy { project: "p1".into(), at }));
    draw(&mut w, &f);
    let report = w.hits.iter().rev().find(|h| h.action == BrainAction::Project(ProjectAction::Popup)).unwrap().rect;
    assert_eq!((report.x, report.y), at, "report touches the original project trigger");
    click_on(&mut w, &BrainAction::Project(ProjectAction::ClosePopup));
    draw(&mut w, &f);
    click_on(&mut w, &BrainAction::Project(ProjectAction::Menu("p1".into())));
    draw(&mut w, &f);
    click_on(&mut w, &BrainAction::Project(ProjectAction::NewChat("p1".into())));
    assert_eq!((w.app.new_chat.cwd.as_str(), w.app.new_project.as_deref()), ("/srv/shop", Some("p1")), "a new chat in the project");
    // A right click on the dispatcher's row.
    draw(&mut w, &f);
    let row = w.hits.iter().find(|h| h.action == BrainAction::Select(4)).unwrap().rect;
    let mut cx = Cx::default();
    w.event(&mut cx, Event::Press { pos: (row.x + 20.0, row.y + 10.0), button: Button::Right, clicks: 1, mods: Default::default() });
    assert!(matches!(&w.app.projects.popup, Some(Popup::Project { id, .. }) if id == "p1") && cx.redraws());
    draw(&mut w, &f);
    click_on(&mut w, &BrainAction::Project(ProjectAction::Edit("p1".into())));
    assert!(w.app.projects.open && w.app.projects.popup.is_none());
    // Any key over the chat closes a project's menu.
    w.app.projects.close();
    w.app.projects.popup = Some(Popup::Project { id: "p1".into(), at: (0.0, 0.0) });
    type_text(&mut w, "x");
    assert!(w.app.projects.popup.is_none() && w.app.composer.draft.text() == "x");
}

#[test]
fn a_folders_group_has_a_new_task_and_a_dispatcher() {
    use crate::ui::sidebar::arrange::GroupAction;
    // The service refuses the folder's project when the test says: «saving» is looked at before that.
    let service = Service::holding("pj-folder", |r| matches!(r, Request::SaveProject { .. }), |_| None);
    let (mut w, mut f) = loaders(window_on("pj-folder", &Launch::default(), SIZE, service.socket()));
    w.app.grouping = Box::new(nova_brain::tree::ByProjects::new("/home/u", nova_brain::tree::Known::default()));
    let chat = serde_json::json!({ "id": 7, "provider": "claude", "cwd": "/home/u/projects/site", "state": "idle" });
    let chat: SessionInfo = serde_json::from_value(chat).unwrap();
    w.app.sessions = vec![chat];
    draw(&mut w, &f);
    let plus = BrainAction::Group(GroupAction::NewTask(crate::ui::sidebar::titled(&w.app, "site")));
    assert!(w.hits.iter().any(|h| h.action == plus), "its head has «+»");
    let act = BrainAction::Group(GroupAction::Menu(crate::ui::sidebar::titled(&w.app, "site")));
    click_on(&mut w, &act);
    let prims = draw(&mut w, &f);
    let texts: Vec<&str> = prims.iter().filter_map(|p| if let nova_app::Prim::Text { text, .. } = p { Some(text.as_str()) } else { None }).collect();
    assert!(texts.contains(&"Новая задача в проекте") && texts.contains(&"Диспетчер проекта") && texts.contains(&"В архив"), "{texts:?}");
    let nodes = w.access(&prims);
    assert!(nodes.iter().any(|n| n.label == "Диспетчер проекта «site»"), "named for a person");
    let act = BrainAction::Group(GroupAction::Dispatcher(crate::ui::sidebar::titled(&w.app, "site")));
    click_on(&mut w, &act);
    assert!(w.app.projects.busy && w.app.projects.form.is_none(), "the folder is being saved as a project: {:?}", w.app.projects.status);
    // Refused: the page opens on the folder, to save it there.
    service.answer();
    f.quiet(&mut w);
    let said = (&w.app.projects.status, w.app.projects.form.as_ref().map(|f| f.folders.clone()));
    assert!(w.app.projects.form.as_ref().is_some_and(|f| f.folders == ["/home/u/projects/site"]), "the page on the folder: {said:?}");
}

#[test]
fn a_projects_menu_has_its_status_which_shows_its_dispatcher() {
    let (mut w, f) = page("pj-status");
    let p = Project { id: "p1".into(), name: "Магазин".into(), folders: vec!["/srv/shop".into()], ..Project::default() };
    w.app.projects.list = vec![p.clone()];
    let grouping = nova_brain::tree::ByProjects::new("/home/u", nova_brain::tree::Known::default());
    grouping.known().set(vec![p]);
    w.app.grouping = Box::new(grouping);
    let d = serde_json::json!({ "id": 4, "provider": "claude", "cwd": "/srv/shop", "state": "idle", "role": "dispatcher", "project": "p1" });
    let d: SessionInfo = serde_json::from_value(d).unwrap();
    w.app.sessions = vec![d];
    draw(&mut w, &f);
    click_on(&mut w, &BrainAction::Project(ProjectAction::Menu("p1".into())));
    let prims = draw(&mut w, &f);
    let texts: Vec<&str> = prims.iter().filter_map(|p| if let nova_app::Prim::Text { text, .. } = p { Some(text.as_str()) } else { None }).collect();
    let at = |t: &str| texts.iter().position(|x| *x == t).unwrap_or_else(|| panic!("{t}: {texts:?}"));
    assert!(at("Диспетчер проекта") < at("Статус проекта") && at("Статус проекта") < at("Изменить проект…"), "after the dispatcher: {texts:?}");
    let nodes = w.access(&prims);
    assert!(nodes.iter().any(|n| n.label == "Статус проекта" && n.role == nova_app::access::Role::MenuItem), "a menu item for a person");
    click_on(&mut w, &BrainAction::Project(ProjectAction::Status("p1".into())));
    assert_eq!(w.app.current, Some(4), "its dispatcher is shown");
    assert!(w.app.projects.popup.is_none(), "the menu closes");
}
