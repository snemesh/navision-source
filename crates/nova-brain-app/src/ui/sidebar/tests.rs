// SPDX-License-Identifier: FSL-1.1-ALv2
// Copyright (c) 2026 Sergey Nemesh <snemesh@gmail.com>
use crate::draft::DraftView;
use crate::select::Selection;
use crate::ui::{brain_body, BrainAction, Body, FieldSpots, Marks, TranscriptRows};
use nova_anim::RectF;
use nova_app::Measure;
use nova_brain::tree::Fold;
use nova_brain::{Autonomy, BrainApp, NewChat, Progress, Provider, Role, SessionInfo, State};
use nova_paint::{Prim, TextStyle};

/// The dispatcher's spark (18 px) and the 9 px between it and its name.
const SPARK_TO_TEXT: f32 = 18.0 + 9.0;
use nova_theme::{Mode, Theme};

struct Mono;
impl Measure for Mono {
    fn text_width(&mut self, text: &str, style: &TextStyle) -> f32 {
        text.chars().count() as f32 * style.size * 0.55
    }
}

fn info(id: u64, title: &str, role: Role, parent: Option<u64>, state: State, plan: Option<Progress>) -> SessionInfo {
    SessionInfo { goal: None, talk: false, remote: None, account: None, id, provider: Provider::CLAUDE, cwd: "/home/u/projects/NovaOS".into(), model: None, autonomy: Autonomy::Ask, effort: None, profile: None, title: title.into(), state, agent_session: None, created: 0, updated: 0, plan, role, parent, voice_of: None, project: None, rest: false, repeat: None, queued: Vec::new(), queue_held: false, judging: 0, snoozed: None, person_at: None, resume_at: None, legs: Vec::new(), handing: None, compaction: None, past_only: false, user_desk: None, asks: None, autopilot: false }
}

fn app(name: &str) -> BrainApp {
    let chat = NewChat { provider: Provider::CLAUDE, model: None, autonomy: Autonomy::Ask, cwd: "/".into(), profile: None };
    let mut a = BrainApp::new(format!("/nonexistent/nova-brain-sidebar-{name}.sock").into(), chat, std::sync::Arc::new(|| {}));
    a.grouping = Box::new(nova_brain::tree::ByProject { home: "/home/u".into() });
    a
}

fn frame(a: &mut BrainApp, mode: Mode) -> Body {
    frame_at(a, mode, None)
}

/// A frame with the pointer at `hover`.
fn frame_at(a: &mut BrainApp, mode: Mode, hover: Option<(f32, f32)>) -> Body {
    let theme = Theme::from_json(include_str!("../../../../../design/tokens.json")).unwrap();
    let (mut sel, mut draft, mut spots, mut rows) = (Selection::default(), DraftView::default(), FieldSpots::default(), TranscriptRows::default());
    let marks = Marks { selection: &mut sel, draft: &mut draft, copied: None, form: &mut spots, rows: &mut rows, drop: false, pressed: &[], thumbs: None, rich: None, hover, pulse: 0.0, tip: None, strip: None, keyed: None, read: Default::default() };
    brain_body(a, marks, (1100.0, 700.0), &theme, mode, true, &mut Mono)
}

fn texts(body: &Body) -> Vec<&str> {
    body.prims.iter().filter_map(|p| if let Prim::Text { text, .. } = p { Some(text.as_str()) } else { None }).collect()
}

fn hit(body: &Body, action: &BrainAction) -> Option<nova_anim::RectF> {
    body.hits.iter().find(|h| h.action == *action).map(|h| h.rect)
}

#[test]
fn a_row_keeps_its_ids_when_another_comes_before_it() {
    let mut a = app("ids");
    let mut ids = |waiting: State| {
        a.sessions = vec![
            info(1, "Почисти логи", Role::Chat, None, State::Idle, None),
            SessionInfo { updated: 5, ..info(2, "Тесты", Role::Chat, None, waiting, None) },
            info(3, "Пакеты", Role::Chat, None, State::Idle, None),
        ];
        let body = frame(&mut a, Mode::Light);
        let mut ids: Vec<String> = body.prims.iter().filter_map(|p| if let Prim::Plate { id, .. } = p { id.starts_with("b-side-wait").then(|| id.clone()) } else { None }).collect();
        ids.sort();
        ids
    };
    assert!(ids(State::Idle).is_empty(), "no amber dot while no one waits");
    let wait = ids(State::Waiting);
    assert!(wait.len() == 1 && wait[0].contains(&format!("@{:x}-", nova_paint::Ids::key(&2u64))), "the dot named by its session: {wait:?}");
}

#[test]
fn rows_are_one_line_of_30_px_set_in_under_the_project_s_head() {
    let mut a = app("rows");
    a.sessions = vec![info(1, "Почисти логи", Role::Chat, None, State::Idle, None), info(2, "Тесты", Role::Chat, None, State::Working, None)];
    let body = frame(&mut a, Mode::Light);
    let (r1, r2) = (hit(&body, &BrainAction::Select(1)).unwrap(), hit(&body, &BrainAction::Select(2)).unwrap());
    assert_eq!((r1.h, r2.h), (30.0, 30.0));
    let head = hit(&body, &BrainAction::Fold(Fold::Group(super::titled(&a, "NovaOS")))).expect("the project's head folds");
    assert!(head.y < r1.y.min(r2.y));
    let t = texts(&body);
    // The keys as this keyboard names them: «⌘N» on a Mac, «Ctrl+N» on a PC.
    let (new, search) = (nova_app::keys::caption("⌘N"), nova_app::keys::caption("⌘K"));
    for want in ["ПРОЕКТЫ", "NovaOS", "Новая сессия", &new, "Поиск", &search, "Задачи"] {
        assert!(t.contains(&want), "{want}: {t:?}");
    }
    assert!(!t.iter().any(|l| l.contains("~/projects")), "the folder is the project page's, not the list's: {t:?}");
    assert!(!t.contains(&"Работает"), "the state is a mark, not words");
    assert!(body.prims.iter().any(|p| matches!(p, Prim::Icon { icon: nova_paint::Icon::Arc(_), .. })), "the agent's ring for the working one");
    assert!(body.prims.iter().any(|p| matches!(p, Prim::Icon { icon: nova_paint::Icon::Folder, rect, .. } if rect.y > head.y - 1.0 && rect.y < head.y + head.h)), "the head has its folder");
    // A chat's title starts where its project's name does.
    let x = |want: &str| body.prims.iter().find_map(|p| if let Prim::Text { text, pos, .. } = p { (text == want).then_some(pos.0) } else { None }).unwrap();
    assert_eq!(x("NovaOS"), x("Почисти логи"));
    assert!(hit(&body, &BrainAction::Dispatcher).is_some() && hit(&body, &BrainAction::AssistantSettings).is_some(), "the foot's gear: Settings → Помощник");
}

#[test]
fn an_idle_row_tells_how_long_ago_and_markup_is_no_title() {
    let mut a = app("ago");
    let now = super::clock().now_ms;
    a.sessions = vec![
        SessionInfo { updated: now - 3 * 3_600_000, ..info(1, "Почисти логи", Role::Chat, None, State::Idle, None) },
        SessionInfo { updated: now - 60_000, ..info(2, "<invoke:Read>", Role::Chat, None, State::Working, None) },
        SessionInfo { cwd: "/home/u".into(), ..info(3, "Пакеты", Role::Chat, None, State::Idle, None) },
    ];
    let body = frame(&mut a, Mode::Light);
    let t = texts(&body);
    assert!(t.contains(&"3 ч") && !t.contains(&"1 мин"), "idle: how long ago; at work: the ring instead: {t:?}");
    assert!(t.contains(&"Без названия") && !t.iter().any(|l| l.contains("invoke")), "{t:?}");
    assert!(t.contains(&"Система") && !t.contains(&"этот компьютер"), "{t:?}");
    assert!(body.prims.iter().any(|p| matches!(p, Prim::Icon { icon: nova_paint::Icon::Monitor, .. })), "the system's head: the machine's screen");
}

#[test]
fn the_row_under_the_pointer_is_lit() {
    let mut a = app("lit");
    a.sessions = vec![info(1, "Почисти логи", Role::Chat, None, State::Idle, None), info(2, "Тесты", Role::Chat, None, State::Idle, None)];
    let lit = |body: &Body| body.prims.iter().filter(|p| matches!(p, Prim::Plate { id, .. } if id.contains("side-lit"))).count();
    let r = hit(&frame(&mut a, Mode::Light), &BrainAction::Select(1)).unwrap();
    assert_eq!(lit(&frame(&mut a, Mode::Light)), 0);
    let body = frame_at(&mut a, Mode::Light, Some((r.x + 20.0, r.y + 10.0)));
    assert_eq!(lit(&body), 1, "one row lit");
    a.current = Some(1);
    let body = frame_at(&mut a, Mode::Light, Some((r.x + 20.0, r.y + 10.0)));
    assert_eq!(lit(&body), 0, "the open one keeps its own tint");
    let plates = |want: &str| body.prims.iter().filter(|p| matches!(p, Prim::Plate { id, .. } | Prim::Shadow { id, .. } if id.contains(want))).count();
    assert_eq!(plates("side-sel"), 1, "the open chat: a tint, no raised tile with its drop");
}

#[test]
fn a_folded_group_shows_only_its_head() {
    let mut a = app("fold");
    a.sessions = vec![info(1, "Почисти логи", Role::Chat, None, State::Idle, None), SessionInfo { cwd: "/srv/web".into(), ..info(2, "Сайт", Role::Chat, None, State::Idle, None) }];
    a.toggle_fold(Fold::Group(super::titled(&a, "NovaOS")));
    let body = frame(&mut a, Mode::Dark);
    assert!(hit(&body, &BrainAction::Select(1)).is_none(), "folded away");
    assert!(hit(&body, &BrainAction::Select(2)).is_some(), "another group stays open");
    a.search = Some(nova_brain::search::Search::with("логи"));
    let body = frame(&mut a, Mode::Dark);
    assert!(hit(&body, &BrainAction::Select(1)).is_some(), "the search finds it folded or not");
}

#[test]
fn the_dispatcher_comes_first_with_its_tasks_their_state_and_plan() {
    let mut a = app("dispatcher");
    a.sessions = vec![
        info(1, "Почисти логи", Role::Chat, None, State::Idle, None),
        info(4, "тесты NovaOS", Role::Chat, Some(3), State::Working, Some(Progress { done: 3, total: 5 })),
        info(3, "", Role::Dispatcher, None, State::Idle, None),
        info(5, "обнови пакеты", Role::Chat, Some(3), State::Waiting, None),
    ];
    let body = frame(&mut a, Mode::Light);
    let at = |id| hit(&body, &BrainAction::Select(id)).map(|r| (r.x, r.y)).unwrap();
    let (d, t4, t5, c1) = (at(3), at(4), at(5), at(1));
    assert!(d.1 < t4.1 && t4.1 < t5.1 && t5.1 < c1.1, "dispatcher, its tasks, then chats: {d:?} {t4:?} {t5:?} {c1:?}");
    assert!(t4.0 > d.0 && t5.0 > d.0 && c1.0 == d.0, "tasks set in");
    let t = texts(&body);
    for want in ["3/5", "Тесты NovaOS", "Обнови пакеты"] {
        assert!(t.contains(&want), "{want}: {t:?}");
    }
    // Wide letters here: the count gives way to the name (#2233), which stays whole.
    assert!(t.contains(&"Диспетчер") && t.contains(&"2 · 1"), "how its tasks go: {t:?}");
    // Its triangle folds the tasks; the dispatcher stays first.
    a.toggle_fold(Fold::Tasks(3));
    let body = frame(&mut a, Mode::Light);
    assert!(hit(&body, &BrainAction::Select(4)).is_none() && hit(&body, &BrainAction::Select(5)).is_none());
    assert!(hit(&body, &BrainAction::Fold(Fold::Tasks(3))).is_some());
    assert!(hit(&body, &BrainAction::Select(3)).unwrap().y < hit(&body, &BrainAction::Select(1)).unwrap().y);
}

#[test]
fn a_projects_dispatcher_heads_its_group_and_its_tasks_hang_under_it_on_a_thread() {
    let mut a = app("project-dispatcher");
    let known = nova_brain::tree::Known::default();
    let p = nova_agent::projects::Project { id: "p1".into(), name: "NovaOS".into(), folders: vec!["/home/u/projects/NovaOS".into()], ..Default::default() };
    known.set(vec![p]);
    a.grouping = Box::new(nova_brain::tree::ByProjects::new("/home/u", known.clone()));
    a.projects = nova_brain::project::ProjectPage::new(known);
    let of = |s: SessionInfo| SessionInfo { project: Some("p1".into()), ..s };
    a.sessions = vec![
        info(1, "", Role::Dispatcher, None, State::Idle, None),
        SessionInfo { cwd: "/home/u".into(), ..info(2, "почисти логи", Role::Chat, Some(1), State::Idle, None) },
        of(SessionInfo { cwd: "/home/u".into(), ..info(10, "", Role::Dispatcher, None, State::Idle, None) }),
        of(SessionInfo { updated: 30, created: 30, ..info(11, "сборка", Role::Chat, Some(10), State::Working, None) }),
        SessionInfo { updated: 20, created: 20, ..info(20, "свой чат", Role::Chat, None, State::Idle, None) },
        of(SessionInfo { updated: 10, created: 10, ..info(12, "тесты", Role::Chat, Some(10), State::Waiting, None) }),
    ];
    let body = frame(&mut a, Mode::Light);
    let at = |id| hit(&body, &BrainAction::Select(id)).unwrap();
    let head = hit(&body, &BrainAction::Fold(Fold::Group(super::titled(&a, "NovaOS")))).expect("the project's head");
    let (top, d, t11, c20, t12) = (at(1), at(10), at(11), at(20), at(12));
    let ys = [top.y, head.y, d.y, t11.y, t12.y, c20.y];
    assert!(ys.windows(2).all(|p| p[0] < p[1]), "on top the system's; then the head, its dispatcher, its tasks, then the group's chats: {ys:?}");
    // #2242: its tasks are set in past it, on its thread, not left of it.
    assert!(c20.x == d.x && t11.x == t12.x && t11.x == d.x + 34.0, "tasks hang under the dispatcher: {d:?} {t11:?} {c20:?}");
    assert_eq!(plates_len(&body, "side-thread"), 2, "a thread to the spark of the top's dispatcher and of this one");
    assert_eq!((d.h, top.h), (30.0, 32.0), "a row of the group; the top's keeps its height");
    let t = texts(&body);
    assert!(!t.iter().any(|l| l.contains("Диспетчер ·")), "the head names the project: {t:?}");
    assert_eq!(t.iter().filter(|l| **l == "Диспетчер").count(), 2, "{t:?}");
    assert!(t.contains(&"2 задачи · 1 ждёт"), "its count, whole: {t:?}");
    assert!(hit(&body, &BrainAction::Fold(Fold::Tasks(10))).is_none() && hit(&body, &BrainAction::Fold(Fold::Tasks(1))).is_some(), "nothing to fold under it");
    // Folded, the group takes its dispatcher along.
    a.toggle_fold(Fold::Group(super::titled(&a, "NovaOS")));
    let body = frame(&mut a, Mode::Light);
    assert!(hit(&body, &BrainAction::Select(10)).is_none() && hit(&body, &BrainAction::Select(11)).is_none() && hit(&body, &BrainAction::Select(1)).is_some());
}

#[test]
fn a_dispatchers_name_stays_readable_and_its_count_gives_way() {
    let mut a = app("dispatcher-count");
    let known = nova_brain::tree::Known::default();
    let p = nova_agent::projects::Project { id: "p1".into(), name: "Очень длинное имя проекта".into(), folders: vec!["/srv/x".into()], ..Default::default() };
    known.set(vec![p]);
    // By day: no project's group, so it stays on top and names its project.
    a.grouping = Box::new(nova_brain::tree::ByDay);
    a.projects = nova_brain::project::ProjectPage::new(known);
    a.sessions = vec![
        SessionInfo { project: Some("p1".into()), ..info(10, "", Role::Dispatcher, None, State::Idle, None) },
        info(11, "сборка", Role::Chat, Some(10), State::Working, None),
    ];
    let body = frame(&mut a, Mode::Light);
    let t = texts(&body);
    assert!(t.iter().any(|l| l.starts_with("Диспетчер ·") && l.ends_with('…')), "a long name is cut: {t:?}");
    assert!(!t.contains(&"1 задача · 1 в работе"), "and the long count is not kept: {t:?}");
    assert!(t.contains(&"1 · 1"), "the count shrank: {t:?}");
    a.sessions.truncate(1);
    let body = frame(&mut a, Mode::Light);
    let t = texts(&body);
    assert!(t.iter().any(|l| l.starts_with("Диспетчер · Очень") && l.ends_with('…')), "no count: the name has the room: {t:?}");
}

/// #2233: in a project's group the name is the one word; the count shortens
/// until it fits beside it, and the word is never cut.
#[test]
fn a_project_dispatchers_word_is_whole_at_the_default_width_whatever_its_count() {
    let mut a = two_projects("narrow-word");
    a.sessions.extend((0..5).map(|i| SessionInfo { updated: 5 + i, ..info(30 + i as u64, "задача", Role::Chat, Some(10), State::Working, None) }));
    let body = frame(&mut a, Mode::Light);
    let t = texts(&body);
    assert!(t.iter().filter(|l| **l == "Диспетчер").count() >= 2, "never «Ди…»: {t:?}");
    assert!(t.iter().all(|l| !l.starts_with("Дисп") || *l == "Диспетчер"), "{t:?}");
}

#[test]
fn the_foot_names_the_account() {
    let mut a = app("foot");
    a.limits = vec![nova_agent::wire::AccountLimits { provider: Provider::CLAUDE, account: "max · user@x.org".into(), limits: nova_brain::Limits { used_percent: 1.0, resets_at: None, window: String::new() }, seen: 0, current: true, logins: Vec::new(), windows: Vec::new(), plan: String::new(), fetched: 0 }];
    let body = frame(&mut a, Mode::Light);
    let t = texts(&body);
    assert!(t.contains(&"Claude") && t.contains(&" · user · Max") && t.contains(&"C"), "the agent, then its account: {t:?}");
}

#[test]
fn the_tasks_page_is_what_is_open_not_the_chat_before_it() {
    let mut a = app("tasks-open");
    a.sessions = vec![info(1, "Почисти логи", Role::Chat, None, State::Idle, None)];
    a.current = Some(1);
    let open = |body: &Body, want: &str| body.prims.iter().filter(|p| matches!(p, Prim::Plate { id, .. } if id.contains(want))).count();
    let body = frame(&mut a, Mode::Light);
    assert_eq!((open(&body, "side-sel"), open(&body, "side-dispatcher-open")), (1, 0));
    a.open_tasks_page();
    let body = frame(&mut a, Mode::Light);
    assert_eq!((open(&body, "side-sel"), open(&body, "side-dispatcher-open")), (0, 1), "one thing lit: the page");
}

#[test]
fn a_chat_s_subtasks_hang_under_its_name_a_step_in() {
    let mut a = app("subtasks");
    a.sessions = vec![
        SessionInfo { updated: 9, ..info(1, "Родитель", Role::Chat, None, State::Idle, None) },
        info(2, "Первая", Role::Chat, Some(1), State::Idle, None),
        info(3, "Вторая", Role::Chat, Some(1), State::Idle, None),
        info(4, "Сосед", Role::Chat, None, State::Idle, None),
    ];
    let body = frame(&mut a, Mode::Light);
    let x = |want: &str| body.prims.iter().find_map(|p| match p { Prim::Text { pos, text, .. } if text == want => Some(pos.0), _ => None }).unwrap();
    let (parent, first, second, next) = (x("Родитель"), x("Первая"), x("Вторая"), x("Сосед"));
    assert!(first > parent && second == first, "a step in from the parent's name: {parent} {first} {second}");
    assert_eq!(next, parent, "a chat after them is the parent's peer");
    // The thread starts at the parent's bottom edge, out of its tint, under
    // the middle of its triangle.
    // One picture a task: the thread, the rounded bend and the twig; the
    // last one's thread ends in its bend.
    let rows: Vec<_> = body.prims.iter().filter_map(|p| match p {
        Prim::Icon { rect, icon: nova_paint::Icon::Branch(last), .. } => Some((*rect, *last)),
        _ => None,
    }).collect();
    assert_eq!(rows.iter().map(|r| r.1).collect::<Vec<_>>(), [false, true], "{rows:?}");
    assert!(!body.prims.iter().any(|p| matches!(p, Prim::Plate { id, .. } if id.starts_with("b-side-thread"))), "no stub into a chat's tint");
    let top = hit(&body, &BrainAction::Select(1)).unwrap();
    assert_eq!(rows[0].0.y, top.y + top.h, "it hangs from the parent's bottom edge: {rows:?} {top:?}");
    let rows: Vec<_> = rows.iter().map(|r| RectF::new(r.0.x + 1.5, r.0.y, 1.0, r.0.h)).collect();
    let caret = hit(&body, &BrainAction::Fold(Fold::Tasks(1))).expect("the parent's triangle folds them");
    assert!(caret.x + caret.w <= parent, "the triangle is left of the name: {caret:?} {parent}");
    let mid = caret.x + caret.w / 2.0;
    assert!(rows.iter().all(|r| (r.x + r.w / 2.0 - mid).abs() < 0.01), "under the triangle's middle: {rows:?} {caret:?}");
}

#[test]
fn a_scrolled_list_has_a_hairline_under_the_top() {
    let mut a = app("edge");
    a.sessions = (1..=60).map(|i| info(i, &format!("Чат {i}"), Role::Chat, None, State::Idle, None)).collect();
    let line = |body: &Body| body.prims.iter().filter(|p| matches!(p, Prim::Plate { id, .. } if id.starts_with("b-side-top-line"))).count();
    let body = frame(&mut a, Mode::Light);
    assert_eq!(line(&body), 0, "at the top, nothing is under the top");
    a.scroll.sidebar = 6.0;
    let body = frame(&mut a, Mode::Light);
    assert_eq!(line(&body), 1, "a row cut at the edge shows it is scrolled");
}

#[test]
fn a_chat_whose_folded_subtask_waits_is_marked_as_waiting() {
    let mut a = app("folded-wait");
    a.sessions = vec![info(1, "Почини CI", Role::Chat, None, State::Idle, None), info(2, "прогони Headless", Role::Chat, Some(1), State::Waiting, None)];
    let waits = |body: &crate::ui::Body| body.prims.iter().filter(|p| matches!(p, nova_paint::Prim::Plate { id, .. } if id.contains("side-wait"))).count();
    let body = frame(&mut a, Mode::Light);
    assert_eq!(waits(&body), 1, "the subtask's own row");
    if !a.sidebar.folds.is_folded(&Fold::Tasks(1)) {
        a.toggle_fold(Fold::Tasks(1));
    }
    let body = frame(&mut a, Mode::Light);
    assert!(hit(&body, &BrainAction::Select(2)).is_none(), "folded away");
    assert_eq!(waits(&body), 1, "its chat says it now");
}

#[test]
fn wider_sidebar_reveals_the_title_and_removes_the_ellipsis_in_both_themes() {
    let mut a = app("width-titles");
    let title = "Настройка ширины бокового меню помощника";
    a.sessions = vec![info(1, title, Role::Chat, None, State::Idle, None)];
    for mode in [Mode::Light, Mode::Dark] {
        let shown = |a: &mut BrainApp, width| {
            a.layout.set_sidebar_width(width);
            let body = frame(a, mode);
            texts(&body).into_iter().find(|s| s.starts_with("Настройка ширины")).unwrap().to_string()
        };
        let narrow = shown(&mut a, 272.0);
        let middle = shown(&mut a, 350.0);
        let wide = shown(&mut a, 600.0);
        assert!(narrow.ends_with('…'), "{narrow}");
        assert!(middle.chars().count() > narrow.chars().count(), "{narrow} → {middle}");
        assert_eq!(wide, title);
    }
}

#[test]
fn a_dispatcher_s_thread_reaches_up_to_its_spark() {
    let mut a = app("dispatcher-thread");
    a.sessions = vec![info(1, "Диспетчер", Role::Dispatcher, None, State::Idle, None), info(2, "Задача", Role::Chat, Some(1), State::Idle, None)];
    let body = frame(&mut a, Mode::Light);
    let orb = body.prims.iter().find_map(|p| match p { Prim::Plate { id, rect, .. } if id.contains("side-orb") => Some(*rect), _ => None });
    let stub = body.prims.iter().find_map(|p| match p { Prim::Plate { id, rect, .. } if id.contains("side-thread") => Some(*rect), _ => None });
    let (orb, stub) = (orb.expect("orb"), stub.expect("stub"));
    assert!(stub.y <= orb.y + orb.h, "no gap under the spark: {orb:?} {stub:?}");
    assert!((stub.x + stub.w / 2.0 - (orb.x + orb.w / 2.0)).abs() < 0.01, "under its middle: {orb:?} {stub:?}");
}

/// Two projects, each with its board's line and its dispatcher in its group.
fn two_projects(name: &str) -> BrainApp {
    projects(name, 2)
}

/// The first `n` of two projects.
fn projects(name: &str, n: usize) -> BrainApp {
    let mut a = app(name);
    let known = nova_brain::tree::Known::default();
    let project = |id: &str, name: &str, dir: &str| {
        nova_agent::projects::Project { id: id.into(), name: name.into(), folders: vec![dir.into()], ..Default::default() }
    };
    known.set(vec![project("p1", "Блоги", "/home/u/projects/blogs"), project("p2", "Аналитика", "/home/u/projects/analytics")][..n].to_vec());
    a.grouping = Box::new(nova_brain::tree::ByProjects::new("/home/u", known.clone()));
    a.projects = nova_brain::project::ProjectPage::new(known);
    let of = |id: &str, s: SessionInfo| SessionInfo { project: Some(id.into()), cwd: "/home/u".into(), ..s };
    a.sessions = vec![
        of("p1", info(10, "", Role::Dispatcher, None, State::Idle, None)),
        of("p1", SessionInfo { updated: 9, created: 9, ..info(11, "Каталог", Role::Chat, Some(10), State::Idle, None) }),
    ];
    if n > 1 {
        a.sessions.push(of("p2", info(20, "", Role::Dispatcher, None, State::Idle, None)));
        a.sessions.push(of("p2", SessionInfo { updated: 8, created: 8, ..info(21, "Накладные", Role::Chat, Some(20), State::Idle, None) }));
    }
    let tally = |project: &str| nova_agent::board::view::Tally { project: project.into(), works: 3, reached: 1, ..Default::default() };
    a.board_heard(vec![tally("p1"), tally("p2")]);
    a
}

fn text_at<'a>(body: &'a Body, want: &str) -> (f32, f32, &'a TextStyle) {
    let found = body.prims.iter().find_map(|p| match p {
        Prim::Text { text, pos, style } if text == want => Some((pos.0, pos.1, style)),
        _ => None,
    });
    found.unwrap_or_else(|| panic!("no text {want}"))
}

/// The rects of the plates whose id has `part`.
fn plates(body: &Body, part: &str) -> Vec<RectF> {
    body.prims.iter().filter_map(|p| match p { Prim::Plate { id, rect, .. } if id.contains(part) => Some(*rect), _ => None }).collect()
}

/// Variant «Г» of the 2026-11-25 mock-up: a project reads as a heading, its
/// board and dispatcher stand `STEP` in, projects are set apart.
#[test]
fn a_project_is_a_heading_and_its_board_and_dispatcher_stand_a_step_in() {
    let mut a = two_projects("heading");
    let body = frame(&mut a, Mode::Light);
    let (hx, _, hs) = text_at(&body, "Блоги");
    assert_eq!((hs.size, hs.weight), (super::HEAD_SIZE, super::HEAD_WEIGHT), "the project's name: 14 / 700");
    let (bx, _, bs) = text_at(&body, "Доска проекта");
    assert_eq!(bx - hx, super::STEP, "the board's text a step in from the project's");
    assert!(bs.size < hs.size && bs.weight < hs.weight, "and quieter than it");
    // The first «Диспетчер» is the top's: it keeps the column of the top's items.
    let said = |p: &&Prim| matches!(p, Prim::Text { text, .. } if text == "Диспетчер");
    let dispatchers: Vec<f32> = body.prims.iter().filter(said).filter_map(|p| if let Prim::Text { pos, .. } = p { Some(pos.0) } else { None }).collect();
    assert_eq!(dispatchers.len(), 2, "{dispatchers:?}");
    assert!(dispatchers.iter().all(|x| *x == hx + super::STEP), "the project's dispatchers a step in: {dispatchers:?} {hx}");
    // The icons moved with the text: the board's columns and the spark.
    let in_row = |want: nova_paint::Icon, row: RectF| body.prims.iter().find_map(|p| match p {
        Prim::Icon { icon, rect, .. } if *icon == want && rect.y >= row.y && rect.y < row.y + row.h => Some(*rect),
        _ => None,
    }).unwrap_or_else(|| panic!("no {want:?} in {row:?}"));
    let head = hit(&body, &BrainAction::Fold(Fold::Group(super::titled(&a, "Блоги")))).unwrap();
    let board_row = hit(&body, &BrainAction::Board(crate::ui::board_page::BoardAct::Show("p1".into()))).expect("the board's row");
    let folder = in_row(nova_paint::Icon::Folder, head);
    assert_eq!(in_row(nova_paint::Icon::Columns, board_row).x - folder.x, super::STEP, "the board's icon a step in from the folder's");
    let dispatcher = hit(&body, &BrainAction::Select(10)).unwrap();
    let orb = plates(&body, "side-orb").into_iter().find(|r| r.y >= dispatcher.y && r.y < dispatcher.y + dispatcher.h).expect("the spark");
    assert_eq!(orb.x - folder.x, super::STEP - 3.0, "the spark (18 px, was 3 px left of the folder's edge): a step in");
    // Pressing them still lands on their rows, wherever the rows moved to.
    let (board, row) = (board_row, dispatcher);
    assert!(board.y < row.y && (board.h, row.h) == (30.0, 30.0), "the board's row, then the dispatcher's: {board:?} {row:?}");
    assert_eq!((board.x, row.x), (head.x, head.x), "the rows are the list's whole width");
    assert_eq!(hit(&body, &BrainAction::Select(11)).unwrap().x, board.x + 34.0, "its task hangs under it, set in");
}

#[test]
fn projects_are_set_apart_by_a_wider_gap_and_a_hairline_that_is_not_over_the_first() {
    let mut a = two_projects("gap");
    let body = frame(&mut a, Mode::Light);
    let lines = plates(&body, "side-group-line");
    assert_eq!(lines.len(), 1, "one hairline, between the two: {lines:?}");
    let head = |t: &str| hit(&body, &BrainAction::Fold(Fold::Group(super::titled(&a, t)))).unwrap();
    let (first, second) = (head("Блоги"), head("Аналитика"));
    let end_of_first = hit(&body, &BrainAction::Select(11)).unwrap();
    let gap = second.y - (end_of_first.y + end_of_first.h);
    assert_eq!(gap, super::GROUP_GAP, "the space over the second project");
    let line = lines[0];
    assert_eq!((line.h, line.w), (1.0, first.w - 2.0 * super::GROUP_LINE), "a hairline inset from the list's edges");
    let (above, below) = (line.y - (end_of_first.y + end_of_first.h), second.y - (line.y + line.h));
    assert!((above - below).abs() <= 1.0 && above > 5.0, "in the middle of the gap: {above} {below}");
    assert!(line.y > first.y, "under the first project, never over it");
    // One project alone: nothing to set it apart from.
    let mut a = projects("gap-alone", 1);
    let body = frame(&mut a, Mode::Dark);
    assert!(!body.prims.iter().any(|p| matches!(p, Prim::Plate { id, .. } if id.contains("side-group-line"))), "no hairline over the first");
    // Folded away, the second one's hairline goes with its head.
    let mut a = two_projects("gap-folded");
    a.toggle_fold(Fold::Group(super::titled(&a, "Аналитика")));
    let body = frame(&mut a, Mode::Light);
    let head2 = hit(&body, &BrainAction::Fold(Fold::Group(super::titled(&a, "Аналитика")))).unwrap();
    assert!(plates(&body, "side-group-line").iter().any(|r| r.y < head2.y), "still between the two");
}

#[test]
fn a_dispatcher_on_top_keeps_the_column_of_the_top_s_items() {
    let mut a = app("top-dispatcher");
    a.sessions = vec![info(1, "", Role::Dispatcher, None, State::Idle, None), info(2, "Задача", Role::Chat, Some(1), State::Idle, None)];
    let body = frame(&mut a, Mode::Light);
    let (x, _, _) = text_at(&body, "Диспетчер");
    let (task, _, _) = text_at(&body, "Задача");
    let orb = body.prims.iter().find_map(|p| match p { Prim::Plate { id, rect, .. } if id.contains("side-orb") => Some(*rect), _ => None }).unwrap();
    assert_eq!(x - orb.x, SPARK_TO_TEXT, "the name follows the spark");
    assert_eq!(orb.x - hit(&body, &BrainAction::Select(1)).unwrap().x, 7.0, "its spark where it was, 7 px in");
    assert_eq!(task - hit(&body, &BrainAction::Select(1)).unwrap().x, 38.0, "its task's text where it was, 38 px in");
}

/// How many plates there are whose id has `part`.
fn plates_len(body: &Body, part: &str) -> usize {
    plates(body, part).len()
}
