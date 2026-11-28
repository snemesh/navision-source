// SPDX-License-Identifier: FSL-1.1-ALv2
// Copyright (c) 2026 Sergey Nemesh <snemesh@gmail.com>
//! Points on the desktop as X11 apps count them: X's pixels are the desktop's
//! logical ones times Xwayland's scale. A program is an X11 app when one of
//! its windows (mapped or not: a program in the tray has only hidden ones)
//! is an X11 window.
//!
//! The tray tells a program where its icon is (SNI `Activate`,
//! `ContextMenu`), and the program puts its menu there in its own
//! coordinates: Wine took NovaOS's logical point for X pixels and opened
//! Battle.net's menu 1.5 times nearer the top left corner than the icon.

use crate::state::NovaState;

/// `at` (logical pixels) in X's pixels at Xwayland's `scale`.
fn to_x11(at: (i32, i32), scale: f64) -> (i32, i32) {
    ((at.0 as f64 * scale).round() as i32, (at.1 as f64 * scale).round() as i32)
}

impl NovaState {
    /// Program `pid` has an X11 window.
    fn is_x11_app(&self, pid: u32) -> bool {
        self.xwayland.windows.values().any(|w| w.pid() == Some(pid))
    }

    /// `at` on the desktop (logical pixels) as program `pid` counts it: in
    /// X's pixels for an X11 app, as it is for the others.
    pub fn point_for_program(&self, pid: Option<u32>, at: (i32, i32)) -> (i32, i32) {
        match pid {
            Some(pid) if self.is_x11_app(pid) => to_x11(at, self.x11_scale()),
            _ => at,
        }
    }
}

#[cfg(test)]
mod tests {
    use super::*;

    #[test]
    fn a_point_is_scaled_into_x_pixels() {
        assert_eq!(to_x11((1000, 13), 1.5), (1500, 20));
        assert_eq!(to_x11((1000, 13), 1.0), (1000, 13));
        assert_eq!(to_x11((7, 3), 1.25), (9, 4));
    }
}
