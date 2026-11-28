// SPDX-License-Identifier: FSL-1.1-ALv2
// Copyright (c) 2026 Sergey Nemesh <snemesh@gmail.com>
//! Light or dark as the user chose it in Settings: `"theme"` of
//! `settings.json` (light, dark, or system — dark from 20:00 to 7:00), the
//! one rule apps and services that draw or show NovaOS's look follow.

use crate::Mode;
use std::path::Path;

/// The user's choice in Settings.
#[derive(Debug, Clone, Copy, PartialEq, Eq)]
pub enum Choice {
    /// Light by day, dark from 20:00 to 7:00.
    System,
    Light,
    Dark,
}

impl Choice {
    /// From the settings file's text; anything unreadable is the default.
    pub fn parse(settings: &str) -> Self {
        let value: serde_json::Value = serde_json::from_str(settings).unwrap_or_default();
        match value.get("theme").and_then(|t| t.as_str()) {
            Some("light") => Choice::Light,
            Some("dark") => Choice::Dark,
            _ => Choice::System,
        }
    }

    pub fn read(path: &Path) -> Self {
        std::fs::read_to_string(path).map(|s| Self::parse(&s)).unwrap_or(Choice::System)
    }

    /// The same rule as the compositor's.
    pub fn mode(self, hour: u32) -> Mode {
        let dark = match self {
            Choice::Light => false,
            Choice::Dark => true,
            Choice::System => !(7..20).contains(&hour),
        };
        if dark { Mode::Dark } else { Mode::Light }
    }
}

#[cfg(test)]
mod tests {
    use super::*;

    #[test]
    fn the_choice_comes_from_settings_json() {
        assert_eq!(Choice::parse(r#"{"theme":"dark","dust":false}"#), Choice::Dark);
        assert_eq!(Choice::parse(r#"{"theme":"light"}"#), Choice::Light);
        assert_eq!(Choice::parse(r#"{"theme":"system"}"#), Choice::System);
        assert_eq!(Choice::parse(r#"{"dust":false}"#), Choice::System, "missing: the default");
        assert_eq!(Choice::parse("not json"), Choice::System);
    }

    #[test]
    fn system_is_dark_from_eight_to_seven() {
        assert_eq!(Choice::System.mode(12), Mode::Light);
        assert_eq!(Choice::System.mode(7), Mode::Light);
        assert_eq!(Choice::System.mode(20), Mode::Dark);
        assert_eq!(Choice::System.mode(3), Mode::Dark);
        assert_eq!(Choice::Light.mode(3), Mode::Light);
        assert_eq!(Choice::Dark.mode(12), Mode::Dark);
    }
}
