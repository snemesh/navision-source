// SPDX-License-Identifier: FSL-1.1-ALv2
// Copyright (c) 2026 Sergey Nemesh <snemesh@gmail.com>
//! A server's question answered aloud. `tg` asks before it sends from the
//! person's account («Отправить в «Семья» от вашего имени? …», an MCP
//! server's own yes or no, [`nova_agent::elicit`]); in a voice talk the
//! card alone made them reach for the mouse after they had already said
//! «да, отправляй» to the agent — and that «да» was the agent's to hear,
//! not the server's (2026-11-14). Now the conversation reads the card
//! aloud itself — the server's words whole, chat and exact text, not the
//! agent's retelling — and the user's next phrase answers that card:
//!
//! - a plain yes ([`nova_agent::consent`]) allows it, only when the
//!   question was heard to its end (never one cut off, hushed, or not
//!   begun), the phrase began after that end — a «да» begun over the
//!   question's last words, too short to stop it, was said to something
//!   still being read — and no longer than [`WINDOW`] ago; a yes that
//!   comes otherwise has the question read again, and counts after that;
//! - a no refuses it whenever it is said, and the rest of the phrase
//!   («нет, поменяй начало») goes to the agent as the request it is;
//! - anything else answers nothing: right after the question the
//!   conversation says it did not take that for an answer; later, or
//!   after a question cut off, the words go to the agent as ever. The
//!   card waits — for a clearer word or a click, which works as it
//!   always did;
//! - «стоп» while it waits refuses it, and the microphone paused
//!   meanwhile has it read again before a yes counts.
//!
//! A «да» over the reading is a «угу» and never arrives here
//! ([`super::judge`]). One question at a time is asked so: cards that
//! come while another waits are «посмотрите в окне», as before. The card
//! answered (by the click too), its turn over or the session changed, and
//! nothing of it is left to answer: a later «да» is the agent's again.
//! Every answer names its card by id and journal entry, the service takes
//! it once, only from the user's window, and reads the words itself
//! (`nova-agentd`, `hub/voiced`).

use super::{Do, Talk};
use nova_agent::consent::{said, Said};
use nova_agent::Decision;
use std::time::{Duration, Instant};

/// How long after the question was heard a yes still answers it. The
/// words must be about what was just read: a «да» a minute later is
/// more likely said to something else (the agent, someone in the room).
/// Nothing runs out by it and nothing is cut: a yes after it has the
/// question read again, and the card itself waits as long as its turn.
pub(super) const WINDOW: Duration = Duration::from_secs(60);

/// The question read aloud and still waiting.
#[derive(Debug, Clone, PartialEq)]
pub(super) struct Asked {
    /// The card: its approval and its entry in the journal.
    approval: String,
    seq: u64,
    /// What the server asks, as the card shows it.
    question: String,
    heard: Heard,
    /// A card of a dispatcher's task, not of the talked-to session's own
    /// journal ([`super::task_asked`]).
    pub(super) task: Option<super::task_asked::Task>,
}

/// How much of the question the user has heard.
#[derive(Debug, Clone, Copy, PartialEq)]
enum Heard {
    /// Its speech is queued or playing.
    Reading(u64),
    /// Its speech was cut off or hushed.
    Cut,
    /// Never given to the voice — it came while nothing could be said, or
    /// waited for the user to finish and was dropped with their request:
    /// read whole once it can be ([`Talk::read_unread`]).
    Unread,
    /// To its end, then.
    Whole(Instant),
}

impl Asked {
    /// A task's card of `task` and `approval`, asking `question` aloud;
    /// unread yet.
    pub(super) fn task(task: super::task_asked::Task, approval: &str, question: &str) -> Self {
        Asked { approval: approval.into(), seq: 0, question: question.into(), heard: Heard::Unread, task: Some(task) }
    }

    pub(super) fn approval(&self) -> &str {
        &self.approval
    }

    /// The answer `decision` said in `heard`, to this card's own session.
    fn answer(&self, decision: Decision, heard: &str) -> Do {
        match &self.task {
            Some(t) => Do::AnswerTask { task: t.id, approval: self.approval.clone(), decision, heard: heard.into() },
            None => Do::AnswerAloud { approval: self.approval.clone(), seq: self.seq, decision, heard: heard.into() },
        }
    }

    /// What `phrase` is to this card: a question with options takes only
    /// an option's label for its yes ([`nova_agent::consent::option`]).
    fn said(&self, phrase: &str) -> Said {
        let Some(options) = self.task.as_ref().map(|t| &t.options).filter(|o| !o.is_empty()) else { return said(phrase) };
        match (nova_agent::consent::option(phrase, options), said(phrase)) {
            (Some(_), _) => Said::Yes,
            (None, Said::No { only }) => Said::No { only },
            (None, _) => Said::Neither,
        }
    }
}

impl Talk {
    /// The card of `approval` at entry `seq` asks `question`: it is kept
    /// unread, and read whole at the end of the look, if it still waits
    /// then and something may be said, else once it can be
    /// ([`Self::read_unread`]) — announced as «Нужно ваше разрешение», the
    /// «да» to it went to the agent and the card waited for a click (review
    /// 14.11). Another question already asked so: this one is the window's.
    pub(super) fn ask_unread(&mut self, approval: &str, seq: u64, question: &str) {
        if self.asked.is_none() {
            tracing::info!(approval, seq, "talk: a server's question came: read once the look is weighed and it can be");
            self.asked = Some(Asked { approval: approval.into(), seq, question: question.into(), heard: Heard::Unread, task: None });
        }
    }

    /// The question kept unread is read now; false: none is.
    pub(super) fn read_unread(&mut self, out: &mut Vec<Do>) -> bool {
        let Some(question) = self.asked.as_ref().filter(|a| a.heard == Heard::Unread).map(|a| a.question.clone()) else { return false };
        tracing::info!("talk: a server's question is read aloud");
        let heard = self.read_question(&question, out);
        if let Some(a) = self.asked.as_mut() {
            a.heard = heard;
        }
        true
    }

    /// These speeches are silenced or dropped: a reading among them that
    /// was never given to the voice (it waited for the user to finish)
    /// leaves its question unread.
    pub(super) fn asked_hushed(&mut self, speeches: &[super::speech::Speech]) {
        if let Some(a) = self.asked.as_mut() {
            if speeches.iter().any(|s| s.withheld && a.heard == Heard::Reading(s.ticket)) {
                a.heard = Heard::Unread;
            }
        }
    }

    fn read_question(&mut self, question: &str, out: &mut Vec<Do>) -> Heard {
        self.next_ticket += 1;
        let ticket = self.next_ticket;
        self.open_speech(ticket, question.to_string(), false, out);
        Heard::Reading(ticket)
    }

    /// Speech `ticket` ended; `whole`: it was heard to its end.
    pub(super) fn asked_spoke(&mut self, ticket: u64, whole: bool, now: Instant) {
        if let Some(asked) = self.asked.as_mut().filter(|a| a.heard == Heard::Reading(ticket)) {
            asked.heard = if whole { Heard::Whole(now) } else { Heard::Cut };
            if whole {
                self.onset.question_whole();
            }
            tracing::info!(approval = %asked.approval, whole, "talk: the question was read");
            // Heard whole, its card needs no «Нужно ваше разрешение»; cut off, it is owed one ([`super::asks`]).
            if whole {
                let approval = asked.approval.clone();
                // A task's question read whole: words that name the task answer it (#605, [`super::addressed`]).
                if let Some(task) = asked.task.as_ref().map(|t| t.id) {
                    self.voiced.presented(task, &approval);
                }
                self.cards.told_one(&approval);
            }
        }
    }

    /// The card whose question is being read, queued or kept to be read
    /// ([`Self::read_unread`]): its reading tells of it, and of no other card.
    pub(super) fn asked_own(&self) -> Option<String> {
        let asked = self.asked.as_ref()?;
        let own = match asked.heard {
            Heard::Reading(t) => self.speeches.iter().any(|s| s.ticket == t),
            Heard::Unread => true,
            Heard::Cut | Heard::Whole(_) => false,
        };
        own.then(|| asked.approval.clone())
    }

    /// Journal entry `seq` says the card of `approval` was answered (aloud,
    /// or by the click). The journal is read again and again: an answer
    /// before the card is an older card's of the same id.
    pub(super) fn asked_answered(&mut self, approval: &str, seq: u64) {
        if self.asked.as_ref().is_some_and(|a| a.task.is_none() && a.approval == approval && seq > a.seq) {
            self.asked = None;
        }
    }

    /// Journal entry `seq` ends the turn or the agent: the questions before it wait no more.
    pub(super) fn asked_ended(&mut self, seq: u64) {
        // A task's card waits by its task's turn, not the talked-to session's.
        if self.asked.as_ref().is_some_and(|a| a.task.is_none() && seq > a.seq) {
            self.asked = None;
        }
    }

    /// Talk is over, or the journal starts anew: nothing read before is answered.
    pub(super) fn asked_over(&mut self) {
        self.asked = None;
        self.voiced.over();
        // A task's card waiting still is read again in the next talk.
        self.task_given.clear();
    }

    /// The microphone was paused, the user away from the conversation:
    /// what was read before is read again before a yes counts.
    pub(super) fn asked_unheard(&mut self) {
        if let Some(asked) = self.asked.as_mut().filter(|a| a.heard != Heard::Unread) {
            asked.heard = Heard::Cut;
        }
    }

    /// «Стоп» said while a question waits refuses it: the refusal to send.
    pub(super) fn asked_stopped(&mut self, phrase: &str) -> Vec<Do> {
        let Some(asked) = self.asked.take() else { return Vec::new() };
        tracing::info!(approval = %asked.approval, %phrase, "talk: a stop word refuses the question read");
        vec![asked.answer(Decision::Deny, phrase)]
    }

    /// A phrase of the user's that would go to the agent: it answers the
    /// question read to them, when one waits. `over_question`: it began
    /// before that question was heard whole ([`super::onset`]).
    pub(super) fn answer_or_request(&mut self, phrase: String, over_question: bool, now: Instant) -> Vec<Do> {
        // «Ответь “да” задаче 594»: the answer to a task by its name ([`super::addressed`]).
        if let Some(out) = self.addressed(&phrase, over_question, now) {
            return out;
        }
        let Some(asked) = self.asked.clone() else { return self.request(phrase, now) };
        // A reading hushed (by this phrase, Esc, «стоп») never says it ended.
        let heard = match asked.heard {
            Heard::Reading(ticket) if !self.speeches.iter().any(|s| s.ticket == ticket) => Heard::Cut,
            heard => heard,
        };
        // Heard whole, lately, and the phrase begun after it: words begun over the reading were
        // not said to the whole question. Begun after is the order of events, never the clock:
        // a voice's words come late, a batch of events shares one instant ([`super::onset`]).
        let fresh = !over_question && matches!(heard, Heard::Whole(at) if now.saturating_duration_since(at) <= WINDOW);
        let answer = |decision| asked.answer(decision, &phrase);
        match asked.said(&phrase) {
            Said::Yes if fresh => {
                tracing::info!(approval = %asked.approval, %phrase, "talk: a yes to the question read");
                self.asked = None;
                vec![answer(Decision::Allow)]
            }
            // The voice is gone: nothing can be read again, the card is the window's.
            Said::Yes if self.broken => {
                self.asked = None;
                self.request(phrase, now)
            }
            // Not heard whole, or long ago: the yes is not known to be to these words.
            Said::Yes => {
                tracing::info!(approval = %asked.approval, ?heard, "talk: a yes to a question not just heard whole: it is read again");
                let mut out = self.hush_told(now);
                let heard = self.read_question(&asked.question, &mut out);
                if let Some(a) = self.asked.as_mut() {
                    a.heard = heard;
                }
                out
            }
            Said::No { only } => {
                tracing::info!(approval = %asked.approval, %phrase, only, "talk: a no to the question read");
                self.asked = None;
                let mut out = vec![answer(Decision::Deny)];
                match only {
                    true => out.extend(self.hush_told(now)),
                    false => out.extend(self.request(phrase.clone(), now)),
                }
                out
            }
            // Right after the whole question, words that are no answer: said so, once the
            // window is over they are the agent's again. The window is not renewed: it is
            // counted from the question, whatever was said since.
            Said::Neither if fresh => {
                tracing::info!(approval = %asked.approval, %phrase, "talk: not an answer to the question read");
                let mut out = self.hush_told(now);
                self.say_whole(crate::words::talk::answer_unclear().to_string(), &mut out);
                out
            }
            // The question cut off, or long ago: the conversation goes on, the card waits
            // for a click — or for a «да», which has it read again.
            Said::Neither => self.request(phrase, now),
        }
    }

    /// What is said now is silenced for the question: what of the answer
    /// the user has not heard the agent is told ([`super::unheard`]), and
    /// its last sentence, told so, is not said later either.
    pub(super) fn hush_told(&mut self, now: Instant) -> Vec<Do> {
        let mut out = self.unheard(now);
        if !out.is_empty() {
            self.chunker = Default::default();
        }
        out.extend(self.hush_all(now));
        out
    }
}

#[cfg(test)]
mod tests {
    use super::super::{Heard as Mic, Spoke, SpeechEnd};
    use super::*;
    use crate::{Approval, Entry, Event, Item};
    use nova_agent::elicit;
    use serde_json::json;

    const QUESTION: &str = "Отправить в «Избранное» от вашего имени?\n\nпроверка связи";

    /// A talk with session 7 and its journal.
    struct Scene {
        talk: Talk,
        log: Vec<Entry>,
        at: Instant,
    }

    impl Scene {
        fn new() -> Self {
            let mut talk = Talk::default();
            talk.toggle(0);
            Scene { talk, log: Vec::new(), at: Instant::now() }
        }

        fn push(&mut self, item: Item) -> Vec<Do> {
            let seq = self.log.len() as u64 + 1;
            self.log.push(Entry { seq, at: 1, item });
            self.talk.observe(Some(7), &self.log)
        }

        /// The server's card comes; the ticket of its reading.
        fn card(&mut self, id: &str, question: &str) -> Vec<Do> {
            let schema = json!({"type": "object", "properties": {"confirm": {"type": "boolean"}}});
            let (tool, _) = elicit::confirmation("tg", question, "form", &schema).unwrap();
            self.push(Item::Agent { event: Event::Approval(Approval { id: id.into(), tool, reason: None }) })
        }

        fn later(&mut self, secs: u64) {
            self.at += Duration::from_secs(secs);
        }

        fn says(&mut self, phrase: &str) -> Vec<Do> {
            self.talk.heard(&Mic::Phrase(phrase.into()), true, self.at)
        }

        /// The speech of `ticket` is heard to its end.
        fn heard_whole(&mut self, ticket: u64) {
            self.talk.spoke(ticket, &Spoke::Started, self.at);
            self.later(5);
            self.talk.spoke(ticket, &Spoke::Ended(SpeechEnd::Done), self.at);
            // Past the speakers' echo.
            self.later(3);
        }
    }

    fn reading(out: &[Do]) -> u64 {
        match out {
            [.., Do::Speak { ticket, text, more: false }] if text == QUESTION => *ticket,
            other => panic!("the question is not read: {other:?}"),
        }
    }

    fn allowed(out: &[Do], approval: &str, seq: u64, heard: &str) -> bool {
        out == [Do::AnswerAloud { approval: approval.into(), seq, decision: Decision::Allow, heard: heard.into() }]
    }

    #[test]
    fn a_yes_after_the_whole_question_allows_that_card_once() {
        let mut s = Scene::new();
        s.push(Item::User { relayed: false, aloud: None, delivery: None,
            text: "напиши в Избранное".into(), attachments: Vec::new(), source: None, aside: None, reaction: None });
        let ticket = reading(&s.card("e1", QUESTION));
        s.heard_whole(ticket);
        let out = s.says("Да, отправляй.");
        assert!(allowed(&out, "e1", 2, "Да, отправляй."), "{out:?}");
        // Said again, it is the agent's to hear: nothing is left to answer.
        assert_eq!(s.says("Да, отправляй.").last(), Some(&Do::Send("Да, отправляй.".into())));
    }

    /// Review 14.11: no voice of the user's own was heard over the reading
    /// (no canceller, a quiet «да»); their «Да.» began on its last words,
    /// too short to stop it, and ended after it: it allowed the sending.
    #[test]
    fn a_yes_begun_over_the_reading_reads_it_again() {
        let mut s = Scene::new();
        let ticket = reading(&s.card("e1", QUESTION));
        s.talk.spoke(ticket, &Spoke::Started, s.at);
        s.later(5);
        assert!(s.talk.heard(&Mic::Voice(true), true, s.at).is_empty());
        s.at += Duration::from_millis(500);
        s.talk.spoke(ticket, &Spoke::Ended(SpeechEnd::Done), s.at);
        s.at += Duration::from_millis(500);
        let out = s.says("Да.");
        assert!(!out.iter().any(|d| matches!(d, Do::AnswerAloud { .. } | Do::Send(_))), "begun over the question: {out:?}");
        let again = reading(&out);
        s.heard_whole(again);
        assert!(allowed(&s.says("Да."), "e1", 1, "Да."), "begun after the question read again, it answers");
    }

    /// The reading's last words, the user's voice over them, and the
    /// reading ended: what that voice says, whenever its words come.
    fn begun_over(s: &mut Scene, ticket: u64, voice: &[Mic]) -> Vec<Do> {
        s.talk.spoke(ticket, &Spoke::Started, s.at);
        s.later(5);
        for heard in voice {
            s.talk.heard(heard, true, s.at);
        }
        s.at += Duration::from_millis(300);
        s.talk.spoke(ticket, &Spoke::Ended(SpeechEnd::Done), s.at);
        s.at += Duration::from_millis(700);
        s.says("Да.")
    }

    fn read_again(out: &[Do]) {
        assert!(!out.iter().any(|d| matches!(d, Do::AnswerAloud { .. } | Do::Send(_))), "begun over the question: {out:?}");
        reading(out);
    }

    /// #1584: the voice is the machine's own, the words the cloud's, later:
    /// the «да»'s voice ended before its words came, was forgotten as one
    /// that said nothing, and its words after the reading's end counted as begun then.
    #[test]
    fn a_yes_whose_voice_ended_before_its_words_came_reads_it_again() {
        for echo in [None, Some(super::super::EchoStatus::Cancelled)] {
            let mut s = Scene::new();
            s.talk.echo = echo;
            let ticket = reading(&s.card("e1", QUESTION));
            read_again(&begun_over(&mut s, ticket, &[Mic::Voice(true), Mic::Voice(false)]));
            // The user's own voice over it, ended before its words, likewise.
            let mut s = Scene::new();
            s.talk.echo = echo;
            let ticket = reading(&s.card("e1", QUESTION));
            read_again(&begun_over(&mut s, ticket, &[Mic::Near(true), Mic::Near(false)]));
        }
    }

    /// #1585: the window takes the voice's events in batches, all at one
    /// instant: the voice begun and the reading ended in one batch were «at
    /// the same time», and a «да» begun before the end counted as after it.
    #[test]
    fn a_yes_begun_in_the_batch_that_ended_the_reading_reads_it_again() {
        let starts: [&[Mic]; 3] = [
            &[Mic::Voice(true)],
            &[Mic::Hearing { text: "Да".into(), tail: String::new() }],
            &[Mic::Voice(true), Mic::Voice(false)],
        ];
        for start in starts {
            let mut s = Scene::new();
            s.talk.echo = Some(super::super::EchoStatus::Cancelled);
            let ticket = reading(&s.card("e1", QUESTION));
            s.talk.spoke(ticket, &Spoke::Started, s.at);
            s.later(5);
            // One batch, one clock.
            for heard in start {
                s.talk.heard(heard, true, s.at);
            }
            s.talk.spoke(ticket, &Spoke::Ended(SpeechEnd::Done), s.at);
            s.at += Duration::from_millis(700);
            read_again(&s.says("Да."));
        }
        // In the same batch the other way round — the reading ended first — the yes is to the whole question.
        let mut s = Scene::new();
        s.talk.echo = Some(super::super::EchoStatus::Cancelled);
        let ticket = reading(&s.card("e1", QUESTION));
        s.talk.spoke(ticket, &Spoke::Started, s.at);
        s.later(5);
        s.talk.spoke(ticket, &Spoke::Ended(SpeechEnd::Done), s.at);
        s.talk.heard(&Mic::Voice(true), true, s.at);
        s.at += Duration::from_millis(700);
        assert!(allowed(&s.says("Да."), "e1", 1, "Да."));
    }

    /// A cough over the reading (a voice, no words), the user silent after
    /// it, then a «да» of its own after the end: that is consent, and it counts.
    #[test]
    fn a_cough_over_the_reading_leaves_a_later_yes_its_own() {
        for echo in [None, Some(super::super::EchoStatus::Cancelled)] {
            let mut s = Scene::new();
            s.talk.echo = echo;
            let ticket = reading(&s.card("e1", QUESTION));
            s.talk.spoke(ticket, &Spoke::Started, s.at);
            s.later(5);
            s.talk.heard(&Mic::Voice(true), true, s.at);
            s.talk.heard(&Mic::Voice(false), true, s.at);
            s.at += Duration::from_millis(300);
            s.talk.spoke(ticket, &Spoke::Ended(SpeechEnd::Done), s.at);
            // Past the speakers' echo, a voice of its own.
            s.later(3);
            s.talk.heard(&Mic::Voice(true), true, s.at);
            s.talk.heard(&Mic::Hearing { text: "Да".into(), tail: String::new() }, true, s.at);
            s.talk.heard(&Mic::Voice(false), true, s.at);
            s.at += Duration::from_millis(500);
            assert!(allowed(&s.says("Да."), "e1", 1, "Да."), "{echo:?}");
        }
    }

    /// A voice begun before the card was read at all, its phrase coming after the reading: no answer to it.
    #[test]
    fn a_yes_begun_before_the_question_came_reads_it_again() {
        let mut s = Scene::new();
        s.talk.echo = Some(super::super::EchoStatus::Cancelled);
        s.talk.heard(&Mic::Voice(true), true, s.at);
        s.talk.heard(&Mic::Voice(false), true, s.at);
        let ticket = reading(&s.card("e1", QUESTION));
        s.heard_whole(ticket);
        read_again(&s.says("Да."));
    }

    /// Review 14.11: a long answer still playing, the card's question
    /// queued after it; «да, отправляй» silenced the answer, and the agent
    /// was never told the rest of it was not heard.
    #[test]
    fn an_answer_silenced_for_the_question_is_told_unheard() {
        let mut s = Scene::new();
        s.push(Item::User { relayed: false, aloud: None, delivery: None,
            text: "напиши в Избранное".into(), attachments: Vec::new(), source: None, aside: None, reaction: None });
        let answer = "Сейчас напишу в Избранное. Сначала проверю, что чат найден. Потом пришлю текст на подтверждение.";
        let out = s.push(Item::Agent { event: Event::Text { id: "m".into(), delta: answer.into() } });
        let Some(Do::Speak { ticket: speech, .. }) = out.first() else { panic!("{out:?}") };
        let speech = *speech;
        reading(&s.card("e1", QUESTION));
        s.talk.spoke(speech, &Spoke::Started, s.at);
        s.later(1);
        let out = s.says("Да, отправляй.");
        let told: Vec<&str> = out.iter().filter_map(|d| if let Do::Unheard { text, .. } = d { Some(text.as_str()) } else { None }).collect();
        assert!(told.len() == 1 && told[0].contains("Потом пришлю текст на подтверждение."), "{out:?}");
        assert!(matches!(out.last(), Some(Do::Speak { text, .. }) if text == QUESTION), "and the question is read again: {out:?}");
    }

    #[test]
    fn a_yes_to_a_question_cut_off_reads_it_again_first() {
        let mut s = Scene::new();
        let ticket = reading(&s.card("e1", QUESTION));
        s.talk.spoke(ticket, &Spoke::Started, s.at);
        s.later(1);
        // The user's own voice over it stops it; their words follow.
        s.talk.heard(&Mic::Near(true), true, s.at);
        s.talk.heard(&Mic::Near(false), true, s.at);
        s.later(3);
        let out = s.says("Да, отправляй.");
        assert!(!out.iter().any(|d| matches!(d, Do::AnswerAloud { .. } | Do::Send(_))), "not heard whole: {out:?}");
        let again = reading(&out);
        assert_ne!(again, ticket);
        s.heard_whole(again);
        assert!(allowed(&s.says("да"), "e1", 1, "да"));
    }

    #[test]
    fn a_yes_long_after_the_question_reads_it_again() {
        let mut s = Scene::new();
        let ticket = reading(&s.card("e1", QUESTION));
        s.heard_whole(ticket);
        s.later(WINDOW.as_secs() + 1);
        // Meanwhile the conversation is the agent's, as ever.
        assert_eq!(s.says("Что там по задачам?").last(), Some(&Do::Send("Что там по задачам?".into())));
        let out = s.says("Да.");
        let again = reading(&out);
        s.heard_whole(again);
        assert!(allowed(&s.says("Да."), "e1", 1, "Да."));
    }

    #[test]
    fn a_no_refuses_whenever_it_is_said_and_its_request_goes_on() {
        let mut s = Scene::new();
        let ticket = reading(&s.card("e1", QUESTION));
        s.talk.spoke(ticket, &Spoke::Started, s.at);
        let out = s.says("Нет, поменяй начало на «Привет».");
        let refuse = Do::AnswerAloud { approval: "e1".into(), seq: 1, decision: Decision::Deny, heard: "Нет, поменяй начало на «Привет».".into() };
        assert_eq!(out.first(), Some(&refuse), "even over the reading");
        assert_eq!(out.last(), Some(&Do::Send("Нет, поменяй начало на «Привет».".into())), "and the agent hears what to change");
        // The text changed: a new card, read whole, answered by its own yes.
        s.push(Item::Answered { approval: "e1".into(), decision: Decision::Deny });
        s.push(Item::User { relayed: false, aloud: None, delivery: None,
            text: "Нет, поменяй начало на «Привет».".into(), attachments: Vec::new(), source: None, aside: None, reaction: None });
        let other = "Отправить в «Избранное» от вашего имени?\n\nПривет, проверка связи";
        let out = s.card("e2", other);
        let Some(Do::Speak { ticket, text, .. }) = out.last() else { panic!("{out:?}") };
        assert_eq!(text, other, "the new words, whole");
        let ticket = *ticket;
        s.heard_whole(ticket);
        assert!(allowed(&s.says("ок"), "e2", 4, "ок"));
        // A plain no sends nothing on.
        let mut s = Scene::new();
        let ticket = reading(&s.card("e1", QUESTION));
        s.heard_whole(ticket);
        let out = s.says("Нет, не надо.");
        assert!(matches!(out[..], [Do::AnswerAloud { decision: Decision::Deny, .. }]), "{out:?}");
    }

    #[test]
    fn words_that_are_no_answer_answer_nothing() {
        let mut s = Scene::new();
        let ticket = reading(&s.card("e1", QUESTION));
        s.heard_whole(ticket);
        let out = s.says("Да, только добавь в конце спасибо.");
        let [Do::Speak { ticket: unclear, text, more: false }] = &out[..] else { panic!("{out:?}") };
        assert_eq!(text, &crate::words::talk::answer_unclear().to_string());
        s.heard_whole(*unclear);
        assert!(allowed(&s.says("Да."), "e1", 1, "Да."), "a clear word after it still answers");
        // What is no answer does not renew the question: a minute after it, a «да» has it read again.
        let mut s = Scene::new();
        let ticket = reading(&s.card("e1", QUESTION));
        s.heard_whole(ticket);
        s.later(WINDOW.as_secs() - 10);
        let out = s.says("А кому это уйдёт?");
        let [Do::Speak { ticket: unclear, .. }] = &out[..] else { panic!("{out:?}") };
        s.heard_whole(*unclear);
        s.later(10);
        let out = s.says("Да.");
        assert!(!out.iter().any(|d| matches!(d, Do::AnswerAloud { .. })), "{out:?}");
        reading(&out);
        // After a question cut off, other words are the agent's as ever.
        let mut s = Scene::new();
        let ticket = reading(&s.card("e1", QUESTION));
        s.talk.spoke(ticket, &Spoke::Started, s.at);
        s.talk.spoke(ticket, &Spoke::Ended(SpeechEnd::Cut), s.at);
        s.later(3);
        assert_eq!(s.says("Что там по задачам?").last(), Some(&Do::Send("Что там по задачам?".into())));
    }

    #[test]
    fn the_journal_read_again_keeps_the_question_and_an_id_that_comes_again_is_read() {
        let mut s = Scene::new();
        // Earlier in the talk: the agent went, and a card of the same id was answered.
        s.push(Item::Agent { event: Event::Exited { code: Some(0) } });
        let first = reading(&s.card("codex-1", QUESTION));
        s.heard_whole(first);
        assert!(allowed(&s.says("Да."), "codex-1", 2, "Да."));
        s.push(Item::Answered { approval: "codex-1".into(), decision: Decision::Allow });
        s.push(Item::Agent { event: Event::TurnFinished { ok: true, error: None } });
        // The CLI started anew: its first question is «codex-1» again, and it is read.
        let again = reading(&s.card("codex-1", QUESTION));
        // The journal is observed again and again: what was before the card ends nothing of it.
        for _ in 0..3 {
            assert!(s.talk.observe(Some(7), &s.log).is_empty());
        }
        s.heard_whole(again);
        assert!(allowed(&s.says("Да, отправляй."), "codex-1", 5, "Да, отправляй."));
    }

    #[test]
    fn a_stop_word_or_a_paused_microphone_takes_the_yes_away() {
        // «Стоп» right after the question refuses it.
        let mut s = Scene::new();
        let ticket = reading(&s.card("e1", QUESTION));
        s.heard_whole(ticket);
        let out = s.says("Стоп.");
        assert_eq!(out.first(), Some(&Do::AnswerAloud { approval: "e1".into(), seq: 1, decision: Decision::Deny, heard: "Стоп.".into() }), "{out:?}");
        // The microphone paused and back: the question is read again before a yes counts.
        let mut s = Scene::new();
        let ticket = reading(&s.card("e1", QUESTION));
        s.heard_whole(ticket);
        s.talk.mic_off(s.at);
        s.talk.mic_on();
        s.later(5);
        let out = s.says("Да.");
        assert!(!out.iter().any(|d| matches!(d, Do::AnswerAloud { .. })), "{out:?}");
    }

    /// Review 14.11: a question that came while the microphone was paused
    /// was announced later as «Нужно ваше разрешение»: the «да» to it went
    /// to the agent, and the card waited for a click.
    #[test]
    fn a_question_that_came_while_paused_is_read_whole_when_back() {
        let mut s = Scene::new();
        s.talk.observe(Some(7), &s.log);
        let off = s.talk.mic_off(s.at);
        let Some(Do::Speak { ticket: off, .. }) = off.iter().find(|d| matches!(d, Do::Speak { .. })) else { panic!("{off:?}") };
        s.heard_whole(*off);
        let out = s.card("e1", QUESTION);
        assert!(out.is_empty(), "nothing is said while paused: {out:?}");
        let Some(Do::Speak { ticket: back, .. }) = s.talk.mic_on().pop() else { panic!("«Слушаю» is said") };
        let ticket = reading(&s.talk.observe(Some(7), &s.log));
        s.heard_whole(back);
        s.heard_whole(ticket);
        let out = s.says("Да.");
        assert!(allowed(&out, "e1", 1, "Да."), "{out:?}");
    }

    #[test]
    fn a_card_answered_or_over_is_not_answered_aloud() {
        // Clicked in the window meanwhile.
        let mut s = Scene::new();
        let ticket = reading(&s.card("e1", QUESTION));
        s.heard_whole(ticket);
        s.push(Item::Answered { approval: "e1".into(), decision: Decision::Allow });
        assert_eq!(s.says("Да.").last(), Some(&Do::Send("Да.".into())));
        // Its turn ended (stopped, the agent gone): the question went with it.
        let mut s = Scene::new();
        let ticket = reading(&s.card("e1", QUESTION));
        s.heard_whole(ticket);
        s.push(Item::Agent { event: Event::TurnFinished { ok: false, error: None } });
        assert_eq!(s.says("Да.").last(), Some(&Do::Send("Да.".into())));
        // Talk off and on again: nothing read before is answered.
        let mut s = Scene::new();
        let ticket = reading(&s.card("e1", QUESTION));
        s.heard_whole(ticket);
        s.talk.toggle(0);
        s.talk.toggle(0);
        assert!(!s.says("Да.").iter().any(|d| matches!(d, Do::AnswerAloud { .. })));
    }

    #[test]
    fn other_cards_are_the_windows_as_before() {
        let mut s = Scene::new();
        let command = Approval { id: "a1".into(), tool: crate::Tool::Command { command: "ls".into(), cwd: None }, reason: None };
        let out = s.push(Item::Agent { event: Event::Approval(command) });
        let [Do::Speak { ticket, text, .. }] = &out[..] else { panic!("{out:?}") };
        assert_eq!(text, &super::super::approval().to_string());
        s.heard_whole(*ticket);
        // A server's question that comes while it waits is not read: one phrase said «look at the window».
        assert!(s.card("e1", QUESTION).is_empty());
        assert_eq!(s.says("Да.").last(), Some(&Do::Send("Да.".into())), "no card is answered by it");
    }
}
