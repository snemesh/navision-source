// SPDX-License-Identifier: FSL-1.1-ALv2
// Copyright (c) 2026 Sergey Nemesh <snemesh@gmail.com>
//! The selection, by Finder's rules: a click selects one, ⌘ toggles,
//! Shift extends, ⌘A takes everything (and, while a big folder is still
//! being read, what is still to come). Rows are positions in the shown
//! list; the selection itself is kept by item ([`super::select`]).

use super::{next_rev, Bits, Pane};
use crate::entry::Entry;
use std::{path::PathBuf, sync::Arc};

impl Pane {
    /// Row `i` is selected.
    pub fn is_selected(&self, i: usize) -> bool {
        self.shown.get(i).is_some_and(|&k| self.selection.contains(k))
    }

    pub fn selected_count(&self) -> usize {
        self.selection.len()
    }

    /// The first row selected.
    pub fn first_selected(&self) -> Option<usize> {
        if self.sparse() {
            self.selection.iter().filter_map(|i| self.place(i)).min()
        } else {
            self.rows_selected().next()
        }
    }

    /// Few items selected of many shown: quicker found by their indices
    /// than by walking the rows.
    fn sparse(&self) -> bool {
        self.selection.len() * 16 < self.shown.len()
    }

    /// Selected rows, walking every row.
    fn rows_selected(&self) -> impl Iterator<Item = usize> + '_ {
        (0..self.shown.len()).filter(|&p| self.selection.contains(self.shown[p]))
    }

    /// Rows selected, top to bottom.
    pub fn selected_rows(&self) -> Vec<usize> {
        if self.sparse() {
            let mut rows: Vec<usize> = self.selection.iter().filter_map(|i| self.place(i)).collect();
            rows.sort_unstable();
            rows
        } else {
            self.rows_selected().collect()
        }
    }

    /// The selected items, top to bottom; nothing is collected when many
    /// are selected.
    pub fn selected(&self) -> Box<dyn Iterator<Item = &Entry> + '_> {
        if self.sparse() {
            Box::new(self.selected_rows().into_iter().map(|i| self.item(i)))
        } else {
            Box::new(self.rows_selected().map(|i| self.item(i)))
        }
    }

    pub fn selected_paths(&self) -> Vec<PathBuf> {
        self.selected().map(|e| e.path.clone()).collect()
    }

    /// The row with the keyboard focus.
    pub fn cursor(&self) -> Option<usize> {
        self.cursor.and_then(|c| self.place(c))
    }

    pub fn cursor_entry(&self) -> Option<&Entry> {
        self.cursor().map(|c| self.item(c))
    }

    pub fn select_only(&mut self, i: usize) {
        let Some(&k) = self.shown.get(i) else { return };
        self.all_selected = false;
        self.sel_rev = next_rev();
        let sel = Arc::make_mut(&mut self.selection);
        sel.clear();
        sel.insert(k);
        self.cursor = Some(k);
        self.anchor = Some(k);
        self.kept = None;
    }

    pub fn toggle(&mut self, i: usize) {
        let Some(&k) = self.shown.get(i) else { return };
        self.all_selected = false;
        self.sel_rev = next_rev();
        let sel = Arc::make_mut(&mut self.selection);
        if !sel.remove(k) {
            sel.insert(k);
        }
        self.cursor = Some(k);
        self.anchor = Some(k);
        self.kept = Some(self.selection.clone());
    }

    /// Shift: the rows from the anchor to `i`, added to what was selected
    /// before the anchor was set (Finder's list: ⌘-picked items stay); a
    /// new Shift range takes the place of the last one.
    pub fn extend_to(&mut self, i: usize) {
        let Some(&k) = self.shown.get(i) else { return };
        let anchor = *self.anchor.get_or_insert(k);
        let a = self.place(anchor).unwrap_or(i);
        self.all_selected = false;
        let mut sel = self.kept.as_deref().cloned().unwrap_or_default();
        self.shown[a.min(i)..=a.max(i)].iter().for_each(|&j| sel.insert(j));
        if sel != *self.selection {
            self.sel_rev = next_rev();
            self.selection = Arc::new(sel);
        }
        self.cursor = Some(k);
    }

    /// Every item shown, and while the folder is still being read, every
    /// item still to come.
    pub fn select_all(&mut self) {
        self.sel_rev = next_rev();
        let sel = Arc::make_mut(&mut self.selection);
        if self.shown.len() == self.all.len() {
            sel.fill(self.all.len());
        } else {
            sel.clear();
            self.shown.iter().for_each(|&i| sel.insert(i));
        }
        self.all_selected = true;
        self.kept = None;
    }

    pub fn clear_selection(&mut self) {
        self.all_selected = false;
        if !self.selection.is_empty() {
            *self.sel() = Bits::default();
        }
        self.anchor = None;
        self.kept = None;
        self.banding = false;
    }

    /// Move the cursor by `delta` items (arrows); Shift extends the selection.
    pub fn step(&mut self, delta: isize, extend: bool) {
        if self.shown.is_empty() {
            return;
        }
        let last = self.shown.len() as isize - 1;
        let to = match self.cursor() {
            Some(c) => (c as isize + delta).clamp(0, last),
            None if delta < 0 => last,
            None => 0,
        } as usize;
        self.step_to(to, extend);
    }

    /// Move the cursor to item `to` (Home and End); Shift extends the selection.
    pub fn step_to(&mut self, to: usize, extend: bool) {
        if to >= self.shown.len() {
            return;
        }
        if extend { self.extend_to(to) } else { self.select_only(to) }
        self.reveal = true;
    }
}

#[cfg(test)]
mod tests {
    use super::super::tests::{entry, opened, tree};
    use super::*;
    use std::{fs, path::Path, time::Instant};

    #[test]
    fn finder_selection_rules_and_filter() {
        let d = tree("sel");
        let mut p = opened(&d);
        p.select_only(0);
        p.extend_to(2);
        assert_eq!(p.selected_count(), 3);
        p.toggle(1);
        assert_eq!(p.selected_rows(), [0, 2]);
        p.step(1, false);
        assert_eq!(p.selected_rows(), [2]);
        p.set_filter("SH");
        assert_eq!(p.len(), 1);
        assert_eq!(p.item(0).name, "a.sh");
        p.set_filter("");
        p.toggle_hidden();
        assert_eq!(p.len(), 4);
        fs::remove_dir_all(d).unwrap();
    }

    #[test]
    fn shift_adds_a_range_to_what_cmd_picked() {
        let dir = Path::new("/range");
        let mut p = Pane::at(dir);
        p.apply_entries((0..8).map(|i| entry(dir, &format!("f{i}"))).collect());
        p.select_only(0);
        p.toggle(3);
        p.extend_to(5);
        assert_eq!(p.selected_rows(), [0, 3, 4, 5], "Shift adds a range to what ⌘ picked");
        p.extend_to(2);
        assert_eq!(p.selected_rows(), [0, 2, 3], "a new range takes the last one's place");
        p.step(1, true);
        p.step(1, true);
        assert_eq!(p.selected_rows(), [0, 3, 4], "Shift+↓ moves the range's end past the anchor");
        p.select_only(6);
        p.extend_to(7);
        assert_eq!(p.selected_rows(), [6, 7], "a plain click starts afresh");
    }

    #[test]
    fn a_big_selection_survives_a_refilter_quickly() {
        let dir = Path::new("/big");
        let mut p = Pane::at(dir);
        p.apply_entries((0..30_000).map(|i| entry(dir, &format!("file-{i:05}.txt"))).collect());
        p.select_all();
        let t = Instant::now();
        p.toggle_hidden();
        // Was O(selected × items): seconds of a frozen desktop at this size.
        assert!(t.elapsed() < std::time::Duration::from_secs(1), "{:?}", t.elapsed());
        assert_eq!(p.selected_count(), 30_000);
    }

    #[test]
    fn selection_follows_items_when_the_filter_changes() {
        let d = tree("follow");
        let mut p = opened(&d);
        p.set_filter("b.md");
        p.select_only(0);
        p.set_filter("");
        let names: Vec<&str> = p.selected().map(|e| e.name.as_str()).collect();
        assert_eq!(names, ["b.md"], "still b.md, not whatever is first now");
        assert_eq!(p.cursor_entry().unwrap().name, "b.md");
        p.toggle_hidden();
        assert_eq!(p.cursor_entry().unwrap().name, "b.md", "showing hidden files moves rows, not the focus");
        fs::remove_dir_all(d).unwrap();
    }

    #[test]
    fn hidden_selected_items_leave_the_selection() {
        let dir = PathBuf::from("/d");
        let mut p = Pane::at(&dir);
        p.apply_entries(vec![entry(&dir, "apple"), entry(&dir, "berry"), entry(&dir, "cherry")]);
        p.select_all();
        p.set_filter("rr");
        assert_eq!(p.selected_count(), 2, "only what is shown stays selected");
        p.set_filter("rry");
        assert_eq!((p.len(), p.selected_rows()), (2, vec![0, 1]), "narrowed from what was shown");
        p.set_filter("");
        assert_eq!(p.selected_paths(), [dir.join("berry"), dir.join("cherry")]);
    }
}
