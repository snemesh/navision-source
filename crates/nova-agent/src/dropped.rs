// SPDX-License-Identifier: FSL-1.1-ALv2
// Copyright (c) 2026 Sergey Nemesh <snemesh@gmail.com>
//! A message the agent's CLI gave up ([`Event::Dropped`]) taken back from
//! a journal's entries: its text entries become that mark, keeping their
//! seq, so nothing shows, speaks or reads it as said — the window's
//! transcript (`nova-brain`'s `follow::merge`) and the service's journal,
//! in memory and read back from disk (`nova-agentd`'s `journal`), alike.
//! The lines on disk stay as written: the mark after them takes them back
//! each time they are read.

use crate::{
    wire::{Entry, Item},
    Event,
};

/// The message `item` gives up, if it is an [`Event::Dropped`].
pub fn of(item: &Item) -> Option<&str> {
    match item {
        Item::Agent { event: Event::Dropped { id } } => Some(id),
        _ => None,
    }
}

/// Take back from `entries` the text of the message `mark` gives up;
/// true when there was some.
pub fn take_back(entries: &mut [Entry], mark: &Item) -> bool {
    let Some(id) = of(mark) else { return false };
    let mut took = false;
    for e in entries.iter_mut().rev() {
        if matches!(&e.item, Item::Agent { event: Event::Text { id: of, .. } } if of == id) {
            e.item = mark.clone();
            took = true;
        }
    }
    took
}

/// Take back every message given up in `entries` (a journal read back).
pub fn take_back_all(entries: &mut [Entry]) {
    let marks: Vec<(usize, Item)> = entries.iter().enumerate().filter(|(_, e)| of(&e.item).is_some()).map(|(i, e)| (i, e.item.clone())).collect();
    for (at, mark) in marks {
        take_back(&mut entries[..at], &mark);
    }
}

#[cfg(test)]
mod tests {
    use super::*;

    fn entry(seq: u64, item: Item) -> Entry {
        Entry { seq, at: 0, item }
    }
    fn text(seq: u64, id: &str, d: &str) -> Entry {
        entry(seq, Item::Agent { event: Event::Text { id: id.into(), delta: d.into() } })
    }
    fn mark(id: &str) -> Item {
        Item::Agent { event: Event::Dropped { id: id.into() } }
    }

    #[test]
    fn the_given_up_message_becomes_the_mark_and_others_stay() {
        let mut j = vec![text(1, "m1", "Проверю, почему в рев"), entry(2, Item::user("а?")), text(3, "m2", "Это разные задачи.")];
        assert!(take_back(&mut j, &mark("m1")));
        assert_eq!((j[0].seq, &j[0].item), (1, &mark("m1")));
        assert!(matches!(&j[2].item, Item::Agent { event: Event::Text { .. } }));
        assert!(!take_back(&mut j, &mark("m9")), "nothing of it");
        assert!(!take_back(&mut j, &Item::user("m2")), "not a mark");
    }

    #[test]
    fn read_back_each_mark_takes_its_message_and_none_after_it() {
        let mut j = vec![text(1, "m1", "Провер"), entry(2, mark("m1")), text(3, "m1", "id used again later")];
        take_back_all(&mut j);
        assert_eq!(j[0].item, mark("m1"));
        assert!(matches!(&j[2].item, Item::Agent { event: Event::Text { .. } }), "a later message of the same id is its own");
    }
}
