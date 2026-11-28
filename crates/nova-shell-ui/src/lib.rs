// SPDX-License-Identifier: FSL-1.1-ALv2
// Copyright (c) 2026 Sergey Nemesh <snemesh@gmail.com>
//! Shell chrome as data.
//!
//! [`build`] turns the shell state (windows, workspaces, clock…) into a list of
//! renderer-agnostic primitives plus clickable regions. The compositor maps
//! primitives to GPU elements; tests can check layout without a GPU.

mod chrome;

pub use chrome::access;
pub use chrome::launcher;
pub use chrome::shift_prim;
pub use chrome::shot;
pub use chrome::AppsWave;

// Screenshots.
pub use chrome::shot::{
    build_shot, handle_points, LoupeView, LOUPE, LOUPE_CELLS, LOUPE_RADIUS, thumb_card,
    thumb_picture, thumb_travel, CountdownView, PickerView, RecSound, ShotHit, ShotKind, ShotMode,
    ShotScene, ShotView, ThumbView, WindowPick, SHOT_TIMERS, THUMB_PICTURE_RADIUS,
};

// Building a scene and what it holds.
pub use chrome::{
    build, build_settings, build_dock, build_bar, build_windows, build_command_bar, build_control,
    build_toast, build_orb, build_hud, build_notice, build_leaving, build_menu, build_launcher,
    build_lock, build_password, Scene, Parts, Prim, Hit, Action, Measure, ShellInput, LayerSlot,
    Edge, Spark, Appear, Leaving, MenuDrawn, MenuKind, Scrolled, ScrollAsk, ScrollPart, Scrolls,
    BarLit, Pressed, pressable, highlights, lit_by_action, shadow_reach, windows_alone, FieldLaid, FieldTop,
};

// Windows, their tabs and the dock.
pub use chrome::{
    WinInfo, WindowMenuItem, WindowMenuView, TITLEBAR_H, tab_bar, tab_bar_showing, TabBar, TabDrop, TabInfo, AppLook,
    LauncherApp, dock_action, DOCK_MODES, Away, Lens as DockLens, magnify_peak,
    MAGNIFY_SIZE, PinDrop, PinView,
};

// The top bar, its tray and pop-overs.
pub use chrome::{
    BAR_MODES, controls_width, TrayIcon, TrayMenuView, TRAY_ICON, pop_items, pop_rect, PopItem,
    PopKind, PopView, AgentsView, AgentsService, AgentsAction, AgentsPop, MusicAction, MusicView,
    music_clock,
};

// The command bar.
pub use chrome::{
    cmd, command_bar_rect, command_row_rect, COMMAND_PLACEHOLDER, CommandBarView, CommandLive,
    CommandMotion, CommandPose, CommandFace, CommandRow, NovaAction, AnswerPhase, AnswerStep,
    AnswerView, AskFocus, AskOption, AskView,
};

// The control centre and the power menu.
pub use chrome::{
    control_rect, control_targets, sheet_items, sheet_rect, ControlLive, ControlMotion,
    ControlSheet, ControlLayout, ControlRing, ControlTile, ControlView, SheetView, FocusMode, Arrow,
    GameView, RoundButton, SystemChange, supply, Supply, PowerAction, PowerView,
};

// Indicators of keys and the Помощник's banners.
pub use chrome::{
    HudView, hud_top, NoticeAction, NoticeHead, NoticeView, NOTICE_W,
    LaunchAction, LaunchState, LaunchView, LAUNCH_W,
};

// Settings.
pub use chrome::{
    settings, settings_section, section_of, SettingsView, SettingsAction, SettingKey, SectionModel,
    SectionId, SECTIONS, RolePick, RoleView, FullAccess, SliderKey, VOICE_HOLD_STEPS,
    VOICE_PAUSE_STEPS, TermChoice, TerminalView, TERM_CURSORS, TERM_SIZES, TERM_SPACINGS,
    WIFI_LISTS, DictAction, DictView, speech, SpeechAction, SpeechView,
};

// «Программы».
pub use chrome::{
    AppsAction, LauncherView, launcher_rect,
};

// Text fields, password dialogs and the lock screen.
pub use chrome::{
    FieldId, FieldView, PasswordFor, PasswordView, LockAction, LockButton, LockLook, LockUser,
    LockView,
};
