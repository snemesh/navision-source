// SPDX-License-Identifier: FSL-1.1-ALv2
// Copyright (c) 2026 Sergey Nemesh <snemesh@gmail.com>
//! What a copy or move does when the name it goes to is taken: the
//! question («Заменить / Оставить оба / Пропустить», and «Объединить» for
//! a folder meeting a folder), who answers it, and the answers kept «для
//! всех». As in Nautilus (`handle_copy_move_conflict`): the job's thread
//! waits for the window's answer, a folder onto a folder may merge, and
//! «для всех» holds for the rest of the job's clashes of the same kind —
//! folders onto folders apart from the rest, as Nautilus keeps `merge_all`
//! apart from `replace_all`.
//!
//! Who answers is a trait ([`Asker`]): the window ([`crate::io`]), or none
//! at all (agents, tests, the trash's own names), which keeps both, as
//! copies always did.

use super::*;
use std::sync::{Arc, Condvar, Mutex, PoisonError};

/// Which kind of clash: a folder onto a folder can merge; any other pair
/// (file onto file, file onto folder, folder onto file) cannot.
#[derive(Debug, Clone, Copy, PartialEq, Eq)]
pub enum ClashKind {
    Folders,
    Other,
}

/// What to do about one taken name.
#[derive(Debug, Clone, Copy, PartialEq, Eq)]
pub enum Choice {
    /// The one there goes to the trash, the new one takes its name.
    Replace,
    /// Folder onto folder: what is inside goes in, clashes inside asked one by one.
    Merge,
    /// The new one gets a free name: «имя копия».
    KeepBoth,
    /// The new one is left out.
    Skip,
}

/// The question about one taken name.
#[derive(Debug, Clone, PartialEq, Eq)]
pub struct Question {
    /// What is being copied or moved.
    pub src: PathBuf,
    /// What has its name already.
    pub dst: PathBuf,
    pub kind: ClashKind,
    /// A move rather than a copy (the words differ).
    pub moving: bool,
    /// More items follow in this job, so «для всех» means something.
    pub more: bool,
    /// The disk of `dst` has no trash: «Заменить» deletes it for good.
    pub forever: bool,
}

impl Question {
    /// The choices this clash offers, the safe one first.
    pub fn choices(&self) -> &'static [Choice] {
        match self.kind {
            ClashKind::Folders => &[Choice::Skip, Choice::KeepBoth, Choice::Merge, Choice::Replace],
            ClashKind::Other => &[Choice::Skip, Choice::KeepBoth, Choice::Replace],
        }
    }
}

/// An answer: the choice, and whether it holds for the rest of the job's
/// clashes of the same kind.
#[derive(Debug, Clone, Copy, PartialEq, Eq)]
pub struct Answer {
    pub choice: Choice,
    pub all: bool,
}

/// Who answers a clash. Blocks until it is answered; None when the job was
/// cancelled meanwhile (or nobody is there to answer any more).
pub trait Asker: Send + Sync {
    fn ask(&self, q: Question, p: &Progress) -> Option<Answer>;
}

/// The answers of one job: who to ask, and what holds «для всех». An
/// answer given where the old one would go to the trash is kept apart from
/// one given where it would be deleted for good: «Заменить для всех» never
/// deletes for good unless the person was told so.
pub struct Policy<'a> {
    asker: Option<&'a dyn Asker>,
    /// By kind (folders, other) and by `forever` (no, yes).
    kept: [[Option<Choice>; 2]; 2],
}

impl<'a> Policy<'a> {
    /// Nobody to ask: every clash keeps both, as copies always did.
    pub fn keep_both() -> Self {
        Self { asker: None, kept: [[Some(Choice::KeepBoth); 2]; 2] }
    }

    /// Ask `asker` about each clash.
    pub fn asking(asker: &'a dyn Asker) -> Self {
        Self { asker: Some(asker), kept: [[None; 2]; 2] }
    }

    /// What to do about `q`; None: the job was cancelled while asking.
    pub fn decide(&mut self, q: Question, p: &Progress) -> Option<Choice> {
        let kept = &mut self.kept[usize::from(q.kind == ClashKind::Other)][usize::from(q.forever)];
        if let Some(c) = *kept {
            return Some(c);
        }
        let Some(asker) = self.asker else { return Some(Choice::KeepBoth) };
        let offered = q.choices();
        let a = asker.ask(q, p)?;
        // An answer the question did not offer (Merge for a file) keeps both.
        let choice = if offered.contains(&a.choice) { a.choice } else { Choice::KeepBoth };
        if a.all {
            *kept = Some(choice);
        }
        Some(choice)
    }
}

/// Where the answer to one question goes: the window keeps it until the
/// person answers. Dropped unanswered (the window closed, the question
/// went with its job), it answers None, so the wait never outlives it.
pub struct Reply(Arc<Slot>);

/// The answer to come: None while there is none, Some(None) for «no answer
/// will come» (cancelled, or the reply was dropped).
#[derive(Default)]
struct Slot {
    answer: Mutex<Option<Option<Answer>>>,
    came: Condvar,
}

impl Slot {
    /// Put `a` in unless something came already.
    fn put(&self, a: Option<Answer>) {
        let mut slot = self.answer.lock().unwrap_or_else(PoisonError::into_inner);
        if slot.is_none() {
            *slot = Some(a);
            self.came.notify_all();
        }
    }
}

impl Reply {
    pub fn send(self, a: Answer) {
        self.0.put(Some(a));
    }
}

impl Drop for Reply {
    fn drop(&mut self) {
        self.0.put(None);
    }
}

impl std::fmt::Debug for Reply {
    fn fmt(&self, f: &mut std::fmt::Formatter<'_>) -> std::fmt::Result {
        f.write_str("Reply")
    }
}

/// The waiting half of [`Asker::ask`]: `send` hands the question on with
/// its [`Reply`] (false: nobody is there), then this sleeps until the
/// answer comes. A cancel of `p` wakes it at once with None; so does the
/// reply being dropped. No time limit: the question waits for the person,
/// however long they think.
pub fn wait_answer(send: impl FnOnce(Reply) -> bool, p: &Progress) -> Option<Answer> {
    let slot = Arc::new(Slot::default());
    if !send(Reply(slot.clone())) {
        return None;
    }
    let stop = slot.clone();
    p.asking_while(|| {
        p.cancel_with(
            move || stop.put(None),
            || {
                let mut got = slot.answer.lock().unwrap_or_else(PoisonError::into_inner);
                loop {
                    if let Some(a) = *got {
                        return a;
                    }
                    got = slot.came.wait(got).unwrap_or_else(PoisonError::into_inner);
                }
            },
        )
    })
}

#[cfg(test)]
mod tests {
    use super::*;
    use std::sync::mpsc;

    /// Answers from a list, counting the questions.
    struct Script(Mutex<Vec<Answer>>, Mutex<Vec<Question>>);

    impl Asker for Script {
        fn ask(&self, q: Question, _: &Progress) -> Option<Answer> {
            self.1.lock().unwrap().push(q);
            let mut a = self.0.lock().unwrap();
            (!a.is_empty()).then(|| a.remove(0))
        }
    }

    fn q(kind: ClashKind) -> Question {
        Question { src: "/a/x".into(), dst: "/b/x".into(), kind, moving: false, more: true, forever: false }
    }

    #[test]
    fn for_all_holds_for_the_same_kind_only() {
        let s = Script(Mutex::new(vec![Answer { choice: Choice::Merge, all: true }, Answer { choice: Choice::Skip, all: false }, Answer { choice: Choice::Replace, all: true }]), Mutex::default());
        let p = Progress::default();
        let mut policy = Policy::asking(&s);
        assert_eq!(policy.decide(q(ClashKind::Folders), &p), Some(Choice::Merge));
        assert_eq!(policy.decide(q(ClashKind::Folders), &p), Some(Choice::Merge), "kept for folders, not asked again");
        assert_eq!(policy.decide(q(ClashKind::Other), &p), Some(Choice::Skip), "files are asked on their own");
        assert_eq!(policy.decide(q(ClashKind::Other), &p), Some(Choice::Replace));
        assert_eq!(policy.decide(q(ClashKind::Other), &p), Some(Choice::Replace));
        assert_eq!(s.1.lock().unwrap().len(), 3, "three questions for five clashes");
    }

    #[test]
    fn replace_for_all_never_reaches_a_clash_that_deletes_for_good() {
        let s = Script(Mutex::new(vec![Answer { choice: Choice::Replace, all: true }, Answer { choice: Choice::Skip, all: false }]), Mutex::default());
        let p = Progress::default();
        let mut policy = Policy::asking(&s);
        let forever = Question { forever: true, ..q(ClashKind::Other) };
        assert_eq!(policy.decide(q(ClashKind::Other), &p), Some(Choice::Replace));
        assert_eq!(policy.decide(forever.clone(), &p), Some(Choice::Skip), "asked again: this one has no trash");
        assert_eq!(s.1.lock().unwrap().last(), Some(&forever), "the question said so");
        assert_eq!(policy.decide(q(ClashKind::Other), &p), Some(Choice::Replace), "the kept answer holds where there is a trash");
    }

    #[test]
    fn merge_is_offered_to_folders_only_and_nobody_to_ask_keeps_both() {
        let s = Script(Mutex::new(vec![Answer { choice: Choice::Merge, all: false }]), Mutex::default());
        let p = Progress::default();
        assert_eq!(Policy::asking(&s).decide(q(ClashKind::Other), &p), Some(Choice::KeepBoth), "no merging a file");
        assert!(!q(ClashKind::Other).choices().contains(&Choice::Merge));
        assert_eq!(Policy::keep_both().decide(q(ClashKind::Folders), &p), Some(Choice::KeepBoth));
        assert_eq!(Policy::asking(&s).decide(q(ClashKind::Other), &p), None, "no answer: cancelled");
    }

    #[test]
    fn a_cancel_wakes_the_wait_and_a_gone_window_ends_it() {
        let p = std::sync::Arc::new(Progress::default());
        let (out_tx, out_rx) = mpsc::channel();
        let waiter = {
            let p = p.clone();
            std::thread::spawn(move || wait_answer(|tx| out_tx.send(tx).is_ok(), &p))
        };
        let _reply = out_rx.recv().unwrap();
        p.cancel();
        assert_eq!(waiter.join().unwrap(), None, "Esc ends the question at once");
        // The answering side drops its end: the wait ends, no answer.
        let p = Progress::default();
        assert_eq!(wait_answer(|tx| { drop(tx); true }, &p), None);
        let p = Progress::default();
        assert_eq!(wait_answer(|_| false, &p), None, "nobody to ask");
        // And an answer comes through.
        let a = Answer { choice: Choice::Skip, all: true };
        assert_eq!(wait_answer(|reply| { reply.send(a); true }, &p), Some(a));
    }
}
