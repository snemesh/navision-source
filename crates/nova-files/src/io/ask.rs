// SPDX-License-Identifier: FSL-1.1-ALv2
// Copyright (c) 2026 Sergey Nemesh <snemesh@gmail.com>
//! The window as the one who answers a copy's or move's taken name
//! ([`ops::Asker`]): the job's thread sends the question with its reply
//! ([`Res::Ask`]), wakes the window and sleeps until the person answers
//! or cancels the job. Other disks' jobs run on in the meantime: each lane
//! has its own thread.

use super::{Res, Waker};
use crate::ops::{self, Answer, Progress, Question};
use std::sync::mpsc::Sender;

pub(super) struct WindowAsker<'a> {
    /// The job asking.
    pub id: u64,
    pub out: &'a Sender<Res>,
    pub wake: &'a Waker,
}

impl ops::Asker for WindowAsker<'_> {
    fn ask(&self, question: Question, p: &Progress) -> Option<Answer> {
        ops::wait_answer(
            |reply| {
                let sent = self.out.send(Res::Ask { id: self.id, question, reply }).is_ok();
                (self.wake)();
                sent
            },
            p,
        )
    }
}

#[cfg(test)]
mod tests {
    use super::*;
    use crate::ops::{Asker, Choice, ClashKind};
    use std::sync::{mpsc, Arc};

    fn question() -> Question {
        Question { src: "/a/x".into(), dst: "/b/x".into(), kind: ClashKind::Other, moving: false, more: false, forever: false }
    }

    #[test]
    fn the_window_answers_and_esc_ends_the_wait() {
        let (out, results) = mpsc::channel();
        let wake: Waker = Arc::new(|| {});
        let p = Arc::new(Progress::default());
        let asking = {
            let (out, wake, p) = (out.clone(), wake.clone(), p.clone());
            std::thread::spawn(move || WindowAsker { id: 7, out: &out, wake: &wake }.ask(question(), &p))
        };
        let Ok(Res::Ask { id: 7, question: q, reply }) = results.recv() else { panic!("the window is asked") };
        assert_eq!(q, question());
        while !p.asking() {
            std::thread::yield_now();
        }
        reply.send(Answer { choice: Choice::Skip, all: true });
        assert_eq!(asking.join().unwrap(), Some(Answer { choice: Choice::Skip, all: true }));
        assert!(!p.asking(), "no longer waiting");
        // Esc: the job is cancelled while the question is up.
        let p2 = Arc::new(Progress::default());
        let asking = {
            let (out, wake, p2) = (out.clone(), wake.clone(), p2.clone());
            std::thread::spawn(move || WindowAsker { id: 8, out: &out, wake: &wake }.ask(question(), &p2))
        };
        let Ok(Res::Ask { reply: _kept, .. }) = results.recv() else { panic!() };
        p2.cancel();
        assert_eq!(asking.join().unwrap(), None);
    }
}
