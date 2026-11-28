// SPDX-License-Identifier: FSL-1.1-ALv2
// Copyright (c) 2026 Sergey Nemesh <snemesh@gmail.com>
//! Dragging the sessions column's edge. The preferred width survives a
//! smaller window; only releasing the pointer writes it, off the UI thread.

use super::BrainWindow;
use crate::ui::BrainAction;
use nova_brain::layout::{CHAT_LEAST, SIDEBAR_LEAST, SIDEBAR_MOST};
use std::path::PathBuf;

#[derive(Default)]
pub(super) struct Resize {
    pub(super) available: f32,
    held: Option<(f32, f32)>,
    path: Option<PathBuf>,
}

impl BrainWindow {
    /// Read before showing the window. Tests keep their state in memory.
    pub(crate) fn keep_sidebar_width(&mut self) {
        let path = nova_paths::xdg::state_home().join("nova/brain-sidebar-width.json");
        if let Ok(bytes) = std::fs::read(&path) {
            if let Ok(width) = serde_json::from_slice::<u32>(&bytes) {
                self.app.layout.set_sidebar_width(width as f32);
            }
        }
        self.side_resize.path = Some(path);
    }

    pub(super) fn press_sidebar(&mut self, pos: (f32, f32)) {
        let width = self.app.layout.sidebar_width(self.side_resize.available);
        self.side_resize.held = Some((pos.0, width));
    }

    /// The initial grab offset stays fixed, including when hitting a limit.
    pub(super) fn resize_sidebar_to(&mut self, pos: (f32, f32)) -> bool {
        let Some((x, width)) = self.side_resize.held else { return false };
        let most = (self.side_resize.available - CHAT_LEAST).clamp(SIDEBAR_LEAST, SIDEBAR_MOST);
        self.app.layout.set_sidebar_width((width + pos.0 - x).clamp(SIDEBAR_LEAST, most));
        true
    }

    pub(super) fn release_sidebar(&mut self, pos: (f32, f32)) {
        if !self.resize_sidebar_to(pos) {
            return;
        }
        self.side_resize.held = None;
        let Some(path) = self.side_resize.path.clone() else { return };
        let width = self.app.layout.preferred_sidebar_width().to_string();
        let spawned = nova_panic::spawn("nova-brain-side-width", move || {
            if let Err(err) = nova_paths::file::write_atomic(&path, width.as_bytes()) {
                tracing::warn!(%err, "the sidebar width could not be saved");
            }
        });
        if let Err(err) = spawned {
            tracing::warn!(%err, "no worker to save the sidebar width");
        }
    }

    pub(super) fn resizing_sidebar(&self) -> bool {
        self.side_resize.held.is_some()
    }

    /// Moving onto or off the edge changes its highlight.
    pub(super) fn sidebar_edge(&self, pos: Option<(f32, f32)>) -> bool {
        pos.is_some_and(|p| super::under(&self.hits, p).is_some_and(|h| h.action == BrainAction::ResizeSidebar))
    }
}

#[cfg(test)]
mod tests {
    use super::super::tests::{draw, window};
    use super::super::Launch;
    use super::*;
    use nova_app::{App, Button, Cx, Event};

    #[test]
    fn dragging_the_edge_resizes_without_opening_a_chat_and_release_ends_it() {
        let (mut w, theme) = window("side-resize", &Launch::default());
        draw(&mut w, &theme);
        let edge = w.hits.iter().find(|h| h.action == BrainAction::ResizeSidebar).unwrap().rect;
        let pos = (edge.x + edge.w / 2.0, edge.y + 80.0);
        let mut cx = Cx::default();
        w.event(&mut cx, Event::Press { pos, button: Button::Left, clicks: 1, mods: Default::default() });
        assert_eq!(w.cursor(pos), nova_app::CursorIcon::ColResize);
        w.pointer_moved((pos.0 + 180.0, pos.1));
        assert_eq!(w.cursor((800.0, 100.0)), nova_app::CursorIcon::ColResize);
        draw(&mut w, &theme);
        let side = w.hits.iter().find(|h| h.action == BrainAction::Sidebar).unwrap().rect;
        assert_eq!(side.w, 452.0);
        assert!(w.app.current.is_none());
        w.event(&mut cx, Event::Release { pos: (pos.0 + 200.0, pos.1), button: Button::Left, mods: Default::default() });
        assert_eq!(w.app.layout.preferred_sidebar_width(), 472);
        assert!(!w.resize_sidebar_to((pos.0, pos.1)));
        assert_eq!(w.cursor((800.0, 100.0)), nova_app::CursorIcon::Default);
    }

    #[test]
    fn dragging_stops_at_both_limits_and_hiding_preserves_the_width() {
        let (mut w, theme) = window("side-limits", &Launch::default());
        draw(&mut w, &theme);
        w.press_sidebar((270.0, 100.0));
        w.resize_sidebar_to((-1000.0, 100.0));
        assert_eq!(w.app.layout.preferred_sidebar_width(), 240);
        w.resize_sidebar_to((5000.0, 100.0));
        assert_eq!(w.app.layout.preferred_sidebar_width(), 632);
        w.release_sidebar((450.0, 100.0));
        w.app.layout.toggle_sidebar();
        draw(&mut w, &theme);
        assert!(!w.hits.iter().any(|h| h.action == BrainAction::ResizeSidebar));
        w.app.layout.toggle_sidebar();
        draw(&mut w, &theme);
        assert_eq!(w.app.layout.preferred_sidebar_width(), 452);
    }
}
