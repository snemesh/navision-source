// SPDX-License-Identifier: FSL-1.1-ALv2
// Copyright (c) 2026 Sergey Nemesh <snemesh@gmail.com>
//! Apps started from the dock whose first window has not come yet: that
//! window comes in out of the app's dock icon (`Origin`), as on macOS. A
//! launch is over when its window comes, when its start ends without one
//! (the process exited, or the app activated a window it already had), or
//! after [`START_TIMEOUT`]: a window that comes later just grows in place.

use crate::programs::launch::START_TIMEOUT;
use nova_apps::DockEntry;
use nova_core::WindowId;
use std::time::Instant;

/// Launches kept at most: older ones are forgotten (a click storm on the
/// dock), so the list stays a few entries long whatever the user does.
const MOST: usize = 8;

/// One app started from the dock.
#[derive(Debug, Clone, PartialEq)]
struct Launch {
    entry: DockEntry,
    /// The newest window id at the click: the app's window comes after it.
    after: WindowId,
    /// The activation token it was started with.
    token: String,
    at: Instant,
}

/// The launches waiting for their first window.
#[derive(Debug, Default)]
pub struct Launches(Vec<Launch>);

impl Launches {
    /// `entry` was started at `at` with `token`; `after`: the newest window then.
    pub fn started(&mut self, entry: DockEntry, after: WindowId, token: &str, at: Instant) {
        if self.0.len() == MOST {
            self.0.remove(0);
        }
        self.0.push(Launch { entry, after, token: token.into(), at });
    }

    /// Whether the window `id` of `app_id` that showed at `now` is the first
    /// one of a launch: that launch is over then.
    pub fn take(&mut self, id: WindowId, app_id: &str, now: Instant) -> bool {
        self.0.retain(|l| now.saturating_duration_since(l.at) < START_TIMEOUT);
        let Some(i) = self.0.iter().position(|l| id > l.after && l.entry.claims(app_id)) else { return false };
        self.0.remove(i);
        true
    }

    /// The start with `token` ended without a new window.
    pub fn over(&mut self, token: &str) {
        self.0.retain(|l| l.token != token);
    }
}

#[cfg(test)]
mod tests {
    use super::*;
    use std::time::Duration;

    #[test]
    fn the_first_new_window_of_a_launched_app_comes_from_its_icon() {
        let t0 = Instant::now();
        let mut l = Launches::default();
        l.started(DockEntry::Terminal, WindowId(4), "a", t0);
        assert!(!l.take(WindowId(3), "foot", t0), "a window older than the click");
        assert!(!l.take(WindowId(5), "nova-files", t0), "another app's window");
        assert!(l.take(WindowId(6), "foot", t0), "the app's new window");
        assert!(!l.take(WindowId(7), "foot", t0), "only its first one");
    }

    #[test]
    fn a_launch_without_a_window_is_forgotten() {
        let t0 = Instant::now();
        let mut l = Launches::default();
        l.started(DockEntry::Files, WindowId(1), "a", t0);
        l.over("a");
        assert!(!l.take(WindowId(2), "nova-files", t0), "its start ended: a window opened later just grows");
        l.started(DockEntry::Files, WindowId(1), "b", t0);
        assert!(!l.take(WindowId(2), "nova-files", t0 + START_TIMEOUT), "too late");
        for i in 0..=MOST as u64 {
            l.started(DockEntry::Terminal, WindowId(i), "c", t0 + Duration::from_millis(i));
        }
        assert_eq!(l.0.len(), MOST, "the list stays short");
    }
}
