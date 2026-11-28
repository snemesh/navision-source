// SPDX-License-Identifier: FSL-1.1-ALv2
// Copyright (c) 2026 Sergey Nemesh <snemesh@gmail.com>
//! The journal's tail: what waits in memory for the agent's text to end
//! ([`super::Journal::push`]), on disk meanwhile so that a crash does not
//! lose it.
//!
//! A waiting entry is a line of its own kind, `{"held":{…entry…}}`, written
//! after the latest copy of the text it waits for, with the seq it will
//! get. It is no entry to a reader that does not know it (an older service,
//! an agent's `jq`): such a reader skips the line and sees the journal as it
//! was before these lines. When the text ends, the entry is written as any
//! other and the waiting line is moot.
//!
//! Read back ([`Reader`]), a waiting line counts only if the journal never
//! got that seq as an entry: the service stopped mid-text. Then it is an
//! entry, after the text, in the order it came.

use nova_agent::wire::Entry;
use serde::{Deserialize, Serialize};

#[derive(Serialize)]
struct Line<'a> {
    held: &'a Entry,
}

#[derive(Deserialize)]
struct Held {
    held: Entry,
}

/// The line that keeps `entry` while it waits.
pub fn line(entry: &Entry) -> Option<String> {
    match serde_json::to_string(&Line { held: entry }) {
        Ok(mut line) => {
            line.push('\n');
            Some(line)
        }
        Err(err) => {
            tracing::warn!(%err, seq = entry.seq, "cannot write a held journal entry");
            None
        }
    }
}

/// The seq a journal line has, an entry's or a waiting one's (`true`).
fn seq(line: &str) -> Option<(u64, bool)> {
    #[derive(Deserialize)]
    struct Seq {
        seq: u64,
    }
    #[derive(Deserialize)]
    struct HeldSeq {
        held: Seq,
    }
    serde_json::from_str::<Seq>(line).map(|s| (s.seq, false)).or_else(|_| serde_json::from_str::<HeldSeq>(line).map(|h| (h.held.seq, true))).ok()
}

/// The last seq a journal gave, from its `lines` read newest first: its last entry's, or a higher one of a line
/// that waits beside it. The service may stop between the text's last copy and the entries that waited behind it
/// ([`super::Journal::flush`]): the file then ends with the text, a seq lower than the waiting lines before it,
/// and the next entry must not take theirs — read back, it would stand for them and they would be gone.
/// `true`: sure; `false`: these lines do not reach back to the entry before the last one, where its waiting
/// lines begin (they are written again after each copy of the text) — earlier lines may still raise it.
pub fn last_seq<'a>(lines: impl Iterator<Item = &'a str>) -> Option<(u64, bool)> {
    let (mut last, mut entries) = (None::<u64>, 0);
    for (seq, waits) in lines.filter_map(seq) {
        if !waits {
            entries += 1;
            if entries == 2 {
                break;
            }
        }
        last = Some(last.map_or(seq, |l| l.max(seq)));
    }
    last.map(|seq| (seq, entries == 2))
}

/// A journal's lines put together as its entries.
#[derive(Default)]
pub struct Reader {
    out: Vec<Entry>,
    /// The waiting lines read since the entry they wait for, by seq.
    waiting: Vec<Entry>,
}

impl Reader {
    pub fn line(&mut self, line: &str) {
        if let Ok(entry) = serde_json::from_str::<Entry>(line) {
            // An entry past the one the lines waited for: those it does not
            // reach were never written as entries.
            if self.out.last().is_none_or(|last| entry.seq > last.seq) {
                self.settle(entry.seq);
            }
            super::push_read(&mut self.out, entry);
        } else if let Ok(Held { held }) = serde_json::from_str::<Held>(line) {
            // Written again after each copy of the text: the later copy.
            match self.waiting.iter_mut().find(|w| w.seq == held.seq) {
                Some(waiting) => *waiting = held,
                None => self.waiting.push(held),
            }
        }
    }

    /// The waiting lines before seq `before` become entries; the others
    /// were written as entries after their text ended.
    fn settle(&mut self, before: u64) {
        let mut waiting = std::mem::take(&mut self.waiting);
        waiting.sort_by_key(|w| w.seq);
        for entry in waiting {
            if entry.seq < before && self.out.last().is_none_or(|last| entry.seq > last.seq) {
                self.out.push(entry);
            }
        }
    }

    pub fn finish(mut self) -> Vec<Entry> {
        self.settle(u64::MAX);
        self.out
    }
}

#[cfg(test)]
mod tests {
    use super::*;
    use nova_agent::{wire::Item, Event};

    fn text(seq: u64, delta: &str) -> String {
        serde_json::to_string(&Entry { seq, at: 0, item: Item::Agent { event: Event::Text { id: "m".into(), delta: delta.into() } } }).unwrap()
    }
    fn user(seq: u64, text: &str) -> Entry {
        Entry { seq, at: 0, item: Item::user(text) }
    }
    fn entry(e: &Entry) -> String {
        serde_json::to_string(e).unwrap()
    }
    fn read(lines: &[String]) -> Vec<Entry> {
        let mut reader = Reader::default();
        lines.iter().for_each(|l| reader.line(l));
        reader.finish()
    }

    #[test]
    fn a_waiting_line_is_an_entry_only_when_the_journal_stopped_before_it_was_written() {
        let (a, b) = (user(2, "а"), user(3, "б"));
        let held = |e: &Entry| line(e).unwrap();
        // Stopped mid-text: both come after the latest copy of the text.
        let stopped = read(&[text(1, "Нач"), held(&a), text(1, "Начало"), held(&a), held(&b)]);
        assert_eq!(stopped.iter().map(|e| e.seq).collect::<Vec<_>>(), [1, 2, 3]);
        assert_eq!((&stopped[1], &stopped[2]), (&a, &b));
        assert_eq!(stopped[0].item.piece().unwrap().2, "Начало", "the text is not cut by them");
        // The text ended and they were written as entries: once each.
        let ended = read(&[text(1, "Нач"), held(&a), text(1, "Начало."), entry(&a), entry(&user(3, "дальше"))]);
        assert_eq!(ended, [serde_json::from_str(&text(1, "Начало.")).unwrap(), a.clone(), user(3, "дальше")]);
        // Stopped, started again and went on from after them.
        let went_on = read(&[text(1, "Нач"), held(&a), held(&b), entry(&user(4, "снова"))]);
        assert_eq!(went_on.iter().map(|e| e.seq).collect::<Vec<_>>(), [1, 2, 3, 4]);
    }

    #[test]
    fn a_reader_that_does_not_know_the_line_skips_it() {
        let held = line(&user(2, "а")).unwrap();
        assert!(serde_json::from_str::<Entry>(&held).is_err(), "no entry to an older service");
        assert_eq!((seq(&held), seq(&text(5, "x")), seq("{\"seq\":4,\"at")), (Some((2, true)), Some((5, false)), None));
    }
    #[test]
    fn the_last_seq_counts_the_lines_that_wait_beside_the_last_entry() {
        let held = |seq| line(&user(seq, "а")).unwrap();
        let last = |lines: &[String]| last_seq(lines.iter().rev().map(String::as_str));
        // Stopped after the text's last copy: the waiting lines before it are higher.
        assert_eq!(last(&[text(1, "x"), text(2, "Нач"), held(3), held(4), text(2, "Начало")]), Some((4, true)));
        // Written as entries since: the last entry's own.
        assert_eq!(last(&[text(2, "Нач"), held(3), text(2, "Начало"), entry(&user(3, "а")), entry(&user(4, "б"))]), Some((4, true)));
        // These lines do not reach back to the entry before: not sure yet.
        assert_eq!(last(&[held(3), text(2, "Начало")]), Some((3, false)));
        assert_eq!(last(&["{\"seq\":4,\"at".to_string()]), None);
    }
}
