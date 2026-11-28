// SPDX-License-Identifier: FSL-1.1-ALv2
// Copyright (c) 2026 Sergey Nemesh <snemesh@gmail.com>
//! What the last frame that took a scene change took: the answer to «what
//! kept the screen from settling» for a client whose wait ran out
//! (`nova-ctl settle`, the agents' `wait_settled`). Kept in place, not
//! made anew each frame: its lists are cleared and refilled.

use super::{Motion, Redraw};
use nova_core::WindowId;

#[derive(Debug, Clone, Default, PartialEq)]
pub struct Taken {
    /// The motions moving then.
    pub moving: Vec<Motion>,
    /// The first cause of a whole scene asked for, if one was.
    pub redraw: Option<Redraw>,
    /// The scene of some outputs only was marked (a motion shown there).
    pub outputs: bool,
    /// Windows that drew a new buffer.
    pub windows: Vec<WindowId>,
}

impl Taken {
    pub(super) fn set(&mut self, moving: impl Iterator<Item = Motion>, redraw: Option<Redraw>, outputs: bool, windows: impl Iterator<Item = WindowId>) {
        self.moving.clear();
        self.moving.extend(moving);
        self.redraw = redraw;
        self.outputs = outputs;
        self.windows.clear();
        self.windows.extend(windows);
        self.windows.dedup();
    }

    /// In words, a window by `name`: «moving Launch; redraw Windows;
    /// drew foot, nova-files».
    pub fn describe(&self, name: impl Fn(WindowId) -> String) -> String {
        let mut parts = Vec::new();
        if !self.moving.is_empty() {
            parts.push(format!("moving {}", self.moving.iter().map(|m| format!("{m:?}")).collect::<Vec<_>>().join(", ")));
        }
        if let Some(why) = self.redraw {
            parts.push(format!("redraw {why:?}"));
        } else if self.outputs && self.moving.is_empty() {
            parts.push("the scene of an output".into());
        }
        if !self.windows.is_empty() {
            parts.push(format!("drew {}", self.windows.iter().map(|&w| name(w)).collect::<Vec<_>>().join(", ")));
        }
        parts.join("; ")
    }
}

#[cfg(test)]
mod tests {
    use super::*;

    #[test]
    fn says_what_moved_what_asked_for_the_scene_and_which_windows_drew() {
        let mut t = Taken::default();
        assert_eq!(t.describe(|_| String::new()), "");
        t.set([Motion::Press].into_iter(), Some(Redraw::Windows), true, [WindowId(3), WindowId(3), WindowId(5)].into_iter());
        assert_eq!(t.describe(|w| format!("w{}", w.0)), "moving Press; redraw Windows; drew w3, w5");
        // Refilled, not added to.
        t.set(std::iter::empty(), None, true, std::iter::empty());
        assert_eq!(t.describe(|_| String::new()), "the scene of an output");
    }
}
