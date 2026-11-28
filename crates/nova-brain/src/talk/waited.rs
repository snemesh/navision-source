// SPDX-License-Identifier: FSL-1.1-ALv2
// Copyright (c) 2026 Sergey Nemesh <snemesh@gmail.com>
//! Cards that waited before the talk began. What the journal has from
//! before `since_ms` is history: its answers are never spoken. Its cards
//! are not — an agent that asked for permission stands still until it is
//! answered, however long ago it asked.
//!
//! #1550: the window restarted under a voice talk (an install, a crash,
//! NovaOS restarting) and resumed it with `since_ms` at that moment; the
//! card that waited from before was history, never announced, and a «да»
//! went to the blocked agent as text. Turning the talk on, or talking with
//! another chat, while a card waits was the same. Now the cards of the
//! whole journal are weighed as they always were after `since_ms`: one
//! that still waits is announced, and a server's question is read whole —
//! a «да» counts only after that reading was heard ([`super::consent`]):
//! a card seen before the window restarted is never taken as heard.

use super::Talk;
use crate::{Approval, Entry, Event, Item};

impl Talk {
    /// The entries of the journal from before the talk began: the cards
    /// among them that still wait are weighed, the rest stays history.
    pub(super) fn weigh_before(&mut self, history: &[Entry]) {
        // Weighed once: the journal is observed again and again.
        let from = history.partition_point(|e| self.cards.weighed(e.seq));
        for e in &history[from..] {
            self.last_seq = self.last_seq.max(e.seq);
            let announce = self.cards.announce(e);
            match &e.item {
                Item::Agent { event: Event::Approval(a) } if announce => self.card_came(a, e.seq, true),
                Item::Answered { approval, .. } | Item::Agent { event: Event::Withdrawn { approval } } => self.asked_answered(approval, e.seq),
                Item::Agent { event: Event::TurnFinished { .. } | Event::Exited { .. } } => self.asked_ended(e.seq),
                _ => {}
            }
        }
    }

    /// Card `a` at entry `seq` is to be announced; `before`: it waited from
    /// before the talk began. A server's own question is read whole, and
    /// answered aloud ([`super::consent`]) — but not here: it is kept unread
    /// and read at the end of the look ([`Self::announce_owed`]), once the
    /// entries after it in the same look are weighed. Read at its own entry,
    /// a card answered a few entries later was read anyway: 15.11 the talk
    /// turned on six minutes after «Да. Да.» to `tg` and read «Отправить в …
    /// от вашего имени?» again, an old question out of nowhere. One that
    /// waited from before is read with a word that it still waits, so it
    /// is not taken for news. Any other card is owed its phrase, now or once
    /// it can be said ([`super::asks`]).
    pub(super) fn card_came(&mut self, a: &Approval, seq: u64, before: bool) {
        if let Some(q) = nova_agent::elicit::read(&a.tool).map(|q| q.message) {
            let q = match before {
                true => crate::words::talk::still_waits(q),
                false => q.to_string(),
            };
            self.ask_unread(&a.id, seq, &q);
        }
    }
}

#[cfg(test)]
mod tests {
    use super::super::{approval, Heard, Spoke, SpeechEnd};
    use super::super::{Do, Talk};
    use crate::{Approval, Entry, Event, Item, Tool};
    use nova_agent::{elicit, Decision};
    use serde_json::json;
    use std::time::{Duration, Instant};

    const QUESTION: &str = "Отправить в «Избранное» от вашего имени?\n\nпроверка связи";
    /// The window restarted at this moment of the clock; the card came before it.
    const RESTARTED: i64 = 100;

    fn entry(seq: u64, at: i64, item: Item) -> Entry {
        Entry { seq, at, item }
    }

    fn server_card(id: &str) -> Item {
        let schema = json!({"type": "object", "properties": {"confirm": {"type": "boolean"}}});
        let (tool, _) = elicit::confirmation("tg", QUESTION, "form", &schema).unwrap();
        Item::Agent { event: Event::Approval(Approval { id: id.into(), tool, reason: None }) }
    }

    fn command_card(id: &str) -> Item {
        Item::Agent { event: Event::Approval(Approval { id: id.into(), tool: Tool::Command { command: "sudo apt install x".into(), cwd: None }, reason: None }) }
    }

    /// The journal before the restart: the user asked, a text was answered, a server's card waits.
    fn journal(card: Item) -> Vec<Entry> {
        vec![
            entry(1, 10, Item::user("напиши в Избранное")),
            entry(2, 20, Item::Agent { event: Event::Text { id: "m".into(), delta: "Сейчас отправлю.".into() } }),
            entry(3, 30, card),
        ]
    }

    fn speaks(out: &[Do]) -> Vec<(u64, String)> {
        out.iter().filter_map(|d| if let Do::Speak { ticket, text, .. } = d { Some((*ticket, text.clone())) } else { None }).collect()
    }

    fn heard_whole(t: &mut Talk, ticket: u64, at: &mut Instant) {
        t.spoke(ticket, &Spoke::Started, *at);
        *at += Duration::from_secs(5);
        t.spoke(ticket, &Spoke::Ended(SpeechEnd::Done), *at);
        *at += Duration::from_secs(3);
    }

    /// #1550: a server's question that waited when the window restarted
    /// is read once the talk resumes — not taken as heard — and a «да»
    /// counts only after it was read whole; the answers before stay history.
    #[test]
    fn a_question_that_waited_over_a_restart_is_read_and_a_yes_counts_only_after() {
        let log = journal(server_card("e1"));
        let mut t = Talk::default();
        t.resumed(RESTARTED, false);
        let out = t.observe(Some(7), &log);
        let read = speaks(&out);
        let waits = crate::words::talk::still_waits(QUESTION);
        assert_eq!(read.iter().map(|(_, s)| s.as_str()).collect::<Vec<_>>(), [waits.as_str()], "the question read as still waiting, the old answer not: {out:?}");
        let mut at = Instant::now();
        let out = t.heard(&Heard::Phrase("Да.".into()), true, at);
        assert!(!out.iter().any(|d| matches!(d, Do::AnswerAloud { .. })), "not heard yet, a yes allows nothing: {out:?}");
        // Read again for that «да», then heard whole: the next «да» answers the card.
        let again = speaks(&out).last().map(|(t, _)| *t).unwrap_or(read[0].0);
        heard_whole(&mut t, again, &mut at);
        let out = t.heard(&Heard::Phrase("Да, отправляй.".into()), true, at);
        assert_eq!(out, [Do::AnswerAloud { approval: "e1".into(), seq: 3, decision: Decision::Allow, heard: "Да, отправляй.".into() }]);
    }

    /// Any other card that waited is announced; one answered before the restart is not.
    #[test]
    fn a_card_that_waited_over_a_restart_is_announced_and_an_answered_one_is_not() {
        let mut t = Talk::default();
        t.resumed(RESTARTED, false);
        let out = t.observe(Some(7), &journal(command_card("c1")));
        assert_eq!(speaks(&out).iter().map(|(_, s)| s.as_str()).collect::<Vec<_>>(), [approval()]);

        let mut log = journal(command_card("c1"));
        log.push(entry(4, 40, Item::Answered { approval: "c1".into(), decision: Decision::Allow }));
        let mut t = Talk::default();
        t.resumed(RESTARTED, false);
        assert!(speaks(&t.observe(Some(7), &log)).is_empty(), "answered: nothing waits");
    }

    /// Resumed with the microphone paused: nothing is said, and the
    /// question is read once the microphone is back.
    #[test]
    fn a_question_that_waited_is_read_when_a_paused_microphone_is_back() {
        let log = journal(server_card("e1"));
        let mut t = Talk::default();
        t.resumed(RESTARTED, true);
        assert!(speaks(&t.observe(Some(7), &log)).is_empty(), "paused: nothing said");
        let out = [t.mic_on(), t.observe(Some(7), &log)].concat();
        assert_eq!(speaks(&out).last().map(|(_, s)| s.as_str()), Some(crate::words::talk::still_waits(QUESTION).as_str()), "{out:?}");
    }

    /// 15.11 (chat 195): the user said «Да. Да.» to `tg`'s question, turned
    /// the talk off and on six minutes later — and the answered question was
    /// read again: it was read at its own entry, before the answer a few
    /// entries later was weighed. The same for a turn over since (the CLI's
    /// question went with it), and in one look of a talk already on.
    #[test]
    fn a_question_answered_or_gone_later_in_the_same_look_is_not_read() {
        let answered = Item::Answered { approval: "e1".into(), decision: Decision::Allow };
        let over = Item::Agent { event: Event::TurnFinished { ok: true, error: None } };
        for (name, after) in [("answered", answered), ("its turn over", over)] {
            let mut log = journal(server_card("e1"));
            log.push(entry(4, 40, Item::Agent { event: Event::Text { id: "n".into(), delta: "Отправила.".into() } }));
            log.push(entry(5, 50, after));
            let mut t = Talk::default();
            t.resumed(RESTARTED, false);
            assert!(speaks(&t.observe(Some(7), &log)).is_empty(), "{name} before the talk began: nothing read");
            // Turned on with the whole journal after `since_ms`: one look brings the card and its end.
            let mut t = Talk::default();
            t.resumed(0, false);
            let out = t.observe(Some(7), &log);
            assert!(!speaks(&out).iter().any(|(_, s)| s.contains("Отправить в")), "{name} in the same look: not read: {out:?}");
        }
    }

    /// A question that comes while the talk is on is read as it comes, with
    /// no word of waiting: it is news.
    #[test]
    fn a_question_that_comes_during_the_talk_is_read_plainly() {
        let mut t = Talk::default();
        t.resumed(0, false);
        let mut log = journal(Item::user("ещё"));
        assert!(!speaks(&t.observe(Some(7), &log)).iter().any(|(_, s)| s.contains("Отправить в")));
        log.push(entry(4, 40, server_card("e2")));
        let out = t.observe(Some(7), &log);
        assert_eq!(speaks(&out).last().map(|(_, s)| s.as_str()), Some(QUESTION), "{out:?}");
    }
}
