// SPDX-License-Identifier: FSL-1.1-ALv2
// Copyright (c) 2026 Sergey Nemesh <snemesh@gmail.com>
//! Questions before what cannot be undone: deleting for good (⌥⌘⌫,
//! Shift+Delete, «Удалить навсегда» in the trash) and emptying the trash.
//! Enter answers yes, Esc no; the window draws the question as a sheet.

use super::{FilesApp, Place};
use crate::OBJECTS;
use std::path::PathBuf;

/// A question waiting for its answer.
#[derive(Debug, Clone, PartialEq, Eq)]
pub enum Confirm {
    DeleteForever(Vec<PathBuf>),
    EmptyTrash,
    /// Tag `name` gone from the sidebar and from the `n` files it is on.
    DeleteTag(String, usize),
}

impl Confirm {
    /// The question and what it means, for the sheet.
    pub fn text(&self) -> (String, &'static str) {
        match self {
            Confirm::DeleteForever(paths) => {
                let title = match paths.as_slice() {
                    [one] => format!("Удалить «{}» навсегда?", one.file_name().map(|n| n.to_string_lossy().into_owned()).unwrap_or_default()),
                    many => format!("Удалить навсегда {}?", nova_words::count(many.len(), OBJECTS)),
                };
                (title, "Удалённое не попадёт в корзину. Это нельзя отменить.")
            }
            Confirm::EmptyTrash => ("Очистить корзину?".into(), "Все объекты в корзине будут удалены навсегда. Это нельзя отменить."),
            Confirm::DeleteTag(name, 0) => (format!("Удалить тег «{name}»?"), "Он исчезнет из боковой панели. Файлов с ним нет."),
            Confirm::DeleteTag(name, n) => {
                let what = if *n == 1 { "Тег снимется с файла, на котором стоит." } else { "Тег снимется со всех файлов, на которых стоит." };
                (format!("Удалить тег «{name}»?"), what)
            }
        }
    }

    /// The button that says yes.
    pub fn yes(&self) -> &'static str {
        match self {
            Confirm::DeleteForever(_) => "Удалить",
            Confirm::EmptyTrash => "Очистить",
            Confirm::DeleteTag(..) => "Удалить тег",
        }
    }
}

impl FilesApp {
    /// The question on screen, if any.
    pub fn confirm(&self) -> Option<&Confirm> {
        self.confirm.as_ref()
    }

    /// Ask before deleting the selection for good.
    pub fn ask_delete_forever(&mut self) {
        let paths = self.pane().selected_paths();
        if paths.is_empty() {
            return;
        }
        self.close_overlays();
        self.confirm = Some(Confirm::DeleteForever(paths));
    }

    /// Ask before tag `name` goes from the sidebar and its files.
    pub fn ask_delete_tag(&mut self, name: &str) {
        self.close_overlays();
        self.confirm = Some(Confirm::DeleteTag(name.to_owned(), self.tag_count(name)));
    }

    pub fn ask_empty_trash(&mut self) {
        self.close_overlays();
        self.confirm = Some(Confirm::EmptyTrash);
    }

    /// The answer: yes does it, no closes the question.
    pub fn answer(&mut self, yes: bool) {
        let Some(q) = self.confirm.take() else { return };
        if !yes {
            return;
        }
        match q {
            Confirm::DeleteForever(paths) => self.delete_forever(paths),
            Confirm::EmptyTrash => self.empty_trash(),
            Confirm::DeleteTag(name, _) => self.delete_tag(&name),
        }
    }

    /// In the trash, «delete» can only mean for good.
    pub(super) fn trash_or_delete(&mut self) {
        if self.place == Place::Trash {
            self.ask_delete_forever();
        } else {
            self.trash_selection();
        }
    }
}

#[cfg(test)]
mod tests {
    use crate::app::tests::{home, opened};
    use std::fs;

    #[test]
    fn deleting_for_good_asks_first() {
        let h = home("confirm");
        let mut app = opened(&h);
        let i = app.panes[0].position("setup.sh").unwrap();
        app.panes[0].select_only(i);
        app.ask_delete_forever();
        let q = app.confirm().unwrap().clone();
        assert_eq!(q.text().0, "Удалить «setup.sh» навсегда?");
        app.answer(false);
        assert!(app.confirm().is_none());
        app.wait_idle();
        assert!(h.join("setup.sh").exists(), "no is no");
        app.panes[0].select_only(i);
        app.ask_delete_forever();
        app.answer(true);
        app.wait_idle();
        assert!(!h.join("setup.sh").exists());
        assert!(!app.can_undo(), "nothing to undo: it is gone");
        fs::remove_dir_all(h).unwrap();
    }
}
