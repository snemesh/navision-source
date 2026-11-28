// SPDX-License-Identifier: FSL-1.1-ALv2
// Copyright (c) 2026 Sergey Nemesh <snemesh@gmail.com>
//! Opening, saving and closing: files are read and written on the disk
//! worker, «Открыть…» and «Сохранить как…» ask the file chooser, and a
//! tab or the window with unsaved changes asks before they are lost —
//! «Сохранить» then waits for the saves to land (and for a name, for a
//! document that has none) before it closes.

use super::ask::{self, About, Closing, Guard};
use super::EditorWindow;
use crate::chooser::{request, Ask};
use crate::disk::{Done, Expect, Job, Refused, Why};
use crate::doc::Doc;
use crate::view::Tab;
use nova_app::Cx;
use std::path::PathBuf;

impl EditorWindow {
    /// `path` in a tab, at `line`: the tab it is open in already, else a
    /// new one — in place of a new document nobody typed in.
    pub(super) fn open(&mut self, path: PathBuf, line: Option<u32>) {
        if let Some(i) = self.tabs.iter().position(|t| t.doc.path.as_deref() == Some(path.as_path())) {
            self.active = i;
            if let Some(n) = line {
                self.tabs[i].doc.go_to_line(n);
                self.tabs[i].view.follow = true;
            }
            return;
        }
        let id = self.id();
        let tab = Tab::new(Doc::loading(id, path.clone(), line));
        match self.tabs.get(self.active) {
            Some(t) if t.doc.blank() => self.tabs[self.active] = tab,
            _ => {
                self.tabs.push(tab);
                self.active = self.tabs.len() - 1;
            }
        }
        self.disk.push(Job::Load { id, path, why: Why::Open });
    }

    /// A new empty document in a tab of its own.
    pub(super) fn new_doc(&mut self) {
        let n = self.tabs.iter().filter(|t| t.doc.path.is_none()).map(|t| t.doc.untitled).max().map_or(1, |n| n + 1);
        let id = self.id();
        self.tabs.push(Tab::new(Doc::untitled(id, n)));
        self.active = self.tabs.len() - 1;
    }

    /// Close tab `i`, asking first when it holds changes.
    pub(super) fn close_tab(&mut self, i: usize) {
        let Some((dirty, id)) = self.tabs.get(i).map(|t| (t.doc.dirty(), t.doc.id)) else { return };
        if !dirty {
            return self.remove(i);
        }
        self.active = i;
        let sheet = ask::closing(&[&self.tabs[i].doc]);
        self.guard = sheet.map(|sheet| Guard { sheet, what: About::Close(Closing::Tab(id)) });
    }

    pub(super) fn remove(&mut self, i: usize) {
        if i >= self.tabs.len() {
            return;
        }
        // Its formatter is not waited for any more.
        if self.formatting.as_ref().is_some_and(|f| f.0 == self.tabs[i].doc.id) {
            self.stop_format();
        }
        self.tabs.remove(i);
        if i < self.active || self.active >= self.tabs.len() {
            self.active = self.active.saturating_sub(1);
        }
    }

    /// Save tab `i` where it was read from, or ask where when it has no
    /// file it may be saved over. A file changed on the disk since is not
    /// written over: the save asks first.
    pub(super) fn save(&mut self, i: usize) {
        let Some(expect) = self.tabs.get(i).map(|t| t.doc.expect()) else { return };
        self.save_over(i, expect);
    }

    /// Save tab `i` if what is on the disk is what `expect` says.
    pub(super) fn save_over(&mut self, i: usize, expect: Expect) {
        let Some(path) = self.tabs.get(i).map(|t| t.doc.save_path().map(|p| p.to_path_buf())) else { return };
        match path {
            Some(path) => self.write(i, path, expect),
            None => self.save_as(i),
        }
    }

    /// Write tab `i` to `path`. The tab takes the path only once the
    /// save lands: a failed «Сохранить как…» leaves it on its own file.
    fn write(&mut self, i: usize, path: PathBuf, expect: Expect) {
        let Some(doc) = self.tabs.get_mut(i).map(|t| &mut t.doc) else { return };
        if doc.saving.is_some() || doc.state != crate::doc::State::Ready {
            return;
        }
        let lossy = doc.lossy();
        let (text, state) = doc.begin_save();
        self.disk.push(Job::Save { id: doc.id, path, text, eol: doc.eol, bom: doc.bom, state, expect, lossy });
    }

    /// Ask the chooser where to save tab `i`.
    pub(super) fn save_as(&mut self, i: usize) {
        let Some(doc) = self.tabs.get(i).map(|t| &t.doc) else { return };
        let folder = doc.path.as_deref().and_then(|p| p.parent()).map_or_else(|| self.folder.clone(), |p| p.to_path_buf());
        let name = if doc.path.is_some() { doc.name() } else { format!("{}.txt", doc.name()) };
        let ask = Ask::SaveAs(doc.id);
        let pick = request(&ask, &folder, &name, doc.path.as_deref());
        if !self.choosing.start(self.chooser.clone(), ask, pick, self.waker.clone()) {
            self.after = None;
        }
    }

    /// Ask the chooser for files to open.
    pub(super) fn open_dialog(&mut self) {
        let folder = self.tabs.get(self.active).and_then(|t| t.doc.path.as_deref()?.parent().map(|p| p.to_path_buf())).unwrap_or_else(|| self.folder.clone());
        let pick = request(&Ask::Open, &folder, "", None);
        self.choosing.start(self.chooser.clone(), Ask::Open, pick, self.waker.clone());
    }

    pub(super) fn on_disk(&mut self, cx: &mut Cx, done: Done) {
        cx.redraw();
        match done {
            Done::Loaded { id, why, result } => {
                let Some(i) = self.index(id) else { return };
                if why != Why::Open {
                    return self.on_reread(cx, i, why, result);
                }
                let tab = &mut self.tabs[i];
                match result {
                    Ok(got) => tab.doc.loaded(got),
                    Err(why) => tab.doc.failed(why),
                }
                tab.view.follow = true;
            }
            Done::Saved { id, path, state, result } => {
                let Some(i) = self.index(id) else { return };
                match result {
                    Ok(stamp) => {
                        self.tabs[i].doc.saved(path, state, stamp);
                        self.tabs[i].view.asked = None;
                        // A note about the file («изменён на диске…») is past now.
                        if self.toast.as_ref().is_some_and(|t| !t.2) {
                            self.toast = None;
                        }
                    }
                    Err(Refused::Changed) => {
                        self.tabs[i].doc.saving = None;
                        self.ask_changed(i);
                    }
                    Err(Refused::Failed(why)) => {
                        self.tabs[i].doc.saving = None;
                        let name = self.tabs[i].doc.name();
                        self.say(format!("Не удалось сохранить «{name}»: {why}"));
                        self.after = None;
                    }
                }
                self.proceed(cx);
            }
            Done::Looked { id, stamp } => self.on_looked(id, stamp),
            Done::Kept(result) => self.on_kept(result),
        }
    }

    pub(super) fn on_chosen(&mut self, cx: &mut Cx, ask: Ask, paths: Result<Vec<PathBuf>, String>) {
        cx.redraw();
        let paths = match paths {
            Ok(p) => p,
            Err(why) => {
                self.say(format!("Не открыть окно выбора файла: {why}"));
                self.after = None;
                return;
            }
        };
        match ask {
            Ask::Open => {
                for p in paths {
                    self.open(p, None);
                }
            }
            Ask::SaveAs(id) => {
                let (Some(i), Some(path)) = (self.index(id), paths.into_iter().next()) else {
                    // Cancelled: nothing closes.
                    self.after = None;
                    return;
                };
                // Whatever is there is written over: the chooser asked.
                self.write(i, path, Expect::Any);
            }
        }
    }

    /// Go on with what waited for saves: close the tab or the window once
    /// nothing of it is left unsaved, asking for names on the way.
    pub(super) fn proceed(&mut self, cx: &mut Cx) {
        let Some(after) = self.after else { return };
        // A question about a changed file goes first.
        if self.guard.is_some() || self.choosing.open() || self.tabs.iter().any(|t| t.doc.saving.is_some()) {
            return;
        }
        match after {
            Closing::Tab(id) => {
                self.after = None;
                if let Some(i) = self.index(id).filter(|&i| !self.tabs[i].doc.dirty()) {
                    self.remove(i);
                }
            }
            Closing::Window => match self.tabs.iter().position(|t| t.doc.dirty()) {
                None => {
                    self.after = None;
                    self.keep_nothing();
                    cx.close();
                }
                // A document with no file of its own gets one now.
                Some(i) if self.tabs[i].doc.save_path().is_none() => {
                    self.active = i;
                    self.save_as(i);
                }
                // Changed again while it was being saved: once more.
                Some(i) => self.save(i),
            },
        }
    }
}

#[cfg(test)]
mod tests {
    use super::super::tests::{dir, settle, window};
    use super::super::ask::{About, Closing, Guard};
    use crate::launch::Open;
    use crate::ui::{Answer, Sheet};
    use nova_app::{App, Cx, Request};

    #[test]
    fn a_file_opens_edits_and_saves() {
        let d = dir("save");
        let file = d.join("main.rs");
        std::fs::write(&file, "fn main() {}\n").unwrap();
        let mut w = window(vec![Open { path: file.clone(), line: Some(1) }], vec![]);
        assert_eq!(w.tabs.len(), 1, "the file, no new document beside it");
        settle(&mut w);
        assert_eq!(w.tabs[0].doc.buf.text(), "fn main() {}\n");
        w.tabs[0].doc.buf.type_text("// NovaOS\n");
        w.save(0);
        settle(&mut w);
        assert_eq!(std::fs::read_to_string(&file).unwrap(), "// NovaOS\nfn main() {}\n");
        assert!(!w.tabs[0].doc.dirty());
        std::fs::remove_dir_all(d).unwrap();
    }

    #[test]
    fn a_file_open_already_comes_forward_and_a_blank_document_makes_way() {
        let d = dir("forward");
        let (a, b) = (d.join("a.txt"), d.join("b.txt"));
        std::fs::write(&a, "1\n2\n3\n").unwrap();
        std::fs::write(&b, "b").unwrap();
        let mut w = window(vec![], vec![]);
        w.open(a.clone(), None);
        assert_eq!(w.tabs.len(), 1, "the blank document made way");
        w.open(b.clone(), None);
        settle(&mut w);
        w.open(a.clone(), Some(3));
        assert_eq!((w.tabs.len(), w.active), (2, 0));
        assert_eq!(w.tabs[0].doc.buf.caret(), 4);
        std::fs::remove_dir_all(d).unwrap();
    }

    #[test]
    fn saving_a_new_document_asks_where_and_closing_waits_for_it() {
        let d = dir("save-as");
        let target = d.join("draft.txt");
        let mut w = window(vec![], vec![target.clone()]);
        w.tabs[0].doc.buf.type_text("hello");
        assert!(!w.may_close(&mut Cx::default()));
        let mut cx = Cx::default();
        w.answer(&mut cx, Answer::Save);
        assert!(w.choosing.open(), "no file of its own: the chooser asks where");
        let mut cx = Cx::default();
        let until = std::time::Instant::now() + std::time::Duration::from_secs(5);
        while !cx.requests().contains(&Request::Close) {
            w.take_answers(&mut cx);
            assert!(std::time::Instant::now() < until, "the window never closed");
            std::thread::sleep(std::time::Duration::from_millis(2));
        }
        assert_eq!(std::fs::read_to_string(&target).unwrap(), "hello");
        assert_eq!(w.tabs[0].doc.name(), "draft.txt");
        std::fs::remove_dir_all(d).unwrap();
    }

    #[test]
    fn a_tab_with_changes_asks_and_a_failed_save_keeps_it() {
        let d = dir("tab");
        let file = d.join("gone/a.txt");
        let mut w = window(vec![], vec![]);
        w.new_doc();
        assert_eq!(w.tabs[1].doc.name(), "Без названия 2");
        w.tabs[1].doc.buf.type_text("x");
        w.tabs[1].doc.path = Some(file);
        w.close_tab(1);
        assert!(matches!(w.guard, Some(Guard { what: About::Close(Closing::Tab(_)), .. })));
        w.answer(&mut Cx::default(), Answer::Save);
        settle(&mut w);
        assert_eq!(w.tabs.len(), 2, "the folder is missing: the tab stays");
        assert!(w.toast.as_ref().unwrap().0.starts_with("Не удалось сохранить «a.txt»"));
        w.close_tab(0);
        assert_eq!(w.tabs.len(), 1, "an untouched tab closes at once");
        w.guard = Some(Guard { sheet: Sheet { title: String::new(), text: String::new(), save: "", discard: "" }, what: About::Close(Closing::Tab(w.tabs[0].doc.id)) });
        w.answer(&mut Cx::default(), Answer::Discard);
        assert!(w.tabs.is_empty());
        std::fs::remove_dir_all(d).unwrap();
    }

    #[test]
    fn a_file_not_in_utf8_is_never_saved_over_and_a_failed_save_as_keeps_the_tab() {
        let d = dir("lossy");
        let file = d.join("cp1251.txt");
        std::fs::write(&file, b"\xcf\xf0\xe8\xe2\xe5\xf2\n").unwrap();
        // The chooser answers with the same file: the user agreed to replace it.
        let mut w = window(vec![Open { path: file.clone(), line: None }], vec![file.clone()]);
        settle(&mut w);
        assert!(w.tabs[0].doc.read_only.is_some());
        w.tabs[0].doc.buf.type_text("x");
        w.save(0);
        assert!(w.choosing.open(), "read only: the chooser asks where");
        settle(&mut w);
        assert!(w.toast.as_ref().unwrap().0.starts_with("Не удалось сохранить «cp1251.txt»: файл не в UTF-8"));
        assert!(w.tabs[0].doc.read_only.is_some() && w.tabs[0].doc.dirty());
        // A folder that is not there: the save fails, the tab stays on its file.
        let mut w = window(vec![Open { path: file.clone(), line: None }], vec![d.join("gone/x.txt")]);
        settle(&mut w);
        w.tabs[0].doc.buf.type_text("x");
        w.save(0);
        settle(&mut w);
        assert_eq!(w.tabs[0].doc.path.as_deref(), Some(file.as_path()), "the tab stays on its file");
        assert!(w.tabs[0].doc.read_only.is_some() && w.tabs[0].doc.dirty());
        assert_eq!(std::fs::read(&file).unwrap(), b"\xcf\xf0\xe8\xe2\xe5\xf2\n", "not a byte changed");
        std::fs::remove_dir_all(d).unwrap();
    }
}
