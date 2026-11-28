// SPDX-License-Identifier: FSL-1.1-ALv2
// Copyright (c) 2026 Sergey Nemesh <snemesh@gmail.com>
//! Restoring a work item and its goal when its archived session returns.

use super::*;

// A task archived with its goal open hands its goal back to the board, where its dispatcher may write it anew
// (`plan_set` on a work that waits for its decision). Brought back from the archive, the task took the work
// back and the board forgot the new goal and «reached when»: its ledger kept the old ones, so the dispatcher's
// change was lost everywhere and the task went on to the goal nobody wanted any more.
#[test]
fn a_task_back_from_the_archive_takes_its_work_with_the_goal_its_dispatcher_wrote_meanwhile() {
    let (mut w, d, folder, _) = project();
    let tools = tools(&w);
    seen(w.ask_as(&tools, work("кэш", "Страница берётся из кэша", &[])));
    let task = session(&mut w, &folder, Some(d));
    seen(w.ask_as(&tools, start("w1", task)));
    assert!(!matches!(w.ask(Request::Close { id: task }), Message::Error { .. }));
    let item = Plan { id: Some("w1".into()), goal: Some("Страница из кэша за 100 мс".into()), done_when: Some("замер < 100 мс".into()), ..Plan::default() };
    let (board, _) = seen(w.ask_as(&tools, plan(None, PlanChange { item: Some(item), ..PlanChange::default() })));
    assert_eq!(board.works[0].item.goal, "Страница из кэша за 100 мс", "the work waits for a decision: its goal is the board's");
    assert_eq!(w.ask(Request::reopen(task)), Message::Ok);
    while w.hub.preparing.contains_key(&task) {
        w.next();
    }
    let (board, _) = seen(w.ask_as(&tools, read(None)));
    assert_eq!(board.works[0].item.session, Some(task), "the task took its work back");
    let entry = w.hub.sessions[&task].info.goal.clone().unwrap();
    let shown = (board.works[0].item.goal.as_str(), entry.goal.as_str(), entry.done_when.as_str(), entry.status);
    assert_eq!(shown, ("", "Страница из кэша за 100 мс", "замер < 100 мс", Status::Open), "the dispatcher's goal is lost: {entry:?}");
    assert_eq!(entry.history.last().map(|h| h.goal.as_str()), Some("Страница берётся из кэша"), "the old goal goes to the history");
}

// Its neighbour: nothing was written meanwhile, and the task takes its work back with its ledger entry as it was.
#[test]
fn a_task_back_from_the_archive_keeps_its_own_goal_when_nobody_wrote_a_new_one() {
    let (mut w, d, folder, _) = project();
    let tools = tools(&w);
    seen(w.ask_as(&tools, work("кэш", "Страница берётся из кэша", &[])));
    let task = session(&mut w, &folder, Some(d));
    seen(w.ask_as(&tools, start("w1", task)));
    assert!(!matches!(w.ask(Request::Close { id: task }), Message::Error { .. }));
    let item = Plan { id: Some("w1".into()), title: Some("кэш страниц".into()), ..Plan::default() };
    seen(w.ask_as(&tools, plan(None, PlanChange { item: Some(item), ..PlanChange::default() })));
    assert_eq!(w.ask(Request::reopen(task)), Message::Ok);
    while w.hub.preparing.contains_key(&task) {
        w.next();
    }
    let (board, _) = seen(w.ask_as(&tools, read(None)));
    assert_eq!((board.works[0].item.session, board.works[0].item.title.as_str()), (Some(task), "кэш страниц"));
    let entry = w.hub.sessions[&task].info.goal.clone().unwrap();
    assert_eq!((entry.goal.as_str(), entry.done_when.as_str(), entry.history.len()), ("Страница берётся из кэша", "тест зелёный", 0));

    // Saving the same criterion again must not turn it into a new goal.
    assert!(!matches!(w.ask(Request::Close { id: task }), Message::Error { .. }));
    let same = Plan { id: Some("w1".into()), done_when: Some(entry.done_when.clone()), ..Plan::default() };
    seen(w.ask_as(&tools, plan(None, PlanChange { item: Some(same), ..PlanChange::default() })));
    assert_eq!(w.ask(Request::reopen(task)), Message::Ok);
    assert_eq!(w.hub.sessions[&task].info.goal.as_ref(), Some(&entry));
}
