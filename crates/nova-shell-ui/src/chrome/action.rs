// SPDX-License-Identifier: FSL-1.1-ALv2
// Copyright (c) 2026 Sergey Nemesh <snemesh@gmail.com>
//! What a click on the shell does: [`Action`] and the keys it names
//! (switches, sliders, the power menu, a window's edges).

use super::*;
pub use nova_settings::{SettingKey, SliderKey};

/// Ways to leave the desktop, offered by the power menu of the top bar.
#[derive(Debug, Clone, Copy, PartialEq, Eq)]
pub enum PowerAction {
    /// Start NovaOS again (`nova-session` relaunches the compositor).
    RestartShell,
    /// Start it again by itself once no agent works.
    RestartWhenIdle,
    /// Quit to Ubuntu's text console.
    ExitToConsole,
    Reboot,
    PowerOff,
}

#[derive(Debug, Clone, Copy, PartialEq, Eq)]
pub enum Edge {
    Top,
    Bottom,
    Left,
    Right,
    TopLeft,
    TopRight,
    BottomLeft,
    BottomRight,
}

/// What a click does.
#[derive(Debug, Clone, PartialEq)]
pub enum Action {
    Close(WindowId),
    ToggleMaximize(WindowId),
    /// The window's «—»: off into the dock.
    Minimize(WindowId),
    /// Press on the title bar: focus and start moving.
    Grab(WindowId),
    /// Press on a tab in a title bar: show that tab's window, and drag the
    /// tab along the bar or out of it into a window of its own.
    Tab(WindowId),
    /// The × of a tab: close that tab's window.
    CloseTab(WindowId),
    /// The «+» after a window's tabs: a new tab in it.
    NewTab(WindowId),
    /// A chevron at an end of a window's tabs, where more are hidden: show
    /// that hidden tab (`true`: the one past the right end).
    ShowTab(WindowId, bool),
    Resize(WindowId, Edge),
    SwitchWorkspace(usize),
    /// The gamepad after the desktops: go to the game session's console.
    ShowGame,
    Launch(&'static str),
    /// Start Files (`nova-files`), or bring its window forward.
    OpenFiles,
    /// Start the editor (`nova-editor`), or bring its window forward.
    OpenEditor,
    /// «Мониторинг» (`nova-monitor`): its window and its desktop, started
    /// on a desktop of its own if it is not running.
    OpenMonitor,
    /// Open the System Brain chat window (or bring it forward).
    OpenBrain,
    /// The "Программы" window with every installed app.
    OpenApps,
    CloseApps,
    /// Start the app at this index of [`LauncherView::apps`].
    LaunchApp(usize),
    /// The menu of an app's icon, a removal's confirmation.
    Apps(AppsAction),
    /// NovaOS's lock or login screen ([`LockAction`]).
    Lock(LockAction),
    /// The power menu's «Заблокировать экран»: NovaOS's own lock screen.
    LockScreen,
    /// Dock item without a backing app yet: the shell says so.
    Unavailable(&'static str),
    /// The top bar's «dev» badge: what a build from the working folder means.
    DevBuild,
    /// The top bar's recording pill: stop the screen recording.
    StopRecording,
    /// A dock icon of a running app the dock has no place for: its window
    /// comes forward, on whatever desktop it is.
    FocusApp(String),
    NextLayout,
    /// Settings: the window, its sidebar and each section's controls.
    Settings(SettingsAction),
    /// The Settings app's own navigation: back, forward, the search.
    SettingsNav(settings::NavAction),
    /// A switch of Settings, by what it sets in `settings.json`.
    Toggle(SettingKey),
    /// A press on a slider whose track lies at the rect: the value under
    /// the pointer, and on while the button is held.
    Slide(SliderKey, RectF),
    /// The search button of the top bar's centre pill (or Super+Space):
    /// the command bar opens, or closes when open.
    ToggleCommandBar,
    /// A click outside the command bar.
    CloseCommandBar,
    /// A row of the command bar, by its index in [`CommandBarView::rows`].
    CommandRow(usize),
    /// A button of Nova's answer in the command bar.
    Nova(NovaAction),
    /// The clock of the top bar's right pill (or Super+C): the control
    /// centre opens, or closes when open.
    ToggleControl,
    CloseControl,
    /// A change of the system from the control centre: Wi‑Fi, Bluetooth.
    System(SystemChange),
    /// A Фокус mode, or none (from its tile's disc and its sheet).
    Focus(Option<FocusMode>),
    /// A tile of the control centre opens its sheet; the sheet closes.
    OpenSheet(ControlSheet),
    CloseSheet,
    /// A Wi‑Fi network to join: at once, after its password, or through
    /// Помощник when NovaOS cannot (`nova-comp/src/wifi_join.rs`).
    JoinNetwork(String),
    /// Join a hidden network: ask for its name and password.
    JoinHidden,
    /// A round button of the control centre.
    Round(RoundButton),
    /// Wi‑Fi or the speaker of the top bar's left pill opens its popover.
    OpenPop(PopKind),
    /// A button of the System Brain service's popover.
    Agents(AgentsAction),
    /// The Помощник's banner: open its session, or put it away.
    Notice(NoticeAction),
    /// A button of the launch card over the dock.
    LaunchCard(LaunchAction),
    /// The music capsule's and its popover's buttons.
    Music(MusicAction),
    ClosePop,
    /// The power button of the top bar opens its menu.
    OpenPower,
    ClosePower,
    /// A power menu item: ask to confirm it.
    PickPower(PowerAction),
    /// Do the action [`PowerView::confirm`] waits for.
    ConfirmPower,
    /// Call off the restart that waits for the agents ([`PowerView::pending`]).
    CancelRestart,
    /// The app's name in the top bar opens the window menu.
    OpenWindowMenu,
    CloseWindowMenu,
    /// An item of the window menu: done, and the menu closes.
    WindowMenu(WindowMenuItem),
    /// A tray icon, by its `nova-trayd` id: a left click activates the
    /// program; the right button, the middle one and the wheel are told
    /// apart by the compositor.
    Tray(u64),
    /// The tray's «+3», with how many icons the bar has no room for: a
    /// click shows them in place of the ones shown.
    TrayMore(usize),
    /// A line of the open tray menu, by the program's id of it: it opens
    /// its submenu, or is clicked and the menu closes.
    TrayMenuItem(i32),
    CloseTrayMenu,
    /// A pinned window, by its place in the bar: a left click goes to it,
    /// the right button opens its menu.
    Pin(usize),
    /// The slot a window dragged up into the bar is pinned in when let go.
    PinDrop,
    /// The password dialog: give the typed password, or refuse.
    PasswordSubmit,
    PasswordCancel,
    /// Swallows a click (empty panel area).
    Noop,
    /// A line of a text field's own menu (the right button), by its place
    /// in the menu; past its lines: a click off the menu, which closes it.
    FieldMenu(usize),
    /// A window's own area: shell hits under it are covered, and the press
    /// goes to the client ([`Scene::hit_test`] reports nothing).
    Client(WindowId),
    /// The place of a [`LayerSlot`] in the stack, over the whole output: the
    /// compositor looks for a layer surface under the pointer here.
    /// [`Scene::hit_test`] looks through it. [`LayerSlot::Below`] has none:
    /// what lies under the windows is found after them.
    Layers(LayerSlot),
}
