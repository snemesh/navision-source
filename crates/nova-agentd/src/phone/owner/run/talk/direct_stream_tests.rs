// SPDX-License-Identifier: FSL-1.1-ALv2
// Copyright (c) 2026 Sergey Nemesh <snemesh@gmail.com>
//! A streamed direct lease (`Up::DirectStream`): the same proof and the same text as a reply, only earlier.
use super::*;
use nova_agent::wire::Item;
use nova_phone::app::voice_direct::{Key, PieceKind};

const DEVICE: &str = "phone:ab";
/// The journal seq of the phrase's entry ([`ours`]): what the quick voice's phrase on it names.
const ABOUT: u64 = 3;

fn text(id: &str, delta: &str) -> Entry { Entry { seq: 1, at: 0, item: Item::Agent { event: Event::Text { id: id.into(), delta: delta.into() } } } }
fn finished() -> Entry { Entry { seq: 2, at: 0, item: Item::Agent { event: Event::TurnFinished { ok: true, error: None } } } }
fn user(d: Option<Delivery>) -> Entry {
    let mut item = Item::user("слова");
    if let Item::User { delivery, .. } = &mut item { *delivery = d.map(Box::new); }
    Entry { seq: ABOUT, at: 0, item }
}
fn ours(t: Turn) -> Entry { user(Some(Direct::new(DEVICE.into()).delivery(&t))) }
fn soniox() -> Option<Voiced> { Some(Voiced { model: "tts-rt-v2".into(), voice: "Andrei".into(), language: "ru".into() }) }
fn feed(l: &mut Direct, entries: Vec<Entry>) -> Vec<Out> { entries.into_iter().flat_map(|e| l.entry(e, &mut soniox)).collect() }
fn replies(out: &[Out]) -> Vec<(Turn, Outcome)> {
    out.iter().filter_map(|o| match o { Out::Phone(Down::Reply { turn, outcome }) => Some((*turn, outcome.clone())), _ => None }).collect()
}
fn pieces(out: &[Out]) -> Vec<(u32, PieceKind, String)> {
    out.iter().filter_map(|o| match o { Out::Phone(Down::Piece { index, kind, text, .. }) => Some((*index, *kind, text.clone())), _ => None }).collect()
}
/// The reply's text as the phone puts its pieces together (quick phrases are not of it).
fn joined(pieces: &[(u32, PieceKind, String)]) -> String {
    let mut s = String::new();
    for (_, kind, text) in pieces {
        match kind { PieceKind::Quick => continue, PieceKind::Paragraph => s.push_str("\n\n"), PieceKind::Words if !s.is_empty() => s.push(' '), _ => {} }
        s.push_str(text);
    }
    s
}
fn phrase(l: &mut Direct, t: Turn) { assert_eq!(l.up(Up::Phrase { turn: t, text: "Что с задачами?".into() }, Instant::now()).len(), 1); }
fn taken(t: Turn, utterance: u32) -> Out {
    Out::Phone(Down::Taken { turn: t, utterance, model: "tts-rt-v2".into(), voice: "Andrei".into(), language: "ru".into() })
}

fn answer() -> Vec<Entry> {
    vec![text("m1", "Две задачи ждут вашего ответа с самого утра. "), text("m1", "Обе пришли из проекта навигации, и обе срочные. "),
        text("m1", "Первая про сборку."), text("m2", "Ещё одна задача уже готова и ждёт только установки на компьютер."), finished()]
}

#[test]
fn a_streamed_turn_sends_the_replys_own_text_sentence_by_sentence_before_its_one_terminal() {
    let a = [1; 32];
    // The same turn in a lease of before: one reply at the end.
    let mut old = Direct::new(DEVICE.into());
    phrase(&mut old, a);
    let out = feed(&mut old, [vec![ours(a)], answer()].concat());
    let [(_, Outcome::Speak { text: whole, .. })] = <[(Turn, Outcome); 1]>::try_from(replies(&out)).unwrap() else { panic!("{out:?}") };
    assert!(pieces(&out).is_empty(), "a lease of before gets no pieces");

    let mut l = Direct::streaming(DEVICE.into());
    phrase(&mut l, a);
    assert!(feed(&mut l, vec![text("x", "Это ещё до фразы.")]).is_empty(), "nothing before the phrase's entry answers it");
    assert_eq!(feed(&mut l, vec![ours(a)]), vec![taken(a, 0)], "taken, with the voice, before any text");
    let mut entries = answer();
    let end = entries.pop().unwrap();
    let mut got = vec![];
    for e in entries {
        let out = l.entry(e, &mut soniox);
        assert!(replies(&out).is_empty(), "no terminal while the turn runs: {out:?}");
        got.extend(out);
    }
    assert!(pieces(&got).len() >= 2, "sentences go as they are written: {got:?}");
    let last = l.entry(end, &mut soniox);
    let mut p = pieces(&got);
    p.extend(pieces(&last));
    assert!(p.iter().enumerate().all(|(i, (index, ..))| *index as usize == i), "numbered in a row from 0: {p:?}");
    assert_eq!(joined(&p), whole, "the very text the reply would have been");
    assert!(p.iter().any(|(_, k, t)| *k == PieceKind::Paragraph && t.starts_with("Ещё одна")), "the next message after a blank line");
    assert_eq!(replies(&last), vec![(a, Outcome::Streamed { utterance: 0, pieces: p.len() as u32 })]);
    assert!(feed(&mut l, vec![text("m3", "Сам по себе."), finished()]).is_empty(), "the agent's own turn is never spoken");
}

#[test]
fn the_quick_phrase_on_the_phrase_comes_first_and_only_while_the_reply_has_not_begun() {
    let a = [1; 32];
    let mut l = Direct::streaming(DEVICE.into());
    phrase(&mut l, a);
    assert!(l.quick(1, "Секунду.", ABOUT).is_empty(), "not taken yet: no turn to speak over");
    feed(&mut l, vec![ours(a)]);
    assert!(l.quick(1, "Секунду.", ABOUT + 7).is_empty(), "a phrase on another entry is not this turn's");
    let out = l.quick(1, " Секунду, гляну. ", ABOUT);
    let said = "Секунду, гляну.".to_string();
    assert_eq!(out, vec![Out::Phone(Down::Piece { turn: a, index: 0, kind: PieceKind::Quick, text: said.clone() }), Out::QuickSaid { turn: 1, text: said }]);
    // The agent began a message that may still be `[молчу]`: nothing of it goes, and a quick phrase is late now.
    assert!(feed(&mut l, vec![text("m", "[мол")]).is_empty());
    assert!(l.quick(2, "Ещё секунду.", ABOUT).is_empty(), "late: the agent is writing");
    let out = feed(&mut l, vec![text("m", "чу]"), finished()]);
    assert_eq!(out, vec![reply(a, Outcome::Streamed { utterance: 0, pieces: 1 })], "the quick phrase was its speech");
    assert!(l.up(Up::CutTurn { turn: a, started: true }, Instant::now()).is_empty(), "the Hub has the quick phrase as said");
    // A lease of before never gets one.
    let mut old = Direct::new(DEVICE.into());
    phrase(&mut old, a);
    feed(&mut old, vec![ours(a)]);
    assert!(old.quick(1, "Секунду.", ABOUT).is_empty());
}

#[test]
fn silence_a_cut_and_another_persons_message_end_a_streamed_turn_as_before() {
    let (a, b, c) = ([1; 32], [2; 32], [3; 32]);
    let mut l = Direct::streaming(DEVICE.into());
    for t in [a, b, c] { phrase(&mut l, t); }
    // `[молчу]` is never streamed: taken, then a silence.
    let out = feed(&mut l, vec![ours(a), text("m", "[мол"), text("m", "чу]"), finished()]);
    assert_eq!(out, vec![taken(a, 0), reply(a, Outcome::Silent(Silence::Quiet))]);
    // Cut mid-stream: one terminal, what was written unheard (its playback had begun), the rest muted.
    let out = feed(&mut l, vec![ours(b), text("m", "Начало длинного ответа про всё сразу. "), text("m", "И его продолжение тоже длинное. ")]);
    assert!(!pieces(&out).is_empty());
    let cut = l.up(Up::CutTurn { turn: b, started: true }, Instant::now());
    assert_eq!(replies(&cut), vec![(b, Outcome::Silent(Silence::Cut))]);
    let written = "Начало длинного ответа про всё сразу. И его продолжение тоже длинное.";
    assert!(cut.contains(&Out::Unheard { text: written.into(), cut: true, rest: true }), "{cut:?}");
    assert!(feed(&mut l, vec![text("m", "Опоздавшее."), finished()]).is_empty(), "nothing more of a cut turn");
    // Another person's message in the turn closes it: what came after is not this phrase's.
    let out = feed(&mut l, vec![ours(c), text("m", "Ответ на эту фразу, целиком и сразу. "), user(None), text("m", "Уже на набранное другим.")]);
    let p = pieces(&out);
    assert_eq!(joined(&p), "Ответ на эту фразу, целиком и сразу.");
    assert_eq!(replies(&out), vec![(c, Outcome::Streamed { utterance: 2, pieces: p.len() as u32 })]);
}

#[test]
fn a_voice_of_another_provider_when_taken_streams_nothing_and_a_long_reply_is_bounded() {
    let (a, b) = ([1; 32], [2; 32]);
    let mut l = Direct::streaming(DEVICE.into());
    phrase(&mut l, a);
    assert!(l.entry(ours(a), &mut || None).is_empty(), "no voice to speak with: not taken as streamed");
    assert!(l.entry(text("m", "Готово, всё собрано и проверено. "), &mut || None).is_empty());
    let out = l.entry(finished(), &mut || None);
    assert_eq!(replies(&out), vec![(a, Outcome::NoVoice)], "told, never swapped");
    phrase(&mut l, b);
    let sentence = format!("{}.", "слово ".repeat(200).trim());
    let long: String = (0..20).map(|_| format!("{sentence} ")).collect();
    let out = feed(&mut l, vec![ours(b), text("m", &long), finished()]);
    let p = pieces(&out);
    let sent = joined(&p);
    assert!(sent.len() <= MAX_REPLY && sent.len() > MAX_REPLY - 2 * sentence.len(), "whole sentences within the bound: {}", sent.len());
    let Some(Out::Unheard { text: rest, cut: true, rest: false }) = out.last() else { panic!("{out:?}") };
    let words = |s: &str| s.split_whitespace().collect::<Vec<_>>().join(" ");
    assert_eq!(words(&format!("{sent} {rest}")), words(&long), "what did not fit is unheard, nothing lost");
    assert!(out.iter().all(|o| match o { Out::Phone(d) => d.encode().is_ok(), _ => true }), "every frame within the wire's bounds");
}

#[test]
fn speech_keys_from_the_moment_the_turn_is_taken_and_none_once_it_is_cut() {
    let (a, b) = ([1; 32], [2; 32]);
    let t0 = Instant::now();
    let mut l = Direct::streaming(DEVICE.into());
    assert!(l.streams());
    let key = |l: &mut Direct, r, t, u, at| l.up(Up::Key { request: r, purpose: Purpose::Tts { turn: t, utterance: u } }, at);
    let refused = |r, reason| vec![Out::Phone(Down::KeyRefused { request: r, reason })];
    phrase(&mut l, a);
    assert_eq!(key(&mut l, 1, a, 0, t0), refused(1, KeyRefusal::Turn), "not taken yet");
    feed(&mut l, vec![ours(a)]);
    assert_eq!(key(&mut l, 2, a, 1, t0), refused(2, KeyRefusal::Turn), "not its utterance");
    assert_eq!(key(&mut l, 3, a, 0, t0), vec![Out::Issue { request: 3, purpose: Purpose::Tts { turn: a, utterance: 0 } }], "before any text");
    assert_eq!(key(&mut l, 4, a, 0, t0 + KEY_EVERY), refused(4, KeyRefusal::Budget), "one outstanding");
    assert_eq!(l.issued(3, Some((Key("temp:3".into()), 99))), vec![Out::Phone(Down::Key { request: 3, key: Key("temp:3".into()), expires_at: 99 })]);
    feed(&mut l, vec![text("m", "Ответ, который уже пишется."), finished()]);
    assert_eq!(key(&mut l, 5, a, 0, t0 + 2 * KEY_EVERY), refused(5, KeyRefusal::Turn), "keyed while taken: not again after");
    // Not keyed while it ran: its finished reply may still be keyed, once.
    phrase(&mut l, b);
    feed(&mut l, vec![ours(b), text("m", "Второй ответ целиком."), finished()]);
    assert!(matches!(key(&mut l, 6, b, 1, t0 + 3 * KEY_EVERY)[..], [Out::Issue { request: 6, .. }]));
    // Cut while its key is made: dropped, refused.
    let c = [3; 32];
    phrase(&mut l, c);
    feed(&mut l, vec![ours(c), text("m", "Третий ответ начинается.")]);
    assert_eq!(l.issued(6, None), refused(6, KeyRefusal::Unavailable));
    assert!(matches!(key(&mut l, 7, c, 2, t0 + 4 * KEY_EVERY)[..], [Out::Issue { request: 7, .. }]));
    l.up(Up::CutTurn { turn: c, started: false }, t0);
    assert_eq!(l.issued(7, Some((Key("temp:7".into()), 99))), refused(7, KeyRefusal::Turn));
    assert_eq!(key(&mut l, 8, c, 2, t0 + 5 * KEY_EVERY), refused(8, KeyRefusal::Turn));
}

#[test]
fn a_live_turn_gets_a_fresh_speech_key_each_time_the_phone_asks_within_its_bound_and_none_after_it_ends() {
    // 19.11: Soniox ended the turn's speech stream (`408 request_timeout`) while the Dispatcher ran tools; the phone's
    // second key for the same turn was refused and the answer stopped in the middle.
    let (a, b) = ([1; 32], [2; 32]);
    let t0 = Instant::now();
    let at = |n: u32| t0 + n * KEY_EVERY;
    let mut l = Direct::streaming(DEVICE.into());
    let key = |l: &mut Direct, r, t, u, at| l.up(Up::Key { request: r, purpose: Purpose::Tts { turn: t, utterance: u } }, at);
    let issue = |r, t, u| vec![Out::Issue { request: r, purpose: Purpose::Tts { turn: t, utterance: u } }];
    let refused = |r, reason| vec![Out::Phone(Down::KeyRefused { request: r, reason })];
    let granted = |l: &mut Direct, r: u32| {
        let k = Key(format!("temp:{r}"));
        assert_eq!(l.issued(r, Some((k.clone(), 99))), vec![Out::Phone(Down::Key { request: r, key: k, expires_at: 99 })], "key {r}");
    };
    phrase(&mut l, a);
    feed(&mut l, vec![ours(a)]);
    assert_eq!(key(&mut l, 1, a, 0, at(0)), issue(1, a, 0), "the first, at `Taken`");
    granted(&mut l, 1);
    feed(&mut l, vec![text("m", "Смотрю задачи. ")]);
    assert_eq!(key(&mut l, 2, a, 0, at(1)), issue(2, a, 0), "a second while the turn runs");
    assert_eq!(key(&mut l, 3, a, 0, at(1)), refused(3, KeyRefusal::Budget), "still one outstanding");
    granted(&mut l, 2);
    assert_eq!(key(&mut l, 4, a, 0, at(1) + KEY_EVERY / 2), refused(4, KeyRefusal::Budget), "still not faster than `KEY_EVERY`");
    feed(&mut l, vec![text("m", "Нашёл две. ")]);
    assert_eq!(key(&mut l, 5, a, 0, at(3)), issue(5, a, 0), "a third");
    granted(&mut l, 5);
    // Up to the turn's bound, and not one more.
    let mut r = 6;
    for n in 3..MAX_TURN_KEYS {
        assert_eq!(key(&mut l, r, a, 0, at(n + 1)), issue(r, a, 0), "key {} of the turn", n + 1);
        granted(&mut l, r);
        r += 1;
    }
    assert_eq!(key(&mut l, r, a, 0, at(MAX_TURN_KEYS + 1)), refused(r, KeyRefusal::Turn), "past `MAX_TURN_KEYS`");
    let end = feed(&mut l, vec![text("m", "Обе ваши."), finished()]);
    assert!(matches!(replies(&end)[..], [(t, Outcome::Streamed { utterance: 0, .. })] if t == a), "{end:?}");
    // The next turn starts from zero; once it has ended its speech is not keyed again.
    phrase(&mut l, b);
    feed(&mut l, vec![ours(b)]);
    let mut n = MAX_TURN_KEYS + 2;
    for _ in 0..2 {
        r += 1;
        assert_eq!(key(&mut l, r, b, 1, at(n)), issue(r, b, 1));
        granted(&mut l, r);
        n += 1;
    }
    feed(&mut l, vec![text("m", "Готово."), finished()]);
    assert_eq!(key(&mut l, r + 1, b, 1, at(n)), refused(r + 1, KeyRefusal::Turn), "the turn ended");
    assert_eq!(key(&mut l, r + 2, a, 0, at(n + 1)), refused(r + 2, KeyRefusal::Turn), "nor an earlier one");
    // Another lease does not key this lease's turn.
    let mut other = Direct::streaming(DEVICE.into());
    assert_eq!(key(&mut other, 1, b, 1, at(n)), refused(1, KeyRefusal::Turn), "another lease's turn");
}

#[test]
fn the_reply_goes_in_clauses_after_the_quick_phrase_and_words_that_wait_go_after_a_short_wait() {
    let a = [1; 32];
    let mut l = Direct::streaming(DEVICE.into());
    phrase(&mut l, a);
    feed(&mut l, vec![ours(a)]);
    let t0 = Instant::now();
    assert_eq!(l.due(t0), None, "nothing waits");
    // The quick phrase first, then the reply's first clause at its comma: no whole sentence awaited.
    assert_eq!(pieces(&l.quick(1, "Секунду, гляну.", ABOUT)), [(0, PieceKind::Quick, "Секунду, гляну.".to_string())]);
    let out = feed(&mut l, vec![text("m", "Да, "), text("m", "две задачи ждут вашего ответа")]);
    assert_eq!(pieces(&out), [(1, PieceKind::Words, "Да,".to_string()), (2, PieceKind::Words, "две задачи ждут вашего".to_string())]);
    assert_eq!(l.due(t0), None, "«ответа» may go on: no whole word waits");
    assert!(pieces(&feed(&mut l, vec![text("m", " с ")])).is_empty(), "two words, no mark: they wait");
    let due = l.due(t0).expect("words wait");
    assert_eq!(due, t0 + FLUSH);
    assert_eq!(l.due(t0 + FLUSH / 2), Some(due), "counted from when they were first seen waiting");
    assert!(l.tick(t0 + FLUSH / 2).is_empty(), "not yet");
    assert_eq!(pieces(&l.tick(due)), [(3, PieceKind::Words, "ответа с".to_string())]);
    assert_eq!(l.due(due), None);
    let end = feed(&mut l, vec![text("m", "самого утра."), finished()]);
    assert_eq!(pieces(&end), [(4, PieceKind::Words, "самого утра.".to_string())]);
    assert_eq!(replies(&end), vec![(a, Outcome::Streamed { utterance: 0, pieces: 5 })]);
    // While a message may still be `[молчу]`, nothing waits to go.
    let b = [2; 32];
    phrase(&mut l, b);
    feed(&mut l, vec![ours(b), text("m", "[молчу] ")]);
    assert_eq!(l.due(t0), None);
}
