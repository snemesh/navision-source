// SPDX-License-Identifier: FSL-1.1-ALv2
// Copyright (c) 2026 Sergey Nemesh <snemesh@gmail.com>
//! Where the remote backend meets the compositor's state, and the only
//! module of it that does: its side of [`Backend`] (everything the
//! headless backend underneath does, plus a window's commits sent to the
//! client and its frame callbacks held until the client showed them), and
//! what the daemon says done to the session; what it reads off the state
//! for the client's scenes is [`gather`]. The other modules are the rules
//! and the plumbing, each with a narrow port.

mod gather;

use super::{flow, input::Act, link, linger, tree, windows::surface_id, Ctx, Remote};
use crate::{backend::Backend, ipc::Plug, outputs::control::Monitor, render::Chrome, state::NovaState, Options};
use gather::export;
use nova_core::{OutputId, WindowId};
use nova_remote_feed::{ToCompositor, ToDaemon};
use nova_remote_protocol::{
    scene::{self, local::Draws},
    surface::{SurfaceId, ToServer},
    wire,
};
use smithay::{
    backend::{
        input::KeyState,
        renderer::gles::GlesRenderer,
    },
    input::keyboard::Keycode,
    desktop::{layer_map_for_output, WindowSurfaceType},
    reexports::{
        calloop::{channel, EventLoop, PostAction},
        wayland_server::protocol::wl_surface::WlSurface,
    },
};
use std::{cell::RefCell, os::unix::net::UnixStream, rc::Rc, time::Duration};


pub fn init(event_loop: &mut EventLoop<'static, NovaState>, state: &mut NovaState, opts: &Options) -> anyhow::Result<()> {
    // Not a monitor's GPU: no virtual machine's glass or pacing here, even
    // inside one ([`nova_render::gpu::decide_device`]).
    nova_render::gpu::decide_device(None);
    super::super::headless::init(event_loop, state, opts)?;
    let inner = state.backend.take().ok_or_else(|| anyhow::anyhow!("the headless backend did not start"))?;
    let handle = event_loop.handle();
    let (copied_tx, copies) = channel::channel::<super::copy::Copied>();
    let (gone, gones) = channel::channel::<SurfaceId>();
    let ctx = Ctx { remote: Rc::new(RefCell::new(Remote::new(copied_tx, gone))), inner };
    let c = ctx.clone();
    handle
        .insert_source(copies, move |event, _, state| {
            if let channel::Event::Msg(done) = event {
                if let Some(id) = flow::copied(&c, done) {
                    release(state, id);
                }
            }
        })
        .map_err(|e| anyhow::anyhow!("event source: {}", e.error))?;
    let c = ctx.clone();
    handle
        .insert_source(gones, move |event, _, state| {
            if let channel::Event::Msg(id) = event {
                flow::gone(&c, id);
                linger::check(&c, state);
            }
        })
        .map_err(|e| anyhow::anyhow!("event source: {}", e.error))?;
    state.backend = Some(Rc::new(Adapter { ctx: ctx.clone() }));
    crate::handlers::remote_scene::global::<NovaState>(&state.dh);
    let path = nova_remote_feed::socket_path(Some(&state.socket_name));
    let c = ctx.clone();
    link::listen(&handle, &path, move |state: &mut NovaState, stream| connected(&c, state, stream))?;
    tracing::info!(feed = %path.display(), "remote: waiting for nova-remoted");
    ctx.remote.borrow_mut().linger = linger::Linger::new(opts.linger);
    linger::check(&ctx, state);
    Ok(())
}

pub(super) struct Adapter {
    pub ctx: Ctx,
}

impl Backend for Adapter {
    fn draw(&self, state: &mut NovaState) {
        self.ctx.inner.draw(state);
        lock(&self.ctx, state);
        let mut remote = self.ctx.remote.borrow_mut();
        // Input is taken between draws: what is drawn now has every motion so far.
        remote.drawn_motion = remote.motion;
        drop(remote);
        export(&self.ctx, state, None);
    }

    fn client_draws_dock(&self) -> bool {
        // Asked while the shell is laid out, with nothing of the remote side borrowed.
        self.ctx.remote.try_borrow().is_ok_and(|r| r.windows.attached() && r.draws.dock)
    }

    fn client_draws(&self, part: nova_remote_protocol::scene::local::Part) -> bool {
        // Asked while the shell is laid out, with nothing of the remote side borrowed.
        self.ctx.remote.try_borrow().is_ok_and(|r| r.windows.attached() && r.draws.asks(part))
    }

    fn remote_draws(&self) -> Draws {
        self.ctx.remote.try_borrow().ok().filter(|r| r.windows.attached()).map(|r| r.draws).unwrap_or_default()
    }

    fn client_runs_wall(&self) -> bool {
        self.ctx.remote.try_borrow().is_ok_and(|r| r.windows.attached() && r.draws.wall)
    }

    fn client_draws_halo(&self) -> bool {
        self.ctx.remote.try_borrow().is_ok_and(|r| r.windows.attached() && r.draws.halo)
    }

    fn quit_restarts(&self) -> bool {
        // A desk `nova-remote attach` started has no console to quit to.
        self.ctx.remote.try_borrow().is_ok_and(|r| r.linger.lingers())
    }

    fn finish_captures(&self, state: &mut NovaState) {
        self.ctx.inner.finish_captures(state);
    }

    fn plug(&self, state: &mut NovaState, plug: Plug) -> Result<(), String> {
        self.ctx.inner.plug(state, plug)
    }

    fn virtual_input(&self) -> bool {
        self.ctx.inner.virtual_input()
    }

    fn monitors(&self) -> Vec<Monitor> {
        self.ctx.inner.monitors()
    }

    fn reconfigure(&self, state: &mut NovaState, output: &str) -> Result<(), String> {
        self.ctx.inner.reconfigure(state, output)
    }

    fn offscreen(&self, output: OutputId, draw: &mut dyn FnMut(&mut GlesRenderer, &mut Chrome, f64)) {
        self.ctx.inner.offscreen(output, draw);
    }

    fn read_back(&self, state: &mut NovaState, output: OutputId, done: crate::backend::ReadBack) -> Result<(), String> {
        self.ctx.inner.read_back(state, output, done)
    }

    fn committed(&self, state: &mut NovaState, surface: &WlSurface) {
        self.ctx.inner.committed(state, surface);
        let root = tree::root_of(surface);
        // A window's tree, or a layer surface's (a panel, Monitoring's
        // widgets) for a client that draws layers: named as tree::name says.
        let (id, parts) = match state.wm.window_id(&root) {
            Some(window) => {
                let Some(w) = state.wm.window(window) else { return };
                (surface_id(window), tree::parts(w).into_iter().map(|p| (p.surface.clone(), tree::name(&p.surface, window, p.surface == root))).collect())
            }
            None => {
                // Kept with no client too, as a window is: the next client
                // that draws layers gets it at once. One that unmapped is no
                // longer in the map: gone below.
                let unasked = self.ctx.remote.try_borrow().is_ok_and(|r| r.windows.attached() && !r.draws.layers);
                if unasked || !(is_layer(state, &root) || tree::in_layer(&root)) {
                    return;
                }
                let mut parts = tree::own(&root);
                parts.extend(tree::popups(&root));
                (tree::own_name(&root), parts.into_iter().map(|p| (p.surface.clone(), tree::own_name(&p.surface))).collect())
            }
        };
        tree::note_root(&root, id);
        let mut named: Vec<(WlSurface, SurfaceId)> = parts;
        if !named.iter().any(|(s, _)| s == surface) {
            // It shows nothing now (unmapped): gone, if the client had it.
            let name = if *surface == root { Some(id) } else { tree::named(surface) };
            named.extend(name.map(|n| (surface.clone(), n)));
        }
        // A program draws behind the lock before the shell's next draw.
        lock(&self.ctx, state);
        let older = self.ctx.scene_commit(&root, surface, id, &mut named);
        flow::committed::<NovaState>(&self.ctx, &named);
        self.ctx.tell();
        if older {
            release(state, id);
        }
    }

    fn holds_frames(&self, surface: &WlSurface) -> bool {
        // Called while a frame's callbacks go out, with the state borrowed
        // elsewhere: the window or layer is found by the surface's own data.
        let Ok(remote) = self.ctx.remote.try_borrow() else { return false };
        tree::root_name(surface).is_some_and(|id| remote.windows.held(id))
    }
}

/// Whether `root` is a layer surface on one of the outputs.
fn is_layer(state: &NovaState, root: &WlSurface) -> bool {
    state.wm.heads().iter().any(|h| layer_map_for_output(&h.output).layer_for_surface(root, WindowSurfaceType::TOPLEVEL).is_some())
}

/// Surface `id` may draw again: its window's or its layer surface's frame
/// callbacks, now. A popup or subsurface hears them with its root.
fn release(state: &mut NovaState, id: SurfaceId) {
    if !tree::is_root(id) {
        for head in state.wm.heads() {
            let layer = layer_map_for_output(&head.output).layers().find(|l| tree::named(l.wl_surface()) == Some(id)).cloned();
            if let Some(layer) = layer {
                let output = head.output.clone();
                layer.send_frame(&output, state.start.elapsed(), Some(Duration::ZERO), |_, _| Some(output.clone()));
            }
        }
        return;
    }
    let Some(window) = state.wm.window(WindowId(id.0)).cloned() else { return };
    let output = state.wm.space().outputs_for_element(&window).into_iter().next().or_else(|| state.wm.space().outputs().next().cloned());
    let Some(output) = output else { return };
    window.send_frame(&output, state.start.elapsed(), Some(Duration::ZERO), |_, _| Some(output.clone()));
    // Sizes that waited for a frame go out with it, as after a drawn frame.
    state.send_due_sizes();
}

/// The rules hear whether the session is locked: nothing of the windows
/// goes while it is; unlocked, the shown windows are copied now, whole.
fn lock(ctx: &Ctx, state: &NovaState) {
    let start = ctx.remote.borrow_mut().windows.lock(state.lock.hides_desktop());
    for id in start {
        flow::begin(ctx, id);
    }
    ctx.tell();
}

/// A daemon connected: it replaces the last, and hears whose session this is.
fn connected(ctx: &Ctx, state: &mut NovaState, stream: UnixStream) {
    let stream = Rc::new(stream);
    let c = ctx.clone();
    let Some(token) = link::watch(&state.loop_handle, stream.clone(), move |state: &mut NovaState, ready| serve(&c, state, ready)) else { return };
    let old = ctx.remote.borrow_mut().link.connected(stream, token);
    ctx.remote.borrow_mut().scenes.new_daemon();
    if let Some(old) = old {
        tracing::info!("remote: a new nova-remoted replaces the last");
        state.loop_handle.remove(old);
        ctx.detach();
        // The last one's client goes with it: what it held lets go.
        state.shot_let_go();
    }
    tracing::info!("remote: nova-remoted connected");
    let name = std::fs::read_to_string("/proc/sys/kernel/hostname").map(|h| h.trim().to_string()).unwrap_or_default();
    ctx.send(&ToDaemon::Session { name, build: env!("CARGO_PKG_VERSION").into(), offers: super::input::OFFERS }, None);
}

/// The daemon's socket woke the loop.
fn serve(ctx: &Ctx, state: &mut NovaState, ready: smithay::reexports::calloop::Readiness) -> PostAction {
    let served = ctx.remote.borrow_mut().link.serve(ready);
    for msg in served.heard {
        hear(ctx, state, msg);
    }
    if !served.closed {
        return PostAction::Continue;
    }
    tracing::info!("remote: nova-remoted went away; windows wait for the next client");
    ctx.detach();
    state.shot_let_go();
    linger::check(ctx, state);
    PostAction::Remove
}

/// What `client` draws and moves itself: what it asks for, but only what
/// does not move if it was built from other motion code than this
/// compositor (`Peer::draws_to_leave`): it would move the parts with other
/// springs than ours, so they come in frames. An older client that does
/// not say keeps all it asks for.
fn leave_to(client: &nova_remote_protocol::hello::Peer) -> nova_remote_protocol::scene::local::Draws {
    use nova_remote_protocol::hello::{MotionCode, MOTION};
    match client.motion_code() {
        MotionCode::Same => {}
        MotionCode::Other => tracing::warn!(
            host = %client.host, build = %client.build, client = %client.motion, server = MOTION,
            "remote: the client was built from other motion code than NovaOS here; the parts it would move itself come in frames — update Remote Navision"
        ),
        MotionCode::Unsaid => tracing::warn!(
            host = %client.host, build = %client.build, server = MOTION,
            "remote: the client does not say its motion code (an older Remote Navision); it moves its parts itself, maybe with other springs"
        ),
    }
    client.draws_to_leave()
}

/// One message of the daemon.
fn hear(ctx: &Ctx, state: &mut NovaState, msg: ToCompositor) {
    match msg {
        ToCompositor::Attached { client, screens, daemon } => {
            tracing::info!(host = %client.host, client = %client.name, build = %client.build, screens = screens.len(), "remote: client attached");
            let draws = leave_to(&client);
            let mut remote = ctx.remote.borrow_mut();
            remote.scenes.reset();
            remote.draws = draws;
            drop(remote);
            state.window_motion.record(draws.windows);
            // The dock rests here while the client grows its own.
            state.frame.redraw(crate::frame::clock::Redraw::Dock);
            show_screens(ctx, state, &screens);
            state.input.set_show_cursor(false);
            let mut remote = ctx.remote.borrow_mut();
            // Layer surfaces only for a client that draws them.
            let ids: Vec<SurfaceId> = remote.surfaces.iter().filter(|(_, s)| draws.layers || !tree::in_layer(s)).map(|(id, _)| *id).collect();
            let start = remote.windows.attach(ids);
            remote.windows.scenes(draws, daemon);
            drop(remote);
            for id in start {
                flow::begin(ctx, id);
            }
            ctx.tell();
            linger::check(ctx, state);
        }
        ToCompositor::Detached => {
            tracing::info!("remote: client detached; windows wait");
            // Its keys and pointer went with it: no release will come.
            state.shot_let_go();
            let mut remote = ctx.remote.borrow_mut();
            remote.windows.detach();
            remote.scenes.reset();
            remote.draws = Default::default();
            drop(remote);
            ctx.tell();
            state.window_motion.record(false);
            state.frame.redraw(crate::frame::clock::Redraw::Dock);
            linger::check(ctx, state);
        }
        ToCompositor::Screens(screens) => show_screens(ctx, state, &screens),
        ToCompositor::Read { id, serial } => {
            if ctx.remote.borrow_mut().windows.read(id, serial) {
                flow::begin(ctx, id);
            }
        }
        ToCompositor::Surface(ToServer::Presented { id, serial }) => {
            if ctx.remote.borrow_mut().windows.presented(id, serial) {
                release(state, id);
            }
        }
        ToCompositor::Allow { id, up_to } => {
            if ctx.remote.borrow_mut().windows.allow(id, up_to) {
                release(state, id);
            }
        }
        // The shell's scene goes up to `scene_frames` frames ahead of `Shown`.
        ToCompositor::Pace { scene_frames } => {
            tracing::debug!(scene_frames, "remote: scene pace");
            let ready = ctx.remote.borrow_mut().scenes.pace(scene_frames);
            for screen in ready {
                export(ctx, state, Some(&screen));
            }
        }
        ToCompositor::Surface(ToServer::Visible { id, visible }) => {
            // A window on a desktop no monitor shows hears no frame callbacks
            // there; a popup or subsurface goes with its window.
            let shown = !tree::is_root(id) || state.wm.desktop().placements().iter().any(|p| p.id == WindowId(id.0));
            let (may_draw, start) = super::input::visible(&mut ctx.remote.borrow_mut().windows, id, visible, shown);
            if may_draw {
                release(state, id);
            }
            if start {
                flow::begin(ctx, id);
            }
            ctx.tell();
        }
        ToCompositor::Surface(ToServer::Resend { id }) => {
            if ctx.remote.borrow_mut().windows.resend(id) {
                flow::begin(ctx, id);
            }
        }
        ToCompositor::Model(cbor) => match wire::decode::<scene::ToServer>(&cbor) {
            Ok(msg) => {
                let ready = ctx.remote.borrow_mut().scenes.heard(msg);
                if let Some(screen) = ready {
                    export(ctx, state, Some(&screen));
                }
            }
            Err(err) => tracing::debug!(%err, "remote: skipped a scene message of the client"),
        },
        ToCompositor::Input(input) => {
            state.input.note_input();
            let time = state.start.elapsed().as_millis() as u32;
            super::input::acts(input, time, |a| act(ctx, state, on_layout(ctx, state, a), time));
        }
        ToCompositor::Pointer(motion) => {
            // The client draws its own cursor: the server draws none and
            // spends no frame on it. Stale datagrams were dropped by the daemon.
            state.input.note_input();
            state.input.set_show_cursor(false);
            let time = state.start.elapsed().as_millis() as u32;
            act(ctx, state, on_layout(ctx, state, Act::Move(motion.x, motion.y)), time);
            ctx.remote.borrow_mut().motion = motion.seq;
        }
    }
}

/// `act` with its position, in the client's layout of its screens, put on
/// the server's ([`super::screens::Screens::to_layout`]).
fn on_layout(ctx: &Ctx, state: &NovaState, act: Act) -> Act {
    let Act::Move(x, y) = act else { return act };
    let at = |output: &str| {
        let head = state.wm.heads().iter().find(|h| h.output.name() == output)?;
        let rect = state.wm.screen(head.id);
        Some((f64::from(rect.x), f64::from(rect.y)))
    };
    let (x, y) = ctx.remote.borrow().screens.to_layout((x, y), at);
    Act::Move(x, y)
}

/// One act of the client's devices, by the path a device's takes.
fn act(ctx: &Ctx, state: &mut NovaState, act: Act, time: u32) {
    match act {
        Act::Key(code, pressed) => state.device_key(code, pressed, time),
        Act::Move(x, y) => state.pointer_moved(state.wm.clamp_to_output((x, y).into()), time),
        Act::Button(button, pressed) => {
            let drawn_there = state.client_draws(nova_remote_protocol::scene::local::Part::Shot);
            state.shot_client_button(button, pressed, time, drawn_there);
        }
        Act::Wheel(e) => state.wheel(e),
        Act::ReleaseAll => {
            // Before the keys: the release of one holding the screenshot
            // panel's button would act.
            state.shot_let_go();
            let held: Vec<Keycode> = state.seat.get_keyboard().map(|k| k.pressed_keys().into_iter().collect()).unwrap_or_default();
            for code in held {
                state.device_key(code, KeyState::Released, time);
            }
        }
        Act::Desk { screen, to, origin } => desk(ctx, state, &screen, to, origin),
        Act::ShotArea { screen, area } => shot_area(ctx, state, &screen, area),
        Act::Language(lang) => {
            // The client's keyboard types `lang` now: so does the server's.
            let active = state.active_layout_index();
            if let Some(index) = super::input::language_switch(&lang, state.settings.layouts(), active) {
                state.set_layout(index);
            }
        }
    }
}

/// The client's strip of desktops on `screen` let go on desktop `to`, from
/// `origin`: the monitor standing for that screen shows it, without a
/// strip of the server's.
fn desk(ctx: &Ctx, state: &mut NovaState, screen: &str, to: u32, origin: f32) {
    let output = output_of(ctx, state, screen);
    let desktop = state.wm.desktop();
    let here = output.and_then(|o| desktop.output(o)).map(|o| super::input::DeskHere {
        shown: o.active_workspace(),
        count: desktop.workspace_count(),
        locked: state.lock.hides_desktop(),
    });
    tracing::debug!(screen, to, origin, ?here, "remote: the client's strip of desktops let go");
    if let (Some(output), Some(to)) = (output, super::input::desk_switch(screen, to, here)) {
        state.desk_let_go(output, to);
    }
}

/// The client's screenshot overlay let go of `area` on `screen`, in its
/// points: the monitor standing for that screen takes it as its own picker
/// would have.
fn shot_area(ctx: &Ctx, state: &mut NovaState, screen: &str, area: nova_anim::RectF) {
    let Some(output) = output_of(ctx, state, screen) else {
        tracing::warn!(screen, ?area, "remote: the client's screenshot area is on a screen no monitor stands for; nothing is taken");
        return;
    };
    if let Some(area) = crate::screen::shot::from_client(state.wm.screen(output), area) {
        state.shot_client_area(output, area);
    }
}

/// The monitor standing for the client's `screen`, if one does.
fn output_of(ctx: &Ctx, state: &NovaState, screen: &str) -> Option<OutputId> {
    let output = ctx.remote.borrow().screens.shown().find(|(s, _)| *s == screen).map(|(_, o)| o.to_string())?;
    state.wm.heads().iter().find(|h| h.output.name() == output).map(|h| h.id)
}

/// The monitors of the headless backend under the remote one.
struct Plugger<'a> {
    inner: &'a dyn Backend,
    state: &'a mut NovaState,
}

impl super::screens::Monitors for Plugger<'_> {
    fn outputs(&self) -> Vec<String> {
        self.inner.monitors().into_iter().map(|m| m.output).collect()
    }

    fn plug(&mut self, plug: Plug) -> Result<(), String> {
        self.inner.plug(self.state, plug)
    }
}

fn show_screens(ctx: &Ctx, state: &mut NovaState, screens: &[nova_remote_protocol::hello::Screen]) {
    let mut shown = std::mem::take(&mut ctx.remote.borrow_mut().screens);
    shown.show(screens, &mut Plugger { inner: ctx.inner.as_ref(), state });
    ctx.remote.borrow_mut().screens = shown;
}

impl linger::Desk for NovaState {
    fn has_windows(&self) -> bool {
        self.wm.windows().next().is_some()
    }

    fn handle(&self) -> smithay::reexports::calloop::LoopHandle<'static, Self> {
        self.loop_handle.clone()
    }

    fn end(&mut self) {
        self.loop_signal.stop();
    }
}

#[cfg(test)]
mod tests {
    // T67: the client's keys and pointer going away is no release. When
    // its window loses focus (`Act::ReleaseAll`) and when it leaves (the
    // daemon says `Detached`, or the daemon itself goes away), the panel's
    // button they held lets go without acting (`NovaState::shot_let_go`):
    // no screenshot is taken, the panel stays, and the next client sees
    // the button at rest. The adapter needs the whole compositor's state,
    // so its paths are read as written.

    /// This file before its tests.
    fn code() -> &'static str {
        let text = include_str!("mod.rs");
        text.split("#[cfg(test)]").next().unwrap_or(text)
    }

    /// The text of `code` from `from` up to the next `until` after it.
    fn part(code: &'static str, from: &str, until: &str) -> &'static str {
        let start = code.find(from).unwrap_or_else(|| panic!("{from:?} is not in adapter/mod.rs"));
        let rest = &code[start..];
        let end = rest[from.len()..].find(until).map_or(rest.len(), |e| e + from.len());
        &rest[..end]
    }

    #[test]
    fn t67_letting_go_of_every_key_lets_go_of_the_shot_panels_button_first() {
        let arm = part(code(), "Act::ReleaseAll =>", "Act::Desk");
        let let_go = arm.find("shot_let_go(");
        assert!(let_go.is_some(), "the client's keys let go at once: the panel's button lets go without acting:\n{arm}");
        // A key's release takes the panel's button and acts; let go first,
        // no key of the client holds one any more.
        let key = arm.find("device_key(");
        assert!(key.is_none_or(|k| let_go < Some(k)), "the panel's button lets go before the keys do:\n{arm}");
    }

    #[test]
    fn t67_a_client_that_leaves_lets_go_of_the_shot_panels_button() {
        let detached = part(code(), "ToCompositor::Detached =>", "ToCompositor::Screens");
        assert!(detached.contains("shot_let_go("), "the client detached: what it held lets go without acting:\n{detached}");
        let closed = part(code(), "if !served.closed", "PostAction::Remove");
        assert!(closed.contains("shot_let_go("), "the daemon went away with its client: so does what it held:\n{closed}");
    }

    // T53b: while the session is locked no window's pixels and no program's
    // scene go to the client (`Windows::lock`, its tests in windows.rs).
    // The rules hear the lock from the adapter: before a commit is looked
    // at (a program draws behind the lock before the next draw of the
    // shell), and on every draw (unlocked, the windows go again whole).

    /// What says the lock to the rules: the lock itself, or a function of
    /// this file that reads it and tells `windows.lock(`.
    fn lock_tellers() -> Vec<String> {
        let code = code();
        let mut tellers = vec!["hides_desktop(".to_string()];
        for (at, _) in code.match_indices("fn ") {
            let name: String = code[at + 3..].chars().take_while(|c| c.is_alphanumeric() || *c == '_').collect();
            let rest = &code[at + 3..];
            if name.is_empty() || !rest[name.len()..].starts_with(['(', '<']) {
                continue;
            }
            // Up to the next function or the end of the block it is in.
            let end = ["\n    fn ", "\nfn ", "\n}\n"].iter().filter_map(|e| rest.find(e)).min().unwrap_or(rest.len());
            let body = &rest[..end];
            if body.contains("hides_desktop(") && body.contains("windows.lock(") {
                tellers.push(format!("{name}("));
            }
        }
        tellers
    }

    /// Where in `text` the lock is first told to the rules (a call, not a
    /// function's own name where it is made).
    fn tells_lock(text: &str) -> Option<usize> {
        lock_tellers()
            .iter()
            .flat_map(|t| text.match_indices(t.as_str()).map(|(at, _)| at).collect::<Vec<_>>())
            .filter(|&at| !text[..at].ends_with("fn "))
            .min()
    }

    #[test]
    fn t53b_the_rules_hear_the_lock() {
        assert!(code().contains("windows.lock("), "the adapter tells the rules whether the session is locked (`Windows::lock`)");
    }

    #[test]
    fn t53b_a_commit_hears_the_lock_before_it_goes() {
        let committed = part(code(), "fn committed(", "fn holds_frames");
        let lock = tells_lock(committed);
        assert!(lock.is_some(), "a commit behind the lock: the rules hear the lock first:\n{committed}");
        let scene = committed.find("scene_commit(");
        let pixels = committed.find("flow::committed");
        assert!(scene.is_none_or(|s| lock < Some(s)), "the lock is told before the program's scene frame goes:\n{committed}");
        assert!(pixels.is_none_or(|p| lock < Some(p)), "the lock is told before the window's pixels are copied:\n{committed}");
    }

    #[test]
    fn t53b_a_draw_hears_the_lock() {
        let draw = part(code(), "fn draw(", "fn client_draws_dock");
        assert!(tells_lock(draw).is_some(), "on every draw the rules hear the lock: unlocked, the windows go again whole:\n{draw}");
    }

    // T58: other programs' layer surfaces go to the client too: a program's
    // (a panel's) as pixels, one of NovaOS's own (Monitoring's widgets,
    // `nova_app::run_layer`) by its scene. A layer surface's root is no
    // window (`wm.window_id` has none for it): its commit must not stop
    // there.

    #[test]
    fn t58_a_layer_surfaces_commit_goes_to_the_client() {
        // Behind the lock no layer goes either: t53b holds the lock before
        // the scene frame and the pixels, which a layer's commit goes through.
        let committed = part(code(), "fn committed(", "fn holds_frames");
        let without_comments: String = committed.lines().map(|l| l.split("//").next().unwrap_or("")).collect::<Vec<_>>().join("\n");
        assert!(
            without_comments.to_lowercase().contains("layer"),
            "a commit of a layer surface (whose root is no window) goes to the client as its pixels or its program's scene; \
             now `committed` returns where `wm.window_id` finds no window:\n{committed}"
        );
    }
}
