// SPDX-License-Identifier: FSL-1.1-ALv2
// Copyright (c) 2026 Sergey Nemesh <snemesh@gmail.com>
//! An answer's speech the voice closed itself (nothing came for a while,
//! #1386) while more text was on its way to it: the desktop refuses that
//! text ([`super::link::Input::Unsaid`]) once the speech has ended, and
//! the conversation says it anew instead of losing it.

use super::{Do, Talk};

impl Talk {
    /// Text `text` sent to speech `ticket` came after the voice closed it:
    /// it opens the answer's next speech, goes before one not given to the
    /// voice yet, or is said on its own. Nothing of a speech hushed since.
    pub fn unsaid(&mut self, ticket: u64, text: &str, more: bool) -> Vec<Do> {
        let text = text.trim();
        if self.closed != Some(ticket) || text.is_empty() || self.broken || self.held || self.muted_after.is_some() {
            return Vec::new();
        }
        tracing::info!(ticket, more, chars = text.chars().count(), "talk: text after the speech's end is said anew");
        let mut out = Vec::new();
        let next = self.reading.as_ref().map(|r| r.ticket);
        match next {
            // The answer goes on: its next speech begins with this.
            Some(None) => {
                self.next_ticket += 1;
                let new = self.next_ticket;
                if let Some(r) = self.reading.as_mut() {
                    r.ticket = Some(new);
                }
                self.open_speech(new, text.to_string(), true, &mut out);
                self.speech_is_answer(new);
            }
            // Its next speech waits for the user: this goes first in it.
            Some(Some(t)) if self.speeches.iter().any(|s| s.ticket == t && s.withheld) => {
                if let Some(s) = self.speeches.iter_mut().find(|s| s.ticket == t) {
                    s.text = format!("{text} {}", s.text);
                }
            }
            // Said on its own, after what is queued.
            _ => {
                self.next_ticket += 1;
                let new = self.next_ticket;
                self.open_speech(new, text.to_string(), false, &mut out);
                self.speech_is_answer(new);
            }
        }
        out
    }

    /// Speech `ticket` says the answer: cut off, what of it was not heard is told ([`super::unheard`]).
    fn speech_is_answer(&mut self, ticket: u64) {
        if let Some(s) = self.speeches.iter_mut().find(|s| s.ticket == ticket) {
            s.answer = true;
        }
    }
}

#[cfg(test)]
mod tests {
    use super::super::tests::{entry, said, talking, text};
    use super::super::{SpeechEnd, Spoke};
    use super::*;
    use crate::Item;
    use std::time::Instant;

    /// Talk reading an answer whose speech (ticket 1) the voice closed and
    /// played out; `Do::Append`s on their way to it.
    fn closed_while_appending() -> (Talk, Vec<crate::Entry>) {
        let mut t = talking();
        let mut journal = vec![entry(1, Item::user("Собери проект"))];
        t.observe(Some(7), &journal);
        journal.push(text(2, "Запускаю сборку, это займёт пару минут. Готово"));
        assert_eq!(said(&t.observe(Some(7), &journal)), ["Запускаю сборку, это займёт пару минут."]);
        journal[1] = text(2, "Запускаю сборку, это займёт пару минут. Готово, всё собралось без ошибок. Ещё");
        let out = t.observe(Some(7), &journal);
        assert!(matches!(&out[..], [Do::Append { ticket: 1, .. }]), "{out:?}");
        t.spoke(1, &Spoke::Started, Instant::now());
        t.spoke(1, &Spoke::Ended(SpeechEnd::Done), Instant::now());
        (t, journal)
    }

    /// Review 13.11: the voice closed the speech and its end came before the
    /// refusal of text already sent to it: the text was lost.
    #[test]
    fn text_refused_after_the_speech_ended_opens_the_next_speech() {
        let (mut t, mut journal) = closed_while_appending();
        let out = t.unsaid(1, " Готово, всё собралось без ошибок.", true);
        assert_eq!(out, [Do::Speak { ticket: 2, text: "Готово, всё собралось без ошибок.".into(), more: true }]);
        journal[1] = text(2, "Запускаю сборку, это займёт пару минут. Готово, всё собралось без ошибок. Ещё проверил тесты.");
        journal.push(super::super::tests::finished(3));
        let out = t.observe(Some(7), &journal);
        assert_eq!(said(&out), ["+ Ещё проверил тесты.|"], "the answer goes on in that speech");
    }

    /// Review 14.11: the speech said anew was no answer's: cut off by the
    /// user's words, the agent was never told its rest went unheard.
    #[test]
    fn what_is_said_anew_and_cut_off_is_told_unheard() {
        let (mut t, _) = closed_while_appending();
        t.unsaid(1, " Готово, всё собралось без ошибок.", true);
        let now = Instant::now();
        t.spoke(2, &Spoke::Started, now);
        let out = t.heard(&super::super::Heard::Phrase("А тесты прошли?".into()), true, now);
        let told: Vec<&str> = out.iter().filter_map(|d| if let Do::Unheard { text, .. } = d { Some(text.as_str()) } else { None }).collect();
        assert!(told.iter().any(|t| t.contains("Готово, всё собралось")), "{out:?}");
    }

    #[test]
    fn nothing_of_a_hushed_speech_is_said_anew() {
        let (mut t, _) = closed_while_appending();
        t.heard(&super::super::Heard::Phrase("Стоп".into()), true, Instant::now());
        assert!(t.unsaid(1, " Готово, всё собралось без ошибок.", true).is_empty());
        assert!(t.unsaid(9, " Чужое.", false).is_empty(), "not the speech the voice closed");
    }
}
