// SPDX-License-Identifier: FSL-1.1-ALv2
// Copyright (c) 2026 Sergey Nemesh <snemesh@gmail.com>
//! A journal made whole at once from a CLI's session read back
//! ([`nova_agent::history::past`]): the chat of a session continued from
//! the history, written before anything new is.
//!
//! The entries are as streaming would have made them: from seq 1, pieces
//! of one kind and id one after another joined into one entry, big items
//! cut ([`super::cap::item`]). Tool output comes already short
//! ([`nova_agent::history::past::OUTPUT_KEPT`]), so nothing spills to a
//! file of its own.

use super::cap;
use nova_agent::wire::{Entry, Item};

/// `items` (with the time each was said) as journal entries, and their
/// lines for the file.
pub fn made(items: Vec<(i64, Item)>) -> (Vec<Entry>, String) {
    let mut entries: Vec<Entry> = Vec::new();
    for (at, mut item) in items {
        let key = |i: &Item| i.piece().map(|(kind, id, _)| (kind, id.to_string()));
        if let Some(last) = entries.last_mut().filter(|last| key(&item).is_some() && key(&item) == key(&last.item)) {
            if let Some((_, _, more)) = item.piece() {
                last.item.extend(more);
            }
            continue;
        }
        cap::item(&mut item);
        entries.push(Entry { seq: entries.len() as u64 + 1, at, item });
    }
    let mut lines = String::new();
    for entry in &entries {
        match serde_json::to_string(entry) {
            Ok(line) => {
                lines.push_str(&line);
                lines.push('\n');
            }
            Err(err) => tracing::warn!(%err, seq = entry.seq, "past entry not written"),
        }
    }
    (entries, lines)
}

#[cfg(test)]
mod tests {
    use super::*;
    use nova_agent::Event;

    #[test]
    fn pieces_join_and_seqs_count_from_one() {
        let text = |id: &str, d: &str| Item::Agent { event: Event::Text { id: id.into(), delta: d.into() } };
        let (entries, lines) = made(vec![(1, Item::user("привет")), (2, text("m", "Здрав")), (3, text("m", "ствуйте")), (4, text("n", "ещё"))]);
        assert_eq!(entries.iter().map(|e| e.seq).collect::<Vec<_>>(), [1, 2, 3]);
        assert_eq!(entries[1], Entry { seq: 2, at: 2, item: text("m", "Здравствуйте") });
        let dir = super::super::tests::scratch();
        std::fs::create_dir_all(&dir).unwrap();
        std::fs::write(dir.join("1.jsonl"), lines).unwrap();
        assert_eq!(super::super::read(&dir.join("1.jsonl")), entries, "the lines read back as written");
        std::fs::remove_dir_all(dir).unwrap();
    }
}
