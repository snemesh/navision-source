// SPDX-License-Identifier: FSL-1.1-ALv2
// Copyright (c) 2026 Sergey Nemesh <snemesh@gmail.com>
//! What the left button is doing on the window, from press to release:
//! a click, a double click, a drag of the selection or a band.

use super::{band::Band, Drag};
use crate::ui::FileAction;
use nova_app::input::near;
use std::path::PathBuf;

/// What the left button is doing on the window: the press, whether it
/// became a drag or a band, and the item the last click hit (for double
/// clicks).
#[derive(Default)]
pub struct Gesture {
    press: Option<Press>,
    last_click: Option<FileAction>,
    pub drag: Option<Drag>,
    pub(super) band: Option<Band>,
    /// Pressed on an item of a bigger selection (pane, row, path): let go
    /// without dragging, only it stays selected, as in Finder.
    pub(super) narrow: Option<(usize, usize, PathBuf)>,
}

struct Press {
    action: FileAction,
    at: (f32, f32),
}

impl Gesture {
    /// The button went down on `action`; `double` is the toolkit's double
    /// click. Returns what a double click completes: the first click's
    /// action, even if what lies under the pointer changed in between (the
    /// columns view moves when a click opens a folder).
    pub(super) fn press(&mut self, action: Option<FileAction>, at: (f32, f32), double: bool) -> Option<FileAction> {
        let first = self.last_click.take();
        let double = if double { first } else { None };
        if double.is_none() {
            self.last_click = action.clone();
        }
        self.press = action.map(|action| Press { action, at });
        self.narrow = None;
        double
    }

    /// The button went up anywhere: the press is over, and the drag, if
    /// there is one, is dropped.
    pub(super) fn release(&mut self) -> Option<Drag> {
        self.press = None;
        self.drag.take()
    }

    /// The pointer moved: the pressed item (pane, row, path) once the
    /// pointer went far enough to start dragging it. Only while the button
    /// is held: a finished click never turns into a drag.
    pub(super) fn drag_from(&self, at: (f32, f32)) -> Option<(usize, usize, PathBuf)> {
        let press = self.press.as_ref().filter(|_| self.drag.is_none())?;
        let FileAction::Item { pane, index, path } = &press.action else { return None };
        (!near(press.at, at)).then(|| (*pane, *index, path.clone()))
    }

    /// The button went up: the sidebar row pressed (where it goes), if the
    /// press did not become a drag.
    pub(super) fn side_click(&self) -> Option<PathBuf> {
        let press = self.press.as_ref().filter(|_| self.drag.is_none())?;
        let FileAction::GoPath(path) = &press.action else { return None };
        Some(path.clone())
    }

    /// The pointer moved: the sidebar row pressed (where it goes) once the
    /// pointer went far enough to start dragging it, as the item's drag.
    pub(super) fn side_drag_from(&self, at: (f32, f32)) -> Option<PathBuf> {
        let press = self.press.as_ref().filter(|_| self.drag.is_none())?;
        let FileAction::GoPath(path) = &press.action else { return None };
        (!near(press.at, at)).then(|| path.clone())
    }
}

#[cfg(test)]
mod tests {
    use super::*;

    #[test]
    fn a_finished_click_never_turns_into_a_drag() {
        let mut g = Gesture::default();
        let item = FileAction::Item { pane: 0, index: 1, path: "/home/report.pdf".into() };
        g.press(Some(item), (10.0, 10.0), false);
        assert_eq!(g.drag_from((12.0, 10.0)), None, "not far enough yet");
        assert_eq!(g.drag_from((30.0, 10.0)), Some((0, 1, "/home/report.pdf".into())), "held and moved: a drag starts");
        assert!(g.release().is_none());
        assert_eq!(g.drag_from((60.0, 10.0)), None, "the button is up: moving drags nothing");
        g.press(Some(FileAction::GoPath("/home/Загрузки".into())), (60.0, 10.0), false);
        assert!(g.release().is_none(), "so the next click drops nothing anywhere");
    }

    #[test]
    fn a_double_click_belongs_to_what_the_first_click_hit() {
        let mut g = Gesture::default();
        let first = FileAction::Column { dir: "/a".into(), name: "X".into() };
        assert_eq!(g.press(Some(first.clone()), (100.0, 50.0), false), None);
        g.release();
        // The first click opened X and the columns moved: the same spot now shows a child of X.
        let moved = FileAction::Column { dir: "/a/X".into(), name: "k1".into() };
        assert_eq!(g.press(Some(moved.clone()), (101.0, 50.0), true), Some(first));
        g.release();
        assert_eq!(g.press(Some(moved.clone()), (101.0, 50.0), false), None, "a third press starts over");
        assert_eq!(g.press(Some(moved), (101.0, 50.0), true), Some(FileAction::Column { dir: "/a/X".into(), name: "k1".into() }), "a fourth completes a double click");
    }
}
