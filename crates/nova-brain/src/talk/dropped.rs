// SPDX-License-Identifier: FSL-1.1-ALv2
// Copyright (c) 2026 Sergey Nemesh <snemesh@gmail.com>
//! An answer the agent's CLI gave up while «Разговор» read it
//! ([`Event::Dropped`](nova_agent::Event::Dropped)): Codex starts its answer
//! over when a quick phrase's note comes into the turn, and the message it
//! was streaming is not the agent's any more (#1684). What of it waits
//! unsaid — in the chunker, or a speech not begun — is never said; it is
//! not «unheard» either, the agent never said it. What was already heard
//! stays heard: the speech playing ends where its text ends.

use super::{Do, Talk};
use crate::talk::text::Chunker;

impl Talk {
    /// The message being read was given up.
    pub(super) fn drop_reading(&mut self, out: &mut Vec<Do>) {
        let Some(reading) = self.reading.take() else { return };
        self.chunker = Chunker::default();
        let Some(ticket) = reading.ticket else {
            tracing::info!(seq = reading.seq, "talk: the answer read was given up before a word of it was said");
            return;
        };
        let Some(at) = self.speeches.iter().position(|s| s.ticket == ticket) else { return };
        if self.speeches[at].started.is_some() {
            // Heard already: it ends with what it was given.
            self.speeches[at].open = false;
            if !self.speeches[at].withheld {
                out.push(Do::Append { ticket, text: String::new(), more: false });
            }
            tracing::info!(ticket, "talk: the answer read was given up; what was heard of it stays");
            return;
        }
        let speech = self.speeches.remove(at);
        if self.quick.waiting == Some(ticket) {
            self.quick.waiting = None;
        }
        if !speech.withheld {
            out.push(Do::Hush(vec![ticket]));
        }
        tracing::info!(ticket, chars = speech.text.chars().count(), "talk: the answer read was given up; its speech is taken back unsaid");
    }
}

#[cfg(test)]
mod tests {
    use super::super::tests::{entry, finished, said, talking, text};
    use super::super::{Do, Spoke};
    use crate::Entry;
    use nova_agent::{wire::Item, Event};
    use std::time::Instant;

    fn dropped(seq: u64, id: &str) -> Entry {
        entry(seq, Item::Agent { event: Event::Dropped { id: id.into() } })
    }

    /// The window's transcript as `follow::merge` leaves it: the message's
    /// entry became the mark.
    fn taken_back(journal: &mut [Entry], seq: u64) {
        let e = journal.iter_mut().find(|e| e.seq == seq).unwrap();
        let Item::Agent { event: Event::Text { id, .. } } = &e.item else { panic!() };
        e.item = Item::Agent { event: Event::Dropped { id: id.clone() } };
    }

    /// «Проверю, почему в рев» (15.11.2026): the fragment was spoken when
    /// the next entry closed the reading.
    #[test]
    fn a_fragment_given_up_is_not_spoken() {
        let mut t = talking();
        let mut journal = vec![entry(1, Item::user("две одинаковые задачи?"))];
        t.observe(Some(7), &journal);
        journal.push(text(2, "Проверю, почему в рев"));
        assert!(said(&t.observe(Some(7), &journal)).is_empty(), "no sentence end yet");
        taken_back(&mut journal, 2);
        journal.push(dropped(3, "m2"));
        assert!(said(&t.observe(Some(7), &journal)).is_empty());
        journal.extend([text(4, "Это разные задачи."), finished(5)]);
        assert_eq!(said(&t.observe(Some(7), &journal)), ["Это разные задачи."]);
    }

    #[test]
    fn a_sentence_given_up_before_it_is_heard_is_hushed_one_heard_ends_there() {
        let mut t = talking();
        let mut journal = vec![entry(1, Item::user("что там?"))];
        t.observe(Some(7), &journal);
        journal.push(text(2, "Смотрю задачи, которые сейчас идут. Пер"));
        let out = t.observe(Some(7), &journal);
        assert_eq!(said(&out), ["Смотрю задачи, которые сейчас идут."]);
        taken_back(&mut journal, 2);
        journal.push(dropped(3, "m2"));
        let out = t.observe(Some(7), &journal);
        assert_eq!(out, [Do::Hush(vec![1])], "not begun: taken back unsaid");

        journal.push(entry(4, Item::user("а ещё?")));
        t.observe(Some(7), &journal);
        journal.push(text(5, "Сейчас открою обе задачи и сравню. Втор"));
        assert_eq!(said(&t.observe(Some(7), &journal)), ["Сейчас открою обе задачи и сравню."]);
        t.spoke(2, &Spoke::Started, Instant::now());
        taken_back(&mut journal, 5);
        journal.push(dropped(6, "m5"));
        let out = t.observe(Some(7), &journal);
        assert_eq!(said(&out), ["+|"], "heard: it ends, «Втор» is never said: {out:?}");
    }
}
