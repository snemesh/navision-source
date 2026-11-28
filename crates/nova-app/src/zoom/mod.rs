// SPDX-License-Identifier: FSL-1.1-ALv2
// Copyright (c) 2026 Sergey Nemesh <snemesh@gmail.com>
//! How large an app's window shows what it draws, as a browser's zoom
//! (⌘+ / ⌘− / ⌘0): the app lays out a body `1/zoom` the size of the window
//! and the toolkit draws it `zoom` times larger, text, icons and gaps alike.
//! An app takes part through [`crate::App::zooms`]. The zoom is the
//! settings file's (`nova_settings::zoom`): Settings sets it there, a key
//! in the window asks the compositor to ([`keeper`]), and the window
//! follows the file ([`Sync`]).

pub(crate) mod keeper;
pub(crate) mod legacy;
mod sync;

pub(crate) use sync::Sync;

use nova_settings::zoom;

/// What a key does to the zoom.
#[derive(Debug, Clone, Copy, PartialEq, Eq)]
pub enum Step {
    In,
    Out,
    Reset,
}

impl Step {
    /// The zoom shortcut `key` with `mods` is: ⌘= (⌘+ with Shift), ⌘−, ⌘0,
    /// in any layout. Ctrl+_ (Shift and minus) is not one: in a terminal
    /// it is the shell's undo. Ctrl+= / Ctrl+− / Ctrl+0 zoom even while a
    /// terminal inside the window has the keys, as they do in a terminal
    /// window (the compositor sends ⌘− to a terminal as Ctrl+−,
    /// `nova-comp/src/keyboard/mackeys.rs`).
    pub fn of(key: crate::Key, mods: crate::Mods) -> Option<Step> {
        if !mods.cmd() || mods.alt {
            return None;
        }
        match key {
            crate::Key::Char('=' | '+') => Some(Step::In),
            crate::Key::Char('-') if !mods.shift => Some(Step::Out),
            crate::Key::Char('0') if !mods.shift => Some(Step::Reset),
            _ => None,
        }
    }
}

/// The zoom after `step` from `now`.
pub fn after(now: f64, step: Step) -> f64 {
    match step {
        Step::Reset => 1.0,
        Step::In => zoom::after(now, true),
        Step::Out => zoom::after(now, false),
    }
}

/// `app_id`'s zoom in the settings file's text, if the file has one
/// (100 % is left out of it).
pub(crate) fn kept(settings: &str, app_id: &str) -> Option<f64> {
    let value = serde_json::from_str::<serde_json::Value>(settings).ok()?;
    value.get(zoom::KEY)?.get(app_id)?.as_f64().map(zoom::sane)
}

/// `app_id`'s zoom in the settings file's text; 1 without one.
pub(crate) fn of(settings: &str, app_id: &str) -> f64 {
    kept(settings, app_id).unwrap_or(1.0)
}

/// The zoom a window of `window` px shows the chosen `zoom` at, for an app
/// whose body is at least `min` px: a zoom above 100 % is lowered so the
/// body is not laid out smaller than that (the smallest size asked of the
/// compositor is only a hint), but never below 100 %.
pub(crate) fn fit(zoom: f64, window: (u32, u32), min: (u32, u32)) -> f64 {
    if zoom <= 1.0 {
        return zoom;
    }
    let most = |w: u32, m: u32| if m == 0 { f64::INFINITY } else { w as f64 / m as f64 };
    let most = most(window.0, min.0).min(most(window.1, min.1));
    zoom.min(most.max(1.0))
}

#[cfg(test)]
mod tests {
    use super::*;
    use crate::{Key, Mods};

    #[test]
    fn keys_walk_the_steps() {
        assert_eq!(after(1.0, Step::In), 1.1);
        assert_eq!(after(1.0, Step::Out), 0.9);
        assert_eq!(after(1.5, Step::Reset), 1.0);
    }

    #[test]
    fn the_shortcuts_need_the_command_key() {
        let cmd = Mods { ctrl: true, ..Mods::default() };
        let shift = Mods { ctrl: true, shift: true, ..Mods::default() };
        assert_eq!(Step::of(Key::Char('='), cmd), Some(Step::In));
        assert_eq!(Step::of(Key::Char('+'), shift), Some(Step::In));
        assert_eq!(Step::of(Key::Char('-'), cmd), Some(Step::Out));
        assert_eq!(Step::of(Key::Char('0'), Mods { logo: true, ..Mods::default() }), Some(Step::Reset));
        assert_eq!(Step::of(Key::Char('='), Mods::default()), None);
        assert_eq!(Step::of(Key::Char('-'), Mods { ctrl: true, alt: true, ..Mods::default() }), None);
        assert_eq!(Step::of(Key::Char('k'), cmd), None);
    }

    #[test]
    fn ctrl_underscore_is_the_shells() {
        let shift = Mods { ctrl: true, shift: true, ..Mods::default() };
        assert_eq!(Step::of(Key::Char('_'), shift), None, "Ctrl+_ is readline's undo");
        assert_eq!(Step::of(Key::Char('_'), Mods { ctrl: true, ..Mods::default() }), None);
        assert_eq!(Step::of(Key::Char('-'), shift), None);
        assert_eq!(Step::of(Key::Char(')'), shift), None);
    }

    #[test]
    fn each_app_reads_its_own() {
        let text = r#"{"theme":"dark","zoom":{"nova-brain":1.25,"nova-files":0.9}}"#;
        assert_eq!(of(text, "nova-brain"), 1.25);
        assert_eq!(of(text, "nova-files"), 0.9);
        assert_eq!(of(text, "nova-editor"), 1.0);
        assert_eq!(kept(text, "nova-editor"), None);
        assert_eq!(of(r#"{"theme":"dark"}"#, "nova-brain"), 1.0);
        assert_eq!(of("not json", "nova-brain"), 1.0);
        assert_eq!(of(r#"{"zoom":{"nova-brain":40}}"#, "nova-brain"), 1.75, "out of range is clamped");
    }

    #[test]
    fn a_narrow_window_lowers_a_large_zoom() {
        // 600 px at 175 % would leave Помощник 343 px of its 420.
        let z = fit(1.75, (600, 900), (420, 300));
        assert!((z - 600.0 / 420.0).abs() < 1e-9, "{z}");
        assert!(600.0 / z >= 420.0 - 1e-9);
        assert_eq!(fit(1.75, (1400, 900), (420, 300)), 1.75, "a wide window shows it whole");
        assert_eq!(fit(1.5, (300, 900), (420, 300)), 1.0, "never below 100 % for a window under its smallest");
        assert_eq!(fit(0.8, (300, 200), (420, 300)), 0.8, "a small zoom only makes room");
        assert_eq!(fit(1.25, (700, 300), (420, 280)), 300.0 / 280.0, "the height counts too");
        assert_eq!(fit(1.5, (100, 100), (0, 0)), 1.5);
    }
}
