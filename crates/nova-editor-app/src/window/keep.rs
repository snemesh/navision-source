// SPDX-License-Identifier: FSL-1.1-ALv2
// Copyright (c) 2026 Sergey Nemesh <snemesh@gmail.com>
//! Texts not saved yet, kept on the disk while they are edited
//! (`crate::recover`): a document with changes is written to this
//! editor's folder of kept texts every few seconds, by the disk's worker,
//! and let go once it is saved, read again or closed. What an editor that
//! is gone left there opens here in tabs of its own, as changed text.

use super::alarm::Alarm;
use super::EditorWindow;
use crate::disk::Job;
use crate::doc::{Doc, State};
use crate::recover::{Form, Kept, Store, MAX};
use crate::view::Tab;
use std::collections::HashMap;
use std::path::PathBuf;
use std::time::{Duration, Instant};

/// A changed text is written again no sooner than this after it was last
/// written (or first seen changed). Why: what a crash may cost is the
/// typing of these seconds; the write is a whole copy of the text, so a
/// big one must not be written at every key.
const EVERY: Duration = Duration::from_secs(3);

/// One document's kept text.
#[derive(Debug)]
struct Held {
    /// The revision of the text written (every edit is a new one, typing
    /// on in one step of undo too); None: nothing written yet.
    state: Option<u64>,
    /// When it was written, or first seen changed.
    at: Instant,
    file: PathBuf,
}

/// What this window keeps, by document.
#[derive(Default)]
pub(super) struct Keeping {
    /// None: nothing is kept (tests; no folder could be made).
    store: Option<Store>,
    held: HashMap<u64, Held>,
    /// Wakes the window when the next text is due, drawn or not (a hidden
    /// window is not drawn); None with no store.
    alarm: Option<Alarm>,
}

impl EditorWindow {
    /// Keep texts not saved yet in `store`, and open what editors that are
    /// gone left (`found`), each in a tab: changed text, of the file it
    /// was, to be saved or closed as any other.
    pub fn keeping(mut self, store: Store, found: Vec<Kept>) -> Self {
        self.keeping.store = Some(store);
        self.keeping.alarm = Some(Alarm::new(self.waker.clone()));
        let now = Instant::now();
        let names: Vec<String> = found.iter().filter_map(|k| Some(k.path.as_deref()?.file_name()?.to_string_lossy().into_owned())).collect();
        let n = found.len();
        for kept in found {
            let id = self.id();
            // The new document nobody typed in makes way, its number with it.
            let named = self.tabs.iter().map(|t| &t.doc).filter(|d| d.path.is_none() && !d.blank());
            let untitled = named.map(|d| d.untitled).max().map_or(1, |n| n + 1);
            let tab = Tab::new(Doc::recovered(id, untitled, kept.path, &kept.text, kept.form));
            // It is kept already, where it was taken over to.
            self.keeping.held.insert(id, Held { state: Some(tab.doc.buf.revision()), at: now, file: kept.file });
            match self.tabs.get(self.active) {
                Some(t) if t.doc.blank() => self.tabs[self.active] = tab,
                _ => self.tabs.push(tab),
            }
        }
        if n > 0 {
            let which = if names.is_empty() { String::new() } else { format!(" ({})", names.join(", ")) };
            self.note(format!("Редактор закрылся, не сохранив текст{which}: он открыт снова — сохраните его"));
        }
        self
    }

    /// Write what changed since it was last kept and is due, let go of
    /// what needs no keeping any more.
    pub(super) fn keep(&mut self, now: Instant) {
        if self.keeping.store.is_none() {
            return;
        }
        let Keeping { store, held, .. } = &mut self.keeping;
        // Closed tabs: the user answered for their text.
        let open: Vec<u64> = self.tabs.iter().map(|t| t.doc.id).collect();
        held.retain(|id, h| {
            let stays = open.contains(id);
            if !stays && h.state.is_some() {
                self.disk.push(Job::Forget { file: h.file.clone() });
            }
            stays
        });
        for doc in self.tabs.iter().map(|t| &t.doc).filter(|d| d.state == State::Ready) {
            if !doc.dirty() {
                // Saved, read again or undone back to the file: the file has it.
                if let Some(h) = held.remove(&doc.id).filter(|h| h.state.is_some()) {
                    self.disk.push(Job::Forget { file: h.file });
                }
                continue;
            }
            let state = doc.buf.revision();
            let file = || store.as_ref().map(|s| s.file(doc.id)).unwrap_or_default();
            let h = held.entry(doc.id).or_insert_with(|| Held { state: None, at: now, file: file() });
            if h.state == Some(state) || now < h.at + EVERY {
                continue;
            }
            (h.state, h.at) = (Some(state), now);
            let text = doc.buf.snapshot();
            if text.len_bytes() <= MAX {
                let form = Form { eol: doc.eol, bom: doc.bom };
                self.disk.push(Job::Keep { file: h.file.clone(), path: doc.path.clone(), text, form });
            }
        }
    }

    /// Keep what is due (`keep`) and set the alarm for the next turn: the
    /// window's events and wakes call it, never its frames, so a hidden
    /// window keeps its text too, and one with nothing waiting sleeps.
    pub(super) fn keep_due(&mut self, now: Instant) {
        self.keep(now);
        if let Some(alarm) = &self.keeping.alarm {
            alarm.set(self.keep_at());
        }
    }

    /// When the next text is due to be kept, if any waits: as it is, a
    /// moment passed too (it is kept at the alarm's wake, not at a frame).
    pub(super) fn keep_at(&self) -> Option<Instant> {
        self.keeping.store.as_ref()?;
        let waits = |d: &Doc| self.keeping.held.get(&d.id).filter(|h| h.state != Some(d.buf.revision())).map(|h| h.at + EVERY);
        self.tabs.iter().map(|t| &t.doc).filter(|d| d.state == State::Ready && d.dirty()).filter_map(waits).min()
    }

    /// The window closes by the user's own answer: nothing is kept for a
    /// next editor.
    pub(super) fn keep_nothing(&mut self) {
        self.keeping.held.clear();
        self.keeping.alarm = None;
        if let Some(store) = self.keeping.store.take() {
            store.discard();
        }
    }

    pub(super) fn on_kept(&mut self, result: Result<(), String>) {
        if let Err(why) = result {
            tracing::warn!(why, "a text not saved yet could not be kept");
        }
    }
}

#[cfg(test)]
mod tests {
    use super::super::tests::{dir, settle, window};
    use super::*;
    use crate::launch::Open;
    use crate::ui::Answer;
    use nova_app::Cx;

    /// What is kept under `root`, by any editor: (the document's file, its text).
    fn kept(root: &std::path::Path) -> Vec<(Option<PathBuf>, String)> {
        let mut all = Vec::new();
        for dir in std::fs::read_dir(root).into_iter().flatten().filter_map(Result::ok) {
            for f in std::fs::read_dir(dir.path()).unwrap().filter_map(Result::ok).filter(|f| f.file_name() != "lock") {
                let text = std::fs::read_to_string(f.path()).unwrap();
                let mut lines = text.splitn(3, '\n');
                let (_, path, text) = (lines.next(), lines.next().unwrap(), lines.next().unwrap());
                all.push(((!path.is_empty()).then(|| PathBuf::from(path)), text.to_owned()));
            }
        }
        all.sort();
        all
    }

    /// The editor ends as a crash does: nothing of it runs any more, its folder of kept texts stays.
    fn crash(w: EditorWindow, root: &std::path::Path) {
        std::mem::forget(w);
        for dir in std::fs::read_dir(root).unwrap().filter_map(Result::ok) {
            // The lock a dead process would have let go of.
            std::fs::remove_file(dir.path().join("lock")).unwrap();
        }
    }

    /// #974: an editor that ended without asking took the text not saved with it.
    #[test]
    fn text_not_saved_is_kept_and_let_go_once_saved() {
        let d = dir("keep");
        let (root, file) = (d.join("kept"), d.join("notes.md"));
        std::fs::write(&file, "# hi\n").unwrap();
        let mut w = window(vec![Open { path: file.clone(), line: None }], vec![]).keeping(Store::open(&root).unwrap(), Vec::new());
        settle(&mut w);
        let t0 = Instant::now();
        w.keep(t0);
        assert_eq!(kept(&root), [], "nothing changed: nothing kept");
        w.tabs[0].doc.buf.type_text("draft ");
        w.keep(t0);
        settle(&mut w);
        assert_eq!(kept(&root), [], "not at every key");
        assert_eq!(w.keep_at(), Some(t0 + EVERY), "the alarm wakes the window when it is due, typing or not");
        w.keep(t0 + EVERY);
        settle(&mut w);
        assert_eq!(kept(&root), [(Some(file.clone()), "draft # hi\n".into())]);
        assert_eq!(std::fs::read_to_string(&file).unwrap(), "# hi\n", "the file itself is not touched");
        assert_eq!(w.keep_at(), None, "kept as it is: nothing waits");
        w.tabs[0].doc.buf.type_text("2 ");
        w.keep(t0 + EVERY + Duration::from_secs(1));
        settle(&mut w);
        assert_eq!(kept(&root)[0].1, "draft # hi\n", "the next write waits its turn");
        w.keep(t0 + EVERY * 2);
        settle(&mut w);
        assert_eq!(kept(&root)[0].1, "draft 2 # hi\n");
        w.save(0);
        settle(&mut w);
        w.keep(t0 + EVERY * 2);
        settle(&mut w);
        assert_eq!(kept(&root), [], "saved: the file has it");
        // A document with no file of its own, and a tab closed by the user's answer.
        w.new_doc();
        w.tabs[1].doc.buf.type_text("без названия");
        w.keep(t0);
        w.keep(t0 + EVERY);
        settle(&mut w);
        assert_eq!(kept(&root), [(None, "без названия".into())]);
        w.close_tab(1);
        w.answer(&mut Cx::default(), Answer::Discard);
        w.keep(t0 + EVERY);
        settle(&mut w);
        assert_eq!((w.tabs.len(), kept(&root)), (1, vec![]), "«Не сохранять»: not kept either");
        std::fs::remove_dir_all(d).unwrap();
    }

    /// #2061: a hidden window is not drawn, and the copy was written only
    /// from `draw`, its turn given as a redraw always 10 ms ahead: the loop
    /// woke 100 times a second while nothing was kept.
    #[test]
    fn a_window_not_drawn_keeps_its_text_and_asks_for_no_frame() {
        let d = dir("keep-hidden");
        let (root, file) = (d.join("kept"), d.join("notes.md"));
        std::fs::write(&file, "# hi\n").unwrap();
        let mut w = window(vec![Open { path: file.clone(), line: None }], vec![]).keeping(Store::open(&root).unwrap(), Vec::new());
        settle(&mut w);
        w.toast = None;
        let t0 = Instant::now();
        w.tabs[0].doc.buf.type_text("draft ");
        w.keep(t0);
        assert_eq!(nova_app::App::redraw_at(&w), None, "keeping the text needs no frame");
        let late = t0 + EVERY * 2;
        assert_eq!(w.keep_at(), Some(t0 + EVERY), "a turn missed stays where it was, not pushed on at every pass");
        // The alarm's wake, with no frame drawn.
        w.keep_due(late);
        settle(&mut w);
        assert_eq!(kept(&root), [(Some(file.clone()), "draft # hi\n".into())]);
        assert_eq!(w.keep_at(), None, "kept: nothing waits");
        std::fs::remove_dir_all(d).unwrap();
    }

    #[test]
    fn the_next_editor_opens_what_a_crashed_one_never_saved() {
        let d = dir("recover");
        let (root, file) = (d.join("kept"), d.join("main.rs"));
        std::fs::write(&file, "fn main() {}\n").unwrap();
        let mut w = window(vec![Open { path: file.clone(), line: None }], vec![]).keeping(Store::open(&root).unwrap(), Vec::new());
        settle(&mut w);
        w.tabs[0].doc.buf.type_text("// не сохранено\n");
        w.new_doc();
        w.tabs[1].doc.buf.type_text("заметка");
        let t0 = Instant::now();
        w.keep(t0);
        w.keep(t0 + EVERY);
        settle(&mut w);
        crash(w, &root);

        let store = Store::open(&root).unwrap();
        let found = store.adopt(&root);
        let mut w = window(vec![], vec![]).keeping(store, found);
        settle(&mut w);
        let tabs: Vec<_> = w.tabs.iter().map(|t| (t.doc.path.clone(), t.doc.buf.text(), t.doc.dirty())).collect();
        assert_eq!(tabs, [(Some(file.clone()), "// не сохранено\nfn main() {}\n".into(), true), (None, "заметка".into(), true)], "in place of the blank document");
        assert_eq!((w.tabs[0].doc.name().as_str(), w.tabs[1].doc.name().as_str()), ("main.rs", "Без названия"));
        assert!(w.toast.as_ref().is_some_and(|t| t.0.contains("main.rs") && !t.2), "the footer says what happened: {:?}", w.toast);
        assert_eq!(kept(&root).len(), 2, "still kept, should this editor end the same way");
        // The file on the disk is not what the text was typed over, as far
        // as this editor knows: a save over it asks first.
        w.save(0);
        settle(&mut w);
        assert!(w.guard.is_some(), "asked before the file is written over");
        assert_eq!(std::fs::read_to_string(&file).unwrap(), "fn main() {}\n");
        w.answer(&mut Cx::default(), Answer::Save);
        settle(&mut w);
        assert_eq!(std::fs::read_to_string(&file).unwrap(), "// не сохранено\nfn main() {}\n");
        w.keep(t0);
        settle(&mut w);
        assert_eq!(kept(&root), [(None, "заметка".into())], "the saved one is let go");
        // Closing the window and answering «Не сохранять» leaves nothing behind.
        let mut cx = Cx::default();
        assert!(!nova_app::App::may_close(&mut w, &mut cx));
        w.answer(&mut cx, Answer::Discard);
        assert_eq!(kept(&root), []);
        assert_eq!(Store::open(&root).unwrap().adopt(&root), [], "and nothing for the editor after it");
        std::fs::remove_dir_all(d).unwrap();
    }
}
