// SPDX-License-Identifier: FSL-1.1-ALv2
// Copyright (c) 2026 Sergey Nemesh <snemesh@gmail.com>
//! The window: winit's events to the app's pages and to the session, and
//! a frame drawn when something changed. The loop sleeps between events:
//! nothing ticks while the person and the server are still (the session's
//! retry is a deadline, not a timer that runs).

use crate::gpu::{Frame, Gpu};
use crate::input::{Fingers, Pointer, Under, Wheel};
use crate::live::{Live, Wake, Waker};
use crate::net::ToNet;
use crate::pages::Pages;
use nova_paint::{Bitmap, Measure, Prim};
use nova_raster::icons::svg_pixmap;
use nova_raster::pointers::{Pointer as NovaPointer, CURSOR_SIZE};
use nova_raster::text::TextShaper;
use nova_remote_client::servers::FileStore;
use nova_remote_client::{Servers, State};
use nova_remote_protocol::hello::Attach;
use nova_remote_protocol::scene::{BitmapRef, Cursor};
use nova_remote_protocol::{BlobId, Input};
use nova_render_wgpu::{Desktop, Scene, SystemRaster, Wall};
use nova_theme::{Mode, Theme};
use std::collections::HashMap;
use std::path::PathBuf;
use std::sync::Arc;
use std::time::Instant;
use winit::application::ApplicationHandler;
use winit::event::{ElementState, MouseScrollDelta, TouchPhase, WindowEvent};
use winit::event_loop::{ActiveEventLoop, ControlFlow, EventLoopProxy};
use winit::window::{CursorIcon, CustomCursor, Window, WindowId};

/// NovaOS's theme, as its tokens are built in.
pub fn theme() -> Theme {
    Theme::from_json(include_str!("../../../design/tokens.json")).expect("the theme's tokens")
}

pub struct App {
    theme: Theme,
    window: Option<Arc<Window>>,
    gpu: Option<Gpu>,
    shaper: TextShaper,
    pages: Pages,
    live: Live,
    pointer: Pointer,
    proxy: EventLoopProxy<Wake>,
    /// The pages need a new layout before the next frame.
    dirty: bool,
    /// `--attach`: connect at once, with no SSH.
    direct: Option<(Attach, String)>,
    /// The pointer's shape the window wears now: the server's, in a session.
    cursor: Option<Cursor>,
    /// Programs' cursor pictures made into the window's cursors, by their pixels' hash.
    pictures: HashMap<BlobId, CustomCursor>,
    /// NovaOS's pointers as the agent's is drawn over the scene.
    pointers: Pointers,
    /// Where the left button went down on a page, while it is held.
    held: Option<(nova_anim::RectF, crate::ui::Act)>,
    /// ⌥ is held: two fingers sideways carry the desktops anywhere.
    option: bool,
    /// Two fingers on the trackpad: the server's scroll or the desktops' strip.
    fingers: Fingers,
    /// The window's title warns that the server's NovaOS is newer ([`Live::motion_differs`]).
    title_warns: bool,
}

/// The window's name.
const TITLE: &str = "Remote Navision";

/// The window's title: `base`, and while the server's NovaOS moves its
/// parts with other code than this Remote Navision (`motion_differs`), a
/// word to update it.
pub(crate) fn window_title(base: &str, motion_differs: bool) -> String {
    if motion_differs { format!("{base} — обновите Remote Navision: NovaOS на сервере новее") } else { base.to_owned() }
}

/// The session's picture at `now`: the scene as [`Live::prims`] composes
/// it, and over it the agent's halo (rings in the accent's `focus_on`, as
/// the compositor draws them) and its pointer where [`Live::agent_pointer`]
/// says, in the shape the server's pointer has ([`agent_pointer`]).
pub(crate) fn session_prims(live: &mut Live, m: &mut dyn Measure, now: Instant, pointers: &mut Pointers) -> Vec<Prim> {
    let mut prims = live.prims(m, now).to_vec();
    prims.extend(live.halo(now));
    if let Some(at) = live.agent_pointer(now) {
        prims.extend(agent_pointer(live, at, pointers));
    }
    prims
}

/// NovaOS's own pointers as the agent's is drawn here, rastered once at
/// the window's scale: the renderer keeps a picture's texture by its
/// pixels' id, so the same pixels each frame are uploaded once.
pub(crate) struct Pointers {
    scale: f64,
    drawn: HashMap<NovaPointer, Bitmap>,
}

impl Pointers {
    pub(crate) fn new(scale: f64) -> Self {
        Self { scale, drawn: HashMap::new() }
    }

    /// The window's scale now: the pictures of another are rastered again.
    fn scale(&mut self, scale: f64) {
        if scale != self.scale {
            self.scale = scale;
            self.drawn.clear();
        }
    }

    fn picture(&mut self, pointer: NovaPointer) -> Bitmap {
        let px = (f64::from(CURSOR_SIZE) * self.scale).round().max(1.0) as u32;
        self.drawn.entry(pointer).or_insert_with(|| Bitmap::new(px, px, svg_pixmap(&pointer.svg(), px).take())).clone()
    }
}

/// The agent's pointer at `(x, y)` as NovaOS draws it in the halo
/// (`agent/hands/halo.rs`, `pointer_in_halo`): the agent drives NovaOS's
/// one pointer, so its shape is the one the frames tell (`Frame::cursor`),
/// its hotspot on the point. A named shape is NovaOS's own picture of it,
/// a program's cursor its pixels; none while the pointer is hidden. While
/// no shape is told or a program's pixels are on their way, the dot.
fn agent_pointer(live: &mut Live, (x, y): (f32, f32), pointers: &mut Pointers) -> Option<Prim> {
    match live.cursor().cloned() {
        Some(Cursor::Hidden) => None,
        Some(Cursor::Named(name)) => {
            let pointer = NovaPointer::named(&name);
            let (hx, hy) = pointer.hotspot();
            let rect = nova_core::Rect::new(x - hx, y - hy, CURSOR_SIZE, CURSOR_SIZE);
            Some(Prim::Bitmap { rect, bitmap: pointers.picture(pointer), src: None })
        }
        Some(Cursor::Image { bitmap, hotspot, scale }) if scale.is_finite() && scale > 0.0 => {
            let Some(pixels) = live.bitmap(&bitmap) else { return Some(agent_dot((x, y))) };
            let s = scale as f32;
            let rect = nova_core::Rect::new(x - hotspot.0 as f32 / s, y - hotspot.1 as f32 / s, pixels.width as f32 / s, pixels.height as f32 / s);
            Some(Prim::Bitmap { rect, bitmap: pixels, src: None })
        }
        Some(Cursor::Image { .. }) | None => Some(agent_dot((x, y))),
    }
}

/// How big the agent's dot is drawn: its radius in points.
const AGENT_DOT: f32 = 5.0;

/// The agent's pointer while its shape is not known: a white dot with a
/// dark hairline, so that it shows on any picture, in the middle of its halo.
fn agent_dot((x, y): (f32, f32)) -> Prim {
    let r = AGENT_DOT;
    let white = nova_theme::Color::WHITE;
    Prim::Plate {
        id: "agent-pointer".into(),
        rect: nova_core::Rect::new(x - r, y - r, 2.0 * r, 2.0 * r),
        style: nova_paint::PlateStyle { ring: nova_theme::Color::rgba(0.0, 0.0, 0.0, 0.6), ring_w: 1.0, ..nova_paint::PlateStyle::fill(r, white, white) },
    }
}

/// A wheel's or the trackpad's event in a session, ⌥ held or not
/// (`option`): what is under the pointer ([`Live::under`]) says whose the
/// cycle is ([`Fingers::wheel`]); scroll goes to [`Live::wheel`] (an app
/// window's hints, or the server), the desktops' strip to [`Live::swipe`].
/// Whether the window draws again.
pub(crate) fn wheel_in_session(
    live: &mut Live,
    fingers: &mut Fingers,
    pointer: &Pointer,
    (delta, phase): (MouseScrollDelta, TouchPhase),
    scale: f64,
    option: bool,
    now: Instant,
) -> bool {
    let under = Under { option, ..live.under() };
    match fingers.wheel(pointer, delta, phase, scale, under, now) {
        Wheel::Scroll(inputs) => live.wheel_of(inputs, fingers.gesture(), now),
        // The strip moves here, under the fingers.
        Wheel::Desks(swipe, at) => {
            live.swipe(swipe, at);
            true
        }
        Wheel::None => false,
    }
}

/// How many programs' cursor pictures are kept: a program shows a few; one
/// that animates its cursor would make new ones every frame.
const PICTURES: usize = 64;

impl App {
    pub fn new(proxy: EventLoopProxy<Wake>, servers_file: PathBuf, direct: Option<(Attach, String)>) -> Self {
        let theme = theme();
        // Read beside making the window and the GPU ready, not on the first text.
        nova_raster::text::preload::preload(&[&theme.fonts.ui, &theme.fonts.mono]);
        let wake_proxy = proxy.clone();
        let waker: Waker = Arc::new(move |w| {
            // The loop is gone: the app is quitting.
            let _ = wake_proxy.send_event(w);
        });
        let store = FileStore(servers_file);
        let servers = Servers::load(&store).unwrap_or_else(|err| {
            tracing::warn!(%err, "remote: the list of servers could not be read");
            Servers::default()
        });
        let shaper = TextShaper::new(&theme.fonts.ui, &theme.fonts.mono);
        Self {
            theme,
            window: None,
            gpu: None,
            shaper,
            pages: Pages::new(servers, store),
            live: Live::new(waker),
            pointer: Pointer::new(Instant::now()),
            proxy,
            dirty: true,
            direct,
            cursor: None,
            pictures: HashMap::new(),
            pointers: Pointers::new(1.0),
            held: None,
            option: false,
            fingers: Fingers::default(),
            title_warns: false,
        }
    }

    fn mode(&self) -> Mode {
        match self.window.as_ref().and_then(|w| w.theme()) {
            Some(winit::window::Theme::Dark) => Mode::Dark,
            _ => Mode::Light,
        }
    }

    fn scale(&self) -> f64 {
        self.window.as_ref().map_or(1.0, |w| w.scale_factor())
    }

    fn size(&self) -> (f32, f32) {
        let Some(w) = &self.window else { return (1280.0, 800.0) };
        let s = w.inner_size().to_logical::<f64>(w.scale_factor());
        (s.width as f32, s.height as f32)
    }

    /// The refresh of the Mac screen the window is on, to the session (0
    /// when the Mac does not say).
    fn refresh_rate(&mut self) {
        let mhz = self.window.as_ref().and_then(|w| w.current_monitor()).and_then(|m| m.refresh_rate_millihertz()).unwrap_or(0);
        if self.live.refresh(mhz) {
            tracing::debug!(refresh_mhz = mhz, "remote: the window's screen refresh");
        }
    }

    fn redraw(&self) {
        if let Some(w) = &self.window {
            w.request_redraw();
        }
    }

    /// The session's view: the server's desktop once it is live.
    fn in_session(&self) -> bool {
        matches!(self.live.state(), State::Live { .. } | State::Lost { .. }) && self.live.screen_scene().is_some()
    }

    /// The pointer as the server shapes it (a window's edge, a link, text,
    /// a program's own picture), on this side's own cursor: it moves with
    /// no delay. The arrow off a session, and while a picture's pixels are
    /// on their way: it is worn when they came.
    fn wear_cursor(&mut self, el: &ActiveEventLoop) {
        let want = if self.in_session() { self.live.cursor().cloned() } else { None };
        if want == self.cursor {
            return;
        }
        let Some(w) = self.window.clone() else { return };
        w.set_cursor_visible(want != Some(Cursor::Hidden));
        match &want {
            Some(Cursor::Image { bitmap, hotspot, scale }) => match self.picture(el, bitmap, *hotspot, *scale) {
                Some(picture) => w.set_cursor(picture),
                None => {
                    // Not worn yet: tried again on the next wake.
                    w.set_cursor(CursorIcon::Default);
                    return;
                }
            },
            Some(Cursor::Named(name)) => w.set_cursor(name.parse::<CursorIcon>().unwrap_or_default()),
            _ => w.set_cursor(CursorIcon::Default),
        }
        self.cursor = want;
    }

    /// A program's cursor picture as the window's cursor, once its pixels are here.
    fn picture(&mut self, el: &ActiveEventLoop, r: &BitmapRef, hotspot: (u32, u32), scale: f64) -> Option<CustomCursor> {
        if let Some(made) = self.pictures.get(&r.blob) {
            return Some(made.clone());
        }
        let bitmap = self.live.bitmap(r)?;
        let Some(p) = nova_remote_client::cursor::picture(&bitmap, hotspot, scale) else {
            tracing::warn!(width = r.width, height = r.height, scale, "remote: a cursor picture makes no cursor; the arrow goes");
            return None;
        };
        let source = CustomCursor::from_rgba(p.rgba, p.width, p.height, p.hotspot.0, p.hotspot.1)
            .map_err(|err| tracing::warn!(%err, width = p.width, height = p.height, "remote: a cursor picture the window refused"))
            .ok()?;
        if self.pictures.len() >= PICTURES {
            self.pictures.clear();
        }
        let made = el.create_custom_cursor(source);
        self.pictures.insert(r.blob, made.clone());
        Some(made)
    }

    fn draw(&mut self, el: &ActiveEventLoop) {
        self.wear_cursor(el);
        let size = self.size();
        let scale = self.scale();
        let mode = self.mode();
        let session = self.in_session();
        if self.gpu.is_none() {
            return;
        }
        if session {
            let lost = matches!(self.live.state(), State::Lost { .. });
            let ((w, h), wall) = self.live.screen_scene().unwrap_or((size, None));
            let now = Instant::now();
            let wall = wall.map(|w| self.live.wall(w, now)).map(|w| Wall { look: w.look, phase: w.phase, dust: w.dust, time: w.time });
            let (under, beneath) = self.live.dissolve(now);
            let wall = wall.map(|wall| Desktop { wall, under, beneath });
            // What moves here (the dock's magnification, a hop) asks for the next frame.
            let moving = self.live.tick(now);
            self.pointers.scale(scale);
            let mut prims = session_prims(&mut self.live, &mut self.shaper, now, &mut self.pointers);
            if lost {
                let name = self.live.server.as_ref().map_or("", |s| s.name.as_str()).to_owned();
                prims.extend(self.pages.lost(&self.theme, mode, (w, h), &name, &mut self.shaper).prims);
            }
            let (keep, uncover) = self.live.opening((w, h), scale, now);
            if keep {
                // The window still shows the old theme: that is what opens away.
                if let Some(gpu) = self.gpu.as_mut() {
                    gpu.keep_old();
                }
            }
            let scene = Scene { size: (w, h), scale, wall, prims: &prims, surfaces: &self.live.windows };
            let frame = self.gpu.as_mut().map_or(Frame::Shown, |gpu| gpu.draw(&scene, uncover));
            match frame {
                Frame::Shown => self.live.shown(),
                Frame::Same | Frame::Missed { again: false } => self.live.unseen(),
                Frame::Missed { again: true } => {}
            }
            let again = frame == Frame::Missed { again: true };
            if moving || uncover.is_some() || again {
                self.redraw();
            }
        } else {
            let page = self.pages.build(&self.theme, mode, size, &self.live, &mut self.shaper);
            let scene = Scene { size, scale, wall: None, prims: &page.prims, surfaces: &nova_render_wgpu::NoSurfaces };
            let frame = self.gpu.as_mut().map_or(Frame::Shown, |gpu| gpu.draw(&scene, None));
            if frame == (Frame::Missed { again: true }) {
                self.redraw();
            }
        }
        self.dirty = false;
    }

    fn press(&mut self, now: Instant) {
        let size = self.size();
        let mode = self.mode();
        let at = (self.pointer.at.0 as f32, self.pointer.at.1 as f32);
        let page = self.pages.build(&self.theme, mode, size, &self.live, &mut self.shaper);
        if let Some((rect, act)) = page.hit_at(at).map(|(r, a)| (r, a.clone())) {
            self.pages.act(act.clone(), &mut self.live, now);
            // A press in a field puts the caret there; a drag from it selects.
            self.pages.place(&act, rect, at.0, false, &crate::ui::Look { theme: &self.theme, mode }, &mut self.shaper);
            self.held = Some((rect, act));
            self.dirty = true;
            self.redraw();
        }
    }

    /// The pointer moved with the button held from a field: the selection follows.
    fn drag(&mut self) {
        let Some((rect, act)) = self.held.clone() else { return };
        let mode = self.mode();
        self.pages.place(&act, rect, self.pointer.at.0 as f32, true, &crate::ui::Look { theme: &self.theme, mode }, &mut self.shaper);
        self.dirty = true;
        self.redraw();
    }
}

impl ApplicationHandler<Wake> for App {
    fn resumed(&mut self, el: &ActiveEventLoop) {
        if self.window.is_some() {
            return;
        }
        let attrs = Window::default_attributes().with_title(TITLE).with_inner_size(winit::dpi::LogicalSize::new(1280.0, 800.0));
        let window = match el.create_window(attrs) {
            Ok(w) => Arc::new(w),
            Err(err) => {
                tracing::error!(%err, "remote: no window");
                el.exit();
                return;
            }
        };
        // The Mac's keyboard language, for the server's layout: now, and on every switch.
        let proxy = self.proxy.clone();
        crate::language::watch(Box::new(move || {
            let _ = proxy.send_event(Wake::Language);
        }));
        self.live.language(crate::language::current());
        let raster = SystemRaster::new(&self.theme.fonts.ui, &self.theme.fonts.mono);
        let proxy = self.proxy.clone();
        raster.set_orb_waker(move || {
            let _ = proxy.send_event(Wake::Redraw);
        });
        match Gpu::new(window.clone(), Box::new(raster)) {
            Ok(gpu) => {
                self.live.scenes(gpu.scenes());
                self.gpu = Some(gpu);
            }
            Err(why) => {
                tracing::error!(%why, "remote: no GPU");
                el.exit();
                return;
            }
        }
        self.window = Some(window);
        let (w, h) = self.size();
        self.live.resized(w as u32, h as u32, self.scale());
        // Before any connect: Hello says it.
        self.refresh_rate();
        if let Some((attach, host)) = self.direct.take() {
            self.live.direct(attach, host, Instant::now());
            self.pages.view = crate::pages::View::Connecting;
        }
        self.redraw();
    }

    fn user_event(&mut self, el: &ActiveEventLoop, wake: Wake) {
        let now = Instant::now();
        match wake {
            Wake::Net => {
                let gpu = self.gpu.as_ref().map(|g| (&g.device, &g.queue));
                if self.live.read(gpu, now) {
                    self.dirty = true;
                }
                self.wear_cursor(el);
            }
            Wake::Ssh(result, host, run) => {
                self.live.ssh(result, host, run, now);
                self.dirty = true;
            }
            Wake::Redraw => self.dirty = true,
            Wake::Language => self.live.language(crate::language::current()),
            Wake::Deploy(step) => {
                self.pages.deployed(step, &mut self.live, now);
                self.dirty = true;
            }
        }
        if self.dirty {
            self.redraw();
        }
    }

    fn window_event(&mut self, el: &ActiveEventLoop, _: WindowId, event: WindowEvent) {
        let now = Instant::now();
        let session = self.in_session();
        let input = matches!(
            event,
            WindowEvent::CursorMoved { .. } | WindowEvent::MouseInput { .. } | WindowEvent::MouseWheel { .. } | WindowEvent::KeyboardInput { .. }
        );
        if session && input {
            // The wallpaper's waves wait for this side's input to be quiet.
            self.live.input(now);
        }
        // The window may be on another Mac screen now.
        if matches!(event, WindowEvent::Moved(_) | WindowEvent::Resized(_) | WindowEvent::ScaleFactorChanged { .. }) {
            self.refresh_rate();
        }
        match event {
            WindowEvent::CloseRequested => {
                self.live.quit(now);
                el.exit();
            }
            WindowEvent::RedrawRequested => self.draw(el),
            WindowEvent::Resized(size) => {
                if let Some(gpu) = self.gpu.as_mut() {
                    gpu.resize(size.width, size.height);
                }
                let (w, h) = self.size();
                self.live.resized(w as u32, h as u32, self.scale());
                self.dirty = true;
                self.redraw();
            }
            // Shown again: drawn whole, whatever it missed.
            WindowEvent::ScaleFactorChanged { .. } | WindowEvent::ThemeChanged(_) | WindowEvent::Occluded(false) => {
                self.dirty = true;
                self.redraw();
            }
            // Brought to the front (a Mac's new window gets focus as it
            // opens): drawn whole, and the Mac's keyboard read again — it
            // may have switched while elsewhere.
            WindowEvent::Focused(true) => {
                self.live.language(crate::language::current());
                self.dirty = true;
                self.redraw();
            }
            WindowEvent::ModifiersChanged(m) => {
                self.option = m.state().alt_key();
                self.pages.modifiers(m.state());
            }
            WindowEvent::Focused(false) if session => self.live.send(ToNet::Input(Input::ReleaseAll)),
            WindowEvent::CursorMoved { position, .. } => {
                let motion = self.pointer.moved((position.x, position.y), self.scale());
                if session && self.live.pointer(motion, now) {
                    self.redraw();
                } else if !session && self.held.is_some() {
                    self.drag();
                }
            }
            WindowEvent::CursorLeft { .. } if session => {
                if self.live.pointer_left(now) {
                    self.redraw();
                }
            }
            WindowEvent::MouseInput { state, button, .. } => {
                if session {
                    if let Some(input) = self.pointer.button(button, state) {
                        self.live.button(input, &mut self.shaper, now);
                        self.redraw();
                    }
                } else if state == ElementState::Pressed {
                    self.press(now);
                } else {
                    self.held = None;
                }
            }
            WindowEvent::MouseWheel { delta, phase, .. } if session => {
                let scale = self.scale();
                if wheel_in_session(&mut self.live, &mut self.fingers, &self.pointer, (delta, phase), scale, self.option, now) {
                    self.redraw();
                }
            }
            WindowEvent::KeyboardInput { event, .. } => {
                if session {
                    if let Some(input) = self.pointer.key(&event) {
                        self.live.send(ToNet::Input(input));
                    }
                } else if self.pages.key(&event, &mut self.live, now) {
                    self.dirty = true;
                    self.redraw();
                }
            }
            _ => {}
        }
    }

    fn about_to_wait(&mut self, el: &ActiveEventLoop) {
        let now = Instant::now();
        let warns = self.live.motion_differs();
        if warns != self.title_warns {
            if let Some(w) = &self.window {
                w.set_title(&window_title(TITLE, warns));
                self.title_warns = warns;
            }
        }
        if self.live.wake_at.is_some_and(|at| at <= now) {
            self.live.due(now);
            self.dirty = true;
            self.redraw();
        }
        // A part drawn here that rests until a moment (an indicator's
        // fade after its stay): a frame then, which steps it on.
        let moves = self.live.next_move(now);
        if moves.is_some_and(|at| at <= now) {
            self.dirty = true;
            self.redraw();
        }
        let moves = moves.filter(|at| *at > now);
        el.set_control_flow(match self.live.wake_at.into_iter().chain(moves).min() {
            Some(at) => ControlFlow::WaitUntil(at),
            None => ControlFlow::Wait,
        });
    }
}

#[cfg(test)]
mod tests {
    //! T-wire: the window draws the agent's halo over the scene (T31b) and
    //! hands two fingers on the bare desktop to the desktops' strip (T32).

    use super::*;
    use crate::live::testkit::*;
    use nova_anim::RectF;
    use nova_remote_protocol::hello::Offers;
    use nova_remote_protocol::scene::local::windows::Desks;
    use nova_remote_protocol::scene::local::Part;
    use nova_remote_protocol::scene::AgentPointer;
    use nova_remote_protocol::{Axis, PointerMotion, ScrollSource};
    use nova_shell_live::halo::{Halo, RINGS};
    use nova_theme::Color;
    use std::time::Duration;
    use winit::dpi::PhysicalPosition;

    /// The rings the compositor draws round the pointer at `pos` at
    /// strength `alpha` (`nova-comp` `agent/hands/halo.rs`, `elements`).
    fn rings(pos: (f32, f32), alpha: f32, [from, to]: [Color; 2]) -> Vec<Prim> {
        RINGS
            .iter()
            .enumerate()
            .map(|(i, &(r, fill, edge))| Prim::Plate {
                id: format!("agent-halo-{i}"),
                rect: nova_core::Rect::new(pos.0 - r, pos.1 - r, 2.0 * r, 2.0 * r),
                style: nova_paint::PlateStyle {
                    ring: from.with_alpha(edge * alpha),
                    ..nova_paint::PlateStyle::fill(r, from.with_alpha(fill * alpha), to.with_alpha(fill * alpha))
                },
            })
            .collect()
    }

    #[test]
    fn the_agents_halo_is_drawn_over_the_scene_as_the_compositor_draws_it() {
        let (mut live, _sent) = wired();
        let t0 = Instant::now();
        let p = AgentPointer { pos: (640.5, 400.0), event: 1, ago_ms: 0, left_ms: 1500 };
        let mut f = frame(1, &[], vec![]);
        f.look = Some(Box::new(look(true)));
        f.agent_pointer = Some(p);
        assert!(arrive(&mut live, f, t0));
        // NovaOS: the gesture ended as the frame went.
        let mut novaos = Halo::default();
        novaos.start(t0);
        novaos.stop(t0);
        let violet = look(true).theme.accent.focus_on;
        for n in [0, 999, 1250, 1500] {
            let now = t0 + ms(n);
            live.tick(now);
            let scene = live.prims(&mut Mono, now).to_vec();
            let drawn = session_prims(&mut live, &mut Mono, now, &mut Pointers::new(2.0));
            assert!(drawn.len() >= scene.len() && drawn[..scene.len()] == scene[..], "{n} ms: the scene first, as it is");
            let over = &drawn[scene.len()..];
            let alpha = novaos.alpha(now);
            if alpha > 0.0 {
                assert!(
                    over.starts_with(&rings(p.pos, alpha, violet)),
                    "{n} ms: over the scene, the agent's halo round its pointer at NovaOS's strength {alpha}; drawn over it: {over:?}"
                );
            } else {
                assert!(over.is_empty(), "{n} ms: the halo gone, nothing over the scene: {over:?}");
            }
        }
    }

    #[test]
    fn with_no_agent_the_session_is_the_scene() {
        // Guard: frames that never name the agent's pointer.
        let (mut live, _sent) = wired();
        let t0 = Instant::now();
        let mut f = frame(1, &[], vec![]);
        f.look = Some(Box::new(look(true)));
        assert!(arrive(&mut live, f, t0));
        let scene = live.prims(&mut Mono, t0).to_vec();
        assert_eq!(session_prims(&mut live, &mut Mono, t0, &mut Pointers::new(2.0)), scene);
    }

    // ---- 06-audit item 4: the agent's pointer is NovaOS's picture ----
    //
    // NovaOS draws the agent's pointer as its own pointer in the halo
    // (`agent/hands/halo.rs`, `pointer_in_halo`): the picture of the shape
    // the pointer has now, which the frames already tell (`Frame::cursor`).
    // The Mac draws that picture where the agent points, over the halo.

    use crate::net::FromNet;
    use nova_raster::icons::svg_pixmap;
    use nova_raster::pointers::{Pointer as NovaPointer, CURSOR_SIZE};
    use nova_remote_protocol::scene::{BitmapRef, Cursor, Frame};

    const AT: (f32, f32) = (640.5, 400.0);

    /// A frame of the agent driving the pointer at [`AT`], its shape `cursor`.
    fn driving(cursor: Option<Cursor>) -> Frame {
        let mut f = frame(1, &[], vec![]);
        f.look = Some(Box::new(look(true)));
        f.cursor = cursor;
        f.agent_pointer = Some(AgentPointer { pos: AT, event: 1, ago_ms: 0, left_ms: u32::MAX });
        f
    }

    /// What the session draws over the scene and the halo: the agent's pointer.
    fn over_the_halo(live: &mut Live, now: Instant, pointers: &mut Pointers) -> Vec<Prim> {
        let scene = live.prims(&mut Mono, now).to_vec();
        let drawn = session_prims(live, &mut Mono, now, pointers);
        assert!(drawn.len() >= scene.len() + RINGS.len(), "the scene and the halo first: {drawn:?}");
        drawn[scene.len() + RINGS.len()..].to_vec()
    }

    /// `over` is one picture: its place and its pixels.
    fn picture_of(over: &[Prim]) -> (RectF, nova_paint::Bitmap) {
        match over {
            [Prim::Bitmap { rect, bitmap, src: None }] => (*rect, bitmap.clone()),
            other => panic!("the agent's pointer is one picture, not {other:?}"),
        }
    }

    /// NovaOS's `pointer` with its hotspot on [`AT`], at 2×.
    fn novaos(pointer: NovaPointer) -> (RectF, Vec<u8>) {
        let (hx, hy) = pointer.hotspot();
        (RectF::new(AT.0 - hx, AT.1 - hy, CURSOR_SIZE, CURSOR_SIZE), svg_pixmap(&pointer.svg(), 48).take())
    }

    #[test]
    fn the_agents_pointer_is_novaos_arrow_with_its_hotspot_where_it_points() {
        let (mut live, _sent) = wired();
        let t0 = Instant::now();
        assert!(arrive(&mut live, driving(Some(Cursor::Named("default".into()))), t0));
        let mut pointers = Pointers::new(2.0);
        let (rect, bitmap) = picture_of(&over_the_halo(&mut live, t0, &mut pointers));
        let (want_rect, want_rgba) = novaos(NovaPointer::Arrow);
        assert_eq!(rect, want_rect, "the arrow's hotspot on the agent's point");
        assert_eq!((bitmap.width, bitmap.height), (48, 48), "at the window's scale");
        assert!(*bitmap.rgba == want_rgba, "NovaOS's own arrow, not a dot");
        // The next frame draws the same pixels: their texture is made once.
        let (_, again) = picture_of(&over_the_halo(&mut live, t0 + ms(16), &mut pointers));
        assert_eq!(again.id(), bitmap.id(), "the arrow rastered once, not a frame");
    }

    #[test]
    fn over_a_windows_edge_the_agents_pointer_is_novaos_double_arrow() {
        let (mut live, _sent) = wired();
        let t0 = Instant::now();
        assert!(arrive(&mut live, driving(Some(Cursor::Named("ew-resize".into()))), t0));
        let (rect, bitmap) = picture_of(&over_the_halo(&mut live, t0, &mut Pointers::new(2.0)));
        let (want_rect, want_rgba) = novaos(NovaPointer::ResizeEw);
        assert_eq!(rect, want_rect);
        assert!(*bitmap.rgba == want_rgba, "the left-right arrow NovaOS draws there");
    }

    #[test]
    fn a_programs_own_cursor_under_the_agent_is_its_picture() {
        let (mut live, _sent) = wired();
        let t0 = Instant::now();
        // 4×4 pixels at 2 a point, the hotspot in its middle.
        let rgba: Vec<u8> = (0..64u8).map(|i| if i % 4 == 3 { 255 } else { i }).collect();
        let r = BitmapRef { width: 4, height: 4, blob: nova_remote_protocol::BlobId::of(&rgba) };
        let image = Cursor::Image { bitmap: r, hotspot: (2, 2), scale: 2.0 };
        assert!(arrive(&mut live, driving(Some(image)), t0));
        let mut pointers = Pointers::new(2.0);
        let before = over_the_halo(&mut live, t0, &mut pointers);
        assert!(matches!(before.as_slice(), [Prim::Plate { id, .. }] if id == "agent-pointer"), "its pixels on their way: the dot meanwhile, {before:?}");
        hear(&mut live, FromNet::Blob(r.blob, rgba.clone()), None, t0);
        let (rect, bitmap) = picture_of(&over_the_halo(&mut live, t0 + ms(16), &mut pointers));
        assert_eq!(rect, RectF::new(AT.0 - 1.0, AT.1 - 1.0, 2.0, 2.0), "in points, its hotspot on the agent's point");
        assert!(*bitmap.rgba == rgba, "the program's own pixels");
    }

    #[test]
    fn a_hidden_pointer_leaves_the_halo_alone() {
        let (mut live, _sent) = wired();
        let t0 = Instant::now();
        assert!(arrive(&mut live, driving(Some(Cursor::Hidden)), t0));
        assert_eq!(over_the_halo(&mut live, t0, &mut Pointers::new(2.0)), vec![], "no picture: NovaOS draws none");
    }

    #[test]
    fn with_no_shape_told_the_agents_pointer_is_the_dot_as_before() {
        // Guard: a server that has not said the pointer's shape.
        let (mut live, _sent) = wired();
        let t0 = Instant::now();
        assert!(arrive(&mut live, driving(None), t0));
        let over = over_the_halo(&mut live, t0, &mut Pointers::new(2.0));
        assert_eq!(over, vec![agent_dot(AT)]);
    }

    const SCALE: f64 = 2.0;

    /// Two fingers left as macOS gives them, from `from` ms: began, six
    /// moves of 48 points 8 ms apart, ended.
    fn swipe_left(from: u64) -> Vec<(u64, MouseScrollDelta, TouchPhase)> {
        let px = |x: f64| MouseScrollDelta::PixelDelta(PhysicalPosition::new(x * SCALE, 0.0));
        let mut out = vec![(from, px(0.0), TouchPhase::Started)];
        out.extend((1..=6).map(|i| (from + 8 * i, px(-48.0), TouchPhase::Moved)));
        out.push((from + 56, px(0.0), TouchPhase::Ended));
        out
    }

    /// Desktop 1 of 3 drawn here (window 5 on it, window 2 on desktop 2),
    /// by a server offering `offers`; the pointer on the bare desktop.
    fn on_the_bare_desktop(offers: Offers) -> (Live, tokio::sync::mpsc::UnboundedReceiver<ToNet>) {
        let (mut live, mut rx) = wired();
        let t0 = Instant::now();
        welcomed(&mut live, offers, t0);
        let desks = Desks { shown: 1, count: 3, others: vec![(2, vec![rest(2, RectF::new(400.0, 200.0, 700.0, 500.0))])], look: None };
        let mut f = frame(1, &[Part::Windows], vec![windows(vec![rest(5, RectF::new(300.0, 150.0, 600.0, 400.0))], vec![], desks)]);
        f.look = Some(Box::new(look(true)));
        assert!(arrive(&mut live, f, t0));
        draw(&mut live, t0);
        live.pointer(PointerMotion { seq: 1, x: 100.0, y: 640.0, time: 0 }, t0);
        sent(&mut rx);
        (live, rx)
    }

    /// What the window does with `events`: whether each asks for a frame.
    fn wheel(live: &mut Live, events: &[(u64, MouseScrollDelta, TouchPhase)], pointer: &Pointer, t0: Instant) -> Vec<bool> {
        let mut fingers = Fingers::default();
        events.iter().map(|&(n, delta, phase)| wheel_in_session(live, &mut fingers, pointer, (delta, phase), SCALE, false, t0 + Duration::from_millis(n))).collect()
    }

    type Scroll = (Axis, f64, i32, ScrollSource, bool);

    fn scrolls(inputs: impl IntoIterator<Item = Input>) -> Vec<Scroll> {
        inputs
            .into_iter()
            .filter_map(|i| match i {
                Input::Scroll { axis, amount, v120, source, stop, .. } => Some((axis, amount, v120, source, stop)),
                _ => None,
            })
            .collect()
    }

    fn inputs(told: Vec<ToNet>) -> Vec<Input> {
        told.into_iter().filter_map(|m| if let ToNet::Input(i) = m { Some(i) } else { None }).collect()
    }

    #[test]
    fn two_fingers_on_the_bare_desktop_carry_the_desktops_and_the_lift_tells_the_server() {
        let (mut live, mut rx) = on_the_bare_desktop(Offers { desk_input: true });
        let t0 = Instant::now();
        let pointer = Pointer::new(t0);
        let redraws = wheel(&mut live, &swipe_left(100), &pointer, t0);
        let told = inputs(sent(&mut rx));
        assert!(scrolls(told.clone()).is_empty(), "the bare desktop's fingers are the desktops', no scroll: {told:?}");
        assert!(redraws.iter().skip(2).all(|r| *r), "the strip moves here, under the fingers: a frame for each of their events: {redraws:?}");
        let desk: Vec<&Input> = told.iter().filter(|i| matches!(i, Input::Desk { .. })).collect();
        assert!(matches!(desk[..], [Input::Desk { to: 2, .. }]), "the lift toward desktop 2 tells the server: {told:?}");
    }

    #[test]
    fn an_older_server_scrolls_as_before() {
        // Guard: a server without `offers.desk_input` hears the fingers as
        // scroll, every event as it did, and nothing is drawn for them here.
        let (mut live, mut rx) = on_the_bare_desktop(Offers::default());
        let t0 = Instant::now();
        let pointer = Pointer::new(t0);
        let events = swipe_left(100);
        let redraws = wheel(&mut live, &events, &pointer, t0);
        let want: Vec<Scroll> = events.iter().flat_map(|&(_, delta, phase)| scrolls(pointer.scroll(delta, phase, SCALE))).collect();
        assert_eq!(scrolls(inputs(sent(&mut rx))), want, "what scroll made before");
        assert!(redraws.iter().all(|r| !r), "no frames for scroll here: {redraws:?}");
    }

    #[test]
    fn the_title_warns_while_the_servers_motion_differs() {
        assert_eq!(window_title(TITLE, false), "Remote Navision");
        let warned = window_title(TITLE, true);
        assert!(warned.starts_with("Remote Navision — "), "{warned}");
        assert!(warned.contains("обновите Remote Navision"), "{warned}");
        assert_eq!(window_title("Сервер", false), "Сервер", "the title as it was, once the sign is gone");
    }

    #[test]
    fn the_window_draws_and_scrolls_through_these() {
        // The window's loop needs a window and a GPU: what it does in a
        // session is in the two functions above, and it calls them.
        let file = include_str!("app.rs");
        let code = file.split("#[cfg(test)]\nmod tests").next().unwrap();
        assert!(code.contains("session_prims(&mut self.live"), "draw() takes the session's picture from session_prims");
        assert!(code.contains("wheel_in_session(&mut self.live"), "a wheel's event in a session goes through wheel_in_session");
        assert!(code.contains("set_title(&window_title(TITLE, warns))"), "the window's title follows window_title");
    }
}
