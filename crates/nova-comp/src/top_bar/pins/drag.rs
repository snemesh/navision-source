// SPDX-License-Identifier: FSL-1.1-ALv2
// Copyright (c) 2026 Sergey Nemesh <snemesh@gmail.com>
//! A window dragged by its title bar up into the top bar: the window
//! waits under the bar ([`crate::pointer::grabs::Slack`]), the pointer goes on, and
//! the pins' pill offers a slot; let go over the pill, and the window is
//! pinned and goes back where it was taken from (it followed the pointer
//! sideways, maybe off the screen). Only the move grab's own motion and
//! release get here.

use super::PinDrop;
use crate::windows::layers::UnderRef;
use crate::state::NovaState;
use nova_core::WindowId;
use nova_shell_ui::{Action, Hit};
use smithay::utils::{Logical, Point};

/// What the bar offers a window whose pointer is at height `y`: nothing
/// below the bar's bottom edge `bar`, a slot in the bar, the drop over the pill.
fn offer(y: f64, bar: f64, over_pill: bool) -> PinDrop {
    match (y < bar, over_pill) {
        (false, _) => PinDrop::None,
        (true, false) => PinDrop::Offered,
        (true, true) => PinDrop::Over,
    }
}

impl NovaState {
    /// The pointer moving window `id` is at `pos`.
    pub fn pins_drag(&mut self, id: WindowId, pos: Point<f64, Logical>) {
        // A window pinned already is offered nothing.
        if self.window_pinned(id) {
            return;
        }
        let Some(head) = self.wm.head_at(pos) else { return };
        let shell = self.shell.theme().shell;
        let bar = f64::from(head.zone.y + shell.top_bar_inset + shell.top_bar_height);
        let over = matches!(self.under_ref(pos), UnderRef::Shell(_, Hit { action: Action::PinDrop, .. }));
        let now = match offer(pos.y, bar, over) {
            PinDrop::None => None,
            drop => Some((id, drop)),
        };
        if self.pins.drop != now {
            self.pins.drop = now;
            self.frame.redraw(crate::frame::clock::Redraw::Pins);
        }
    }

    /// The move of window `id` ended: pinned when let go over the pill.
    /// True then: the window goes back where it was taken from.
    pub fn pins_drag_end(&mut self, id: WindowId) -> bool {
        let Some((window, drop)) = self.pins.drop.take() else { return false };
        self.frame.redraw(crate::frame::clock::Redraw::Pins);
        if window == id && drop == PinDrop::Over {
            self.pin_window(id);
            return true;
        }
        false
    }
}

#[cfg(test)]
mod tests {
    use super::*;

    #[test]
    fn the_slot_shows_only_up_in_the_bar_and_takes_the_drop_over_the_pill() {
        assert_eq!(offer(60.0, 42.0, false), PinDrop::None, "under the bar: an ordinary move");
        assert_eq!(offer(60.0, 42.0, true), PinDrop::None);
        assert_eq!(offer(20.0, 42.0, false), PinDrop::Offered);
        assert_eq!(offer(20.0, 42.0, true), PinDrop::Over);
    }
}
