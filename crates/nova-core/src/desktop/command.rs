// SPDX-License-Identifier: FSL-1.1-ALv2
// Copyright (c) 2026 Sergey Nemesh <snemesh@gmail.com>
//! What the adapters ask of the domain ([`Command`]) and what it tells
//! them to do and draw back ([`Effect`], [`Placement`]).

use super::{OutputId, WindowId};
use crate::layout::Adjust;
use crate::Rect;

#[cfg(doc)]
use super::Window;

/// Something the user or a client asked for.
#[derive(Debug, Clone, PartialEq)]
pub enum Command {
    /// Raise and focus a window on a workspace its output shows; its
    /// output becomes the active one.
    Focus(WindowId),
    /// User clicked the close button; the client decides when to go away.
    Close(WindowId),
    /// Off the screen into the dock; [`Command::Focus`] brings it back.
    Minimize(WindowId),
    ToggleMaximize(WindowId),
    /// Enter or leave fullscreen; leaving restores the previous state.
    ToggleFullscreen(WindowId),
    /// Whether NovaOS draws the window's frame ([`Window::decorated`]).
    SetDecorated { id: WindowId, decorated: bool },
    /// Interactive move by a delta in logical pixels. A window whose middle
    /// is moved onto another output goes to that output.
    MoveBy { id: WindowId, dx: f32, dy: f32 },
    /// Interactive resize to a new frame.
    ResizeTo { id: WindowId, frame: Rect },
    /// The frame the window has while it floats, put back as it was (the
    /// layout snapshot after a restart): made to fit its output's work
    /// area, no larger than it and inside it. Its state and a tiled
    /// workspace stay as they are: a tile, a maximized or fullscreen
    /// window floats at this frame once it floats again.
    PlaceFloating { id: WindowId, frame: Rect },
    SetTitle { id: WindowId, title: String },
    /// The client named its application (xdg app id).
    SetAppId { id: WindowId, app_id: String },
    /// Tile the workspace the active output shows, or float it again.
    ToggleTiling,
    /// The workspace the active output shows takes the layout named so
    /// ([`crate::layout::LAYOUTS`]) and is tiled; an unknown name does nothing.
    SetLayout(String),
    /// The next layout of [`crate::layout::LAYOUTS`] on the workspace the
    /// active output shows; a floating one is tiled with the layout it has.
    CycleLayout,
    /// Change the numbers the layout of the shown workspace reads (its
    /// masters, its master's share); one it does not read is refused.
    AdjustLayout(Adjust),
    /// The window's tile goes into the master area (the first tile); the
    /// master swaps with the next one.
    SwapMaster(WindowId),
    /// The user drags a tile's edge to `frame`: the layout moves the border
    /// that follows it, and a layout without one floats the workspace as
    /// [`Command::ResizeTo`] does.
    ResizeTile { id: WindowId, frame: Rect },
    /// The smallest frame the client can be drawn in, NovaOS's frame
    /// included: its tile grows to it where the neighbours have room.
    SetMinSize { id: WindowId, size: (f32, f32) },
    /// Show another workspace on the active output.
    SwitchWorkspace(usize),
    /// At least this many of the user's desktops, desktops of their own
    /// not counted: missing ones are added before those, none shown
    /// ([`super::Desktop::user_workspace`] finds one by its number).
    EnsureWorkspaces(usize),
    /// Another workspace of the window's own output.
    MoveToWorkspace { id: WindowId, workspace: usize },
    FocusNext,
    /// The room an output leaves for windows (its bars and other programs'
    /// panels took the rest).
    SetWorkArea { output: OutputId, area: Rect },
    /// The output moved or changed size; fullscreen windows follow it.
    SetScreen { output: OutputId, screen: Rect },
    /// The client committed content of a different size than configured
    /// (e.g. a terminal snapping to its cell grid). Floating frames follow it.
    ContentResized { id: WindowId, frame: (f32, f32) },
    /// Work on another output: the pointer went there. The keyboard goes
    /// to the window focused on it.
    FocusOutput(OutputId),
    /// A window onto the workspace another output shows, at the same place
    /// in its work area as far as it fits.
    MoveToOutput { id: WindowId, output: OutputId },
    /// The client asked for a place and size of its own (an X11 configure
    /// request). A window floating on its own gets it, within the same rules
    /// as a move or resize by the user; a tiled, maximized or fullscreen one
    /// keeps the frame the layout gave it and is told so again.
    RequestFrame { id: WindowId, frame: Rect },
    /// The client made the window a dialog of another one, or a window of
    /// its own again (`None`).
    SetParent { id: WindowId, parent: Option<WindowId> },
    /// Whether a dialog keeps the keyboard from its parent (xdg-dialog's
    /// modal hint). Dialogs of clients that never say are modal.
    SetModal { id: WindowId, modal: bool },
    /// Window `id` becomes a tab of `into`'s window: shown in its frame,
    /// focused, the tab shown before behind it (⌘T, a window dropped on a
    /// tab bar). A tab of another window leaves that one first.
    JoinTabs { id: WindowId, into: WindowId },
    /// Window `id` becomes the last tab of `into`'s window behind the tab
    /// shown, which stays shown and focused: a new terminal asked for by
    /// ⌘T, shown once it has drawn ([`Command::SelectTab`]), so the frame
    /// never shows a window with nothing in it yet.
    JoinTabsBehind { id: WindowId, into: WindowId },
    /// Show tab `id` in its window's frame, raised and focused.
    SelectTab(WindowId),
    /// Tab `id` leaves its window and floats as a window of its own at
    /// `frame`, or a step beside it (`None`), on top and focused.
    DetachTab { id: WindowId, frame: Option<Rect> },
    /// Tab `id` to place `index` among its window's tabs.
    MoveTab { id: WindowId, index: usize },
    /// Window `id` gets a desktop of its own after the others, shown, and
    /// covers it below the top bar; the desktop goes once nothing is on it.
    OwnDesk(WindowId),
}

/// What the adapter must do after a state change.
#[derive(Debug, Clone, PartialEq)]
pub enum Effect {
    /// Tell the client its new frame size.
    Configure { id: WindowId, size: (f32, f32) },
    /// Ask the client to close (xdg_toplevel.close).
    RequestClose(WindowId),
    FocusChanged(Option<WindowId>),
    WorkspaceChanged(usize),
    /// Each output has this many workspaces now: a desktop of its own was
    /// added or one went ([`Command::OwnDesk`]).
    DesksChanged(usize),
    /// A workspace was given another layout or other numbers for it
    /// ([`super::Output::tiling`]): settings keep it.
    TilingChanged { output: OutputId, workspace: usize },
    /// The window was minimized from where `from` drew it (the adapter
    /// flies it into the dock).
    Minimized { id: WindowId, from: Placement },
    /// A minimized window is shown again, where the placements say.
    Restored(WindowId),
    /// The window does not fit a tile at its minimum: it floats over the
    /// tiles at its minimum until there is room (the adapter says so).
    WentAside(WindowId),
    /// Scene changed; schedule a frame.
    Redraw,
}

/// Where a window should be drawn this frame, bottom to top.
#[derive(Debug, Clone, Copy, PartialEq)]
pub struct Placement {
    pub id: WindowId,
    pub frame: Rect,
    pub focused: bool,
    pub maximized: bool,
    pub fullscreen: bool,
    /// NovaOS draws the title bar and frame ([`Window::framed`]): the
    /// client's content starts below the title bar.
    pub framed: bool,
    /// A dialog of this window: drawn right over it.
    pub parent: Option<WindowId>,
}
