// SPDX-License-Identifier: FSL-1.1-ALv2
// Copyright (c) 2026 Sergey Nemesh <snemesh@gmail.com>
//! One workspace: its windows in two orders — the order they are drawn in
//! (bottom to top, the focused one raised to the top) and the order of
//! their tiles (the order they came onto it). Focusing a window changes
//! only the first, so a click on a tile never sends it to another column.
//! Minimized windows are kept apart from both: they are not drawn, take
//! no tile and never get the focus until they are shown again. How its
//! tiles are laid out is its [`Tiling`]: a layout and the numbers it reads.

use crate::desktop::WindowId;
use crate::layout::Tiling;

#[derive(Debug, Clone, Default, PartialEq)]
pub(crate) struct Workspace {
    /// Bottom to top.
    stack: Vec<WindowId>,
    /// Tile order; always the same windows as `stack`.
    tiles: Vec<WindowId>,
    focus: Option<WindowId>,
    /// Minimized windows, the latest last; in neither `stack` nor `tiles`.
    hidden: Vec<WindowId>,
    /// Tiles whose window does not fit one at its minimum: they keep their
    /// place in `tiles` and float over the others until there is room
    /// ([`crate::layout::settle`]).
    aside: Vec<WindowId>,
    /// Its windows are laid out as tiles.
    pub tiled: bool,
    /// How they are laid out when they are; kept while it floats.
    pub tiling: Tiling,
    /// The window it was made for, a desktop of its own
    /// ([`crate::desktop::Command::OwnDesk`]): it goes once nothing is on it.
    pub owner: Option<WindowId>,
    /// A desktop of its own: the one its output showed when it was last
    /// switched to, shown again once it goes (#692), as macOS goes back to
    /// the space a full-screen app was opened from.
    pub back: Option<usize>,
}

impl Workspace {
    /// Its windows, bottom to top.
    pub fn stack(&self) -> &[WindowId] {
        &self.stack
    }

    /// Its windows in tile order.
    pub fn tiles(&self) -> &[WindowId] {
        &self.tiles
    }

    /// How many windows are shown (minimized ones are not).
    pub fn len(&self) -> usize {
        self.stack.len()
    }

    /// Its minimized windows, the latest last.
    pub fn hidden(&self) -> &[WindowId] {
        &self.hidden
    }

    /// Every window on it: the shown ones bottom to top, then the minimized.
    pub fn windows(&self) -> impl Iterator<Item = WindowId> + '_ {
        self.stack.iter().chain(&self.hidden).copied()
    }

    pub fn is_empty(&self) -> bool {
        self.stack.is_empty()
    }

    pub fn focus(&self) -> Option<WindowId> {
        self.focus
    }

    pub fn top(&self) -> Option<WindowId> {
        self.stack.last().copied()
    }

    pub fn bottom(&self) -> Option<WindowId> {
        self.stack.first().copied()
    }

    /// The tiles floating over the others, in tile order.
    pub fn aside(&self) -> &[WindowId] {
        &self.aside
    }

    /// Which tiles float over the others: by tile index.
    pub fn set_aside(&mut self, flags: &[bool]) {
        self.aside = self.tiles.iter().zip(flags).filter(|(_, a)| **a).map(|(id, _)| *id).collect();
    }

    /// Where `id`'s tile is among [`Self::tiles`].
    pub fn tile_index(&self, id: WindowId) -> Option<usize> {
        self.tiles.iter().position(|w| *w == id)
    }

    /// `id`'s tile goes first, into the master area; the first one swaps
    /// with the second (dwm's `zoom`). False when nothing moved.
    pub fn promote(&mut self, id: WindowId) -> bool {
        match self.tile_index(id) {
            Some(0) if self.tiles.len() > 1 => self.tiles.swap(0, 1),
            Some(i) if i > 0 => {
                let w = self.tiles.remove(i);
                self.tiles.insert(0, w);
            }
            _ => return false,
        }
        true
    }

    /// A window comes onto the workspace: on top, focused, its tile last.
    pub fn push(&mut self, id: WindowId) {
        self.stack.push(id);
        self.tiles.push(id);
        self.focus = Some(id);
    }

    /// A minimized window arrives without taking a tile or the focus.
    pub fn push_minimized(&mut self, id: WindowId) {
        self.hidden.push(id);
    }

    /// A window leaves, shown or minimized; if it had the focus, the new
    /// top window takes it. The last one gone, the workspace floats again
    /// for the next window. True when the focus changed.
    pub fn remove(&mut self, id: WindowId) -> bool {
        self.hidden.retain(|w| *w != id);
        self.take(id)
    }

    /// `id` is minimized: off the stack and the tiles, the focus going to
    /// the new top window. A tiled workspace stays tiled while it has
    /// minimized windows to come back. True when the focus changed.
    pub fn hide(&mut self, id: WindowId) -> bool {
        if !self.stack.contains(&id) {
            return false;
        }
        self.push_minimized(id);
        self.take(id)
    }

    /// A minimized `id` is shown again: on top, focused, its tile last.
    /// False when it was not minimized here.
    pub fn show(&mut self, id: WindowId) -> bool {
        let before = self.hidden.len();
        self.hidden.retain(|w| *w != id);
        if self.hidden.len() == before {
            return false;
        }
        self.push(id);
        true
    }

    /// `id` off the stack and the tiles; see [`Self::remove`].
    fn take(&mut self, id: WindowId) -> bool {
        self.stack.retain(|w| *w != id);
        self.tiles.retain(|w| *w != id);
        self.aside.retain(|w| *w != id);
        if self.stack.is_empty() && self.hidden.is_empty() {
            self.tiled = false;
        }
        let had_focus = self.focus == Some(id);
        if had_focus {
            self.focus = self.top();
        }
        had_focus
    }

    /// `id` goes on top and takes the focus; its tile stays where it is.
    pub fn raise(&mut self, id: WindowId) {
        if !self.stack.contains(&id) {
            return;
        }
        self.stack.retain(|w| *w != id);
        self.stack.push(id);
        self.focus = Some(id);
    }

    /// `new` takes `old`'s place: in the stack, the tiles, the minimized
    /// and the focus (a tab shown in its window's frame instead of another,
    /// [`crate::desktop`]'s tabs). False when `old` is not here.
    pub fn replace(&mut self, old: WindowId, new: WindowId) -> bool {
        let mut found = false;
        for list in [&mut self.stack, &mut self.tiles, &mut self.hidden, &mut self.aside] {
            for w in list.iter_mut().filter(|w| **w == old) {
                *w = new;
                found = true;
            }
        }
        if self.focus == Some(old) {
            self.focus = Some(new);
        }
        found
    }

    /// The windows of `other` (an output that went away) come on top of
    /// these, their tiles after these; its focus counts if this has none.
    pub fn absorb(&mut self, other: Workspace) {
        self.stack.extend(other.stack);
        self.tiles.extend(other.tiles);
        self.hidden.extend(other.hidden);
        if self.focus.is_none() {
            self.focus = other.focus;
        }
    }
}

#[cfg(test)]
mod tests {
    use super::*;

    fn with(ids: &[u64]) -> Workspace {
        let mut ws = Workspace::default();
        for &id in ids {
            ws.push(WindowId(id));
        }
        ws
    }

    fn ids(list: &[WindowId]) -> Vec<u64> {
        list.iter().map(|w| w.0).collect()
    }

    #[test]
    fn raising_a_window_leaves_the_tiles_alone() {
        let mut ws = with(&[1, 2, 3]);
        ws.raise(WindowId(1));
        assert_eq!(ids(ws.stack()), [2, 3, 1]);
        assert_eq!(ids(ws.tiles()), [1, 2, 3]);
        assert_eq!(ws.focus(), Some(WindowId(1)));
        assert_eq!(ws.tile_index(WindowId(1)), Some(0));
    }

    #[test]
    fn the_focus_goes_to_the_top_window_when_its_window_leaves() {
        let mut ws = with(&[1, 2, 3]);
        ws.raise(WindowId(1));
        assert!(ws.remove(WindowId(1)));
        assert_eq!(ws.focus(), Some(WindowId(3)));
        assert_eq!(ids(ws.tiles()), [2, 3]);
        assert!(!ws.remove(WindowId(2)), "a window without the focus leaves it be");
        assert_eq!(ws.focus(), Some(WindowId(3)));
        assert!(ws.remove(WindowId(3)));
        assert_eq!(ws.focus(), None);
        assert!(ws.is_empty() && ws.tiles().is_empty());
    }

    #[test]
    fn promoting_a_tile_moves_it_first_and_the_first_swaps() {
        let mut ws = with(&[1, 2, 3]);
        assert!(ws.promote(WindowId(3)));
        assert_eq!(ids(ws.tiles()), [3, 1, 2]);
        assert_eq!(ids(ws.stack()), [1, 2, 3], "stacking stays");
        assert!(ws.promote(WindowId(3)));
        assert_eq!(ids(ws.tiles()), [1, 3, 2], "the master swaps with the next");
        assert!(!ws.promote(WindowId(9)) && !with(&[1]).promote(WindowId(1)));
    }

    #[test]
    fn a_stranger_is_not_raised() {
        let mut ws = with(&[1]);
        ws.raise(WindowId(9));
        assert_eq!(ids(ws.stack()), [1]);
        assert_eq!(ws.focus(), Some(WindowId(1)));
    }

    #[test]
    fn windows_of_a_lost_output_come_on_top_and_after() {
        let mut here = with(&[1, 2]);
        let mut gone = with(&[3, 4]);
        gone.raise(WindowId(3));
        here.absorb(gone);
        assert_eq!(ids(here.stack()), [1, 2, 4, 3]);
        assert_eq!(ids(here.tiles()), [1, 2, 3, 4]);
        assert_eq!(here.focus(), Some(WindowId(2)), "this workspace keeps its focus");
        let mut empty = Workspace::default();
        empty.absorb(with(&[5]));
        assert_eq!(empty.focus(), Some(WindowId(5)));
    }

    #[test]
    fn a_replaced_window_hands_over_its_places() {
        let mut ws = with(&[1, 2, 3]);
        ws.raise(WindowId(1));
        assert!(ws.replace(WindowId(1), WindowId(9)));
        assert_eq!((ids(ws.stack()), ids(ws.tiles()), ws.focus()), (vec![2, 3, 9], vec![9, 2, 3], Some(WindowId(9))));
        ws.hide(WindowId(2));
        assert!(ws.replace(WindowId(2), WindowId(8)));
        assert_eq!((ids(ws.hidden()), ws.focus()), (vec![8], Some(WindowId(9))), "a minimized one too, the focus stays");
        assert!(!ws.replace(WindowId(7), WindowId(6)));
    }

    #[test]
    fn a_minimized_window_leaves_the_stack_and_the_tiles_until_shown() {
        let mut ws = with(&[1, 2, 3]);
        ws.tiled = true;
        assert!(ws.hide(WindowId(3)), "the focused window hides: the focus moves");
        assert_eq!((ids(ws.stack()), ids(ws.tiles()), ids(ws.hidden())), (vec![1, 2], vec![1, 2], vec![3]));
        assert_eq!(ws.focus(), Some(WindowId(2)));
        assert!(!ws.hide(WindowId(3)), "hidden once");
        assert!(!ws.hide(WindowId(1)) && ws.focus() == Some(WindowId(2)), "another window hides, the focus stays");
        assert_eq!(ids(ws.hidden()), [3, 1]);
        assert_eq!(ws.windows().map(|w| w.0).collect::<Vec<_>>(), [2, 3, 1]);
        ws.hide(WindowId(2));
        assert!(ws.tiled && ws.focus().is_none(), "all minimized: still tiled, nothing focused");
        assert!(ws.show(WindowId(3)) && !ws.show(WindowId(3)));
        assert_eq!((ids(ws.stack()), ws.focus()), (vec![3], Some(WindowId(3))));
        ws.remove(WindowId(1));
        ws.remove(WindowId(2));
        ws.remove(WindowId(3));
        assert!(!ws.tiled && ws.hidden().is_empty(), "the last one gone, it floats again");
    }
}
