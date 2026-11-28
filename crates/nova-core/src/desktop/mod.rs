// SPDX-License-Identifier: FSL-1.1-ALv2
// Copyright (c) 2026 Sergey Nemesh <snemesh@gmail.com>
//! The whole window-management state — outputs, their workspaces and the
//! windows on them — and the commands that change it. The parts of the
//! rules live beside it: `focus` (keyboard and workspaces), `frames` (one
//! window's frame), `minimize` (windows off to the dock and back),
//! `monitors` (outputs coming, going and moving), `dialogs` (windows that
//! belong to another window), `tabs` (windows that share one frame, one
//! shown at a time), `own_desk` (a desktop of its own for one window),
//! `read` (the whole state for adapters that report it).

mod command;
mod dialogs;
mod focus;
mod read;
mod frames;
mod minimize;
mod minimums;
mod monitors;
mod own_desk;
mod tabs;
mod tiling;
mod user_desks;

pub use command::{Command, Effect, Placement};
pub use minimums::fit_into;
use crate::layout::{LayoutConfig, Tiling};
use crate::workspace::Workspace;
use crate::Rect;
use std::collections::BTreeMap;

#[derive(Debug, Clone, Copy, PartialEq, Eq, PartialOrd, Ord, Hash)]
#[cfg_attr(feature = "serde", derive(serde::Serialize, serde::Deserialize))]
pub struct WindowId(pub u64);

/// A monitor as the domain knows it. Ids are never reused: an output that
/// comes back gets a new one (its windows find it by name, [`Desktop::add_output`]).
#[derive(Debug, Clone, Copy, PartialEq, Eq, PartialOrd, Ord, Hash)]
pub struct OutputId(pub u64);

#[derive(Debug, Clone, Copy, PartialEq, Eq)]
pub enum WindowState {
    Floating,
    Maximized,
    /// Covers the whole output, bars included, without NovaOS chrome.
    Fullscreen,
}

#[derive(Debug, Clone, PartialEq)]
pub struct Window {
    pub id: WindowId,
    pub title: String,
    pub app_id: String,
    /// Frame geometry when floating (restored after maximize / tiling).
    pub floating: Rect,
    pub state: WindowState,
    /// State to return to when leaving fullscreen (floating or maximized).
    pub restore: WindowState,
    /// NovaOS draws the frame: title bar, plate and controls above the
    /// content. Off for clients that decorate themselves (they never bound
    /// xdg-decoration): their frame is just their content.
    pub decorated: bool,
    /// The output whose workspaces hold the window.
    pub output: OutputId,
    /// Its workspace there.
    pub workspace: usize,
    /// Where the window lived before its output went away; it goes back
    /// when an output of that name comes back.
    home: Option<Home>,
    /// The window it is a dialog of (`xdg_toplevel.set_parent`,
    /// `WM_TRANSIENT_FOR`): it stays over that window, centered on it, and
    /// goes where it goes ([`dialogs`]).
    pub parent: Option<WindowId>,
    /// A dialog that keeps the keyboard from its parent until it closes.
    pub modal: bool,
    /// How far the user moved a dialog from the middle of its parent.
    offset: (f32, f32),
    /// The smallest frame the client can be drawn in (its
    /// `xdg_toplevel.set_min_size` with NovaOS's frame): a tile is made
    /// at least this big where its neighbours have room ([`minimums`]).
    min_size: (f32, f32),
}

impl Window {
    /// NovaOS draws its frame around the content now; fullscreen windows
    /// show their content alone.
    pub fn framed(&self) -> bool {
        self.decorated && self.state != WindowState::Fullscreen
    }

    /// The smallest frame its client can be drawn in, as it last said.
    pub fn own_min(&self) -> (f32, f32) {
        self.min_size
    }
}

/// The place a window had on an output that was unplugged.
#[derive(Debug, Clone, PartialEq)]
struct Home {
    output: String,
    workspace: usize,
    /// The floating frame, from the output's top left corner.
    floating: Rect,
    /// How its workspace there was tiled, when it was.
    tiling: Option<Tiling>,
}

/// One monitor: where it is in the logical space all outputs share, the
/// room it leaves for windows, and its own workspaces — the model of
/// niri and GNOME's "workspaces on each display": switching desktops on
/// one monitor leaves the others as they are.
#[derive(Debug, Clone)]
pub struct Output {
    pub id: OutputId,
    /// The connector ("HDMI-A-1", "NOVA-HEADLESS-2"); empty for the output
    /// assumed before a backend made one.
    pub name: String,
    cfg: LayoutConfig,
    workspaces: Vec<Workspace>,
    active: usize,
}

impl Output {
    /// Its screen and work area, in the shared logical space.
    pub fn config(&self) -> &LayoutConfig {
        &self.cfg
    }

    pub fn screen(&self) -> Rect {
        self.cfg.screen
    }

    /// The workspace it shows.
    pub fn active_workspace(&self) -> usize {
        self.active
    }

    /// Windows of `workspace`, bottom to top; none past the last workspace.
    pub fn stack(&self, workspace: usize) -> &[WindowId] {
        self.workspaces.get(workspace).map_or(&[], |ws| ws.stack())
    }

    pub fn tiled_on(&self, workspace: usize) -> bool {
        self.workspaces.get(workspace).is_some_and(|ws| ws.tiled)
    }

    /// The window that has (or gets back) the keyboard on the workspace it shows.
    pub fn focus(&self) -> Option<WindowId> {
        self.workspaces[self.active].focus()
    }
}

/// A workspace: index of its output in `Desktop::outputs`, and its own.
type Slot = (usize, usize);

/// The whole window-management state.
///
/// Every output has the same number of workspaces of its own and shows
/// one of them. One output is active — the one the user works on (the
/// pointer's, or the focused window's): new windows open on it, the
/// workspace shortcuts and tiling act on it, and the keyboard belongs to
/// the window focused there. Every window lives on one workspace of one
/// output; where its frame overlaps another output it is drawn there too.
/// With one output this is the single desktop it always was.
#[derive(Debug, Clone)]
pub struct Desktop {
    windows: BTreeMap<WindowId, Window>,
    /// Never empty, in the order they came.
    outputs: Vec<Output>,
    /// Index of the active output in `outputs`.
    active: usize,
    next_id: u64,
    next_output: u64,
    /// Every dialog, bottom to top; they are not on any workspace's stack
    /// but drawn over their parents ([`dialogs`]).
    dialogs: Vec<WindowId>,
    /// The window of a family (a window and its dialogs) that had the
    /// keyboard last, when it is not the family's own window.
    held: BTreeMap<WindowId, WindowId>,
    /// The tiling each workspace of an output that comes starts with,
    /// by index ([`Desktop::preset_tiling`]).
    presets: Vec<Tiling>,
    /// Counts windows opened, closed and given another app id ([`Self::apps_seen`]).
    apps: u64,
    /// Windows that share a frame as tabs ([`tabs`]).
    tabs: Vec<tabs::Tabs>,
}

const CASCADE: f32 = 32.0;

impl Desktop {
    /// One output laid out by `cfg`, unnamed until a backend makes one
    /// ([`Self::add_output`] takes it over).
    pub fn new(cfg: LayoutConfig, workspaces: usize) -> Self {
        Self {
            windows: BTreeMap::new(),
            outputs: vec![Output { id: OutputId(0), name: String::new(), cfg, workspaces: vec![Workspace::default(); workspaces.max(1)], active: 0 }],
            active: 0,
            next_id: 1,
            next_output: 1,
            dialogs: Vec::new(),
            held: BTreeMap::new(),
            presets: Vec::new(),
            apps: 0,
            tabs: Vec::new(),
        }
    }

    /// The workspace the active output shows.
    pub fn active_workspace(&self) -> usize {
        self.outputs[self.active].active
    }

    /// Workspaces of each output.
    pub fn workspace_count(&self) -> usize {
        self.outputs[0].workspaces.len()
    }

    /// The window with the keyboard: the one focused on the active output,
    /// or the dialog over it that keeps the keyboard.
    pub fn focused(&self) -> Option<WindowId> {
        self.outputs[self.active].focus().map(|id| self.keyboard_of(id))
    }

    pub fn window(&self, id: WindowId) -> Option<&Window> {
        self.windows.get(&id)
    }

    /// The workspace the active output shows is tiled.
    pub fn is_tiled(&self) -> bool {
        let o = &self.outputs[self.active];
        o.workspaces[o.active].tiled
    }

    /// Layout of the active output.
    pub fn config(&self) -> &LayoutConfig {
        &self.outputs[self.active].cfg
    }

    pub fn active_output(&self) -> OutputId {
        self.outputs[self.active].id
    }

    /// Every output, in the order they came.
    pub fn outputs(&self) -> &[Output] {
        &self.outputs
    }

    pub fn output(&self, id: OutputId) -> Option<&Output> {
        self.outputs.iter().find(|o| o.id == id)
    }

    pub fn output_named(&self, name: &str) -> Option<&Output> {
        self.outputs.iter().find(|o| o.name == name)
    }

    /// The output whose screen holds a point of the logical space.
    pub fn output_at(&self, x: f64, y: f64) -> Option<OutputId> {
        let screens: Vec<Rect> = self.outputs.iter().map(|o| o.cfg.screen).collect();
        crate::outputs::screen_at(&screens, (x, y)).map(|i| self.outputs[i].id)
    }

    fn index(&self, id: OutputId) -> Option<usize> {
        self.outputs.iter().position(|o| o.id == id)
    }

    /// The workspace the active output shows.
    fn shown(&self) -> Slot {
        (self.active, self.outputs[self.active].active)
    }

    fn slot_of(&self, id: WindowId) -> Option<Slot> {
        let w = self.windows.get(&id)?;
        Some((self.index(w.output)?, w.workspace))
    }

    fn ws(&self, (o, w): Slot) -> &Workspace {
        &self.outputs[o].workspaces[w]
    }

    fn ws_mut(&mut self, (o, w): Slot) -> &mut Workspace {
        &mut self.outputs[o].workspaces[w]
    }

    /// A client mapped a new toplevel: on the workspace the active output
    /// shows. Returns its id and the effects to run.
    pub fn open(&mut self, title: &str, app_id: &str, size: Option<(f32, f32)>) -> (WindowId, Vec<Effect>) {
        self.open_on_workspace(title, app_id, size, self.active_workspace())
    }

    pub fn open_on_workspace(&mut self, title: &str, app_id: &str, size: Option<(f32, f32)>, workspace: usize) -> (WindowId, Vec<Effect>) {
        let id = WindowId(self.next_id);
        self.next_id += 1;
        let mut slot = self.shown();
        slot.1 = workspace.min(self.workspace_count() - 1);
        let out = &self.outputs[slot.0];
        let cfg = out.cfg;
        let a = cfg.work_area;
        let (w, h) = match size {
            // The size the client chose (an X11 window as it was made): its
            // own, only fitted into the work area — the layout's minimum is
            // for frames NovaOS chooses ([`minimums::floor_of`]).
            Some((w, h)) if w > 0.0 && h > 0.0 => (w.min(a.w).max(1.0), h.min(a.h).max(1.0)),
            _ => cfg.fit_size(a.w * 0.6, a.h * 0.65),
        };
        let n = self.ws(slot).len() as f32;
        let x = (a.x + (a.w - w) / 2.0 + n * CASCADE).min(a.x + a.w - w).max(a.x);
        let y = (a.y + (a.h - h) / 2.0 + n * CASCADE).min(a.y + a.h - h).max(a.y);
        self.windows.insert(
            id,
            Window {
                id,
                title: title.to_owned(),
                app_id: app_id.to_owned(),
                floating: Rect::new(x, y, w, h),
                state: WindowState::Floating,
                restore: WindowState::Floating,
                decorated: true,
                output: out.id,
                workspace: slot.1,
                home: None,
                parent: None,
                modal: true,
                offset: (0.0, 0.0),
                min_size: (0.0, 0.0),
            },
        );
        self.ws_mut(slot).push(id);
        self.apps += 1;
        let mut fx = self.configure_workspace(slot);
        fx.push(Effect::FocusChanged(self.focused()));
        fx.push(Effect::Redraw);
        (id, self.settle(fx))
    }

    /// A client destroyed its toplevel.
    pub fn closed(&mut self, id: WindowId) -> Vec<Effect> {
        let fx = self.close(id);
        self.settle(fx)
    }

    fn close(&mut self, id: WindowId) -> Vec<Effect> {
        self.apps += u64::from(self.windows.contains_key(&id));
        if self.windows.get(&id).is_some_and(|w| w.parent.is_some()) {
            return self.dialog_closed(id);
        }
        let mut fx = self.orphan_dialogs(id);
        fx.extend(self.close_window(id));
        fx
    }

    fn close_window(&mut self, id: WindowId) -> Vec<Effect> {
        // A tab hands its frame to the next one first.
        let mut fx = self.tab_closed(id);
        let Some(slot) = self.slot_of(id) else { return fx };
        self.windows.remove(&id);
        let shown = slot == self.shown();
        let ws = self.ws_mut(slot);
        if ws.remove(id) && shown {
            fx.push(Effect::FocusChanged(ws.focus()));
        }
        fx.extend(self.reflow(slot));
        fx.push(Effect::Redraw);
        fx
    }

    pub fn apply(&mut self, cmd: Command) -> Vec<Effect> {
        let Some(cmd) = self.to_front_tab(cmd) else { return Vec::new() };
        let fx = match self.dialog_command(&cmd) {
            Some(fx) => fx,
            None => self.run(cmd),
        };
        self.settle(fx)
    }

    fn run(&mut self, cmd: Command) -> Vec<Effect> {
        match cmd {
            Command::Focus(id) => self.focus(id),
            Command::Close(id) => {
                if self.windows.contains_key(&id) {
                    vec![Effect::RequestClose(id)]
                } else {
                    Vec::new()
                }
            }
            Command::Minimize(id) => self.minimize(id),
            Command::ToggleMaximize(id) => self.toggle_maximize(id),
            Command::ToggleFullscreen(id) => self.toggle_fullscreen(id),
            Command::SetDecorated { id, decorated } => match self.windows.get_mut(&id) {
                // The frame stays; the client gets the size left for it.
                Some(w) if w.decorated != decorated => {
                    w.decorated = decorated;
                    let mut fx = self.configure(id);
                    fx.push(Effect::Redraw);
                    fx
                }
                _ => Vec::new(),
            },
            Command::MoveBy { id, dx, dy } => self.move_by(id, dx, dy),
            Command::ResizeTo { id, frame } => self.resize_to(id, frame),
            Command::PlaceFloating { id, frame } => self.place_floating(id, frame),
            Command::SetTitle { id, title } => match self.windows.get_mut(&id) {
                Some(w) if w.title != title => {
                    w.title = title;
                    vec![Effect::Redraw]
                }
                _ => Vec::new(),
            },
            Command::SetAppId { id, app_id } => match self.windows.get_mut(&id) {
                Some(w) if w.app_id != app_id => {
                    w.app_id = app_id;
                    self.apps += 1;
                    vec![Effect::Redraw]
                }
                _ => Vec::new(),
            },
            Command::ToggleTiling => self.toggle_tiling(),
            Command::SetLayout(id) => self.set_layout(&id),
            Command::CycleLayout => self.cycle_layout(),
            Command::AdjustLayout(a) => self.adjust_layout(a),
            Command::SwapMaster(id) => self.swap_master(id),
            Command::ResizeTile { id, frame } => self.resize_tile(id, frame),
            Command::SwitchWorkspace(i) => self.switch_workspace(i),
            Command::EnsureWorkspaces(n) => self.ensure_user_workspaces(n),
            Command::MoveToWorkspace { id, workspace } => self.move_to_workspace(id, workspace),
            Command::FocusNext => self.focus_next(),
            Command::ContentResized { id, frame } => self.content_resized(id, frame),
            Command::RequestFrame { id, frame } => self.request_frame(id, frame),
            Command::SetWorkArea { output, area } => self.set_work_area(output, area),
            Command::SetScreen { output, screen } => self.set_screen(output, screen),
            Command::FocusOutput(output) => self.focus_output(output),
            Command::MoveToOutput { id, output } => self.move_to_output(id, output),
            Command::SetParent { id, parent } => self.set_parent(id, parent),
            Command::SetModal { id, modal } => self.set_modal(id, modal),
            Command::SetMinSize { id, size } => self.set_min_size(id, size),
            Command::JoinTabs { id, into } => self.join_tabs(id, into, true),
            Command::JoinTabsBehind { id, into } => self.join_tabs(id, into, false),
            Command::SelectTab(id) => self.select_tab(id),
            Command::DetachTab { id, frame } => self.detach_tab(id, frame),
            Command::MoveTab { id, index } => self.move_tab(id, index),
            Command::OwnDesk(id) => self.own_desk(id),
        }
    }

    /// Every workspace of output `index` reconfigured, then a redraw.
    fn configure_output(&self, index: usize) -> Vec<Effect> {
        let mut fx = Vec::new();
        for i in 0..self.outputs[index].workspaces.len() {
            fx.extend(self.configure_workspace((index, i)));
        }
        fx.push(Effect::Redraw);
        fx
    }

    /// Frames of the windows every output shows, bottom to top: the other
    /// outputs' first, the active one's last, so that a window dragged
    /// across the edge stays over the windows of the output it enters.
    pub fn placements(&self) -> Vec<Placement> {
        let others = (0..self.outputs.len()).filter(|&i| i != self.active);
        others.chain([self.active]).flat_map(|i| self.slot_placements((i, self.outputs[i].active))).collect()
    }

    /// Frames of the windows on the workspace `output` shows, bottom to top.
    pub fn output_placements(&self, output: OutputId) -> Vec<Placement> {
        self.index(output).map(|i| self.slot_placements((i, self.outputs[i].active))).unwrap_or_default()
    }

    /// Frames of the windows on `workspace` of `output`, shown or not,
    /// bottom to top: what a desktop sliding in or out shows. None past
    /// the last workspace.
    pub fn workspace_placements(&self, output: OutputId, workspace: usize) -> Vec<Placement> {
        self.index(output).filter(|&i| workspace < self.outputs[i].workspaces.len()).map(|i| self.slot_placements((i, workspace))).unwrap_or_default()
    }

    fn slot_placements(&self, slot: Slot) -> Vec<Placement> {
        let ws = self.ws(slot);
        let tiled = ws.tiled.then(|| self.tile_frames(slot));
        let focus = self.focused();
        let mut out = Vec::with_capacity(ws.len());
        for id in &self.drawing_order(slot) {
            let Some(w) = self.windows.get(id) else { continue };
            let tile = tiled.as_ref().zip(ws.tile_index(*id)).map(|(t, i)| t[i]);
            let frame = self.state_frame(w).or(tile).unwrap_or(w.floating);
            out.push(Placement {
                id: *id,
                frame,
                focused: focus == Some(*id),
                maximized: w.state == WindowState::Maximized,
                fullscreen: w.state == WindowState::Fullscreen,
                framed: w.framed(),
                parent: None,
            });
            // Its dialogs right over it, each over its own parent.
            for d in self.family(*id).into_iter().skip(1) {
                let Some(dw) = self.windows.get(&d) else { continue };
                let Some(frame) = self.frame_of_any(d) else { continue };
                out.push(Placement { id: d, frame, focused: focus == Some(d), maximized: false, fullscreen: false, framed: dw.framed(), parent: dw.parent });
            }
        }
        out
    }

    /// The layout of the output a window is on.
    fn cfg_of(&self, w: &Window) -> &LayoutConfig {
        self.output(w.output).map_or(&self.outputs[0].cfg, |o| &o.cfg)
    }

    /// The frame a maximized or fullscreen window takes whatever the layout.
    fn state_frame(&self, w: &Window) -> Option<Rect> {
        match w.state {
            WindowState::Fullscreen => Some(self.cfg_of(w).screen),
            _ if self.owns_desk(w) => Some(self.cfg_of(w).screen),
            WindowState::Floating => None,
            WindowState::Maximized => Some(self.cfg_of(w).work_area),
        }
    }

    fn configure(&self, id: WindowId) -> Vec<Effect> {
        self.frame_of_any(id).map(|f| vec![Effect::Configure { id, size: (f.w, f.h) }]).unwrap_or_default()
    }

    /// Frame of a window on any workspace of any output.
    fn frame_of_any(&self, id: WindowId) -> Option<Rect> {
        let w = self.windows.get(&id)?;
        if w.parent.is_some() {
            return self.dialog_frame(id);
        }
        if let Some(frame) = self.state_frame(w) {
            return Some(frame);
        }
        let slot = self.slot_of(id)?;
        let ws = self.ws(slot);
        // A minimized window has no tile: its floating frame waits for it.
        match ws.tile_index(id) {
            Some(i) if ws.tiled => Some(self.tile_frames(slot)[i]),
            _ => Some(w.floating),
        }
    }

    fn configure_workspace(&self, slot: Slot) -> Vec<Effect> {
        self.ws(slot).stack().iter().flat_map(|id| self.configure(*id)).collect()
    }

    /// A window left `slot`: on a tiled workspace every tile is new.
    fn reflow(&self, slot: Slot) -> Vec<Effect> {
        if self.ws(slot).tiled {
            self.configure_workspace(slot)
        } else {
            Vec::new()
        }
    }

    /// Window `id` went from `from` to `to`: the tiles it left, and its own
    /// frame there, with every other tile on a tiled workspace.
    fn arrived(&self, id: WindowId, from: Slot, to: Slot) -> Vec<Effect> {
        let mut fx = self.reflow(from);
        fx.extend(if self.ws(to).tiled { self.configure_workspace(to) } else { self.configure(id) });
        fx
    }
}

#[cfg(test)]
pub(super) mod tests {
    use super::*;
    use crate::layout::tile;

    pub(super) fn desktop() -> Desktop {
        Desktop::new(
            LayoutConfig {
                work_area: Rect::new(12.0, 50.0, 1896.0, 934.0),
                screen: Rect::new(0.0, 0.0, 1920.0, 1080.0),
                gap: 10.0,
                min_size: (320.0, 200.0),
            },
            3,
        )
    }

    pub(super) fn frame(d: &Desktop, id: WindowId) -> Rect {
        d.placements().into_iter().find(|p| p.id == id).unwrap().frame
    }

    #[test]
    fn open_focuses_and_centers_inside_work_area() {
        let mut d = desktop();
        let (a, fx) = d.open("Терминал", "foot", Some((800.0, 500.0)));
        assert!(fx.contains(&Effect::FocusChanged(Some(a))));
        assert!(fx.contains(&Effect::Configure { id: a, size: (800.0, 500.0) }));
        let f = frame(&d, a);
        assert!(f.x >= 12.0 && f.x + f.w <= 12.0 + 1896.0);
        let (b, _) = d.open("Файлы", "files", None);
        assert_eq!(d.focused(), Some(b));
        assert_ne!(frame(&d, a), frame(&d, b), "new windows cascade");
    }

    #[test]
    fn oversized_request_is_clamped() {
        let mut d = desktop();
        let (a, _) = d.open("x", "x", Some((10_000.0, 10.0)));
        let f = frame(&d, a);
        assert_eq!((f.w, f.h), (1896.0, 10.0), "fitted into the work area, its own height kept");
    }

    #[test]
    fn closing_focused_window_focuses_next_top() {
        let mut d = desktop();
        let (a, _) = d.open("a", "a", None);
        let (b, _) = d.open("b", "b", None);
        let fx = d.closed(b);
        assert!(fx.contains(&Effect::FocusChanged(Some(a))));
        assert_eq!(d.focused(), Some(a));
    }

    #[test]
    fn focus_raises_window() {
        let mut d = desktop();
        let (a, _) = d.open("a", "a", None);
        let (_b, _) = d.open("b", "b", None);
        d.apply(Command::Focus(a));
        assert_eq!(d.placements().last().unwrap().id, a);
        assert!(d.apply(Command::Focus(a)).is_empty(), "no-op focus produces no effects");
    }

    #[test]
    fn maximize_and_restore() {
        let mut d = desktop();
        let (a, _) = d.open("a", "a", Some((600.0, 400.0)));
        let before = frame(&d, a);
        let fx = d.apply(Command::ToggleMaximize(a));
        assert!(fx.contains(&Effect::Configure { id: a, size: (1896.0, 934.0) }));
        assert_eq!(frame(&d, a), d.config().work_area);
        d.apply(Command::ToggleMaximize(a));
        assert_eq!(frame(&d, a), before);
    }

    #[test]
    fn tiling_lays_out_and_dragging_releases_it() {
        let mut d = desktop();
        let ids: Vec<_> = (0..3).map(|i| d.open(&i.to_string(), "x", None).0).collect();
        d.apply(Command::ToggleTiling);
        assert!(d.is_tiled());
        let tiled: Vec<_> = ids.iter().map(|id| frame(&d, *id)).collect();
        assert!(tiled.iter().all(|f| f.h == 934.0));
        // Grabbing one window keeps the others where they are (macOS-like).
        d.apply(Command::MoveBy { id: ids[0], dx: 40.0, dy: 0.0 });
        assert!(!d.is_tiled());
        assert_eq!(frame(&d, ids[1]), tiled[1]);
        assert_eq!(frame(&d, ids[0]).x, tiled[0].x + 40.0);
    }

    #[test]
    fn focus_leaves_every_tile_in_place() {
        let mut d = desktop();
        let ids: Vec<_> = (0..4).map(|i| d.open(&i.to_string(), "x", None).0).collect();
        d.apply(Command::ToggleTiling);
        let tiles: Vec<_> = ids.iter().map(|id| frame(&d, *id)).collect();
        // A click on the first tile, then Alt+Tab twice.
        let fx = d.apply(Command::Focus(ids[0]));
        assert_eq!(d.focused(), Some(ids[0]));
        assert!(!fx.iter().any(|e| matches!(e, Effect::Configure { .. })), "nothing is resized: {fx:?}");
        d.apply(Command::FocusNext);
        d.apply(Command::FocusNext);
        assert_ne!(d.focused(), Some(ids[0]));
        assert_eq!(ids.iter().map(|id| frame(&d, *id)).collect::<Vec<_>>(), tiles);
        // The focused window is still drawn on top.
        assert_eq!(d.placements().last().map(|p| p.id), d.focused());
    }

    #[test]
    fn leaving_tiling_after_a_click_keeps_windows_where_they_were() {
        let mut d = desktop();
        let ids: Vec<_> = (0..3).map(|i| d.open(&i.to_string(), "x", None).0).collect();
        d.apply(Command::ToggleTiling);
        let tiles: Vec<_> = ids.iter().map(|id| frame(&d, *id)).collect();
        d.apply(Command::Focus(ids[0]));
        d.apply(Command::MoveBy { id: ids[2], dx: 0.0, dy: 0.0 });
        assert!(!d.is_tiled());
        assert_eq!(ids.iter().map(|id| frame(&d, *id)).collect::<Vec<_>>(), tiles);
    }

    #[test]
    fn resize_from_tiling_releases_and_respects_min_size() {
        let mut d = desktop();
        let (a, _) = d.open("a", "a", None);
        d.apply(Command::ToggleTiling);
        let fx = d.apply(Command::ResizeTo { id: a, frame: Rect::new(100.0, 100.0, 10.0, 10.0) });
        assert!(!d.is_tiled());
        assert!(fx.contains(&Effect::Configure { id: a, size: (320.0, 200.0) }));
    }

    #[test]
    fn top_edge_stopped_by_the_top_bar_keeps_the_bottom_edge() {
        let mut d = desktop();
        let (a, _) = d.open("a", "a", Some((600.0, 400.0)));
        let f = frame(&d, a);
        d.apply(Command::ResizeTo { id: a, frame: Rect::new(f.x, f.y - 500.0, f.w, f.h + 500.0) });
        let g = frame(&d, a);
        assert_eq!(g.y, 50.0);
        assert_eq!(g.y + g.h, f.y + f.h);
    }

    #[test]
    fn move_keeps_title_bar_below_top_bar() {
        let mut d = desktop();
        let (a, _) = d.open("a", "a", None);
        d.apply(Command::MoveBy { id: a, dx: 0.0, dy: -5000.0 });
        assert_eq!(frame(&d, a).y, 50.0);
    }

    #[test]
    fn dragging_maximized_window_restores_it() {
        let mut d = desktop();
        let (a, _) = d.open("a", "a", Some((600.0, 400.0)));
        d.apply(Command::ToggleMaximize(a));
        let fx = d.apply(Command::MoveBy { id: a, dx: 10.0, dy: 10.0 });
        assert!(fx.contains(&Effect::Configure { id: a, size: (600.0, 400.0) }));
        assert!(!d.placements()[0].maximized);
    }

    #[test]
    fn workspaces_keep_their_own_windows_and_focus() {
        let mut d = desktop();
        let (a, _) = d.open("a", "a", None);
        let fx = d.apply(Command::SwitchWorkspace(1));
        assert!(fx.contains(&Effect::FocusChanged(None)));
        assert!(d.placements().is_empty());
        let (b, _) = d.open("b", "b", None);
        d.apply(Command::SwitchWorkspace(0));
        assert_eq!(d.focused(), Some(a));
        assert_eq!(d.placements().len(), 1);
        let o = d.active_output();
        assert!(d.workspace_placements(o, 0).iter().map(|p| p.id).eq(d.output_placements(o).iter().map(|p| p.id)), "the shown one, as shown");
        assert!(d.workspace_placements(o, 7).is_empty(), "none past the last");
        assert_eq!(d.workspace_placements(o, 1).iter().map(|p| p.id).collect::<Vec<_>>(), [b], "a hidden one too");
        assert!(d.apply(Command::SwitchWorkspace(7)).is_empty());
        assert_eq!(d.window(b).unwrap().workspace, 1);
    }

    #[test]
    fn move_window_to_another_workspace() {
        let mut d = desktop();
        let (a, _) = d.open("a", "a", None);
        let (b, _) = d.open("b", "b", None);
        let fx = d.apply(Command::MoveToWorkspace { id: b, workspace: 2 });
        assert!(fx.contains(&Effect::FocusChanged(Some(a))));
        assert_eq!(d.placements().len(), 1);
        d.apply(Command::SwitchWorkspace(2));
        assert_eq!(d.focused(), Some(b));
    }

    #[test]
    fn close_command_asks_client() {
        let mut d = desktop();
        let (a, _) = d.open("a", "a", None);
        assert_eq!(d.apply(Command::Close(a)), vec![Effect::RequestClose(a)]);
        assert!(d.window(a).is_some(), "window stays until the client destroys it");
    }

    #[test]
    fn work_area_change_reconfigures_maximized() {
        let mut d = desktop();
        let (a, _) = d.open("a", "a", None);
        d.apply(Command::ToggleMaximize(a));
        let fx = d.apply(Command::SetWorkArea { output: d.active_output(), area: Rect::new(0.0, 40.0, 1280.0, 600.0) });
        assert!(fx.contains(&Effect::Configure { id: a, size: (1280.0, 600.0) }));
    }

    #[test]
    fn floating_frame_follows_client_content_size() {
        let mut d = desktop();
        let (a, _) = d.open("a", "a", Some((800.0, 600.0)));
        let fx = d.apply(Command::ContentResized { id: a, frame: (797.0, 590.0) });
        assert_eq!(fx, vec![Effect::Redraw]);
        let f = frame(&d, a);
        assert_eq!((f.w, f.h), (797.0, 590.0));
        assert!(d.apply(Command::ContentResized { id: a, frame: (797.0, 590.0) }).is_empty());
        d.apply(Command::ToggleMaximize(a));
        assert!(d.apply(Command::ContentResized { id: a, frame: (100.0, 100.0) }).is_empty(), "maximized frames are ours");
    }

    #[test]
    fn a_floating_window_gets_the_frame_it_asks_for() {
        let mut d = desktop();
        let (a, _) = d.open("xterm", "xterm", Some((800.0, 600.0)));
        let fx = d.apply(Command::RequestFrame { id: a, frame: Rect::new(300.0, 200.0, 640.0, 480.0) });
        assert_eq!(fx, vec![Effect::Configure { id: a, size: (640.0, 480.0) }, Effect::Redraw]);
        assert_eq!(frame(&d, a), Rect::new(300.0, 200.0, 640.0, 480.0));
        // Under the top bar: kept reachable. Below the layout's minimum: its
        // own size (Battle.net's sign-in window under Wine is 241 wide at
        // ×1.5; held at 320 it asked again ~500 times a second).
        d.apply(Command::RequestFrame { id: a, frame: Rect::new(300.0, 0.0, 241.0, 458.0) });
        assert_eq!(frame(&d, a), Rect::new(300.0, 50.0, 241.0, 458.0));
        // Its own minimum stands.
        d.apply(Command::SetMinSize { id: a, size: (300.0, 100.0) });
        d.apply(Command::RequestFrame { id: a, frame: Rect::new(300.0, 50.0, 241.0, 458.0) });
        assert_eq!(frame(&d, a), Rect::new(300.0, 50.0, 300.0, 458.0));
    }

    #[test]
    fn layout_placed_windows_keep_their_frame_on_request() {
        let mut d = desktop();
        let (a, _) = d.open("xterm", "xterm", None);
        d.apply(Command::ToggleMaximize(a));
        let max = frame(&d, a);
        let fx = d.apply(Command::RequestFrame { id: a, frame: Rect::new(10.0, 60.0, 400.0, 300.0) });
        assert_eq!(fx, vec![Effect::Configure { id: a, size: (max.w, max.h) }, Effect::Redraw], "told its real size again");
        assert_eq!(frame(&d, a), max);
        d.apply(Command::ToggleMaximize(a));
        let (b, _) = d.open("xclock", "xclock", None);
        d.apply(Command::ToggleTiling);
        let tiled = frame(&d, b);
        d.apply(Command::RequestFrame { id: b, frame: Rect::new(10.0, 60.0, 400.0, 300.0) });
        assert_eq!(frame(&d, b), tiled);
        assert!(d.is_tiled(), "a request does not end tiling");
        assert!(d.apply(Command::RequestFrame { id: WindowId(99), frame: tiled }).is_empty());
    }

    #[test]
    fn app_id_is_kept_and_unchanged_ids_cost_nothing() {
        let mut d = desktop();
        let (a, _) = d.open("", "", None);
        assert_eq!(d.apply(Command::SetAppId { id: a, app_id: "foot".into() }), vec![Effect::Redraw]);
        assert_eq!(d.window(a).unwrap().app_id, "foot");
        assert!(d.apply(Command::SetAppId { id: a, app_id: "foot".into() }).is_empty());
        assert!(d.apply(Command::SetAppId { id: WindowId(99), app_id: "x".into() }).is_empty());
    }

    #[test]
    fn focus_next_cycles_to_bottom_window() {
        let mut d = desktop();
        let (a, _) = d.open("a", "a", None);
        let (_b, _) = d.open("b", "b", None);
        d.apply(Command::FocusNext);
        assert_eq!(d.focused(), Some(a));
    }

    #[test]
    fn every_workspace_can_be_read() {
        let mut d = desktop();
        let (a, _) = d.open("a", "a", Some((600.0, 400.0)));
        let (b, _) = d.open("b", "b", None);
        d.apply(Command::ToggleMaximize(b));
        d.apply(Command::MoveToWorkspace { id: b, workspace: 2 });
        d.apply(Command::ToggleTiling);
        assert_eq!(d.stack(0), &[a]);
        assert_eq!(d.stack(2), &[b]);
        assert!(d.stack(9).is_empty());
        assert!(d.tiled_on(0) && !d.tiled_on(2) && !d.tiled_on(9));
        assert_eq!(d.frame(a), Some(frame(&d, a)), "the active workspace: as drawn");
        assert_eq!(d.frame(b), Some(d.config().work_area), "another workspace: as it will be drawn");
        assert_eq!(d.frame(WindowId(99)), None);
    }

    fn placement(d: &Desktop, id: WindowId) -> Placement {
        d.placements().into_iter().find(|p| p.id == id).unwrap()
    }

    #[test]
    fn fullscreen_covers_the_screen_and_restores_the_frame() {
        let mut d = desktop();
        let (a, _) = d.open("a", "a", Some((600.0, 400.0)));
        let before = frame(&d, a);
        let fx = d.apply(Command::ToggleFullscreen(a));
        assert!(fx.contains(&Effect::Configure { id: a, size: (1920.0, 1080.0) }));
        let p = placement(&d, a);
        assert_eq!(p.frame, d.config().screen, "the bars are covered too");
        assert!(p.fullscreen && !p.maximized && !p.framed, "no NovaOS chrome while fullscreen");
        let fx = d.apply(Command::ToggleFullscreen(a));
        assert!(fx.contains(&Effect::Configure { id: a, size: (600.0, 400.0) }));
        assert_eq!(frame(&d, a), before);
        assert!(placement(&d, a).framed);
    }

    #[test]
    fn leaving_fullscreen_returns_to_maximized() {
        let mut d = desktop();
        let (a, _) = d.open("a", "a", None);
        d.apply(Command::ToggleMaximize(a));
        d.apply(Command::ToggleFullscreen(a));
        d.apply(Command::ToggleFullscreen(a));
        assert_eq!(d.window(a).unwrap().state, WindowState::Maximized);
        assert_eq!(frame(&d, a), d.config().work_area);
        // Maximize requests while fullscreen only change what comes back.
        d.apply(Command::ToggleFullscreen(a));
        d.apply(Command::ToggleMaximize(a));
        assert_eq!(frame(&d, a), d.config().screen);
        d.apply(Command::ToggleFullscreen(a));
        assert_eq!(d.window(a).unwrap().state, WindowState::Floating);
    }

    #[test]
    fn fullscreen_windows_ignore_moves_and_resizes() {
        let mut d = desktop();
        let (a, _) = d.open("a", "a", None);
        d.apply(Command::ToggleFullscreen(a));
        assert!(d.apply(Command::MoveBy { id: a, dx: 10.0, dy: 10.0 }).is_empty());
        assert!(d.apply(Command::ResizeTo { id: a, frame: Rect::new(0.0, 0.0, 400.0, 300.0) }).is_empty());
        assert_eq!(frame(&d, a), d.config().screen);
    }

    #[test]
    fn tiling_keeps_fullscreen_and_leaving_returns_to_the_tile() {
        let mut d = desktop();
        let (a, _) = d.open("a", "a", None);
        let (b, _) = d.open("b", "b", None);
        d.apply(Command::ToggleFullscreen(b));
        d.apply(Command::ToggleTiling);
        assert_eq!(frame(&d, b), d.config().screen);
        assert_eq!(frame(&d, a).h, 934.0);
        d.apply(Command::ToggleFullscreen(b));
        assert_eq!(frame(&d, b), tile(d.config(), 2)[1]);
    }

    #[test]
    fn screen_change_reconfigures_fullscreen_windows() {
        let mut d = desktop();
        let (a, _) = d.open("a", "a", None);
        d.apply(Command::ToggleFullscreen(a));
        let fx = d.apply(Command::SetScreen { output: d.active_output(), screen: Rect::new(0.0, 0.0, 1280.0, 720.0) });
        assert!(fx.contains(&Effect::Configure { id: a, size: (1280.0, 720.0) }));
    }

    #[test]
    fn client_side_decorated_windows_have_no_frame_of_ours() {
        let mut d = desktop();
        let (a, _) = d.open("a", "a", Some((800.0, 600.0)));
        assert!(placement(&d, a).framed, "windows start with our frame");
        let fx = d.apply(Command::SetDecorated { id: a, decorated: false });
        // The frame stays; the adapter gives the client all of it.
        assert!(fx.contains(&Effect::Configure { id: a, size: (800.0, 600.0) }));
        assert!(!placement(&d, a).framed);
        assert!(d.apply(Command::SetDecorated { id: a, decorated: false }).is_empty());
        // Tiling and maximize lay them out like any other window.
        d.apply(Command::ToggleMaximize(a));
        assert_eq!(placement(&d, a).frame, d.config().work_area);
        assert!(!placement(&d, a).framed);
        d.apply(Command::ToggleMaximize(a));
        let (b, _) = d.open("b", "b", None);
        d.apply(Command::ToggleTiling);
        assert_eq!(frame(&d, a), tile(d.config(), 2)[0]);
        assert_eq!(frame(&d, b), tile(d.config(), 2)[1]);
        assert!(!placement(&d, a).framed && placement(&d, b).framed);
    }
}

#[cfg(test)]
mod testing_desktop_tests {
    use super::*;
    #[test]
    fn background_open_preserves_the_shown_desktop_and_keyboard() {
        let mut d = super::tests::desktop();
        let (user, _) = d.open("writing", "editor", None);
        let effects = d.apply(Command::EnsureWorkspaces(5));
        assert!(effects.contains(&Effect::DesksChanged(5)));
        let (agent, effects) = d.open_on_workspace("agent", "nova-agent-desk", None, 4);
        assert_eq!(d.workspace_count(), 5);
        assert_eq!(d.active_workspace(), 0);
        assert_eq!(d.focused(), Some(user));
        assert_eq!(d.window(agent).unwrap().workspace, 4);
        assert!(!effects.contains(&Effect::FocusChanged(Some(agent))));
        d.apply(Command::SwitchWorkspace(4));
        assert_eq!(d.focused(), Some(agent));
        d.closed(agent);
        assert_eq!(d.workspace_count(), 5, "the chosen desktop stays after a test ends");
    }
    #[test]
    fn adding_missing_desktops_never_removes_existing_work() {
        let mut d = super::tests::desktop();
        d.apply(Command::EnsureWorkspaces(8));
        d.apply(Command::SwitchWorkspace(7));
        let (user, _) = d.open("work", "editor", None);
        assert!(d.apply(Command::EnsureWorkspaces(5)).is_empty());
        assert_eq!(d.workspace_count(), 8);
        assert_eq!(d.focused(), Some(user));
    }
}
