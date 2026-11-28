// SPDX-License-Identifier: FSL-1.1-ALv2
// Copyright (c) 2026 Sergey Nemesh <snemesh@gmail.com>
//! Regression cases from chat 458 (15.11): background events between
//! «пересеч», «ься» and « с тем чатом может.» belong beside one answer.

use super::{tests::scratch, Store};
use nova_agent::{wire::{Entry, Item}, Event, Job, JobKind, JobState};

fn words(id: &str, delta: &str) -> Item {
    Item::Agent { event: Event::Text { id: id.into(), delta: delta.into() } }
}

fn background() -> Vec<Item> {
    vec![
        Item::Agent { event: Event::Sub { parent: "review".into(), event: Box::new(Event::ToolFinished {
            id: "read".into(), ok: true, output: "review result".into(),
        }) } },
        Item::Agent { event: Event::Job(Job {
            id: "review".into(), kind: JobKind::Agent, title: "Review".into(), state: JobState::Running,
            call: Some("review".into()), steps: 3, output: None,
        }) },
        Item::Agent { event: Event::Sub { parent: "review".into(), event: Box::new(Event::Text {
            id: "answer".into(), delta: "child text with the same message id".into(),
        }) } },
    ]
}

#[test]
fn background_events_do_not_split_live_text_or_thoughts() {
    let store = Store::new_for_test(scratch());
    for thinking in [false, true] {
        let mut j = store.journal(if thinking { 2 } else { 1 });
        let piece = |delta: &str| match thinking {
            true => Item::Agent { event: Event::Thinking { id: "answer".into(), delta: delta.into() } },
            false => words("answer", delta),
        };
        let first = j.push(piece("но пересеч"), 1)[0].seq;
        let side = background();
        for item in &side[..2] {
            assert!(j.push(item.clone(), 2).is_empty(), "background events wait beside the parent message");
        }
        let more = j.push(piece("ься"), 3);
        assert_eq!(more[0].seq, first, "the live window extends the same entry");
        j.push(side[2].clone(), 4);
        assert_eq!(j.push(piece(" с тем чатом может."), 5)[0].seq, first);
        let end = Item::Agent { event: Event::TurnFinished { ok: true, error: None } };
        let told = j.push(end.clone(), 6);
        assert_eq!(told.iter().map(|e| &e.item).collect::<Vec<_>>(), side.iter().chain([&end]).collect::<Vec<_>>());
        let want = piece("но пересечься с тем чатом может.");
        assert_eq!(j.entries()[0].item, want);
        store.sync();
        assert_eq!(store.reload(if thinking { 2 } else { 1 }).entries(), j.entries());
    }
    let _ = std::fs::remove_dir_all(store.dir());
}

#[test]
fn old_background_torn_answers_read_whole_without_rewriting_the_journal() {
    let store = Store::new_for_test(scratch());
    let side = background();
    let items = [words("answer", "но пересеч"), side[0].clone(), side[1].clone(), words("answer", "ься"),
        side[2].clone(), words("answer", " с тем чатом может."),
        Item::Agent { event: Event::TurnFinished { ok: true, error: None } }];
    let entries: Vec<Entry> = items.into_iter().enumerate().map(|(n, item)| Entry { seq: 413 + n as u64, at: n as i64, item }).collect();
    let contents: String = entries.iter().map(|e| serde_json::to_string(e).unwrap() + "\n").collect();
    let path = store.journal_path(458);
    std::fs::write(&path, &contents).unwrap();
    let read = super::read(&path);
    assert_eq!(read[0].item, words("answer", "но пересечься с тем чатом может."));
    assert_eq!(read.iter().map(|e| e.seq).collect::<Vec<_>>(), [413, 414, 415, 417, 419]);
    assert_eq!(std::fs::read_to_string(&path).unwrap(), contents, "repair on read preserves the original journal");
    let _ = std::fs::remove_dir_all(store.dir());
}

#[test]
fn large_background_output_flushes_the_budget_without_losing_the_full_output() {
    let store = Store::new_for_test(scratch());
    let mut j = store.journal(1);
    j.push(words("answer", "пере"), 1);
    let output = "x".repeat(super::entries::WINDOW_BYTES);
    let side = Item::Agent { event: Event::Sub { parent: "review".into(), event: Box::new(Event::ToolFinished {
        id: "big".into(), ok: true, output: output.clone(),
    }) } };
    assert_eq!(j.push(side, 2).len(), 1, "large held events flush without waiting for more items");
    j.push(words("answer", "сечься"), 3);
    j.flush();
    store.sync();
    let output_path = store.dir().join("1/out/big.log");
    assert_eq!(std::fs::read_to_string(output_path).unwrap(), output);
    assert_eq!(store.reload(1).entries()[0].item, words("answer", "пересечься"));
    let _ = std::fs::remove_dir_all(store.dir());
}
