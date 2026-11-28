// SPDX-License-Identifier: FSL-1.1-ALv2
// Copyright (c) 2026 Sergey Nemesh <snemesh@gmail.com>
use super::*;
use crate::{Autonomy, NewChat, Provider};
use std::sync::Arc;

fn offline() -> BrainApp {
    let chat = NewChat { provider: Provider::CLAUDE, model: None, autonomy: Autonomy::Ask, cwd: "/".into(), profile: None };
    BrainApp::new("/nonexistent/nova-brain-tidy.sock".into(), chat, Arc::new(|| {}))
}

#[test]
fn finished_tasks_are_listed_and_archived_together() {
    let mut app = offline();
    app.tidy_finished("p1", (0.0, 0.0));
    let asked = app.tap_requests();
    let done = |id| Done { root: None, id, title: format!("задача {id}"), bytes: 2_000_000_000 };
    app.tidy_finished_read(app.tidy.scan, Ok(Found { sessions: (1..=7).map(done).collect(), kept: vec![] }));
    let lines = app.tidy_lines();
    assert_eq!(lines[0].text, "Можно архивировать: 7 задач, до 14,0 ГБ");
    assert_eq!(lines.len(), 1 + 5 + 1 + 1, "five named, the rest counted, then the button: {lines:?}");
    assert_eq!(lines[6].text, "и ещё 2");
    assert_eq!(lines[7].press, Some(Press::Archive));
    app.tidy_press(Press::Archive);
    assert_eq!(app.tidy_lines(), vec![Line::said(w::archiving())]);
    app.tidy_press(Press::Archive);
    assert_eq!(asked.try_iter().filter(|(req, _)| matches!(req, Req::ArchiveFinished { project, sessions, .. }
        if project == "p1" && sessions.len() == 7)).count(), 1);
    app.tidy_archived(app.tidy.scan, vec!["В архиве: 7 задач".into()]);
    assert_eq!(app.tidy_lines(), vec![Line::said("В архиве: 7 задач")]);
}

/// The sidebar showed tasks done, and the menu said «Завершённых задач
/// нет» over them: each was held back for its work no remote had. The
/// menu says nothing may go without loss, and names each task with why.
#[test]
fn tasks_held_back_are_named_with_why_not_hidden_as_none() {
    use nova_agent::finished::{Checked, Verdict};
    let mut app = offline();
    app.tidy_finished("p1", (0.0, 0.0));
    let kept = |id, verdict| Checked { id, title: format!("задача {id}"), bytes: 0, verdict };
    let unpushed = kept(1, Verdict::Unpushed { branch: "nova/s1".into(), commits: 2 });
    app.tidy_finished_read(app.tidy.scan, Ok(Found { sessions: vec![], kept: vec![unpushed.clone(), kept(2, Verdict::Open)] }));
    let texts: Vec<String> = app.tidy_lines().into_iter().map(|l| l.text).collect();
    let rows = ["Не отправлено коммитов: 2 в nova/s1 — задача 1", "Открыта у вас — задача 2"];
    assert_eq!(texts, ["Без потерь архивировать пока нечего", "Остаются: 2 задачи", rows[0], rows[1]]);
    // With some to archive, the held ones follow the button.
    app.tidy_finished("p1", (0.0, 0.0));
    let done = Done { root: None, id: 3, title: "задача 3".into(), bytes: 0 };
    app.tidy_finished_read(app.tidy.scan, Ok(Found { sessions: vec![done], kept: vec![unpushed] }));
    let lines = app.tidy_lines();
    assert_eq!(lines.iter().position(|l| l.press == Some(Press::Archive)), Some(2), "{lines:?}");
    assert_eq!(lines[3].text, "Остаются: 1 задача");
    // Nothing rests at all: none, as before.
    app.tidy_finished("p1", (0.0, 0.0));
    app.tidy_finished_read(app.tidy.scan, Ok(Found::default()));
    assert_eq!(app.tidy_lines(), vec![Line::said("Завершённых задач нет")]);
}

#[test]
fn a_late_scan_cannot_put_another_projects_tasks_under_the_button() {
    let mut app = offline();
    app.tidy_finished("first", (10.0, 12.0));
    let old = app.tidy.scan;
    app.tidy_finished("second", (40.0, 20.0));
    app.tidy_finished_read(old, Ok(Found { sessions: vec![Done { root: None, id: 7, title: "first".into(), bytes: 0 }], kept: vec![] }));
    assert_eq!(app.tidy_lines(), [Line::said(w::reading())]);
    app.tidy_archived(old, vec!["old result".into()]);
    assert_eq!(app.tidy_lines(), [Line::said(w::reading())]);
    app.tidy_finished_read(app.tidy.scan, Ok(Found::default()));
    assert_eq!(app.tidy_lines(), [Line::said(w::no_finished())]);
}
