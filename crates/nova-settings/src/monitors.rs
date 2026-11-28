// SPDX-License-Identifier: FSL-1.1-ALv2
// Copyright (c) 2026 Sergey Nemesh <snemesh@gmail.com>
//! Settings → Мониторы: the monitors as pictures, the one shown, its modes
//! on trial, variable refresh, and the brightness and night mode of the
//! control centre.

use serde::{Deserialize, Serialize};

/// What Мониторы shows; no monitor when this backend cannot change them.
#[derive(Debug, Clone, PartialEq, Default, Serialize, Deserialize)]
pub struct MonitorsModel {
    pub displays: Option<DisplaysModel>,
    /// The brightness as the control centre has it, percent; `None` before
    /// it is known.
    #[serde(default)]
    pub brightness: Option<u8>,
    /// Monitors answer DDC/CI and change their own backlight; `false`:
    /// NovaOS dims the picture itself.
    #[serde(default)]
    pub brightness_ddc: bool,
    /// The night mode's warm colours are on.
    #[serde(default)]
    pub night: bool,
}

/// A monitor as the picture at the top of the page shows it.
#[derive(Debug, Clone, PartialEq, Default, Serialize, Deserialize)]
#[serde(default)]
pub struct Screen {
    pub name: String,
    /// What it is under its name: `32″ · HDMI · основной`.
    pub facts: String,
    /// The pixels of the mode it runs: the picture's shape; `(0, 0)` unknown.
    pub pixels: (u32, u32),
    /// Its size in the EDID, centimetres: pictures of two monitors are as
    /// big as each other's panel; `(0, 0)` unknown.
    pub cm: (u32, u32),
}

/// One monitor, what it can run and what it runs.
#[derive(Debug, Clone, PartialEq, Default, Serialize, Deserialize)]
pub struct DisplaysModel {
    /// The monitors to choose from (empty with one), and the one shown.
    pub monitors: Vec<String>,
    pub monitor: usize,
    pub title: String,
    pub subtitle: String,
    /// Sizes as `3840×2160`, refresh rates in Hz, scales in percent.
    pub sizes: Vec<String>,
    pub size: usize,
    pub refreshes: Vec<String>,
    pub refresh: usize,
    /// Under the refresh rate when the mode goes out with less colour; empty otherwise.
    #[serde(default)]
    pub hz_note: String,
    pub scales: Vec<String>,
    pub scale: usize,
    /// `None`: the monitor has no variable refresh; `Some(true)`: on, for
    /// fullscreen windows at least.
    pub vrr: Option<bool>,
    pub vrr_note: String,
    /// Variable refresh on the desktop too, not only for fullscreen
    /// windows; `None` while it is off.
    #[serde(default)]
    pub vrr_always: Option<bool>,
    /// Under each size (at the refresh a click picks) and each refresh:
    /// `цвет 4:2:0`, `полный цвет`, or empty when not known.
    #[serde(default)]
    pub size_colors: Vec<String>,
    #[serde(default)]
    pub refresh_colors: Vec<String>,
    /// Seconds left to keep a new mode.
    pub trial: Option<u32>,
    /// While on trial: the mode before is on screen (flipped back to
    /// compare), and how the other mode of the two is named.
    #[serde(default)]
    pub trial_before: bool,
    #[serde(default)]
    pub trial_other: String,
    /// Every monitor as a picture, the one shown is [`Self::monitor`].
    #[serde(default)]
    pub screens: Vec<Screen>,
    /// The wallpaper the pictures show, by index into the theme's.
    #[serde(default)]
    pub wallpaper: usize,
    /// The monitor's own size among [`Self::sizes`], when it is one.
    #[serde(default)]
    pub size_native: Option<usize>,
    /// The scale NovaOS picks for this monitor by itself, among [`Self::scales`].
    #[serde(default)]
    pub scale_auto: Option<usize>,
    /// What the desktop is as wide and high at each scale: `2560 × 1440`.
    #[serde(default)]
    pub looks_like: Vec<String>,
    /// The menu of sizes or refresh rates that is open.
    #[serde(default)]
    pub menu: Option<MonitorMenu>,
}

/// The page's two menus.
#[derive(Debug, Clone, Copy, PartialEq, Eq, Serialize, Deserialize)]
pub enum MonitorMenu {
    Size,
    Refresh,
}

/// What its controls do.
#[derive(Debug, Clone, Copy, PartialEq, Eq, Serialize, Deserialize)]
pub enum MonitorAction {
    /// The monitor shown, by index into [`DisplaysModel::monitors`].
    Monitor(usize),
    /// Its size, refresh rate and scale, by index into [`DisplaysModel`]'s lists.
    Resolution(usize),
    Refresh(usize),
    Scale(usize),
    /// Keep the mode on screen, flip to the other of the two, or go back
    /// to the one before the trial.
    Keep,
    Flip,
    Revert,
    /// Open the menu, or close it when it is open.
    Menu(MonitorMenu),
    CloseMenu,
    /// The night mode on or off, as the control centre's button.
    Night(bool),
}

#[cfg(test)]
mod tests {
    use super::*;

    #[test]
    fn an_old_model_still_reads_and_new_actions_go_by_name() {
        let old = r#"{"displays":{"monitors":[],"monitor":0,"title":"G8","subtitle":"","sizes":["3840×2160"],"size":0,"refreshes":["60"],"refresh":0,
            "scales":["100"],"scale":0,"vrr":null,"vrr_note":"","trial":null}}"#;
        let m: MonitorsModel = serde_json::from_str(old).unwrap();
        let d = m.displays.unwrap();
        assert!(d.screens.is_empty() && d.menu.is_none() && d.size_native.is_none() && m.brightness.is_none() && !m.night);
        let a: MonitorAction = serde_json::from_str(r#"{"Menu":"Refresh"}"#).unwrap();
        assert_eq!(a, MonitorAction::Menu(MonitorMenu::Refresh));
        assert_eq!(serde_json::to_string(&MonitorAction::Night(true)).unwrap(), r#"{"Night":true}"#);
    }
}
