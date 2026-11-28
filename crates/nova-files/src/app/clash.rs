// SPDX-License-Identifier: FSL-1.1-ALv2
// Copyright (c) 2026 Sergey Nemesh <snemesh@gmail.com>
//! The question a running copy or move asks when a name is taken: «уже
//! есть» with «Пропустить / Оставить оба / Заменить» (and «Объединить» for
//! a folder onto a folder), «Для всех» when more items follow. The job
//! waits on its thread meanwhile (`ops::clash`); questions from several
//! jobs are shown one at a time, oldest first. Enter keeps both, the safe
//! answer; Esc cancels the job that asks, and only that one.

use super::FilesApp;
use crate::ops::{Answer, Choice, ClashKind, Question, Reply};
use std::collections::VecDeque;

/// The questions waiting for the person, and the «Для всех» box.
#[derive(Default)]
pub(super) struct Asks {
    queue: VecDeque<(u64, Question, Reply)>,
    all: bool,
    /// The window is closed: nobody will answer.
    nobody: bool,
}

impl Asks {
    /// The window is closed, and what still runs runs without it.
    pub(super) fn nobody(&self) -> bool {
        self.nobody
    }
}

/// The answer when nobody is there to give one: both stay, nothing is
/// lost and nothing written over.
const UNATTENDED: Answer = Answer { choice: Choice::KeepBoth, all: true };

impl FilesApp {
    /// The question on screen: the oldest one waiting.
    pub fn clash(&self) -> Option<&Question> {
        self.asks.queue.front().map(|(_, q, _)| q)
    }

    /// «Для всех» is ticked.
    pub fn clash_all(&self) -> bool {
        self.asks.all
    }

    pub fn toggle_clash_all(&mut self) {
        self.asks.all = !self.asks.all;
    }

    /// The person's answer to the question on screen.
    pub fn answer_clash(&mut self, choice: Choice) {
        let Some((_, q, reply)) = self.asks.queue.pop_front() else { return };
        let all = self.asks.all && q.more;
        self.asks.all = false;
        reply.send(Answer { choice, all });
    }

    /// Esc on the question: the job that asks stops (what it did stays,
    /// a half copy goes), its other questions with it.
    pub fn cancel_clash(&mut self) {
        let Some(&(id, ..)) = self.asks.queue.front() else { return };
        self.asks.all = false;
        self.cancel_job(id);
        // Dropping a reply ends its wait, should the cancel find it first.
        self.asks.queue.retain(|(job, ..)| *job != id);
    }

    /// The window is closed while jobs still run: they go on without it.
    /// A taken name keeps both, now and for what is asked later: a
    /// question nobody sees would hold its job, and those waiting behind
    /// it on the disk, for as long as the process lives.
    pub fn unattended(&mut self) {
        self.asks.nobody = true;
        self.asks.all = false;
        for (_, _, reply) in self.asks.queue.drain(..) {
            reply.send(UNATTENDED);
        }
    }

    /// Job `id` asks.
    pub(super) fn asked(&mut self, id: u64, q: Question, reply: Reply) {
        if self.asks.nobody {
            reply.send(UNATTENDED);
            return;
        }
        self.close_overlays();
        self.asks.queue.push_back((id, q, reply));
    }

    /// Job `id` ended: nothing of its is waiting any more.
    pub(super) fn forget_asks(&mut self, id: u64) {
        self.asks.queue.retain(|(job, ..)| *job != id);
    }
}

/// The words of a question: the title and the line under it.
pub fn clash_text(q: &Question, dest: &str) -> (String, String) {
    let name = q.dst.file_name().map(|n| n.to_string_lossy().into_owned()).unwrap_or_default();
    let what = if q.kind == ClashKind::Folders { "Папка" } else { "Объект" };
    let title = format!("{what} «{name}» уже есть в «{dest}»");
    let gone = match (q.kind, q.forever) {
        (ClashKind::Folders, false) => "прежняя папка уйдёт в корзину.",
        (ClashKind::Folders, true) => "прежняя папка удалится навсегда: на этом диске нет корзины.",
        (ClashKind::Other, false) => "прежний уйдёт в корзину.",
        (ClashKind::Other, true) => "прежний удалится навсегда: на этом диске нет корзины.",
    };
    let sub = match q.kind {
        ClashKind::Folders => format!("Объединить — сложить всё в одну папку. Заменить — {gone}"),
        ClashKind::Other => format!("Заменить — {gone}"),
    };
    (title, sub)
}

/// The label of a choice's button.
pub fn choice_label(c: Choice) -> &'static str {
    match c {
        Choice::Skip => "Пропустить",
        Choice::KeepBoth => "Оставить оба",
        Choice::Merge => "Объединить",
        Choice::Replace => "Заменить",
    }
}

#[cfg(test)]
mod tests {
    use super::*;
    use crate::app::tests::{home, opened};
    use std::{fs, path::Path};

    /// Copy `a.txt` from `src` into `dest`, where one is already, and
    /// wait for the question.
    fn asked(app: &mut FilesApp, src: &Path, dest: &Path) {
        app.transfer(&[src.join("a.txt"), src.join("b.txt")], dest, true);
        app.wait_idle();
        assert!(app.clash().is_some(), "the question came");
    }

    fn setup(h: &Path) -> (std::path::PathBuf, std::path::PathBuf) {
        let (src, dest) = (h.join("src"), h.join("dest"));
        fs::create_dir_all(&src).unwrap();
        fs::create_dir_all(&dest).unwrap();
        for d in [&src, &dest] {
            fs::write(d.join("a.txt"), d.file_name().unwrap().as_encoded_bytes()).unwrap();
            fs::write(d.join("b.txt"), d.file_name().unwrap().as_encoded_bytes()).unwrap();
        }
        (src, dest)
    }

    #[test]
    fn a_taken_name_asks_and_for_all_answers_the_rest() {
        // The process's own trash, on the disk the folders are made on: without it
        // the question said «навсегда» whenever this test ran before one that set it.
        crate::ops::tests::test_trash();
        let h = home("clash-all");
        let (src, dest) = setup(&h);
        let mut app = opened(&h);
        asked(&mut app, &src, &dest);
        let q = app.clash().unwrap().clone();
        assert_eq!(q.dst, dest.join("a.txt"));
        assert!(q.more && q.choices() == [Choice::Skip, Choice::KeepBoth, Choice::Replace]);
        assert_eq!(clash_text(&q, "dest").0, "Объект «a.txt» уже есть в «dest»");
        assert_eq!(clash_text(&q, "dest").1, "Заменить — прежний уйдёт в корзину.");
        let forever = crate::ops::Question { forever: true, ..q.clone() };
        assert_eq!(clash_text(&forever, "dest").1, "Заменить — прежний удалится навсегда: на этом диске нет корзины.");
        app.toggle_clash_all();
        app.answer_clash(Choice::Skip);
        app.wait_idle();
        assert!(app.clash().is_none(), "b.txt was not asked: «для всех»");
        assert_eq!(fs::read_to_string(dest.join("a.txt")).unwrap(), "dest");
        assert_eq!(fs::read_to_string(dest.join("b.txt")).unwrap(), "dest");
        assert_eq!(fs::read_dir(&dest).unwrap().count(), 2, "both skipped");
        fs::remove_dir_all(h).unwrap();
    }

    #[test]
    fn a_closed_window_keeps_both_instead_of_asking_nobody() {
        // #929: the question stayed in the queue of a window that was gone,
        // and the job, the disk's queue and the process waited for good.
        let h = home("clash-gone");
        let (src, dest) = setup(&h);
        let mut app = opened(&h);
        asked(&mut app, &src, &dest);
        app.unattended();
        app.wait_idle();
        assert!(app.clash().is_none() && !app.busy(), "the job ended without an answer");
        assert_eq!(fs::read_to_string(dest.join("a.txt")).unwrap(), "dest", "nothing written over");
        assert_eq!(fs::read_dir(&dest).unwrap().count(), 4, "both of each are kept");
        // One started before the close and asking after it is answered too.
        fs::write(src.join("c.txt"), "src").unwrap();
        fs::write(dest.join("c.txt"), "dest").unwrap();
        app.transfer(&[src.join("c.txt")], &dest, true);
        app.wait_idle();
        assert!(app.clash().is_none() && !app.busy());
        assert_eq!(fs::read_dir(&dest).unwrap().count(), 6);
        fs::remove_dir_all(h).unwrap();
    }

    #[test]
    fn esc_cancels_the_job_that_asks() {
        let h = home("clash-esc");
        let (src, dest) = setup(&h);
        let mut app = opened(&h);
        asked(&mut app, &src, &dest);
        app.cancel_clash();
        app.wait_idle();
        assert!(app.clash().is_none() && !app.busy(), "the job ended");
        assert_eq!(fs::read_dir(&dest).unwrap().count(), 2, "nothing copied, nothing replaced");
        fs::remove_dir_all(h).unwrap();
    }
}
