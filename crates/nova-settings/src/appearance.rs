// SPDX-License-Identifier: FSL-1.1-ALv2
// Copyright (c) 2026 Sergey Nemesh <snemesh@gmail.com>
//! Settings → Внешний вид and → Обои: the theme, the accent, the glass
//! sliders' hold, other apps' look, how desktops switch; the wallpaper,
//! its drift and dust.

use crate::SliderKey;
use serde::{Deserialize, Serialize};

/// «Смена стола»: the looks of a desktop switch, by the names
/// `settings.json` keeps them as, in the order [`AppearanceAction::DeskLook`]
/// counts them (the compositor's `Look::ALL`).
pub const DESK_LOOKS: [&str; 4] = ["slide", "depth", "overview", "melt"];

/// What Внешний вид shows. The glass sliders' values are the theme's.
#[derive(Debug, Clone, PartialEq, Default, Serialize, Deserialize)]
pub struct AppearanceModel {
    /// 0 = system, 1 = light, 2 = dark.
    pub theme: usize,
    /// Index into the theme's accents.
    pub accent: usize,
    /// The slider the pointer holds: its value shows in a tip.
    pub sliding: Option<SliderKey>,
    /// Other apps (GTK) take NovaOS's look.
    pub app_look: bool,
    /// The glass as the compositor shows it now — «Прозрачность» in percent
    /// and «Размытие» in px — even while a slider is held and nothing is
    /// saved yet. None: the window's theme's.
    #[serde(default)]
    pub glass: Option<(f32, f32)>,
    /// «Смена стола»: index into its looks, «Сдвиг» first.
    #[serde(default)]
    pub desk_look: usize,
    /// «Уменьшить прозрачность»: glass drawn solid.
    #[serde(default)]
    pub solid: bool,
}

/// What its controls do.
#[derive(Debug, Clone, Copy, PartialEq, Eq, Serialize, Deserialize)]
pub enum AppearanceAction {
    /// 0 = system, 1 = light, 2 = dark.
    Theme(usize),
    /// Index into the theme's accents.
    Accent(usize),
    /// How desktops switch: index into its looks.
    DeskLook(usize),
}

/// What Обои shows.
#[derive(Debug, Clone, Copy, PartialEq, Default, Serialize, Deserialize)]
pub struct WallpaperModel {
    /// Index into the theme's wallpapers.
    pub wallpaper: usize,
    pub motion: bool,
    pub dust: bool,
    /// The logical size of the monitor the user works on: the previews
    /// take its shape. Zero: the window's own output.
    #[serde(default)]
    pub screen: (f32, f32),
}

/// What its controls do.
#[derive(Debug, Clone, Copy, PartialEq, Eq, Serialize, Deserialize)]
pub enum WallpaperAction {
    /// A wallpaper, by index into the theme's.
    Pick(usize),
}
