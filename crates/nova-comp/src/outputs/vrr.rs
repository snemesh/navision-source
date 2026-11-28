// SPDX-License-Identifier: FSL-1.1-ALv2
// Copyright (c) 2026 Sergey Nemesh <snemesh@gmail.com>
//! When a monitor refreshes as frames come (VRR: FreeSync, Adaptive-Sync).
//!
//! On the desktop, frames come unevenly: a key, a twinkling star, a commit
//! of a window. Below the panel's lowest rate the driver repeats frames on
//! its own (low framerate compensation), and a flip that comes while the
//! panel shows a repeat waits for its end — live on the G8, typing in a
//! terminal, 15 % of the frames came a period late and the vblanks were
//! 15 ms apart instead of 8.3. A fixed refresh is what late drawing plans
//! for exactly. So, as KWin's default policy «Automatic» and Mutter do,
//! VRR is on while a fullscreen window shows on the monitor (a game, a
//! video), where frames come at the content's own rate, and off on the
//! desktop. «Always» keeps it on everywhere, «Never» off.
//!
//! settings.json keeps `"vrr": true` / `false` as before (now: for
//! fullscreen windows / never) and takes `"vrr": "always"` (or
//! `"fullscreen"`, `"never"`).

use serde::{Deserialize, Serialize};

/// When variable refresh is on.
#[derive(Debug, Clone, Copy, PartialEq, Eq, Default, Serialize, Deserialize)]
#[serde(rename_all = "lowercase")]
pub enum VrrPolicy {
    /// Fixed refresh.
    #[default]
    Never,
    /// While a fullscreen window shows on the monitor.
    Fullscreen,
    /// Everywhere, the desktop too.
    Always,
}

impl VrrPolicy {
    /// Whether the monitor runs variable refresh now, a fullscreen window
    /// showing on it or not.
    pub fn wanted(self, fullscreen: bool) -> bool {
        match self {
            VrrPolicy::Never => false,
            VrrPolicy::Fullscreen => fullscreen,
            VrrPolicy::Always => true,
        }
    }

    /// Its name in settings.json and on the control socket.
    pub fn name(self) -> &'static str {
        match self {
            VrrPolicy::Never => "never",
            VrrPolicy::Fullscreen => "fullscreen",
            VrrPolicy::Always => "always",
        }
    }
}

/// The `vrr` of a monitor in settings.json: a switch, as it always was, or
/// a policy by name.
#[derive(Debug, Clone, Copy, PartialEq, Eq, Serialize, Deserialize)]
#[serde(untagged)]
pub enum VrrSetting {
    Switch(bool),
    Policy(VrrPolicy),
}

impl VrrSetting {
    /// The policy it names: on — for fullscreen windows.
    pub fn policy(self) -> VrrPolicy {
        match self {
            VrrSetting::Switch(true) => VrrPolicy::Fullscreen,
            VrrSetting::Switch(false) => VrrPolicy::Never,
            VrrSetting::Policy(p) => p,
        }
    }

    /// How `policy` is written: the switch where it is one, so that an
    /// older NovaOS reading the file still understands it.
    pub fn of(policy: VrrPolicy) -> Self {
        match policy {
            VrrPolicy::Never => VrrSetting::Switch(false),
            VrrPolicy::Fullscreen => VrrSetting::Switch(true),
            VrrPolicy::Always => VrrSetting::Policy(VrrPolicy::Always),
        }
    }
}

/// The policy of a monitor whose settings say `setting` (none: never).
pub fn policy(setting: Option<VrrSetting>) -> VrrPolicy {
    setting.map_or(VrrPolicy::Never, VrrSetting::policy)
}

#[cfg(test)]
mod tests {
    use super::*;

    #[test]
    fn on_means_for_fullscreen_windows_and_always_is_a_word() {
        let read = |json: &str| serde_json::from_str::<VrrSetting>(json).unwrap().policy();
        assert_eq!(read("true"), VrrPolicy::Fullscreen);
        assert_eq!(read("false"), VrrPolicy::Never);
        assert_eq!(read("\"always\""), VrrPolicy::Always);
        assert_eq!(read("\"fullscreen\""), VrrPolicy::Fullscreen);
        assert_eq!(policy(None), VrrPolicy::Never, "not set: a fixed refresh");
        for p in [VrrPolicy::Never, VrrPolicy::Fullscreen, VrrPolicy::Always] {
            let json = serde_json::to_string(&VrrSetting::of(p)).unwrap();
            assert_eq!(read(&json), p, "{json}");
        }
        assert_eq!(serde_json::to_string(&VrrSetting::of(VrrPolicy::Fullscreen)).unwrap(), "true", "older NovaOS reads it");
    }

    #[test]
    fn variable_refresh_follows_the_fullscreen_window() {
        assert!(!VrrPolicy::Fullscreen.wanted(false), "the desktop: fixed");
        assert!(VrrPolicy::Fullscreen.wanted(true), "a game or a video fullscreen: variable");
        assert!(VrrPolicy::Always.wanted(false) && !VrrPolicy::Never.wanted(true));
    }
}
