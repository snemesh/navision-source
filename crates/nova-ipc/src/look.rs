// SPDX-License-Identifier: FSL-1.1-ALv2
// Copyright (c) 2026 Sergey Nemesh <snemesh@gmail.com>
//! How the shell looks, as requests name it: the theme, the dock and the
//! top bar (Settings → Внешний вид, Док и панель).

use serde::{Deserialize, Serialize};

#[derive(Debug, Clone, Copy, PartialEq, Eq, Serialize, Deserialize)]
#[serde(rename_all = "snake_case")]
pub enum Theme {
    Light,
    Dark,
    /// Light by day, dark from 20:00 to 7:00 (Settings' «Системная»).
    System,
}

/// The dock: «Всегда», «Автоскрытие» (it slides in when the pointer comes
/// to the bottom edge, and windows take its room), «Выкл.».
#[derive(Debug, Clone, Copy, PartialEq, Eq, Serialize, Deserialize)]
#[serde(rename_all = "snake_case")]
pub enum Dock {
    Always,
    Auto,
    Off,
}

/// The top bar: «Полная», or «Минимальная» with only the clock and the
/// power button.
#[derive(Debug, Clone, Copy, PartialEq, Eq, Serialize, Deserialize)]
#[serde(rename_all = "snake_case")]
pub enum Bar {
    Full,
    Min,
}

#[cfg(test)]
mod tests {
    use super::*;

    /// Scripts write these by hand: the spelling is the protocol.
    #[test]
    fn modes_are_spelled_as_nova_ctl_takes_them() {
        assert_eq!(serde_json::to_string(&Dock::Auto).unwrap(), "\"auto\"");
        assert_eq!(serde_json::from_str::<Dock>("\"off\"").unwrap(), Dock::Off);
        assert_eq!(serde_json::to_string(&Bar::Min).unwrap(), "\"min\"");
        assert_eq!(serde_json::from_str::<Theme>("\"system\"").unwrap(), Theme::System);
    }
}
