// SPDX-License-Identifier: FSL-1.1-ALv2
// Copyright (c) 2026 Sergey Nemesh <snemesh@gmail.com>
//! «Печать по буквам» (Settings → Терминал): the programs' output shown a
//! letter at a time. The choice lives in `settings.json` under `terminal`
//! (`typing`, `typing_speed`), written by the compositor; every session
//! reads it there ([`from_settings`]), so both NovaOS terminals — foot and
//! Помощник's — type alike and nothing else has to carry it.

use serde::Deserialize;
use std::time::Duration;

/// How fast a session types.
#[derive(Debug, Clone, Copy, PartialEq)]
pub struct Typing {
    /// Letters a second while the output is short.
    pub cps: f64,
    /// A letter is shown at most this long after the programs wrote it:
    /// longer output is typed faster, never later.
    pub lag: Duration,
}

/// The speeds of Settings → Терминал, slow to fast; «Обычно» is [`DEFAULT_SPEED`].
pub const SPEEDS: [Typing; 3] = [
    Typing { cps: 60.0, lag: Duration::from_millis(1500) },
    Typing { cps: 150.0, lag: Duration::from_millis(1000) },
    Typing { cps: 400.0, lag: Duration::from_millis(500) },
];

/// Their names, in the same order.
pub const SPEED_NAMES: [&str; 3] = ["Медленно", "Обычно", "Быстро"];

pub const DEFAULT_SPEED: usize = 1;

#[derive(Deserialize, Default)]
struct Settings {
    #[serde(default)]
    terminal: Terminal,
}

#[derive(Deserialize, Default)]
struct Terminal {
    #[serde(default)]
    typing: Option<bool>,
    #[serde(default)]
    typing_speed: Option<usize>,
}

/// The typing chosen in `settings.json`; `None` when it is off, not
/// chosen, or the file cannot be read as settings.
pub fn from_settings(json: &[u8]) -> Option<Typing> {
    let t = serde_json::from_slice::<Settings>(json).ok()?.terminal;
    t.typing.filter(|&on| on)?;
    Some(SPEEDS[t.typing_speed.unwrap_or(DEFAULT_SPEED).min(SPEEDS.len() - 1)])
}

#[cfg(test)]
mod tests {
    use super::*;

    #[test]
    fn off_unless_chosen() {
        assert_eq!(from_settings(b"{}"), None);
        assert_eq!(from_settings(br#"{"terminal":{"size":11.0}}"#), None);
        assert_eq!(from_settings(br#"{"terminal":{"typing":false,"typing_speed":2}}"#), None);
        assert_eq!(from_settings(b"not json"), None);
    }

    #[test]
    fn on_at_its_speed() {
        assert_eq!(from_settings(br#"{"theme":"dark","terminal":{"typing":true}}"#), Some(SPEEDS[DEFAULT_SPEED]));
        assert_eq!(from_settings(br#"{"terminal":{"typing":true,"typing_speed":0}}"#), Some(SPEEDS[0]));
        assert_eq!(from_settings(br#"{"terminal":{"typing":true,"typing_speed":9}}"#), Some(SPEEDS[2]), "past the end: the fastest");
    }

    #[test]
    fn faster_speeds_lag_less() {
        assert!(SPEEDS.windows(2).all(|w| w[0].cps < w[1].cps && w[0].lag > w[1].lag));
        assert_eq!(SPEEDS.len(), SPEED_NAMES.len());
    }
}
