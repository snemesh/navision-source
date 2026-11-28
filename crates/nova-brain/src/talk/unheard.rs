// SPDX-License-Identifier: FSL-1.1-ALv2
// Copyright (c) 2026 Sergey Nemesh <snemesh@gmail.com>
//! What the user did not hear of the agent's answer. The agent wrote all
//! of it and believes it said it; but an answer that came while the user
//! talked is dropped when what they said goes to the agent, and one they cut
//! off (their words, «стоп», Esc) is heard only to where it was. Unless the
//! agent is told, it goes on from words nobody heard — live 13.11: «Ревью
//! охватило разговор… нашли 17 ошибок» came while the user asked again,
//! was never said, and the next answer only said «жду подробности».
//!
//! So whenever the talk silences an answer, what of it was not heard goes to
//! the service ([`Do::Unheard`]), which tells the agent in its running turn
//! or ahead of its next message (`nova_agent::quick::unheard`). So does an
//! answer that came while nothing could be said — the microphone paused, or
//! the rest of a turn after the user's new words went or «стоп» — once its
//! turn ends ([`Talk::unheard_dropped`]): the tasks' news told while the
//! user spoke is not lost unsaid.
//!
//! How far a speech was heard the voice says when it pauses or stops it
//! ([`Spoke::Heard`]: the characters whose sound ended, by the voice's own
//! word of where each one sounds): the note starts with the word the sound
//! broke off in ([`left`]). A speech paused by the user's voice has said it
//! by the time their words come. One silenced with no pause before (Esc,
//! «стоп» over the speakers) says it a moment after: the note is owed until
//! then ([`Owed`], [`HEARD_WAIT`] at most). The user's own words never wait
//! for it ([`Talk::request`]): told ahead of them, a speech the voice has
//! not spoken of yet is reckoned by time ([`super::resume::rest`]), as it
//! is whenever the voice does not say (an older desktop). Nothing is said
//! again from the note.

use super::{is_silent, resume, speech::Speech, Do, Spoke, Talk};
use std::time::{Duration, Instant};

/// How long the note waits for the voice to say how much of the speech it
/// just stopped was heard.
/// - Why: Esc and «стоп» silence the speech at once, and the voice's word of
///   where it stopped comes after (the compositor and the voice service
///   answer in milliseconds; a loaded machine, tens of them). Two seconds is
///   far past that and well before the user can say or type the next thing.
/// - What it cuts: only the wait. The note then goes with the place reckoned
///   by time, as it always did before the voice could say.
/// - Who wakes for it: the window, once, at this deadline ([`Talk::owed_due`]);
///   nothing ticks meanwhile. The user's words, the talk going off or another
///   silence end it sooner, the same way.
/// - Who sees it: nobody; the journal says the place was reckoned.
pub const HEARD_WAIT: Duration = Duration::from_secs(2);

/// What is left of `text` when its first `chars` characters were heard.
/// `exact` (the voice's own word of where each character sounds): from the
/// first word not heard whole (`nova_words::overlap::unheard`, the rule the
/// voice goes on by: a word is heard once its letters are, its comma or
/// not). A reckoning is hedged as it always was: a little before the place
/// (`nova_words::overlap::from`), so a guess a few characters late names
/// nothing they missed as heard.
pub(super) fn left(text: &str, chars: usize, exact: bool) -> &str {
    let from = if exact { nova_words::overlap::unheard(text, chars) } else { nova_words::overlap::from(text, chars) };
    text[from..].trim_start()
}

/// A note not told yet: the speech silenced as it played, whose voice is
/// still to say how much of it was heard.
#[derive(Debug, Clone)]
pub(super) struct Owed {
    ticket: u64,
    /// The speech's text, and what is left of it reckoned by time.
    text: String,
    reckoned: String,
    /// What was not heard before and after it.
    before: String,
    after: String,
    until: Instant,
}

/// The parts of a note as one text.
fn joined(parts: &[&str]) -> String {
    parts.iter().map(|p| p.trim()).filter(|p| !p.is_empty()).collect::<Vec<_>>().join(" ")
}

impl Talk {
    /// What is left of speech `s` unheard by `now`, and whether it was cut
    /// (its start heard): as the voice said, else reckoned by time.
    fn left_of(s: &Speech, now: Instant) -> (&str, bool) {
        let played = if s.withheld { None } else { s.played(now) };
        let rest = match s.heard.filter(|_| played.is_some()) {
            Some((chars, exact)) => left(&s.text, chars, exact),
            None => resume::rest(&s.text, played),
        };
        (rest, rest.len() < s.text.len() || (played.is_some() && !rest.is_empty()))
    }

    /// What of the answer under way the user has not heard by `now`, as the
    /// talk is about to silence it: none, or one [`Do::Unheard`] (after the
    /// note still owed, if any).
    pub(super) fn unheard(&mut self, now: Instant) -> Vec<Do> {
        let mut out = self.owed_told(None);
        out.extend(self.unheard_now(now));
        out
    }

    /// The user leaves what is being said — their new words, the talk
    /// turned off, another session talked with: what of the answer they did
    /// not hear, and that the rest of the turn under way will not be said
    /// either — the service takes that as unheard itself, at the turn's end
    /// and before anything goes to the agent (#1402).
    ///
    /// 15.11: turned off mid-answer, the talk told nothing, and the agent
    /// believed every word of it said; the talk turned on again could not
    /// bring back what mattered, for nobody knew it was missed. Never the
    /// old sound again: the agent is told, and says what still matters as
    /// new words of its own when the user speaks next ([`nova_agent::quick::RULE`]).
    pub(super) fn unheard_left(&mut self, now: Instant) -> Vec<Do> {
        let mut out = self.unheard(now);
        match out.iter_mut().find(|d| matches!(d, Do::Unheard { .. })) {
            Some(Do::Unheard { rest, .. }) => *rest = true,
            // Always: the window learns of a turn begun (task news) later than the service.
            _ => out.push(Do::Unheard { text: String::new(), cut: false, rest: true }),
        }
        out
    }

    /// The talk goes over to another session: [`Self::unheard_left`] for the
    /// one it leaves, when anything of it was under way. Its speech goes
    /// silent as the next session is observed.
    pub fn leave(&mut self, now: Instant) -> Vec<Do> {
        match self.on && self.session.is_some() {
            true => self.unheard_left(now),
            false => Vec::new(),
        }
    }

    /// [`Self::unheard`] without the note owed.
    fn unheard_now(&mut self, now: Instant) -> Vec<Do> {
        let mut out = Vec::new();
        let dropped = std::mem::take(&mut self.dropped);
        let mut parts: Vec<&str> = vec![dropped.as_str()];
        let mut cut = false;
        for s in self.speeches.iter().filter(|s| s.answer) {
            let (rest, was_cut) = Self::left_of(s, now);
            cut |= was_cut;
            parts.push(rest);
        }
        // The answer's last sentence, still waiting for its end to be said.
        let pending = match self.reading {
            Some(_) => self.chunker.clone().finish().join(" "),
            None => String::new(),
        };
        parts.push(pending.as_str());
        let text = joined(&parts);
        if !text.is_empty() {
            out.push(Do::Unheard { text, cut, rest: false });
        }
        out
    }

    /// [`Self::unheard`] for a silence that is not the user's words (Esc,
    /// «стоп»): when the answer's speech is playing and its voice has not
    /// said how far it was heard, the note is owed until it does
    /// ([`Self::heard_chars`]) or [`HEARD_WAIT`] is over ([`Self::owed_tick`]).
    pub(super) fn unheard_exactly(&mut self, now: Instant) -> Vec<Do> {
        let playing = |s: &&Speech| s.answer && !s.withheld && s.started.is_some() && s.heard.is_none();
        let Some(at) = self.speeches.iter().position(|s| playing(&s)) else {
            // Nothing new to tell (a second «стоп» over the silence): the note owed waits on.
            let new = self.unheard_now(now);
            if new.is_empty() {
                return new;
            }
            let mut out = self.owed_told(None);
            out.extend(new);
            return out;
        };
        let out = self.owed_told(None);
        let s = &self.speeches[at];
        let rests = |list: &[Speech]| joined(&list.iter().filter(|s| s.answer).map(|s| Self::left_of(s, now).0).collect::<Vec<_>>());
        let pending = match self.reading {
            Some(_) => self.chunker.clone().finish().join(" "),
            None => String::new(),
        };
        let before = joined(&[self.dropped.as_str(), rests(&self.speeches[..at]).as_str()]);
        let after = joined(&[rests(&self.speeches[at + 1..]).as_str(), pending.as_str()]);
        let (ticket, text, reckoned) = (s.ticket, s.text.clone(), Self::left_of(s, now).0.to_string());
        self.dropped.clear();
        self.owed = Some(Owed { ticket, text, reckoned, before, after, until: now + HEARD_WAIT });
        out
    }

    /// The voice said `chars` characters of speech `ticket` were heard as
    /// it paused or was stopped: kept with a paused speech, and the note
    /// owed for a stopped one is told.
    pub(super) fn heard_chars(&mut self, ticket: u64, chars: usize, exact: bool) -> Vec<Do> {
        if let Some(s) = self.speeches.iter_mut().find(|s| s.ticket == ticket && s.paused_at.is_some()) {
            s.heard = Some((chars, exact));
        }
        if self.owed.as_ref().is_some_and(|o| o.ticket == ticket) {
            return self.owed_told(Some((chars, exact)));
        }
        Vec::new()
    }

    /// The note owed goes now, reckoned, ahead of what is about to be sent
    /// or as the talk's window goes: a message typed in the field, the
    /// window closing ([`Self::owed_told`]).
    pub fn owed_now(&mut self) -> Vec<Do> {
        self.owed_told(None)
    }

    /// The note owed, told now: with the `chars` the voice said were heard,
    /// or with the place reckoned by time.
    pub(super) fn owed_told(&mut self, chars: Option<(usize, bool)>) -> Vec<Do> {
        let Some(owed) = self.owed.take() else { return Vec::new() };
        let rest = match chars {
            Some((chars, exact)) => left(&owed.text, chars, exact),
            None => owed.reckoned.as_str(),
        };
        tracing::info!(ticket = owed.ticket, heard = ?chars, left = rest.chars().count(), "talk: what was heard of the speech silenced");
        let text = joined(&[owed.before.as_str(), rest, owed.after.as_str()]);
        if text.is_empty() {
            return Vec::new();
        }
        // Cut: they heard its start. Not when the voice says nothing of it sounded.
        let cut = !matches!(chars, Some((0, _)));
        vec![Do::Unheard { text, cut, rest: false }]
    }

    /// When the note owed stops waiting for the voice: the window wakes then.
    pub fn owed_due(&self) -> Option<Instant> {
        self.owed.as_ref().map(|o| o.until)
    }

    /// The wait is over at `now`: the note goes with the place reckoned by time.
    pub fn owed_tick(&mut self, now: Instant) -> Vec<Do> {
        if self.owed_due().is_none_or(|due| now < due) {
            return Vec::new();
        }
        tracing::info!(waited_ms = HEARD_WAIT.as_millis(), "talk: the voice did not say how much was heard; the place is reckoned by time");
        self.owed_told(None)
    }

    /// What [`Talk::spoke`] does with [`Spoke::Heard`]; `None` for any other.
    pub(super) fn spoke_heard(&mut self, ticket: u64, spoke: &Spoke) -> Option<Vec<Do>> {
        match spoke {
            Spoke::Heard(chars, exact) => Some(self.heard_chars(ticket, *chars, *exact)),
            _ => None,
        }
    }

    /// The answer's text that came while nothing could be said, as its turn
    /// ends: none of it was heard.
    pub(super) fn unheard_dropped(&mut self) -> Vec<Do> {
        let text = std::mem::take(&mut self.dropped);
        let text = super::text::clean(&text);
        let text = text.trim();
        if text.is_empty() || is_silent(text) {
            return Vec::new();
        }
        vec![Do::Unheard { text: text.to_string(), cut: false, rest: false }]
    }
}

#[cfg(test)]
mod tests {
    use super::super::tests::{entry, finished, hearing, said, talking, text};
    use super::super::{Heard, Spoke};
    use super::*;
    use crate::Item;
    use std::time::Duration;

    fn unheard(out: &[Do]) -> Vec<(String, bool)> {
        // The text they did not hear; a mark of the turn's rest alone names none.
        out.iter().filter_map(|d| if let Do::Unheard { text, cut, .. } = d { Some((text.clone(), *cut)) } else { None }).filter(|(t, _)| !t.is_empty()).collect()
    }

    const ANSWER: &str = "Ревью нашло семнадцать ошибок в разговоре. Исправления уже влиты.";

    /// Live 13.11 16:50: the answer came while the user asked again; their
    /// words went to the agent and the answer was dropped, never said. The
    /// agent is told, ahead of their words, that none of it was heard.
    #[test]
    fn an_answer_that_came_while_the_user_talked_and_was_dropped_is_told_unheard() {
        let mut t = talking();
        let mut journal = vec![entry(1, Item::user("Что показало ревью?"))];
        t.observe(Some(7), &journal);
        let now = Instant::now();
        t.heard(&Heard::Voice(true), true, now);
        t.heard(&hearing("Да, я бы хотел", ""), true, now);
        journal.push(text(2, ANSWER));
        journal.push(finished(3));
        let out = t.observe(Some(7), &journal);
        assert!(said(&out).is_empty(), "withheld while they talk: {out:?}");
        let out = t.heard(&Heard::Phrase("Да, я бы хотел понимать, что там было найдено.".into()), false, now);
        assert_eq!(unheard(&out), [(ANSWER.to_string(), false)], "{out:?}");
        let at = |f: fn(&Do) -> bool| out.iter().position(f).unwrap();
        assert!(at(|d| matches!(d, Do::Unheard { .. })) < at(|d| matches!(d, Do::Send(_))), "told before their words go");
    }

    #[test]
    fn an_answer_cut_off_by_the_users_words_tells_its_rest_and_one_heard_whole_nothing() {
        let mut t = talking();
        let mut journal = vec![entry(1, Item::user("Что показало ревью?"))];
        t.observe(Some(7), &journal);
        journal.push(text(2, ANSWER));
        journal.push(finished(3));
        let out = t.observe(Some(7), &journal);
        assert_eq!(said(&out)[0], "Ревью нашло семнадцать ошибок в разговоре.", "{out:?}");
        let start = Instant::now();
        t.spoke(1, &Spoke::Started, start);
        // Three and a half seconds in: the first sentence heard, the second not.
        let now = start + Duration::from_millis(3500);
        let out = t.heard(&Heard::Phrase("Подожди, а сколько из них серьёзных?".into()), false, now);
        let told = unheard(&out);
        assert_eq!(told.len(), 1, "{out:?}");
        assert!(told[0].1 && told[0].0.contains("Исправления уже влиты.") && !told[0].0.contains("семнадцать"), "{told:?}");

        // Heard to its end: nothing to tell.
        let mut t = talking();
        let mut journal = vec![entry(1, Item::user("Что показало ревью?"))];
        t.observe(Some(7), &journal);
        journal.push(text(2, ANSWER));
        journal.push(finished(3));
        t.observe(Some(7), &journal);
        t.spoke(1, &Spoke::Started, start);
        t.spoke(1, &Spoke::Ended(super::super::SpeechEnd::Done), start + Duration::from_secs(5));
        let out = t.heard(&Heard::Phrase("А сколько серьёзных?".into()), false, start + Duration::from_secs(9));
        assert!(unheard(&out).is_empty(), "{out:?}");
    }

    #[test]
    fn esc_over_the_answer_tells_what_was_not_heard_and_the_quick_phrase_is_not_the_agents() {
        let mut t = talking();
        let mut journal = vec![entry(1, Item::user("Что показало ревью?"))];
        t.observe(Some(7), &journal);
        let out = t.quick(1, 0, "Сейчас расскажу.");
        assert_eq!(said(&out), ["Сейчас расскажу."]);
        let out = t.escape().expect("speaking");
        assert!(unheard(&out).is_empty(), "the quick phrase is no answer of the agent's: {out:?}");
        journal.push(text(2, ANSWER));
        journal.push(finished(3));
        // Silenced: the rest of this turn is not said.
        let out = t.observe(Some(7), &journal);
        assert!(said(&out).is_empty(), "{out:?}");
    }

    /// The user's case 13.11: the tasks' news came while they were talking;
    /// what the dispatcher answered to it was never said. Here their words
    /// went first and the news turn's answer came after (a CLI that queues
    /// the words, Claude Code): it is dropped unsaid, and the agent is told
    /// so when that turn ends.
    #[test]
    fn the_answer_to_news_after_the_users_words_went_is_told_unheard_at_its_turns_end() {
        let mut t = talking();
        let news = entry(1, Item::said_by(nova_agent::wire::UPDATES, "[обновления задач]\nЗадача 344 закончила."));
        let mut journal = vec![news];
        t.observe(Some(7), &journal);
        let now = Instant::now();
        t.heard(&Heard::Voice(true), true, now);
        t.heard(&hearing("Скажи, а что", ""), true, now);
        let out = t.heard(&Heard::Phrase("Скажи, а что с ревью?".into()), true, now);
        assert!(unheard(&out).is_empty() && out.contains(&Do::Send("Скажи, а что с ревью?".into())), "nothing unheard yet: {out:?}");
        journal.push(text(2, "Ревью голоса закончилось, исправления влиты."));
        let out = t.observe(Some(7), &journal);
        assert!(said(&out).is_empty() && unheard(&out).is_empty(), "silenced for their words: {out:?}");
        journal.push(finished(3));
        let out = t.observe(Some(7), &journal);
        assert_eq!(unheard(&out), [("Ревью голоса закончилось, исправления влиты.".to_string(), false)]);
        assert!(unheard(&t.observe(Some(7), &journal)).is_empty(), "told once");
    }

    /// The microphone paused («подожди, звонок»): the answers meanwhile stay
    /// in the chat, and the agent learns the user did not hear them; an
    /// approval asked meanwhile is announced once the user is back, once.
    #[test]
    fn on_hold_the_answers_are_told_unheard_and_an_approval_is_announced_when_the_user_is_back() {
        use crate::{Approval, Event, Tool};
        let mut t = talking();
        let now = Instant::now();
        t.heard(&Heard::Phrase("Подожди, у меня звонок".into()), false, now);
        let ask = Approval { id: "a1".into(), tool: Tool::Command { command: "sudo apt install x".into(), cwd: None }, reason: None };
        let mut journal = vec![
            entry(1, Item::said_by(nova_agent::wire::UPDATES, "[обновления задач]\nЗадача 7 спрашивает.")),
            text(2, "Задача семь спрашивает, какую лицензию взять."),
            entry(3, Item::Agent { event: Event::Approval(ask) }),
        ];
        let out = t.observe(Some(7), &journal);
        assert!(said(&out).is_empty(), "nothing said on hold: {out:?}");
        let out = t.heard(&Heard::Phrase("Я вернулся".into()), false, now);
        let out = [out, t.observe(Some(7), &journal)].concat();
        assert_eq!(said(&out), [super::super::back(), super::super::approval()], "back, then the question asked meanwhile");
        assert!(said(&t.observe(Some(7), &journal)).is_empty(), "once");
        journal.push(entry(4, Item::Answered { approval: "a1".into(), decision: nova_agent::Decision::Allow }));
        journal.push(finished(5));
        let out = t.observe(Some(7), &journal);
        assert_eq!(unheard(&out), [("Задача семь спрашивает, какую лицензию взять.".to_string(), false)], "said on hold: unheard");

        // An answer heard on hold that its turn ended with: told unheard.
        let mut t = talking();
        t.heard(&Heard::Phrase("Подожди, у меня звонок".into()), false, now);
        let journal = vec![entry(1, Item::said_by(nova_agent::wire::UPDATES, "[обновления задач] …")), text(2, "Сборка упала на тестах."), finished(3)];
        let out = t.observe(Some(7), &journal);
        assert_eq!(unheard(&out), [("Сборка упала на тестах.".to_string(), false)]);
    }

    #[test]
    fn what_is_left_starts_with_the_word_the_sound_broke_off_in() {
        let text = "Ревью нашло семнадцать ошибок.";
        assert_eq!(left(text, 0, true), text);
        // Inside «семнадцать»: the word was not heard.
        assert_eq!(left(text, 15, true), "семнадцать ошибок.");
        // Right after «нашло», and at the first character of the next word: from that word.
        assert_eq!(left(text, 11, true), "семнадцать ошибок.");
        assert_eq!(left(text, 12, true), "семнадцать ошибок.");
        assert_eq!(left(text, text.chars().count(), true), "", "all of it heard");
        assert_eq!(left(text, 999, true), "");
        // Review 14.11: its letters heard, only the comma not: the word is not said to be missed.
        let text = "Тесты зелёные, а установка начнётся.";
        assert_eq!(left(text, "Тесты зелёные".chars().count(), true), "а установка начнётся.");
        assert_eq!(left(text, text.chars().count() - 1, true), "", "only the full stop was left");
        // A reckoning is hedged: a little before the place, as a place reckoned by time always was.
        let text = "Ревью нашло семнадцать ошибок в разговоре. Исправления уже влиты.";
        let inside = text[..text.find("влиты").unwrap()].chars().count() + 2;
        assert_eq!(left(text, inside, true), "влиты.");
        assert_eq!(left(text, inside, false), "Исправления уже влиты.", "back to the sentence's start");
    }

    /// The user's voice pauses the answer; the voice says how many
    /// characters were heard; their words then come, and the note names
    /// exactly what they did not hear — not the place a clock would give.
    #[test]
    fn a_speech_paused_by_the_users_voice_tells_exactly_what_was_not_heard() {
        let start = Instant::now();
        // The canceller is on: a voice over the speech is the user's, and pauses it.
        let cancelled = Heard::Listening { state: super::super::ListenState::On, echo: Some(super::super::EchoStatus::Cancelled), reason: None };
        let mut t = talking();
        t.heard(&cancelled, false, start);
        let mut journal = vec![entry(1, Item::user("Что показало ревью?"))];
        t.observe(Some(7), &journal);
        journal.push(text(2, ANSWER));
        journal.push(finished(3));
        t.observe(Some(7), &journal);
        t.spoke(1, &Spoke::Started, start);
        // Ten seconds in by the clock (all of it, at 14 characters a second), but the voice was slow.
        let now = start + Duration::from_secs(10);
        assert_eq!(t.heard(&Heard::Near(true), true, now), [Do::Pause(vec![1])]);
        let heard = "Ревью нашло семнад".chars().count();
        assert!(t.spoke(1, &Spoke::Heard(heard, true), now).is_empty(), "kept with the paused speech");
        let out = t.heard(&Heard::Phrase("Подожди, а сколько из них серьёзных?".into()), false, now + Duration::from_secs(1));
        assert_eq!(unheard(&out), [("семнадцать ошибок в разговоре. Исправления уже влиты.".to_string(), true)], "{out:?}");
        assert!(matches!(out.last(), Some(Do::Send(_))), "ahead of their words: {out:?}");

        // A false interruption: it goes on, and what was heard at the pause is behind it.
        let mut t = talking();
        t.heard(&cancelled, false, start);
        t.observe(Some(7), &journal[..1]);
        t.observe(Some(7), &journal);
        t.spoke(1, &Spoke::Started, start);
        assert_eq!(t.heard(&Heard::Near(true), true, start + Duration::from_secs(1)), [Do::Pause(vec![1])]);
        t.spoke(1, &Spoke::Heard(5, true), start + Duration::from_secs(1));
        assert_eq!(t.heard(&Heard::Near(false), true, start + Duration::from_secs(2)), [Do::Resume(vec![1])]);
        // The voice's word of the pause, late: not taken for a speech that plays again.
        t.spoke(1, &Spoke::Heard(5, true), start + Duration::from_secs(2));
        let out = t.heard(&Heard::Phrase("А сколько серьёзных?".into()), false, start + Duration::from_secs(30));
        assert!(unheard(&out).is_empty(), "reckoned by time again, it was heard long ago: {out:?}");
    }

    /// Esc over the answer: the speech is silenced at once, and the note
    /// waits for the voice to say how much of it was heard.
    #[test]
    fn esc_owes_the_note_until_the_voice_says_how_much_was_heard() {
        let playing = || {
            let mut t = talking();
            t.observe(Some(7), &[entry(1, Item::user("Что показало ревью?")), text(2, ANSWER), finished(3)]);
            t.spoke(1, &Spoke::Started, Instant::now());
            t
        };
        let mut t = playing();
        let out = t.escape().expect("speaking");
        assert!(unheard(&out).is_empty() && out.contains(&Do::Hush(vec![1])), "silenced at once, the note owed: {out:?}");
        let due = t.owed_due().expect("the window wakes for it");
        assert!(t.owed_tick(Instant::now()).is_empty(), "not yet");
        // The voice: «Ревью нашло семнадцать ошибок в разго» was heard.
        let heard = "Ревью нашло семнадцать ошибок в разго".chars().count();
        let out = t.spoke(1, &Spoke::Heard(heard, true), Instant::now());
        assert_eq!(unheard(&out), [("разговоре. Исправления уже влиты.".to_string(), true)]);
        assert_eq!(t.owed_due(), None, "told once");
        assert!(t.owed_tick(due).is_empty() && t.spoke(1, &Spoke::Heard(3, true), due).is_empty());

        // The voice never says (an older desktop): after the wait, the place reckoned by time.
        let mut t = playing();
        t.escape();
        let out = t.owed_tick(t.owed_due().unwrap());
        assert_eq!(unheard(&out), [(ANSWER.to_string(), true)], "nothing played by the clock yet: all of it");

        // Their words come first: the note goes ahead of them, reckoned.
        let mut t = playing();
        t.escape();
        let out = t.heard(&Heard::Phrase("А сколько серьёзных?".into()), false, Instant::now() + Duration::from_secs(30));
        assert_eq!(unheard(&out).len(), 1, "{out:?}");
        assert!(matches!(out.last(), Some(Do::Send(_))) && t.owed_due().is_none(), "{out:?}");

        // The talk goes off: nothing is left waiting.
        let mut t = playing();
        t.escape();
        assert_eq!(unheard(&t.stop(None)).len(), 1);
        assert_eq!(t.owed_due(), None);

        // All of it was heard: nothing to tell.
        let mut t = playing();
        t.escape();
        assert!(t.spoke(1, &Spoke::Heard(ANSWER.chars().count(), true), Instant::now()).is_empty());
    }

    /// «Стоп» that also stops the agent's turn, over a speech not paused:
    /// the speech and the turn stop at once, in that order; the note comes
    /// after them, when the voice has said how much was heard. The service
    /// keeps a note that comes after the turn for the agent's next message
    /// (`Hub::told_ahead`), so nothing is lost by its coming last.
    #[test]
    fn stop_with_the_turn_silences_and_interrupts_at_once_and_the_note_follows() {
        let mut t = talking();
        t.observe(Some(7), &[entry(1, Item::user("Что показало ревью?")), text(2, ANSWER)]);
        let now = Instant::now();
        t.spoke(1, &Spoke::Started, now);
        let out = t.stop_word(true, now);
        assert_eq!(out, [Do::Hush(vec![1]), Do::Interrupt], "the note is owed");
        let heard = "Ревью нашло".chars().count();
        let out = t.spoke(1, &Spoke::Heard(heard, true), now);
        assert_eq!(unheard(&out), [("семнадцать ошибок в разговоре. Исправления уже влиты.".to_string(), true)]);
        // Nothing of it had sounded: told whole, and not as cut.
        let mut t = talking();
        t.observe(Some(7), &[entry(1, Item::user("Что показало ревью?")), text(2, ANSWER), finished(3)]);
        t.spoke(1, &Spoke::Started, now);
        t.escape();
        assert_eq!(unheard(&t.spoke(1, &Spoke::Heard(0, true), now)), [(ANSWER.to_string(), false)]);
        // A reckoning of the voice's (no marks) is hedged: back to the sentence's start, not the word.
        let mut t = talking();
        t.observe(Some(7), &[entry(1, Item::user("Что показало ревью?")), text(2, ANSWER), finished(3)]);
        t.spoke(1, &Spoke::Started, now);
        t.escape();
        let inside = ANSWER[..ANSWER.find("влиты").unwrap()].chars().count() + 2;
        assert_eq!(unheard(&t.spoke(1, &Spoke::Heard(inside, false), now)), [("Исправления уже влиты.".to_string(), true)]);
    }

    /// #1402: the person's new words silence the turn under way, and the
    /// service is told at once that its rest will not be said — with the
    /// text they did not hear, or alone when nothing was being said.
    #[test]
    fn new_words_tell_the_service_the_turns_rest_will_not_be_said() {
        let rest = |out: &[Do]| -> Vec<(String, bool)> {
            out.iter().filter_map(|d| if let Do::Unheard { text, rest, .. } = d { Some((text.clone(), *rest)) } else { None }).collect()
        };
        let mut t = talking();
        let journal = vec![entry(1, Item::user("Что показало ревью?"))];
        t.observe(Some(7), &journal);
        let now = Instant::now();
        let out = t.heard(&Heard::Phrase("А тесты?".into()), true, now);
        assert_eq!(rest(&out), [(String::new(), true)], "nothing was being said: the mark alone, ahead of the words");
        assert!(matches!(out.last(), Some(Do::Send(_))), "{out:?}");

        let mut t = talking();
        let mut journal = vec![entry(1, Item::user("Что показало ревью?"))];
        t.observe(Some(7), &journal);
        t.heard(&Heard::Voice(true), true, now);
        t.heard(&hearing("А что", ""), true, now);
        journal.push(text(2, ANSWER));
        t.observe(Some(7), &journal);
        let out = t.heard(&Heard::Phrase("А что с тестами?".into()), true, now);
        assert_eq!(rest(&out).len(), 1, "one note: {out:?}");
        assert!(rest(&out)[0].1 && rest(&out)[0].0.contains("семнадцать"), "the text unheard, marked: {out:?}");
        // Esc silences what plays and marks no rest: the turn's later text is told at its end.
        let mut t = talking();
        t.observe(Some(7), &[entry(1, Item::user("Что показало ревью?")), text(2, ANSWER), finished(3)]);
        t.spoke(1, &Spoke::Started, now);
        assert!(rest(&t.escape().unwrap()).iter().all(|(_, rest)| !rest));
    }

    /// 15.11 (chat 195): turning the talk off over an answer told the agent
    /// nothing. Off before its speech began, in the middle of it, or while
    /// its last sentence was still coming in, the agent is told what was not
    /// heard and that the turn's rest will not be — and turned on again
    /// later, the talk says none of the old answer: what still matters comes
    /// back as the agent's new words, when the user speaks.
    #[test]
    fn the_talk_turned_off_over_an_answer_tells_what_was_not_heard_and_on_again_says_none_of_it() {
        let first = "Ревью нашло семнадцать ошибок в разговоре.";
        for when in ["before its speech began", "in the middle of its speech", "while it still came in"] {
            let mut t = talking();
            let mut journal = vec![entry(1, Item::user("Что показало ревью?"))];
            t.observe(Some(7), &journal);
            match when {
                "while it still came in" => journal.push(text(2, "Ревью нашло семнадцать ошибок в разговоре. Исправления")),
                _ => journal.push(text(2, ANSWER)),
            }
            t.observe(Some(7), &journal);
            if when == "in the middle of its speech" {
                t.spoke(1, &Spoke::Started, Instant::now() - Duration::from_millis(1500));
            }
            let out = t.stop(None);
            let told: Vec<_> = out.iter().filter_map(|d| if let Do::Unheard { text, rest, .. } = d { Some((text.clone(), *rest)) } else { None }).collect();
            assert_eq!(told.len(), 1, "{when}: one note: {out:?}");
            assert!(told[0].1, "{when}: the turn's rest will not be heard either: {out:?}");
            assert!(told[0].0.contains("Исправления"), "{when}: what was not heard is told: {told:?}");
            if when == "before its speech began" {
                assert!(told[0].0.contains(first), "{when}: none of it heard: {told:?}");
            }
            let at = |f: fn(&Do) -> bool| out.iter().position(f);
            assert!(at(|d| matches!(d, Do::Unheard { .. })) < at(|d| matches!(d, Do::Unlisten)), "{when}: told before the talk goes: {out:?}");

            // On again a while later, the turn went on meanwhile: nothing of it is said.
            journal.push(text(3, "И ещё одно: задача про звук ждёт ответа."));
            journal.push(finished(4));
            assert_eq!(t.toggle(1_000_000), [Do::Listen]);
            let out = t.observe(Some(7), &journal);
            assert!(said(&out).is_empty(), "{when}: no old answer on again: {out:?}");
        }
    }

    /// The talk going over to another session (the composer's «Голос: …»)
    /// over an answer: the one it leaves is told what was not heard.
    #[test]
    fn talking_with_another_session_tells_the_one_left_what_was_not_heard() {
        let mut t = talking();
        let journal = vec![entry(1, Item::user("Что показало ревью?")), text(2, ANSWER)];
        t.observe(Some(7), &journal);
        let out = t.leave(Instant::now());
        assert!(unheard(&out).iter().any(|(text, _)| text.contains("Исправления уже влиты.")), "{out:?}");
        assert!(out.iter().any(|d| matches!(d, Do::Unheard { rest: true, .. })), "{out:?}");
        let out = t.observe(Some(8), &[entry(1, Item::user("другая сессия"))]);
        assert!(out.iter().any(|d| matches!(d, Do::Hush(_))) && unheard(&out).is_empty(), "silenced, not told twice: {out:?}");
        assert!(t.leave(Instant::now()).iter().all(|d| matches!(d, Do::Unheard { text, .. } if text.is_empty())), "nothing under way: only the mark");
    }
}
