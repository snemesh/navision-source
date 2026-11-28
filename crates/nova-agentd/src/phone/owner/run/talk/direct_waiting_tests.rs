// SPDX-License-Identifier: FSL-1.1-ALv2
// Copyright (c) 2026 Sergey Nemesh <snemesh@gmail.com>
//! A card the streamed turn stops on is said once, in the computer's words, as a quick piece of the turn
//! (docs/phone/b2-voice-direct.md, «A card waits»; the line itself: `waiting`).
use super::*;
use nova_agent::{wire::Item, Approval, Decision, Tool};
use nova_phone::app::voice_direct::PieceKind;
use nova_words::lang::{with, Lang};

const DEVICE: &str = "phone:ab";
const PUSH: &str = "Нужно ваше разрешение: git push origin HEAD. Карточка на экране.";

fn at(seq: u64, item: Item) -> Entry { Entry { seq, at: 0, item } }
fn text(seq: u64, delta: &str) -> Entry { at(seq, Item::Agent { event: Event::Text { id: "m".into(), delta: delta.into() } }) }
fn card(seq: u64, id: &str, command: &str) -> Entry {
    at(seq, Item::Agent { event: Event::Approval(Approval { id: id.into(), tool: Tool::Command { command: command.into(), cwd: None }, reason: None }) })
}
fn answered(seq: u64, id: &str) -> Entry { at(seq, Item::Answered { approval: id.into(), decision: Decision::Allow }) }
fn finished(seq: u64) -> Entry { at(seq, Item::Agent { event: Event::TurnFinished { ok: true, error: None } }) }
fn ours(seq: u64, t: Turn) -> Entry {
    let mut item = Item::user("Отправь ветку.");
    if let Item::User { delivery, .. } = &mut item { *delivery = Some(Box::new(Direct::new(DEVICE.into()).delivery(&t))); }
    at(seq, item)
}
fn soniox() -> Option<Voiced> { Some(Voiced { model: "tts-rt-v2".into(), voice: "Andrei".into(), language: "ru".into() }) }
/// One look at the journal: its entries, then what waits at its end.
fn look(l: &mut Direct, entries: Vec<Entry>) -> Vec<Out> {
    let mut out: Vec<Out> = entries.into_iter().flat_map(|e| l.entry(e, &mut soniox)).collect();
    out.extend(l.waited());
    out
}
fn pieces(out: &[Out]) -> Vec<(u32, PieceKind, String)> {
    out.iter().filter_map(|o| match o { Out::Phone(Down::Piece { index, kind, text, .. }) => Some((*index, *kind, text.clone())), _ => None }).collect()
}
fn quick(out: &[Out]) -> Vec<String> { pieces(out).into_iter().filter(|p| p.1 == PieceKind::Quick).map(|p| p.2).collect() }
/// A streamed lease whose phrase `t` is taken at seq 10.
fn taken(t: Turn) -> Direct {
    let mut l = Direct::streaming(DEVICE.into());
    assert_eq!(l.up(Up::Phrase { turn: t, text: "Отправь ветку.".into() }, Instant::now()).len(), 1);
    assert!(matches!(look(&mut l, vec![ours(10, t)]).as_slice(), [Out::Phone(Down::Taken { .. })]));
    l
}

#[test]
fn a_card_the_turn_stops_on_is_said_once_as_one_quick_piece_of_its_stream() {
    with(Lang::Ru, || {
        let a = [1; 32];
        let mut l = taken(a);
        let before = look(&mut l, vec![text(11, "Сейчас отправлю.")]);
        let out = look(&mut l, vec![card(12, "c1", "git push origin HEAD")]);
        let n = pieces(&before).len() as u32;
        assert_eq!(out, vec![Out::Phone(Down::Piece { turn: a, index: n, kind: PieceKind::Quick, text: PUSH.into() })], "exactly one piece, next in the row");
        // Never again for the same card: the next look, the card recorded again, another card while it waits.
        assert!(look(&mut l, vec![]).is_empty());
        assert!(look(&mut l, vec![card(13, "c1", "git push origin HEAD")]).is_empty(), "the same card again");
        assert!(look(&mut l, vec![card(14, "c2", "gh pr create")]).is_empty(), "one line for the cards that come together");
        assert!(l.quick(1, "Так, отправляю.", 10).is_empty(), "a quick phrase after it is late");
        // Both answered, the agent goes on and stops on another: that one is news.
        let out = look(&mut l, vec![answered(15, "c1"), answered(16, "c2"), card(17, "c3", "git push origin HEAD")]);
        assert_eq!(quick(&out), [PUSH]);
        let end = look(&mut l, vec![answered(18, "c3"), text(19, "Готово."), finished(20)]);
        let all = [pieces(&before), pieces(&end)].concat();
        let Some(Out::Phone(Down::Reply { outcome: Outcome::Streamed { pieces: count, .. }, .. })) = end.last() else { panic!("{end:?}") };
        assert_eq!(*count, all.len() as u32 + 2, "the phone ends its speech after the lines too");
        // The lines are the computer's, not the reply's: a cut after the turn tells the Hub only the agent's words.
        let cut = l.up(Up::CutTurn { turn: a, started: true }, Instant::now());
        let [Out::Unheard { text, .. }] = cut.as_slice() else { panic!("{cut:?}") };
        assert!(!text.contains("разрешение") && text.contains("Готово."), "{text}");
    });
}

#[test]
fn nothing_is_said_without_a_streamed_turn_to_say_it_in() {
    with(Lang::Ru, || {
        let a = [1; 32];
        // No phrase taken: nobody hears a talk of this lease now.
        let mut l = Direct::streaming(DEVICE.into());
        assert!(look(&mut l, vec![card(5, "c0", "git push")]).is_empty(), "no turn of the phone's");
        // A lease of before speaks whole replies at the turn's end: no pieces at all.
        let mut old = Direct::new(DEVICE.into());
        old.up(Up::Phrase { turn: a, text: "Отправь.".into() }, Instant::now());
        assert!(look(&mut old, vec![ours(10, a), card(11, "c1", "git push")]).is_empty());
        // The person cut the turn: its rest is not heard, the card's line neither.
        let mut l = taken(a);
        l.up(Up::CutTurn { turn: a, started: false }, Instant::now());
        assert!(quick(&look(&mut l, vec![card(11, "c1", "git push")])).is_empty());
        // The phrase's turn is over: the agent's own turn after it is not the phone's.
        let b = [2; 32];
        let mut l = taken(b);
        look(&mut l, vec![text(11, "Готово."), finished(12)]);
        assert!(look(&mut l, vec![card(13, "c2", "git push")]).is_empty());
    });
}

#[test]
fn a_card_answered_or_gone_in_the_look_that_saw_it_and_an_ask_to_archive_are_not_said() {
    with(Lang::Ru, || {
        let a = [1; 32];
        let mut l = taken(a);
        assert!(look(&mut l, vec![card(11, "c1", "git push"), answered(12, "c1")]).is_empty(), "answered at once");
        let withdrawn = at(14, Item::Agent { event: Event::Withdrawn { approval: "c2".into() } });
        assert!(look(&mut l, vec![card(13, "c2", "git push"), withdrawn]).is_empty(), "withdrawn at once");
        let tool = Tool::Other { name: "x".into(), input: Default::default() };
        let archive = at(15, Item::Agent { event: Event::Approval(Approval { id: "archive-1".into(), tool, reason: None }) });
        assert!(look(&mut l, vec![archive]).is_empty(), "the Dispatcher tells its ask to archive itself");
        let end = look(&mut l, vec![card(16, "c3", "git push"), finished(17)]);
        assert!(quick(&end).is_empty(), "the card went with the turn: {end:?}");
    });
}

#[test]
fn a_secret_in_the_command_is_never_said() {
    with(Lang::Ru, || {
        let token = &format!("ghp_{}", "0123456789abcdefABCDEF0123456789abcd");
        let mut l = taken([1; 32]);
        let said = quick(&look(&mut l, vec![card(11, "c1", &format!("GH_TOKEN={token} gh pr create --draft"))]));
        let [line] = said.as_slice() else { panic!("{said:?}") };
        assert!(!line.contains(token) && line.starts_with("Нужно ваше разрешение: GH_TOKEN=ghp_") && line.contains("gh pr create"), "{line}");
    });
}
