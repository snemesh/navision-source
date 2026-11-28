// SPDX-License-Identifier: FSL-1.1-ALv2
// Copyright (c) 2026 Sergey Nemesh <snemesh@gmail.com>
//! What the window shows around the transcript, as Claude Code's: the
//! sidebar of sessions (it can be hidden) and the panes on the right, one
//! under another in the order they were opened. A pane is named by an open
//! id ([`PaneId`]): the window keeps a registry of what each id draws, so a
//! new pane (a terminal, the files, a preview) is a new entry there and
//! nothing here changes.

/// A pane's open id: `"changes"`, `"terminal"`…
#[derive(Debug, Clone, Copy, PartialEq, Eq, Hash)]
pub struct PaneId(pub &'static str);

/// The most panes stacked on the right at once; opening one more closes
/// the one opened first. Three still leave each pane room for a list and
/// a few lines of its content at the window's smallest height with panes.
pub const MOST_PANES: usize = 3;

/// The sessions column's width until the user drags its edge (Claude Code's).
pub const SIDEBAR_WIDTH: u32 = 272;
/// The narrowest and widest the user may drag it: the rows stay readable,
/// and a long title does not take the window.
pub const SIDEBAR_LEAST: f32 = 240.0;
pub const SIDEBAR_MOST: f32 = 640.0;
/// The conversation keeps at least this much beside the columns.
pub const CHAT_LEAST: f32 = 408.0;

#[derive(Debug, Clone, PartialEq, Eq)]
pub struct Layout {
    /// The sessions on the left are shown (when the window is wide enough).
    pub sidebar: bool,
    /// The panes on the right, top to bottom.
    panes: Vec<PaneId>,
    sidebar_width: u32,
}

impl Default for Layout {
    fn default() -> Self {
        Self { sidebar: true, panes: Vec::new(), sidebar_width: SIDEBAR_WIDTH }
    }
}

impl Layout {
    /// The preferred width; resizing the window never overwrites it.
    pub fn preferred_sidebar_width(&self) -> u32 {
        self.sidebar_width
    }

    /// Keep the navigation usable, with a bounded reading width for long titles.
    pub fn set_sidebar_width(&mut self, width: f32) {
        if width.is_finite() {
            self.sidebar_width = width.round().clamp(SIDEBAR_LEAST, SIDEBAR_MOST) as u32;
        }
    }

    /// Leave at least [`CHAT_LEAST`] logical pixels for the conversation.
    pub fn sidebar_width(&self, available: f32) -> f32 {
        (self.sidebar_width as f32).min((available - CHAT_LEAST).max(0.0))
    }

    pub fn panes(&self) -> &[PaneId] {
        &self.panes
    }

    pub fn is_open(&self, pane: PaneId) -> bool {
        self.panes.contains(&pane)
    }

    /// Open `pane` under the others, or close it if it is open.
    pub fn toggle(&mut self, pane: PaneId) {
        if let Some(i) = self.panes.iter().position(|p| *p == pane) {
            self.panes.remove(i);
            return;
        }
        if self.panes.len() == MOST_PANES {
            self.panes.remove(0);
        }
        self.panes.push(pane);
    }

    pub fn close(&mut self, pane: PaneId) {
        self.panes.retain(|p| *p != pane);
    }

    pub fn toggle_sidebar(&mut self) {
        self.sidebar = !self.sidebar;
    }
}

#[cfg(test)]
mod tests {
    use super::*;

    #[test]
    fn sidebar_width_fits_without_losing_the_preference() {
        let mut l = Layout::default();
        assert_eq!(l.sidebar_width(1040.0), 272.0);
        l.set_sidebar_width(600.0);
        assert_eq!(l.sidebar_width(700.0), 292.0);
        assert_eq!(l.sidebar_width(1400.0), 600.0);
        l.set_sidebar_width(f32::NAN);
        assert_eq!(l.preferred_sidebar_width(), 600);
        l.set_sidebar_width(-1.0);
        assert_eq!(l.preferred_sidebar_width(), 240);
        l.set_sidebar_width(9000.0);
        assert_eq!(l.preferred_sidebar_width(), 640);
    }

    #[test]
    fn panes_open_under_each_other_and_the_first_goes_past_the_most() {
        let (a, b, c, d) = (PaneId("a"), PaneId("b"), PaneId("c"), PaneId("d"));
        let mut l = Layout::default();
        assert!(l.sidebar && l.panes().is_empty());
        l.toggle(a);
        l.toggle(b);
        assert_eq!(l.panes(), [a, b]);
        l.toggle(a);
        assert_eq!(l.panes(), [b], "a second toggle closes it");
        l.toggle(a);
        l.toggle(c);
        l.toggle(d);
        assert_eq!(l.panes(), [a, c, d], "b, opened first, made room");
        l.close(c);
        assert!(!l.is_open(c) && l.is_open(d));
        l.toggle_sidebar();
        assert!(!l.sidebar);
    }
}
