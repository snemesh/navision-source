// SPDX-License-Identifier: FSL-1.1-ALv2
// Copyright (c) 2026 Sergey Nemesh <snemesh@gmail.com>
use super::*;
use crate::{Autonomy, NewChat, Provider};
use nova_agent::{
    projects::AgentChoice,
    wire::{Message, Request},
};
use std::{
    io::{BufRead, BufReader, Write},
    os::unix::net::UnixListener,
    path::PathBuf,
    sync::Mutex,
    time::{Duration, Instant},
};

fn agent(p: Provider) -> Available {
    Available { provider: p, label: p.label(), account: String::new(), subscription: None, own_name: String::new() }
}

fn app(socket: PathBuf) -> BrainApp {
    let chat = NewChat { provider: Provider::CLAUDE, model: None, autonomy: Autonomy::Ask, cwd: "/".into(), profile: None };
    let mut a = BrainApp::new(socket, chat, Arc::new(|| {}));
    a.menu.set_loader(Arc::new(|_| Vec::new()));
    a
}

/// Pump `a` until `done` holds (or a few seconds pass).
fn until(a: &mut BrainApp, done: impl Fn(&BrainApp) -> bool) {
    let end = Instant::now() + Duration::from_secs(5);
    while !done(a) && Instant::now() < end {
        a.pump();
        std::thread::sleep(Duration::from_millis(2));
    }
}

/// A service that keeps projects and writes down every request.
fn service(name: &str) -> (PathBuf, Arc<Mutex<Vec<Request>>>) {
    let dir = std::env::temp_dir().join(format!("nova-brain-project-{name}-{}", std::process::id()));
    let _ = std::fs::remove_dir_all(&dir);
    std::fs::create_dir_all(&dir).unwrap();
    let socket = dir.join("agent.sock");
    let listener = UnixListener::bind(&socket).unwrap();
    let asked = Arc::new(Mutex::new(Vec::new()));
    let log = asked.clone();
    let kept = Arc::new(Mutex::new(Vec::<Project>::new()));
    std::thread::spawn(move || {
        for stream in listener.incoming() {
            let Ok(stream) = stream else { return };
            let (log, kept) = (log.clone(), kept.clone());
            std::thread::spawn(move || {
                let mut out = stream.try_clone().unwrap();
                for line in BufReader::new(stream).lines().map_while(Result::ok) {
                    let req: Request = serde_json::from_str(&line).unwrap();
                    log.lock().unwrap().push(req.clone());
                    let reply = match req {
                        Request::Projects => Message::Projects { projects: kept.lock().unwrap().clone() },
                        Request::SaveProject { project } if project.folders.iter().any(|f| f.contains("missing")) => Message::Error { message: format!("{} is not a folder", project.folders[0]) },
                        Request::SaveProject { mut project } => {
                            let mut kept = kept.lock().unwrap();
                            if project.id.is_empty() {
                                project.id = format!("p{}", kept.len() + 1);
                                kept.push((*project).clone());
                            } else if let Some(p) = kept.iter_mut().find(|p| p.id == project.id) {
                                *p = (*project).clone();
                            }
                            Message::Project { project }
                        }
                        Request::DeleteProject { id } => {
                            kept.lock().unwrap().retain(|p| p.id != id);
                            Message::Ok
                        }
                        Request::List => Message::Sessions { sessions: vec![], limits: vec![] },
                        Request::Create { .. } | Request::CreateOn(_) => Message::Created { id: 5 },
                        Request::Dispatcher { project: Some(p), .. } if p == "alpha" => Message::Created { id: 10 },
                        Request::Dispatcher { project: Some(p), .. } if p == "beta" => Message::Created { id: 20 },
                        Request::Dispatcher { project: Some(p), .. } if p == "missing" => Message::Error { message: "missing project".into() },
                        Request::Dispatcher { .. } => Message::Created { id: 7 },
                        Request::Attach { id, .. } => {
                            let info = serde_json::from_value(serde_json::json!({ "id": id, "provider": "claude", "cwd": "/", "state": "idle" })).unwrap();
                            Message::Attached { info: Box::new(info), last_seq: 0, pending: vec![] }
                        }
                        _ => Message::Ok,
                    };
                    if writeln!(out, "{}", serde_json::to_string(&reply).unwrap()).is_err() {
                        return;
                    }
                }
            });
        }
    });
    (socket, asked)
}

#[test]
fn a_project_is_made_edited_and_deleted_through_the_service() {
    let (socket, asked) = service("cycle");
    let mut a = app(socket);
    a.projects.set_loader(Arc::new(|| vec![agent(Provider::CODEX)]));
    a.new_project(Some("/srv/shop/"));
    until(&mut a, |a| a.projects.agents.is_some() && a.projects.loaded);
    let idle = |a: &BrainApp| !a.projects.open && !a.projects.busy && !a.projects.listing;
    let form = a.projects.form.as_ref().unwrap();
    assert!(form.roles.tasks.is_none(), "a new project inherits Settings even with one signed-in subscription");
    a.save_project();
    assert!(a.projects.status.as_deref().unwrap().contains("имя"), "a name first");
    a.projects.form.as_mut().unwrap().paste("Магазин");
    a.save_project();
    until(&mut a, idle);
    assert_eq!(a.projects.list.iter().map(|p| (p.id.as_str(), p.name.as_str())).collect::<Vec<_>>(), [("p1", "Магазин")]);
    assert_eq!(a.known_project("p1").map(|p| p.folders), Some(vec!["/srv/shop".to_string()]), "the sidebar knows it");
    // Edit: the agent of the tasks changes.
    a.edit_project("p1");
    until(&mut a, |a| a.projects.form.is_some());
    assert_eq!(a.projects.status, None, "«Читаю проект…» goes once it is read");
    a.pick_role(Role::Tasks, Value::Agent(Some(Provider::CLAUDE)));
    a.save_project();
    until(&mut a, idle);
    assert_eq!(a.projects.list[0].roles.tasks, Some(AgentChoice::new(Provider::CLAUDE)));
    // Delete asks first.
    a.edit_project("p1");
    until(&mut a, |a| a.projects.form.is_some());
    a.delete_project();
    assert!(a.projects.confirm && a.projects.open);
    a.delete_project();
    until(&mut a, idle);
    assert!(a.projects.list.is_empty() && a.known_project("p1").is_none());
    let saves = asked.lock().unwrap().iter().filter(|r| matches!(r, Request::SaveProject { .. })).count();
    assert_eq!(saves, 2);
}

#[test]
fn the_services_error_stays_on_the_page_with_the_form() {
    let (socket, _) = service("error");
    let mut a = app(socket);
    a.projects.set_loader(Arc::new(Vec::new));
    a.new_project(Some("/srv/missing"));
    a.projects.form.as_mut().unwrap().paste("Икс");
    a.save_project();
    until(&mut a, |a| !a.projects.busy);
    assert!(a.projects.open && a.projects.form.is_some());
    assert_eq!(a.projects.status.as_deref(), Some("Проект не сохранён: /srv/missing is not a folder"));
    assert!(said("x", "unknown variant `projects`").contains("перезапустите"), "an older service");
}

#[test]
fn a_chat_started_in_a_project_joins_it_before_its_first_message() {
    let (socket, asked) = service("join");
    let mut a = app(socket);
    let mut p = Project { id: "p7".into(), name: "Веб".into(), folders: vec!["/srv/web".into()], ..Project::default() };
    p.roles.tasks = Some(AgentChoice { model: Some("gpt-6".into()), effort: Some("high".into()), ..AgentChoice::new(Provider::CODEX) });
    a.projects.known.set(vec![p]);
    a.new_chat_in("p7");
    assert_eq!((a.new_chat.cwd.as_str(), a.new_chat.provider, a.new_chat.model.as_deref(), a.menu.new_effort.as_deref()), ("/srv/web", Provider::CODEX, Some("gpt-6"), Some("high")), "the tasks' agent, in the main folder");
    a.say("привет");
    until(&mut a, |_| asked.lock().unwrap().iter().any(|r| matches!(r, Request::Say { .. })));
    let order: Vec<&'static str> = asked
        .lock()
        .unwrap()
        .iter()
        .filter_map(|r| match r {
            Request::CreateOn(nova_agent::wire::ChatOn { project: Some(p), inherit_tasks: false, .. }) if p == "p7" => Some("create"),
            Request::JoinProject { id: 5, project } if project == "p7" => Some("join"),
            Request::Say { .. } => Some("say"),
            _ => None,
        })
        .collect();
    assert_eq!(order, ["create", "say"], "the project is attached in CreateOn");
    until(&mut a, |a| a.current == Some(5));
    assert_eq!(a.new_project, None, "the next chat is outside");
    a.start_new(None);
    assert_eq!((a.new_chat.provider, a.new_chat.cwd.as_str(), a.menu.new_effort.as_deref()), (Provider::CLAUDE, "/srv/web", None), "the next new chat is on what it was before, not the project's agent");
}

#[test]
fn settings_read_late_do_not_put_their_model_over_the_project_role() {
    let mut a = app("/nonexistent/nova-brain-project-late.sock".into());
    let mut p = Project { id: "p8".into(), name: "Живая".into(), folders: vec!["/srv/live".into()], ..Project::default() };
    p.roles.tasks = Some(AgentChoice { model: Some("haiku".into()), effort: Some("low".into()), ..AgentChoice::new(Provider::CLAUDE) });
    a.projects.known.set(vec![p]);
    a.new_chat_in("p8");
    // Settings' choice comes in off the thread after «+».
    let settings = NewChat { provider: Provider::CLAUDE, model: Some("opus".into()), autonomy: Autonomy::Ask, cwd: "/home".into(), profile: None };
    a.settings_chat(settings);
    assert_eq!((a.new_chat.model.as_deref(), a.menu.new_effort.as_deref(), a.new_chat.cwd.as_str()), (Some("haiku"), Some("low"), "/srv/live"), "the role's model stays");
    a.start_new(None);
    assert_eq!(a.new_chat.model.as_deref(), Some("opus"), "the next chat outside the project takes Settings' choice");
    a.settings_chat(NewChat { model: Some("sonnet".into()), ..a.new_chat.clone() });
    assert_eq!(a.new_chat.model.as_deref(), Some("sonnet"), "outside a project it is taken at once");
}

#[test]
fn esc_closes_the_menu_then_the_question_then_the_page() {
    let mut a = app("/nonexistent/nova-brain-project-esc.sock".into());
    a.projects.set_loader(Arc::new(Vec::new));
    a.projects.show(Some(Form::new(Project { id: "p1".into(), name: "x".into(), folders: vec!["/".into()], ..Project::default() })));
    a.projects.confirm = true;
    a.toggle_role_menu(Role::Dispatcher, Slot::Agent);
    let esc = |a: &mut BrainApp| a.project_key(Key::Escape, Mods::default(), &crate::Lines::default());
    esc(&mut a);
    assert!(a.projects.popup.is_none() && a.projects.confirm);
    esc(&mut a);
    assert!(!a.projects.confirm && a.projects.open);
    esc(&mut a);
    assert!(!a.projects.open && a.projects.form.is_none());
}

#[test]
fn a_chat_pressed_over_a_page_shows_unless_a_form_holds_unsaved_changes() {
    let mut a = app(PathBuf::from("/nonexistent/nova-brain-show-chat.sock"));
    a.projects.set_loader(Arc::new(Vec::new));
    a.current = Some(1);
    // A new project's page with only its folder: nothing typed, the chat takes its place.
    a.new_project(Some("/srv/shop"));
    a.show_chat(2);
    assert!(!a.projects.open && a.current == Some(2), "the page goes at once (#751)");
    // A name typed and not saved: the page stays, says so, and the chat waits.
    a.new_project(None);
    a.projects.form.as_mut().unwrap().name = crate::Draft::new("Demo X");
    a.show_chat(1);
    assert!(a.projects.open && a.current == Some(2), "unsaved words are never dropped silently");
    assert_eq!(a.projects.status.as_deref(), Some(crate::words::forms::unsaved()));
    a.projects.close();

    // The servers' page: an untouched form goes, a typed one stays.
    a.profiles.open = true;
    a.profiles.add();
    a.show_chat(1);
    assert!(!a.profiles.open && a.current == Some(1));
    a.profiles.open = true;
    a.profiles.add();
    a.profiles.form.as_mut().unwrap().url = crate::Draft::new("http://192.0.2.29:8080");
    a.show_chat(2);
    assert!(a.profiles.open && a.current == Some(1));
    assert_eq!(a.profiles.status.as_deref(), Some(crate::words::forms::unsaved()));
}

/// A chat in `cwd`, grouped by folder (no project knows it yet).
fn by_folder(a: &mut BrainApp, cwd: &str) {
    let chat: crate::SessionInfo = serde_json::from_value(serde_json::json!({ "id": 9, "provider": "claude", "cwd": cwd, "state": "idle" })).unwrap();
    a.sessions = vec![chat];
    a.grouping = Box::new(crate::tree::ByProjects::new("/home/u", a.projects.known.clone()));
}

const NOW: crate::tree::Clock = crate::tree::Clock { now_ms: 1_800_000_000_000, offset_s: 0 };

/// The group the sidebar shows with `title`.
fn group(a: &BrainApp, title: &str) -> crate::tree::GroupId {
    crate::tree::titled(&crate::tree::side_list(&a.sessions, &NOW, "", a.grouping.as_ref()), title)
}

#[test]
fn a_folders_group_becomes_a_project_with_its_dispatcher() {
    let (socket, asked) = service("adopt");
    let mut a = app(socket);
    by_folder(&mut a, "/srv/shop");
    let shop = group(&a, "shop");
    assert_eq!(a.group_folder(&shop.key, &NOW).as_deref(), Some("/srv/shop"), "a folder's group");
    a.adopt_group(&shop, adopt::Then::Dispatcher, &NOW);
    let asked_for = |r: &Request| matches!(r, Request::Dispatcher { project: Some(p), .. } if p == "p1");
    let mut seen = false;
    let end = Instant::now() + Duration::from_secs(5);
    while !seen && Instant::now() < end {
        a.pump();
        seen = asked.lock().unwrap().iter().any(asked_for);
        std::thread::sleep(Duration::from_millis(2));
    }
    assert!(seen, "its dispatcher asked for: {:?}", asked.lock().unwrap());
    let p = a.known_project("p1").expect("the sidebar knows the project at once");
    assert_eq!((p.name.as_str(), p.folders.as_slice()), ("shop", &["/srv/shop".to_string()][..]));
    assert!(!a.projects.open, "no page on the way");
    assert_eq!(a.group_folder(&shop.key, &NOW), None, "now a project's group, no folder's");
}

#[test]
fn a_folders_new_task_runs_in_its_new_project() {
    let (socket, _) = service("adopt-task");
    let mut a = app(socket);
    by_folder(&mut a, "/srv/shop");
    a.adopt_group(&group(&a, "shop"), adopt::Then::NewTask, &NOW);
    until(&mut a, |a| a.new_project.is_some());
    assert_eq!((a.new_project.as_deref(), a.new_chat.cwd.as_str()), (Some("p1"), "/srv/shop"));
}

#[test]
fn a_folder_the_service_refuses_opens_the_page_saying_why() {
    let (socket, _) = service("adopt-error");
    let mut a = app(socket);
    a.projects.set_loader(Arc::new(Vec::new));
    by_folder(&mut a, "/srv/missing");
    a.adopt_group(&group(&a, "missing"), adopt::Then::Dispatcher, &NOW);
    until(&mut a, |a| !a.projects.busy);
    assert!(a.projects.open, "the page, with the folder to fix");
    assert_eq!(a.projects.form.as_ref().map(|f| f.folders.clone()), Some(vec!["/srv/missing".to_string()]));
    assert_eq!(a.projects.status.as_deref(), Some("Проект не сохранён: /srv/missing is not a folder"));
}

#[test]
fn a_projects_status_shows_its_dispatcher_and_asks_it_once_in_the_users_name() {
    let (socket, asked) = service("status");
    let mut a = app(socket);
    let says = |asked: &Mutex<Vec<Request>>| asked.lock().unwrap().iter().filter(|r| matches!(r, Request::Say { .. })).cloned().collect::<Vec<_>>();
    a.project_status("p1");
    until(&mut a, |_| !says(&asked).is_empty());
    let said = says(&asked);
    let Some(Request::Say { id, text, attachments, .. }) = said.first() else { panic!("{:?}", asked.lock().unwrap()) };
    assert_eq!((*id, text.as_str(), attachments.is_empty()), (7, crate::words::status::ask(), true), "to the dispatcher made for it");
    assert!(asked.lock().unwrap().iter().any(|r| matches!(r, Request::Dispatcher { project: Some(p), .. } if p == "p1")));
    assert_eq!(a.current, Some(7), "the dispatcher is shown");
    // «Диспетчер проекта» afterwards only shows it.
    a.open_project_dispatcher("p1");
    let end = Instant::now() + Duration::from_millis(300);
    while Instant::now() < end {
        a.pump();
        std::thread::sleep(Duration::from_millis(2));
    }
    assert_eq!(says(&asked).len(), 1, "asked once: {:?}", says(&asked));
}

#[test]
fn review_project_status_waits_for_the_dispatcher_of_the_requested_project() {
    let mut app = crate::tests::app();
    let asked = app.tap_requests();
    app.open_project_dispatcher("alpha");
    app.project_status("beta");
    let requests: Vec<_> = asked.try_iter().map(|(req, _)| req).collect();
    assert!(matches!(requests.as_slice(), [crate::io::Req::ProjectDispatcher(a), crate::io::Req::ProjectStatusDispatcher(b)]
        if a == "alpha" && b == "beta"));

    // The service answers the earlier open request before the status request's dispatcher.
    app.on_res(crate::io::Res::ProjectDispatcher(10));
    app.project_reply(Reply::StatusDispatcher { project: "beta".into(), id: Some(20) });
    let recipients: Vec<_> = asked.try_iter().filter_map(|(req, _)| match req {
        crate::io::Req::Say { id, .. } => Some(id),
        _ => None,
    }).collect();
    assert_eq!(recipients, [20], "only beta's dispatcher should be sent the project status prompt");
}

#[test]
fn separate_dispatcher_replies_keep_the_status_recipient_on_the_worker_path() {
    let (socket, asked) = service("status-dispatcher-pair");
    let mut app = app(socket);
    app.open_project_dispatcher("alpha");
    app.project_status("beta");
    let recipients = || asked.lock().unwrap().iter().filter_map(|req| match req {
        Request::Say { id, .. } => Some(*id),
        _ => None,
    }).collect::<Vec<_>>();

    until(&mut app, |_| !recipients().is_empty());
    assert_eq!(recipients(), [20]);
    assert_eq!(app.current, Some(20));
}

#[test]
fn a_failed_status_lookup_clears_the_pending_request() {
    let (socket, asked) = service("missing-status");
    let mut app = app(socket);
    app.project_status("missing");
    until(&mut app, |app| app.status.as_deref() == Some("missing project"));
    assert!(app.projects.status_for.is_none());
    app.open_project_dispatcher("alpha");
    until(&mut app, |app| app.current == Some(10));
    assert!(!asked.lock().unwrap().iter().any(|req| matches!(req, Request::Say { .. })));
}

#[test]
fn opening_the_same_dispatcher_does_not_consume_a_pending_status_request() {
    use crate::io::{Req, Res};

    let mut app = crate::tests::app();
    let asked = app.tap_requests();
    app.project_status("beta");
    app.open_project_dispatcher("beta");
    let requests: Vec<_> = asked.try_iter().map(|(req, _)| req).collect();
    assert!(matches!(requests.as_slice(), [Req::ProjectStatusDispatcher(a), Req::ProjectDispatcher(b)] if a == "beta" && b == "beta"));

    app.on_res(Res::ProjectDispatcher(20));
    assert!(!asked.try_iter().any(|(req, _)| matches!(req, Req::Say { .. })));
    app.project_reply(Reply::StatusDispatcher { project: "beta".into(), id: Some(20) });
    assert_eq!(asked.try_iter().filter(|(req, _)| matches!(req, Req::Say { id: 20, .. })).count(), 1);
}

#[test]
fn projects_the_service_tells_replace_the_groups_known() {
    // #1331: a project taken out of projects.json by hand leaves the sidebar.
    let mut a = app("/nonexistent/nova-brain-project-heard.sock".into());
    let p = |id: &str| Project { id: id.into(), name: id.into(), folders: vec![format!("/srv/{id}")], ..Project::default() };
    a.projects.known.set(vec![p("old")]);
    a.heard_listing(Some(nova_agent::watch::Listing::Projects(vec![p("new")])));
    assert!(a.projects.known.get("old").is_none());
    assert_eq!(a.projects.known.get("new"), Some(p("new")));
}

/// Ревью-2: форма другого проекта, открытая и начатая, пока прежняя ещё
/// сохраняется, не закрывается ответом «сохранено» на прежнюю.
#[test]
fn review2_a_form_opened_while_another_saves_stays_open_after_that_save() {
    let mut a = app(PathBuf::from("/nonexistent/nova-brain-review2-project.sock"));
    a.new_project(Some("/tmp"));
    a.projects.form.as_mut().unwrap().name = crate::Draft::new("Первый");
    a.save_project();
    assert!(a.projects.busy, "the first save is with the service");
    a.new_project(Some("/srv"));
    a.projects.form.as_mut().unwrap().name = crate::Draft::new("Второй, ещё не сохранён");
    let saved = Project { id: "p1".into(), name: "Первый".into(), folders: vec!["/tmp".into()], ..Default::default() };
    a.project_reply(Reply::Saved(Ok(Box::new(saved))));
    let left = a.projects.form.as_ref().map(|f| f.name.text().to_string());
    assert_eq!(left.as_deref(), Some("Второй, ещё не сохранён"), "the second form and its typing are gone");
}

#[test]
fn a_new_form_is_not_replaced_by_a_project_asked_for_before_it() {
    let mut a = app("/nonexistent/nova-brain-late-list.sock".into());
    a.edit_project("p1");
    a.new_project(Some("/srv/new"));
    a.project_reply(Reply::Listed(Ok(vec![Project { id: "p1".into(), name: "Old".into(), folders: vec!["/p".into()], ..Project::default() }])));
    assert!(a.projects.form.as_ref().unwrap().is_new(), "the new project's form stays, p1's late answer is not it (#2275)");
}
