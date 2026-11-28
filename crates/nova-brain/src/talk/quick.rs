// SPDX-License-Identifier: FSL-1.1-ALv2
// Copyright (c) 2026 Sergey Nemesh <snemesh@gmail.com>
//! The quick voice's phrase in a talk (`nova_agent::quick`): the service
//! sends one live phrase («так, сейчас гляну…») while the agent thinks over
//! what was just said or told; it is said only while that turn has said
//! nothing yet — the microphone not paused, the user not talking, nothing
//! else being spoken. Whoever comes first speaks: an answer that came before
//! the phrase leaves it unsaid, a phrase that came first is heard before the
//! answer. No clock decides it.
//!
//! The phrase is a whole speech, so the voice tells when it was heard to its
//! end; the answer is a speech of its own. An answer ready while the phrase
//! still plays waits a pause ([`PAUSE`]) after its end — or after the user
//! cut it off — so the two do not run together (asked 13.11). An answer not
//! ready by then is said as soon as it is: a pause on top of the wait for the
//! model would only stretch the talk (13.11, live: the user heard ~5 s). With
//! no phrase said there is no pause at all. Its first words go on from the
//! phrase ([`go_on`]). A second phrase may follow the first once it was
//! heard, while the turn still says nothing: the service sends one on what
//! the agent has really started; the answer then goes on from that one.

use super::{Do, Talk};
use std::time::{Duration, Instant};

/// The pause between the quick phrase heard to its end and the answer.
///
/// - Why: said straight on, the phrase and the answer ran together into one
///   breathless sentence; the user asked for «about a second» when the
///   answer is ready by the phrase's end, and none otherwise (13.11).
/// - What it delays: only an answer ready before the phrase ended; one that
///   comes later is said as it comes, never held for the rest of the pause.
/// - Who wakes for it: the window, at this deadline once ([`Talk::quick_due`]),
///   nothing ticks meanwhile.
pub const PAUSE: Duration = Duration::from_millis(1000);

/// Where the quick phrase of the current turn is.
#[derive(Debug, Default)]
pub(super) struct Quick {
    /// The seq of the last message to the agent (the user's words, the
    /// tasks' news) and of the last thing the agent said or ended a turn
    /// with: a phrase is due while the first is the later.
    pub asked: u64,
    pub answered: u64,
    /// The phrase said this turn, not yet followed by the answer.
    pub phrase: Option<String>,
    /// The phrase the answer follows, until its first words are fitted to
    /// it ([`go_on`]).
    pub joining: Option<String>,
    /// The phrase's speech: when it was last heard (`None` while it still
    /// plays) the pause before the answer counts from.
    pub said: Option<u64>,
    pub ended: Option<Instant>,
    /// The answer's speech waiting for the pause after the phrase.
    pub waiting: Option<u64>,
    /// The journal's last seq when the person last said new words: a phrase
    /// on a message up to it is out of date ([`Talk::quick_overtaken`]).
    pub overtaken: u64,
}

/// Openings an answer starts anew with after the phrase: dropped, so it
/// goes on from it (live 13.11: «…сейчас гляну…» + «Да, вы правы…»).
const ANEW: [&str; 9] = ["да", "ага", "хорошо", "окей", "ок", "так", "ну", "итак", "конечно"];
/// The answer's first sentence says the phrase again when this share of
/// its meaningful words are the phrase's.
const AGAIN: f32 = 0.6;

/// The answer's first words `text` as they go on from the quick `phrase`
/// said before them: a fresh start («Да,», «Ага,») dropped, a first sentence
/// that says the phrase again dropped. The transcript keeps the answer as
/// written; only what is spoken changes.
pub(super) fn go_on(phrase: &str, text: &str) -> String {
    let mut rest = text.trim_start();
    loop {
        let word: String = rest.chars().take_while(|c| c.is_alphanumeric()).collect();
        let after = &rest[word.len()..];
        // Only a word standing apart («Да,», «Ага!»), never «Так что» or «Дальше».
        if word.is_empty() || !ANEW.contains(&word.to_lowercase().as_str()) || !after.starts_with([',', '!', '.', '—']) {
            break;
        }
        rest = after.trim_start_matches([',', '!', '.', '—', ' ']);
    }
    let end = rest.find(['.', '!', '?']).map_or(rest.len(), |i| i + 1);
    let (first, tail) = rest.split_at(end);
    let said = super::heard::key_words(phrase);
    let again = super::heard::key_words(first);
    let common = again.iter().filter(|w| said.contains(w)).count();
    if !again.is_empty() && common as f32 / again.len() as f32 >= AGAIN && !tail.trim().is_empty() {
        rest = tail.trim_start();
    }
    // The whole answer was such an opening («Хорошо.», «Да, конечно!»):
    // it is said as it is. An empty speech is refused, and that silenced
    // the conversation for good.
    if rest.trim().is_empty() {
        rest = text.trim_start();
    }
    // A speech of its own after a pause: it starts as a sentence does.
    let mut out = rest.to_string();
    if let Some(c) = out.chars().next() {
        out.replace_range(..c.len_utf8(), &c.to_uppercase().to_string());
    }
    out
}

impl Quick {
    /// The turn has said nothing of its own yet. A phrase of the quick
    /// voice said before does not stand in the way of another: the service
    /// sends a second one only on what the agent has really started
    /// (`nova-agentd` `hub/quick/act.rs`), and a phrase still playing is
    /// «something else being said» ([`Talk::quick`]).
    fn due(&self) -> bool {
        self.asked > self.answered
    }
}

impl Talk {
    /// The quick voice's phrase `text` for the service's `turn` came, on
    /// the message at the journal's seq `about` (0: a service that does not
    /// tell — taken for the last message seen): said now, if nothing stands
    /// in its way, and the service told ([`Do::QuickSaid`]); else dropped,
    /// and why logged.
    pub fn quick(&mut self, turn: u64, about: u64, text: &str) -> Vec<Do> {
        let about = if about == 0 { self.quick.asked } else { about };
        let why = match () {
            _ if !self.on || self.broken => "talk is off",
            _ if self.held => "the microphone is paused",
            _ if self.muted_after.is_some() => "the talk was silenced",
            _ if about <= self.quick.overtaken => "the user said new words since what it is on",
            _ if !self.quick.due() => "the turn said something already",
            _ if self.user_talking || self.near => "the user talks",
            _ if self.speaking() => "something else is being said",
            _ => "",
        };
        if !why.is_empty() {
            tracing::info!(turn, %text, why, "talk: a quick phrase not said");
            return Vec::new();
        }
        let mut out = Vec::new();
        self.next_ticket += 1;
        let ticket = self.next_ticket;
        // Whole: its end, as the voice reports it, is where the pause begins.
        self.open_speech(ticket, text.to_string(), false, &mut out);
        self.quick.phrase = Some(text.to_string());
        self.quick.said = Some(ticket);
        self.quick.ended = None;
        out.push(Do::QuickSaid { turn, text: text.to_string() });
        out
    }

    /// The person's new words go to the agent: a phrase on anything the
    /// journal held by now is out of date, however late it comes. Live
    /// 14.11, five phrases: one made while the person spoke again was said
    /// after their new words, once those were in the journal and the talk
    /// no longer silenced — as if it answered them.
    pub(super) fn quick_overtaken(&mut self) {
        self.quick.overtaken = self.last_seq;
    }

    /// A message to the agent at `seq`: its turn's quick phrase is due.
    pub(super) fn quick_asked(&mut self, seq: u64) {
        self.quick.asked = self.quick.asked.max(seq);
    }

    /// The agent said something at `seq` (or ended its turn): no phrase is
    /// due any more; the answer's first words go on from the one said.
    pub(super) fn quick_answered(&mut self, seq: u64) {
        // What the agent said before the turn (read again with each look) is no answer to it.
        if seq <= self.quick.asked {
            return;
        }
        self.quick.answered = self.quick.answered.max(seq);
        if let Some(phrase) = self.quick.phrase.take() {
            self.quick.joining = Some(phrase);
        }
    }

    /// The answer's first words, fitted to the phrase they follow ([`go_on`]).
    pub(super) fn quick_join(&mut self, text: String) -> String {
        match self.quick.joining.take() {
            Some(phrase) if !text.is_empty() => go_on(&phrase, &text),
            other => {
                self.quick.joining = other;
                text
            }
        }
    }

    /// Whether speech `ticket`, just opened for the answer, waits for the
    /// pause after the phrase: only while the phrase still plays. Ready after
    /// its end, the answer has kept the user waiting already.
    pub(super) fn quick_holds(&mut self, ticket: u64) -> bool {
        let Some(said) = self.quick.said else { return false };
        if self.speeches.iter().any(|s| s.ticket == said) {
            self.quick.waiting = Some(ticket);
            return true;
        }
        self.quick.said = None;
        false
    }

    /// Speech `ticket` was last heard at `now` (ended, cut off, failed): the
    /// pause after the phrase counts from here.
    pub(super) fn quick_heard_until(&mut self, ticket: u64, now: Instant) {
        if self.quick.said == Some(ticket) {
            self.quick.ended = Some(now);
        }
    }

    /// When the answer waiting for the pause is due: the window wakes then.
    /// Not while the user talks: [`Self::tick`] would do nothing, and a
    /// deadline gone by would draw a frame on every vblank until they stop
    /// (#1383); what they say wakes the window anyway.
    pub fn quick_due(&self) -> Option<Instant> {
        self.quick.waiting?;
        if self.user_talking {
            return None;
        }
        self.quick.ended.map(|at| at + PAUSE)
    }

    /// The pause is over at `now`: the answer waiting for it is said, unless
    /// the user talks (then it waits for their phrase's end, as any speech).
    pub fn tick(&mut self, now: Instant) -> Vec<Do> {
        let mut out = Vec::new();
        if self.quick_due().is_none_or(|due| now < due) || self.user_talking {
            return out;
        }
        let Some(ticket) = self.quick.waiting.take() else { return out };
        self.quick.said = None;
        if let Some(s) = self.speeches.iter_mut().find(|s| s.ticket == ticket && s.withheld) {
            s.withheld = false;
            out.push(Do::Speak { ticket, text: s.text.clone(), more: s.open });
        }
        out
    }

    /// The turn ended with no words after the phrase: no answer waits for a
    /// pause after it.
    pub(super) fn quick_close(&mut self, seq: u64) {
        // An old turn's end, read again with each look, closes nothing of this one.
        if seq <= self.quick.asked {
            return;
        }
        self.quick_answered(seq);
        if self.quick.waiting.is_none() {
            self.quick.said = None;
            self.quick.joining = None;
        }
    }
}

#[cfg(test)]
mod tests {
    use super::super::tests::{entry, finished, hearing, said, talking, text};
    use super::super::{Heard, SpeechEnd, Spoke};
    use super::*;
    use crate::Item;
    use std::time::{Duration, Instant};

    const PHRASE: &str = "Так, сейчас гляну…";

    fn news(seq: u64) -> crate::Entry {
        entry(seq, Item::User { relayed: false, aloud: None, delivery: None,
            text: "[обновления задач]\nЗадача 5 ждёт ответа".into(), attachments: vec![], source: Some(nova_agent::wire::UPDATES.into()), aside: None, reaction: None })
    }

    #[test]
    fn the_answer_comes_a_pause_after_the_phrase_was_heard_to_its_end() {
        let mut t = talking();
        let mut journal = vec![entry(1, Item::user("Что в почте?"))];
        assert!(t.observe(Some(7), &journal).is_empty());
        let out = t.quick(3, 0, PHRASE);
        assert_eq!(out, [Do::Speak { ticket: 1, text: PHRASE.into(), more: false }, Do::QuickSaid { turn: 3, text: PHRASE.into() }], "whole: its end is heard");
        let start = Instant::now();
        t.spoke(1, &Spoke::Started, start);
        journal.push(text(2, "Новых писем два, оба от GitHub про сборки. Ещё"));
        assert!(t.observe(Some(7), &journal).is_empty(), "the phrase plays: the answer waits");
        assert_eq!(t.quick_due(), None, "the phrase still plays: no deadline yet");
        let end = start + Duration::from_millis(1500);
        t.spoke(1, &Spoke::Ended(SpeechEnd::Done), end);
        assert_eq!(t.quick_due(), Some(end + PAUSE));
        // The user talks in the pause: no deadline to wake for while they do (#1383).
        t.heard(&Heard::Near(true), true, end + PAUSE / 4);
        assert_eq!(t.quick_due(), None, "nothing to wake for while the user talks");
        t.heard(&Heard::Near(false), true, end + PAUSE / 3);
        assert_eq!(t.quick_due(), Some(end + PAUSE), "their voice said nothing: the pause goes on");
        assert!(t.tick(end + PAUSE / 2).is_empty(), "the pause");
        assert_eq!(t.tick(end + PAUSE), [Do::Speak { ticket: 2, text: "Новых писем два, оба от GitHub про сборки.".into(), more: true }]);
        assert_eq!(t.quick_due(), None, "nothing to wake for after");
        journal.push(finished(3));
        assert_eq!(said(&t.observe(Some(7), &journal)), ["+ Ещё|"], "the answer goes on in its own speech");
        assert!(t.quick(4, 0, PHRASE).is_empty(), "one phrase a turn");
    }

    /// 14.11: the service sends a second phrase on what the agent has really
    /// started (its first tool); it is said once the first was heard, while
    /// the turn says nothing, and the answer goes on from it.
    #[test]
    fn a_phrase_on_what_was_started_follows_the_first_once_it_was_heard() {
        let mut t = talking();
        let mut journal = vec![entry(1, Item::user("Поручи проверить диалог"))];
        t.observe(Some(7), &journal);
        assert_eq!(said(&t.quick(3, 0, PHRASE)), [PHRASE]);
        let start = Instant::now();
        t.spoke(1, &Spoke::Started, start);
        assert!(t.quick(4, 0, "Ставлю задачу на проверку диалога.").is_empty(), "the first still plays");
        t.spoke(1, &Spoke::Ended(SpeechEnd::Done), start + Duration::from_secs(2));
        let out = t.quick(5, 0, "Ставлю задачу на проверку диалога.");
        assert_eq!(said(&out), ["Ставлю задачу на проверку диалога."]);
        assert!(out.contains(&Do::QuickSaid { turn: 5, text: "Ставлю задачу на проверку диалога.".into() }));
        journal.push(text(2, "Да, поставила задачу. Она проверит логику."));
        journal.push(finished(3));
        t.spoke(2, &Spoke::Started, start + Duration::from_secs(3));
        let out = t.observe(Some(7), &journal);
        assert!(said(&out).is_empty(), "the answer waits for the second phrase: {out:?}");
        assert!(t.quick(6, 0, "Ещё одна.").is_empty(), "the answer began: no more phrases");
    }

    /// Review 13.11: «Хорошо.» after a quick phrase was all opening: an
    /// empty speech went out, was refused, and the talk fell silent for good.
    #[test]
    fn an_answer_that_is_only_an_opening_is_said_and_the_talk_goes_on() {
        let mut t = talking();
        let mut journal = vec![entry(1, Item::user("Запомни встречу в пять"))];
        t.observe(Some(7), &journal);
        t.quick(3, 0, PHRASE);
        let start = Instant::now();
        t.spoke(1, &Spoke::Started, start);
        t.spoke(1, &Spoke::Ended(SpeechEnd::Done), start + Duration::from_millis(1200));
        journal.push(text(2, "Хорошо."));
        journal.push(finished(3));
        let out = t.observe(Some(7), &journal);
        assert_eq!(out, [Do::Speak { ticket: 2, text: "Хорошо.".into(), more: false }]);
        journal.push(entry(4, Item::user("А что ещё?")));
        journal.push(text(5, "Больше ничего на сегодня не запланировано."));
        journal.push(finished(6));
        assert_eq!(said(&t.observe(Some(7), &journal)), ["Больше ничего на сегодня не запланировано."], "not silenced");
    }

    #[test]
    fn the_talk_read_again_keeps_the_phrase_so_an_answer_ready_during_it_waits_and_goes_on_from_it() {
        // Live 13.11: every look read the old turns again, their ends cleared
        // the phrase, and the answer ready during it came straight after it.
        let mut t = talking();
        let mut journal = vec![
            entry(1, Item::user("Привет")),
            text(2, "Привет, я на связи и слушаю.\n"),
            finished(3),
            entry(4, Item::user("А разве тесты это не учитывали?")),
        ];
        t.observe(Some(7), &journal);
        t.spoke(1, &Spoke::Ended(SpeechEnd::Done), Instant::now());
        t.quick(1, 0, "Хм, справедливый вопрос, смотрите…");
        let ticket = t.next_ticket;
        let start = Instant::now();
        t.spoke(ticket, &Spoke::Started, start);
        assert!(t.observe(Some(7), &journal).is_empty(), "read again");
        journal.push(text(5, "Да, вы правы: тесты"));
        assert!(t.observe(Some(7), &journal).is_empty(), "no sentence yet");
        assert!(t.observe(Some(7), &journal).is_empty(), "read again: nothing new");
        journal[4] = text(5, "Да, вы правы: тесты проверяли только слова, а не уместность. Ещё");
        assert!(t.observe(Some(7), &journal).is_empty(), "ready while the phrase plays: it waits");
        let end = start + Duration::from_millis(1300);
        t.spoke(ticket, &Spoke::Ended(SpeechEnd::Done), end);
        assert!(t.observe(Some(7), &journal).is_empty(), "read again after the end: still waits");
        assert!(t.tick(end + PAUSE - Duration::from_millis(1)).is_empty());
        assert_eq!(said(&t.tick(end + PAUSE)), ["Вы правы: тесты проверяли только слова, а не уместность."], "a pause, then on from the phrase");
    }

    #[test]
    fn an_answer_ready_after_the_phrase_ended_is_said_at_once_and_without_a_phrase_there_is_no_pause() {
        let mut t = talking();
        let mut journal = vec![entry(1, Item::user("Что в почте?"))];
        t.observe(Some(7), &journal);
        t.quick(3, 0, PHRASE);
        let ended = Instant::now() - PAUSE / 3;
        t.spoke(1, &Spoke::Ended(SpeechEnd::Done), ended);
        journal.push(text(2, "Новых писем два, оба от GitHub про сборки. Ещё"));
        let out = t.observe(Some(7), &journal);
        assert_eq!(said(&out), ["Новых писем два, оба от GitHub про сборки."], "ready just after the end: at once, not the rest of the pause");
        assert_eq!(t.quick_due(), None);
        let long_ago = Instant::now() - Duration::from_secs(5);
        let mut t = talking();
        t.observe(Some(7), &[entry(1, Item::user("Что в почте?"))]);
        t.quick(3, 0, PHRASE);
        t.spoke(1, &Spoke::Ended(SpeechEnd::Done), long_ago);
        let out = t.observe(Some(7), &[entry(1, Item::user("Что в почте?")), text(2, "Новых писем два, оба от GitHub про сборки. Ещё")]);
        assert_eq!(said(&out), ["Новых писем два, оба от GitHub про сборки."], "heard long ago: no wait");
        let mut t = talking();
        let out = t.observe(Some(7), &[entry(1, Item::user("Что в почте?")), text(2, "Новых писем два, оба от GitHub про сборки. Ещё")]);
        assert_eq!(said(&out), ["Новых писем два, оба от GitHub про сборки."], "no phrase: no pause");
        assert_eq!(t.quick_due(), None);
    }

    #[test]
    fn the_user_talking_over_the_phrase_holds_the_answer_until_their_phrase_and_a_request_drops_it() {
        let mut t = talking();
        let mut journal = vec![entry(1, Item::user("Что в почте?"))];
        t.observe(Some(7), &journal);
        t.quick(3, 0, PHRASE);
        let now = Instant::now();
        t.spoke(1, &Spoke::Started, now);
        journal.push(text(2, "Новых писем два, оба от GitHub про сборки. Ещё"));
        t.observe(Some(7), &journal);
        t.spoke(1, &Spoke::Ended(SpeechEnd::Stopped), now);
        t.heard(&hearing("А что с календарём", ""), false, now);
        assert!(t.tick(now + PAUSE).is_empty(), "the user talks: the answer waits");
        let out = t.heard(&super::super::Heard::Phrase("А что с календарём?".into()), false, now + PAUSE);
        assert!(!said(&out).iter().any(|s| s.contains("писем")), "their request: the old answer is not said over it: {out:?}");
    }

    #[test]
    fn an_answer_that_came_first_leaves_the_phrase_unsaid() {
        let mut t = talking();
        let journal = vec![entry(1, Item::user("Который час?")), text(2, "Сейчас десять утра, а встреча в одиннадцать. И")];
        assert_eq!(said(&t.observe(Some(7), &journal)), ["Сейчас десять утра, а встреча в одиннадцать."]);
        assert!(t.quick(1, 0, PHRASE).is_empty());
    }

    /// Live 14.11, five phrases: the person spoke again while the phrase on
    /// their words before was made; their new words went into the turn under
    /// way, and the old phrase was said after them.
    #[test]
    fn a_phrase_on_what_the_user_has_spoken_after_is_not_said() {
        let mut t = talking();
        let mut journal = vec![entry(1, Item::user("Что в почте?"))];
        t.observe(Some(7), &journal);
        let out = t.heard(&Heard::Phrase("Нет, сначала календарь.".into()), false, Instant::now());
        assert!(out.contains(&Do::Send("Нет, сначала календарь.".into())), "{out:?}");
        assert!(t.quick(1, 1, PHRASE).is_empty(), "silenced until their words are in the journal");
        // The turn under way took them: the talk is silenced no more, and the old phrase arrives.
        journal.push(entry(2, Item::user("Нет, сначала календарь.")));
        t.observe(Some(7), &journal);
        assert!(t.quick(1, 1, PHRASE).is_empty(), "on the words before: out of date");
        assert_eq!(said(&t.quick(2, 2, "Про календарь, секунду.")), ["Про календарь, секунду."], "on the new words");
        // The journal read anew from its start (#1397) counts seqs again.
        t.rewound(0);
        assert_eq!(t.quick.overtaken, 0);
    }

    #[test]
    fn no_phrase_while_the_user_talks_the_microphone_is_paused_or_something_is_said() {
        let mut t = talking();
        t.observe(Some(7), &[entry(1, Item::user("Что в почте?"))]);
        t.heard(&hearing("А ещё посмотри", " календарь"), false, Instant::now());
        assert!(t.quick(1, 0, PHRASE).is_empty(), "the user talks");

        let mut t = talking();
        t.held = true;
        t.observe(Some(7), &[entry(1, Item::user("Что в почте?"))]);
        assert!(t.quick(1, 0, PHRASE).is_empty(), "paused");

        let mut t = talking();
        let journal = vec![entry(1, Item::user("Расскажи")), text(2, "Долгий ответ про диски. Ещё"), entry(3, Item::user("А почта?"))];
        t.observe(Some(7), &journal);
        assert!(t.quick(1, 0, PHRASE).is_empty(), "the answer before is still being said");
    }

    #[test]
    fn a_turn_without_words_leaves_the_phrase_alone_and_nothing_waits_after_it() {
        let mut t = talking();
        let mut journal = vec![news(1)];
        t.observe(Some(7), &journal);
        assert_eq!(said(&t.quick(1, 0, PHRASE)), [PHRASE], "news starts a turn too");
        journal.push(text(2, "[молчу]"));
        assert!(t.observe(Some(7), &journal).is_empty(), "the silence not said");
        journal.push(finished(3));
        assert!(t.observe(Some(7), &journal).is_empty());
        t.spoke(1, &Spoke::Ended(SpeechEnd::Done), Instant::now());
        assert_eq!(t.quick_due(), None, "no answer: nothing to wake for");
        journal.push(entry(4, Item::user("А почта?")));
        journal.push(text(5, "Да, почта пуста со вчерашнего вечера. И"));
        assert_eq!(said(&t.observe(Some(7), &journal)), ["Да, почта пуста со вчерашнего вечера."], "the next turn's answer: no pause, not fitted to the old phrase");
    }

    #[test]
    fn the_services_mark_of_the_phrase_does_not_end_the_answers_speech() {
        let mut t = talking();
        let mut journal = vec![entry(1, Item::user("Что в почте?"))];
        t.observe(Some(7), &journal);
        t.quick(1, 0, PHRASE);
        journal.push(text(2, "Новых писем два, оба от GitHub про сборки. Ещё"));
        t.observe(Some(7), &journal);
        journal.push(entry(3, Item::Quick { text: PHRASE.into(), noted: true }));
        assert!(t.observe(Some(7), &journal).is_empty(), "the answer goes on, not closed");
    }

    #[test]
    fn the_answer_goes_on_from_the_phrase_not_anew_and_not_again() {
        assert_eq!(go_on("Хм, справедливый вопрос, смотрите…", "Да, вы правы: тесты этого не проверяли."), "Вы правы: тесты этого не проверяли.");
        assert_eq!(go_on("Открываю почту…", "Ага! Хорошо, новых писем два."), "Новых писем два.");
        assert_eq!(go_on("Открываю почту…", "Открываю почту. Новых писем два."), "Новых писем два.", "the phrase said again");
        assert_eq!(go_on("Открываю почту…", "Открываю почту."), "Открываю почту.", "nothing else to say: kept");
        assert_eq!(go_on("Хм, смотрите…", "Так что звук пропадал из-за приглушения."), "Так что звук пропадал из-за приглушения.", "«Так что» is no fresh start");
        assert_eq!(go_on("О, интересная мысль…", "Даша просила то же самое."), "Даша просила то же самое.");
        // The whole answer an opening: said as it is, never an empty speech (refused, it silenced the talk).
        assert_eq!(go_on("Так, сейчас гляну…", "Хорошо."), "Хорошо.");
        assert_eq!(go_on("Так, сейчас гляну…", "Да, конечно!"), "Да, конечно!");
    }

    #[test]
    fn the_answers_first_words_are_spoken_as_the_phrases_continuation() {
        let mut t = talking();
        let mut journal = vec![entry(1, Item::user("А разве тесты это не учитывали?"))];
        t.observe(Some(7), &journal);
        t.quick(1, 0, "Хм, справедливый вопрос, смотрите…");
        t.spoke(1, &Spoke::Ended(SpeechEnd::Done), Instant::now() - PAUSE);
        journal.push(text(2, "Да, вы правы: тесты проверяли только слова, а не уместность. Ещё"));
        assert_eq!(said(&t.observe(Some(7), &journal)), ["Вы правы: тесты проверяли только слова, а не уместность."]);
        journal[1] = text(2, "Да, вы правы: тесты проверяли только слова, а не уместность. Ещё, да, это пробел.\n");
        journal.push(finished(3));
        assert_eq!(said(&t.observe(Some(7), &journal)), ["+ Ещё, да, это пробел.|"], "only the first words are fitted");
    }

    #[test]
    fn what_the_agent_said_before_the_turn_does_not_take_the_phrase() {
        let mut t = talking();
        let journal = vec![entry(1, Item::user("Привет")), text(2, "Привет, я на связи и слушаю.\n"), finished(3), entry(4, Item::user("Что нового?"))];
        t.observe(Some(7), &journal);
        // The greeting was heard to its end.
        t.spoke(1, &Spoke::Ended(SpeechEnd::Done), Instant::now());
        let ticket = match t.quick(1, 0, PHRASE).first() {
            Some(Do::Speak { ticket, .. }) => *ticket,
            other => panic!("{other:?}"),
        };
        assert!(t.observe(Some(7), &journal).is_empty(), "read again: the old answer and turn end leave the phrase open");
        assert!(t.speeches.iter().any(|s| s.ticket == ticket) && t.quick.phrase.is_some(), "the answer to come goes on from it");
    }
}
