// SPDX-License-Identifier: FSL-1.1-ALv2
// Copyright (c) 2026 Sergey Nemesh <snemesh@gmail.com>
//! Settings → Стол и Док: when the dock shows, how full the top bar is,
//! the music capsule, how new windows are placed and how desktops switch,
//! how each desktop tiles, and Claude's shared chats.

use serde::{Deserialize, Serialize};

/// What Стол и Док shows: indices into the dock's and the bar's modes, and its switches.
#[derive(Debug, Clone, PartialEq, Default, Serialize, Deserialize)]
pub struct DockModel {
    pub dock: usize,
    pub bar: usize,
    pub music_bar: bool,
    /// New windows join the tiled layout.
    #[serde(default)]
    pub autotile: bool,
    /// Claude Desktop on every desktop shows the same Code sessions.
    #[serde(default)]
    pub claude_shared_sessions: bool,
    /// «Увеличение»: the icons under the pointer grow, and how much (0 to 1
    /// along the slider's range).
    #[serde(default)]
    pub magnify: bool,
    #[serde(default)]
    pub magnify_size: f32,
    /// «Смена стола»: index into [`crate::DESK_LOOKS`], «Сдвиг» first; set
    /// with `AppearanceAction::DeskLook`, as before it moved here.
    #[serde(default)]
    pub desk_look: usize,
    /// The layouts a desktop may tile with, in the order the window menu
    /// shows them (`nova_core::layout::LAYOUTS`).
    #[serde(default)]
    pub layouts: Vec<LayoutName>,
    /// How each desktop of the monitor the user works on tiles, the first first.
    #[serde(default)]
    pub desks: Vec<DeskTile>,
    /// The menu open over a desktop's row.
    #[serde(default)]
    pub menu: Option<(usize, TileMenu)>,
}

/// A layout as Settings names it, and the numbers it reads.
#[derive(Debug, Clone, PartialEq, Eq, Default, Serialize, Deserialize)]
#[serde(default)]
pub struct LayoutName {
    /// Its id in `settings.json` and for `set_layout` (`columns`, `master`…).
    pub id: String,
    /// What the window menu calls it.
    pub title: String,
    /// It has a master area: how many windows it holds.
    pub masters: bool,
    /// It has a share of the screen to set.
    pub ratio: bool,
}

/// How one desktop tiles.
#[derive(Debug, Clone, Copy, PartialEq, Default, Serialize, Deserialize)]
#[serde(default)]
pub struct DeskTile {
    /// Index into [`DockModel::layouts`].
    pub layout: usize,
    /// Windows in the master area.
    pub masters: usize,
    /// The master area's share, in percent.
    pub ratio: u8,
    /// Its windows are in tiles now, not floating: the layout shows.
    pub tiled: bool,
}

/// The menus of a desktop's row.
#[derive(Debug, Clone, Copy, PartialEq, Eq, Serialize, Deserialize)]
pub enum TileMenu {
    Layout,
    Masters,
    Ratio,
}

/// How many windows the master area may be given from Settings, from none
/// (all in the stack) up: more is a stack turned over. The keys go further
/// (`nova_core::Params::MAX_MASTERS`); such a number shows as it is.
pub const TILE_MASTERS: [usize; 5] = [0, 1, 2, 3, 4];

/// The master area's shares Settings offers, in percent: the keys' step of 5
/// within the share a layout keeps (`nova_core::Params::RATIO`, 10–90 %),
/// less the ends, where the stack is a sliver.
pub const TILE_RATIOS: [u8; 13] = [20, 25, 30, 35, 40, 45, 50, 55, 60, 65, 70, 75, 80];

/// What its controls do.
#[derive(Debug, Clone, Copy, PartialEq, Eq, Serialize, Deserialize)]
pub enum DockAction {
    /// When the dock shows: index into its modes.
    Dock(usize),
    /// How full the top bar is: index into its modes.
    Bar(usize),
    /// Desktop `.0` (from 0) tiles with layout `.1` (into [`DockModel::layouts`]).
    Layout(usize, usize),
    /// Desktop `.0` gives its master area `.1` windows.
    Masters(usize, usize),
    /// Desktop `.0` gives its master area `.1` percent of the screen (10–90).
    Ratio(usize, u8),
    /// Opens a menu of a desktop's row, or closes it when it is open.
    Menu(usize, TileMenu),
    CloseMenu,
}

#[cfg(test)]
mod tests {
    use super::*;

    #[test]
    fn an_old_model_reads_and_the_actions_round_trip() {
        let old: DockModel = serde_json::from_str(r#"{"dock":1,"bar":0,"music_bar":true}"#).unwrap();
        assert!(old.desks.is_empty() && old.menu.is_none() && old.desk_look == 0);
        for a in [DockAction::Layout(1, 2), DockAction::Masters(0, 3), DockAction::Ratio(2, 60), DockAction::Menu(1, TileMenu::Ratio), DockAction::CloseMenu] {
            assert_eq!(serde_json::from_str::<DockAction>(&serde_json::to_string(&a).unwrap()).unwrap(), a);
        }
        assert_eq!(serde_json::from_str::<DockAction>(r#"{"Layout":[0,1]}"#).unwrap(), DockAction::Layout(0, 1), "as agents write it");
    }

    #[test]
    fn the_ratios_stay_inside_what_a_layout_keeps() {
        assert!(TILE_RATIOS.windows(2).all(|w| w[1] == w[0] + 5));
        assert!(TILE_RATIOS[0] > 10 && TILE_RATIOS[TILE_RATIOS.len() - 1] < 90);
    }
}
