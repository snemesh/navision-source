// SPDX-License-Identifier: FSL-1.1-ALv2
// Copyright (c) 2026 Sergey Nemesh <snemesh@gmail.com>
//! Where a work of the board stands, worked out from its session and
//! never kept: planned, free to start, at work, waiting for the user,
//! resting with its goal open, reached, dropped. Also which planned works
//! may start now and which open works would change the same files.
//!
//! The session's side comes in as [`Facts`], so nothing here knows the
//! service: it tells what it knows of a session, and the answer is the same
//! function of it for the dispatcher's tools, a task's digest and a round.

use super::{Board, Item};
use crate::ledger::Status;
use crate::words::board as w;
use serde::{Deserialize, Serialize};

/// What the service knows of a work's session now.
#[derive(Debug, Clone, Copy, Default, PartialEq, Eq)]
pub struct Facts {
    /// Its turn goes on, or its message waits for its model server.
    pub at_work: bool,
    /// It waits for the user: a card, or a question in words.
    pub waits: bool,
    /// Its ledger entry's status; `None`: no goal written yet.
    pub goal: Option<Status>,
}

/// Where a work stands.
// serde: open — a newer service may name a stand this build does not know
#[derive(Debug, Clone, Copy, Default, PartialEq, Eq, Serialize, Deserialize)]
#[serde(rename_all = "snake_case")]
pub enum Stand {
    /// No session does it, and a work before it is not over yet (reached or dropped).
    #[default]
    Planned,
    /// No session does it and nothing holds it: it may start.
    Ready,
    AtWork,
    Waits,
    /// Its turn is over and its goal is open.
    Rests,
    Reached,
    Dropped,
    /// Its session is not among the service's, and nothing said how it
    /// ended: archived with its goal open, it waits for its dispatcher to
    /// start it again or drop it, and the works after it wait for that.
    Gone,
    #[serde(other)]
    Unknown,
}

impl Stand {
    /// Whether work is still owed on it.
    pub fn open(self) -> bool {
        !matches!(self, Stand::Reached | Stand::Dropped)
    }

    /// The word for it in a line.
    pub fn word(self) -> &'static str {
        match self {
            Stand::Planned => w::planned(),
            Stand::Ready => w::ready(),
            Stand::AtWork => w::at_work(),
            Stand::Waits => w::waits(),
            Stand::Rests => w::rests(),
            Stand::Reached => w::reached(),
            Stand::Dropped => w::dropped(),
            Stand::Gone => w::gone(),
            Stand::Unknown => "?",
        }
    }

    /// The same in English, as the agents' tools and `nova-ctl` say it:
    /// what a tool answers is English whatever the user speaks.
    pub fn english(self) -> &'static str {
        match self {
            Stand::Planned => "planned, waits for the works before it to be reached or dropped",
            Stand::Ready => "planned, may start now",
            Stand::AtWork => "at work",
            Stand::Waits => "waits for the user",
            Stand::Rests => "rests with its goal open",
            Stand::Reached => "reached",
            Stand::Dropped => "dropped",
            Stand::Gone => "its task is gone with its goal open: start it again with a new task, or drop it",
            Stand::Unknown => "?",
        }
    }
}

impl Board {
    /// Where `item` stands; `facts` tells of a session, `None` for one the
    /// service does not hold.
    pub fn stand(&self, item: &Item, facts: &impl Fn(u64) -> Option<Facts>) -> Stand {
        self.stand_under(item, facts, 0)
    }

    /// [`Board::stand`], `depth` works deep in the order: a file written by
    /// hand may hold a loop that [`Board::plan`] never makes, and it ends here.
    fn stand_under(&self, item: &Item, facts: &impl Fn(u64) -> Option<Facts>, depth: usize) -> Stand {
        if let Some(end) = &item.end {
            // Archived with its goal open: not dropped by anyone, its dispatcher's to start again or drop.
            return match end.status {
                Status::Reached => Stand::Reached,
                Status::Dropped => Stand::Dropped,
                _ => Stand::Gone,
            };
        }
        let Some(session) = item.session else {
            // A work before it frees it once it is over, reached or taken off the plan:
            // a dropped one is not done by anyone, so waiting for it would hold the plan for ever.
            let over = |id: &String| self.item(id).is_none_or(|before| !self.stand_under(before, facts, depth + 1).open());
            let held = depth >= self.items.len() || !item.after.iter().all(over);
            return if held { Stand::Planned } else { Stand::Ready };
        };
        match facts(session) {
            None => Stand::Gone,
            Some(f) if f.at_work => Stand::AtWork,
            Some(f) if f.waits => Stand::Waits,
            Some(Facts { goal: Some(Status::Reached), .. }) => Stand::Reached,
            Some(Facts { goal: Some(Status::Dropped), .. }) => Stand::Dropped,
            Some(_) => Stand::Rests,
        }
    }

    /// The works whose session `facts` does not know and whose end nobody
    /// wrote (the board's write was lost as the session went) end as an
    /// archive with the goal open does ([`Board::close`]): they wait for
    /// their dispatcher, and may start again. `true`: there was one.
    pub fn release_gone(&mut self, facts: &impl Fn(u64) -> Option<Facts>, now: i64) -> bool {
        let lost: Vec<u64> = self.items.iter().filter(|i| i.end.is_none()).filter_map(|i| i.session).filter(|s| facts(*s).is_none()).collect();
        for session in &lost {
            self.close(*session, None, now);
        }
        !lost.is_empty()
    }

    /// The planned works that may start now, as the board lists them.
    pub fn ready(&self, facts: &impl Fn(u64) -> Option<Facts>) -> Vec<&Item> {
        self.items.iter().filter(|i| self.stand(i, facts) == Stand::Ready).collect()
    }

    /// The other open works that own what work `id` owns, each with the
    /// first path they share: two writers of the same files.
    pub fn overlaps(&self, id: &str, facts: &impl Fn(u64) -> Option<Facts>) -> Vec<(&Item, &str)> {
        let Some(me) = self.item(id) else { return Vec::new() };
        let shared = |other: &'_ Item| -> Option<usize> { other.owns.iter().position(|theirs| me.owns.iter().any(|mine| overlap(mine, theirs))) };
        self.items
            .iter()
            .filter(|other| other.id != me.id && self.stand(other, facts).open())
            .filter_map(|other| shared(other).map(|at| (other, other.owns[at].as_str())))
            .collect()
    }
}

/// Whether paths `a` and `b` name the same place or one inside the other,
/// by whole names: `crates/nova` holds `crates/nova/src`, not `crates/nova-phone`.
pub fn overlap(a: &str, b: &str) -> bool {
    let (a, b) = (a.trim_matches('/'), b.trim_matches('/'));
    let inside = |outer: &str, inner: &str| inner == outer || inner.strip_prefix(outer).is_some_and(|rest| rest.starts_with('/'));
    let root = |path: &str| path.is_empty() || path == ".";
    root(a) || root(b) || inside(a, b) || inside(b, a)
}

#[cfg(test)]
mod tests {
    use super::super::{Author, Plan};
    use super::*;

    fn work(b: &mut Board, title: &str, owns: &[&str], after: &[&str]) -> String {
        let list = |l: &[&str]| Some(l.iter().map(|s| s.to_string()).collect());
        b.plan(Plan { title: Some(title.into()), owns: list(owns), after: list(after), ..Plan::default() }, Author::default(), 1).unwrap()
    }

    fn none(_: u64) -> Option<Facts> {
        None
    }

    #[test]
    fn a_work_waits_for_those_before_it_and_starts_when_they_are_reached() {
        let mut b = Board::of("p");
        work(&mut b, "контракт", &[], &[]);
        work(&mut b, "клиент", &[], &["w1"]);
        work(&mut b, "проверка", &[], &["w2"]);
        assert_eq!(b.ready(&none).iter().map(|i| i.id.as_str()).collect::<Vec<_>>(), ["w1"]);
        b.start("w1", 7).unwrap();
        let going = |s: u64| (s == 7).then_some(Facts { at_work: true, ..Facts::default() });
        assert_eq!((b.stand(b.item("w1").unwrap(), &going), b.stand(b.item("w2").unwrap(), &going)), (Stand::AtWork, Stand::Planned));
        assert!(b.ready(&going).is_empty());
        let reached = |s: u64| (s == 7).then_some(Facts { goal: Some(Status::Reached), ..Facts::default() });
        assert_eq!(b.ready(&reached).iter().map(|i| i.id.as_str()).collect::<Vec<_>>(), ["w2"], "w3 still waits for w2");
        b.close(7, Some(&reached_goal()), 9);
        assert_eq!(b.ready(&none).iter().map(|i| i.id.as_str()).collect::<Vec<_>>(), ["w2"], "the archive keeps how it ended");
    }

    #[test]
    fn a_session_says_where_its_work_stands() {
        let mut b = Board::of("p");
        work(&mut b, "a", &[], &[]);
        b.start("w1", 3).unwrap();
        let stand = |f: Option<Facts>| b.stand(b.item("w1").unwrap(), &move |_| f);
        assert_eq!(stand(None), Stand::Gone);
        assert_eq!(stand(Some(Facts { at_work: true, waits: true, goal: Some(Status::Reached) })), Stand::AtWork, "a new turn reopens it");
        assert_eq!(stand(Some(Facts { waits: true, ..Facts::default() })), Stand::Waits);
        assert_eq!(stand(Some(Facts::default())), Stand::Rests, "no goal written yet is still open");
        assert_eq!(stand(Some(Facts { goal: Some(Status::Unclear), ..Facts::default() })), Stand::Rests);
        assert_eq!(stand(Some(Facts { goal: Some(Status::Dropped), ..Facts::default() })), Stand::Dropped);
        assert!(Stand::Rests.open() && Stand::Gone.open() && !Stand::Reached.open());
    }

    fn reached_goal() -> crate::ledger::Goal {
        crate::ledger::Goal { status: Status::Reached, ..crate::ledger::Goal::default() }
    }

    fn open_goal() -> crate::ledger::Goal {
        crate::ledger::Goal { goal: "Контракт готов".into(), done_when: "тест зелёный".into(), ..crate::ledger::Goal::default() }
    }

    #[test]
    fn a_dropped_work_frees_those_after_it() {
        let mut b = Board::of("p");
        work(&mut b, "a", &[], &[]);
        work(&mut b, "b", &[], &["w1"]);
        b.drop_item("w1", "не нужно", 2).unwrap();
        assert_eq!(b.stand(b.item("w2").unwrap(), &none), Stand::Ready, "nobody will reach a dropped work: waiting for it holds the plan for ever");
    }

    // Review 23.11, P2 #9: archived with its goal open, a work stood «dropped» and the works after it «planned» for ever.
    #[test]
    fn a_work_archived_with_its_goal_open_is_gone_not_dropped_and_holds_those_after_it() {
        let mut b = Board::of("p");
        work(&mut b, "контракт", &[], &[]);
        work(&mut b, "клиент", &[], &["w1"]);
        b.start("w1", 7).unwrap();
        assert!(b.close(7, Some(&open_goal()), 9));
        let first = b.item("w1").unwrap();
        assert_eq!(b.stand(first, &none), Stand::Gone, "nobody dropped it");
        assert!(b.stand(first, &none).open() && first.unsettled() && !first.over());
        assert_eq!(b.stand(b.item("w2").unwrap(), &none), Stand::Planned, "w2 waits for the dispatcher's word on w1");
        assert!(!b.close(8, None, 9) && b.item_of(7).is_none());
        let no_goal = {
            let mut b = Board::of("p");
            work(&mut b, "a", &[], &[]);
            b.start("w1", 3).unwrap();
            b.close(3, None, 4);
            b.stand(b.item("w1").unwrap(), &none)
        };
        assert_eq!(no_goal, Stand::Gone, "no goal written is still open");
    }

    #[test]
    fn a_gone_work_starts_again_with_its_goal_or_is_dropped_and_then_frees_those_after_it() {
        let mut b = Board::of("p");
        work(&mut b, "контракт", &[], &[]);
        work(&mut b, "клиент", &[], &["w1"]);
        b.start("w1", 7).unwrap();
        b.close(7, Some(&open_goal()), 9);
        let mut again = b.clone();
        assert_eq!(again.start("w1", 8).unwrap(), ("Контракт готов".to_string(), "тест зелёный".to_string()), "the goal came back with the archive");
        let going = |s: u64| (s == 8).then_some(Facts { at_work: true, ..Facts::default() });
        assert_eq!(again.stand(again.item("w1").unwrap(), &going), Stand::AtWork);
        assert!(again.item("w1").unwrap().end.is_none());
        b.drop_item("w1", "не нужно", 10).unwrap();
        assert_eq!(b.stand(b.item("w1").unwrap(), &none), Stand::Dropped);
        assert_eq!(b.ready(&none).iter().map(|i| i.id.as_str()).collect::<Vec<_>>(), ["w2"]);
        assert!(b.start("w1", 9).unwrap_err().contains("not waiting"), "a dropped work is over");
    }

    #[test]
    fn two_open_works_owning_the_same_files_are_named() {
        let mut b = Board::of("p");
        work(&mut b, "телефон", &["crates/nova-phone"], &[]);
        work(&mut b, "контракт", &["docs", "crates/nova-phone/src/contract"], &[]);
        work(&mut b, "оболочка", &["crates/nova-phone-access"], &[]);
        work(&mut b, "старое", &["crates/nova-phone"], &[]);
        b.drop_item("w4", "снято", 2).unwrap();
        let found: Vec<(&str, &str)> = b.overlaps("w1", &none).into_iter().map(|(i, p)| (i.id.as_str(), p)).collect();
        assert_eq!(found, [("w2", "crates/nova-phone/src/contract")], "whole names, open works only");
        assert!(b.overlaps("w3", &none).is_empty());
        assert!(overlap("crates/nova/", "crates/nova") && overlap("", "anything") && !overlap("crates/nova", "crates/nova-phone"));
    }

    #[test]
    fn review_project_root_ownership_overlaps_nested_files() {
        let mut b = Board::of("p");
        work(&mut b, "Весь проект", &["."], &[]);
        work(&mut b, "Клиент", &["crates/client/src/lib.rs"], &[]);
        let found: Vec<_> = b.overlaps("w1", &none).into_iter().map(|(item, _)| item.id.as_str()).collect();
        assert_eq!(found, ["w2"], "the project root contains every project file");
    }


    // Review 2 (25.11), finding R2-5: a work whose session the service no
    // longer holds, with no end written (the board's write was lost as the
    // session was archived — a stop or crash between the two, see the
    // service's test of a change lost on stop), stands «gone», and the words
    // tell its dispatcher to start it again with a new task. `start` refuses
    // it: «not waiting to start». Only dropping it was left.
    #[test]
    fn review2_a_gone_work_can_be_started_again_as_its_words_say() {
        let mut b = Board::of("p");
        work(&mut b, "кэш", &[], &[]);
        b.start("w1", 7).unwrap();
        assert_eq!(b.stand(b.item("w1").unwrap(), &none), Stand::Gone);
        assert!(Stand::Gone.english().contains("start it again with a new task"));
        // The service looks at who is gone before it starts a work (`Hub::plan_start`).
        assert!(b.release_gone(&none, 9) && !b.release_gone(&none, 9));
        assert!(b.item("w1").is_some_and(Item::unsettled));
        assert_eq!(b.start("w1", 8).map(|_| ()), Ok(()), "the dispatcher does what the board told it");
        assert!(!b.release_gone(&|s| (s == 8).then_some(Facts::default()), 10), "a work whose session is held stays its own");
    }
}
