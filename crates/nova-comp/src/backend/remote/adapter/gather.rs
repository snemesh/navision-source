// SPDX-License-Identifier: FSL-1.1-ALv2
// Copyright (c) 2026 Sergey Nemesh <snemesh@gmail.com>
//! What the adapter gathers from the compositor's state for the client:
//! each screen's scene as its monitor last drew it, with where the
//! windows' pixels go, the wallpaper, the pointer and the parts the client
//! draws itself ([`super::super::local`]). Read only: nothing here changes
//! the state.

use super::super::local::{gatherer, port, DockNow, LocalNow, LookNow, ORDER};
use super::super::{scene::Pointer, tree, windows::surface_id, Ctx};
use crate::{pointer::grabs::MoveGrab, state::NovaState};
use nova_core::{OutputId, WindowId};
use nova_remote_protocol::scene::{
    local::{AppLook, DockModel, Draws, Part, RecolorModel, RevealModel, Starting},
    Cursor, LayerPlace, Place, Wall,
};
use nova_paint::LayerSlot;
use smithay::reexports::wayland_server::protocol::wl_surface::WlSurface;
use smithay::wayland::seat::WaylandFocus;

/// The scenes of the client's screens (only `only`'s), each that may go
/// and changed ([`super::super::scene`]): as the monitor standing for it last drew.
pub(super) fn export(ctx: &Ctx, state: &NovaState, only: Option<&str>) {
    let (shown, draws, motion): (Vec<(String, String)>, _, _) = {
        let remote = ctx.remote.borrow();
        if !remote.windows.attached() {
            return;
        }
        let list = remote
            .screens
            .shown()
            .filter(|(screen, _)| only.is_none_or(|o| o == *screen) && remote.scenes.ready(screen))
            .map(|(screen, output)| (screen.to_string(), output.to_string()))
            .collect();
        (list, remote.draws, remote.drawn_motion)
    };
    // One pointer for every screen.
    let pointer = cursor(ctx, state);
    let at = std::time::Instant::now();
    let agent = state.input.pointer_pos();
    let mut out = Vec::new();
    for (screen, output) in shown {
        let Some(id) = state.wm.heads().iter().find(|h| h.output.name() == output).map(|h| h.id) else { continue };
        let Some(scene) = state.shell.scene(id) else { continue };
        let rect = state.wm.screen(id);
        // The halo round the agent's pointer, where this screen has it.
        let pos = (agent.x as f32 - rect.x, agent.y as f32 - rect.y);
        let halo = state.agent.halo_told().pointer(pos, at).filter(|_| draws.halo);
        let now = super::super::scene::Now {
            screen: &screen,
            size: (rect.w, rect.h),
            scale: state.wm.output_scale(id),
            prims: &scene.prims,
            wall: wall(state, id, draws.wall, draws.wall_change, at),
            places: places(ctx, state, id, &scene.prims),
            layers: if draws.layers { layers(ctx, state, id) } else { Vec::new() },
            cursor: pointer.clone(),
            local: local_now(state, id, scene, draws, motion),
            agent_pointer: halo.map(|h| nova_remote_protocol::scene::AgentPointer { pos: h.pos, event: h.event, ago_ms: h.ago_ms, left_ms: h.left_ms }),
        };
        ctx.remote.borrow_mut().scenes.frame(now, &mut out);
    }
    for msg in out {
        ctx.send(&msg, None);
    }
}

impl super::super::local::port::Shell for NovaState {
    fn place(&self, output: OutputId) -> (nova_anim::RectF, nova_anim::RectF) {
        let screen = self.wm.screen(output);
        (screen, self.wm.head(output).map_or(screen, |h| h.zone))
    }

    fn toast(&self) -> Option<&nova_shell_live::Toast> {
        self.shell.toast().as_ref()
    }

    fn bar(&self, output: OutputId) -> port::BarNow<'_> {
        let desktop = self.wm.desktop();
        let (clock, date) = crate::top_bar::clock::now();
        port::BarNow {
            windows: crate::render::window_infos(self, output, self.wm.screen(output)),
            workspaces: desktop.workspace_count(),
            active_workspace: desktop.output(output).map_or(0, |o| o.active_workspace()),
            own_desks: desktop.own_desks(output).into_iter().map(|(k, id)| (k, self.wm.app_id(id).to_owned())).collect(),
            game: self.game_view(),
            looks: self.shell.looks().all(),
            clock,
            date,
            layout: self.shell.layout_label(),
            agents: self.shell.agents().view(),
            tray: self.tray_shown(),
            pins: self.pins_view(),
            pin_drop: self.pins.drop(),
            music: self.music_view(),
            dev_build: crate::session::dev_build::on(),
            recording: self.screencast_seconds(),
            away: self.shell.dock_bar().bar_away(),
            focus: self.settings.focus_mode(),
        }
    }

    fn spinning(&self) -> Option<(u32, std::time::Duration)> {
        // With less motion ours stands, and so does the client's: it hears the angle.
        let agents = self.shell.agents();
        agents.spinning(std::time::Instant::now()).map(|d| (agents.spin_event(), d)).filter(|_| self.remote_draws().spin && self.settings.motion())
    }

    fn menus(&self, output: OutputId) -> port::MenusNow<'_> {
        let desktop = self.wm.desktop();
        let window_menu = self.window_menu_view();
        let windows = if window_menu.is_some() { crate::render::window_infos(self, output, self.wm.screen(output)) } else { Vec::new() };
        let pop = self.shell.pop();
        port::MenusNow {
            power: self.power_view(),
            window_menu,
            windows,
            workspaces: desktop.workspace_count(),
            active_workspace: desktop.output(output).map_or(0, |o| o.active_workspace()),
            looks: self.shell.looks().all(),
            pop: pop.as_ref().map(|p| (p.kind(), p.ring())),
            system: self.system_view(),
            agents: self.shell.agents().pop(),
            spinning: self.spinning(),
            music: self.music_view(),
            sliding: self.shell.sliding() == Some(nova_shell_ui::SliderKey::Volume),
            layout: self.shell.layout_label(),
            tray: self.tray_menu_view(output),
        }
    }

    fn control(&self, output: OutputId) -> Option<port::ControlNow<'_>> {
        let control = self.shell.control().as_ref().filter(|c| c.is_open())?;
        // Panels stay on the output they were opened on (`render::scene_elements`).
        if self.wm.heads().len() > 1 && self.shell.panel_output() != Some(output) {
            return None;
        }
        let (pill, panel) = self.control_rects();
        Some(port::ControlNow {
            system: self.system_view(),
            focus: self.settings.focus_mode(),
            night: self.settings.night(),
            autonomy: self.settings.autonomy(),
            screens: self.screens(),
            ring: control.ring(),
            sliding: self.shell.sliding(),
            sheet: control.sheet(),
            game: self.game_view(),
            pill,
            panel,
            motion: self.settings.motion(),
        })
    }

    fn command(&self, output: OutputId) -> port::CommandNow<'_> {
        let bar = self.shell.command();
        let here = self.wm.heads().len() <= 1 || self.shell.panel_output() == Some(output);
        let open = self.command_bar_view().filter(|_| here && bar.is_open()).map(|v| (v, bar.keys()));
        port::CommandNow { open, pill: self.command_pill(), motion: self.settings.motion(), launched: bar.launched() }
    }
    fn hud(&self, output: OutputId) -> Option<port::HudNow> {
        let hud = self.shell.hud().as_ref()?;
        let (look, _, _) = self.hud_view(std::time::Instant::now())?;
        Some(port::HudNow {
            look,
            kind: format!("{:?}", hud.kind()),
            touched: hud.touched(),
            top: nova_shell_ui::hud_top(&crate::render::window_infos(self, output, self.wm.screen(output))),
        })
    }

    fn windows(&self, output: OutputId) -> Option<port::WindowsNow> {
        if self.desk_shown(output).is_some() {
            return None;
        }
        let draws = self.remote_draws();
        let (flights, desktop) = (self.shell.flights(), self.wm.desktop());
        let in_model = |p: &nova_core::Placement| super::super::rest::in_model(flights, desktop, p.id, draws);
        let infos = crate::render::window_infos_where(self, output, self.wm.screen(output), &in_model);
        let others = crate::render::other_desks(self, output).filter(|_| draws.desks).collect();
        let rest = super::super::rest::Rest { wm: &self.wm, motion: &self.window_motion, dialogs: &self.dialogs, draws, look: self.settings.desk_look() };
        Some(rest.windows(output, infos, others, self.spark_works(), std::time::Instant::now()))
    }

    fn notice(&self, output: OutputId) -> Option<port::NoticeNow> {
        let view = self.notice_view()?;
        Some(port::NoticeNow {
            head: view.head,
            title: view.title.to_string(),
            task: view.task,
            text: view.text.to_string(),
            more: view.more,
            came: self.notice_came()?,
            top: nova_shell_ui::hud_top(&crate::render::window_infos(self, output, self.wm.screen(output))),
        })
    }

    fn shot(&self, output: OutputId, with: &mut dyn FnMut(&port::ShotNow<'_>)) {
        let name = self.wm.head(output).map(|h| h.output.name()).unwrap_or_default();
        let Some(view) = self.shot_view(output, std::time::Instant::now(), &name) else { return };
        let (screen, zone) = self.place(output);
        let (countdown, flash) = self.shot_started(output);
        with(&port::ShotNow {
            view,
            size: (screen.w, screen.h),
            zone: nova_anim::RectF::new(zone.x - screen.x, zone.y - screen.y, zone.w, zone.h),
            scale: self.wm.output_scale(output),
            countdown,
            flash,
            key: self.shot_key_press(),
            last_area: self.shot_last_area(output),
        });
    }

    fn password(&self) -> Option<port::PasswordNow<'_>> {
        let view = self.passwords.shown()?.view();
        Some(port::PasswordNow { view, key: self.input.presses().key_press() })
    }

    fn orb(&self, output: OutputId) -> port::OrbNow<'_> {
        let (screen, zone) = port::Shell::place(self, output);
        let zone = nova_anim::RectF::new(zone.x - screen.x, zone.y - screen.y, zone.w, zone.h);
        port::OrbNow { orb: self.voice.hud().orb(), zone, mac_keys: self.mac_layout() }
    }

    fn lock(&self, output: OutputId, with: &mut dyn FnMut(&port::LockNow<'_>)) {
        if !self.lock.hides_desktop() || !self.own_lock_shown() {
            return;
        }
        let screen = self.wm.screen(output);
        let (woke, shaken) = self.lock_moments();
        self.with_lock_view(std::time::Instant::now(), |view| {
            with(&port::LockNow {
                view: *view,
                size: (screen.w, screen.h),
                zone: nova_anim::RectF::new(0.0, 0.0, screen.w, screen.h),
                woke,
                shaken,
            })
        });
    }
}

/// What the client draws itself on `output` ([`super::super::local`]): the dock
/// as the shell laid it out ([`crate::render`] gathers the same for it),
/// the look, and the window the pointer drags with the motion drawn.
fn local_now<'a>(state: &'a NovaState, output: OutputId, scene: &nova_shell_ui::Scene, draws: Draws, motion: u32) -> LocalNow<'a> {
    let dock = scene.parts.dock.clone().filter(|_| draws.dock).map(|span| {
        let screen = state.wm.screen(output);
        let zone = state.wm.head(output).map_or(screen, |h| h.zone);
        let desktop = state.wm.desktop();
        let named = |id: WindowId| (id, state.wm.app_id(id).to_string());
        let windows: Vec<_> = crate::render::window_infos(state, output, screen).iter().map(|w| (w.id, w.app_id.clone())).collect();
        let minimized: Vec<_> = desktop.outputs().iter().flat_map(|o| desktop.minimized_on(o.id)).map(named).collect();
        let elsewhere = desktop.all_windows().filter(|id| !windows.iter().chain(&minimized).any(|(w, _)| w == id)).map(named).collect();
        let shown = (output, desktop.output(output).map_or(0, |o| o.active_workspace()));
        let starting = state.shell.starting().iter().filter(|s| s.slot() == shown);
        let starting = starting.map(|s| Starting { entry: format!("{:?}", s.entry()), secs: nova_anim::clock::span(s.since().elapsed()).as_secs_f32() });
        let looks = state.shell.looks().all();
        let away = state.shell.dock_bar().dock_away();
        let model = DockModel {
            zone: nova_anim::RectF::new(zone.x - screen.x, zone.y - screen.y, zone.w, zone.h),
            windows,
            minimized,
            elsewhere,
            looks: looks.iter().map(|l| AppLook { app_id: l.app_id.clone(), name: l.name.clone(), icon: None }).collect(),
            starting: starting.collect(),
            away: (away.way, away.alpha),
            toast: state.shell.toast().as_ref().and_then(|t| t.view(std::time::Instant::now())).is_some(),
            peak: state.magnify_peak(),
        };
        DockNow { span, model, icons: looks.iter().map(|l| l.icon.as_ref()).collect() }
    });
    // While locked the scene is the locked screen (`render::locked`) and
    // nothing else: no other part of the desktop shows on it.
    let locked = state.lock.hides_desktop();
    let parts: Vec<_> = ORDER
        .into_iter()
        .filter(|part| draws.asks(*part) && (!locked || *part == Part::Lock))
        .filter_map(|part| gatherer(part)(state, output, scene))
        .collect();
    let look = (dock.is_some() || !parts.is_empty()).then(|| LookNow {
        theme: state.shell.theme(),
        mode: state.shell.mode(),
        solid: state.settings.solid(),
        motion: state.settings.motion(),
        recolor: {
            let recolor = state.shell.recolor();
            recolor.going(std::time::Instant::now()).map(|(from, to, ago)| {
                (to, RecolorModel { from, event: recolor.event(), ago_ms: ago.as_millis().try_into().unwrap_or(u32::MAX) })
            })
        },
    });
    let moving = state.seat.get_pointer().filter(|_| draws.drag).and_then(|p| p.with_grab(|_, g| g.downcast_ref::<MoveGrab>().map(|m| m.id))).flatten();
    let moving = moving.and_then(|id| scene.parts.windows.iter().rev().find(|(w, _)| *w == id)).map(|(id, span)| (*id, span.clone(), motion));
    let screen = state.wm.screen(output);
    let reveal = state.reveal_told().filter(|_| draws.reveal).map(|(serial, origin, secs, ago)| RevealModel {
        serial,
        x: origin.x - screen.x,
        y: origin.y - screen.y,
        r0: origin.r0,
        secs,
        ago_ms: (ago * 1000.0) as u32,
    });
    LocalNow { draws, dock, look, moving, parts, reveal }
}

/// Where the pixels of each window of `prims` go on `output`, as the GL
/// path puts its surfaces (`render::content`): at the content's origin in
/// its frame, less the margin the app draws its own shadow in, scaled with
/// the window as it comes or goes.
fn places(ctx: &Ctx, state: &NovaState, output: OutputId, prims: &[nova_paint::Prim]) -> Vec<Place> {
    let infos = crate::render::window_infos(state, output, state.wm.screen(output));
    let radius = state.shell.theme().radius.outer;
    let remote = ctx.remote.borrow();
    let mut places = Vec::new();
    for prim in prims {
        let nova_paint::Prim::Content { window } = prim else { continue };
        let Some(info) = infos.iter().find(|i| i.id == *window && !i.picture) else { continue };
        let Some(w) = state.wm.window(*window) else { continue };
        let Some(root) = w.wl_surface().map(|s| s.into_owned()) else { continue };
        let geo = w.geometry();
        let decor = crate::windows::decor::Decor::of(info.decorated, info.strip.is_some());
        let (x, y) = crate::windows::decor::content_origin(info.frame, decor);
        let k = info.scale;
        // The root surface's origin: the content's, less the margin the app
        // draws its own shadow in; its popups and subsurfaces from there.
        let (ox, oy) = (x - geo.loc.x as f32 * k, y - geo.loc.y as f32 * k);
        for part in tree::parts(w) {
            let is_root = part.surface == root;
            let Some(surface) = (if is_root { Some(surface_id(*window)) } else { tree::named(&part.surface) }) else { continue };
            if !remote.surfaces.contains_key(&surface) {
                continue;
            }
            places.push(Place {
                window: *window,
                surface,
                rect: nova_anim::RectF::new(
                    ox + part.at.x as f32 * k,
                    oy + part.at.y as f32 * k,
                    part.size.w as f32 * k,
                    part.size.h as f32 * k,
                ),
                radius: if is_root && (info.decorated || info.dialog) { radius } else { 0.0 },
                alpha: info.alpha,
            });
        }
    }
    places
}

/// Where the layer surfaces the client has go on `output`: each slot's
/// surfaces, then its popups, bottom first, where the GL path draws them
/// (`render::layer_elements`).
fn layers(ctx: &Ctx, state: &NovaState, output: OutputId) -> Vec<LayerPlace> {
    use crate::windows::layers::{layer_origin, slot_layers};
    let Some(head) = state.wm.head(output) else { return Vec::new() };
    let map = smithay::desktop::layer_map_for_output(&head.output);
    let remote = ctx.remote.borrow();
    let mut places = Vec::new();
    for slot in [LayerSlot::Below, LayerSlot::Top, LayerSlot::Overlay] {
        let (surfaces, popups) = slot_layers(slot);
        let of = |kinds: &[smithay::wayland::shell::wlr_layer::Layer], parts: fn(&WlSurface) -> Vec<tree::Part>, places: &mut Vec<LayerPlace>| {
            for kind in kinds {
                for layer in map.layers_on(*kind) {
                    let Some(origin) = layer_origin(&map, layer) else { continue };
                    for part in parts(layer.wl_surface()) {
                        let Some(surface) = tree::named(&part.surface).filter(|s| remote.surfaces.contains_key(s)) else { continue };
                        let at = origin + part.at;
                        let rect = nova_anim::RectF::new(at.x as f32, at.y as f32, part.size.w as f32, part.size.h as f32);
                        places.push(LayerPlace { slot, surface, rect });
                    }
                }
            }
        };
        of(surfaces, tree::own, &mut places);
        of(popups, tree::popups, &mut places);
    }
    places
}

/// The desktop's wallpaper on `output`, as `render::wallpaper` draws it;
/// `None` where another program's wallpaper covers it. With `runs` the
/// client runs its clock: it is told what may move there; with `changes`
/// it dissolves a new one itself: it is told the change at `now`.
fn wall(state: &NovaState, output: OutputId, runs: bool, changes: bool, now: std::time::Instant) -> Option<Wall> {
    if state.wallpaper_covered_on(output) {
        return None;
    }
    let look = state.wallpaper_look();
    let ambient = state.shell.ambient();
    // Without dust the twinkle's time is left still: it changes nothing seen.
    let dust = state.settings.dust();
    let runs = if runs {
        let plan = state.ambient_awake(output);
        nova_remote_protocol::scene::Runs { twinkle: plan.twinkle, drift: plan.drift }
    } else {
        Default::default()
    };
    // An older client, which does not dissolve, is told no change.
    let (change, dissolving) = if changes { state.shell.dissolve().told(now) } else { Default::default() };
    let ago_ms = dissolving.map_or(0, |(_, ago)| u32::try_from(ago.as_millis()).unwrap_or(u32::MAX));
    let before = dissolving.map(|(look, _)| look);
    Some(Wall { look, phase: ambient.phase(), dust, time: if dust { ambient.time() } else { 0.0 }, runs, change, before, ago_ms })
}

/// The pointer's shape for the client's own cursor: a program's own
/// picture as its pixels ([`super::super::pointer`]), the arrow where they cannot go.
fn cursor(ctx: &Ctx, state: &NovaState) -> Pointer {
    use smithay::input::pointer::CursorImageStatus;
    match state.input.cursor_status() {
        CursorImageStatus::Hidden => Pointer::Shape(Cursor::Hidden),
        CursorImageStatus::Named(icon) => Pointer::Shape(Cursor::Named(icon.name().into())),
        CursorImageStatus::Surface(surface) => {
            ctx.remote.borrow_mut().pictures.of(surface).unwrap_or_else(|| Pointer::Shape(Cursor::Named("default".into())))
        }
    }
}

#[cfg(test)]
mod tests {
    // T51 and T49b(2): what the client's scene is gathered with. Gathering
    // needs the whole compositor's state, so its paths are read as written
    // (as in `adapter/mod.rs`); the rules they call are tested where they
    // are (`chrome::wallpaper`, `agent::hands::halo`).

    /// `file` before its tests.
    fn code(file: &'static str) -> &'static str {
        file.split("#[cfg(test)]").next().unwrap_or(file)
    }

    /// This file's text from `from` up to the next `until` after it.
    fn part(from: &str, until: &str) -> &'static str {
        let code = code(include_str!("gather.rs"));
        let start = code.find(from).unwrap_or_else(|| panic!("{from:?} is not in adapter/gather.rs"));
        let rest = &code[start..];
        let end = rest[from.len()..].find(until).map_or(rest.len(), |e| e + from.len());
        &rest[..end]
    }

    fn export() -> &'static str {
        part("pub(super) fn export(", "impl super::super::local::port::Shell")
    }

    fn scene() -> &'static str {
        code(include_str!("../scene.rs"))
    }

    #[test]
    fn t49b_lines_go_as_pictures_at_the_clients_scale() {
        // A line the Mac's bundle does not cover goes as its picture: at the
        // scale of the client's screen (its monitor's), not 1 — on Retina a
        // picture of 1 pixel per point is blurred.
        let export = export();
        assert!(export.contains("output_scale("), "each screen's scene is gathered with its monitor's scale, the client's screen's:\n{export}");
        let scene = scene();
        assert!(!scene.contains("const SCALE"), "backend/remote/scene.rs: a line's picture takes the screen's scale, not a constant");
        assert!(!scene.contains("style, SCALE)"), "backend/remote/scene.rs: the picture is rastered at the screen's scale");
    }

    #[test]
    fn t51_the_wall_tells_the_change_the_look_before_and_its_time() {
        let wall = part("fn wall(", "\n}\n");
        assert!(wall.contains("told("), "the wallpaper's change, the look before it and its time come from the dissolve (`Dissolve::told`):\n{wall}");
        assert!(!wall.contains("change: 0") && !wall.contains("before: None"), "Wall.change and Wall.before are not left at none:\n{wall}");
        // An older client, which does not dissolve, sees the wallpaper as before.
        assert!(format!("{}{wall}", export()).contains("wall_change"), "the change goes to a client that asks for it (`Draws::wall_change`)");
    }

    #[test]
    fn t51_the_frame_carries_the_agents_pointer() {
        let export = export();
        assert!(export.contains("agent_pointer"), "the agent's pointer is gathered (`hands::halo::Told::pointer`):\n{export}");
        assert!(export.contains(".halo"), "only for a client that draws the halo itself (`Draws::halo`):\n{export}");
        assert!(!scene().contains("agent_pointer: None"), "backend/remote/scene.rs: the frame carries the pointer gathered, not none");
    }

    #[test]
    fn t58_the_frame_gathers_the_layers_as_the_gl_path_stacks_them() {
        // Monitoring's widgets and other programs' panels match the
        // server's own picture: each slot's surfaces in the order and at
        // the place the GL path draws them (`render::layer_elements`).
        let export = export();
        assert!(export.contains("layers:"), "each screen's scene says where its layer surfaces go (`Now::layers`):\n{export}");
        assert!(!export.contains("layers: Vec::new()"), "the layers are gathered, not left at none:\n{export}");
        let file = code(include_str!("gather.rs"));
        assert!(file.contains("slot_layers("), "each slot's layers as the GL path stacks them (`windows::layers::slot_layers`)");
        assert!(file.contains("layer_origin("), "each surface where the GL path puts it (`windows::layers::layer_origin`)");
    }
}
