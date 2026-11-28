// SPDX-License-Identifier: FSL-1.1-ALv2
// Copyright (c) 2026 Sergey Nemesh <snemesh@gmail.com>
use super::*;

const BASE: &str = "You are the voice of NovaOS. Say that you started it, then go on. start_task's profile can name a server. \
    When the work will plainly take long, say so once. Say the important thing first. A task ended its turn asking in \
    words («Влить?», «Открыть PR?»): answer it. This machine: box, Ubuntu, user u. Never invent results.";

fn edited(from: &str, f: impl Fn(&mut Vec<String>)) -> String {
    let mut lines: Vec<String> = lines(from).lines().map(String::from).collect();
    f(&mut lines);
    lines.join("\n")
}

fn wording(base: &str, edited: &str) -> Wording {
    Wording { base: base.into(), seen: Variant::default(), edits: Wording::between(base, edited, Variant::default(), &[]) }
}

#[test]
fn a_text_is_its_sentences_and_comes_back_whole() {
    let parts = sentences(BASE);
    assert_eq!(parts.len(), 7, "{parts:#?}");
    assert_eq!(parts[1], "Say that you started it, then go on. start_task's profile can name a server.", "a lowercase start keeps it whole");
    assert!(parts[4].contains("(«Влить?», «Открыть PR?»)"), "quotes keep a sentence whole");
    for text in [BASE, "  One. Two.\n\nThree!  ", "", "Only one"] {
        assert_eq!(doc(text).text(), text);
    }
    assert_eq!(lines("One. Two.\n\nThree."), "One.\nTwo.\n\nThree.");
    assert!(Wording::between(BASE, &lines(BASE), Variant::default(), &[]).is_empty(), "the text as shown is no edit");
}

#[test]
fn an_edit_lies_over_the_base_and_nothing_else_of_it_changes() {
    let mine = edited(BASE, |l| l[2] = "When the work will plainly take long, say so once and name about how long.".into());
    let w = wording(BASE, &mine);
    assert_eq!(w.edits.len(), 1);
    assert_eq!(w.edits[0].before.as_deref(), Some("Say that you started it, then go on. start_task's profile can name a server."));
    let (text, missed) = w.apply(BASE);
    assert!(missed.is_empty());
    assert_eq!(text, BASE.replace("say so once.", "say so once and name about how long."));
    assert_eq!(Wording::default().apply(BASE).0, BASE, "no edits: the build's own text");
}

#[test]
fn sentences_go_in_and_out_with_their_gaps() {
    let mine = edited(BASE, |l| { l.insert(3, "Name the task.".into()); l.remove(0); l.pop(); });
    let w = wording(BASE, &mine);
    assert_eq!(w.edits.len(), 3, "{:#?}", w.edits);
    let (text, missed) = w.apply(BASE);
    assert!(missed.is_empty());
    let expected: Vec<String> = mine.lines().map(String::from).collect();
    assert_eq!(sentences(&text), expected);
    assert!(text.starts_with("Say that"), "{text}");
    assert!(text.ends_with("user u."), "{text}");
    assert!(text.contains("say so once. Name the task. Say the important"), "{text}");
}

#[test]
fn a_newer_build_that_rewrote_an_edited_sentence_leaves_that_edit_for_the_person() {
    let mine = edited(BASE, |l| { l[2] = "Say how long.".into(); l[6] = "Never guess.".into(); });
    let w = wording(BASE, &mine);
    let newer = BASE.replace("say so once.", "say so once, in a few words.").replace("You are the voice", "You are the calm voice");
    let (text, missed) = w.apply(&newer);
    assert_eq!(missed, vec![0], "the rewritten place is not replaced blind");
    assert!(text.contains("in a few words") && text.contains("Never guess.") && text.contains("calm voice"), "{text}");
    let moved = Wording::relocate(&newer, &w.edits[0]).unwrap();
    assert_eq!(moved.was, vec!["When the work will plainly take long, say so once, in a few words.".to_string()]);
    let kept = Wording { edits: vec![moved, w.edits[1].clone()], ..w.clone() };
    assert_eq!(kept.apply(&newer).1, Vec::<usize>::new());
    assert!(kept.apply(&newer).0.contains("server. Say how long. Say the important"));
    let gone = BASE.replace("Say that you started it, then go on. start_task's profile can name a server. ", "")
        .replace("When the work will plainly take long, say so once. ", "");
    assert_eq!(Wording::relocate(&gone, &w.edits[0]), None, "with its neighbour gone the person puts it in");
}

#[test]
fn a_saved_edit_keeps_its_variant_and_the_machine_line_is_the_services() {
    let mine = edited(BASE, |l| l[3] = "Say it first.".into());
    let on = Variant { autopilot: true, hands: false };
    let saved = Wording::between(BASE, &mine, on, &[]);
    assert_eq!(saved[0].variant, on);
    assert_eq!(Wording::between(BASE, &mine, Variant::default(), &saved)[0].variant, on);
    assert!(!Wording { edits: saved, ..Default::default() }.touches_machine());
    let machine = edited(BASE, |l| l[5] = "This machine: mine.".into());
    assert!(wording(BASE, &machine).touches_machine());
}

#[test]
fn a_sentence_said_twice_is_found_by_its_neighbours() {
    let base = "Ask once. Stop here. Ask once. Go on.";
    let mine = edited(base, |l| l[2] = "Ask twice.".into());
    let (text, missed) = wording(base, &mine).apply(base);
    assert!(missed.is_empty());
    assert_eq!(text, "Ask once. Stop here. Ask twice. Go on.");
}

#[test]
fn neighbouring_edits_are_apart_so_a_rewrite_of_one_leaves_the_other() {
    let mine = edited(BASE, |l| { l[2] = "Say how long.".into(); l[3] = "Say it first.".into(); });
    let w = wording(BASE, &mine);
    assert_eq!(w.edits.len(), 2, "one for one: an edit each");
    let newer = BASE.replace("say so once.", "say so once, in a few words.");
    let (text, missed) = w.apply(&newer);
    assert_eq!(missed, vec![0]);
    assert!(text.contains("in a few words. Say it first. A task"), "{text}");
}
