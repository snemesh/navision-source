// SPDX-License-Identifier: FSL-1.1-ALv2
// Copyright (c) 2026 Sergey Nemesh <snemesh@gmail.com>
use super::*;
use crate::listing::tests::app;
use nova_agent::board::{Author, Item, Note};
use nova_words::lang::{with, Lang};
use std::sync::mpsc::channel;

fn item(id: &str, title: &str, session: Option<u64>, after: &[&str]) -> Item {
    Item { id: id.into(), title: title.into(), goal: format!("цель {id}"), session, after: after.iter().map(|s| s.to_string()).collect(),
        owns: vec![format!("crates/{id}")], ..Item::default() }
}

fn work(item: Item, stand: Stand) -> Work {
    Work { item, stand, ..Work::default() }
}

/// A board of project «p»: w1 reached, w2 at work (session 42), w3 after w2, w4 dropped.
fn view() -> View {
    let mut dropped = item("w4", "старое", None, &[]);
    dropped.end = Some(nova_agent::board::End { status: nova_agent::ledger::Status::Dropped, why: "не нужно".into(), at: 1 });
    let works = vec![
        work(item("w1", "провод", Some(41), &[]), Stand::Reached),
        work(item("w2", "страница", Some(42), &["w1"]), Stand::AtWork),
        work(item("w3", "проверка", None, &["w1", "w2"]), Stand::Planned),
        work(dropped, Stand::Dropped),
    ];
    let note = Note { id: 7, kind: Kind::Contract, text: "формат не меняем".into(), author: Author { session: Some(42), profile: None }, ..Note::default() };
    View { project: "p".into(), name: "Веб".into(), revision: 5, goal: "Быстрый сайт".into(), works, notes: vec![Told { note, hidden: false }],
        ..View::default() }
}

fn session(id: u64, title: &str) -> nova_agent::wire::SessionInfo {
    let mut s: nova_agent::wire::SessionInfo = serde_json::from_str(&format!(r#"{{"id":{id},"provider":"claude","cwd":"/p","state":"working"}}"#)).unwrap();
    s.title = title.into();
    s
}

/// The answer the service gives to the request now.
fn answer(a: &mut BrainApp, got: Result<View, String>) {
    let (tx, rx) = channel();
    tx.send(got).unwrap();
    a.board.rx = Some(rx);
    assert!(a.take_board());
}

#[test]
fn the_plan_says_where_each_work_stands_and_who_does_it() {
    let mut a = app();
    a.sessions = vec![session(42, "Страница доски")];
    a.show_board(view());
    with(Lang::Ru, || {
        let lines = a.board_lines();
        let said: Vec<(&str, &str)> = lines.iter().map(|l| (l.work.item.id.as_str(), l.said.as_str())).collect();
        assert_eq!(said, [("w1", "Готово"), ("w2", "Делает «Страница доски»"), ("w3", "Начнётся после w2")], "the dropped work is not listed, w1 is reached");
        assert_eq!(lines[1].tone, Tone::Doing);
        assert_eq!(a.board().ended_count(), 1);
        assert_eq!(a.board().progress(), (1, 3), "the dropped work does not count");
        a.board_toggle_ended();
        assert_eq!(a.board_lines().len(), 4);
        assert_eq!(a.board_author(&a.board().view.as_ref().unwrap().notes[0]), "Задача «Страница доски»");
    });
}

#[test]
fn a_panel_writes_only_what_changed_and_a_new_work_needs_its_title() {
    let mut a = app();
    a.show_board(view());
    a.board_pick("w3");
    let panel = a.board().panel.as_ref().unwrap();
    assert_eq!((panel.owns.text(), panel.after.clone(), panel.started), ("crates/w3", vec!["w1".to_string(), "w2".to_string()], false));
    assert_eq!(panel.plan(a.board().panel_work().map(|w| &w.item)), Ok(None), "nothing typed: nothing to write");
    let panel = a.board.panel.as_mut().unwrap();
    panel.owns = Draft::new("crates/w3, scripts/check-board\n");
    panel.toggle_after("w2");
    let plan = panel.plan(Some(&a.board.view.as_ref().unwrap().works[2].item)).unwrap().unwrap();
    assert_eq!((plan.id.as_deref(), plan.title, plan.after), (Some("w3"), None, Some(vec!["w1".to_string()])));
    assert_eq!(plan.owns, Some(vec!["crates/w3".to_string(), "scripts/check-board".to_string()]));

    a.board_pick("w2");
    assert!(a.board().panel.as_ref().unwrap().started, "a started work's goal is its task's");
    assert!(a.board().panel.as_ref().unwrap().draft(Field::Why).is_none());
    a.board_pick("w2");
    assert!(a.board().panel.is_none(), "its row again closes it");

    a.board_new_work();
    with(Lang::Ru, || {
        a.board_save_work();
        assert_eq!((a.board().status.as_deref(), a.board().pending), (Some("Назовите работу."), None), "nothing is asked of the service");
    });
    a.board.panel.as_mut().unwrap().title = Draft::new("замер");
    a.board_save_work();
    assert_eq!(a.board().pending, Some(Pending::Work));
    answer(&mut a, Ok(view()));
    assert!(a.board().panel.is_none() && a.board().pending.is_none(), "the board's answer closes the panel");
}

#[test]
fn a_refused_write_keeps_what_was_typed_and_says_why() {
    let mut a = app();
    a.show_board(view());
    a.board.note.text = Draft::new("ключ кэша — путь");
    a.board_kind(Kind::Finding);
    a.board_for(Some("w2"));
    a.board_write_note();
    assert_eq!(a.board().pending, Some(Pending::Note));
    a.board_write_note();
    with(Lang::Ru, || answer(&mut a, Err("no work w9 on the board".into())));
    assert_eq!(a.board().note.text.text(), "ключ кэша — путь");
    assert!(a.board().status.as_deref().is_some_and(|s| s.starts_with("Не сохранено")), "{:?}", a.board().status);
    a.board_write_note();
    answer(&mut a, Ok(view()));
    assert!(a.board().note.text.is_empty() && a.board().note.for_items.is_empty());
    assert_eq!(a.board().note.kind, Kind::Finding, "the next note keeps the kind");
}

#[test]
fn a_note_and_a_work_are_taken_off_only_with_why() {
    let mut a = app();
    a.show_board(view());
    a.board_remove_ask(7);
    assert_eq!(a.board().focus, Some(Field::Removal));
    a.board_remove();
    assert!(a.board().pending.is_none(), "why first");
    a.board_paste("сделано\nв w1");
    assert_eq!(a.board().removing.as_ref().unwrap().1.text(), "сделано в w1", "a one-line field takes a paste on one line");
    a.board_remove();
    assert_eq!(a.board().pending, Some(Pending::Remove));
    answer(&mut a, Ok(view()));
    assert!(a.board().removing.is_none() && a.board().focus.is_none());

    a.board_pick("w3");
    a.board_drop_ask();
    a.board_drop();
    assert!(a.board().pending.is_none());
    a.board_paste("не нужна");
    a.board_drop();
    assert_eq!(a.board().pending, Some(Pending::Drop));
}

#[test]
fn the_board_shown_is_read_again_when_the_service_says_it_changed() {
    let mut a = app();
    a.show_board(view());
    let same = Tally { project: "p".into(), revision: 5, works: 3, reached: 1, stands: vec![Stand::Reached, Stand::AtWork, Stand::Planned,
        Stand::Dropped], empty: false };
    a.board_heard(vec![same.clone()]);
    assert!(a.board().pending.is_none(), "as shown: nothing read");
    assert_eq!(a.board_tally("p").as_deref(), Some("1/3"));
    let moved = Tally { stands: vec![Stand::Reached, Stand::Waits, Stand::Planned, Stand::Dropped], ..same.clone() };
    a.board_heard(vec![moved]);
    assert_eq!(a.board().pending, Some(Pending::Read), "a work's session moved");
    a.board_heard(vec![Tally { revision: 6, ..same.clone() }]);
    answer(&mut a, Ok(view()));
    assert_eq!(a.board().pending, Some(Pending::Read), "a change heard while reading is read after it");
    let other = Tally { project: "q".into(), empty: true, ..same };
    a.board_heard(vec![other]);
    assert_eq!(a.board_tally("q"), None, "an empty board has no word in the sidebar");
    a.boards_relisted();
    assert_eq!(a.board_tally("p"), None);
}

#[test]
fn tab_goes_through_the_fields_on_the_page_and_the_goal_is_written_once() {
    let mut a = app();
    a.show_board(view());
    a.board_tab();
    assert_eq!(a.board().focus, Some(Field::Note));
    a.board_pick("w3");
    a.board_tab();
    assert_eq!(a.board().fields(), [Field::Title, Field::Why, Field::Done, Field::Owns, Field::Note]);
    assert_eq!(a.board().focus, Some(Field::Title));
    a.board_edit_goal();
    assert_eq!(a.board().focus, Some(Field::Goal));
    let (typed, _) = a.board_key(Key::Char('Н'), Mods::default(), &crate::Lines::default());
    assert!(typed && a.board().goal.as_ref().unwrap().text() == "Н", "the goal was selected: typing replaces it");
    assert!(!a.board_key(Key::Enter, Mods::default(), &crate::Lines::default()).0, "Enter is the page's: it saves");
    a.board.goal = Some(Draft::new("Быстрый сайт"));
    a.board_save_goal();
    assert!(a.board().goal.is_none() && a.board().pending.is_none(), "the same goal writes nothing");
}

#[test]
fn a_saves_answer_closes_only_the_panel_it_saved() {
    let mut a = app();
    a.show_board(view());
    a.board_pick("w3");
    a.board.panel.as_mut().unwrap().title = crate::Draft::new("новое имя");
    a.board_save_work();
    assert!(a.board.busy(), "the save is under way");
    a.board_pick("w2");
    answer(&mut a, Ok(view()));
    assert_eq!(a.board.panel.as_ref().and_then(|p| p.work.as_deref()), Some("w2"), "w2's panel, opened meanwhile, stays (#2274)");
}
