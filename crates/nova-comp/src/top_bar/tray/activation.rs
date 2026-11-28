// SPDX-License-Identifier: FSL-1.1-ALv2
// Copyright (c) 2026 Sergey Nemesh <snemesh@gmail.com>
//! How a left click on a tray icon is told to its program: one SNI
//! `Activate`, or two in a row for a Windows program under Wine.
//!
//! Wine turns each `Activate` into a left click on the program's own tray
//! icon, and a second one soon after into a double click
//! (`WM_LBUTTONDBLCLK`). Windows programs open their window on a double
//! click and only show a menu on a single one: Battle.net closed to the tray
//! came back only after a double click (2026-11-02). A click soon after
//! such a pair is the user's own double click: the window is opening
//! already, and two more would make Wine see another click.

use std::time::{Duration, Instant};

/// A second click on the same icon within this long is the user's double
/// click (Windows' default double-click time).
const DOUBLE_CLICK: Duration = Duration::from_millis(500);

/// A program under Wine: Wine's tray icons are called `wine-<window>-<n>`.
fn is_wine(app: &str) -> bool {
    app.starts_with("wine-")
}

/// How many `Activate`s a left click on the icon of program `app` sends:
/// `last` is when the same program's icon was clicked before, if it was.
pub(super) fn activations(app: &str, last: Option<Instant>, now: Instant) -> usize {
    if !is_wine(app) {
        return 1;
    }
    match last {
        Some(at) if now.saturating_duration_since(at) < DOUBLE_CLICK => 0,
        _ => 2,
    }
}

#[cfg(test)]
mod tests {
    use super::*;

    #[test]
    fn a_windows_program_gets_a_double_click() {
        let now = Instant::now();
        assert_eq!(activations("TelegramDesktop", None, now), 1);
        assert_eq!(activations("TelegramDesktop", Some(now), now), 1, "its own double click is its business");
        assert_eq!(activations("wine-0x200f2-0", None, now), 2, "Battle.net opens its window on a double click");
        assert_eq!(activations("wine-0x200f2-0", Some(now - Duration::from_secs(2)), now), 2, "a click long after");
        assert_eq!(activations("wine-0x200f2-0", Some(now - Duration::from_millis(200)), now), 0, "the user's own second click");
    }
}
