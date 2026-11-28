// SPDX-License-Identifier: FSL-1.1-ALv2
// Copyright (c) 2026 Sergey Nemesh <snemesh@gmail.com>
//! Window management: the domain's outputs, desktops and the client
//! windows they place, mirrored into Smithay's space for drawing and hit
//! testing.
//!
//! Wayland requests become [`nova_core::Command`]s; the returned
//! [`nova_core::Effect`]s are carried out here (configure, close, focus).
//! All placement decisions live in the domain, not in this adapter.
//! [`WindowManager`] needs nothing else; carrying out effects also reaches
//! the keyboard, text-input and the built-in windows, so that part is
//! [`NovaState`]'s.
//!
//! Outputs share one logical space, laid out by the backend (left to right
//! unless the settings place them). Each has its own workspaces and its own
//! top bar; the first one (the primary) also has the dock, so its work
//! area ends above it while the others' reach down to the screen inset.
//! A dock that hides (Settings → Стол и Док) leaves its room to windows.

use crate::frame::clock::Redraw;
use crate::{windows::decor, state::NovaState};
use nova_core::{Command, Desktop, Effect, LayoutConfig, OutputId, Rect, WindowId};
use nova_theme::ShellMetrics;
use smithay::{
    desktop::{Space, Window, WindowSurfaceType},
    output::Output,
    reexports::{wayland_protocols::xdg::shell::server::xdg_toplevel, wayland_server::protocol::wl_surface::WlSurface},
    utils::{Logical, Point},
    wayland::{
        compositor::with_states,
        seat::WaylandFocus,
        shell::xdg::{ToplevelSurface, XdgToplevelSurfaceData},
    },
};
use std::collections::{HashMap, HashSet};

mod answer;
mod windows;

pub use answer::{answered, send_pending};

/// An output a backend made, as window management keeps it.
pub struct Head {
    pub id: OutputId,
    pub output: Output,
    /// The part of the output other programs' panels leave free (their
    /// exclusive zones), in the shared logical space: NovaOS's bars and
    /// the work area are inside it.
    pub zone: Rect,
    /// The dock is drawn here: the primary output.
    pub dock: bool,
}

pub struct WindowManager {
    /// Client windows positioned at their content origin; used for hit testing.
    space: Space<Window>,
    desktop: Desktop,
    windows: HashMap<WindowId, Window>,
    /// The toplevel surface of every entry in `windows`: client commits look
    /// their window up here many times a second.
    surfaces: HashMap<WlSurface, WindowId>,
    /// Windows and locations [`Self::sync_space`] last mapped, bottom to top.
    synced: Vec<(WindowId, Point<i32, Logical>)>,
    /// X11 windows outside the domain (menus, tooltips, drag icons), bottom
    /// to top, each with the window it is drawn above (`None`: above
    /// everything). They are in `space` too, for the pointer and frame
    /// callbacks (see `handlers/xwayland.rs`).
    unmanaged: Vec<(Window, Option<WindowId>)>,
    /// Every output a backend made; the first is the primary one.
    heads: Vec<Head>,
    /// The fractional scale each window was last told: it hears again
    /// only when it lands on an output of another scale.
    scales: HashMap<WindowId, f64>,
    /// The windows whose client took the title strip of our frame
    /// (nova-frame-v1), with its height.
    strips: HashMap<WindowId, f32>,
    /// Windows leave the dock its room: a dock that is always there.
    dock_room: bool,
    /// Something the space follows changed since [`Self::refresh_space`].
    space_stale: bool,
    /// The sizes asked of windows that have not drawn them yet ([`crate::windows::resize`]).
    sizes: crate::windows::resize::WindowSizes,
}

impl WindowManager {
    /// Desktops for an output of logical `size`, before any backend made one.
    pub fn new(m: &ShellMetrics, (w, h): (f32, f32)) -> Self {
        let zone = Rect::new(0.0, 0.0, w, h);
        let cfg = LayoutConfig {
            work_area: work_area(m, zone, true),
            screen: Rect::new(0.0, 0.0, w, h),
            gap: m.tiling_gap,
            min_size: (320.0, 200.0),
        };
        Self {
            space: Space::default(),
            desktop: Desktop::new(cfg, m.workspaces),
            windows: HashMap::new(),
            surfaces: HashMap::new(),
            synced: Vec::new(),
            unmanaged: Vec::new(),
            heads: Vec::new(),
            scales: HashMap::new(),
            strips: HashMap::new(),
            dock_room: true,
            space_stale: true,
            sizes: Default::default(),
        }
    }

    /// The same, its desktops tiling as settings keep them.
    pub fn tiling_from(mut self, kept: &[crate::windows::tiling::DeskTiling]) -> Self {
        self.desktop.preset_tiling(kept.iter().map(crate::windows::tiling::DeskTiling::tiling).collect());
        self
    }

    /// Bring Smithay's space up to date when something it follows changed:
    /// dead windows leave it, and windows, their subsurfaces and popups hear
    /// the outputs they entered and left (`wl_surface.enter`, their scale).
    /// That is a window's commit or placement (both pass [`Self::sync_space`]),
    /// an output, or a `redraw` pending, which every other change of what is
    /// drawn asks for (a popup's commit, an X11 menu mapped, moved or gone).
    /// A wake for the pointer alone, or for a timer with nothing to show,
    /// leaves it as it is. True when it refreshed.
    pub fn refresh_space(&mut self, redraw: bool) -> bool {
        let stale = std::mem::take(&mut self.space_stale);
        if !stale && !redraw {
            return false;
        }
        self.space.refresh();
        true
    }

    /// The same, leaving the dock its room or not ([`Self::set_dock_room`]).
    pub fn keeping_dock_room(mut self, room: bool) -> Self {
        self.dock_room = room;
        self
    }

    /// Whether windows leave the dock its room (it is always there) or
    /// reach down over its place (it hides, or is off): the dock's output
    /// gets its work area anew, and maximized and tiled windows reflow.
    /// Returns the domain's effects.
    pub fn set_dock_room(&mut self, room: bool, m: &ShellMetrics) -> Vec<Effect> {
        if self.dock_room == room {
            return Vec::new();
        }
        self.dock_room = room;
        let Some(head) = self.heads.iter().find(|h| h.dock) else { return Vec::new() };
        let (id, area) = (head.id, work_area(m, head.zone, room));
        self.desktop.apply(Command::SetWorkArea { output: id, area })
    }

    /// An output a backend made, at `screen` in the shared logical space:
    /// windows hear its scale, the desktops get its size. Returns its id
    /// and the domain's effects.
    pub fn add_output(&mut self, output: Output, screen: Rect, m: &ShellMetrics) -> (OutputId, Vec<Effect>) {
        self.space_stale = true;
        self.space.map_output(&output, (screen.x.round() as i32, screen.y.round() as i32));
        let dock = self.heads.is_empty();
        let (id, fx) = self.desktop.add_output(&output.name(), screen, work_area(m, screen, dock && self.dock_room));
        // Layer surfaces are placed on the new output afterwards (`NovaState::add_output`).
        self.heads.push(Head { id, output, zone: screen, dock });
        (id, fx)
    }

    /// An output went away: its windows wait on another one. Returns the
    /// domain's effects.
    pub fn remove_output(&mut self, output: &Output, m: &ShellMetrics) -> Vec<Effect> {
        let Some(i) = self.heads.iter().position(|h| h.output == *output) else { return Vec::new() };
        let head = self.heads.remove(i);
        self.space_stale = true;
        self.space.unmap_output(output);
        let mut fx = self.desktop.remove_output(head.id);
        // The dock goes to the next primary output.
        if head.dock {
            if let Some(next) = self.heads.first_mut() {
                next.dock = true;
                let area = work_area(m, next.zone, self.dock_room);
                fx.extend(self.desktop.apply(Command::SetWorkArea { output: next.id, area }));
            }
        }
        fx
    }

    /// An output changed its mode, scale or place: `screen` is where it
    /// is now. Returns the domain's effects.
    pub fn move_output(&mut self, output: &Output, screen: Rect, m: &ShellMetrics) -> Vec<Effect> {
        let Some(head) = self.heads.iter_mut().find(|h| h.output == *output) else { return Vec::new() };
        self.space_stale = true;
        self.space.map_output(output, (screen.x.round() as i32, screen.y.round() as i32));
        // Layer surfaces are placed again afterwards, which sets the zone.
        head.zone = screen;
        let (id, room) = (head.id, head.dock && self.dock_room);
        let mut fx = self.desktop.apply(Command::SetScreen { output: id, screen });
        fx.extend(self.desktop.apply(Command::SetWorkArea { output: id, area: work_area(m, screen, room) }));
        fx
    }

    /// Exclusive zones of layer surfaces on an output changed: its work
    /// area shrinks or grows with the room they leave, and maximized and
    /// tiled windows reflow. Returns the domain's effects.
    pub fn set_zone(&mut self, id: OutputId, zone: Rect, m: &ShellMetrics) -> Vec<Effect> {
        let Some(head) = self.heads.iter_mut().find(|h| h.id == id) else { return Vec::new() };
        if zone == head.zone {
            return Vec::new();
        }
        head.zone = zone;
        let area = work_area(m, zone, head.dock && self.dock_room);
        self.desktop.apply(Command::SetWorkArea { output: id, area })
    }

    pub fn head(&self, id: OutputId) -> Option<&Head> {
        self.heads.iter().find(|h| h.id == id)
    }

    /// The head of a Smithay output.
    pub fn head_of(&self, output: &Output) -> Option<&Head> {
        self.heads.iter().find(|h| h.output == *output)
    }

    /// The output the user works on.
    pub fn active(&self) -> Option<&Head> {
        self.head(self.desktop.active_output())
    }

    /// Where an output is in the shared logical space.
    pub fn screen(&self, id: OutputId) -> Rect {
        self.desktop.output(id).map_or(Rect::new(0.0, 0.0, 0.0, 0.0), |o| o.screen())
    }

    /// The output under a point.
    pub fn head_at(&self, p: Point<f64, Logical>) -> Option<&Head> {
        self.desktop.output_at(p.x, p.y).and_then(|id| self.head(id))
    }

    /// The scale of the output a window is on, fractional part included.
    pub fn window_scale(&self, id: WindowId) -> f64 {
        let output = self.desktop.window(id).map_or(self.desktop.active_output(), |w| w.output);
        self.output_scale(output)
    }

    /// The scale of the primary output: Xwayland has one for all X11 apps.
    pub fn primary_scale(&self) -> f64 {
        self.heads.first().map_or(1.0, |h| h.output.current_scale().fractional_scale())
    }

    /// The scale of an output (1 before a backend made it).
    pub fn output_scale(&self, id: OutputId) -> f64 {
        self.head(id).map_or(1.0, |h| h.output.current_scale().fractional_scale())
    }

    /// The window whose toplevel is `surface`.
    pub fn window_id(&self, surface: &WlSurface) -> Option<WindowId> {
        self.surfaces.get(surface).copied()
    }

    /// A window's app id as the domain keeps it: the Wayland client's app id or the id derived from the X11 window class.
    pub fn app_id(&self, id: WindowId) -> &str {
        self.desktop.window(id).map_or("", |w| w.app_id.as_str())
    }

    /// The height of the title strip window `id`'s client took, if it did.
    pub fn strip(&self, id: WindowId) -> Option<f32> {
        self.strips.get(&id).copied()
    }

    /// What we draw around window `id`, with our frame or without.
    pub fn decor(&self, id: WindowId, framed: bool) -> decor::Decor {
        decor::Decor::of(framed, self.strips.contains_key(&id))
    }

    /// Window `id`'s client takes the title strip (`Some` height) or
    /// gives it back. Returns whether that changed where its content is.
    pub fn set_strip(&mut self, id: WindowId, strip: Option<f32>) -> bool {
        let before = self.strips.contains_key(&id);
        match strip {
            Some(h) => self.strips.insert(id, h),
            None => self.strips.remove(&id),
        };
        before != strip.is_some()
    }

    /// Tell window `id` its size again, for the frame it has now.
    pub fn reconfigure(&mut self, id: WindowId) {
        if let Some(frame) = self.desktop.frame(id) {
            self.configure(id, (frame.w, frame.h));
        }
    }

    pub(crate) fn configure(&mut self, id: WindowId, frame: (f32, f32)) {
        let Some(window) = self.windows.get(&id) else { return };
        if let Some(x11) = window.x11_surface() {
            self.configure_x11(id, x11);
            return;
        }
        let Some(toplevel) = window.toplevel().cloned() else { return };
        let drawn = window.geometry().size;
        let Some(win) = self.desktop.window(id) else { return };
        let maximized = win.state == nova_core::WindowState::Maximized;
        let fullscreen = win.state == nova_core::WindowState::Fullscreen;
        let tiled = self.desktop.output(win.output).is_some_and(|o| o.tiled_on(win.workspace));
        let (w, h) = decor::client_size(frame, self.decor(id, win.framed()));
        // A dialog picks its own size first; NovaOS centers what it drew.
        let sent = initial_configure_sent(&toplevel);
        let own_size = win.parent.is_some() && !sent;
        let resizing = self.sizes.dragged(id);
        // A new size waits while the window has not drawn the last one.
        let size_now = own_size || !sent || self.may_ask(id, (w, h), frame);
        let states_changed = toplevel.with_pending_state(|s| {
            if size_now {
                s.size = (!own_size).then(|| (w, h).into());
            }
            let tiles = tiled || maximized;
            let mut changed = false;
            for (st, on) in [
                (xdg_toplevel::State::Maximized, maximized),
                (xdg_toplevel::State::Fullscreen, fullscreen),
                (xdg_toplevel::State::Resizing, resizing),
                (xdg_toplevel::State::TiledLeft, tiles),
                (xdg_toplevel::State::TiledRight, tiles),
                (xdg_toplevel::State::TiledTop, tiles),
                (xdg_toplevel::State::TiledBottom, tiles),
            ] {
                changed |= if on { s.states.set(st) } else { s.states.unset(st) };
            }
            changed
        });
        if sent && (size_now || states_changed) {
            if !answered(&toplevel) {
                // It goes out with the window's first answer (`answer`).
                return;
            }
            // A size the client was told before but drew otherwise (a
            // terminal snapping to its cells) is told again: Smithay sends
            // no configure that changes nothing, and the frame would be
            // left at that size around the content it has.
            let retell = size_now && !own_size && (drawn.w, drawn.h) != (w, h);
            let serial = if retell { Some(toplevel.send_configure()) } else { toplevel.send_pending_configure() };
            if let Some(serial) = serial.filter(|_| size_now && !own_size) {
                self.asked(id, serial, (w, h));
            }
        }
    }

    /// Every window shows whether it is the focused one.
    fn set_activated(&self, focus: Option<WindowId>) {
        for (id, w) in &self.windows {
            w.set_activated(Some(*id) == focus);
            if let Some(t) = w.toplevel() {
                answer::send_pending(t);
            }
        }
    }

    /// Mirror the domain's placements into the Smithay space (stacking and hit testing).
    ///
    /// The space places a window by its geometry: the location given is
    /// where the window proper starts, and the space itself steps back by
    /// the geometry's offset to where the surface is (a client's own
    /// shadow around it), as the renderer draws it.
    ///
    /// Runs after every domain change and every client commit, but touches
    /// the space only when a window appeared, left, moved or changed its
    /// place in the stack: remapping re-sorts the whole space each time.
    /// True when it did.
    pub fn sync_space(&mut self) -> bool {
        let placements = self.desktop.placements();
        self.place_x11_windows(&placements);
        let target: Vec<(WindowId, Point<i32, Logical>)> = placements
            .into_iter()
            .filter(|p| self.windows.contains_key(&p.id))
            .map(|p| self.shown(p))
            .map(|p| {
                let (x, y) = decor::content_origin(p.frame, self.decor(p.id, p.framed));
                (p.id, Point::from((x.round() as i32, y.round() as i32)))
            })
            .collect();
        // A commit may have grown the window or given it a subsurface, which
        // must hear the outputs it is on.
        self.space_stale = true;
        if target == self.synced && self.space.elements().count() == target.len() + self.unmanaged.len() {
            return false;
        }
        let shown: HashSet<WindowId> = target.iter().map(|&(id, _)| id).collect();
        for (id, w) in &self.windows {
            if !shown.contains(id) {
                self.space.unmap_elem(w);
            }
        }
        for &(id, loc) in &target {
            // `target` keeps only windows that are in `windows`.
            let Some(window) = self.windows.get(&id) else {
                tracing::warn!(?id, "a placed window has no surface to map");
                continue;
            };
            self.space.map_element(window.clone(), loc, false);
        }
        self.synced = target;
        self.update_fractional_scale();
        true
    }

    pub fn surface_under(&self, pos: Point<f64, Logical>) -> Option<(WlSurface, Point<f64, Logical>)> {
        self.space.element_under(pos).and_then(|(window, loc)| {
            window
                .surface_under(pos - loc.to_f64(), WindowSurfaceType::ALL)
                .map(|(s, p)| (s, (p + loc).to_f64()))
        })
    }

    pub fn window_under(&self, pos: Point<f64, Logical>) -> Option<WindowId> {
        let (window, _) = self.space.element_under(pos)?;
        self.window_id(window.wl_surface()?.as_ref())
    }

    /// The point on an output: the pointer stays on the outputs' union
    /// and crosses where they touch.
    pub fn clamp_to_output(&self, p: Point<f64, Logical>) -> Point<f64, Logical> {
        let screens: Vec<Rect> = self.desktop.outputs().iter().map(|o| o.screen()).collect();
        nova_core::outputs::clamp_to(&screens, (p.x, p.y)).into()
    }
}

impl NovaState {
    /// A backend made an output at `screen` in the shared logical space.
    pub fn add_output(&mut self, output: Output, screen: Rect) -> OutputId {
        tracing::info!(output = %output.name(), x = screen.x, y = screen.y, w = screen.w, h = screen.h, "output added");
        let (id, fx) = self.wm.add_output(output, screen, &self.shell.theme().shell);
        self.run_effects(fx);
        self.wm.update_fractional_scale();
        self.tray_rescale();
        self.media_rescale();
        self.arrange_layers();
        self.resize_lock_surfaces();
        self.frame.redraw(Redraw::Windows);
        id
    }

    /// An output went away (unplugged): its windows move to another one,
    /// its layer surfaces and lock surface are closed, its captures stop.
    /// The backend withdraws its wl_output global.
    pub fn remove_output(&mut self, output: &Output) {
        let Some(id) = self.wm.head_of(output).map(|h| h.id) else { return };
        tracing::info!(output = %output.name(), "output removed");
        self.close_layers_on(output);
        self.lock.forget_output(output);
        self.capture_output_gone(id);
        let fx = self.wm.remove_output(output, &self.shell.theme().shell);
        self.run_effects(fx);
        self.shell.scenes_mut().retain(|(o, _)| *o != id);
        self.arrange_layers();
        self.own_frames_follow();
        // The pointer stays on what is left.
        self.input.set_pointer_pos(self.wm.clamp_to_output(self.input.pointer_pos()));
        self.repick_pointer();
        self.lock_frames_check();
        self.frame.redraw(Redraw::Windows);
    }

    /// An output's mode, scale or place changed: `screen` is where it is now.
    pub fn output_changed(&mut self, output: &Output, screen: Rect) {
        let fx = self.wm.move_output(output, screen, &self.shell.theme().shell);
        self.run_effects(fx);
        self.wm.update_fractional_scale();
        self.x11_scale_check();
        self.tray_rescale();
        self.media_rescale();
        self.arrange_layers();
        self.resize_lock_surfaces();
        self.own_frames_follow();
        self.input.set_pointer_pos(self.wm.clamp_to_output(self.input.pointer_pos()));
        self.frame.redraw(Redraw::Windows);
    }

    pub fn exec(&mut self, cmd: Command) {
        if crate::windows::motion::glides(&cmd) {
            self.gliding(|s| s.exec_now(cmd));
        } else {
            self.exec_now(cmd);
        }
    }

    fn exec_now(&mut self, cmd: Command) {
        let here = self.desk_here();
        let fx = self.wm.desktop.apply(cmd);
        self.desk_moved(here);
        self.run_effects(fx);
    }

    /// Run `cmds` with nothing animated: windows go where they say without
    /// gliding (not from another monitor, not across the desktop), and a
    /// desktop shown instead of another is just there, without sliding —
    /// for putting back what was (a window from the layout snapshot, a
    /// monitor showing the desktop it showed last time), which no hand of
    /// the user's set going.
    pub fn exec_still(&mut self, cmds: impl IntoIterator<Item = Command>) {
        for cmd in cmds {
            let (output, _) = self.desk_here();
            let fx = self.wm.desktop.apply(cmd);
            // Whichever monitor was active: its desktop stands where it is now.
            self.desk_still(output);
            self.desk_still(self.wm.desktop.active_output());
            self.run_effects(fx);
        }
    }

    /// Execute what the domain decided.
    pub fn run_effects(&mut self, fx: Vec<Effect>) {
        // Something of the layout changed: the snapshot follows once it settles.
        self.layout_effects(&fx);
        for effect in fx {
            match effect {
                Effect::Configure { id, size } => self.wm.configure(id, size),
                Effect::RequestClose(id) => {
                    self.window_close_asked(id);
                    let Some(w) = self.wm.windows.get(&id) else { continue };
                    if let Some(t) = w.toplevel() {
                        crate::programs::launch::end_terminal_session(t);
                        t.send_close();
                    } else if let Some(x11) = w.x11_surface() {
                        // WM_DELETE_WINDOW, or the window is destroyed when it has none.
                        if let Err(err) = x11.close() {
                            tracing::warn!(%err, "cannot close an X11 window");
                        }
                    }
                }
                Effect::FocusChanged(focus) => self.apply_focus(focus),
                Effect::Minimized { id, from } => self.window_minimized(id, from),
                Effect::Restored(id) => self.window_restored(id),
                Effect::Redraw => self.frame.redraw(Redraw::Windows),
                // A desktop a window has of its own shown or left: the dock hides or comes back.
                Effect::WorkspaceChanged(_) => {
                    self.dock_follow(std::time::Instant::now());
                    self.frame.redraw(Redraw::Windows);
                }
                // One added or gone: Alt and a number reach as many.
                Effect::DesksChanged(_) => self.rebuild_keymap(),
                Effect::TilingChanged { output, workspace } => self.tiling_changed(output, workspace),
                Effect::WentAside(id) => {
                    // By the app's name, as the top bar says it; else its title.
                    let app = nova_apps::app_name(self.wm.app_id(id));
                    let title = self.wm.desktop.window(id).map(|w| w.title.trim().to_owned()).unwrap_or_default();
                    let name = [app, title].into_iter().find(|n| !n.is_empty());
                    self.toast(aside_words(name.as_deref()));
                }
            }
        }
        self.wm.sync_space();
    }

    pub fn apply_focus(&mut self, focus: Option<WindowId>) {
        self.wm.set_activated(focus);
        // Focus moved to a window: a layer surface that had the keyboard on
        // demand gives it back. An exclusive one or the lock keeps it.
        self.layers.drop_focus();
        self.refresh_keyboard_focus();
        self.frame.redraw(Redraw::Windows);
    }
}

/// Area for windows between the top bar and the dock (the screen inset
/// on outputs without the dock's room), inside the `zone` other
/// programs' panels leave free (the whole output without them).
pub fn work_area(m: &ShellMetrics, zone: Rect, dock: bool) -> Rect {
    let bottom = if dock { m.work_area_bottom } else { m.screen_inset };
    Rect::new(
        zone.x + m.screen_inset,
        zone.y + m.work_area_top,
        (zone.w - 2.0 * m.screen_inset).max(1.0),
        (zone.h - m.work_area_top - bottom).max(1.0),
    )
}

/// What the toast says of a window that went over the tiles.
fn aside_words(title: Option<&str>) -> String {
    match title {
        Some(t) => format!("«{t}» не помещается в плитку — оставлено поверх"),
        None => "Окно не помещается в плитку — оставлено поверх".to_owned(),
    }
}

pub fn initial_configure_sent(t: &ToplevelSurface) -> bool {
    with_states(t.wl_surface(), |states| {
        states
            .data_map
            .get::<XdgToplevelSurfaceData>()
            .map(|d| d.lock().unwrap().initial_configure_sent)
            .unwrap_or(false)
    })
}

#[cfg(test)]
mod tests {
    use super::*;
    use smithay::output::{PhysicalProperties, Subpixel};

    fn output(name: &str) -> Output {
        Output::new(
            name.into(),
            PhysicalProperties { size: (0, 0).into(), subpixel: Subpixel::Unknown, make: "NovaOS".into(), model: "Test".into() },
        )
    }

    fn theme() -> nova_theme::Theme {
        nova_theme::Theme::load(concat!(env!("CARGO_MANIFEST_DIR"), "/../../design/tokens.json")).unwrap()
    }

    #[test]
    fn a_window_over_the_tiles_is_named_in_its_toast() {
        assert_eq!(aside_words(Some("Диски")), "«Диски» не помещается в плитку — оставлено поверх");
        assert_eq!(aside_words(None), "Окно не помещается в плитку — оставлено поверх");
    }

    #[test]
    fn desktops_follow_the_output_a_backend_makes() {
        let theme = theme();
        let m = &theme.shell;
        let mut wm = WindowManager::new(m, (1920.0, 1080.0));
        assert_eq!(wm.desktop.config().screen, Rect::new(0.0, 0.0, 1920.0, 1080.0));
        let (id, _) = wm.add_output(output("TEST-1"), Rect::new(0.0, 0.0, 1280.0, 800.0), m);
        assert_eq!(wm.desktop.config().screen, Rect::new(0.0, 0.0, 1280.0, 800.0));
        assert_eq!(wm.desktop.config().work_area, work_area(m, Rect::new(0.0, 0.0, 1280.0, 800.0), true));
        assert_eq!(wm.output_scale(id), 1.0);
        assert_eq!(wm.clamp_to_output((2000.0, -5.0).into()), (1279.0, 0.0).into(), "the pointer stays on the output");
        assert_eq!(wm.window_under((100.0, 100.0).into()), None);
    }

    #[test]
    fn the_space_is_refreshed_only_after_a_change() {
        let theme = theme();
        let m = &theme.shell;
        let mut wm = WindowManager::new(m, (1920.0, 1080.0));
        assert!(wm.refresh_space(false), "a new space is brought up to date once");
        assert!(!wm.refresh_space(false), "a wake for the pointer alone leaves it");
        let out = output("TEST-1");
        wm.add_output(out.clone(), Rect::new(0.0, 0.0, 1920.0, 1080.0), m);
        assert!(wm.refresh_space(false), "an output came");
        wm.sync_space();
        assert!(wm.refresh_space(false), "a window committed or was placed");
        assert!(wm.refresh_space(true), "a full redraw is pending");
        wm.move_output(&out, Rect::new(0.0, 0.0, 1280.0, 800.0), m);
        assert!(wm.refresh_space(false), "the output moved");
        wm.remove_output(&out, m);
        assert!(wm.refresh_space(false), "the output went");
        assert!(!wm.refresh_space(false));
    }

    #[test]
    fn the_primary_output_has_the_dock_and_hands_it_on() {
        let theme = theme();
        let m = &theme.shell;
        let mut wm = WindowManager::new(m, (1920.0, 1080.0));
        let (left, right) = (output("TEST-1"), output("TEST-2"));
        let (a, _) = wm.add_output(left.clone(), Rect::new(0.0, 0.0, 1920.0, 1080.0), m);
        let r = Rect::new(1920.0, 0.0, 1280.0, 1024.0);
        let (b, _) = wm.add_output(right, r, m);
        assert!(wm.head(a).unwrap().dock && !wm.head(b).unwrap().dock);
        let area = wm.desktop.output(b).unwrap().config().work_area;
        assert_eq!(area, work_area(m, r, false));
        assert!(area.y + area.h > r.h - m.work_area_bottom, "no room kept for a dock that is not there");
        assert_eq!(wm.clamp_to_output((5000.0, 2000.0).into()), (3199.0, 1023.0).into(), "the pointer stays on their union");
        wm.remove_output(&left, m);
        assert!(wm.head(b).unwrap().dock);
        assert_eq!(wm.desktop.output(b).unwrap().config().work_area, work_area(m, r, true));
    }

    #[test]
    fn exclusive_zones_shrink_the_work_area_and_maximized_windows_follow() {
        let theme = theme();
        let m = &theme.shell;
        let mut wm = WindowManager::new(m, (1920.0, 1080.0));
        let (out, _) = wm.add_output(output("TEST-1"), Rect::new(0.0, 0.0, 1920.0, 1080.0), m);
        let (id, _) = wm.desktop.open("foot", "foot", Some((800.0, 600.0)));
        wm.desktop.apply(Command::ToggleMaximize(id));
        let before = wm.desktop.frame(id).unwrap();
        // A 30 px panel along the top.
        let zone = Rect::new(0.0, 30.0, 1920.0, 1050.0);
        let fx = wm.set_zone(out, zone, m);
        let after = wm.desktop.frame(id).unwrap();
        assert_eq!(after.y, before.y + 30.0, "the window starts below the panel and NovaOS's top bar");
        assert_eq!(after.h, before.h - 30.0);
        assert!(fx.contains(&Effect::Configure { id, size: (after.w, after.h) }), "the client hears its new size");
        assert_eq!(wm.desktop.config().work_area, work_area(m, zone, true));
        assert!(wm.set_zone(out, zone, m).is_empty(), "the same zone again changes nothing");
    }

    #[test]
    fn a_dock_that_hides_leaves_its_room_to_windows() {
        let theme = theme();
        let m = &theme.shell;
        let mut wm = WindowManager::new(m, (1920.0, 1080.0)).keeping_dock_room(false);
        let screen = Rect::new(0.0, 0.0, 1920.0, 1080.0);
        let (out, _) = wm.add_output(output("TEST-1"), screen, m);
        assert_eq!(wm.desktop.config().work_area, work_area(m, screen, false), "hidden from the start");
        let (id, _) = wm.desktop.open("foot", "foot", Some((800.0, 600.0)));
        wm.desktop.apply(Command::ToggleMaximize(id));
        let tall = wm.desktop.frame(id).unwrap();
        assert_eq!(tall.y + tall.h, 1080.0 - m.screen_inset, "a maximized window reaches down to the screen inset");
        let fx = wm.set_dock_room(true, m);
        let short = wm.desktop.frame(id).unwrap();
        assert_eq!(short.y + short.h, 1080.0 - m.work_area_bottom, "and stops above a dock always there");
        assert!(fx.contains(&Effect::Configure { id, size: (short.w, short.h) }));
        assert!(wm.set_dock_room(true, m).is_empty(), "the same again changes nothing");
        // A zone change keeps to it.
        wm.set_dock_room(false, m);
        wm.set_zone(out, Rect::new(0.0, 30.0, 1920.0, 1050.0), m);
        assert_eq!(wm.desktop.config().work_area, work_area(m, Rect::new(0.0, 30.0, 1920.0, 1050.0), false));
    }
}
