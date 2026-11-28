// SPDX-License-Identifier: FSL-1.1-ALv2
// Copyright (c) 2026 Sergey Nemesh <snemesh@gmail.com>
//! The dock's and the top bar's modes as `settings.json` keeps them
//! (`"dock": "always" | "auto" | "off"`, `"bar": "full" | "min"`), in the
//! order Settings shows them ([`nova_shell_ui::DOCK_MODES`], [`nova_shell_ui::BAR_MODES`]).

use serde::{Deserialize, Serialize};

#[derive(Debug, Clone, Copy, PartialEq, Eq, Default, Serialize, Deserialize)]
#[serde(rename_all = "snake_case")]
pub enum DockMode {
    /// «Всегда»: at the bottom, windows leave it its room.
    #[default]
    Always,
    /// «Автоскрытие»: out of sight until the pointer comes to the bottom
    /// edge; windows reach down over its place.
    Auto,
    /// «Выкл.».
    Off,
}

impl DockMode {
    pub const ALL: [DockMode; 3] = [DockMode::Always, DockMode::Auto, DockMode::Off];

    pub fn index(self) -> usize {
        Self::ALL.iter().position(|m| *m == self).unwrap_or(0)
    }

    /// The mode at `i` in Settings; past the end, the last.
    pub fn at(i: usize) -> Self {
        Self::ALL[i.min(Self::ALL.len() - 1)]
    }

    /// Windows leave the dock its room: only one that is always there.
    pub fn keeps_room(self) -> bool {
        self == DockMode::Always
    }
}

#[derive(Debug, Clone, Copy, PartialEq, Eq, Default, Serialize, Deserialize)]
#[serde(rename_all = "snake_case")]
pub enum BarMode {
    /// «Полная».
    #[default]
    Full,
    /// «Минимальная»: the clock and the power button.
    Min,
}

impl BarMode {
    pub const ALL: [BarMode; 2] = [BarMode::Full, BarMode::Min];

    pub fn index(self) -> usize {
        Self::ALL.iter().position(|m| *m == self).unwrap_or(0)
    }

    /// The mode at `i` in Settings; past the end, the last.
    pub fn at(i: usize) -> Self {
        Self::ALL[i.min(Self::ALL.len() - 1)]
    }
}

/// As `nova-ctl dock` names them.
impl From<nova_ipc::Dock> for DockMode {
    fn from(d: nova_ipc::Dock) -> Self {
        match d {
            nova_ipc::Dock::Always => DockMode::Always,
            nova_ipc::Dock::Auto => DockMode::Auto,
            nova_ipc::Dock::Off => DockMode::Off,
        }
    }
}

/// As `nova-ctl bar` names them.
impl From<nova_ipc::Bar> for BarMode {
    fn from(b: nova_ipc::Bar) -> Self {
        match b {
            nova_ipc::Bar::Full => BarMode::Full,
            nova_ipc::Bar::Min => BarMode::Min,
        }
    }
}

#[cfg(test)]
mod tests {
    use super::*;

    #[test]
    fn the_modes_are_in_the_order_settings_names_them() {
        assert_eq!(DockMode::ALL.len(), nova_shell_ui::DOCK_MODES.len());
        assert_eq!(BarMode::ALL.len(), nova_shell_ui::BAR_MODES.len());
        assert_eq!(nova_shell_ui::DOCK_MODES[DockMode::Auto.index()], "Автоскрытие");
        assert_eq!(nova_shell_ui::BAR_MODES[BarMode::Min.index()], "Минимальная");
        assert_eq!(DockMode::at(7), DockMode::Off);
        assert_eq!(BarMode::at(1), BarMode::Min);
        assert!(DockMode::Always.keeps_room() && !DockMode::Auto.keeps_room() && !DockMode::Off.keeps_room());
    }
}
