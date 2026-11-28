// SPDX-License-Identifier: FSL-1.1-ALv2
// Copyright (c) 2026 Sergey Nemesh <snemesh@gmail.com>
use super::super::tests::{app, marks, theme, Mono};
use super::super::{brain_body, BrainAction, Body, DraftView, FieldSpots, Mode, Selection, TranscriptRows};
use super::*;
use nova_brain::board::{Told, View, Work};
use nova_agent::board::{Author, Item, Note};

fn work(id: &str, title: &str, stand: Stand, session: Option<u64>, after: &[&str]) -> Work {
    let item = Item { id: id.into(), title: title.into(), session, after: after.iter().map(|s| s.to_string()).collect(),
        owns: vec![format!("crates/{id}")], ..Item::default() };
    Work { item, stand, ..Work::default() }
}

fn view() -> View {
    let works = vec![
        work("w1", "Окно читает доску", Stand::Reached, Some(41), &[]),
        work("w2", "Страница доски", Stand::AtWork, Some(42), &["w1"]),
        work("w3", "Проверка в копии", Stand::Planned, None, &["w2"]),
    ];
    let note = Note { id: 7, kind: Kind::Contract, text: "Формат ответа не меняем".into(), for_items: vec!["w2".into()],
        author: Author { session: None, profile: None }, ..Note::default() };
    View { project: "p1".into(), name: "NovaOS".into(), revision: 3, goal: "Доска видна человеку".into(), works, notes: vec![Told { note,
        hidden: false }], ..View::default() }
}

fn drawn(a: &mut nova_brain::BrainApp, size: (f32, f32)) -> (Vec<String>, Vec<BrainAction>) {
    let t = theme();
    let (mut sel, mut draft, mut spots, mut rows) = (Selection::default(), DraftView::default(), FieldSpots::default(), TranscriptRows::default());
    let Body { prims, hits, .. } = brain_body(a, marks(&mut sel, &mut draft, &mut spots, &mut rows), size, &t, Mode::Light, true, &mut Mono);
    let texts = prims.iter().filter_map(|p| if let nova_paint::Prim::Text { text, .. } = p { Some(text.clone()) } else { None }).collect();
    (texts, hits.into_iter().map(|h| h.action).collect())
}

#[test]
fn the_page_shows_the_goal_the_plan_and_the_notes_with_their_presses() {
    let mut a = app();
    a.show_board(view());
    let (_, hits) = drawn(&mut a, (1300.0, 900.0));
    assert!(!hits.contains(&BrainAction::Board(BoardAct::Write)), "nothing typed: nothing to write");
    a.board_mut().note.text = nova_brain::Draft::new("ключ кэша");
    let (texts, hits) = drawn(&mut a, (1300.0, 900.0));
    for said in ["Доска видна человеку", "Готово 1 из 3", "План", "Окно читает доску", "Готово", "Начнётся после w2", "Заметки",
        "Формат ответа не меняем", "Вы"] {
        assert!(texts.iter().any(|t| t == said), "{said}: {texts:?}");
    }
    assert!(texts.iter().any(|t| t.starts_with("Делает")), "{texts:?}");
    for press in [BoardAct::EditGoal, BoardAct::NewWork, BoardAct::Pick("w2".into()), BoardAct::Write, BoardAct::Remove(7),
        BoardAct::Kind(Kind::Finding), BoardAct::For(Some("w3".into())), BoardAct::Field(Field::Note)] {
        assert!(hits.contains(&BrainAction::Board(press.clone())), "{press:?}");
    }
    assert!(!hits.contains(&BrainAction::Board(BoardAct::For(Some("w1".into())))), "a note is not written for a work that ended");
}

#[test]
fn a_work_opens_its_panel_beside_the_plan_and_in_its_place_in_a_narrow_window() {
    let mut a = app();
    a.show_board(view());
    a.board_pick("w3");
    let (texts, hits) = drawn(&mut a, (1400.0, 900.0));
    assert!(texts.iter().any(|t| t == "w3 · Проверка в копии"), "{texts:?}");
    assert!(texts.iter().any(|t| t == "Окно читает доску"), "the plan stays beside the panel");
    for press in [BoardAct::Field(Field::Title), BoardAct::Field(Field::Why), BoardAct::Field(Field::Owns), BoardAct::After("w2".into()),
        BoardAct::SaveWork, BoardAct::DropAsk, BoardAct::ClosePanel] {
        assert!(hits.contains(&BrainAction::Board(press.clone())), "{press:?}");
    }
    let (texts, _) = drawn(&mut a, (760.0, 900.0));
    assert!(texts.iter().any(|t| t == "w3 · Проверка в копии") && !texts.iter().any(|t| t == "Окно читает доску"), "narrow: the panel alone: {texts:?}");

    a.board_pick("w2");
    let (_, hits) = drawn(&mut a, (1400.0, 900.0));
    assert!(!hits.contains(&BrainAction::Board(BoardAct::Field(Field::Why))), "a started work's goal is not typed here");
}

#[test]
fn the_sidebar_and_the_projects_menu_lead_to_the_board() {
    let mut a = app();
    a.board_heard(vec![nova_brain::board::Tally { project: "p1".into(), revision: 3, works: 3, reached: 1, ..Default::default() }]);
    assert_eq!(a.board_tally("p1").as_deref(), Some("1/3"));
    a.projects.popup = Some(nova_brain::project::Popup::Project { id: "p1".into(), at: (100.0, 100.0) });
    let (_, hits) = drawn(&mut a, (1300.0, 900.0));
    assert!(hits.contains(&BrainAction::Board(BoardAct::Show("p1".into()))), "the project's menu has «Доска проекта»");
}

/// The plan's words and its «Показать завершённые» (#2842): every state of it, narrow and wide, light and dark —
/// the empty words' place and the button's do not meet, no text of the page lies on the button but its own
/// label, and the button stays inside «План», above «Заметки».
#[test]
fn the_ended_button_lies_on_no_words_of_the_plan() {
    let ended = |id: &str| {
        let mut w = work(id, "Готовая работа", Stand::Reached, Some(41), &[]);
        w.item.end = Some(nova_agent::board::End { status: nova_agent::ledger::Status::Reached, why: String::new(), at: 0 });
        w
    };
    let states: Vec<(&str, Vec<Work>, bool)> = vec![
        ("nothing at all", vec![], false),
        ("only ended, hidden", vec![ended("w1"), ended("w2")], false),
        ("only ended, shown", vec![ended("w1"), ended("w2")], true),
        ("open and ended, hidden", vec![ended("w1"), work("w2", "Открытая", Stand::Planned, None, &[])], false),
        ("open and ended, shown", vec![ended("w1"), work("w2", "Открытая", Stand::Planned, None, &[])], true),
        ("only open", vec![work("w2", "Открытая", Stand::Planned, None, &[])], false),
    ];
    let t = theme();
    for (state, works, shown) in states {
        for size in [(520.0, 700.0), (900.0, 700.0), (1400.0, 900.0)] {
            for mode in [Mode::Light, Mode::Dark] {
                let mut a = app();
                a.show_board(View { works: works.clone(), notes: vec![], ..view() });
                a.board_mut().ended = shown;
                let (mut sel, mut draft, mut spots, mut rows) =
                    (Selection::default(), DraftView::default(), FieldSpots::default(), TranscriptRows::default());
                let Body { prims, hits, said, .. } = brain_body(&mut a, marks(&mut sel, &mut draft, &mut spots, &mut rows), size, &t, mode, true, &mut Mono);
                let texts: Vec<(f32, String)> =
                    prims.iter().filter_map(|p| if let nova_paint::Prim::Text { pos, text, .. } = p { Some((pos.1, text.clone())) } else { None }).collect();
                let at = |said: &str| texts.iter().find(|(_, t)| t == said).map(|(y, _)| *y);
                let empty = if works.is_empty() { "Работ пока нет" } else { "Все работы завершены" };
                let quiet = said.iter().find(|s| s.text.starts_with(empty)).map(|s| s.rect);
                let open = works.iter().any(|w| !w.item.over());
                assert_eq!(quiet.is_some(), !open && !shown || works.is_empty(), "{state} {size:?}: the empty words: {texts:?}");
                let button = hits.iter().find(|h| h.action == BrainAction::Board(BoardAct::Ended));
                let Some(button) = button else {
                    assert!(works.iter().all(|w| !w.item.over()), "{state} {size:?}: ended works and no button");
                    continue;
                };
                let r = button.rect;
                let over = works.iter().filter(|w| w.item.over()).count();
                let label = if shown { "Скрыть завершённые".to_string() } else { format!("Показать завершённые ({over})") };
                if let Some(q) = quiet {
                    let apart = q.y + q.h <= r.y || r.y + r.h <= q.y || q.x + q.w <= r.x || r.x + r.w <= q.x;
                    assert!(apart, "{state} {size:?} {mode:?}: the empty words {q:?} and «{label}» {r:?} share a place");
                }
                for (y, text) in &texts {
                    if *text != label && *y >= r.y - 4.0 && *y <= r.y + r.h + 4.0 {
                        panic!("{state} {size:?} {mode:?}: «{text}» at y {y} lies on «{label}» {r:?}");
                    }
                }
                let plan = at("План").expect("План");
                let notes = at("Заметки").expect("Заметки");
                assert!(r.y > plan && r.y + r.h < notes - 16.0, "{state} {size:?}: the button {r:?} between План {plan} and Заметки {notes}");
            }
        }
    }
}
