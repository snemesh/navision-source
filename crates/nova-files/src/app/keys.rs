// SPDX-License-Identifier: FSL-1.1-ALv2
// Copyright (c) 2026 Sergey Nemesh <snemesh@gmail.com>
//! The list's keys, the best of Finder and Explorer: arrows move the
//! cursor, Home and End go to the first and the last item (with Shift the
//! selection grows there, as in Explorer), Space previews, Enter and F2 rename, ⌘↓ and ⌘O open, ⌘↑, Alt+↑
//! and ⌫ go up, ⌘[ ⌘] and Alt+←/→ go back and forward, ⌘⌫ and Delete
//! trash, ⌥⌘⌫ and Shift+Delete delete for good, ⌘C ⌘X ⌘V ⌥⌘V copy, cut
//! and paste files, ⌘D duplicates, ⌘Z ⇧⌘Z (⌘Y) undo and redo, ⇧⌘N makes a
//! folder, ⌥⌘N a file, ⌘I and Alt+Enter show «Свойства», ⌘L and ⇧⌘G type
//! an address, ⌘1…⌘4 change the view, ⌘R and F5 read the folder again,
//! ⇧⌘H goes home, ⌘A selects every item, ⌘F goes to the search field, and
//! letters typed jump to the item whose name starts with them. While a
//! text field has the keys they are its own (`fields`), not these.

use super::{Effect, FilesApp, View};
use nova_edit::latin;
use std::time::{Duration, Instant};

/// Letters typed within this of each other make one name to jump to.
const TYPING_GAP: Duration = Duration::from_millis(1000);

/// Keys the window reacts to (the shell translates evdev keys).
#[derive(Debug, Clone, Copy, PartialEq, Eq)]
pub enum Key {
    Up,
    Down,
    Left,
    Right,
    Enter,
    Backspace,
    Space,
    Tab,
    Escape,
    F2,
    F5,
    F6,
    Delete,
    Home,
    End,
    Char(char),
}

#[derive(Debug, Clone, Copy, Default, PartialEq, Eq)]
pub struct Mods {
    /// Ctrl or ⌘.
    pub cmd: bool,
    pub shift: bool,
    /// Alt or ⌥.
    pub alt: bool,
}

impl FilesApp {
    /// A key for the list while the window is focused; nothing while a text
    /// field has the keys (they go to [`FilesApp::field_key`] then). Returns
    /// an effect for the shell, if any.
    pub fn key(&mut self, key: Key, mods: Mods) -> Option<Effect> {
        if self.focus().is_some() {
            return None;
        }
        if self.clash().is_some() {
            match key {
                // The safe answer: nothing is lost.
                Key::Enter => self.answer_clash(crate::ops::Choice::KeepBoth),
                Key::Escape => self.cancel_clash(),
                _ => {}
            }
            return None;
        }
        if self.confirm.is_some() {
            match key {
                Key::Enter => self.answer(true),
                Key::Escape => self.answer(false),
                _ => {}
            }
            return None;
        }
        if key == Key::Escape {
            // Esc closes what is open; with nothing open it ends a search,
            // then stops the jobs.
            let nothing_open = self.menu.is_none() && !self.quicklook && self.props.is_none();
            if nothing_open && !self.query().is_empty() {
                self.clear_search();
            } else if nothing_open && self.busy() {
                self.cancel_jobs();
            } else {
                self.close_overlays();
            }
            return None;
        }
        if self.menu.is_some() {
            return None;
        }
        // «Свойства» are about what was selected when they opened.
        if self.props.is_some() && !(mods.cmd && latin_of(key) == Some('i')) {
            self.close_props();
        }
        let dual = self.view == View::Dual;
        let pane = self.pane_index();
        let cols = if self.view == View::Icons { self.grid_cols.get().max(1) as isize } else { 1 };
        let step = |app: &mut Self, d: isize| {
            app.pane_mut().step(d, mods.shift);
        };
        match key {
            Key::Space => self.quicklook = !self.quicklook,
            Key::Tab if dual => self.active = 1 - self.active,
            Key::F5 if dual => self.to_other_pane(true),
            Key::F6 if dual => self.to_other_pane(false),
            Key::F5 => self.reload(),
            Key::F2 => self.start_rename(),
            Key::Down if mods.cmd => return self.open_cursor(),
            Key::Enter if mods.alt => self.open_props(),
            Key::Enter if dual => {
                let i = self.pane().cursor()?;
                return self.open(pane, i);
            }
            Key::Up if mods.cmd || mods.alt => self.up(),
            Key::Left if mods.alt => self.back(),
            Key::Right if mods.alt => self.forward(),
            Key::Backspace if mods.cmd && mods.alt => self.ask_delete_forever(),
            Key::Backspace if mods.cmd => self.trash_or_delete(),
            Key::Delete if mods.shift => self.ask_delete_forever(),
            Key::Delete => self.trash_or_delete(),
            Key::Backspace => self.up(),
            // Letters by their key: a Russian layout works too.
            Key::Char(c) if mods.cmd => return self.command(latin(c), mods),
            Key::Enter => self.start_rename(),
            Key::Right if self.view == View::Icons => step(self, 1),
            Key::Left if self.view == View::Icons => step(self, -1),
            Key::Down => step(self, cols),
            Key::Up => step(self, -cols),
            Key::Home => self.pane_mut().step_to(0, mods.shift),
            Key::End => {
                let last = self.pane().len().saturating_sub(1);
                self.pane_mut().step_to(last, mods.shift);
            }
            Key::Char(c) if !c.is_control() => self.type_to_select(c),
            _ => {}
        }
        None
    }

    /// ⌘ and a letter (or digit), by its key.
    fn command(&mut self, c: char, mods: Mods) -> Option<Effect> {
        let dual = self.view == View::Dual;
        match c {
            'h' if mods.shift => {
                let home = self.home.clone();
                self.go(&home);
            }
            'h' => self.toggle_hidden(),
            '.' if mods.shift => self.toggle_hidden(),
            'a' => self.pane_mut().select_all(),
            'f' if !dual => self.focus_search(),
            'n' if mods.shift => self.new_folder(),
            'n' if mods.alt => self.new_file(None),
            'c' => return self.copy_selection(false),
            'x' => return self.copy_selection(true),
            'v' => return self.paste(mods.alt),
            'd' => self.duplicate(),
            'z' if mods.shift => self.redo(),
            'z' => self.undo(),
            'y' => self.redo(),
            'i' => {
                if self.props.is_some() { self.close_props() } else { self.open_props() }
            }
            'l' => self.start_goto(),
            'g' if mods.shift => self.start_goto(),
            'r' => self.reload(),
            't' => self.pin_selection(),
            'o' => return self.open_cursor(),
            '[' => self.back(),
            ']' => self.forward(),
            // ⌥⌘1…⌥⌘7: a colour tag on or off, ⌥⌘0: no tags (Finder's ⌃1…⌃7,
            // ⌃0; NovaOS's Ctrl is ⌘ here, and ⌘1…⌘4 are the views).
            '0'..='7' if mods.alt => self.toggle_tag_key(c as usize - '0' as usize),
            '1'..='4' => self.view_key(c),
            _ => {}
        }
        None
    }

    /// ⌘1…⌘4: the view by its number. Finder has them in the menu, so
    /// they work from a text field too: the search keeps the keys and its
    /// query, except in two panes, which have no search field.
    pub(super) fn view_key(&mut self, c: char) {
        let v = View::ALL[c as usize - '1' as usize];
        if self.views().contains(&v) {
            self.choose_view(v);
            if v == View::Dual {
                self.leave_search();
            }
        }
    }

    /// ⌘↓, ⌘O: open the cursor item (or the first selected).
    fn open_cursor(&mut self) -> Option<Effect> {
        let i = self.pane().cursor().or_else(|| self.pane().first_selected())?;
        let pane = self.pane_index();
        self.open(pane, i)
    }

    /// A letter on the list: the cursor goes to the first item whose name
    /// starts with what was typed in the last second.
    fn type_to_select(&mut self, c: char) {
        let now = Instant::now();
        let mut typed = match self.typed.take() {
            Some((t, at)) if now.duration_since(at) < TYPING_GAP => t,
            _ => String::new(),
        };
        typed.extend(c.to_lowercase());
        let found = self.pane().first_starting(&crate::name::fold(&typed));
        if let Some(i) = found {
            let p = self.pane_mut();
            p.select_only(i);
            p.reveal = true;
        }
        self.typed = Some((typed, now));
    }
}

/// The letter of a key by its place on the keyboard, if it is one.
fn latin_of(key: Key) -> Option<char> {
    match key {
        Key::Char(c) => Some(latin(c)),
        _ => None,
    }
}

#[cfg(test)]
mod tests {
    use super::*;
    use crate::app::tests::{home, opened};
    use std::fs;

    const CMD: Mods = Mods { cmd: true, shift: false, alt: false };

    #[test]
    fn shift_down_from_an_unselected_list_extends_from_the_first_row() {
        let h = home("shift-down");
        let mut app = opened(&h);
        app.set_view(View::List);
        let shift = Mods { shift: true, ..Mods::default() };
        assert!(app.pane().selected_paths().is_empty());
        app.key(Key::Down, shift);
        assert_eq!(app.pane().selected_paths(), [h.join("projects")]);
        app.key(Key::Down, shift);
        assert_eq!(app.pane().selected_paths(), [h.join("projects"), h.join("setup.sh")]);
        app.key(Key::Up, shift);
        assert_eq!(app.pane().selected_paths(), [h.join("projects")]);
        fs::remove_dir_all(h).unwrap();
    }

    #[test]
    fn home_and_end_go_to_the_ends_and_shift_takes_the_rows_between() {
        let h = home("homeend");
        let mut app = opened(&h);
        let n = app.pane().len();
        assert!(n >= 2);
        app.key(Key::End, Mods::default());
        assert_eq!(app.pane().selected_rows(), [n - 1]);
        app.key(Key::Home, Mods { shift: true, ..Mods::default() });
        assert_eq!(app.pane().selected_count(), n, "Shift: from the last to the first");
        app.key(Key::Home, Mods::default());
        assert_eq!(app.pane().selected_rows(), [0]);
        fs::remove_dir_all(h).unwrap();
    }

    #[test]
    fn arrows_open_and_go_up() {
        let h = home("keys");
        let mut app = opened(&h);
        app.key(Key::Down, Mods::default());
        assert_eq!(app.pane().cursor_entry().unwrap().name, "projects");
        app.key(Key::Down, CMD);
        app.wait_idle();
        assert_eq!(app.pane().cwd, h.join("projects"));
        app.key(Key::Backspace, Mods::default());
        app.wait_idle();
        assert_eq!(app.pane().cwd, h);
        fs::remove_dir_all(h).unwrap();
    }

    #[test]
    fn cmd_letters_by_key_on_any_layout() {
        let h = home("cmdkeys");
        let mut app = opened(&h);
        app.key(Key::Char('ф'), CMD);
        assert_eq!(app.pane().selected_count(), 2, "⌘A on a Russian layout selects every item");
        app.key(Key::Char('Р'), CMD);
        assert_eq!(app.pane().len(), 3, "⌘H shows the hidden file");
        app.key(Key::Char('f'), CMD);
        assert_eq!(app.focus(), Some(crate::Focus::Search));
        app.key(Key::Char('a'), CMD);
        assert_eq!(app.pane().selected_count(), 2, "the search field has the keys: ⌘A is not the list's");
        fs::remove_dir_all(h).unwrap();
    }

    #[test]
    fn letters_jump_and_windows_keys_work_too() {
        let h = home("typeto");
        let mut app = opened(&h);
        app.key(Key::Char('s'), Mods::default());
        assert_eq!(app.pane().cursor_entry().unwrap().name, "setup.sh", "a letter jumps to the name");
        app.key(Key::Char('p'), Mods::default());
        assert_eq!(app.pane().cursor_entry().unwrap().name, "setup.sh", "«sp» names nothing: the cursor stays");
        app.typed = None;
        app.key(Key::Char('P'), Mods::default());
        assert_eq!(app.pane().cursor_entry().unwrap().name, "projects");
        app.key(Key::F2, Mods::default());
        assert_eq!(app.focus(), Some(crate::Focus::Rename), "F2 renames, as in Windows");
        app.cancel_rename();
        app.key(Key::Enter, Mods { alt: true, ..Mods::default() });
        assert!(app.props().is_some(), "Alt+Enter: «Свойства»");
        app.key(Key::Char('2'), CMD);
        assert!(app.props().is_none());
        assert_eq!(app.view, View::List, "⌘2: the list");
        app.key(Key::Char('l'), CMD);
        assert_eq!(app.focus(), Some(crate::Focus::GoTo));
        drop(app);
        fs::remove_dir_all(h).unwrap();
    }
}
