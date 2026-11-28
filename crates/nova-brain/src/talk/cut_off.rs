// SPDX-License-Identifier: FSL-1.1-ALv2
// Copyright (c) 2026 Sergey Nemesh <snemesh@gmail.com>
//! An answer the window was killed in the middle of saying (#1709). A
//! window that crashes, or that an install kills and opens again, says
//! nothing on its way out: the speech breaks off, and the agent believes
//! the person heard its answer. The window that resumes the talk
//! (`talk/keep.rs`) takes the journal from before as history and says none
//! of it again — rightly, but the agent must know what to give back in words.
//!
//! So whenever an answer is being said, the file that keeps the talk names
//! where it begins in the journal ([`Talk::speaking_answer`], written when
//! that changes: once as the answer starts, once as its speech is over).
//! The window that comes back with that mark still in the file tells the
//! service the answer from there to the next message was not heard
//! ([`Talk::tell_cut_off`], [`Do::Unheard`] cut: its start may have been
//! heard) once the transcript it follows has that entry. How far the dead
//! window's voice got nobody knows any more: its voice died with it.

use super::{is_silent, Do, Talk};
use crate::Entry;
use nova_agent::{wire::Item, Event};

impl Talk {
    /// The journal entry the answer being said begins at: none once no
    /// speech of an answer is queued or heard.
    pub fn speaking_answer(&mut self) -> Option<u64> {
        if self.speeches.iter().any(|s| s.answer) {
            let from = self.reading.as_ref().map_or(self.last_seq, |r| r.seq);
            self.answer_from.get_or_insert(from);
        } else {
            // No speech of an answer queued or heard: over, though its entry may stay open until something comes after
            // it (check-talk-restart). Text not yet a sentence is a moment away from a speech: not worth a write.
            self.answer_from = None;
        }
        self.answer_from
    }

    /// A window before this one was killed saying session `session`'s
    /// answer from entry `seq` on: it is told unheard once seen.
    pub fn cut_off(&mut self, session: u64, seq: u64) {
        tracing::info!(session, seq, "talk: the window before was killed mid-answer: it is told unheard");
        self.cut_off = Some((session, seq));
    }

    /// The answer a killed window was saying, once the transcript of its
    /// session has it: what it wrote from there until the next message.
    pub(super) fn tell_cut_off(&mut self, transcript: &[Entry], out: &mut Vec<Do>) {
        let Some((session, seq)) = self.cut_off else { return };
        // The window back may follow another session first (a dispatcher before its secretary is known): it waits for
        // that one's; talk turned off forgets it with the rest.
        if self.session != Some(session) {
            return;
        }
        // Not read back yet: the next look has it.
        let Some(at) = transcript.iter().position(|e| e.seq == seq) else { return };
        self.cut_off = None;
        let text = transcript[at..]
            .iter()
            .take_while(|e| e.seq == seq || !matches!(e.item, Item::User { .. }))
            .filter_map(|e| match &e.item {
                Item::Agent { event: Event::Text { delta, .. } } => Some(delta.trim()),
                _ => None,
            })
            .filter(|t| !t.is_empty() && !is_silent(t))
            .collect::<Vec<_>>()
            .join(" ");
        if text.is_empty() {
            return;
        }
        tracing::info!(session, seq, chars = text.chars().count(), "talk: the answer a killed window was saying is told unheard");
        out.push(Do::Unheard { text, cut: true, rest: false });
    }
}

#[cfg(test)]
mod tests {
    use super::super::tests::{entry, finished, talking, text};
    use super::super::{SpeechEnd, Spoke};
    use super::*;
    use std::time::Instant;

    fn unheard(out: &[Do]) -> Vec<String> {
        out.iter().filter_map(|d| if let Do::Unheard { text, cut: true, rest: false } = d { Some(text.clone()) } else { None }).collect()
    }

    #[test]
    fn the_answer_being_said_is_named_until_its_speech_is_over() {
        let mut t = talking();
        assert_eq!(t.speaking_answer(), None);
        let journal = vec![entry(1, Item::user("что нового?")), text(2, "Сборка зелёная. Тесты прошли."), finished(3)];
        t.observe(Some(7), &journal);
        assert_eq!(t.speaking_answer(), Some(2), "the turn is over, its speech is not: said from entry 2");
        let now = Instant::now();
        let tickets: Vec<u64> = t.speeches.iter().map(|s| s.ticket).collect();
        assert!(!tickets.is_empty());
        for ticket in tickets {
            t.spoke(ticket, &Spoke::Started, now);
            t.spoke(ticket, &Spoke::Ended(SpeechEnd::Done), now);
        }
        assert_eq!(t.speaking_answer(), None, "heard whole: nothing to tell");
    }

    #[test]
    fn a_window_back_after_being_killed_mid_answer_tells_it_unheard_once() {
        let mut t = Talk::default();
        t.resumed(5_000, false);
        t.cut_off(7, 2);
        let journal = vec![
            entry(1, Item::user("что нового?")),
            text(2, "Сборка зелёная."),
            text(3, "Задача про звук ждёт вашего ответа."),
            finished(4),
            entry(5, Item::user("дальше")),
            text(6, "Хорошо."),
        ];
        assert!(unheard(&t.observe(Some(7), &[])).is_empty(), "the transcript is not read back yet");
        let out = t.observe(Some(7), &journal);
        assert_eq!(unheard(&out), ["Сборка зелёная. Задача про звук ждёт вашего ответа."], "to the next message, not past it");
        assert!(unheard(&t.observe(Some(7), &journal)).is_empty(), "once");
        assert_eq!(t.speaking_answer(), None, "history is not said again");
    }

    #[test]
    fn it_waits_for_its_own_session_and_talk_off_forgets_it() {
        let mut t = Talk::default();
        t.resumed(5_000, false);
        t.cut_off(7, 2);
        assert!(unheard(&t.observe(Some(9), &[text(2, "Чужой ответ.")])).is_empty(), "another session's entry 2 is not it");
        assert_eq!(unheard(&t.observe(Some(7), &[text(2, "Сборка зелёная.")])), ["Сборка зелёная."], "its own, once followed");
        let mut t = Talk::default();
        t.resumed(5_000, false);
        t.cut_off(7, 2);
        t.toggle(6_000);
        t.toggle(7_000);
        assert!(unheard(&t.observe(Some(7), &[text(2, "Сборка зелёная.")])).is_empty(), "off and on: forgotten");
    }
}
