// SPDX-License-Identifier: FSL-1.1-ALv2
// Copyright (c) 2026 Sergey Nemesh <snemesh@gmail.com>
//! The title strip the window takes from the compositor's frame
//! ([`crate::ui::STRIP`]): the title row is the title bar, and a press on it
//! where nothing is drawn moves the window (a double click maximizes it),
//! as on Claude Code's and Finder's. While the models' menu is open such a
//! press closes it instead.

use super::{under, BrainWindow};

impl BrainWindow {
    /// Whether a press at `pos` on the strip moves the window.
    pub(super) fn strip_moves(&self, pos: (f32, f32)) -> bool {
        !self.app.menu.open && pos.1 < crate::ui::STRIP as f32 && under(&self.hits, pos).is_none()
    }
}
