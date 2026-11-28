// SPDX-License-Identifier: FSL-1.1-ALv2
// Copyright (c) 2026 Sergey Nemesh <snemesh@gmail.com>
//! Selecting with a band dragged over the items, as Finder's: what was
//! selected when the band began, and the rows under it now; what it
//! selected is then what a Shift range adds to. The band
//! itself (where it is on screen, which rows it covers) is the window's.

use super::{next_rev, Pane};
use std::sync::Arc;

impl Pane {
    /// A band starts on the pane's empty space. `keep` (⌘ or Shift held)
    /// keeps the selection to add to; otherwise it starts empty.
    pub fn begin_band(&mut self, keep: bool) {
        if !keep {
            self.clear_selection();
        }
        self.all_selected = false;
        self.kept = Some(self.selection.clone());
        self.banding = true;
    }

    /// The band covers `rows` now: selected are what was selected when it
    /// began and the rows under it — flipped there (`flip`, ⌘ held) or
    /// added. The first row under it takes the keyboard focus.
    pub fn band_over(&mut self, rows: impl IntoIterator<Item = usize>, flip: bool) {
        let Some(base) = self.kept.clone().filter(|_| self.banding) else { return };
        let mut sel = (*base).clone();
        let mut first = None;
        for k in rows.into_iter().filter_map(|r| self.shown.get(r).copied()) {
            if !(flip && sel.remove(k)) {
                sel.insert(k);
            }
            first = Some(first.map_or(k, |f: u32| self.nearer(f, k)));
        }
        if sel != *self.selection {
            self.sel_rev = next_rev();
            self.selection = Arc::new(sel);
        }
        if first.is_some() {
            self.cursor = first;
            self.anchor = first;
        }
    }

    /// Of items `a` and `b`, the one shown higher.
    fn nearer(&self, a: u32, b: u32) -> u32 {
        if self.place(b) < self.place(a) { b } else { a }
    }

    /// The button went up: the band is over, its selection stays, and a
    /// Shift range adds to it.
    pub fn end_band(&mut self) {
        if std::mem::take(&mut self.banding) {
            self.kept = Some(self.selection.clone());
        }
    }

    /// A band is being dragged over the pane.
    pub fn banding(&self) -> bool {
        self.banding
    }
}

#[cfg(test)]
mod tests {
    use super::super::tests::entry;
    use super::*;
    use std::path::{Path, PathBuf};

    fn pane(n: usize) -> Pane {
        let dir = Path::new("/band");
        let mut p = Pane::at(dir);
        p.apply_entries((0..n).map(|i| entry(dir, &format!("f{i}"))).collect());
        p
    }

    #[test]
    fn a_band_selects_what_it_covers_and_lets_go_of_what_it_left() {
        let mut p = pane(6);
        p.select_only(5);
        p.begin_band(false);
        assert_eq!(p.selected_count(), 0, "a plain band starts afresh");
        p.band_over([1, 2, 3], false);
        assert_eq!(p.selected_rows(), [1, 2, 3]);
        p.band_over([1, 2], false);
        assert_eq!(p.selected_rows(), [1, 2], "the band shrank");
        assert_eq!(p.cursor(), Some(1), "the first row under it has the focus");
        p.end_band();
        p.band_over([4], false);
        assert_eq!(p.selected_rows(), [1, 2], "over: nothing more changes");
        assert!(!p.banding());
    }

    #[test]
    fn with_a_key_held_a_band_adds_or_flips() {
        let mut p = pane(6);
        p.select_only(0);
        p.toggle(2);
        p.begin_band(true);
        p.band_over([2, 3], false);
        assert_eq!(p.selected_rows(), [0, 2, 3], "Shift: added");
        p.band_over([2, 3], true);
        assert_eq!(p.selected_rows(), [0, 3], "⌘: flipped");
        p.band_over([], true);
        assert_eq!(p.selected_rows(), [0, 2], "left: back as it was");
    }

    #[test]
    fn a_band_holds_its_items_when_the_folder_is_read_again() {
        let mut p = pane(4);
        p.select_only(3);
        p.begin_band(true);
        let dir = Path::new("/band");
        let mut fresh: Vec<_> = (0..4).map(|i| entry(dir, &format!("f{i}"))).collect();
        fresh.insert(0, entry(dir, "a-new"));
        p.apply_entries(fresh);
        p.band_over([1], false);
        let names: Vec<PathBuf> = p.selected_paths();
        assert_eq!(names, [dir.join("f0"), dir.join("f3")], "what was selected stays on its item");
    }
}
