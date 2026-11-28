// SPDX-License-Identifier: FSL-1.1-ALv2
// Copyright (c) 2026 Sergey Nemesh <snemesh@gmail.com>
//! What [`Shell`] lends its parts' owners: each part of the chrome is a
//! closed type of its own module (the control centre, the dock, the
//! popovers…), so `&mut` to it keeps that module's invariants; plain values
//! (the mode, which section or list Settings show) have a getter and a setter.

use super::*;

impl Shell {
    /// The tokens as loaded, and the same in the user's look
    /// ([`Theme::styled`]): what everything is drawn with.
    pub fn base(&self) -> &Theme {
        &self.base
    }

    pub fn base_mut(&mut self) -> &mut Theme {
        &mut self.base
    }

    pub fn theme(&self) -> &Theme {
        &self.theme
    }

    pub fn theme_mut(&mut self) -> &mut Theme {
        &mut self.theme
    }

    /// The tokens file the theme was read from (`--tokens`), read again
    /// on request ([`crate::session::reload`]).
    pub fn tokens(&self) -> &std::path::PathBuf {
        &self.tokens
    }

    pub fn reloads(&self) -> &crate::session::reload::Reloads {
        &self.reloads
    }

    pub fn reloads_mut(&mut self) -> &mut crate::session::reload::Reloads {
        &mut self.reloads
    }

    /// The glass slider the pointer holds in Settings.
    pub fn sliding(&self) -> Option<nova_shell_ui::SliderKey> {
        self.sliding
    }

    pub fn sliding_mut(&mut self) -> &mut Option<nova_shell_ui::SliderKey> {
        &mut self.sliding
    }

    /// The accent on its way to a new one.
    pub fn recolor(&self) -> &nova_theme::Recolor {
        &self.recolor
    }

    pub fn recolor_mut(&mut self) -> &mut nova_theme::Recolor {
        &mut self.recolor
    }

    /// A new wallpaper dissolving in over the one before it.
    pub fn dissolve(&self) -> &crate::chrome::wallpaper::Dissolve {
        &self.dissolve
    }

    pub fn dissolve_mut(&mut self) -> &mut crate::chrome::wallpaper::Dissolve {
        &mut self.dissolve
    }

    pub fn mode(&self) -> Mode {
        self.mode
    }

    pub fn set_mode(&mut self, value: Mode) {
        self.mode = value;
    }

    /// The shell scene last drawn on each output (in its coordinates),
    /// used for hit testing.
    pub fn scenes(&self) -> &[(OutputId, Scene)] {
        &self.scenes
    }

    pub fn scenes_mut(&mut self) -> &mut Vec<(OutputId, Scene)> {
        &mut self.scenes
    }

    /// The output the panels are drawn on: the active one when the first
    /// of them opened. They stay there while the pointer goes elsewhere.
    pub fn panel_output(&self) -> Option<OutputId> {
        self.panel_output
    }

    pub fn set_panel_output(&mut self, value: Option<OutputId>) {
        self.panel_output = value;
    }

    /// The Settings section last asked for: where the dock's gear opens them.
    pub fn settings_section(&self) -> usize {
        self.settings_section
    }

    pub fn set_settings_section(&mut self, value: usize) {
        self.settings_section = value;
    }

    /// The model or effort menu open over a role in Settings → Помощник.
    pub fn role_menu(&self) -> Option<(usize, nova_shell_ui::RolePick)> {
        self.role_menu
    }

    pub fn set_role_menu(&mut self, value: Option<(usize, nova_shell_ui::RolePick)>) {
        self.role_menu = value;
    }

    pub fn role_menu_mut(&mut self) -> &mut Option<(usize, nova_shell_ui::RolePick)> {
        &mut self.role_menu
    }

    /// The menu open over a desktop's row in Settings → Стол и Док.
    pub fn tile_menu(&self) -> Option<(usize, nova_settings::TileMenu)> {
        self.tile_menu
    }

    pub fn set_tile_menu(&mut self, value: Option<(usize, nova_settings::TileMenu)>) {
        self.tile_menu = value;
    }

    /// Settings → Wi‑Fi's list shown (`nova_shell_ui::WIFI_LISTS`).
    pub fn wifi_list(&self) -> usize {
        self.wifi_list
    }

    pub fn set_wifi_list(&mut self, value: usize) {
        self.wifi_list = value;
    }

    /// Settings → Bluetooth's own state ([`crate::settings_page::bluetooth`]).
    pub fn bluetooth(&self) -> &crate::settings_page::bluetooth::BluetoothState {
        &self.bluetooth
    }

    pub fn bluetooth_mut(&mut self) -> &mut crate::settings_page::bluetooth::BluetoothState {
        &mut self.bluetooth
    }

    /// Settings → Помощник's «Полный доступ к системе».
    pub fn full_access(&self) -> &crate::agent::full_access::FullAccess {
        &self.full_access
    }

    pub fn full_access_mut(&mut self) -> &mut crate::agent::full_access::FullAccess {
        &mut self.full_access
    }

    /// Fonts offered by Settings → Терминал, looked up when first shown.
    pub fn term_fonts(&self) -> &crate::programs::term_look::Fonts {
        &self.term_fonts
    }

    pub fn term_fonts_mut(&mut self) -> &mut crate::programs::term_look::Fonts {
        &mut self.term_fonts
    }

    /// The power menu of the top bar, when open.
    pub fn power(&self) -> &Option<PowerMenu> {
        &self.power
    }

    pub fn power_mut(&mut self) -> &mut Option<PowerMenu> {
        &mut self.power
    }

    /// The window menu under the app's name in the top bar, when open.
    pub fn window_menu(&self) -> &Option<crate::top_bar::window_menu::WindowMenu> {
        &self.window_menu
    }

    pub fn window_menu_mut(&mut self) -> &mut Option<crate::top_bar::window_menu::WindowMenu> {
        &mut self.window_menu
    }

    /// The control centre, when open.
    pub fn control(&self) -> &Option<crate::chrome::control::Control> {
        &self.control
    }

    pub fn control_mut(&mut self) -> &mut Option<crate::chrome::control::Control> {
        &mut self.control
    }

    /// The command bar, open or not.
    pub fn command(&self) -> &crate::chrome::command_bar::CommandBar {
        &self.command
    }

    pub fn command_mut(&mut self) -> &mut crate::chrome::command_bar::CommandBar {
        &mut self.command
    }

    /// A popover under the top bar's left pill, when open.
    pub fn pop(&self) -> Option<crate::top_bar::pop::Pop> {
        self.pop
    }

    pub fn pop_mut(&mut self) -> &mut Option<crate::top_bar::pop::Pop> {
        &mut self.pop
    }

    /// The "Программы" window is open; `apps` is what it lists, read anew on
    /// every opening ([`crate::programs::scan`]), and `launcher` the same for drawing.
    pub fn apps(&self) -> &[AppEntry] {
        &self.apps
    }

    pub fn apps_mut(&mut self) -> &mut Vec<AppEntry> {
        &mut self.apps
    }

    pub fn launcher(&self) -> &[LauncherApp] {
        &self.launcher
    }

    pub fn launcher_mut(&mut self) -> &mut Vec<LauncherApp> {
        &mut self.launcher
    }

    pub fn scan(&self) -> &crate::programs::scan::AppScan {
        &self.scan
    }

    pub fn scan_mut(&mut self) -> &mut crate::programs::scan::AppScan {
        &mut self.scan
    }

    /// Its icons' menu, the user's rules of what it hides, a removal.
    pub fn manage(&self) -> &crate::programs::manage::Manage {
        &self.manage
    }

    pub fn manage_mut(&mut self) -> &mut crate::programs::manage::Manage {
        &mut self.manage
    }

    /// Badge of the active keyboard layout ("RU", "EN").
    pub fn layout_label(&self) -> &str {
        &self.layout_label
    }

    pub fn layout_label_mut(&mut self) -> &mut String {
        &mut self.layout_label
    }

    /// Minute of the day the top bar's clock shows.
    pub fn clock_minute(&self) -> u32 {
        self.clock_minute
    }

    pub fn set_clock_minute(&mut self, value: u32) {
        self.clock_minute = value;
    }

    /// The wallpaper's twinkle and drift.
    pub fn ambient(&self) -> &crate::chrome::ambient::Ambient {
        &self.ambient
    }

    pub fn ambient_mut(&mut self) -> &mut crate::chrome::ambient::Ambient {
        &mut self.ambient
    }

    /// Dock apps started that have no window yet (their icons bounce).
    pub fn starting(&self) -> &[crate::programs::launch::Starting] {
        &self.starting
    }

    pub fn starting_mut(&mut self) -> &mut Vec<crate::programs::launch::Starting> {
        &mut self.starting
    }

    /// Installed programs started with no window yet: the launch card.
    pub fn launches(&self) -> &crate::programs::launch::card::Launches {
        &self.launches
    }

    pub fn launches_mut(&mut self) -> &mut crate::programs::launch::card::Launches {
        &mut self.launches
    }

    /// Names and icons of the running apps the dock has no icon of its own for.
    pub fn looks(&self) -> &crate::programs::names::AppLooks {
        &self.looks
    }

    pub fn looks_mut(&mut self) -> &mut crate::programs::names::AppLooks {
        &mut self.looks
    }

    /// A message over the dock, while it shows.
    pub fn toast(&self) -> &Option<crate::chrome::toast::Toast> {
        &self.toast
    }

    pub fn toast_mut(&mut self) -> &mut Option<crate::chrome::toast::Toast> {
        &mut self.toast
    }

    /// The glass indicator of a volume, brightness or media key ([`crate::chrome::hud`]).
    pub fn hud(&self) -> &Option<crate::chrome::hud::Hud> {
        &self.hud
    }

    pub fn hud_mut(&mut self) -> &mut Option<crate::chrome::hud::Hud> {
        &mut self.hud
    }

    /// The dock and the top bar on their way out of sight or back.
    pub fn dock_bar(&self) -> &crate::chrome::dock_bar::DockBar {
        &self.dock_bar
    }

    pub fn dock_bar_mut(&mut self) -> &mut crate::chrome::dock_bar::DockBar {
        &mut self.dock_bar
    }

    /// The sessions of `nova-agentd`, for the top bar.
    pub fn agents(&self) -> &crate::agent::service::Agents {
        &self.agents
    }

    pub fn agents_mut(&mut self) -> &mut crate::agent::service::Agents {
        &mut self.agents
    }

    /// Windows flying into the dock as they are minimized, or back out.
    pub fn flights(&self) -> &crate::windows::minimize::Flights {
        &self.flights
    }

    pub fn flights_mut(&mut self) -> &mut crate::windows::minimize::Flights {
        &mut self.flights
    }

    /// Segment plates sliding to a new choice ([`crate::chrome::segments`]).
    pub fn segments(&self) -> &crate::chrome::segments::Segments {
        &self.segments
    }

    pub fn segments_mut(&mut self) -> &mut crate::chrome::segments::Segments {
        &mut self.segments
    }
}

