// SPDX-License-Identifier: FSL-1.1-ALv2
// Copyright (c) 2026 Sergey Nemesh <snemesh@gmail.com>
//! How large an app's window shows what it draws, as a browser's zoom:
//! the steps there are and where each app's zoom is kept. It lives in
//! `settings.json` under [`KEY`] (`"zoom": {"nova-brain": 1.25}`): the compositor
//! writes it (Settings → Помощник «Масштаб окна», and ⌘+ / ⌘− / ⌘0 in the
//! window through [`crate::SettingsAction::Zoom`]); the app follows the file.

/// The steps ⌘+ and ⌘− walk and Settings offers, none in between: a few
/// presses always come back to 100 %.
pub const STEPS: [f64; 7] = [0.8, 0.9, 1.0, 1.1, 1.25, 1.5, 1.75];

/// The key of the zoom map in `settings.json`.
pub const KEY: &str = "zoom";

/// The step `zoom` is, if it is one.
pub fn index(zoom: f64) -> Option<usize> {
    STEPS.iter().position(|&s| (s - zoom).abs() < 1e-3)
}

/// The zoom one step up (`up`) or down from `now`; a value between the
/// steps goes to its neighbour, the ends stay.
pub fn after(now: f64, up: bool) -> f64 {
    if up {
        STEPS.iter().copied().find(|&s| s > now + 1e-3).unwrap_or(STEPS[STEPS.len() - 1])
    } else {
        STEPS.iter().rev().copied().find(|&s| s < now - 1e-3).unwrap_or(STEPS[0])
    }
}

/// A zoom within the steps' range; 1 for what is not a number.
pub fn sane(zoom: f64) -> f64 {
    if zoom.is_finite() {
        zoom.clamp(STEPS[0], STEPS[STEPS.len() - 1])
    } else {
        1.0
    }
}

/// «125 %», as the zoom is told to the user.
pub fn percent(zoom: f64) -> String {
    format!("{} %", (zoom * 100.0).round() as i64)
}

#[cfg(test)]
mod tests {
    use super::*;

    #[test]
    fn steps_walk_up_and_down_and_come_back() {
        assert_eq!(after(1.0, true), 1.1);
        assert_eq!(after(1.1, true), 1.25);
        assert_eq!(after(1.75, true), 1.75, "the top stays");
        assert_eq!(after(1.0, false), 0.9);
        assert_eq!(after(0.8, false), 0.8, "the bottom stays");
        assert_eq!(after(after(1.0, true), false), 1.0);
        assert_eq!(after(1.2, true), 1.25, "between steps: the neighbour");
        assert_eq!(after(1.2, false), 1.1);
        assert_eq!(index(1.25), Some(4));
        assert_eq!(index(1.2), None);
    }

    #[test]
    fn percent_is_whole() {
        assert_eq!(percent(1.25), "125 %");
        assert_eq!(percent(0.8), "80 %");
    }
}
