// SPDX-License-Identifier: FSL-1.1-ALv2
// Copyright (c) 2026 Sergey Nemesh <snemesh@gmail.com>
use super::*;
use nova_agent::wire::Item;
use nova_phone::app::voice_direct::Key;

const DEVICE: &str = "phone:ab";

fn text(id: &str, delta: &str) -> Entry { Entry { seq: 1, at: 0, item: Item::Agent { event: Event::Text { id: id.into(), delta: delta.into() } } } }
fn finished() -> Entry { Entry { seq: 2, at: 0, item: Item::Agent { event: Event::TurnFinished { ok: true, error: None } } } }
fn user(d: Option<Delivery>) -> Entry {
    let mut item = Item::user("слова");
    if let Item::User { delivery, .. } = &mut item { *delivery = d.map(Box::new); }
    Entry { seq: 3, at: 0, item }
}
fn delivered(t: Turn) -> Delivery { Direct::new(DEVICE.into()).delivery(&t) }
fn ours(t: Turn) -> Entry { user(Some(delivered(t))) }
fn aside(t: Turn) -> Entry { Entry { seq: 4, at: 0, item: Item::Aside { text: "Саш, минутку".into(), delivery: Some(Box::new(delivered(t))) } } }
fn soniox() -> Option<Voiced> { Some(Voiced { model: "tts-rt-v2".into(), voice: "Andrei".into(), language: "ru".into() }) }
fn feed(l: &mut Direct, entries: Vec<Entry>) -> Vec<Out> { entries.into_iter().flat_map(|e| l.entry(e, &mut soniox)).collect() }
fn replies(out: &[Out]) -> Vec<(Turn, Outcome)> {
    out.iter().filter_map(|o| match o { Out::Phone(Down::Reply { turn, outcome }) => Some((*turn, outcome.clone())), _ => None }).collect()
}
fn spoken(outcome: &Outcome) -> &str { match outcome { Outcome::Speak { text, .. } => text, other => panic!("not spoken: {other:?}") } }
fn phrase(l: &mut Direct, t: Turn, text: &str) -> Vec<Out> { l.up(Up::Phrase { turn: t, text: text.into() }, Instant::now()) }

#[test]
fn a_phrase_is_said_once_and_its_turn_ends_in_one_reply_with_the_computers_voice() {
    let mut l = Direct::new(DEVICE.into());
    let a = [1; 32];
    assert_eq!(phrase(&mut l, a, "Что с задачами?"), vec![Out::Say { turn: a, text: "Что с задачами?".into() }]);
    assert!(phrase(&mut l, a, "Что с задачами?").is_empty(), "a repeat is never said again");
    assert!(feed(&mut l, vec![text("x", "Это ещё до фразы.")]).is_empty(), "nothing before the phrase's entry answers it");
    let out = feed(&mut l, vec![ours(a), text("m1", "Две задачи ждут. "), text("m1", "Обе ваши."), text("m2", "Ещё одна готова."), finished()]);
    let r = replies(&out);
    assert_eq!(r.len(), 1, "{out:?}");
    assert_eq!(spoken(&r[0].1), "Две задачи ждут. Обе ваши.\n\nЕщё одна готова.");
    assert!(matches!(&r[0].1, Outcome::Speak { utterance: 0, voice, language, model, .. } if voice == "Andrei" && language == "ru" && model == "tts-rt-v2"));
    assert!(feed(&mut l, vec![text("m3", "Сам по себе."), finished()]).is_empty(), "the agent's own turn is never spoken");
}

#[test]
fn silence_an_aside_and_a_refusal_are_terminal_results_too() {
    let mut l = Direct::new(DEVICE.into());
    let (a, b, c, d) = ([1; 32], [2; 32], [3; 32], [4; 32]);
    for t in [a, b, c, d] { phrase(&mut l, t, "слова"); }
    let out = feed(&mut l, vec![ours(a), text("m", "[мол"), text("m", "чу]"), finished()]);
    assert_eq!(replies(&out), vec![(a, Outcome::Silent(Silence::Quiet))]);
    assert_eq!(replies(&feed(&mut l, vec![aside(b)])), vec![(b, Outcome::Silent(Silence::Aside))]);
    assert_eq!(replies(&l.refused(c)), vec![(c, Outcome::Silent(Silence::Refused))]);
    assert!(l.refused(c).is_empty(), "once");
    // A tool-only turn: nothing to speak.
    assert_eq!(replies(&feed(&mut l, vec![ours(d), finished()])), vec![(d, Outcome::Silent(Silence::Quiet))]);
}

#[test]
fn a_cut_before_the_hub_took_the_phrase_mutes_its_turn_when_it_comes() {
    let mut l = Direct::new(DEVICE.into());
    let a = [1; 32];
    phrase(&mut l, a, "Расскажи всё");
    assert_eq!(replies(&l.up(Up::CutTurn { turn: a, started: false }, Instant::now())), vec![(a, Outcome::Silent(Silence::Cut))]);
    let out = feed(&mut l, vec![ours(a), text("m", "Длинный ответ."), finished()]);
    assert!(replies(&out).is_empty(), "no second terminal: {out:?}");
    assert_eq!(out, vec![Out::Unheard { text: String::new(), cut: false, rest: true }]);
}

#[test]
fn after_a_cut_the_old_turns_late_answer_never_becomes_the_new_phrases_reply() {
    let mut l = Direct::new(DEVICE.into());
    let (a, b) = ([1; 32], [2; 32]);
    phrase(&mut l, a, "Первая");
    feed(&mut l, vec![ours(a), text("m", "Начало ответа. ")]);
    let out = l.up(Up::CutTurn { turn: a, started: false }, Instant::now());
    assert_eq!(replies(&out), vec![(a, Outcome::Silent(Silence::Cut))]);
    assert!(out.contains(&Out::Unheard { text: "Начало ответа.".into(), cut: false, rest: true }), "{out:?}");
    // The new phrase waits in the Hub's queue while the old turn writes on.
    phrase(&mut l, b, "Вторая");
    let late = feed(&mut l, vec![text("m", "Опоздавшее продолжение."), text("m2", "Ещё первого."), finished()]);
    assert!(replies(&late).is_empty(), "{late:?}");
    let out = feed(&mut l, vec![ours(b), text("n", "Ответ второй."), finished()]);
    let r = replies(&out);
    assert_eq!(r.len(), 1);
    assert_eq!((r[0].0, spoken(&r[0].1)), (b, "Ответ второй."));
}

#[test]
fn another_persons_message_in_the_turn_closes_the_reply_and_another_device_is_not_ours() {
    let mut l = Direct::new(DEVICE.into());
    let a = [1; 32];
    phrase(&mut l, a, "Фраза");
    let other = Delivery { device_id: "phone:other".into(), client_msg_id: message_id(&a) };
    assert!(feed(&mut l, vec![user(Some(other)), text("m", "Чужое.")]).is_empty(), "the same id from another device is not this phrase");
    let out = feed(&mut l, vec![ours(a), text("m", "Ответ на фразу. "), user(None), text("m", "Уже на набранное."), finished()]);
    let r = replies(&out);
    assert_eq!(r.len(), 1);
    assert_eq!(spoken(&r[0].1), "Ответ на фразу.");
}

#[test]
fn a_voice_of_another_provider_is_told_not_swapped_and_a_long_reply_is_bounded() {
    let mut l = Direct::new(DEVICE.into());
    let (a, b) = ([1; 32], [2; 32]);
    phrase(&mut l, a, "Фраза");
    l.entry(ours(a), &mut soniox);
    l.entry(text("m", "Готово."), &mut soniox);
    let out = l.entry(finished(), &mut || None);
    assert_eq!(out, vec![reply(a, Outcome::NoVoice), Out::Unheard { text: "Готово.".into(), cut: false, rest: false }]);
    phrase(&mut l, b, "Длинно");
    let sentence = format!("{}.", "слово ".repeat(200).trim());
    let long: String = (0..20).map(|_| format!("{sentence} ")).collect();
    let out = feed(&mut l, vec![ours(b), text("m", &long), finished()]);
    let text = spoken(&replies(&out)[0].1).to_string();
    assert!(text.len() <= MAX_REPLY && text.len() > MAX_REPLY - 2 * sentence.len(), "whole pieces within the bound: {}", text.len());
    let Some(Out::Unheard { text: rest, cut: true, rest: false }) = out.last() else { panic!("{out:?}") };
    let words = |s: &str| s.split_whitespace().collect::<Vec<_>>().join(" ");
    assert_eq!(words(&format!("{text} {rest}")), words(&long), "what did not fit is unheard, nothing lost");
}

#[test]
fn keys_are_correlated_by_request_bounded_and_tts_only_for_the_current_reply() {
    let mut l = Direct::new(DEVICE.into());
    let t0 = Instant::now();
    let issue = |r, p| vec![Out::Issue { request: r, purpose: p }];
    let refused = |r, reason| vec![Out::Phone(Down::KeyRefused { request: r, reason })];
    assert_eq!(l.up(Up::Key { request: 1, purpose: Purpose::Stt }, t0), issue(1, Purpose::Stt));
    assert_eq!(l.up(Up::Key { request: 2, purpose: Purpose::Stt }, t0), refused(2, KeyRefusal::Budget), "one outstanding");
    assert_eq!(l.up(Up::Key { request: 2, purpose: Purpose::Stt }, t0), refused(2, KeyRefusal::Order), "numbers go up");
    assert_eq!(l.issued(1, Some((Key("temp:1".into()), 99))), vec![Out::Phone(Down::Key { request: 1, key: Key("temp:1".into()), expires_at: 99 })]);
    assert!(l.issued(1, Some((Key("temp:again".into()), 99))).is_empty(), "a late or repeated answer goes nowhere");
    assert_eq!(l.up(Up::Key { request: 3, purpose: Purpose::Stt }, t0 + Duration::from_millis(500)), refused(3, KeyRefusal::Budget), "too soon");
    assert_eq!(l.up(Up::Key { request: 4, purpose: Purpose::Stt }, t0 + KEY_EVERY), issue(4, Purpose::Stt));
    assert_eq!(l.issued(4, None), refused(4, KeyRefusal::Unavailable));
    // TTS: only the last reply, once.
    let a = [1; 32];
    let tts = Purpose::Tts { turn: a, utterance: 0 };
    assert_eq!(l.up(Up::Key { request: 5, purpose: tts }, t0), refused(5, KeyRefusal::Turn), "no reply yet");
    phrase(&mut l, a, "Фраза");
    feed(&mut l, vec![ours(a), text("m", "Ответ."), finished()]);
    assert_eq!(l.up(Up::Key { request: 6, purpose: Purpose::Tts { turn: a, utterance: 1 } }, t0), refused(6, KeyRefusal::Turn), "not its utterance");
    assert_eq!(l.up(Up::Key { request: 7, purpose: tts }, t0), issue(7, tts));
    assert_eq!(l.up(Up::Key { request: 8, purpose: tts }, t0 + KEY_EVERY), refused(8, KeyRefusal::Turn), "one key per reply");
    // Cut while its key is made: the key is dropped, the request refused; how much was heard is not promised.
    assert_eq!(l.up(Up::CutTurn { turn: a, started: true }, t0), vec![Out::Unheard { text: "Ответ.".into(), cut: true, rest: false }]);
    assert_eq!(l.issued(7, Some((Key("temp:7".into()), 99))), refused(7, KeyRefusal::Turn));
    assert!(l.up(Up::CutTurn { turn: a, started: true }, t0).is_empty(), "a second cut tells nothing again");
}

#[test]
fn a_lease_keeps_every_phrase_id_and_ends_when_it_cannot_keep_more() {
    let mut l = Direct::new(DEVICE.into());
    for i in 0..MAX_PHRASES as u32 {
        let mut t = [0; 32];
        t[..4].copy_from_slice(&i.to_be_bytes());
        assert_eq!(phrase(&mut l, t, "x").len(), 1);
    }
    assert!(phrase(&mut l, [0; 32], "x").is_empty(), "the first one is still known");
    assert_eq!(phrase(&mut l, [9; 32], "x"), vec![Out::End(Some(LostReason::Full))]);
    assert_eq!(l.up(Up::Audio { seq: 0, codec: nova_phone::app::voice::Codec::Pcm16, payload: vec![0; 640] }, Instant::now()), vec![Out::End(None)]);
}

#[test]
fn the_computers_voice_and_dictation_become_the_phones_speech_and_hints() {
    let mut v = nova_voice::Voice { provider: nova_voice::Provider::Soniox, language: "ru".into(), ..Default::default() };
    let got = voiced(&v).unwrap();
    assert_eq!((got.voice.as_str(), got.language.as_str()), ("Andrei", "ru"), "the voice the computer reads with");
    assert!(!got.model.is_empty());
    v.provider = nova_voice::Provider::OpenAi;
    assert_eq!(voiced(&v), None, "another provider is told, never swapped");
    let mut dict = nova_voice::Dictionary::default();
    dict.add("Novision", "нова вижн, на Vision");
    let h = hints(nova_voice::SttEngine::Soniox.caps().languages, dict.context());
    assert_eq!((h.languages, h.terms), (vec!["ru".to_string(), "en".to_string()], vec!["Novision".to_string()]));
    assert!(h.text.unwrap().contains("нова вижн"));
    let many: Vec<String> = (0..300).map(|i| format!("{i}{}", "ы".repeat(60))).collect();
    let context = serde_json::json!({"terms": many, "text": "«a» произносится как «b». ".repeat(1000)});
    let h = hints(&[], Some(context));
    let mut w = nova_phone::app::voice::Down::Direct { region: nova_phone::app::voice_direct::Region::Us, hints: h.clone() };
    assert!(w.encode().is_ok(), "always within the wire's bounds");
    assert!(h.terms.len() < 300 && h.text.as_ref().unwrap().len() <= MAX_CONTEXT_TEXT && h.text.unwrap().ends_with('.'));
    w = nova_phone::app::voice::Down::Direct { region: nova_phone::app::voice_direct::Region::Eu, hints: hints(&[], None) };
    assert!(w.encode().is_ok());
}

#[test]
fn words_the_hub_will_not_give_the_agent_end_their_phrase_silent_once() {
    let mut l = Direct::new(DEVICE.into());
    let (a, b, c) = ([1; 32], [2; 32], [3; 32]);
    for t in [a, b, c] { phrase(&mut l, t, "слова"); }
    let other = Delivery { device_id: "phone:other".into(), client_msg_id: message_id(&a) };
    assert!(l.not_said(&other).is_empty(), "another device's words are not this lease's");
    assert_eq!(replies(&l.not_said(&delivered(a))), vec![(a, Outcome::Silent(Silence::Refused))]);
    assert!(l.not_said(&delivered(a)).is_empty(), "once");
    // Cut first: its terminal went; the Hub's word ends nothing more.
    l.up(Up::CutTurn { turn: b, started: false }, Instant::now());
    assert!(l.not_said(&delivered(b)).is_empty());
    // Taken by the agent already: its turn's reply is the terminal, not this.
    feed(&mut l, vec![ours(c)]);
    assert!(l.not_said(&delivered(c)).is_empty());
    assert_eq!(replies(&feed(&mut l, vec![text("m", "Ответ."), finished()])).len(), 1);
}

/// The speaker under a reply (23.11): the phone names a journal entry, the owner reads its words and answers as a
/// whole reply in the computer's voice; the key is issued for it once; a cut tells the Hub nothing.
#[test]
fn an_entry_read_aloud_is_one_whole_reply_keyed_once_and_its_cut_tells_the_hub_nothing() {
    let mut l = Direct::streaming(DEVICE.into());
    let (a, b, c) = ([7; 32], [8; 32], [9; 32]);
    let now = Instant::now();
    assert_eq!(l.up(Up::Read { turn: a, entry: 360 }, now), vec![Out::Read { turn: a, entry: 360 }]);
    assert!(l.up(Up::Read { turn: a, entry: 360 }, now).is_empty(), "a repeat is nothing");
    let out = l.read_words(a, Some("Музыку сделал тише.\n\n```sh\nmix.py\n```\nФайлы: `~/Pictures/v/ru.mp4`."), &mut soniox);
    let r = replies(&out);
    assert_eq!(r.len(), 1, "{out:?}");
    assert!(matches!(&r[0].1, Outcome::Speak { utterance: 0, voice, .. } if voice == "Andrei"), "whole, in a streamed lease too");
    assert!(!spoken(&r[0].1).contains("```"), "{:?}", spoken(&r[0].1));
    let key = |l: &mut Direct, request, turn, at| l.up(Up::Key { request, purpose: Purpose::Tts { turn, utterance: 0 } }, at);
    assert_eq!(key(&mut l, 1, a, now), vec![Out::Issue { request: 1, purpose: Purpose::Tts { turn: a, utterance: 0 } }]);
    assert_eq!(l.issued(1, Some((Key("k".into()), 9))), vec![Out::Phone(Down::Key { request: 1, key: Key("k".into()), expires_at: 9 })]);
    assert_eq!(key(&mut l, 2, a, now + KEY_EVERY), vec![Out::Phone(Down::KeyRefused { request: 2, reason: KeyRefusal::Turn })], "once");
    assert!(l.up(Up::CutTurn { turn: a, started: true }, now).is_empty(), "words read aloud answered nobody: no Unheard");
    // No words of the agent at that entry, or only silence.
    assert_eq!(replies(&l.read_words(b, None, &mut soniox)), vec![(b, Outcome::Silent(Silence::Refused))]);
    assert_eq!(replies(&l.read_words(c, Some("[молчу]"), &mut soniox)), vec![(c, Outcome::Silent(Silence::Quiet))]);
    assert_eq!(replies(&l.read_words(c, Some("Готово."), &mut || None)), vec![(c, Outcome::NoVoice)]);
}
