// SPDX-License-Identifier: FSL-1.1-ALv2
// Copyright (c) 2026 Sergey Nemesh <snemesh@gmail.com>
//! «Задачи» in the window: its presses, its keys (Esc goes
//! back to the chat, typing starts a message to the dispatcher), the
//! sidebar's other ways out of it, and what its controls are to a screen
//! reader or an agent.

use crate::words::pages as w;
use super::{BrainWindow, Focus};
use crate::ui::{BrainAction, TasksAction};
use nova_app::access::{Role, Spec};
use nova_app::{Cx, KeyEvent};
use nova_brain::tasks::board::{self, Filter};
use nova_brain::{BrainApp, Decision, Key};

impl BrainWindow {
    /// A press on the page, or one that leaves it (a chat, a new chat,
    /// another page). True when `action` was the page's alone.
    pub(super) fn tasks_act(&mut self, action: &BrainAction) -> bool {
        let app = &mut self.app;
        let a = match action {
            BrainAction::Dispatcher => {
                app.search = None;
                app.open_tasks_page();
                return true;
            }
            BrainAction::Tasks(a) => a,
            BrainAction::Select(_) | BrainAction::NewChat | BrainAction::Profiles | BrainAction::Project(_) if app.tasks.open => {
                app.close_tasks_page();
                return false;
            }
            _ => return false,
        };
        match a {
            TasksAction::Close => app.close_tasks_page(),
            TasksAction::Talk => {
                app.close_tasks_page();
                app.open_dispatcher();
                self.focus = Focus::Draft;
            }
            TasksAction::Open(id) => app.open_task(*id),
            TasksAction::Answer(id, approval, decision) => app.answer_task(*id, approval, *decision),
            TasksAction::Stop(id) => app.stop_task(*id),
            TasksAction::Archive(id) => app.archive_task(*id),
            TasksAction::Reopen(id) => app.reopen_task(*id),
            TasksAction::Delete(id) => {
                let id = *id;
                self.erase_ask(id, action);
            }
            TasksAction::Filter(f) => {
                // Another group starts at its top.
                app.tasks.filter = *f;
                app.tasks.scroll = 0.0;
            }
            TasksAction::Rest(id, rest) => app.rest_of(*id, *rest),
            TasksAction::Snooze(id) => {
                let id = *id;
                self.snooze_menu(id, action);
            }
            TasksAction::Unsnooze(id) => app.snooze(*id, None),
        }
        true
    }

    /// A key while the page is open: Esc closes it; a letter opens the
    /// dispatcher's conversation and is typed there. True when it was
    /// taken here.
    pub(super) fn tasks_key(&mut self, cx: &mut Cx, k: &KeyEvent) -> bool {
        let Some((key, mods)) = nova_app::edit_key(k) else { return false };
        match key {
            Key::Escape => {
                self.app.close_tasks_page();
                cx.redraw();
                true
            }
            Key::Char(_) if !mods.cmd => {
                self.app.close_tasks_page();
                self.app.open_dispatcher();
                self.focus = Focus::Draft;
                false
            }
            _ => false,
        }
    }
}

/// What a control of the page is to a person.
pub(super) fn spec(app: &BrainApp, a: &TasksAction) -> Spec {
    use Role::*;
    let title = |id: &u64| app.sessions.iter().chain(&app.tasks.archive).find(|s| s.id == *id).map_or_else(String::new, |s| nova_brain::title::shown(&s.title));
    match a {
        TasksAction::Close => Spec::named(Button, crate::words::pages::done()),
        // The button and the line that opens the conversation, by their words.
        TasksAction::Talk => Spec::named(Button, crate::words::pages::open_talk()),
        // The row's line under its name («Ждёт разрешения…», what it did last) is drawn
        // apart from the words that name the row: it goes with it as its value.
        TasksAction::Open(id) => {
            let line = rows(app).into_iter().find(|r| r.info.id == *id).map(|r| r.line.0).filter(|l| !l.is_empty());
            let open = Spec::called(Button, w::open_task(&title(id)));
            match line {
                Some(l) => open.value(l),
                None => open,
            }
        }
        TasksAction::Answer(id, _, Decision::Deny) => Spec::called(Button, w::refuse_task(&title(id))),
        // Told, not pressed through the bus (`access.rs`, «Разрешить»).
        TasksAction::Answer(id, ..) => Spec::called(Button, w::allow_task(&title(id))).disabled(true),
        TasksAction::Stop(id) => Spec::called(Button, w::stop_task(&title(id))),
        TasksAction::Archive(id) => Spec::called(Button, w::archive_task(&title(id))),
        TasksAction::Reopen(id) => Spec::called(Button, w::reopen_task(&title(id))),
        TasksAction::Delete(id) => Spec::called(Button, nova_brain::words::erase::ask(&title(id))),
        TasksAction::Filter(f) => {
            let name = match f {
                Filter::All => w::all_tasks(),
                Filter::Only(g) => g.label(),
            };
            // The chip shows how many are in it («Ждут вас · 2»): so does its value.
            let counts = board::counts(&rows(app));
            let count = match f {
                Filter::All => board::Group::ALL.into_iter().filter(|g| Filter::All.shows(*g)).map(|g| counts[g as usize]).sum(),
                Filter::Only(g) => counts[*g as usize],
            };
            Spec::called(Toggle, name).checked(app.tasks.filter == *f).value(count.to_string())
        }
        TasksAction::Rest(_, true) => Spec::called(Button, crate::words::access::let_rest()),
        TasksAction::Rest(_, false) => Spec::called(Button, crate::words::access::wake_up()),
        TasksAction::Snooze(id) => Spec::called(Button, format!("{} «{}»", nova_brain::words::snooze::snooze(), title(id))),
        TasksAction::Unsnooze(id) => {
            let line = app.sessions.iter().find(|s| s.id == *id).and_then(|s| s.snoozed).map(crate::ui::snooze::back_line);
            Spec::called(Button, nova_brain::words::snooze::unsnooze_task(&title(id))).value(line.unwrap_or_default())
        }
    }
}

/// The page's rows as it draws them now.
fn rows(app: &BrainApp) -> Vec<board::Row<'_>> {
    let now = std::time::SystemTime::now().duration_since(std::time::UNIX_EPOCH).map_or(0, |d| d.as_millis() as i64);
    app.task_rows(now)
}

#[cfg(test)]
mod tests {
    use super::super::{tests::draw, tests::window, Launch};
    use super::*;
    use nova_app::App;
    use nova_brain::tasks::board::Group;
    use nova_brain::{Provider, SessionInfo, State};

    fn session(id: u64, title: &str, state: State, parent: Option<u64>) -> SessionInfo {
        let role = if id == 1 { "dispatcher" } else { "chat" };
        serde_json::from_value(serde_json::json!({ "id": id, "provider": Provider::CLAUDE, "cwd": "/srv", "title": title, "state": state, "role": role, "parent": parent, "updated": id })).unwrap()
    }

    #[test]
    fn the_entry_opens_the_page_with_every_task_and_its_buttons() {
        let (mut w, f) = window("tasks-page", &Launch::default());
        let mut own = session(4, "Свой чат", State::Idle, None);
        own.updated = std::time::SystemTime::now().duration_since(std::time::UNIX_EPOCH).unwrap().as_millis() as i64;
        let old = session(5, "Старый чат", State::Idle, None);
        w.app.sessions = vec![session(1, "Диспетчер", State::Idle, None), session(2, "Тесты NovaOS", State::Working, Some(1)), session(3, "Обнови пакеты", State::Idle, Some(1)), own, old];
        w.app.tasks.archive = vec![session(6, "Скачай Vox", State::Idle, Some(1))];
        w.app.current = Some(1);
        assert!(w.tasks_act(&BrainAction::Dispatcher));
        assert!(w.app.tasks_page_open(), "the entry does something even with the dispatcher shown");
        let prims = draw(&mut w, &f);
        let nodes = w.access(&prims);
        let labels: Vec<&str> = nodes.iter().map(|n| n.label.as_str()).collect();
        for want in [
            crate::words::pages::done(),
            crate::words::pages::open_talk(),
            "Дать задачу Диспетчеру…",
            "Открыть задачу «Тесты NovaOS»",
            "Остановить задачу «Тесты NovaOS»",
            "Задачу «Обнови пакеты» в архив",
            "Открыть задачу «Свой чат»",
            w::all_tasks(),
            "Ждут вас",
            "В работе",
            crate::words::pages::done(),
            "Архив",
        ] {
            assert!(labels.contains(&want), "{want} in {labels:?}");
        }
        assert!(!labels.contains(&"Открыть задачу «Старый чат»"), "a chat finished days ago is in the sidebar, not here");
        assert!(nodes.iter().any(|n| n.label == w::all_tasks() && n.checked == Some(true)));
        assert!(nodes.iter().all(|n| !n.selected), "the chat shown before the page is not what is open");
        w.tasks_act(&BrainAction::Tasks(TasksAction::Filter(Filter::Only(Group::Archived))));
        let prims = draw(&mut w, &f);
        let labels: Vec<String> = w.access(&prims).into_iter().map(|n| n.label).collect();
        assert!(labels.iter().any(|l| l == "Вернуть задачу «Скачай Vox» из архива"), "{labels:?}");
        assert!(!labels.iter().any(|l| l == "Открыть задачу «Тесты NovaOS»"), "the archive alone");
        w.tasks_act(&BrainAction::Tasks(TasksAction::Reopen(6)));
        assert!(w.app.tasks.archive.is_empty(), "out of the archive at once; the list brings it back");
    }

    // #848: a chip was read without the count it shows, a row without its
    // line, and a chosen group that emptied showed nothing at all.
    #[test]
    fn the_page_says_what_it_shows_counts_lines_and_an_empty_group() {
        let (mut w, f) = window("tasks-said", &Launch::default());
        w.app.sessions = vec![session(1, "Диспетчер", State::Idle, None), session(2, "Тесты", State::Working, Some(1)), session(3, "Вопрос", State::Waiting, Some(1))];
        w.tasks_act(&BrainAction::Dispatcher);
        let prims = draw(&mut w, &f);
        let nodes = w.access(&prims);
        let node = |label: &str| nodes.iter().find(|n| n.label == label).unwrap_or_else(|| panic!("{label} in {nodes:?}"));
        assert_eq!(node(w::all_tasks()).value.as_deref(), Some("2"), "«Все · 2»");
        assert_eq!(node(Group::Working.label()).value.as_deref(), Some("1"));
        assert_eq!(node(Group::Archived.label()).value.as_deref(), Some("0"));
        let works = nova_brain::words::tasks::works();
        assert_eq!(node("Открыть задачу «Тесты»").value.as_deref(), Some(works), "what the row says under its name");
        assert_eq!(node("Открыть задачу «Вопрос»").value.as_deref(), Some(nova_brain::words::tasks::waits_answer()));
        w.tasks_act(&BrainAction::Tasks(TasksAction::Filter(Filter::Only(Group::Archived))));
        let prims = draw(&mut w, &f);
        let said: Vec<&str> = prims.iter().filter_map(|p| if let nova_paint::Prim::Text { text, .. } = p { Some(text.as_str()) } else { None }).collect();
        assert!(said.contains(&w::none_in_group()), "the empty archive says so: {said:?}");
    }

    #[test]
    fn review_working_filter_agrees_with_its_count_for_a_mixed_tree() {
        let (mut window, frames) = window("review-tasks-mixed", &Launch::default());
        window.app.sessions = vec![
            session(1, "Диспетчер", State::Idle, None),
            session(2, "Сборка", State::Working, Some(1)),
            session(3, "Вопрос", State::Waiting, Some(2)),
        ];
        window.tasks_act(&BrainAction::Dispatcher);
        window.tasks_act(&BrainAction::Tasks(TasksAction::Filter(Filter::Only(Group::Working))));
        let prims = draw(&mut window, &frames);
        let nodes = window.access(&prims);
        let chip = nodes.iter().find(|n| n.label == Group::Working.label() && n.checked == Some(true)).unwrap();
        let empty = prims.iter().any(|p| matches!(p, nova_paint::Prim::Text { text, .. } if text == w::none_in_group()));
        assert_eq!(empty, chip.value.as_deref() == Some("0"), "active filter count: {:?}", chip.value);
        assert_eq!(chip.value.as_deref(), Some("1"));
        assert!(nodes.iter().any(|n| n.label == w::open_task("Сборка")));
        assert!(!nodes.iter().any(|n| n.label == w::open_task("Вопрос")));
    }

    #[test]
    fn a_task_is_snoozed_from_the_page_and_brought_back() {
        let (mut w, f) = window("tasks-snooze", &Launch::default());
        w.app.sessions = vec![session(1, "Диспетчер", State::Idle, None), session(2, "Тесты", State::Working, Some(1))];
        w.tasks_act(&BrainAction::Dispatcher);
        draw(&mut w, &f);
        w.tasks_act(&BrainAction::Tasks(TasksAction::Snooze(2)));
        let prims = draw(&mut w, &f);
        let labels: Vec<String> = w.access(&prims).into_iter().map(|n| n.label).collect();
        assert!(labels.iter().any(|l| l == "На 3 часа") && labels.iter().any(|l| l == "Своё время…"), "the times over the page: {labels:?}");
        w.snooze_act(&BrainAction::Snooze(crate::ui::snooze::SnoozeAct::Custom(2)));
        let prims = draw(&mut w, &f);
        assert!(w.access(&prims).iter().any(|n| n.label == nova_brain::words::snooze::custom_title()), "and «Своё время…»'s card");
        w.app.snooze_cancel();
        w.app.snooze(2, Some(i64::MAX / 4));
        w.tasks_act(&BrainAction::Tasks(TasksAction::Filter(Filter::Only(Group::Snoozed))));
        let prims = draw(&mut w, &f);
        let back = w.access(&prims).into_iter().find(|n| n.label == "Вернуть «Тесты» сейчас");
        assert!(back.is_some_and(|n| n.value.is_some_and(|v| v.starts_with("Вернётся"))), "named as what it does, with when it would be back");
        let open = w.access(&prims).into_iter().find(|n| n.label == "Открыть задачу «Тесты»");
        assert!(open.is_some_and(|n| n.value.is_some_and(|v| v.starts_with("Вернётся"))), "#848: the row says when it is back");
        // #848: the last one back, «Отложено» stays chosen and says it is empty.
        w.tasks_act(&BrainAction::Tasks(TasksAction::Unsnooze(2)));
        let prims = draw(&mut w, &f);
        let nodes = w.access(&prims);
        let chip = nodes.iter().find(|n| n.label == Group::Snoozed.label());
        assert!(chip.is_some_and(|n| n.checked == Some(true) && n.value.as_deref() == Some("0")), "{nodes:?}");
        assert!(nodes.iter().any(|n| n.label == w::none_in_group()), "the empty group is told: {nodes:?}");
    }

    #[test]
    fn a_task_a_chat_or_esc_leave_the_page() {
        let (mut w, _) = window("tasks-leave", &Launch::default());
        w.app.sessions = vec![session(1, "Диспетчер", State::Idle, None), session(2, "Тесты", State::Idle, Some(1))];
        w.tasks_act(&BrainAction::Dispatcher);
        assert!(w.tasks_act(&BrainAction::Tasks(TasksAction::Open(2))));
        assert_eq!((w.app.tasks_page_open(), w.app.current), (false, Some(2)), "the task is shown");
        w.tasks_act(&BrainAction::Dispatcher);
        assert!(!w.tasks_act(&BrainAction::Select(1)), "the chat is selected as usual");
        assert!(!w.app.tasks_page_open());
        w.tasks_act(&BrainAction::Dispatcher);
        w.tasks_act(&BrainAction::Tasks(TasksAction::Filter(Filter::Only(Group::Working))));
        assert_eq!(w.app.tasks.filter, Filter::Only(Group::Working));
        w.tasks_act(&BrainAction::Tasks(TasksAction::Close));
        assert!(!w.app.tasks_page_open());
    }

    #[test]
    fn the_search_over_the_page_takes_the_letters() {
        use nova_app::{Event, KeyEvent};
        let (mut w, _) = window("tasks-search", &Launch::default());
        w.app.sessions = vec![session(2, "Привет на Rust", State::Idle, None)];
        w.tasks_act(&BrainAction::Dispatcher);
        let key = |w: &mut BrainWindow, c: char, ctrl: bool| {
            let mods = nova_app::Mods { ctrl, ..Default::default() };
            w.event(&mut Cx::default(), Event::Key(KeyEvent { key: nova_app::Key::Char(c), mods, text: None, repeat: false }));
        };
        key(&mut w, 'k', true);
        key(&mut w, 'r', false);
        let typed = w.app.search.as_ref().map(|s| s.field.text().to_string());
        assert_eq!(typed.as_deref(), Some("r"), "the letter is the query's");
        assert!(w.app.tasks_page_open(), "and does not start a message to the dispatcher");
        assert_eq!(w.app.sessions.len(), 1, "no dispatcher is made");
        w.event(&mut Cx::default(), Event::Key(KeyEvent { key: nova_app::Key::Escape, mods: Default::default(), text: None, repeat: false }));
        assert!(w.app.search.is_none() && w.app.tasks_page_open(), "Esc closes the search first");
        key(&mut w, 'k', true);
        key(&mut w, 'r', false);
        w.event(&mut Cx::default(), Event::Key(KeyEvent { key: nova_app::Key::Enter, mods: Default::default(), text: None, repeat: false }));
        assert_eq!((w.app.tasks_page_open(), w.app.current), (false, Some(2)), "Enter shows the chat found in the page's place");
    }
}
