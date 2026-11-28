// SPDX-License-Identifier: FSL-1.1-ALv2
// Copyright (c) 2026 Sergey Nemesh <snemesh@gmail.com>
//! The scribe's items by number, and the dispatcher settling them itself
//! (`settle_item`, [`nova_agent::wire::Request::SettleItem`]): what keeps
//! an item of the dispatcher's journal ([`super::scribe`]) the same item
//! from one answer of the scribe to the next, and what the dispatcher
//! decided about it.
//!
//! Why (#2003, 22–23.11): an item of no task («Работа: писарь — открыто
//! …») was known by its line alone, and the scribe words its lines anew
//! at every turn: each answer made it a new item, which woke the
//! dispatcher again — dozens of times in a row. And nothing closed it:
//! the scribe closes an item by a step its calls show, `note_goal` needs
//! a task, and «the user will come back to it» or «already answered» has
//! no task to tell. Now the service numbers each item and keeps the
//! number however the scribe words it; the dispatcher closes an item with
//! its reason, or puts it off until the user speaks, by its number; the
//! service, not the scribe's model, takes it out of the journal, keeps it
//! out while the scribe carries it, and shows the scribe what was settled.

use nova_agent::scribe::{Item, Journal};

/// The most settled items remembered for one dispatcher.
///
/// - Why: the scribe is shown them at every question, so that it does not
///   open them again; a busy day settles a handful, and the oldest have
///   long left the turns the scribe reads.
/// - What it cuts: the oldest settled item is forgotten; the scribe could
///   open it again only from a new fact of a turn.
/// - Who sees it: nobody; the dispatcher can settle it again.
pub const SETTLED_KEPT: usize = 20;

/// Which list of the journal an item is in.
#[derive(Debug, Clone, Copy, PartialEq, Eq)]
pub(super) enum List {
    Open,
    Promised,
}

/// An item the dispatcher settled.
#[derive(Debug, Clone)]
struct Settled {
    list: List,
    item: Item,
    /// Put off until the user speaks, not closed.
    later: bool,
    why: String,
}

/// One dispatcher's numbering of its scribe's items and what it settled.
#[derive(Debug, Default)]
pub(super) struct Items {
    /// The last number given.
    last: u64,
    settled: Vec<Settled>,
    /// The user spoke since the items put off came back.
    spoke: bool,
    /// Items of a task that took the number of one the scribe dropped, since last asked for ([`Items::worded_anew`]).
    anew: Vec<u64>,
}

impl Items {
    /// The scribe's answer `after` numbered against the journal `before`
    /// it was asked with, and the items the dispatcher settled taken out.
    ///
    /// An item keeps its number when the scribe carries it (from `before`,
    /// or settled meanwhile); one it gave
    /// none (or a number not in that list) takes the number of an item of
    /// the same task it no longer carries, in order — the same item
    /// worded anew; otherwise a new one. Of a task, such an item may as well be a new concern about it (the old
    /// one closed by a step, «сказала готово, а PR нет» opened in the same answer): the words cannot tell which,
    /// so it keeps the number and wakes nobody (#2003), and is remembered for [`Items::worded_anew`].
    pub(super) fn number(&mut self, before: &Journal, mut after: Journal) -> Journal {
        for list in [List::Open, List::Promised] {
            let (was, now) = match list {
                List::Open => (&before.open, &mut after.open),
                List::Promised => (&before.promised, &mut after.promised),
            };
            let mut taken: Vec<u64> = Vec::new();
            for item in now.iter_mut() {
                // Settled while the scribe was asked: carried too, and taken out below.
                let known = was.iter().any(|w| w.id == item.id) || self.settled.iter().any(|s| s.list == list && s.item.id == item.id);
                let carried = item.id != 0 && known && !taken.contains(&item.id);
                if !carried {
                    item.id = 0;
                } else {
                    taken.push(item.id);
                }
            }
            for item in now.iter_mut().filter(|i| i.id == 0) {
                let same = was.iter().find(|w| w.id != 0 && w.task == item.task && !taken.contains(&w.id));
                item.id = match same {
                    Some(w) => {
                        if item.task != 0 && w.line != item.line {
                            self.anew.push(w.id);
                        }
                        w.id
                    }
                    None => {
                        self.last += 1;
                        self.last
                    }
                };
                taken.push(item.id);
            }
            now.retain(|i| !self.settled.iter().any(|s| s.list == list && (s.item.id == i.id || s.item.line == i.line)));
        }
        after.settled.clear();
        after
    }

    /// The numbers that items of a task took over with other words since this was last asked: told as often as a
    /// new item's line would be, not as often as the old line had been.
    pub(super) fn worded_anew(&mut self) -> Vec<u64> {
        std::mem::take(&mut self.anew)
    }

    /// Item `id` of `journal` settled by the dispatcher: closed for `why`,
    /// or put off until the user speaks (`later`). The item settled.
    pub(super) fn settle(&mut self, journal: &mut Journal, id: u64, later: bool, why: String) -> Result<Item, String> {
        let found = [(List::Open, &mut journal.open), (List::Promised, &mut journal.promised)]
            .into_iter()
            .find_map(|(list, items)| items.iter().position(|i| i.id == id).map(|at| (list, items.remove(at))));
        let Some((list, item)) = found else {
            let open: Vec<String> = journal.open.iter().chain(&journal.promised).map(|i| i.id.to_string()).collect();
            return Err(match open.is_empty() {
                true => format!("no item {id} in your scribe's journal: nothing is open in it"),
                false => format!("no item {id} in your scribe's journal; its items now: {}", open.join(", ")),
            });
        };
        self.settled.retain(|s| s.item.id != id);
        self.settled.push(Settled { list, item: item.clone(), later, why });
        let past = self.settled.len().saturating_sub(SETTLED_KEPT);
        self.settled.drain(..past);
        Ok(item)
    }

    /// The user spoke to the dispatcher: what it put off comes back at the next question.
    pub(super) fn user_spoke(&mut self) {
        self.spoke = true;
    }

    /// `journal` as the scribe is asked with it: the items put off back in
    /// their lists if the user spoke since, and what is settled shown.
    pub(super) fn asked_with(&mut self, journal: &mut Journal) {
        if std::mem::take(&mut self.spoke) {
            let (back, stay): (Vec<Settled>, Vec<Settled>) = std::mem::take(&mut self.settled).into_iter().partition(|s| s.later);
            self.settled = stay;
            for s in back {
                match s.list {
                    List::Open => journal.open.push(s.item),
                    List::Promised => journal.promised.push(s.item),
                }
            }
        }
        journal.settled = self
            .settled
            .iter()
            .map(|s| {
                let how = if s.later { "put off by the manager until the user speaks" } else { "closed by the manager" };
                let why = if s.why.trim().is_empty() { String::new() } else { format!(": {}", s.why.trim()) };
                Item { id: s.item.id, task: s.item.task, line: format!("{} — {how}{why}", s.item.line) }
            })
            .collect();
    }
}

#[cfg(test)]
mod tests {
    use super::*;

    fn item(id: u64, task: u64, line: &str) -> Item {
        Item { id, task, line: line.into() }
    }

    fn open(items: Vec<Item>) -> Journal {
        Journal { open: items, ..Journal::default() }
    }

    #[test]
    fn an_item_keeps_its_number_however_the_scribe_words_it() {
        let mut n = Items::default();
        let first = n.number(&Journal::default(), open(vec![item(0, 0, "Два вопроса пользователя: ответ не дан"), item(0, 27, "ничего не сделала")]));
        assert_eq!(first.open.iter().map(|i| i.id).collect::<Vec<_>>(), [1, 2]);
        // #2003: the same item of no task worded anew, its number dropped by the scribe.
        let again = n.number(&first, open(vec![item(0, 27, "всё ещё ничего"), item(0, 0, "Вопросы пользователя всё ещё без ответа")]));
        assert_eq!(again.open.iter().map(|i| (i.id, i.task)).collect::<Vec<_>>(), [(2, 27), (1, 0)]);
        let carried = n.number(&again, open(vec![item(1, 0, "ещё раз иначе"), item(7, 5, "новое")]));
        assert_eq!(carried.open.iter().map(|i| i.id).collect::<Vec<_>>(), [1, 3], "a number it never gave is a new item");
    }

    #[test]
    fn a_settled_item_stays_out_and_one_put_off_comes_back_when_the_user_speaks() {
        let mut n = Items::default();
        let mut journal = n.number(&Journal::default(), open(vec![item(0, 0, "Ложное замечание наблюдателя"), item(0, 0, "Поправка пользователю не дошла")]));
        assert!(n.settle(&mut journal, 9, false, "x".into()).unwrap_err().contains("its items now: 1, 2"));
        n.settle(&mut journal, 1, false, "ответ есть в журнале, seq 33739".into()).unwrap();
        n.settle(&mut journal, 2, true, "ждём, пока пользователь сам обратится".into()).unwrap();
        assert!(journal.quiet());
        // The scribe, asked before the settling, still carries both: they stay out.
        let carried = n.number(&journal, open(vec![item(1, 0, "Ложное замечание"), item(0, 0, "Поправка пользователю не дошла")]));
        assert!(carried.quiet(), "{carried:?}");
        let mut asked = carried.clone();
        n.asked_with(&mut asked);
        assert!(asked.open.is_empty() && asked.settled.len() == 2, "the scribe is shown what was settled");
        assert!(asked.settled[0].line.contains("closed by the manager: ответ есть в журнале"), "{:?}", asked.settled);
        n.user_spoke();
        let mut asked = carried;
        n.asked_with(&mut asked);
        assert_eq!(asked.open, vec![item(2, 0, "Поправка пользователю не дошла")], "put off: back once the user spoke");
        assert_eq!(asked.settled.len(), 1, "closed: stays closed");
    }

    #[test]
    fn settled_items_are_kept_to_a_limit() {
        let mut n = Items::default();
        for k in 0..(SETTLED_KEPT as u64 + 5) {
            let mut journal = n.number(&Journal::default(), open(vec![item(0, 0, &format!("пункт {k}"))]));
            n.settle(&mut journal, k + 1, false, String::new()).unwrap();
        }
        let mut asked = Journal::default();
        n.asked_with(&mut asked);
        assert_eq!(asked.settled.len(), SETTLED_KEPT);
        assert_eq!(asked.settled[0].id, 6, "the oldest forgotten");
    }
}
