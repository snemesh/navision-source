// SPDX-License-Identifier: FSL-1.1-ALv2
// Copyright (c) 2026 Sergey Nemesh <snemesh@gmail.com>
//! What the parts on the one path read of the compositor: a narrow port
//! (the compositor's state answers it in `adapter/gather.rs`), so that each part
//! here is a pure turn of the shell's own views into its wire model, and
//! a test can hand it views of its own.

use nova_anim::RectF;
use nova_core::OutputId;
use nova_paint::Bitmap;
use nova_remote_protocol::scene::local::windows::{RestWindow, WinStart};
use nova_shell_live::Toast;
use nova_shell_ui::{
    AgentsPop, AgentsView, AppLook, Away, CommandBarView, ControlRing, FocusMode, GameView, MusicView, PinDrop, PinView, PopKind, PowerView,
    SheetView, SliderKey, TrayIcon, TrayMenuView, WinInfo, WindowMenuView,
};
use nova_system::SystemState;

pub(in crate::backend::remote) use super::lock::LockNow;
pub(in crate::backend::remote) use super::orb::OrbNow;
pub(in crate::backend::remote) use super::shot::ShotNow;
use std::borrow::Cow;

pub(in crate::backend::remote) trait Shell {
    /// `output`'s screen and the part of it the shell is laid out in, in
    /// the layout's points.
    fn place(&self, output: OutputId) -> (RectF, RectF);
    /// The toast showing, if any.
    fn toast(&self) -> Option<&Toast>;
    /// What `output`'s top bar shows, as the shell is given it.
    fn bar(&self, output: OutputId) -> BarNow<'_>;
    /// What the menus and popovers open on `output` show, as the shell is given it.
    fn menus(&self, output: OutputId) -> MenusNow<'_>;
    /// Which run of the agents' ring this is and how long it has turned,
    /// for a client that turns it itself (`Draws::spin`); none while it
    /// rests, with less motion, or for another. The bar's and the
    /// popover's ring, read once (T28d).
    fn spinning(&self) -> Option<(u32, std::time::Duration)>;
    /// The control centre open on `output`; none closed or on another screen.
    fn control(&self, output: OutputId) -> Option<ControlNow<'_>>;
    /// The command bar on `output`.
    fn command(&self, output: OutputId) -> CommandNow<'_>;
    /// The indicator of a key over `output`, while it shows.
    fn hud(&self, output: OutputId) -> Option<HudNow>;
    /// The windows `output` draws, at rest, and the motions started
    /// lately; `None` while it draws them in a way the client does not
    /// (its desktops slide).
    fn windows(&self, output: OutputId) -> Option<WindowsNow>;
    /// The Помощник's banner over `output`, while it shows.
    fn notice(&self, output: OutputId) -> Option<NoticeNow>;
    /// Calls `with` with the screenshot overlay of `output`, while
    /// anything of it shows there.
    fn shot(&self, output: OutputId, with: &mut dyn FnMut(&ShotNow<'_>));
    /// The Wi‑Fi password window, while it is up.
    fn password(&self) -> Option<PasswordNow<'_>>;
    /// Calls `with` with NovaOS's own lock screen on `output`, while it shows.
    fn lock(&self, output: OutputId, with: &mut dyn FnMut(&LockNow<'_>));
    /// The dictation orb as it moves, for `output` (the shell lays it out
    /// where the user works: a scene without it gathers nothing).
    fn orb(&self, output: OutputId) -> OrbNow<'_>;
}

/// The Wi‑Fi password window as the shell is given it, and the button a
/// key holds down in it with when the key went down.
pub(in crate::backend::remote) struct PasswordNow<'a> {
    pub view: nova_shell_ui::PasswordView<'a>,
    pub key: Option<(nova_shell_ui::Action, std::time::Instant)>,
}


/// The Помощник's banner as the shell is given it, and when it came.
pub(in crate::backend::remote) struct NoticeNow {
    pub head: nova_shell_ui::NoticeHead,
    pub title: String,
    pub task: bool,
    pub text: String,
    pub more: usize,
    /// When it came: news joining it keeps the moment.
    pub came: std::time::Instant,
    /// It stands at the very top ([`nova_shell_ui::hud_top`]).
    pub top: bool,
}

/// The windows of a screen at rest, in its coordinates, and the motions
/// that started lately.
pub(in crate::backend::remote) struct WindowsNow {
    pub windows: Vec<RestWindow>,
    pub starts: Vec<(u64, WinStart)>,
    /// An agent works: the light runs round the windows that wear it.
    pub spark: bool,
    pub desks: nova_remote_protocol::scene::local::windows::Desks,
}

/// The open control centre, as `render::scene_elements` hands it to the
/// shell, with where it grows from and stands.
pub(in crate::backend::remote) struct ControlNow<'a> {
    pub system: std::borrow::Cow<'a, SystemState>,
    pub focus: Option<FocusMode>,
    pub night: bool,
    pub autonomy: usize,
    pub screens: usize,
    pub ring: Option<ControlRing>,
    pub sliding: Option<SliderKey>,
    pub sheet: Option<SheetView>,
    pub game: GameView,
    /// The top bar's right pill as last drawn, and the panel's place.
    pub pill: RectF,
    pub panel: RectF,
    /// «Меньше движения» is off.
    pub motion: bool,
}

/// The command bar: open (on this screen) with what it shows, or how the
/// last one ended.
pub(in crate::backend::remote) struct CommandNow<'a> {
    /// What it shows and the key of each row.
    pub open: Option<(CommandBarView<'a>, Vec<u64>)>,
    /// The top bar's centre pill as last drawn.
    pub pill: RectF,
    pub motion: bool,
    /// The last bar ended with a row run, not back into the pill.
    pub launched: bool,
}

/// The indicator of a key as the shell is given it, and what moves it.
pub(in crate::backend::remote) struct HudNow {
    pub look: crate::chrome::hud::Look,
    /// What the key changed, named (two kinds are the same when their names are).
    pub kind: String,
    /// When the last key came.
    pub touched: std::time::Instant,
    /// It stands at the very top ([`nova_shell_ui::hud_top`]).
    pub top: bool,
}

/// The top bar's views, as `render::scene_elements` hands them to the shell.
pub(in crate::backend::remote) struct BarNow<'a> {
    pub windows: Vec<WinInfo>,
    pub workspaces: usize,
    pub active_workspace: usize,
    pub own_desks: Vec<(usize, String)>,
    pub game: GameView,
    pub looks: &'a [AppLook],
    pub clock: String,
    pub date: String,
    pub layout: &'a str,
    pub agents: AgentsView,
    pub tray: Vec<TrayIcon>,
    pub pins: Vec<PinView>,
    pub pin_drop: PinDrop,
    pub music: Option<MusicView<'a>>,
    pub dev_build: bool,
    pub recording: Option<u64>,
    pub away: Away,
    pub focus: Option<FocusMode>,
}

/// The menus' views, as `render.rs` hands them to the shell; each is
/// `None` while its menu is closed.
pub(in crate::backend::remote) struct MenusNow<'a> {
    pub power: Option<PowerView<'a>>,
    pub window_menu: Option<WindowMenuView<'a>>,
    /// The screen's windows, for the window menu's head (empty while it is closed).
    pub windows: Vec<WinInfo>,
    pub workspaces: usize,
    pub active_workspace: usize,
    pub looks: &'a [AppLook],
    /// The popover under the left pill: which, and the line the arrows reached.
    pub pop: Option<(PopKind, Option<usize>)>,
    pub system: Cow<'a, nova_system::SystemState>,
    pub agents: AgentsPop<'a>,
    /// Which run of the agents' rings this is and how long they have
    /// turned, for a client that turns them itself (`Draws::spin`); none
    /// while they rest, or for another.
    pub spinning: Option<(u32, std::time::Duration)>,
    pub music: Option<MusicView<'a>>,
    /// The pointer holds the popover's volume.
    pub sliding: bool,
    /// The keyboard layout's label in the bar.
    pub layout: &'a str,
    pub tray: Option<TrayMenuView<'a>>,
}

/// The bitmap behind a picture, owned (its pixels are shared).
pub(super) fn owned(b: Option<&Bitmap>) -> Option<Bitmap> {
    b.cloned()
}
