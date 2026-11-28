// SPDX-License-Identifier: FSL-1.1-ALv2
// Copyright (c) 2026 Sergey Nemesh <snemesh@gmail.com>
//! The shell's menus and popovers, drawn by the client
//! (`nova_remote_protocol::scene::local::menus`): what each shows comes
//! from the server as its model, how it moves is this side's. A menu that
//! opens grows in and one that closes fades out on this clock (the
//! compositor's own [`Menus`] springs), the line under this pointer lights
//! up and a glass button held down glows at once ([`Presses`]), with no
//! round trip. The agents' popover's rings turn here on this clock from
//! how long the server says they have turned, once a run of them
//! (`AgentsModel::spin_event`), on the ring the bar turns too ([`Ring`]).
//! Each is laid out with the shell's own code
//! ([`nova_shell_ui::build_menu`]), so it looks as the server's would.
//!
//! The server keeps its own menus at rest, laid out as here at rest: their
//! hits are where this side's are (a menu's hits do not move as it grows
//! in), so a click goes where it was made. At rest nothing here asks for a
//! frame.

use super::dock::BitmapOf;
use super::parts::{told, Drawn, Ring};
use nova_paint::press::share;
use nova_paint::{Bitmap, Measure, Presses, Prim};
use nova_remote_protocol::scene::local::menus::{self as wire, MenuModel, MenusModel, PopWhich, PowerPick};
use nova_remote_protocol::scene::local::{Look, Model};
use nova_shell_live::menus::Menus;
use nova_shell_ui::{
    build_leaving, build_menu, highlights, pressable, Action, AgentsPop, AgentsService, AgentsView, AppLook, Hit, MenuKind, MusicView, PopKind, PopView,
    PowerAction, PowerView, Pressed, Scene, ShellInput, TrayMenuView, WinInfo, WindowMenuView,
};
use std::time::Instant;

/// The menus of the screen as this side has them.
#[derive(Debug)]
pub struct LocalMenus {
    /// What the server last said they show.
    model: Option<MenusModel>,
    /// The server's «Меньше движения» is off, as the look last said (told
    /// before the first step, [`Drawn::told_motion`]).
    motion: bool,
    /// Coming in and going.
    ways: Menus<()>,
    /// The pointer on the screen; none off the window or off the menus.
    pointer: Option<(f32, f32)>,
    /// Glass buttons held down or springing back.
    glows: Presses<Action>,
    /// The agents' popover's rings, the bar's ring too: they turn here
    /// while the server says how long they have turned; at rest they
    /// stand where its model says.
    ring: Ring,
    /// The last layout of each open menu: where the pointer lights it up,
    /// and what one that closes fades out from.
    laid: Vec<(MenuKind, Scene)>,
}

impl Default for LocalMenus {
    fn default() -> Self {
        Self {
            model: None,
            motion: true,
            ways: Menus::default(),
            pointer: None,
            glows: Presses::default(),
            ring: Ring::default(),
            laid: Vec::new(),
        }
    }
}

/// A frame's menus laid out here: those that closed, fading, and each open one.
#[derive(Debug, Default, PartialEq)]
struct Laid {
    leaving: Vec<Prim>,
    open: Vec<Vec<Prim>>,
}

impl Drawn for LocalMenus {
    fn ring(&mut self, ring: &Ring) {
        self.ring = ring.clone();
    }

    fn told_motion(&mut self, motion: bool) {
        self.motion = motion;
    }

    fn model(&mut self, model: Model, now: Instant) {
        if let Model::Menus(model) = model {
            // The run that turns goes on from where it is: told again, it
            // does not jump; a new one turns from its own start. Closing
            // the popover leaves the ring to the bar.
            match spinning(&model) {
                Some((run, ms)) => told(&self.ring, run, ms, now),
                None => {
                    let mut ring = self.ring.get();
                    match standing(&model) {
                        // With less motion the server tells where its rings
                        // stand: the bar's stands there too.
                        Some(angle) => ring.standing = Some(angle),
                        // A server that names no run (0): the next it tells is heard anew.
                        None => ring.run = ring.run.filter(|&run| run != 0),
                    }
                    self.ring.set(ring);
                }
            }
            self.model = Some(model);
        }
    }

    /// Those that closed as they fade, under the open ones in order, as the shell draws them.
    fn prims(&mut self, look: &Look, m: &mut dyn Measure, bitmap_of: &mut BitmapOf, _now: Instant) -> Vec<Prim> {
        let Laid { mut leaving, open } = self.lay_out(look, m, bitmap_of);
        leaving.extend(open.into_iter().flatten());
        leaving
    }

    fn step(&mut self, now: Instant) -> bool {
        let open: Vec<MenuKind> = self.open().collect();
        let laid = &self.laid;
        let drawn = |kind| laid.iter().find(|(k, _)| *k == kind).and_then(|(_, s)| s.menus.first().map(|d| ((), d.leaving(s))));
        let moving = self.ways.step(&open, drawn, now, self.motion);
        let shown = |a: &Action| self.laid.iter().any(|(_, s)| s.hits.iter().any(|h| h.action == *a));
        let pressing = self.glows.tick(now, shown);
        // The rings turn while they do, as the compositor's do, and stand with less motion.
        let mut ring = self.ring.get();
        // A step at a time: `next` names the next one, no frame between them.
        if self.motion && self.turning() {
            ring.spin.step(now);
            self.ring.set(ring);
        }
        moving | pressing
    }

    fn next(&self, _now: Instant) -> Option<Instant> {
        (self.motion && self.turning()).then(|| self.ring.get().spin.next()).flatten()
    }

    /// Every menu closes on a click beside it, so while one is open it
    /// takes the pointer everywhere and nothing under it lights up.
    fn takes_pointer(&self, _at: (f32, f32)) -> bool {
        self.laid.iter().any(|(_, s)| !s.hits.is_empty())
    }

    fn pointer(&mut self, at: Option<(f32, f32)>, now: Instant) -> bool {
        let before = self.hover();
        self.pointer = at;
        let hover = self.hover();
        let mut changed = hover != before;
        if self.glows.held().is_some() {
            let on = hover.filter(|h| Some(&h.action) == self.glows.held()).zip(at).map(|(h, at)| share(h.rect, at));
            changed |= self.glows.over(on, now, self.motion);
        }
        changed
    }

    /// A glass button under the pointer goes in; the press lands on the
    /// server where it is made (its menus rest where these do at rest).
    fn click(&mut self, at: (f32, f32), now: Instant) -> Option<(f32, f32)> {
        self.pointer = Some(at);
        if let Some(hit) = self.hover().filter(|h| pressable(&h.action)) {
            self.glows.press(hit.action.clone(), share(hit.rect, at), now, self.motion);
        }
        None
    }

    fn release(&mut self, now: Instant) -> bool {
        self.glows.release(now, self.motion).is_some()
    }

    #[cfg(test)]
    fn laid(&self) -> &Scene {
        static NONE: std::sync::OnceLock<Scene> = std::sync::OnceLock::new();
        self.laid.last().map_or_else(|| NONE.get_or_init(Scene::default), |(_, s)| s)
    }
}

impl LocalMenus {
    /// The menus laid out for now, in `look`; `bitmap_of` gives a picture
    /// the client has. Nothing before the server said what they show.
    fn lay_out(&mut self, look: &Look, m: &mut dyn Measure, bitmap_of: &mut BitmapOf) -> Laid {
        self.motion = look.motion;
        let Some(model) = self.model.as_ref() else {
            self.laid.clear();
            return Laid::default();
        };
        let hover = self.hover();
        let pressed: Vec<Pressed> = self.glows.view().into_iter().map(|(action, press)| Pressed { action, press, by_key: false }).collect();
        let pointer = self.pointer.unwrap_or((0.0, 0.0));
        let ring = self.turning().then(|| self.ring.get().spin.angle());
        let base = Base { look, size: model.size, zone: model.zone, poses: self.ways.poses(), hover: hover.as_ref(), pointer, pressed: &pressed, ring };
        let mut laid = Vec::new();
        let mut out = Laid::default();
        for menu in &model.open {
            let kind = kind(menu.kind());
            let scene = lay(&base, kind, menu, m, bitmap_of);
            out.open.push(scene.prims.clone());
            laid.push((kind, scene));
        }
        let leaving = self.ways.leaving(());
        if !leaving.is_empty() {
            out.leaving = build_leaving(&ShellInput { leaving: &leaving, ..base.input() });
        }
        self.laid = laid;
        out
    }

    /// Whether the agents' popover's rings turn here: the server said how
    /// long they have turned.
    fn turning(&self) -> bool {
        self.model.as_ref().is_some_and(|m| spinning(m).is_some()) && self.ring.get().spin.turning()
    }

    fn open(&self) -> impl Iterator<Item = MenuKind> + '_ {
        self.model.iter().flat_map(|m| m.open.iter().map(|o| kind(o.kind())))
    }

    /// The line under the pointer, when it is one that lights up: the
    /// topmost menu's hit there decides.
    fn hover(&self) -> Option<Hit> {
        let (x, y) = self.pointer?;
        let hit = self.laid.iter().rev().find_map(|(_, s)| s.top_hit(x, y))?;
        highlights(&hit.action).then(|| hit.clone())
    }
}

/// What every menu of a frame is laid out with.
struct Base<'a> {
    look: &'a Look,
    size: (f32, f32),
    zone: nova_anim::RectF,
    poses: &'a [(MenuKind, nova_shell_ui::Appear)],
    hover: Option<&'a Hit>,
    pointer: (f32, f32),
    pressed: &'a [Pressed],
    /// The angle of the agents' rings turning here; none: as the model says.
    ring: Option<u16>,
}

impl<'a> Base<'a> {
    fn input(&self) -> ShellInput<'a> {
        let look = self.look;
        ShellInput {
            blur: look.blur,
            menus: self.poses,
            hover: self.hover,
            pointer: self.pointer,
            pressed: self.pressed,
            ..ShellInput::bare(self.size, self.zone, &look.theme, look.mode, look.solid)
        }
    }
}

/// Menu `kind` of `model`, laid out as the server's shell lays it out.
fn lay(base: &Base, kind: MenuKind, model: &MenuModel, m: &mut dyn Measure, bitmap_of: &mut BitmapOf) -> Scene {
    let mut input = base.input();
    match model {
        MenuModel::Power(p) => {
            input.power = Some(power(p));
            build_menu(&input, kind, None, m)
        }
        MenuModel::Window(w) => {
            let windows: Vec<WinInfo> = w.window.iter().map(menu_window).collect();
            let look = |l: &nova_remote_protocol::scene::local::AppLook| {
                let icon = l.icon.as_ref().and_then(&mut *bitmap_of);
                AppLook { app_id: l.app_id.clone(), name: l.name.clone(), icon }
            };
            let looks: Vec<AppLook> = w.looks.iter().map(look).collect();
            input.windows = &windows;
            input.looks = &looks;
            input.workspaces = w.workspaces as usize;
            input.active_workspace = w.active_workspace as usize;
            input.window_menu = Some(WindowMenuView {
                window: w.window.as_ref().map(|w| w.id),
                tile_keys: &w.tile_keys,
                ask_keys: &w.ask_keys,
                layout: &w.layout,
                tiled: w.tiled,
                pinned: w.pinned,
            });
            build_menu(&input, kind, None, m)
        }
        MenuModel::Pop(p) => {
            let pictures = p.music.as_ref().map(|music| (music.cover.as_ref().and_then(&mut *bitmap_of), music.thumb.as_ref().and_then(&mut *bitmap_of)));
            let music = p.music.as_ref().zip(pictures.as_ref()).map(|(music, (cover, thumb))| music_view(music, cover.as_ref(), thumb.as_ref()));
            input.layout = &p.layout;
            input.music = music;
            input.pop = Some(PopView {
                kind: pop_kind(p.which),
                system: &p.system,
                agents: agents(&p.agents, base.ring),
                music,
                ring: p.ring.map(|r| r as usize),
                sliding: p.sliding,
            });
            build_menu(&input, kind, None, m)
        }
        MenuModel::Tray(t) => {
            input.tray_menu = Some(TrayMenuView { item: t.item, pin: t.pin.map(|p| p as usize), menu: &t.menu, open: &t.open });
            build_menu(&input, kind, t.anchor, m)
        }
    }
}

fn power(p: &wire::PowerModel) -> PowerView<'_> {
    PowerView {
        name: &p.name,
        account: &p.account,
        can_restart: p.can_restart,
        confirm: p.confirm.map(power_action),
        error: &p.error,
        pending: p.pending.map(|n| n as usize),
        // The wire model does not carry whose restart waits: shown as the user's.
        pending_update: false,
        working: p.working as usize,
        local_claude: p.local_claude as usize,
        reopen: &p.reopen,
        // The Mac's desk is `nova-remote attach`'s: quitting it is restarting it.
        quit_restarts: true,
    }
}

/// Where the agents' rings stand, as the server said: in its agents'
/// popover, when it is open and tells no time.
fn standing(model: &MenusModel) -> Option<u16> {
    model.open.iter().find_map(|m| match m {
        MenuModel::Pop(p) if p.which == PopWhich::Agents && p.agents.spinning_ms.is_none() => Some(p.agents.spin),
        _ => None,
    })
}

/// Which run of the agents' rings this is and how long they have turned,
/// as the server said: in its agents' popover, when it is open.
fn spinning(model: &MenusModel) -> Option<(u32, u32)> {
    model.open.iter().find_map(|m| match m {
        MenuModel::Pop(p) if p.which == PopWhich::Agents => p.agents.spinning_ms.map(|ms| (p.agents.spin_event, ms)),
        _ => None,
    })
}

/// The agents' popover's view; `ring`: the angle its rings turn to here.
fn agents(a: &wire::AgentsModel, ring: Option<u16>) -> AgentsPop<'_> {
    let service = match a.service {
        wire::AgentsState::Running => AgentsService::Running,
        wire::AgentsState::Down => AgentsService::Down,
        wire::AgentsState::Restarting => AgentsService::Restarting,
    };
    let view = AgentsView {
        count: a.count as usize,
        busy: a.busy,
        spin: ring.unwrap_or(a.spin),
        service,
        sessions: a.sessions as usize,
        working: a.working as usize,
        waiting: a.waiting as usize,
        lent: 0,
    };
    AgentsPop { view, confirm: a.confirm, error: &a.error }
}

fn music_view<'a>(m: &'a wire::MusicModel, cover: Option<&'a Bitmap>, thumb: Option<&'a Bitmap>) -> MusicView<'a> {
    MusicView { player: &m.player, players: &m.players, position: m.position, volume: m.volume, cover, thumb, open: m.open }
}

/// The shell's kind of a menu of the wire.
fn kind(k: wire::MenuKind) -> MenuKind {
    match k {
        wire::MenuKind::Pop => MenuKind::Pop,
        wire::MenuKind::Power => MenuKind::Power,
        wire::MenuKind::Window => MenuKind::Window,
        wire::MenuKind::Tray => MenuKind::Tray,
    }
}

fn pop_kind(w: PopWhich) -> PopKind {
    match w {
        PopWhich::Agents => PopKind::Agents,
        PopWhich::Wifi => PopKind::Wifi,
        PopWhich::Sound => PopKind::Sound,
        PopWhich::Music => PopKind::Music,
    }
}

fn power_action(p: PowerPick) -> PowerAction {
    match p {
        PowerPick::RestartShell => PowerAction::RestartShell,
        PowerPick::RestartWhenIdle => PowerAction::RestartWhenIdle,
        PowerPick::ExitToConsole => PowerAction::ExitToConsole,
        PowerPick::Reboot => PowerAction::Reboot,
        PowerPick::PowerOff => PowerAction::PowerOff,
    }
}

/// The window a window menu is about, as its head reads it.
fn menu_window(w: &wire::MenuWindow) -> WinInfo {
    let none = nova_anim::RectF::new(0.0, 0.0, 0.0, 0.0);
    WinInfo {
        id: w.id,
        frame: none,
        title: w.title.clone(),
        app_id: w.app_id.clone(),
        focused: true,
        maximized: w.maximized,
        fullscreen: false,
        decorated: false,
        strip: None,
        clear: false,
        shadow: false,
        input: none,
        dialog: false,
        alpha: 1.0,
        shade: 0.0,
        scale: 1.0,
        lit: 0.0,
        picture: false,
        spark: None,
        tabs: Vec::new(),
        tab_drop: None,
    }
}

#[cfg(test)]
mod tests;
