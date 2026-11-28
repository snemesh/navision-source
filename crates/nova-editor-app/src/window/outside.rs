// SPDX-License-Identifier: FSL-1.1-ALv2
// Copyright (c) 2026 Sergey Nemesh <snemesh@gmail.com>
//! Files changed outside the editor: the watcher (`crate::watch`) reports
//! an open file changed, the disk worker says which version is there now,
//! and a document whose text has no changes of its own is read again by
//! itself; one with changes keeps them, and its next save asks
//! (`ask`). A file deleted on the disk leaves its text in the editor,
//! counted as changed, so nothing is lost by closing it unawares.

use super::EditorWindow;
use crate::disk::{Got, Job, Stamp, Why};
use nova_app::Cx;

impl EditorWindow {
    /// Watch exactly the files of the tabs.
    pub(super) fn rewatch(&mut self) {
        let files = self.tabs.iter().filter_map(|t| t.doc.path.clone()).collect();
        self.watch.set(files);
    }

    /// The files the watcher reported: which version each is now.
    pub(super) fn on_watched(&mut self) {
        for path in self.watch.changed() {
            for t in self.tabs.iter().filter(|t| t.doc.path.as_deref() == Some(path.as_path())) {
                self.disk.push(Job::Look { id: t.doc.id, path: path.clone() });
            }
        }
    }

    /// The file of document `id` is version `stamp` (None: gone).
    pub(super) fn on_looked(&mut self, id: u64, stamp: Option<Stamp>) {
        let Some(i) = self.index(id) else { return };
        let doc = &mut self.tabs[i].doc;
        // A save under way says its own version when it lands.
        if doc.saving.is_some() || !doc.differs(stamp) {
            return;
        }
        let name = doc.name();
        match (stamp, doc.path.clone()) {
            (None, _) => {
                doc.gone();
                self.note(format!("«{name}» удалён или перенесён на диске: текст остался здесь"));
            }
            (Some(_), _) if doc.dirty() => {
                if !doc.outside {
                    doc.outside = true;
                    self.note(format!("«{name}» изменён на диске; ваши правки целы, при сохранении спрошу"));
                }
            }
            (Some(_), Some(path)) => self.disk.push(Job::Load { id, path, why: Why::Changed }),
            (Some(_), None) => {}
        }
    }

    /// Tab `i`'s file read again, because it changed (`why`).
    pub(super) fn on_reread(&mut self, cx: &mut Cx, i: usize, why: Why, result: Result<Option<Got>, String>) {
        let tab = &mut self.tabs[i];
        let name = tab.doc.name();
        match result {
            Err(e) => self.say(format!("Не удалось перечитать «{name}»: {e}")),
            // Typed into while it was being read: the typing stays.
            Ok(_) if why == Why::Changed && tab.doc.dirty() => tab.doc.outside = true,
            Ok(got) => {
                let scroll = tab.view.scroll;
                tab.view = crate::view::View { scroll, ..Default::default() };
                tab.doc.reloaded(got);
                if why == Why::Changed {
                    self.note(format!("«{name}» обновлён с диска"));
                }
            }
        }
        self.proceed(cx);
    }
}

#[cfg(test)]
mod tests {
    use super::super::tests::{dir, settle, window};
    use super::*;
    use crate::launch::Open;
    use std::time::{Duration, Instant};

    /// Write `file` with `text` again and again until `done` holds: the
    /// watch is added on the watcher's thread, so a write made before
    /// that is not seen.
    fn write_until(w: &mut EditorWindow, file: &std::path::Path, text: &str, done: impl Fn(&EditorWindow) -> bool) {
        let end = Instant::now() + Duration::from_secs(30);
        while !done(w) {
            std::fs::write(file, text).unwrap();
            let next = Instant::now() + Duration::from_millis(400);
            while Instant::now() < next && !done(w) {
                w.take_answers(&mut Cx::default());
                std::thread::sleep(Duration::from_millis(5));
            }
            assert!(Instant::now() < end, "the change was never noticed");
        }
    }

    #[test]
    fn an_unchanged_document_follows_its_file_and_a_changed_one_keeps_its_text() {
        let d = dir("outside");
        let file = d.join("main.rs");
        std::fs::write(&file, "fn main() {}\n").unwrap();
        let mut w = window(vec![Open { path: file.clone(), line: None }], vec![]);
        settle(&mut w);
        w.rewatch();
        // `git checkout` puts another version in place: read by itself.
        write_until(&mut w, &file, "// v2\nfn main() {}\n", |w| w.tabs[0].doc.buf.text().starts_with("// v2"));
        assert!(!w.tabs[0].doc.dirty());
        // With changes of its own the text stays, and the save asks.
        w.tabs[0].doc.buf.type_text("mine ");
        write_until(&mut w, &file, "// v3\n", |w| w.tabs[0].doc.outside);
        assert!(w.tabs[0].doc.buf.text().starts_with("mine // v2"));
        w.save(0);
        settle(&mut w);
        assert!(w.guard.is_some(), "asked before writing over v3");
        assert_eq!(std::fs::read_to_string(&file).unwrap(), "// v3\n");
        w.answer(&mut Cx::default(), crate::ui::Answer::Save);
        settle(&mut w);
        assert!(!w.tabs[0].doc.dirty() && w.toast.is_none(), "saved over: the note about the disk is gone");
        std::fs::remove_dir_all(d).unwrap();
    }

    #[test]
    fn a_deleted_file_leaves_its_text_changed() {
        let d = dir("outside-gone");
        let file = d.join("notes.md");
        std::fs::write(&file, "# hi\n").unwrap();
        let mut w = window(vec![Open { path: file.clone(), line: None }], vec![]);
        settle(&mut w);
        w.on_looked(w.tabs[0].doc.id, None);
        assert!(w.tabs[0].doc.dirty() && w.tabs[0].doc.buf.text() == "# hi\n");
        assert!(w.toast.as_ref().unwrap().0.contains("удалён"));
        // A save makes the file again.
        std::fs::remove_file(&file).unwrap();
        w.save(0);
        settle(&mut w);
        assert_eq!(std::fs::read_to_string(&file).unwrap(), "# hi\n");
        assert!(!w.tabs[0].doc.dirty());
        std::fs::remove_dir_all(d).unwrap();
    }
}
