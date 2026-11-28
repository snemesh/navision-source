// SPDX-License-Identifier: FSL-1.1-ALv2
// Copyright (c) 2026 Sergey Nemesh <snemesh@gmail.com>
//! What the compositor reports about windows, workspaces, outputs,
//! shortcuts, installed apps and the command bar's rows.

use serde::{Deserialize, Serialize};

/// An installed app, as [`crate::Request::AppList`] reports it.
#[derive(Debug, Clone, PartialEq, Serialize, Deserialize)]
pub struct AppInfo {
    /// As «Программы» names it.
    pub name: String,
    /// Its `.desktop` file's name: `steam.desktop`.
    pub file: String,
    /// «Программы» hides it.
    #[serde(default)]
    pub hidden: bool,
    /// The package that installed it; none for the user's own files.
    #[serde(default, skip_serializing_if = "Option::is_none")]
    pub package: Option<nova_system::Package>,
    /// Its icon file, when it names one that is there.
    #[serde(default, skip_serializing_if = "Option::is_none")]
    pub icon: Option<String>,
    /// Its windows' app id when the file names one (`StartupWMClass`).
    #[serde(default, skip_serializing_if = "String::is_empty")]
    pub app_id: String,
}

/// A removal under way, as «Программы» shows it.
#[derive(Debug, Clone, PartialEq, Eq, Serialize, Deserialize)]
pub struct RemovalInfo {
    /// The program's name.
    pub name: String,
    /// How far along, when its package manager tells.
    #[serde(default, skip_serializing_if = "Option::is_none")]
    pub percent: Option<u8>,
}

#[derive(Debug, Clone, PartialEq, Serialize, Deserialize)]
pub struct WindowInfo {
    pub id: u64,
    pub title: String,
    pub app_id: String,
    /// From 1.
    pub workspace: usize,
    /// For a window on another workspace: where it will be once that
    /// workspace is shown.
    pub frame: Frame,
    pub focused: bool,
    pub maximized: bool,
    /// Missing from older compositors: read as false.
    #[serde(default)]
    pub fullscreen: bool,
    /// In the dock, not drawn; missing from older compositors: read as false.
    #[serde(default)]
    pub minimized: bool,
    /// Drawn by the shell itself rather than by an app. No window is any
    /// more (Files and Помощник are apps); kept for older clients.
    pub builtin: bool,
    /// The output whose workspace holds it; missing from older compositors.
    #[serde(default)]
    pub output: String,
    /// The app's own area inside [`Self::frame`]: below NovaOS's title bar
    /// when NovaOS draws the window's frame, the whole frame otherwise
    /// (fullscreen, or an app that draws its own). Missing from older
    /// compositors.
    #[serde(default, skip_serializing_if = "Option::is_none")]
    pub content: Option<Frame>,
    /// Where the app's own surface lies: the content and around it the
    /// shadow an app that draws its frame puts into its surface (GTK 3,
    /// Chrome); without one, the content. Missing from older compositors.
    #[serde(default, skip_serializing_if = "Option::is_none")]
    pub surface: Option<Frame>,
    /// The process behind the window: the Wayland client's (from its
    /// socket's credentials) or an X11 window's `_NET_WM_PID`. Unknown, or
    /// missing from older compositors: `None`.
    #[serde(default, skip_serializing_if = "Option::is_none")]
    pub pid: Option<u32>,
    /// On a tiled desktop, it does not fit a tile at its minimum size and
    /// floats over the tiles until there is room. Missing from older
    /// compositors: read as false.
    #[serde(default)]
    pub over_tiles: bool,
    /// The windows its title bar shows as tabs, this one among them, in
    /// their order; empty for a window without tabs. Only the shown tab is
    /// on a workspace's stack. Missing from older compositors: none.
    #[serde(default, skip_serializing_if = "Vec::is_empty")]
    pub tabs: Vec<u64>,
    /// The app has committed a buffer: the window shows what it drew (from
    /// the next frame on), not only the room NovaOS keeps for it. A check
    /// looks at a window once this is true, not after a guessed time.
    /// Missing from older compositors: read as false.
    #[serde(default)]
    pub drawn: bool,
}

#[derive(Debug, Clone, PartialEq, Serialize, Deserialize)]
pub struct WorkspaceInfo {
    /// From 1.
    pub workspace: usize,
    pub active: bool,
    pub tiled: bool,
    /// The layout its tiles take (kept while it floats); missing from
    /// older compositors.
    #[serde(default)]
    pub layout: String,
    /// The windows in its layout's master area and the area's share of
    /// the screen, for layouts that have one.
    #[serde(default)]
    pub masters: usize,
    #[serde(default)]
    pub ratio: f32,
    /// Its windows, bottom to top.
    pub windows: Vec<u64>,
    /// The output it belongs to; missing from older compositors.
    #[serde(default)]
    pub output: String,
    /// Its windows that do not fit a tile at their minimum and float over
    /// the tiles ([`WindowInfo::over_tiles`]); missing from older compositors.
    #[serde(default)]
    pub over_tiles: Vec<u64>,
}

#[derive(Debug, Clone, PartialEq, Serialize, Deserialize)]
pub struct OutputInfo {
    pub name: String,
    /// Logical size: the space frames are in.
    pub width: f32,
    pub height: f32,
    pub scale: f64,
    /// Refresh rate in millihertz; 0 when unknown.
    pub refresh_mhz: i32,
    /// Where windows go: between the top bar and the dock.
    pub work_area: Frame,
    /// Its top left corner in the space all outputs share.
    #[serde(default)]
    pub x: f32,
    #[serde(default)]
    pub y: f32,
    /// The output the user works on: new windows open there.
    #[serde(default)]
    pub active: bool,
    /// The workspace it shows, from 1; 0 from older compositors.
    #[serde(default)]
    pub workspace: usize,
    /// Who the monitor is, from its EDID; empty when unknown.
    #[serde(default)]
    pub make: String,
    #[serde(default)]
    pub model: String,
    #[serde(default)]
    pub serial: String,
    /// Every mode it offers; empty from older compositors and backends
    /// that cannot change modes.
    #[serde(default)]
    pub modes: Vec<ModeInfo>,
    /// Variable refresh now: `None` when the monitor has none.
    #[serde(default)]
    pub vrr: Option<bool>,
    /// When it runs variable refresh: `never`, `fullscreen` (while a
    /// fullscreen window shows) or `always`; `None` from older compositors
    /// and monitors without it.
    #[serde(default)]
    pub vrr_policy: Option<String>,
    /// Which way its picture is turned (`normal`, `90`, `270`…); empty from
    /// older compositors.
    #[serde(default)]
    pub transform: String,
}

/// A mode a monitor offers, in physical pixels.
#[derive(Debug, Clone, PartialEq, Serialize, Deserialize)]
pub struct ModeInfo {
    pub width: u16,
    pub height: u16,
    pub refresh_mhz: u32,
    /// The monitor's own choice.
    #[serde(default)]
    pub preferred: bool,
    /// The one it runs.
    #[serde(default)]
    pub current: bool,
}

/// One shell shortcut and its chords.
#[derive(Debug, Clone, PartialEq, Serialize, Deserialize)]
pub struct ShortcutInfo {
    /// As in `settings.json`: `terminal`, `desk`… `console` and `quit` are fixed.
    pub action: String,
    /// What Settings → Сочетания calls it.
    pub label: String,
    pub table: ShortcutTable,
    /// In `settings.json` spelling; empty when unbound.
    pub chords: Vec<String>,
    /// Cannot be changed: switching consoles and leaving NovaOS.
    pub fixed: bool,
    /// Set in `settings.json` rather than a default.
    pub custom: bool,
}

#[derive(Debug, Clone, Copy, PartialEq, Eq, Serialize, Deserialize)]
#[serde(rename_all = "snake_case")]
pub enum ShortcutTable {
    /// Always in effect.
    Pc,
    /// macOS mode (Apple keyboard), looked up before the PC table.
    Mac,
}

/// A rectangle in logical pixels.
#[derive(Debug, Clone, Copy, PartialEq, Serialize, Deserialize)]
pub struct Frame {
    pub x: f32,
    pub y: f32,
    pub w: f32,
    pub h: f32,
}

/// A row of the command bar ([`crate::Message::CommandBar`]).
#[derive(Debug, Clone, PartialEq, Eq, Serialize, Deserialize)]
pub struct CommandRowInfo {
    pub title: String,
    /// «Приложение», «Окно», «Настройки», a shortcut.
    #[serde(default)]
    pub tag: String,
}

/// Nova's answer in the command bar ([`crate::Message::CommandBar`]).
#[derive(Debug, Clone, PartialEq, Eq, Serialize, Deserialize)]
pub struct CommandAnswerInfo {
    /// The reply so far.
    #[serde(default)]
    pub text: String,
    /// `asking`, `working`, `done` or `failed: why`.
    pub phase: String,
    /// What a permission she waits for would let her do.
    #[serde(default)]
    pub approval: Option<String>,
    /// Her session in `nova-agentd`, once made.
    #[serde(default)]
    pub session: Option<u64>,
}
