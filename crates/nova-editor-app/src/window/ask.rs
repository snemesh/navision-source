// SPDX-License-Identifier: FSL-1.1-ALv2
// Copyright (c) 2026 Sergey Nemesh <snemesh@gmail.com>
//! The questions the window asks before something is lost, and what each
//! answer does: a tab or the window closed with changes («Сохранить», «Не
//! сохранять»), and a save over a file someone else changed on the disk
//! since it was read («Перезаписать» it with the editor's text, or
//! «Перечитать» it and let the editor's changes go).

use super::EditorWindow;
use crate::disk::{Expect, Job, Why};
use crate::doc::Doc;
use crate::ui::{Answer, Sheet};
use nova_app::Cx;

/// What waits for saves to land.
#[derive(Debug, Clone, Copy, PartialEq, Eq)]
pub enum Closing {
    /// The tab of this document closes once it is saved.
    Tab(u64),
    /// The window closes once nothing is left unsaved.
    Window,
}

/// What a question is about.
#[derive(Debug, Clone, Copy, PartialEq, Eq)]
pub enum About {
    Close(Closing),
    /// The file of this document changed on the disk; a save waits.
    Disk(u64),
}

/// The question on screen and what it is about.
#[derive(Debug, Clone)]
pub struct Guard {
    pub sheet: Sheet,
    pub what: About,
}

/// The question before closing `docs`, the changed ones.
pub fn closing(docs: &[&Doc]) -> Option<Sheet> {
    let (save, discard) = ("Сохранить", "Не сохранять");
    Some(match docs {
        [] => return None,
        [one] => Sheet { title: format!("Сохранить изменения в «{}»?", one.name()), text: "Если не сохранить, изменения пропадут.".into(), save, discard },
        many => Sheet { title: format!("Сохранить изменения в {} файлах?", many.len()), text: "Если не сохранить, изменения во всех них пропадут.".into(), save: "Сохранить все", discard },
    })
}

/// The question before a save over a file changed on the disk.
pub fn changed(doc: &Doc) -> Sheet {
    Sheet {
        title: format!("«{}» изменён на диске", doc.name()),
        text: "Его изменили вне редактора, пока он был открыт.".into(),
        save: "Перезаписать",
        discard: "Перечитать",
    }
}

impl EditorWindow {
    /// Ask about the save of tab `i` that found its file changed. A
    /// question already up goes first; this one is asked after it.
    pub(super) fn ask_changed(&mut self, i: usize) {
        if self.guard.is_some() {
            self.tabs[i].doc.outside = true;
            let id = self.tabs[i].doc.id;
            if !self.waiting.contains(&id) {
                self.waiting.push(id);
            }
            return;
        }
        self.active = i;
        self.guard = Some(Guard { sheet: changed(&self.tabs[i].doc), what: About::Disk(self.tabs[i].doc.id) });
    }

    pub(super) fn answer(&mut self, cx: &mut Cx, a: Answer) {
        let Some(guard) = self.guard.take() else { return };
        cx.redraw();
        self.decide(cx, a, guard.what);
        // A save that found its file changed while this was up asks now.
        while self.guard.is_none() && !self.waiting.is_empty() {
            let id = self.waiting.remove(0);
            // Still something to save.
            if let Some(i) = self.index(id).filter(|&i| self.tabs[i].doc.dirty()) {
                self.ask_changed(i);
            }
        }
    }

    fn decide(&mut self, cx: &mut Cx, a: Answer, what: About) {
        match (a, what) {
            (Answer::Cancel, _) => self.after = None,
            (Answer::Discard, About::Close(Closing::Tab(id))) => {
                if let Some(i) = self.index(id) {
                    self.remove(i);
                }
            }
            (Answer::Discard, About::Close(Closing::Window)) => {
                // The user's own answer: nothing of it is kept for a next editor.
                self.keep_nothing();
                cx.close();
            }
            (Answer::Save, About::Close(what)) => {
                self.after = Some(what);
                match what {
                    Closing::Tab(id) => {
                        if let Some(i) = self.index(id) {
                            self.save(i);
                        }
                    }
                    Closing::Window => {
                        for i in 0..self.tabs.len() {
                            if self.tabs[i].doc.dirty() && self.tabs[i].doc.save_path().is_some() {
                                self.save(i);
                            }
                        }
                    }
                }
                self.proceed(cx);
            }
            (Answer::Save, About::Disk(id)) => {
                if let Some(i) = self.index(id) {
                    self.save_over(i, Expect::Any);
                }
            }
            (Answer::Discard, About::Disk(id)) => {
                if let Some(path) = self.index(id).and_then(|i| self.tabs[i].doc.path.clone()) {
                    self.disk.push(Job::Load { id, path, why: Why::Asked });
                }
            }
        }
    }
}

#[cfg(test)]
mod tests {
    use super::super::tests::{dir, settle, window};
    use super::*;
    use crate::launch::Open;
    use nova_app::App;

    /// A window with `file` open, settled.
    fn open(file: &std::path::Path) -> EditorWindow {
        let mut w = window(vec![Open { path: file.to_path_buf(), line: None }], vec![]);
        settle(&mut w);
        w
    }

    #[test]
    fn a_save_over_an_agents_change_asks_and_overwrites_only_when_told() {
        let d = dir("conflict");
        let file = d.join("lib.rs");
        std::fs::write(&file, "fn a() {}\n").unwrap();
        let mut w = open(&file);
        w.tabs[0].doc.buf.type_text("// mine\n");
        // An agent rewrites the file meanwhile (no watcher in this test: the save finds it).
        std::fs::write(&file, "fn agent() {}\n").unwrap();
        w.save(0);
        settle(&mut w);
        assert_eq!(std::fs::read_to_string(&file).unwrap(), "fn agent() {}\n", "nothing written blindly");
        let g = w.guard.as_ref().expect("asked");
        assert_eq!((g.what, g.sheet.save, g.sheet.discard), (About::Disk(w.tabs[0].doc.id), "Перезаписать", "Перечитать"));
        assert!(w.tabs[0].doc.dirty() && w.tabs[0].doc.saving.is_none());
        w.answer(&mut Cx::default(), Answer::Cancel);
        assert!(w.guard.is_none() && w.tabs[0].doc.dirty(), "cancelled: the text stays, unsaved");
        w.save(0);
        settle(&mut w);
        w.answer(&mut Cx::default(), Answer::Save);
        settle(&mut w);
        assert_eq!(std::fs::read_to_string(&file).unwrap(), "// mine\nfn a() {}\n");
        assert!(!w.tabs[0].doc.dirty());
        // Changed again on the disk; this time the editor reads it.
        std::fs::write(&file, "fn later() {}\n").unwrap();
        w.tabs[0].doc.buf.type_text("x");
        w.save(0);
        settle(&mut w);
        w.answer(&mut Cx::default(), Answer::Discard);
        settle(&mut w);
        assert_eq!((w.tabs[0].doc.buf.text().as_str(), w.tabs[0].doc.dirty()), ("fn later() {}\n", false));
        std::fs::remove_dir_all(d).unwrap();
    }

    #[test]
    fn a_save_refused_while_another_question_is_up_is_asked_about_after_it() {
        let d = dir("conflict-wait");
        let (a, b) = (d.join("a.txt"), d.join("b.txt"));
        std::fs::write(&a, "a").unwrap();
        std::fs::write(&b, "b").unwrap();
        let mut w = window(vec![Open { path: a.clone(), line: None }, Open { path: b.clone(), line: None }], vec![]);
        settle(&mut w);
        for (i, f) in [(0, &a), (1, &b)] {
            w.tabs[i].doc.buf.type_text("mine ");
            std::fs::write(f, "theirs").unwrap();
        }
        w.save(0);
        settle(&mut w);
        w.save(1);
        settle(&mut w);
        assert_eq!(w.guard.as_ref().map(|g| g.what), Some(About::Disk(w.tabs[0].doc.id)), "the first question is up");
        w.answer(&mut Cx::default(), Answer::Save);
        assert_eq!(w.guard.as_ref().map(|g| g.what), Some(About::Disk(w.tabs[1].doc.id)), "then the waiting one is asked");
        w.answer(&mut Cx::default(), Answer::Save);
        settle(&mut w);
        assert_eq!((std::fs::read_to_string(&a).unwrap(), std::fs::read_to_string(&b).unwrap()), ("mine a".into(), "mine b".into()));
        std::fs::remove_dir_all(d).unwrap();
    }

    #[test]
    fn closing_waits_for_the_answer_about_a_changed_file() {
        let d = dir("conflict-close");
        let file = d.join("a.txt");
        std::fs::write(&file, "one").unwrap();
        let mut w = open(&file);
        w.tabs[0].doc.buf.type_text("mine ");
        std::fs::write(&file, "theirs").unwrap();
        assert!(!w.may_close(&mut Cx::default()));
        let mut cx = Cx::default();
        w.answer(&mut cx, Answer::Save);
        settle(&mut w);
        assert!(matches!(w.guard.as_ref().map(|g| g.what), Some(About::Disk(_))), "the save found the change and asks");
        let mut cx = Cx::default();
        w.answer(&mut cx, Answer::Save);
        let until = std::time::Instant::now() + std::time::Duration::from_secs(5);
        while !cx.requests().contains(&nova_app::Request::Close) {
            w.take_answers(&mut cx);
            assert!(std::time::Instant::now() < until, "the window never closed");
            std::thread::sleep(std::time::Duration::from_millis(2));
        }
        assert_eq!(std::fs::read_to_string(&file).unwrap(), "mine one");
        std::fs::remove_dir_all(d).unwrap();
    }
}
