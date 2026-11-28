// SPDX-License-Identifier: FSL-1.1-ALv2
// Copyright (c) 2026 Sergey Nemesh <snemesh@gmail.com>
//! Whether the keyboard is a Mac's, as the compositor decides it: the
//! settings file's `mac_layout` when it is set, else whether an Apple
//! keyboard is plugged in (`nova-comp`'s `mac_layout`). Windows say their
//! shortcuts through [`caption`]: «⌘K» on a Mac, «Ctrl+K» on a PC.

use std::{
    borrow::Cow,
    sync::{
        atomic::{AtomicBool, Ordering::Relaxed},
        OnceLock,
    },
};

/// Set from the settings file as it is read ([`follow`]).
static MAC: AtomicBool = AtomicBool::new(false);

/// The keyboard is a Mac's: shortcuts are ⌘ ones.
pub fn mac() -> bool {
    MAC.load(Relaxed)
}

/// `text` with its shortcuts as this keyboard names them.
pub fn caption(text: &str) -> Cow<'_, str> {
    nova_words::keys::caption(text, mac())
}

/// The settings file reads `settings` now: whether the notation changed.
pub(crate) fn follow(settings: &str) -> bool {
    let mac = chosen(settings).unwrap_or_else(apple_plugged);
    MAC.swap(mac, Relaxed) != mac
}

/// `mac_layout` of the settings file, when the person chose.
fn chosen(settings: &str) -> Option<bool> {
    serde_json::from_str::<serde_json::Value>(settings).ok()?.get("mac_layout")?.as_bool()
}

/// An Apple keyboard among the input devices, looked at once: the
/// compositor too switches to a Mac's only when one comes, never back.
fn apple_plugged() -> bool {
    static APPLE: OnceLock<bool> = OnceLock::new();
    *APPLE.get_or_init(|| std::fs::read_to_string("/proc/bus/input/devices").is_ok_and(|t| has_apple(&t)))
}

/// `/proc/bus/input/devices` names an Apple keyboard (`N: Name="…"`), by
/// the compositor's rule.
fn has_apple(devices: &str) -> bool {
    devices
        .lines()
        .filter_map(|l| l.strip_prefix("N: Name=\""))
        .map(|n| n.trim_end_matches('"'))
        .any(|n| n.starts_with("Apple") || n.contains("Magic Keyboard"))
}

#[cfg(test)]
mod tests {
    use super::*;

    #[test]
    fn the_settings_choice_wins() {
        assert_eq!(chosen(r#"{"mac_layout":true}"#), Some(true));
        assert_eq!(chosen(r#"{"mac_layout":false}"#), Some(false));
        assert_eq!(chosen(r#"{"theme":"dark"}"#), None);
        assert_eq!(chosen("not json"), None);
    }

    #[test]
    fn an_apple_keyboard_by_its_name() {
        let pc = "I: Bus=0011\nN: Name=\"AT Translated Set 2 keyboard\"\n\nN: Name=\"VirtualPS/2 VMware VMMouse\"\n";
        assert!(!has_apple(pc));
        assert!(has_apple("N: Name=\"Apple Inc. Magic Keyboard with Numeric Keypad\"\n"));
        assert!(has_apple("N: Name=\"Magic Keyboard\"\n"));
    }
}
