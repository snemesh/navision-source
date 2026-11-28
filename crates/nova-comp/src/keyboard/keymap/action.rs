// SPDX-License-Identifier: FSL-1.1-ALv2
// Copyright (c) 2026 Sergey Nemesh <snemesh@gmail.com>
//! What a configurable shortcut does ([`Action`]) and the bindings it has
//! until `settings.json` says otherwise: the PC table and the macOS one.

use super::*;
use crate::input::TilingKey;

/// What a configurable shortcut does.
#[derive(Debug, Clone, Copy, PartialEq, Eq, Hash, PartialOrd, Ord)]
pub enum Action {
    /// The command bar under the top bar's centre pill.
    CommandBar,
    /// The Помощник window.
    Assistant,
    Terminal,
    /// A new tab in the focused terminal's window (⌘T).
    NewTab,
    /// The next or the previous tab of the focused window.
    NextTab,
    PrevTab,
    Tile,
    /// The next layout of the shown desktop ([`nova_core::layout::LAYOUTS`]).
    NextTiling,
    /// The master area wider or narrower (dwm's Mod+L, Mod+H).
    GrowMaster,
    ShrinkMaster,
    /// One window more or fewer in the master area (dwm's Mod+I, Mod+D).
    MoreMasters,
    FewerMasters,
    /// The focused window's tile into the master area (dwm's zoom).
    SwapMaster,
    Desk,
    /// The desktop to the left or the right (Ctrl+Win+← as in Windows, ⌃← as on a Mac).
    DeskLeft,
    DeskRight,
    MoveToDesk,
    Maximize,
    /// Off into the dock (⌘M, Super+H).
    Minimize,
    Fullscreen,
    Close,
    FocusNext,
    ToggleTheme,
    OpenSettings,
    /// The control centre (Super+C, ⌃⌘C in macOS mode, where ⌘C copies).
    ControlCentre,
    NextLayout,
    /// The whole screen at once (⇧⌘3).
    Screenshot,
    /// Pick an area or a window (⇧⌘4).
    ScreenshotArea,
    /// The screenshot panel (⇧⌘5).
    ScreenshotPanel,
    /// The text of an area to the clipboard (⇧⌘2, as CleanShot's «Capture Text»).
    ScreenshotText,
    /// Игровой режим: Steam's console, turned on first if it is off.
    Game,
    /// NovaOS's own lock screen (⌃⌘Q, as in macOS; Super+L, as in GNOME).
    Lock,
    /// A pinned window of the top bar, by its place (Super+1…9, as the
    /// taskbar's pins in Windows).
    Pin,
}

impl Action {
    /// Also the order conflicts are settled in.
    pub const ALL: [Action; 33] = [
        Action::CommandBar,
        Action::Assistant,
        Action::Terminal,
        Action::NewTab,
        Action::NextTab,
        Action::PrevTab,
        Action::Tile,
        Action::NextTiling,
        Action::GrowMaster,
        Action::ShrinkMaster,
        Action::MoreMasters,
        Action::FewerMasters,
        Action::SwapMaster,
        Action::Desk,
        Action::DeskLeft,
        Action::DeskRight,
        Action::MoveToDesk,
        Action::Maximize,
        Action::Minimize,
        Action::Fullscreen,
        Action::Close,
        Action::FocusNext,
        Action::ToggleTheme,
        Action::OpenSettings,
        Action::ControlCentre,
        Action::NextLayout,
        Action::Screenshot,
        Action::ScreenshotArea,
        Action::ScreenshotPanel,
        Action::ScreenshotText,
        Action::Game,
        Action::Lock,
        Action::Pin,
    ];

    /// Its name in `settings.json` and on the control socket.
    pub fn name(self) -> &'static str {
        match self {
            Action::CommandBar => "command_bar",
            Action::Assistant => "assistant",
            Action::Terminal => "terminal",
            Action::NewTab => "new_tab",
            Action::NextTab => "next_tab",
            Action::PrevTab => "prev_tab",
            Action::Tile => "tile",
            Action::NextTiling => "next_tiling",
            Action::GrowMaster => "grow_master",
            Action::ShrinkMaster => "shrink_master",
            Action::MoreMasters => "more_masters",
            Action::FewerMasters => "fewer_masters",
            Action::SwapMaster => "swap_master",
            Action::Desk => "desk",
            Action::DeskLeft => "desk_left",
            Action::DeskRight => "desk_right",
            Action::MoveToDesk => "move_to_desk",
            Action::Maximize => "maximize",
            Action::Minimize => "minimize",
            Action::Fullscreen => "fullscreen",
            Action::Close => "close",
            Action::FocusNext => "focus_next",
            Action::ToggleTheme => "toggle_theme",
            Action::OpenSettings => "open_settings",
            Action::ControlCentre => "control_centre",
            Action::NextLayout => "next_layout",
            Action::Screenshot => "screenshot",
            Action::ScreenshotArea => "screenshot_area",
            Action::ScreenshotPanel => "screenshot_panel",
            Action::ScreenshotText => "screenshot_text",
            Action::Game => "game",
            Action::Lock => "lock",
            Action::Pin => "pin",
        }
    }

    pub fn from_name(name: &str) -> Option<Action> {
        Self::ALL.into_iter().find(|a| a.name() == name)
    }

    /// Fires only with exactly its modifiers: Super+Space opens the
    /// command bar, Super+Shift+Space the Помощник.
    pub(super) fn exact(self) -> bool {
        matches!(self, Action::CommandBar | Action::Assistant)
    }

    /// Takes `#`: one chord per desktop (per pin).
    pub(super) fn numbered(self) -> bool {
        matches!(self, Action::Desk | Action::MoveToDesk | Action::Pin)
    }

    /// How many digits its `#` stands for with `desks` desktops.
    pub(super) fn digits(self, desks: usize) -> usize {
        if self == Action::Pin { crate::top_bar::pins::MAX } else { desks }
    }

    pub(crate) fn shortcut(self, desk: usize) -> Shortcut {
        match self {
            Action::CommandBar => Shortcut::CommandBar,
            Action::Assistant => Shortcut::OpenBrain,
            Action::Terminal => Shortcut::Terminal,
            Action::NewTab => Shortcut::NewTab,
            Action::NextTab => Shortcut::Tab { next: true },
            Action::PrevTab => Shortcut::Tab { next: false },
            Action::Tile => Shortcut::Tile,
            Action::NextTiling => Shortcut::Tiling(TilingKey::Next),
            Action::GrowMaster => Shortcut::Tiling(TilingKey::Grow),
            Action::ShrinkMaster => Shortcut::Tiling(TilingKey::Shrink),
            Action::MoreMasters => Shortcut::Tiling(TilingKey::MoreMasters),
            Action::FewerMasters => Shortcut::Tiling(TilingKey::FewerMasters),
            Action::SwapMaster => Shortcut::Tiling(TilingKey::SwapMaster),
            Action::Desk => Shortcut::Desk(desk),
            Action::DeskLeft => Shortcut::DeskStep { right: false },
            Action::DeskRight => Shortcut::DeskStep { right: true },
            Action::MoveToDesk => Shortcut::MoveToDesk(desk),
            Action::Maximize => Shortcut::Maximize,
            Action::Minimize => Shortcut::Minimize,
            Action::Fullscreen => Shortcut::Fullscreen,
            Action::Close => Shortcut::Close,
            Action::FocusNext => Shortcut::FocusNext,
            Action::ToggleTheme => Shortcut::ToggleTheme,
            Action::OpenSettings => Shortcut::OpenSettings,
            Action::ControlCentre => Shortcut::ToggleControl,
            Action::NextLayout => Shortcut::NextLayout,
            Action::Screenshot => Shortcut::ShotScreen,
            Action::ScreenshotArea => Shortcut::ShotArea,
            Action::ScreenshotPanel => Shortcut::ShotPanel,
            Action::ScreenshotText => Shortcut::ShotText,
            Action::Game => Shortcut::Game,
            Action::Lock => Shortcut::Lock,
            Action::Pin => Shortcut::Pin(desk),
        }
    }

    /// What Settings → Сочетания calls it; `desks` is like «1–3».
    pub(super) fn label(self, desks: &str) -> String {
        match self {
            Action::CommandBar => "Командная строка".into(),
            Action::Assistant => "Помощник".into(),
            Action::Terminal => "Новый терминал".into(),
            Action::NewTab => "Новая вкладка терминала".into(),
            Action::NextTab => "Следующая вкладка".into(),
            Action::PrevTab => "Предыдущая вкладка".into(),
            Action::Tile => "Тайлинг колонками".into(),
            Action::NextTiling => "Следующая раскладка окон".into(),
            Action::GrowMaster => "Главное окно шире".into(),
            Action::ShrinkMaster => "Главное окно уже".into(),
            Action::MoreMasters => "Больше главных окон".into(),
            Action::FewerMasters => "Меньше главных окон".into(),
            Action::SwapMaster => "Окно на место главного".into(),
            Action::Desk => format!("Рабочий стол {desks}"),
            Action::DeskLeft => "Стол слева".into(),
            Action::DeskRight => "Стол справа".into(),
            Action::MoveToDesk => format!("Окно на стол {desks}"),
            Action::Maximize => "Развернуть окно".into(),
            Action::Minimize => "Свернуть окно".into(),
            Action::Fullscreen => "Во весь экран".into(),
            Action::Close => "Закрыть окно".into(),
            Action::FocusNext => "Следующее окно".into(),
            Action::ToggleTheme => "Сменить тему".into(),
            Action::OpenSettings => "Настройки".into(),
            Action::ControlCentre => "Пункт управления".into(),
            Action::NextLayout => "Сменить язык".into(),
            Action::Screenshot => "Снимок экрана".into(),
            Action::ScreenshotArea => "Снимок области или окна".into(),
            Action::ScreenshotPanel => "Панель снимков".into(),
            Action::ScreenshotText => "Текст с экрана".into(),
            Action::Game => "Игровой режим".into(),
            Action::Lock => "Заблокировать экран".into(),
            Action::Pin => format!("Закреплённое окно 1–{}", crate::top_bar::pins::MAX),
        }
    }
}

/// Fixed shortcuts: listed, never configurable.
pub(super) const QUIT: &str = "quit";
pub(super) const CONSOLE: &str = "console";
pub(super) const QUIT_LABEL: &str = "Выход из NovaOS";
pub(super) const CONSOLE_LABEL: &str = "Консоль 1–12";
/// Shortcut row whose keys come from the configured dictation key.
pub const VOX_LABEL: &str = "Голосовой ввод Vox";

/// The command bar's key: Super+Space, or Alt+Space where Super+Space
/// switches the layout; ⌥Space in macOS mode (⌘Space switches it there).
/// The Помощник takes the same with Shift.
pub(super) fn command_bar_chords(super_space_switches: bool) -> &'static [&'static str] {
    if super_space_switches { &["Alt+Space"] } else { &["Super+Space"] }
}
pub(super) fn assistant_chords(super_space_switches: bool) -> &'static [&'static str] {
    if super_space_switches { &["Alt+Shift+Space"] } else { &["Super+Shift+Space"] }
}
pub(super) const MAC_COMMAND_BAR: &[&str] = &["Alt+Space"];
pub(super) const MAC_ASSISTANT: &[&str] = &["Alt+Shift+Space"];

/// Today's bindings, PC, besides [`command_bar_chords`] and [`assistant_chords`].
pub(super) const PC_DEFAULTS: &[(Action, &[&str])] = &[
    (Action::Terminal, &["Alt+Enter"]),
    (Action::NewTab, &["Ctrl+Shift+T @terminal"]),
    (Action::NextTab, &["Ctrl+Tab @terminal"]),
    (Action::PrevTab, &["Ctrl+Shift+Tab @terminal"]),
    (Action::Tile, &["Alt+T"]),
    (Action::NextTiling, &["Alt+Shift+T"]),
    (Action::GrowMaster, &["Alt+L"]),
    (Action::ShrinkMaster, &["Alt+H"]),
    (Action::MoreMasters, &["Alt+I"]),
    (Action::FewerMasters, &["Alt+O"]),
    (Action::SwapMaster, &["Alt+Shift+Enter"]),
    (Action::Desk, &["Alt+#"]),
    (Action::DeskLeft, &["Ctrl+Super+Left"]),
    (Action::DeskRight, &["Ctrl+Super+Right"]),
    (Action::MoveToDesk, &["Alt+Shift+#"]),
    (Action::Maximize, &["Alt+M"]),
    (Action::Minimize, &["Super+H"]),
    (Action::Close, &["Alt+F4"]),
    (Action::FocusNext, &["Alt+Tab"]),
    (Action::ToggleTheme, &["Alt+D"]),
    (Action::ControlCentre, &["Super+C"]),
    (Action::Screenshot, &["Shift+Super+3", "Shift+Print"]),
    (Action::ScreenshotArea, &["Shift+Super+4"]),
    (Action::ScreenshotPanel, &["Shift+Super+5", "Print"]),
    (Action::ScreenshotText, &["Shift+Super+2"]),
    (Action::Game, &["Super+G"]),
    (Action::Lock, &["Super+L"]),
    (Action::Pin, &["Super+#"]),
];

/// macOS mode, on top of the PC table: ⌘ does what Ctrl does on Linux,
/// Ctrl+1…N switch desktops like Mission Control.
pub(super) const MAC_DEFAULTS: &[(Action, &[&str])] = &[
    (Action::Terminal, &["Cmd+N @terminal"]),
    (Action::NewTab, &["Cmd+T @terminal"]),
    (Action::NextTab, &["Cmd+Shift+] @terminal"]),
    (Action::PrevTab, &["Cmd+Shift+[ @terminal"]),
    (Action::Desk, &["Ctrl+#"]),
    (Action::DeskLeft, &["Ctrl+Left"]),
    (Action::DeskRight, &["Ctrl+Right"]),
    (Action::Minimize, &["Cmd+M"]),
    (Action::Fullscreen, &["Ctrl+Cmd+F"]),
    (Action::Close, &["Cmd+Q", "Cmd+W @terminal"]),
    (Action::FocusNext, &["Cmd+Tab"]),
    (Action::OpenSettings, &["Cmd+,"]),
    (Action::ControlCentre, &["Ctrl+Cmd+C"]),
    (Action::NextLayout, &["Cmd+Space"]),
    (Action::Screenshot, &["Cmd+Shift+3"]),
    (Action::ScreenshotArea, &["Cmd+Shift+4"]),
    (Action::ScreenshotPanel, &["Cmd+Shift+5"]),
    (Action::ScreenshotText, &["Cmd+Shift+2"]),
    (Action::Game, &["Ctrl+Cmd+G"]),
    (Action::Lock, &["Ctrl+Cmd+Q"]),
    (Action::Pin, &["Ctrl+Alt+#"]),
];
