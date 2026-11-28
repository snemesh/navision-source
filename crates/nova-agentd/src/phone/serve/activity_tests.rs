// SPDX-License-Identifier: FSL-1.1-ALv2
// Copyright (c) 2026 Sergey Nemesh <snemesh@gmail.com>
//! The activity projection: what the phone that asked for activity sees of a journal, and what it never sees.
use super::*;
use nova_agent::{Approval, FileDiff};

const PUSH: &str = "git push -u origin nova/s1 && gh pr create --draft --title \"Телефон\"";

fn agent(seq: u64, event: Event) -> Entry { Entry { seq, at: 1_000 + seq as i64, item: Item::Agent { event } } }
fn command(c: &str) -> Tool { Tool::Command { command: c.into(), cwd: None } }
fn shown(projection: &Projection, entries: Vec<Entry>) -> Vec<Content> { entries.into_iter().map(|e| projection.entry(e).content).collect() }
fn live() -> Projection { Projection::Activity(Seen::new(vec![], 0)) }

#[test]
fn a_command_approval_is_in_the_stream_with_its_summary_and_waits() {
    let ask = agent(12, Event::Approval(Approval { id: "codex-0".into(), tool: command(PUSH), reason: None }));
    let e = live().entry(ask.clone());
    assert_eq!((e.seq, e.at), (12, 1_012), "where and when it was asked: the card's revision is this seq");
    assert_eq!(e.content, Content::Asked { item: "codex-0".into(), kind: AskKind::Approval, text: format!("$ {PUSH}"), open: true });
    // Read back later: it waits only while the computer still has it pending.
    let replayed = |pending: Vec<String>| Projection::Activity(Seen::new(pending, 20)).entry(ask.clone()).content;
    assert!(matches!(replayed(vec!["codex-0".into()]), Content::Asked { open: true, .. }));
    assert!(matches!(replayed(vec![]), Content::Asked { open: false, .. }), "settled while the phone was away");
    // The text projection of the same journal stays as it was.
    assert_eq!(Projection::Text.entry(ask).content, Content::Withheld);
}

#[test]
fn an_answer_marks_it_answered() {
    let answered = |decision| live().entry(Entry { seq: 13, at: 0, item: Item::Answered { approval: "codex-0".into(), decision } }).content;
    assert_eq!(answered(Decision::Allow), Content::Settled { item: "codex-0".into(), how: Settlement::Allowed });
    assert_eq!(answered(Decision::Deny), Content::Settled { item: "codex-0".into(), how: Settlement::Denied });
    assert_eq!(answered(Decision::AllowSession), Content::Settled { item: "codex-0".into(), how: Settlement::AllowedForSession });
    assert_eq!(live().entry(agent(14, Event::Withdrawn { approval: "codex-0".into() })).content,
        Content::Settled { item: "codex-0".into(), how: Settlement::Withdrawn });
}

#[test]
fn questions_and_asks_to_archive_are_asked_as_their_cards() {
    let ask = Tool::Other { name: QUESTION_TOOL.into(), input: serde_json::json!({"questions": [{"question": "Какой формат?", "header": "Формат",
        "multiSelect": false, "options": [{"label": "PDF", "description": ""}]}]}) };
    let e = live().entry(agent(3, Event::Approval(Approval { id: "toolu_q".into(), tool: ask, reason: None })));
    assert_eq!(e.content, Content::Asked { item: "toolu_q".into(), kind: AskKind::Question, text: "Какой формат?".into(), open: true });
}

#[test]
fn steps_arrive_in_order_in_the_windows_words() {
    let journal = vec![
        Entry { seq: 1, at: 0, item: Item::user("опубликуй") },
        agent(2, Event::TurnStarted),
        agent(3, Event::ToolStarted { id: "s".into(), tool: Tool::Other { name: "ToolSearch".into(), input: serde_json::Value::Null } }),
        agent(4, Event::ToolStarted { id: "r".into(), tool: Tool::Read { path: "/srv/x/Cargo.toml".into() } }),
        agent(5, Event::ToolFinished { id: "r".into(), ok: true, output: "[package]".into() }),
        agent(6, Event::ToolStarted { id: "g".into(), tool: Tool::Search { query: "fn entry".into() } }),
        agent(7, Event::ToolStarted { id: "c".into(), tool: command("cargo test -p nova-phone\necho done") }),
        agent(8, Event::ToolStarted { id: "t".into(), tool: Tool::Other { name: "dispatch · start_task".into(),
            input: serde_json::json!({"task": "Прогони тесты"}) } }),
        agent(9, Event::Stalled),
        agent(10, Event::Text { id: "m".into(), delta: "Готово".into() }),
        agent(11, Event::TurnFinished { ok: true, error: None }),
    ];
    let got = shown(&live(), journal);
    let step = |call: &str, kind, text: &str| Content::Step { call: call.into(), kind, text: text.into() };
    assert_eq!(got, vec![
        Content::User { text: "опубликуй".into() },
        Content::TurnStarted,
        Content::Withheld,
        step("r", StepKind::Read, "Прочитать /srv/x/Cargo.toml"),
        Content::StepEnded { call: "r".into(), ok: true },
        step("g", StepKind::Search, "Найти «fn entry»"),
        step("c", StepKind::Command, "$ cargo test -p nova-phone …"),
        step("t", StepKind::Tasks, "Поставить задачу «Прогони тесты»"),
        Content::Stalled,
        Content::Text { text: "Готово".into() },
        Content::TurnFinished { ok: true },
    ], "one entry per journal entry, the bookkeeping withheld");
    let note = Entry { seq: 12, at: 0, item: Item::said_by(nova_agent::wire::UPDATES, "[обновления задач]\nЗадача 2: план 3/5") };
    assert_eq!(live().entry(note).content, Content::Note { kind: NoteKind::Updates, text: "[обновления задач]\nЗадача 2: план 3/5".into() });
}

#[test]
fn raw_outputs_never_appear() {
    const RAW: &str = "RAW-OUTPUT-7f3a";
    let diff = FileDiff { path: "/srv/x/a.rs".into(), hunks: format!("@@ -1 +1 @@\n+{RAW}"), added: 1, ..FileDiff::default() };
    let journal = vec![
        agent(1, Event::ToolStarted { id: "c".into(), tool: command("cat secrets.txt") }),
        agent(2, Event::ToolOutput { id: "c".into(), delta: RAW.into() }),
        agent(3, Event::ToolFinished { id: "c".into(), ok: false, output: format!("Exit code 1\n{RAW}") }),
        agent(4, Event::ToolStarted { id: "e".into(), tool: Tool::Edit { path: "/srv/x/a.rs".into(), diff: Some(format!("+{RAW}")), files: vec![diff] } }),
        agent(5, Event::Thinking { id: "k".into(), delta: RAW.into() }),
        Entry { seq: 6, at: 0, item: Item::Quick { text: RAW.into(), noted: false } },
        agent(7, Event::Sub { parent: "c".into(), event: Box::new(Event::Text { id: "x".into(), delta: RAW.into() }) }),
    ];
    let got = shown(&live(), journal);
    assert!(!format!("{got:?}").contains(RAW), "{got:?}");
    assert_eq!(got[2], Content::StepEnded { call: "c".into(), ok: false }, "how it ended, not what it printed");
    assert_eq!(got[3], Content::Step { call: "e".into(), kind: StepKind::Edit, text: "Изменить /srv/x/a.rs".into() }, "the file, not its diff");
}

#[test]
fn a_line_is_one_line_within_its_bound_and_without_its_secrets() {
    let token = &format!("ghp_{}", "0123456789abcdefABCDEF0123456789abcd");
    let Content::Step { text, .. } = live().entry(agent(1, Event::ToolStarted { id: "c".into(), tool: command(&format!("GH_TOKEN={token} gh pr list")) }))
        .content else { panic!() };
    assert!(!text.contains(token) && text.ends_with(" gh pr list"), "{text}");
    let Content::Step { text, .. } = live().entry(agent(2, Event::ToolStarted { id: "w".into(), tool: command(&"x".repeat(4000)) })).content
        else { panic!() };
    assert!(text.len() <= MAX_LINE && text.ends_with('…'));
    assert_eq!(live().entry(agent(3, Event::ToolStarted { id: "bad\nid".into(), tool: command("ls") })).content, Content::Withheld);
}
