// SPDX-License-Identifier: FSL-1.1-ALv2
// Copyright (c) 2026 Sergey Nemesh <snemesh@gmail.com>
//! The journal talked to read anew from its start (#1397): the service came
//! back from a restart with fewer entries than the window had, so its new
//! entries reuse seqs the conversation already counted. What talk keeps by
//! seq — how much of each text went to speech, the turn ends handled, the
//! last seq, the quick phrase's marks — would skip the start of new
//! answers or whole ones, and ignore the ends of turns; it starts over,
//! and what the journal has now is history, never spoken again.

use super::{Do, Talk};

impl Talk {
    /// The journal followed starts again from its first entry; `now_ms`:
    /// the clock, for what is history. The answer being read ends with
    /// what it has.
    pub fn rewound(&mut self, now_ms: i64) -> Vec<Do> {
        if !self.on {
            return Vec::new();
        }
        tracing::info!(last_seq = self.last_seq, "talk: the journal talked to starts over: what it has is history");
        let mut out = Vec::new();
        if self.reading.is_some() {
            self.close_reading(&mut out);
        }
        self.since_ms = self.since_ms.max(now_ms);
        self.asked_over();
        // The cards are weighed by seq too: weighed anew, those of the new journal that wait are told ([`super::waited`]).
        (self.cards, self.ask) = Default::default();
        self.fed.clear();
        self.finished.clear();
        self.last_seq = 0;
        // Muted until the user's next message: any of the new journal is.
        if self.muted_after.is_some() {
            self.muted_after = Some(0);
        }
        // What the pause left unspoken is before `since_ms` now.
        self.unheld_after = None;
        (self.quick.asked, self.quick.answered, self.quick.overtaken) = (0, 0, 0);
        out
    }
}

#[cfg(test)]
mod tests {
    use super::super::tests::{entry, finished, said, talking, text};
    use super::super::{Item, Phase};
    use crate::Entry;
    use super::*;

    /// #1397: the window counted the journal up to seq 6; the service came
    /// back with fewer entries, and its next answer and turn end took
    /// seqs 5 and 6 again.
    #[test]
    fn a_journal_read_anew_is_history_and_its_new_seqs_are_spoken() {
        let mut t = talking();
        let mut journal = vec![text(5, "Первый ответ."), finished(6)];
        assert_eq!(said(&t.observe(Some(7), &journal)), ["Первый ответ."]);
        let later = |mut e: Entry, at: i64| {
            e.at = at;
            e
        };
        assert!(t.rewound(5_000).is_empty(), "nothing was being read");
        // Read anew: what the service still has (before the rewind), then the new answer.
        journal = vec![later(entry(3, Item::user("Первый вопрос")), 1_500)];
        assert!(t.observe(Some(7), &journal).is_empty(), "history is not spoken again");
        journal.push(later(entry(4, Item::user("Второй вопрос")), 5_005));
        journal.push(later(text(5, "Новый ответ."), 5_010));
        journal.push(later(finished(6), 5_020));
        assert_eq!(said(&t.observe(Some(7), &journal)), ["Новый ответ."], "seq 5 was counted before the restart: new now");
        assert!(t.finished.contains(&6) && t.reading.is_none(), "the turn's end counts, the answer closed");
        assert_ne!(t.phase(false), Phase::Off);
    }

    /// The cards are weighed by seq as well: one that takes a seq counted
    /// before the restart is news, and is told.
    #[test]
    fn a_card_at_a_seq_counted_before_the_restart_is_told() {
        use crate::{Approval, Event, Tool};
        let mut t = talking();
        t.observe(Some(7), &[text(5, "Первый ответ."), finished(6)]);
        t.rewound(5_000);
        let ask = Approval { id: "a1".into(), tool: Tool::Command { command: "ls".into(), cwd: None }, reason: None };
        let mut card = entry(5, Item::Agent { event: Event::Approval(ask) });
        card.at = 5_010;
        assert_eq!(said(&t.observe(Some(7), &[card])), [super::super::approval()]);
    }

    /// Review 14.11: the cards kept counting by the old seqs: a card at seq
    /// 5 after the rewind was taken for one weighed already, never read.
    #[test]
    fn a_card_at_a_reused_seq_is_announced() {
        use crate::{Approval, Event, Tool};
        let mut t = talking();
        let card = |seq, id: &str| entry(seq, Item::Agent { event: Event::Approval(Approval { id: id.into(), tool: Tool::Command { command: "ls".into(), cwd: None }, reason: None }) });
        assert_eq!(said(&t.observe(Some(7), &[card(6, "a1")])), [super::super::approval()]);
        t.rewound(5_000);
        let mut fresh = card(5, "a1");
        fresh.at = 5_010;
        assert_eq!(said(&t.observe(Some(7), &[fresh])), [super::super::approval()], "the CLI's first card again, at seq 5");
    }

    #[test]
    fn talk_off_has_nothing_to_rewind() {
        let mut t = Talk::default();
        assert!(t.rewound(1).is_empty());
    }
}
