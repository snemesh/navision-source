// SPDX-License-Identifier: FSL-1.1-ALv2
// Copyright (c) 2026 Sergey Nemesh <snemesh@gmail.com>
//! The user's voice over the speech: it pauses, and what it was decides
//! what follows. Words of the user's own hush it (their phrase goes to the
//! agent, [`super::judge`]); a voice that said nothing for the assistant (a
//! cough, its echo, a «угу») was a false interruption, and the speech goes
//! on from where it was heard, with a short overlap — back to a punctuation
//! mark near, else two words (`nova_words::overlap`, in the voice service,
//! which alone knows what was heard). It is never said again from text:
//! the window used to reckon the place by time at a pace a fifth too slow
//! and said the last sentence twice (#1329).
//!
//! A desktop of an older build refuses the pause ([`Talk::unpaused`]): the
//! speech is cut off, and a false interruption says the rest again from
//! text, from the place reckoned by time ([`super::resume`]).

use super::{resume, Do, Speech, Talk};
use std::time::Instant;

impl Talk {
    /// The user's voice stops the speech: it pauses. Whether it goes on
    /// depends on what the voice turns out to be ([`Self::resume`],
    /// [`Self::mute`]); until then what the answer still brings waits
    /// ([`Self::user_talking`]).
    pub(super) fn interrupt(&mut self, now: Instant) -> Vec<Do> {
        self.user_talking = true;
        if !self.paused.is_empty() {
            return Vec::new();
        }
        let live: Vec<&Speech> = self.speeches.iter().filter(|s| !s.withheld).collect();
        if live.is_empty() {
            return Vec::new();
        }
        let played = |s: &Speech| s.played(now);
        // For a desktop that cannot pause: what to say again, reckoned by time.
        // Not the phrase that cards wait: cut off, it is said whole again by itself ([`super::asks`]).
        let again = live.iter().filter(|s| !self.is_ask(s.ticket));
        let rest: Vec<&str> = again.map(|s| resume::rest(&s.text, played(s))).filter(|r| !r.is_empty()).collect();
        let rest = rest.join(" ");
        let played_ms = live.first().and_then(|s| played(s)).map(|d| d.as_millis());
        self.paused = live.iter().map(|s| s.ticket).collect();
        // Heard until now; one not started yet has nothing to lose.
        for s in self.speeches.iter_mut().filter(|s| !s.withheld && s.started.is_some()) {
            s.paused_at = Some(now);
        }
        // The speakers fall silent now: their echo is over a tail after ([`Self::echo_time`]).
        self.spoke_at = Some(now);
        tracing::info!(?played_ms, tickets = ?self.paused, "talk: the speech pauses");
        self.reckoned = (!rest.is_empty()).then_some(rest);
        vec![Do::Pause(self.paused.clone())]
    }

    /// The interruption was false, or the user's phrase is over: what was
    /// paused goes on (or what was cut off is said again), then what waited
    /// for them.
    pub(super) fn resume(&mut self, now: Instant) -> Vec<Do> {
        let mut out = Vec::new();
        let paused = std::mem::take(&mut self.paused);
        self.reckoned = None;
        for s in self.speeches.iter_mut() {
            if let Some(at) = s.paused_at.take() {
                s.paused_for += now.saturating_duration_since(at);
            }
            // It goes on: what the voice said was heard at the pause is behind it.
            s.heard = None;
        }
        if !paused.is_empty() {
            tracing::info!(?paused, "talk: the speech goes on from where it was heard");
            self.cut = None;
            out.push(Do::Resume(paused));
        } else if let Some(rest) = self.cut.take() {
            tracing::info!(chars = rest.chars().count(), rest = %rest, "talk: what was cut off is said again");
            self.next_ticket += 1;
            let ticket = self.next_ticket;
            self.speeches.insert(0, Speech::new(ticket, rest.clone(), false, false));
            out.push(Do::Speak { ticket, text: rest, more: false });
        }
        out.extend(self.release());
        out
    }

    /// The desktop refused to pause the speech (an older build): it is cut
    /// off instead, and a false interruption says it again from text.
    pub fn unpaused(&mut self, now: Instant) -> Vec<Do> {
        if self.paused.is_empty() {
            return Vec::new();
        }
        tracing::info!(tickets = ?self.paused, "talk: the desktop cannot pause speech: it is cut off");
        self.cut = self.reckoned.take();
        self.hush_all(now)
    }
}

#[cfg(test)]
mod tests {
    use super::super::{Heard, ListenState, Spoke};
    use super::*;
    use crate::{Entry, Event, Item};
    use std::time::Duration;

    /// Talk on session 7, listening with the canceller on, the answer
    /// `answer` being spoken since `now` as speech 1.
    fn speaking(answer: &str, now: Instant) -> Talk {
        let mut t = Talk::default();
        t.toggle(1_000);
        let echo = Some(super::super::EchoStatus::Cancelled);
        t.heard(&Heard::Listening { state: ListenState::On, echo, reason: None }, false, now);
        t.observe(Some(7), &[]);
        let journal = [
            Entry { seq: 1, at: 1_001, item: Item::user("расскажи") },
            Entry { seq: 2, at: 1_002, item: Item::Agent { event: Event::Text { id: "m2".into(), delta: answer.into() } } },
            Entry { seq: 3, at: 1_003, item: Item::Agent { event: Event::TurnFinished { ok: true, error: None } } },
        ];
        let out = t.observe(Some(7), &journal);
        assert!(matches!(out.first(), Some(Do::Speak { ticket: 1, .. })), "{out:?}");
        t.spoke(1, &Spoke::Started, now);
        t
    }

    fn said(out: &[Do]) -> Vec<&str> {
        out.iter().filter_map(|d| if let Do::Speak { text, .. } = d { Some(text.as_str()) } else { None }).collect()
    }

    const ANSWER: &str = "Почти всё работает на вашем сервере в виртуальной машине, а это GitHub не считает. \
        На серверах GitHub идёт только одно: сборка клиента для Mac. Она запускается, когда PR трогает его код.";

    /// 2026-11-13 00:29:05: a voice over a long answer that said no words.
    /// The speech paused and went on — before, it was said again from text,
    /// from a place reckoned at 12 characters a second, and the last
    /// sentence was heard twice (#1329).
    #[test]
    fn a_false_interruption_goes_on_where_it_was_heard_and_says_nothing_again() {
        let now = Instant::now();
        let mut t = speaking(ANSWER, now);
        let at = now + Duration::from_secs(9);
        assert_eq!(t.heard(&Heard::Near(true), true, at), [Do::Pause(vec![1])], "paused, not hushed");
        assert!(t.heard(&Heard::Near(true), true, at).is_empty(), "paused once");
        let out = t.heard(&Heard::Near(false), true, at + Duration::from_millis(1600));
        assert_eq!(out, [Do::Resume(vec![1])], "on from where it was, nothing spoken anew");
        assert!(said(&out).is_empty());
        // The speech is still the one speech: its end ends it.
        assert!(t.speaking());
        t.spoke(1, &Spoke::Ended(super::super::SpeechEnd::Done), at + Duration::from_secs(5));
        assert!(!t.speaking());
    }

    #[test]
    fn a_real_interruption_hushes_the_paused_speech() {
        let now = Instant::now();
        let mut t = speaking(ANSWER, now);
        let at = now + Duration::from_secs(3);
        assert_eq!(t.heard(&Heard::Near(true), true, at), [Do::Pause(vec![1])]);
        let out = t.heard(&Heard::Phrase("Подожди, а сколько это стоит в месяц?".into()), true, at + Duration::from_secs(2));
        assert!(out.contains(&Do::Hush(vec![1])), "{out:?}");
        assert!(out.contains(&Do::Send("Подожди, а сколько это стоит в месяц?".into())), "{out:?}");
        assert!(t.heard(&Heard::Near(false), true, at + Duration::from_secs(3)).is_empty(), "nothing goes on");
    }

    /// #1381: the speech ended while paused (it was in its last words, or
    /// someone else stopped it); the voice said nothing: nothing is said
    /// again from text — the desktop could pause, so it never cut anything.
    #[test]
    fn a_speech_that_ended_while_paused_is_not_said_again_from_text() {
        let now = Instant::now();
        let mut t = speaking(ANSWER, now);
        let at = now + Duration::from_secs(3);
        assert_eq!(t.heard(&Heard::Near(true), true, at), [Do::Pause(vec![1])]);
        assert!(t.spoke(1, &Spoke::Ended(super::super::SpeechEnd::Done), at + Duration::from_millis(100)).is_empty());
        let out = t.heard(&Heard::Near(false), true, at + Duration::from_millis(1600));
        assert!(said(&out).is_empty(), "{out:?}");
    }

    /// #1387: a pause is not heard: after one of two seconds, three seconds
    /// later the speech has been heard for two, and the journal says so.
    #[test]
    fn the_time_a_speech_was_paused_does_not_count_as_heard() {
        let now = Instant::now();
        let mut t = speaking(ANSWER, now);
        let s = |t: &Talk| t.speeches[0].clone();
        assert_eq!(t.heard(&Heard::Near(true), true, now + Duration::from_secs(1)), [Do::Pause(vec![1])]);
        assert_eq!(s(&t).played(now + Duration::from_secs(2)), Some(Duration::from_secs(1)), "paused: no further");
        t.heard(&Heard::Near(false), true, now + Duration::from_secs(3));
        assert_eq!(s(&t).played(now + Duration::from_secs(4)), Some(Duration::from_secs(2)));
        // Paused again: what the desktop would say again is reckoned from two seconds, not four.
        t.heard(&Heard::Near(true), true, now + Duration::from_secs(4));
        assert_eq!(t.reckoned.as_deref(), Some(resume::rest(ANSWER, Some(Duration::from_secs(2)))));
    }

    /// A desktop of an older build refuses the pause: the speech is cut off
    /// and a false interruption says the rest from a little before the
    /// place reckoned, with the same overlap — never the sentence again.
    #[test]
    fn a_desktop_that_cannot_pause_cuts_off_and_says_the_rest_with_a_short_overlap() {
        let now = Instant::now();
        let mut t = speaking(ANSWER, now);
        // About «…сборка клиента для Mac.» (its 120th character).
        let at = now + Duration::from_secs_f32(122.0 / resume::PACE);
        assert_eq!(t.heard(&Heard::Near(true), true, at), [Do::Pause(vec![1])]);
        assert_eq!(t.unpaused(at), [Do::Hush(vec![1])]);
        let again = said(&t.heard(&Heard::Near(false), true, at + Duration::from_millis(1600))).join("");
        assert!(again.starts_with("сборка клиента для Mac."), "back to the colon: {again}");
        assert!(again.ends_with("когда PR трогает его код."), "{again}");
        assert!(t.unpaused(at).is_empty(), "nothing paused any more");
    }
    /// Review 13.11: a cough over the speech paused it; the recogniser
    /// showed it as a word and took it back. The window is told the
    /// interim is empty now ([`Heard::Hearing`] with no words): nobody
    /// talks, and the speech goes on — before, it stayed paused for good.
    #[test]
    fn a_word_taken_back_by_the_recogniser_is_a_false_interruption() {
        let now = Instant::now();
        let mut t = speaking(ANSWER, now);
        let at = now + Duration::from_secs(2);
        assert_eq!(t.heard(&Heard::Near(true), true, at), [Do::Pause(vec![1])]);
        assert!(t.heard(&Heard::Hearing { text: "кхм".into(), tail: "кхм".into() }, true, at + Duration::from_millis(200)).is_empty());
        assert!(t.heard(&Heard::Near(false), true, at + Duration::from_millis(500)).is_empty(), "its words may still come");
        let out = t.heard(&Heard::Hearing { text: String::new(), tail: String::new() }, true, at + Duration::from_millis(1500));
        assert_eq!(out, [Do::Resume(vec![1])], "taken back: the speech goes on");
    }

    /// Review 13.11: a paused speech is silent. A question about the answer
    /// said over the pause, in its words, was judged echo as a whole (the
    /// speech still counted as playing) and dropped; only what came in the
    /// echo's tail after the pause may be echo.
    #[test]
    fn a_question_in_the_answers_words_said_over_its_pause_is_the_users() {
        let now = Instant::now();
        let mut t = speaking(ANSWER, now);
        let at = now + Duration::from_secs(4);
        assert_eq!(t.heard(&Heard::Near(true), true, at), [Do::Pause(vec![1])]);
        t.heard(&Heard::Hearing { text: "А на каком".into(), tail: "каком".into() }, true, at + Duration::from_millis(600));
        let q = "А на каком сервере, в виртуальной машине?";
        t.heard(&Heard::Hearing { text: q.into(), tail: "машине".into() }, true, at + Duration::from_secs(2));
        let out = t.heard(&Heard::Phrase(q.into()), true, at + Duration::from_secs(3));
        assert_eq!(super::super::tests::voiced(out), [Do::Hush(vec![1]), Do::Send(q.into())], "the user's question goes, the answer stops");
    }
}
