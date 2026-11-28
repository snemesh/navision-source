// SPDX-License-Identifier: FSL-1.1-ALv2
// Copyright (c) 2026 Sergey Nemesh <snemesh@gmail.com>
//! The shell's own chrome: theme and light/dark mode, the panels that are
//! open (Settings, «Программы», the power menu), the keyboard layout badge,
//! the clock's minute and the wallpaper's ambient animation, the looks of
//! other apps and the toast of the dock, the agent indicator, the windows
//! flying to and from the dock, and the last scene drawn on each output,
//! which clicks there are hit-tested against.

use crate::{programs::apps::AppEntry, session::power::PowerMenu, settings::Settings, Options};
use nova_core::OutputId;
use nova_shell_ui::{LauncherApp, Scene};
use nova_theme::{Mode, Theme};
use std::time::Instant;

mod parts;

pub struct Shell {
    /// The tokens as loaded, and the same in the user's look
    /// ([`Theme::styled`]): what everything is drawn with.
    base: Theme,
    theme: Theme,
    /// The tokens file the theme was read from (`--tokens`), read again
    /// on request ([`crate::session::reload`]).
    tokens: std::path::PathBuf,
    reloads: crate::session::reload::Reloads,
    /// The glass slider the pointer holds in Settings.
    sliding: Option<nova_shell_ui::SliderKey>,
    /// The accent on its way to a new one.
    recolor: nova_theme::Recolor,
    /// A new wallpaper dissolving in over the one before it.
    dissolve: crate::chrome::wallpaper::Dissolve,
    mode: Mode,
    /// The shell scene last drawn on each output (in its coordinates),
    /// used for hit testing.
    scenes: Vec<(OutputId, Scene)>,
    /// The output the panels are drawn on: the active one when the first
    /// of them opened. They stay there while the pointer goes elsewhere.
    panel_output: Option<OutputId>,
    /// The Settings section last asked for: where the dock's gear opens them.
    settings_section: usize,
    /// The model or effort menu open over a role in Settings → Помощник.
    role_menu: Option<(usize, nova_shell_ui::RolePick)>,
    /// The menu open over a desktop's row in Settings → Стол и Док.
    tile_menu: Option<(usize, nova_settings::TileMenu)>,
    /// Settings → Wi‑Fi's list shown (`nova_shell_ui::WIFI_LISTS`).
    wifi_list: usize,
    /// Settings → Bluetooth's page, filter and fields' notes.
    bluetooth: crate::settings_page::bluetooth::BluetoothState,
    /// Settings → Помощник's «Полный доступ к системе».
    full_access: crate::agent::full_access::FullAccess,
    /// Fonts offered by Settings → Терминал, looked up when first shown.
    term_fonts: crate::programs::term_look::Fonts,
    /// The power menu of the top bar, when open.
    power: Option<PowerMenu>,
    /// The window menu under the app's name in the top bar, when open.
    window_menu: Option<crate::top_bar::window_menu::WindowMenu>,
    /// The control centre, when open.
    control: Option<crate::chrome::control::Control>,
    /// The command bar, open or not.
    command: crate::chrome::command_bar::CommandBar,
    /// A popover under the top bar's left pill, when open.
    pop: Option<crate::top_bar::pop::Pop>,
    /// The "Программы" window is open; `apps` is what it lists, read anew on
    /// every opening ([`crate::programs::scan`]), and `launcher` the same for drawing.
    apps: Vec<AppEntry>,
    launcher: Vec<LauncherApp>,
    scan: crate::programs::scan::AppScan,
    /// Its icons' menu, the user's rules of what it hides, a removal.
    manage: crate::programs::manage::Manage,
    /// Badge of the active keyboard layout ("RU", "EN").
    layout_label: String,
    /// Minute of the day the top bar's clock shows.
    clock_minute: u32,
    /// The wallpaper's twinkle and drift.
    ambient: crate::chrome::ambient::Ambient,
    /// Dock apps started that have no window yet (their icons bounce).
    starting: Vec<crate::programs::launch::Starting>,
    /// Installed programs started with no window yet: the launch card.
    launches: crate::programs::launch::card::Launches,
    /// Names and icons of the running apps the dock has no icon of its own for.
    looks: crate::programs::names::AppLooks,
    /// A message over the dock, while it shows.
    toast: Option<crate::chrome::toast::Toast>,
    /// The glass indicator of a volume, brightness or media key ([`crate::chrome::hud`]).
    hud: Option<crate::chrome::hud::Hud>,
    /// The dock and the top bar on their way out of sight or back.
    dock_bar: crate::chrome::dock_bar::DockBar,
    /// The sessions of `nova-agentd`, for the top bar.
    agents: crate::agent::service::Agents,
    /// Windows flying into the dock as they are minimized, or back out.
    flights: crate::windows::minimize::Flights,
    /// Segment plates sliding to a new choice ([`crate::chrome::segments`]).
    segments: crate::chrome::segments::Segments,
}

impl Shell {
    /// The chrome at start: the look, the wallpaper, the mode and the
    /// layout badge from `settings`, Settings open if `--settings` asked for it.
    pub fn new(mut theme: Theme, settings: &Settings, opts: &Options) -> Self {
        theme.choose_wallpaper(settings.wallpaper());
        Self {
            theme: theme.styled(settings.look()),
            recolor: nova_theme::Recolor::new(theme.styled(settings.look()).accent.chosen),
            dissolve: crate::chrome::wallpaper::Dissolve::default(),
            base: theme,
            tokens: opts.tokens.clone(),
            reloads: Default::default(),
            sliding: None,
            mode: if opts.dark || settings.is_dark(nova_time::local_now().hour() as u32) { Mode::Dark } else { Mode::Light },
            scenes: Vec::new(),
            panel_output: None,
            settings_section: opts.open_settings.map_or(0, |i| nova_shell_ui::SectionId::at(i).index()),
            role_menu: None,
            tile_menu: None,
            wifi_list: 0,
            bluetooth: Default::default(),
            full_access: crate::agent::full_access::FullAccess::new(),
            term_fonts: Default::default(),
            power: None,
            window_menu: None,
            pop: None,
            control: None,
            command: Default::default(),
            apps: Vec::new(),
            launcher: Vec::new(),
            scan: Default::default(),
            manage: crate::programs::manage::Manage::new(),
            layout_label: settings.layouts().first().map(|c| crate::settings::layout_names(c).1).unwrap_or_else(|| "EN".into()),
            clock_minute: crate::top_bar::clock::minute_stamp(),
            ambient: crate::chrome::ambient::Ambient::new(Instant::now()),
            starting: Vec::new(),
            launches: Default::default(),
            looks: Default::default(),
            toast: None,
            hud: None,
            dock_bar: crate::chrome::dock_bar::DockBar::new(settings.dock() != crate::chrome::dock_bar::DockMode::Always, settings.bar() == crate::chrome::dock_bar::BarMode::Min),
            flights: Default::default(),
            segments: Default::default(),
            agents: Default::default(),
        }
    }

    /// The scene last drawn on an output.
    pub fn scene(&self, output: OutputId) -> Option<&Scene> {
        self.scenes.iter().find(|(o, _)| *o == output).map(|(_, s)| s)
    }

    /// An output drew `scene`: clicks there are tested against it.
    pub fn set_scene(&mut self, output: OutputId, scene: Scene) {
        match self.scenes.iter_mut().find(|(o, _)| *o == output) {
            Some((_, s)) => *s = scene,
            None => self.scenes.push((output, scene)),
        }
    }

    /// Any of the panels is open.
    pub fn panel_open(&self) -> bool {
        self.power.is_some() || self.window_menu.is_some() || self.control.is_some() || self.command.is_open()
    }
}
