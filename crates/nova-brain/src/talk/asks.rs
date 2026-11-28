// SPDX-License-Identifier: FSL-1.1-ALv2
// Copyright (c) 2026 Sergey Nemesh <snemesh@gmail.com>
//! The phrase that cards wait («Нужно ваше разрешение») is owed until the
//! user heard it to its end. The agent that asks for permission stands
//! still until answered, and in a voice talk the user may not be looking
//! at the window: a phrase that was never said, or that they talked over,
//! leaves the agent waiting and the conversation silent (#1396).
//!
//! Which cards wait is the journal's to say ([`nova_agent::cards`]); here is
//! only whether the phrase for them was heard. It is said when a card
//! comes, and again whenever it can be said and was not heard:
//!
//! - the card came while nothing may be said — the microphone paused, the
//!   answer silenced by «стоп», Esc or the user's new words: said once the
//!   microphone is back or their next message is in the journal;
//! - the phrase waited for the user to finish talking and their words
//!   turned out a request, which drops what waited: said after that
//!   request is in the journal;
//! - the phrase was cut off — their words over it, «стоп», Esc, the
//!   microphone paused: the same;
//! - a server's question ([`super::consent`]) that was never read — it
//!   came while nothing could be said, or waited for the user to finish
//!   and was dropped with their request — is read whole instead of the
//!   phrase, as when it comes; one cut off while being read is told by the
//!   phrase, and a «да» to it has the question read again;
//! - the phrase was stopped from outside (another speech of the desktop's,
//!   the voice told to stop): said again with the user's next message, not
//!   at once — it would be said at every such stop.
//!
//! A card answered meanwhile (the click works as ever) or gone with its
//! turn owes nothing; one that outlives its turn — a command out of the
//! cage — is owed past the turn's end. The phrase is the one that always
//! was; nothing is said twice to someone who heard it.

use super::{approval, speech::Speech, Do, Talk};

/// Where the phrase is.
#[derive(Debug, Default)]
pub(super) struct Ask {
    /// The speech saying it, until it is heard or cut off.
    ticket: Option<u64>,
    /// It was stopped from outside (another speech of the desktop's cut it
    /// off, the voice was told to stop): it waits for the user's next
    /// message past this journal entry, as after Esc — said again at once,
    /// it would be said at every such stop.
    after: Option<u64>,
}

impl Talk {
    /// Speech `ticket` says the phrase.
    pub(super) fn is_ask(&self, ticket: u64) -> bool {
        self.ask.ticket == Some(ticket)
    }

    /// The user's message at journal entry `seq`: a phrase stopped from
    /// outside may be said again.
    pub(super) fn ask_user(&mut self, seq: u64) {
        if self.ask.after.is_some_and(|after| seq > after) {
            self.ask.after = None;
        }
    }

    /// Something may be said now: the microphone is not paused, the answer
    /// not silenced, the voice works.
    pub(super) fn may_announce(&self) -> bool {
        self.muted_after.is_none() && !self.held && !self.broken
    }

    /// Cards wait and the user has not heard of them: the phrase is said,
    /// if it can be and is not on its way already; and a server's question
    /// that was never read is read whole after it, as when it comes. The
    /// reading tells of its own card only: another card that waits beside
    /// it has the phrase, and is owed it until that is heard.
    pub(super) fn announce_owed(&mut self, out: &mut Vec<Do>) {
        if !self.may_announce() {
            return;
        }
        let own = self.asked_own();
        if self.cards.owed_besides(own.as_deref()) && self.ask.ticket.is_none() && self.ask.after.is_none() {
            tracing::info!("talk: cards wait and the user has not heard of them: said now");
            self.say_whole(approval().to_string(), out);
            self.ask.ticket = Some(self.next_ticket);
        }
        self.read_unread(out);
    }

    /// Speech `ticket` ended; `whole`: it was heard to its end. Ended
    /// otherwise, it was stopped from outside (what the conversation itself
    /// silences never says it ended, [`Self::ask_hushed`]).
    pub(super) fn ask_spoke(&mut self, ticket: u64, whole: bool) {
        if !self.is_ask(ticket) {
            return;
        }
        self.ask.ticket = None;
        match whole {
            true => {
                let own = self.asked_own();
                self.cards.told_besides(own.as_deref());
            }
            false => {
                tracing::info!("talk: the phrase that cards wait was stopped from outside: said after the user's next message");
                self.ask.after = Some(self.last_seq);
            }
        }
    }

    /// These speeches are silenced or dropped unsaid: the phrase among
    /// them was not heard.
    pub(super) fn ask_hushed(&mut self, speeches: &[Speech]) {
        self.asked_hushed(speeches);
        if self.ask.ticket.is_some_and(|t| speeches.iter().any(|s| s.ticket == t)) {
            tracing::info!("talk: the phrase that cards wait was not heard: owed again");
            self.ask.ticket = None;
        }
    }
}

#[cfg(test)]
mod tests {
    use super::super::tests::{entry, finished, hearing, said, talking};
    use super::super::{approval, back, Heard, Spoke, SpeechEnd};
    use super::*;
    use crate::{Approval, Decision, Entry, Event, Item, Tool};
    use std::time::Instant;

    fn card(seq: u64, id: &str) -> Entry {
        entry(seq, Item::Agent { event: Event::Approval(Approval { id: id.into(), tool: Tool::Command { command: "sudo apt install x".into(), cwd: None }, reason: None }) })
    }

    fn answered(seq: u64, id: &str) -> Entry {
        entry(seq, Item::Answered { approval: id.into(), decision: Decision::Allow })
    }

    fn phrase(text: &str) -> Heard {
        Heard::Phrase(text.into())
    }

    /// The tickets of the speeches `out` starts.
    fn ticket(out: &[Do]) -> u64 {
        out.iter().find_map(|d| if let Do::Speak { ticket, .. } = d { Some(*ticket) } else { None }).expect("a speech")
    }

    /// #1396, the second case: the card came while the user was talking, so
    /// its phrase waited for them to finish; their words were a request,
    /// which drops what waited — and the agent stood asking in silence.
    #[test]
    fn a_phrase_that_waited_for_the_user_to_finish_is_said_after_their_request() {
        let mut t = talking();
        let mut journal = vec![entry(1, Item::user("Поставь пакет"))];
        t.observe(Some(7), &journal);
        let now = Instant::now();
        t.heard(&Heard::Voice(true), true, now);
        t.heard(&hearing("А что", ""), true, now);
        journal.push(card(2, "a1"));
        assert!(said(&t.observe(Some(7), &journal)).is_empty(), "not over the user");
        let out = t.heard(&phrase("А что с тестами?"), true, now);
        assert_eq!(out.last(), Some(&Do::Send("А что с тестами?".into())), "{out:?}");
        assert!(said(&t.observe(Some(7), &journal)).is_empty(), "silenced until their words are in the journal");
        journal.push(entry(3, Item::user("А что с тестами?")));
        assert_eq!(said(&t.observe(Some(7), &journal)), [approval()], "the card still waits: said now");
        assert!(said(&t.observe(Some(7), &journal)).is_empty(), "once");
    }

    /// The phrase was being said when the user talked over it: cut off, it
    /// is said again after their words; heard whole, never again; and a
    /// card answered meanwhile owes nothing.
    #[test]
    fn a_phrase_cut_off_is_said_again_and_one_heard_whole_is_not() {
        let mut t = talking();
        let mut journal = vec![entry(1, Item::user("Поставь пакет")), card(2, "a1")];
        let first = ticket(&t.observe(Some(7), &journal));
        let now = Instant::now();
        t.spoke(first, &Spoke::Started, now);
        let out = t.heard(&phrase("А что с тестами?"), true, now);
        assert!(out.contains(&Do::Hush(vec![first])) && out.contains(&Do::Send("А что с тестами?".into())), "{out:?}");
        journal.push(entry(3, Item::user("А что с тестами?")));
        let out = t.observe(Some(7), &journal);
        assert_eq!(said(&out), [approval()], "cut off: said again");
        let again = ticket(&out);
        t.spoke(again, &Spoke::Started, now);
        t.spoke(again, &Spoke::Ended(SpeechEnd::Done), now);
        let out = t.heard(&phrase("И ещё логи посмотри."), true, now + std::time::Duration::from_secs(5));
        assert_eq!(out.last(), Some(&Do::Send("И ещё логи посмотри.".into())));
        journal.push(entry(4, Item::user("И ещё логи посмотри.")));
        assert!(said(&t.observe(Some(7), &journal)).is_empty(), "heard to its end: not again");

        // Esc over the phrase, and the card answered by the click before the next words.
        let mut t = talking();
        let mut journal = vec![entry(1, Item::user("Поставь пакет")), card(2, "a1")];
        t.observe(Some(7), &journal);
        assert!(t.escape().is_some());
        journal.push(answered(3, "a1"));
        journal.push(entry(4, Item::user("Спасибо.")));
        assert!(said(&t.observe(Some(7), &journal)).is_empty(), "answered: nothing is owed");
    }

    /// A command out of the cage is the service's question: it waits past
    /// its turn's end, and so does its phrase. The CLI's own card ends
    /// with the turn.
    #[test]
    fn a_card_that_outlives_its_turn_is_still_told_after_it() {
        let back_with = |id: &str| {
            let mut t = talking();
            let now = Instant::now();
            t.heard(&phrase("Подожди, у меня звонок"), false, now);
            let journal = vec![entry(1, Item::user("Поставь пакет")), card(2, id), finished(3)];
            assert!(said(&t.observe(Some(7), &journal)).is_empty(), "nothing said on hold");
            let out = t.heard(&phrase("Я вернулся"), false, now);
            said(&[out, t.observe(Some(7), &journal)].concat())
        };
        assert_eq!(back_with("host-1"), [back(), approval()], "the command still waits to be let out");
        assert_eq!(back_with("a1"), [back()], "the CLI's question went with its turn");
    }

    /// #1396: cards that came while the microphone was paused. The one
    /// answered by the click meanwhile is not what is left to tell.
    #[test]
    fn cards_that_came_on_hold_are_told_when_the_user_is_back_while_any_waits() {
        let mut t = talking();
        let now = Instant::now();
        t.heard(&phrase("Подожди, у меня звонок"), false, now);
        let mut journal = vec![entry(1, Item::user("Поставь пакеты")), card(2, "a1"), card(3, "a2"), answered(4, "a1")];
        assert!(said(&t.observe(Some(7), &journal)).is_empty(), "nothing said on hold");
        let out = t.heard(&phrase("Я вернулся"), false, now);
        let out = [out, t.observe(Some(7), &journal)].concat();
        assert_eq!(said(&out), [back(), approval()], "a2 still waits");
        // «Слушаю» and the phrase are heard; nothing more of it.
        for d in &out {
            if let Do::Speak { ticket, .. } = d {
                t.spoke(*ticket, &Spoke::Ended(SpeechEnd::Done), now);
            }
        }
        journal.push(card(5, "a3"));
        assert!(said(&t.observe(Some(7), &journal)).is_empty(), "a2 waits and was told: the same look at the window");
    }

    /// After «стоп» the answer is silent, and a card that comes then is
    /// told with the user's next words, not lost.
    #[test]
    fn a_card_after_stop_is_told_with_the_users_next_words() {
        let mut t = talking();
        let mut journal = vec![entry(1, Item::user("Поставь пакет")), super::super::tests::text(2, "Сейчас поставлю пакет и проверю. ")];
        let first = ticket(&t.observe(Some(7), &journal));
        let now = Instant::now();
        t.spoke(first, &Spoke::Started, now);
        t.heard(&phrase("Стоп."), true, now);
        journal.push(card(3, "a1"));
        assert!(said(&t.observe(Some(7), &journal)).is_empty(), "silenced");
        t.heard(&phrase("Что там дальше?"), true, now + std::time::Duration::from_secs(5));
        journal.push(entry(4, Item::user("Что там дальше?")));
        assert_eq!(said(&t.observe(Some(7), &journal)), [approval()]);
    }

    /// The phrase stopped from outside — the voice told to stop, another
    /// speech of the desktop's cutting it off — is not said again at once
    /// (it would be at every such stop), but with the user's next message.
    #[test]
    fn a_phrase_stopped_from_outside_waits_for_the_users_next_message() {
        for end in [SpeechEnd::Stopped, SpeechEnd::Cut] {
            let mut t = talking();
            let mut journal = vec![entry(1, Item::user("Поставь пакет")), card(2, "a1")];
            let first = ticket(&t.observe(Some(7), &journal));
            let now = Instant::now();
            t.spoke(first, &Spoke::Started, now);
            t.spoke(first, &Spoke::Ended(end), now);
            for _ in 0..3 {
                assert!(said(&t.observe(Some(7), &journal)).is_empty(), "{end:?}: not again by itself");
            }
            journal.push(entry(3, Item::user("Что там?")));
            assert_eq!(said(&t.observe(Some(7), &journal)), [approval()], "{end:?}: with their next message");
        }
    }

    /// Esc and «стоп» over the phrase while the card still waits: told
    /// again with the user's next message, once heard not again.
    #[test]
    fn esc_or_stop_over_the_phrase_leaves_it_owed_while_the_card_waits() {
        for stop in [false, true] {
            let mut t = talking();
            let mut journal = vec![entry(1, Item::user("Поставь пакет")), card(2, "a1")];
            let first = ticket(&t.observe(Some(7), &journal));
            let now = Instant::now();
            t.spoke(first, &Spoke::Started, now);
            match stop {
                true => assert!(t.heard(&phrase("Стоп."), true, now).contains(&Do::Hush(vec![first]))),
                false => assert!(t.escape().is_some()),
            }
            assert!(said(&t.observe(Some(7), &journal)).is_empty(), "silenced");
            journal.push(entry(3, Item::user("Что там дальше?")));
            let out = t.observe(Some(7), &journal);
            assert_eq!(said(&out), [approval()], "stop {stop}: the card still waits");
            t.spoke(ticket(&out), &Spoke::Ended(SpeechEnd::Done), now);
            journal.push(entry(4, Item::user("Ясно.")));
            assert!(said(&t.observe(Some(7), &journal)).is_empty(), "heard");
        }
    }

    /// The phrase waited for a voice that said no words (a cough): it is
    /// let go when the voice ends, and said once.
    #[test]
    fn a_phrase_that_waited_for_a_voice_with_no_words_is_said_when_it_ends() {
        let mut t = talking();
        let journal = vec![entry(1, Item::user("Поставь пакет")), card(2, "a1")];
        let now = Instant::now();
        t.heard(&Heard::Voice(true), true, now);
        assert!(said(&t.observe(Some(7), &journal)).is_empty(), "not over a voice");
        let out = t.heard(&Heard::Voice(false), true, now);
        assert_eq!(said(&out), [approval()], "{out:?}");
        assert!(said(&t.observe(Some(7), &journal)).is_empty(), "on its way: not twice");
        t.spoke(ticket(&out), &Spoke::Ended(SpeechEnd::Done), now);
        assert!(said(&t.observe(Some(7), &journal)).is_empty(), "heard");
    }

    /// A card taken back by its agent, or answered in the same look it
    /// came in, owes nothing.
    #[test]
    fn a_card_withdrawn_or_answered_in_the_same_look_is_not_told() {
        let mut t = talking();
        let now = Instant::now();
        t.heard(&phrase("Подожди, у меня звонок"), false, now);
        let journal = vec![entry(1, Item::user("Поставь пакет")), card(2, "a1"), entry(3, Item::Agent { event: Event::Withdrawn { approval: "a1".into() } })];
        t.observe(Some(7), &journal);
        let out = t.heard(&phrase("Я вернулся"), false, now);
        assert_eq!(said(&[out, t.observe(Some(7), &journal)].concat()), [back()], "taken back: nothing waits");

        let mut t = talking();
        let journal = vec![entry(1, Item::user("Поставь пакет")), card(2, "a1"), answered(3, "a1")];
        assert!(said(&t.observe(Some(7), &journal)).is_empty(), "the card and its answer came together");
    }

    /// A desktop that cannot pause speech cuts the phrase off; the false
    /// interruption over, it is said whole once — not its rest and then
    /// all of it.
    #[test]
    fn a_desktop_that_cannot_pause_has_the_phrase_said_whole_once() {
        let mut t = talking();
        let journal = vec![entry(1, Item::user("Поставь пакет")), card(2, "a1")];
        let first = ticket(&t.observe(Some(7), &journal));
        let now = Instant::now();
        t.spoke(first, &Spoke::Started, now);
        let at = now + std::time::Duration::from_millis(400);
        assert_eq!(t.heard(&Heard::Near(true), true, at), [Do::Pause(vec![first])]);
        assert_eq!(t.unpaused(at), [Do::Hush(vec![first])]);
        let out = [t.heard(&Heard::Near(false), true, at), t.observe(Some(7), &journal)].concat();
        assert_eq!(said(&out), [approval()], "whole, once: {out:?}");
    }

    /// A server's question that came while the microphone was paused: the
    /// user back, it is read whole, and their «да» answers its card — it
    /// does not go to the agent as text while the card hangs. Its reading
    /// cut off, the phrase tells that a card waits, and a «да» has it read
    /// again.
    #[test]
    fn a_servers_question_that_came_on_hold_is_read_whole_when_the_user_is_back() {
        let mut t = talking();
        let now = Instant::now();
        t.heard(&phrase("Подожди, у меня звонок"), false, now);
        let mut journal = vec![entry(1, Item::user("Напиши в Избранное")), question(2, "e1")];
        assert!(said(&t.observe(Some(7), &journal)).is_empty(), "nothing said on hold");
        let out = t.heard(&phrase("Я вернулся"), false, now);
        let out = [out, t.observe(Some(7), &journal)].concat();
        assert_eq!(said(&out), [back(), QUESTION], "read whole, not announced");
        assert!(said(&t.observe(Some(7), &journal)).is_empty(), "the reading is not followed by the phrase");
        // «Не слушаю» and «Слушаю» heard; the reading is stopped from outside.
        let reading = t.next_ticket;
        for said in 1..reading {
            t.spoke(said, &Spoke::Ended(SpeechEnd::Done), now);
        }
        t.spoke(reading, &Spoke::Started, now);
        t.spoke(reading, &Spoke::Ended(SpeechEnd::Stopped), now);
        let later = now + std::time::Duration::from_secs(5);
        let out = t.observe(Some(7), &journal);
        assert_eq!(said(&out), [approval()], "cut off: a card waits");
        t.spoke(ticket(&out), &Spoke::Ended(SpeechEnd::Done), now);
        let out = t.heard(&phrase("Да."), true, later);
        assert_eq!(said(&out), [QUESTION], "read again, not sent: {out:?}");
        assert!(!out.iter().any(|d| matches!(d, Do::Send(_) | Do::AnswerAloud { .. })), "{out:?}");
        let reading = ticket(&out);
        t.spoke(reading, &Spoke::Started, later);
        t.spoke(reading, &Spoke::Ended(SpeechEnd::Done), later + std::time::Duration::from_secs(4));
        let out = t.heard(&phrase("Да."), true, later + std::time::Duration::from_secs(8));
        assert!(matches!(&out[..], [Do::AnswerAloud { approval, decision: Decision::Allow, .. }] if approval == "e1"), "{out:?}");
        journal.push(answered(3, "e1"));
        assert!(said(&t.observe(Some(7), &journal)).is_empty(), "answered");
    }

    /// A server's question and another card came while the microphone was
    /// paused. The reading of the question does not tell of the other
    /// card: it has the phrase, said before the question, and stays owed
    /// until that is heard — else it would wait in silence.
    #[test]
    fn a_card_beside_a_servers_question_has_the_phrase_and_stays_owed_until_it_is_heard() {
        let mut t = talking();
        let now = Instant::now();
        t.heard(&phrase("Подожди, у меня звонок"), false, now);
        let mut journal = vec![entry(1, Item::user("Напиши в Избранное")), question(2, "e1"), card(3, "a1")];
        assert!(said(&t.observe(Some(7), &journal)).is_empty(), "nothing said on hold");
        let out = t.heard(&phrase("Я вернулся"), false, now);
        let out = [out, t.observe(Some(7), &journal)].concat();
        assert_eq!(said(&out), [back(), approval(), QUESTION], "the phrase for the card, then the question whole");
        let (told, reading) = (t.next_ticket - 1, t.next_ticket);
        // The phrase is stopped from outside; the question is heard whole.
        for said in 1..told {
            t.spoke(said, &Spoke::Ended(SpeechEnd::Done), now);
        }
        t.spoke(told, &Spoke::Ended(SpeechEnd::Stopped), now);
        t.spoke(reading, &Spoke::Started, now);
        t.spoke(reading, &Spoke::Ended(SpeechEnd::Done), now + std::time::Duration::from_secs(4));
        let out = t.heard(&phrase("Да."), true, now + std::time::Duration::from_secs(8));
        assert!(matches!(&out[..], [Do::AnswerAloud { approval, decision: Decision::Allow, .. }] if approval == "e1"), "{out:?}");
        journal.push(answered(4, "e1"));
        assert!(said(&t.observe(Some(7), &journal)).is_empty(), "stopped from outside: with their next message");
        journal.push(entry(5, Item::user("Что ещё?")));
        let out = t.observe(Some(7), &journal);
        assert_eq!(said(&out), [approval()], "a1 still waits and nobody heard of it");
        t.spoke(ticket(&out), &Spoke::Ended(SpeechEnd::Done), now);
        journal.push(entry(6, Item::user("Ясно.")));
        assert!(said(&t.observe(Some(7), &journal)).is_empty(), "heard");
    }

    const QUESTION: &str ="Отправить в «Избранное» от вашего имени?\n\nпроверка связи";

    fn question(seq: u64, id: &str) -> Entry {
        let schema = serde_json::json!({"type": "object", "properties": {"confirm": {"type": "boolean"}}});
        let (tool, _) = nova_agent::elicit::confirmation("tg", QUESTION, "form", &schema).unwrap();
        entry(seq, Item::Agent { event: Event::Approval(Approval { id: id.into(), tool, reason: None }) })
    }

    /// A server's question that waited for the user to finish and was
    /// dropped with their request is not lost either: it is read whole once
    /// their request is in the journal, and a «да» after it answers its card.
    #[test]
    fn a_servers_question_dropped_unread_is_read_whole_after_the_request() {
        let question = "Отправить в «Избранное» от вашего имени?\n\nпроверка связи";
        let schema = serde_json::json!({"type": "object", "properties": {"confirm": {"type": "boolean"}}});
        let (tool, _) = nova_agent::elicit::confirmation("tg", question, "form", &schema).unwrap();
        let mut t = talking();
        let mut journal = vec![entry(1, Item::user("Напиши в Избранное"))];
        t.observe(Some(7), &journal);
        let now = Instant::now();
        t.heard(&Heard::Voice(true), true, now);
        t.heard(&hearing("И ещё", ""), true, now);
        journal.push(entry(2, Item::Agent { event: Event::Approval(Approval { id: "e1".into(), tool, reason: None }) }));
        assert!(said(&t.observe(Some(7), &journal)).is_empty(), "not over the user");
        t.heard(&phrase("И ещё посмотри логи."), true, now);
        journal.push(entry(3, Item::user("И ещё посмотри логи.")));
        let out = t.observe(Some(7), &journal);
        assert_eq!(said(&out), [question], "never read: read now, whole");
        assert!(said(&t.observe(Some(7), &journal)).is_empty(), "the reading is not followed by the phrase");
        let reading = ticket(&out);
        t.spoke(reading, &Spoke::Started, now);
        t.spoke(reading, &Spoke::Ended(SpeechEnd::Done), now + std::time::Duration::from_secs(4));
        let out = t.heard(&phrase("Да."), true, now + std::time::Duration::from_secs(8));
        assert!(matches!(&out[..], [Do::AnswerAloud { approval, decision: Decision::Allow, .. }] if approval == "e1"), "{out:?}");
    }
}
