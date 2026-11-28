// SPDX-License-Identifier: FSL-1.1-ALv2
// Copyright (c) 2026 Sergey Nemesh <snemesh@gmail.com>
use super::*;
use nova_voice::audio::Samples;

fn text(id: &str, delta: &str) -> Entry { Entry { seq: 1, at: 0, item: Item::Agent { event: Event::Text { id: id.into(), delta: delta.into() } } } }
fn finished() -> Entry { Entry { seq: 2, at: 0, item: Item::Agent { event: Event::TurnFinished { ok: true, error: None } } } }
fn user() -> Entry { Entry { seq: 3, at: 0, item: Item::user("привет") } }
fn chunk(n: u32, samples: usize) -> Chunk { Chunk { chunk: n, offset: n as u64 * samples as u64, pcm: Samples(vec![0; samples * 2]) } }
fn spoken_text(out: &[Out]) -> Vec<String> {
    out.iter().filter_map(|o| match o { Out::Speak { text, .. } | Out::Append { text, .. } if !text.is_empty() => Some(text.clone()), _ => None }).collect()
}
fn speech_frames(out: &[Out]) -> Vec<u32> {
    out.iter().filter_map(|o| match o { Out::Phone(Down::Speech { chunk, .. }) => Some(*chunk), _ => None }).collect()
}

#[test]
fn audio_is_split_into_frames_acknowledged_in_order_and_gaps_and_retries_are_told_apart() {
    let mut l = Lease::default();
    let two = vec![1; 2 * FRAME_BYTES];
    let out = l.up(Up::Audio { seq: 0, codec: Codec::Pcm16, payload: two.clone() });
    assert_eq!(out, vec![Out::Audio { seq: 0, pcm: vec![1; FRAME_BYTES] }, Out::Audio { seq: 1, pcm: vec![1; FRAME_BYTES] },
        Out::Phone(Down::Ack { through: 1 })]);
    // A retry of the same frames: acknowledged again, not heard twice.
    assert_eq!(l.up(Up::Audio { seq: 0, codec: Codec::Pcm16, payload: two }), vec![Out::Phone(Down::Ack { through: 1 })]);
    // Frames 2..4 lost: the phrase ends there, the audio goes on from 5.
    let out = l.up(Up::Audio { seq: 5, codec: Codec::Pcm16, payload: vec![2; FRAME_BYTES] });
    assert_eq!(out[0], Out::Gap { seq: 5 });
    assert_eq!(out.last(), Some(&Out::Phone(Down::Ack { through: 5 })));
    assert_eq!(l.up(Up::Audio { seq: 6, codec: Codec::Pcm16, payload: vec![0; 3] }), vec![Out::End(None)], "not whole frames: the lease ends");
    assert_eq!(l.up(Up::Release), vec![Out::End(Some(LostReason::Released))]);
}

#[test]
fn a_phrase_heard_goes_to_the_session_as_heard_words_once_finished() {
    let mut l = Lease::default();
    assert_eq!(l.hearing("Пока".into()), vec![Out::Phone(Down::Heard { text: "Пока".into(), done: false })]);
    assert_eq!(l.heard("Покажи задачи".into()), vec![Out::Phone(Down::Heard { text: "Покажи задачи".into(), done: true }),
        Out::Say { text: "Покажи задачи".into() }]);
    assert!(l.heard("  ".into()).is_empty());
}

#[test]
fn the_answer_is_one_speech_said_sentence_by_sentence_and_closed_with_the_turn() {
    let mut l = Lease::default();
    let mut out = l.entry(text("m", "Сборка прошла, все тесты зелёные. Осталось "));
    out.extend(l.entry(text("m", "проверить телефон на стенде вечером.")));
    out.extend(l.entry(finished()));
    assert!(matches!(out.iter().find(|o| matches!(o, Out::Speak { .. })), Some(Out::Speak { utterance: 0, more: true, .. })));
    assert_eq!(spoken_text(&out).join(" "), "Сборка прошла, все тесты зелёные. Осталось проверить телефон на стенде вечером.");
    assert_eq!(out.last(), Some(&Out::Append { utterance: 0, text: String::new(), more: false }), "the speech closes with the turn");
    assert!(out.iter().any(|o| matches!(o, Out::Phone(Down::Says { utterance: 0, .. }))), "the phone gets the text before the chunks");
}

#[test]
fn the_dispatchers_silence_is_never_said() {
    let mut l = Lease::default();
    let mut out = l.entry(text("m", "[мол"));
    out.extend(l.entry(text("m", "чу]")));
    out.extend(l.entry(finished()));
    assert!(spoken_text(&out).is_empty(), "{out:?}");
}

#[test]
fn speech_goes_at_most_thirty_seconds_ahead_of_what_the_phone_played() {
    let mut l = Lease::default();
    l.entry(text("m", "Длинный ответ, который звучит очень долго и подробно."));
    l.entry(finished());
    let ten_s = 10 * EGRESS_RATE as usize;
    let mut sent = vec![];
    for n in 0..5 { sent.extend(speech_frames(&l.chunk(0, chunk(n, ten_s)))); }
    assert_eq!(sent, vec![0, 1, 2], "30 s went, the rest waits");
    sent = speech_frames(&l.up(Up::Played { utterance: 0, through: 0 }));
    assert_eq!(sent, vec![3], "10 s played: 10 s more");
    let out = l.spoken(0);
    assert!(speech_frames(&out).is_empty() && !out.iter().any(|o| matches!(o, Out::Phone(Down::Spoken { .. }))), "chunk 4 still waits");
    let out = l.up(Up::Played { utterance: 0, through: 2 });
    assert_eq!(speech_frames(&out), vec![4]);
    assert_eq!(out.last(), Some(&Out::Phone(Down::Spoken { utterance: 0 })), "spoken only after its last chunk went");
}

#[test]
fn a_cut_tells_the_session_exactly_what_was_not_heard_and_silences_that_message() {
    let mut l = Lease::default();
    l.entry(text("m", "Первая фраза ответа здесь. Вторая фраза ответа там."));
    let n = OUT_SAMPLES;
    l.chunk(0, chunk(0, n));
    l.chunk(0, chunk(1, n));
    l.spans(0, vec![Span { chars: 26, sample: n as u64, exact: true }, Span { chars: 51, sample: 2 * n as u64, exact: true }]);
    // One whole chunk heard (count 1): the first sentence.
    let out = l.up(Up::Cut { utterance: 0, confirmed: 1, rest: false });
    assert_eq!(out[0], Out::Hush { utterance: 0 });
    assert_eq!(out[1], Out::Unheard { text: " Вторая фраза ответа там.".into(), cut: true, rest: false }, "{out:?}");
    assert!(l.entry(text("m", " Ещё текст этого сообщения.")).is_empty(), "the cut message says nothing more");
    let next = l.entry(text("m2", "Следующее сообщение агента звучит. "));
    assert_eq!(next[0], Out::Unheard { text: " Ещё текст этого сообщения.".into(), cut: true, rest: false }, "what it streamed after the cut");
    assert!(!spoken_text(&next).is_empty(), "the next message is said");
    // Nothing heard (count 0): all of it is unheard.
    let mut l = Lease::default();
    l.entry(text("m", "Совсем не услышанная фраза ответа. "));
    let out = l.up(Up::Cut { utterance: 0, confirmed: 0, rest: true });
    assert_eq!(out[1], Out::Unheard { text: "Совсем не услышанная фраза ответа.".into(), cut: false, rest: true });
    assert!(l.entry(text("m2", "Остаток хода не звучит, он весь не услышан.")).is_empty(), "rest: the turn's rest is silent");
}
const OUT_SAMPLES: usize = 2_400;

#[test]
fn a_quick_phrase_is_said_only_before_the_agent_speaks_and_the_hub_hears_it_was() {
    let mut l = Lease::default();
    l.entry(user());
    let out = l.quick(4, "Сейчас посмотрю.".into());
    assert_eq!(out[0], Out::Phone(Down::Quick { text: "Сейчас посмотрю.".into() }));
    assert!(out.contains(&Out::Speak { utterance: 0, text: "Сейчас посмотрю.".into(), more: false }));
    assert_eq!(out.last(), Some(&Out::QuickSaid { turn: 4, text: "Сейчас посмотрю.".into() }));
    l.entry(text("m", "Нашла две задачи, обе идут сейчас."));
    let late = l.quick(4, "Ещё секунду.".into());
    assert_eq!(late, vec![Out::Phone(Down::Quick { text: "Ещё секунду.".into() })], "late: shown, not said, not told");
}

/// #1558: `nova-voxd` is told how far each speech went to the phone, chunk by chunk, so it gives at most `GIVEN` beyond
/// that; a speech waiting behind another is told nothing and stays at its first window.
#[test]
fn voxd_hears_what_went_to_the_phone_and_a_waiting_speech_nothing() {
    let took = |out: &[Out]| -> Vec<(u32, u64)> {
        out.iter().filter_map(|o| if let Out::Took { utterance, through } = o { Some((*utterance, *through)) } else { None }).collect()
    };
    let mut l = Lease::default();
    l.entry(text("m", "Длинный ответ, который звучит очень долго и подробно."));
    l.entry(finished());
    l.entry(user());
    l.entry(text("m2", "Второй ответ ждёт своей очереди."));
    let ten_s = 10 * EGRESS_RATE as usize;
    let out = l.chunk(0, chunk(0, ten_s));
    assert_eq!(took(&out), vec![(0, ten_s as u64)], "the chunk went: voxd may give the next");
    let mut out = vec![];
    for n in 0..2 { out.extend(l.chunk(1, chunk(n, ten_s))); }
    assert!(took(&out).is_empty(), "the second speech waits behind the first: its window stays where it was");
    for n in 1..4 { out.extend(l.chunk(0, chunk(n, ten_s))); }
    assert_eq!(took(&out), vec![(0, 2 * ten_s as u64), (0, 3 * ten_s as u64)], "30 s ahead of the phone: the rest waits, unacknowledged");
    const { assert!(GIVEN <= AHEAD, "voxd's window fits in what the phone takes ahead") };
}
