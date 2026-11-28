// SPDX-License-Identifier: FSL-1.1-ALv2
// Copyright (c) 2026 Sergey Nemesh <snemesh@gmail.com>
//! Test clients for the protocols that let other programs be part of the
//! desktop: a wlr-layer-shell surface (panel, wallpaper, overlay, with a
//! popup), an ext-session-lock locker, and a taskbar that prints both
//! window lists (ext-foreign-toplevel-list, wlr-foreign-toplevel-management)
//! and acts on them. Not shipped with NovaOS:
//!
//! ```text
//! cargo build --release --example shell_client
//! shell_client layer [--layer background|bottom|top|overlay] [--anchor top,bottom,left,right]
//!                    [--size WxH] [--exclusive N] [--margin N] [--color RRGGBB[AA]]
//!                    [--keyboard none|exclusive|on-demand] [--popup] [--namespace NAME] [--for SECS]
//! shell_client lock [--color RRGGBB] [--unlock-after SECS] [--force-unlock-at SECS] [--exit-after SECS] [--for SECS]
//! shell_client toplevels [--act ACTION:APP_ID:SECS]... [--for SECS]
//!     ACTION: activate close maximize unmaximize fullscreen unfullscreen
//! ```
//!
//! With `--stdin` each of them also takes commands, one per line, when a
//! check has seen what it waits for (rather than at a time guessed in
//! advance): `act ACTION APP_ID`, `unlock` (the locker's, with the lock or
//! without), `exit` (without unlocking).
//!
//! Each prints what it hears, one line per event, for
//! `scripts/check-shell-protocols` to read; on a monitor, it also prints
//! the keys and clicks that reach it.

mod commands;

use commands::Command;
use std::{
    collections::HashMap,
    io::Write,
    os::fd::AsFd,
    time::{Duration, Instant},
};
use wayland_client::{
    delegate_noop,
    globals::{registry_queue_init, GlobalListContents},
    protocol::{
        wl_buffer::WlBuffer, wl_compositor::WlCompositor, wl_keyboard, wl_output::WlOutput, wl_pointer, wl_registry::WlRegistry,
        wl_seat, wl_shm, wl_shm_pool::WlShmPool, wl_surface::WlSurface,
    },
    Connection, Dispatch, EventQueue, Proxy, QueueHandle, WEnum,
};
use wayland_protocols::{
    ext::{
        foreign_toplevel_list::v1::client::{ext_foreign_toplevel_handle_v1, ext_foreign_toplevel_list_v1},
        session_lock::v1::client::{ext_session_lock_manager_v1, ext_session_lock_surface_v1, ext_session_lock_v1},
    },
    xdg::shell::client::{xdg_popup, xdg_positioner, xdg_surface, xdg_wm_base},
};
use wayland_protocols_wlr::{
    foreign_toplevel::v1::client::{zwlr_foreign_toplevel_handle_v1, zwlr_foreign_toplevel_manager_v1},
    layer_shell::v1::client::{zwlr_layer_shell_v1, zwlr_layer_surface_v1},
};

type Res<T> = Result<T, Box<dyn std::error::Error>>;

fn main() -> Res<()> {
    let args: Vec<String> = std::env::args().skip(1).collect();
    let (mode, opts) = args.split_first().ok_or("usage: shell_client layer|lock|toplevels [options]")?;
    let opts = Opts::parse(opts)?;
    let conn = Connection::connect_to_env()?;
    let (globals, mut queue) = registry_queue_init::<App>(&conn)?;
    let qh = queue.handle();
    let mut app = App {
        compositor: globals.bind(&qh, 1..=5, ()).ok(),
        shm: globals.bind(&qh, 1..=1, ()).ok(),
        seat: globals.bind(&qh, 1..=7, ()).ok(),
        ..App::default()
    };
    for g in globals.contents().clone_list().into_iter().filter(|g| g.interface == "wl_output") {
        app.outputs.push(globals.registry().bind::<WlOutput, _, App>(g.name, g.version.min(4), &qh, ()));
    }
    queue.roundtrip(&mut app)?;
    match mode.as_str() {
        "layer" => {
            let shell: zwlr_layer_shell_v1::ZwlrLayerShellV1 = globals.bind(&qh, 1..=4, ())?;
            app.wm_base = globals.bind(&qh, 1..=5, ()).ok();
            app.layer(&shell, &opts, &qh)?;
        }
        "lock" => {
            let manager: ext_session_lock_manager_v1::ExtSessionLockManagerV1 = globals.bind(&qh, 1..=1, ())?;
            app.lock(&manager, &opts, &qh)?;
        }
        "toplevels" => {
            let ext = globals.bind::<ext_foreign_toplevel_list_v1::ExtForeignToplevelListV1, _, _>(&qh, 1..=1, ());
            let wlr = globals.bind::<zwlr_foreign_toplevel_manager_v1::ZwlrForeignToplevelManagerV1, _, _>(&qh, 1..=3, ());
            say(&format!("bound ext={} wlr={}", ext.is_ok(), wlr.is_ok()));
        }
        other => return Err(format!("unknown mode {other}").into()),
    }
    app.opts = opts;
    run(&mut app, &mut queue)
}

/// Dispatch until `--for` runs out (forever without it), carrying out the
/// timed actions on the way and, with `--stdin`, the commands of a check.
/// Between them it sleeps on the Wayland socket and stdin until the next
/// timed action: a client that sits still wakes nobody, so a check can
/// tell a quiet desk from a busy one (`scripts/headless_wait.py`).
fn run(app: &mut App, queue: &mut EventQueue<App>) -> Res<()> {
    use std::os::fd::AsRawFd;
    let qh = queue.handle();
    let mut stdin = app.opts.stdin.then(commands::Stdin::new);
    loop {
        queue.dispatch_pending(app)?;
        let t = app.start.elapsed().as_secs_f64();
        app.timed(t, &qh)?;
        for cmd in stdin.as_mut().map(commands::Stdin::take).unwrap_or_default() {
            match cmd {
                Command::Act(action, app_id) => app.act(&action, &app_id)?,
                Command::Unlock => app.unlock(),
                Command::Exit => {
                    say("exiting without unlocking");
                    std::process::exit(0);
                }
            }
        }
        if app.done || app.opts.run_for.is_some_and(|s| t >= s) {
            queue.roundtrip(app)?;
            return Ok(());
        }
        queue.flush()?;
        let Some(guard) = queue.prepare_read() else { continue };
        let wait_ms = app.next_due().map_or(-1, |due| ((due - t).max(0.0) * 1000.0).ceil() as i32);
        let listen = |fd: i32| libc::pollfd { fd, events: libc::POLLIN, revents: 0 };
        let mut fds = vec![listen(guard.connection_fd().as_raw_fd())];
        if stdin.as_ref().is_some_and(|s| s.open()) {
            fds.push(listen(libc::STDIN_FILENO));
        }
        // Safety: `fds` lives across the call and its length is given.
        let ready = unsafe { libc::poll(fds.as_mut_ptr(), fds.len() as libc::nfds_t, wait_ms) };
        if ready > 0 && fds[0].revents != 0 {
            guard.read()?;
        } else {
            drop(guard);
        }
        if ready > 0 && fds.get(1).is_some_and(|f| f.revents != 0) {
            if let Some(s) = stdin.as_mut() {
                s.fill();
            }
        }
    }
}

pub(crate) fn say(line: &str) {
    let mut out = std::io::stdout().lock();
    let _ = writeln!(out, "{line}");
    let _ = out.flush();
}

#[derive(Default)]
struct Opts {
    layer: String,
    anchor: String,
    size: (u32, u32),
    exclusive: i32,
    margin: i32,
    color: u32,
    keyboard: String,
    popup: bool,
    namespace: String,
    unlock_after: Option<f64>,
    force_unlock_at: Option<f64>,
    exit_after: Option<f64>,
    run_for: Option<f64>,
    acts: Vec<(String, String, f64)>,
    /// Commands come on stdin ([`Command`]).
    stdin: bool,
}


impl Opts {
    fn parse(args: &[String]) -> Res<Self> {
        let mut o = Opts {
            layer: "top".into(),
            keyboard: "none".into(),
            namespace: "shell-client".into(),
            color: 0xFF3060C0,
            ..Opts::default()
        };
        let mut it = args.iter();
        while let Some(a) = it.next() {
            let mut val = || it.next().cloned().ok_or_else(|| format!("{a} needs a value"));
            match a.as_str() {
                "--layer" => o.layer = val()?,
                "--anchor" => o.anchor = val()?,
                "--size" => {
                    let v = val()?;
                    let (w, h) = v.split_once('x').ok_or("--size WxH")?;
                    o.size = (w.parse()?, h.parse()?);
                }
                "--exclusive" => o.exclusive = val()?.parse()?,
                "--margin" => o.margin = val()?.parse()?,
                "--color" => {
                    let v = val()?;
                    let rgb = u32::from_str_radix(&v[..6], 16)?;
                    let alpha = if v.len() >= 8 { u32::from_str_radix(&v[6..8], 16)? } else { 0xFF };
                    o.color = alpha << 24 | rgb;
                }
                "--keyboard" => o.keyboard = val()?,
                "--popup" => o.popup = true,
                "--namespace" => o.namespace = val()?,
                "--unlock-after" => o.unlock_after = Some(val()?.parse()?),
                "--force-unlock-at" => o.force_unlock_at = Some(val()?.parse()?),
                "--exit-after" => o.exit_after = Some(val()?.parse()?),
                "--for" => o.run_for = Some(val()?.parse()?),
                "--stdin" => o.stdin = true,
                "--act" => {
                    let v = val()?;
                    let mut parts = v.splitn(3, ':');
                    let (Some(action), Some(app_id), Some(at)) = (parts.next(), parts.next(), parts.next()) else {
                        return Err("--act ACTION:APP_ID:SECS".into());
                    };
                    o.acts.push((action.into(), app_id.into(), at.parse()?));
                }
                other => return Err(format!("unknown option {other}").into()),
            }
        }
        Ok(o)
    }
}

/// When the client started; timed options count from here.
struct Started(Instant);

impl Default for Started {
    fn default() -> Self {
        Self(Instant::now())
    }
}

impl Started {
    fn elapsed(&self) -> Duration {
        self.0.elapsed()
    }
}

/// A toplevel as one of the lists describes it.
#[derive(Default, Clone)]
struct Listed {
    title: String,
    app_id: String,
    state: Vec<u32>,
}

#[derive(Default)]
struct App {
    start: Started,
    opts: Opts,
    done: bool,
    compositor: Option<WlCompositor>,
    shm: Option<wl_shm::WlShm>,
    seat: Option<wl_seat::WlSeat>,
    wm_base: Option<xdg_wm_base::XdgWmBase>,
    outputs: Vec<WlOutput>,
    // layer
    layer_surface: Option<(WlSurface, zwlr_layer_surface_v1::ZwlrLayerSurfaceV1)>,
    popup: Option<(WlSurface, xdg_surface::XdgSurface, xdg_popup::XdgPopup)>,
    configured: (u32, u32),
    // lock
    lock: Option<ext_session_lock_v1::ExtSessionLockV1>,
    lock_surfaces: Vec<(WlSurface, ext_session_lock_surface_v1::ExtSessionLockSurfaceV1)>,
    locked_at: Option<f64>,
    // toplevels
    ext: HashMap<u32, Listed>,
    wlr: HashMap<u32, (zwlr_foreign_toplevel_handle_v1::ZwlrForeignToplevelHandleV1, Listed)>,
    acted: usize,
    keyboard: Option<wl_keyboard::WlKeyboard>,
    pointer: Option<wl_pointer::WlPointer>,
}

impl App {
    fn layer(&mut self, shell: &zwlr_layer_shell_v1::ZwlrLayerShellV1, o: &Opts, qh: &QueueHandle<Self>) -> Res<()> {
        use zwlr_layer_shell_v1::Layer;
        use zwlr_layer_surface_v1::{Anchor, KeyboardInteractivity};
        let layer = match o.layer.as_str() {
            "background" => Layer::Background,
            "bottom" => Layer::Bottom,
            "top" => Layer::Top,
            "overlay" => Layer::Overlay,
            other => return Err(format!("unknown layer {other}").into()),
        };
        let surface = self.compositor.as_ref().ok_or("no wl_compositor")?.create_surface(qh, ());
        let ls = shell.get_layer_surface(&surface, None, layer, o.namespace.clone(), qh, ());
        let mut anchor = Anchor::empty();
        for edge in o.anchor.split(',').filter(|e| !e.is_empty()) {
            anchor |= match edge {
                "top" => Anchor::Top,
                "bottom" => Anchor::Bottom,
                "left" => Anchor::Left,
                "right" => Anchor::Right,
                other => return Err(format!("unknown edge {other}").into()),
            };
        }
        ls.set_anchor(anchor);
        ls.set_size(o.size.0, o.size.1);
        ls.set_exclusive_zone(o.exclusive);
        ls.set_margin(o.margin, o.margin, o.margin, o.margin);
        ls.set_keyboard_interactivity(match o.keyboard.as_str() {
            "exclusive" => KeyboardInteractivity::Exclusive,
            "on-demand" => KeyboardInteractivity::OnDemand,
            _ => KeyboardInteractivity::None,
        });
        surface.commit();
        self.layer_surface = Some((surface, ls));
        Ok(())
    }

    fn lock(&mut self, manager: &ext_session_lock_manager_v1::ExtSessionLockManagerV1, _o: &Opts, qh: &QueueHandle<Self>) -> Res<()> {
        let lock = manager.lock(qh, ());
        let compositor = self.compositor.clone().ok_or("no wl_compositor")?;
        for output in &self.outputs {
            let surface = compositor.create_surface(qh, ());
            let ls = lock.get_lock_surface(&surface, output, qh, ());
            self.lock_surfaces.push((surface, ls));
        }
        self.lock = Some(lock);
        say("lock requested");
        Ok(())
    }

    /// A buffer of one color (ARGB, premultiplied here), with a lighter
    /// square in the middle so screenshots show the surface's extent.
    fn buffer(&self, w: u32, h: u32, color: u32, qh: &QueueHandle<Self>) -> Res<WlBuffer> {
        let shm = self.shm.as_ref().ok_or("no wl_shm")?;
        let (w, h) = (w.max(1), h.max(1));
        let a = color >> 24;
        let premul = |c: u32| (c * a / 255) & 0xFF;
        let px = a << 24 | premul(color >> 16 & 0xFF) << 16 | premul(color >> 8 & 0xFF) << 8 | premul(color & 0xFF);
        let light = a << 24 | premul(0xF0) << 16 | premul(0xF0) << 8 | premul(0xF0);
        let mut data = Vec::with_capacity((w * h * 4) as usize);
        let (bw, bh) = (w / 4, h / 4);
        for y in 0..h {
            for x in 0..w {
                let inner = x >= (w - bw) / 2 && x < (w + bw) / 2 && y >= (h - bh) / 2 && y < (h + bh) / 2 && bw > 8 && bh > 8;
                data.extend_from_slice(&(if inner { light } else { px }).to_le_bytes());
            }
        }
        let path = std::env::temp_dir().join(format!("shell-client-{}-{}", std::process::id(), self.start.elapsed().as_nanos()));
        let mut file = std::fs::OpenOptions::new().read(true).write(true).create_new(true).open(&path)?;
        std::fs::remove_file(&path)?;
        file.write_all(&data)?;
        let pool = shm.create_pool(file.as_fd(), data.len() as i32, qh, ());
        let buffer = pool.create_buffer(0, w as i32, h as i32, (w * 4) as i32, wl_shm::Format::Argb8888, qh, ());
        pool.destroy();
        Ok(buffer)
    }

    fn show(&self, surface: &WlSurface, w: u32, h: u32, color: u32, qh: &QueueHandle<Self>) -> Res<()> {
        let buffer = self.buffer(w, h, color, qh)?;
        surface.attach(Some(&buffer), 0, 0);
        surface.damage_buffer(0, 0, w as i32, h as i32);
        surface.commit();
        Ok(())
    }

    fn open_popup(&mut self, qh: &QueueHandle<Self>) -> Res<()> {
        let (Some(wm_base), Some((_, ls))) = (&self.wm_base, &self.layer_surface) else { return Ok(()) };
        let surface = self.compositor.as_ref().ok_or("no wl_compositor")?.create_surface(qh, ());
        let xs = wm_base.get_xdg_surface(&surface, qh, ());
        let positioner = wm_base.create_positioner(qh, ());
        positioner.set_size(220, 140);
        // Under the left end of the panel, as a panel's menu opens.
        positioner.set_anchor_rect(16, 0, 40, self.configured.1.max(1) as i32);
        positioner.set_anchor(xdg_positioner::Anchor::BottomLeft);
        positioner.set_gravity(xdg_positioner::Gravity::BottomRight);
        let popup = xs.get_popup(None, &positioner, qh, ());
        ls.get_popup(&popup);
        surface.commit();
        positioner.destroy();
        self.popup = Some((surface, xs, popup));
        Ok(())
    }

    /// The locker unlocks now: with the lock it holds, or, without one,
    /// tries anyway (a locker that never got the lock).
    fn unlock(&mut self) {
        let Some(lock) = self.lock.take() else { return say("unlock sent without the lock") };
        if self.locked_at.is_none() {
            lock.unlock_and_destroy();
            return say("unlock sent without the lock");
        }
        for (surface, ls) in self.lock_surfaces.drain(..) {
            ls.destroy();
            surface.destroy();
        }
        lock.unlock_and_destroy();
        say("unlock sent");
        self.done = true;
    }

    /// `action` on the window of `app_id`, as a taskbar asks it.
    fn act(&mut self, action: &str, app_id: &str) -> Res<()> {
        let Some(handle) = self.wlr.values().find(|(_, l)| l.app_id == app_id).map(|(h, _)| h.clone()) else {
            say(&format!("act {action} {app_id}: no such window"));
            return Ok(());
        };
        match action {
            "activate" => {
                if let Some(seat) = &self.seat {
                    handle.activate(seat);
                }
            }
            "close" => handle.close(),
            "maximize" => handle.set_maximized(),
            "unmaximize" => handle.unset_maximized(),
            "fullscreen" => handle.set_fullscreen(None),
            "unfullscreen" => handle.unset_fullscreen(),
            other => return Err(format!("unknown action {other}").into()),
        }
        say(&format!("act {action} {app_id}"));
        Ok(())
    }

    /// When the next timed action is due, in seconds since the start.
    fn next_due(&self) -> Option<f64> {
        let unlock = self.opts.unlock_after.zip(self.locked_at).filter(|_| self.lock.is_some()).map(|(after, at)| at + after);
        let act = self.opts.acts.get(self.acted).map(|(_, _, at)| *at);
        [unlock, self.opts.force_unlock_at, self.opts.exit_after, self.opts.run_for, act].into_iter().flatten().reduce(f64::min)
    }

    fn timed(&mut self, t: f64, qh: &QueueHandle<Self>) -> Res<()> {
        let since_lock = self.locked_at.map(|at| t - at);
        if let (Some(after), Some(since)) = (self.opts.unlock_after, since_lock) {
            if since >= after {
                if let Some(lock) = self.lock.take() {
                    for (surface, ls) in self.lock_surfaces.drain(..) {
                        ls.destroy();
                        surface.destroy();
                    }
                    lock.unlock_and_destroy();
                    say("unlock sent");
                    self.done = true;
                }
            }
        }
        // A locker that never got the lock tries to unlock anyway.
        if self.opts.force_unlock_at.is_some_and(|at| t >= at) {
            self.opts.force_unlock_at = None;
            if let Some(lock) = self.lock.take() {
                lock.unlock_and_destroy();
                say("unlock sent without the lock");
            }
        }
        if let Some(after) = self.opts.exit_after {
            if t >= after {
                say("exiting without unlocking");
                std::process::exit(0);
            }
        }
        while let Some((action, app_id, at)) = self.opts.acts.get(self.acted).cloned() {
            if t < at {
                break;
            }
            self.acted += 1;
            self.act(&action, &app_id)?;
        }
        let _ = qh;
        Ok(())
    }
}

impl Dispatch<WlRegistry, GlobalListContents> for App {
    fn event(_: &mut Self, _: &WlRegistry, _: wayland_client::protocol::wl_registry::Event, _: &GlobalListContents, _: &Connection, _: &QueueHandle<Self>) {}
}

delegate_noop!(App: ignore WlCompositor);
delegate_noop!(App: ignore WlSurface);
delegate_noop!(App: ignore WlShmPool);
delegate_noop!(App: ignore WlBuffer);
delegate_noop!(App: ignore wl_shm::WlShm);
delegate_noop!(App: ignore WlOutput);
delegate_noop!(App: ignore zwlr_layer_shell_v1::ZwlrLayerShellV1);
delegate_noop!(App: ignore xdg_positioner::XdgPositioner);
delegate_noop!(App: ignore ext_session_lock_manager_v1::ExtSessionLockManagerV1);

impl Dispatch<wl_seat::WlSeat, ()> for App {
    fn event(app: &mut Self, seat: &wl_seat::WlSeat, event: wl_seat::Event, _: &(), _: &Connection, qh: &QueueHandle<Self>) {
        if let wl_seat::Event::Capabilities { capabilities: WEnum::Value(caps) } = event {
            if caps.contains(wl_seat::Capability::Keyboard) && app.keyboard.is_none() {
                app.keyboard = Some(seat.get_keyboard(qh, ()));
            }
            if caps.contains(wl_seat::Capability::Pointer) && app.pointer.is_none() {
                app.pointer = Some(seat.get_pointer(qh, ()));
            }
        }
    }
}

impl Dispatch<wl_keyboard::WlKeyboard, ()> for App {
    fn event(_: &mut Self, _: &wl_keyboard::WlKeyboard, event: wl_keyboard::Event, _: &(), _: &Connection, _: &QueueHandle<Self>) {
        match event {
            wl_keyboard::Event::Enter { .. } => say("keyboard enter"),
            wl_keyboard::Event::Leave { .. } => say("keyboard leave"),
            wl_keyboard::Event::Key { key, state, .. } => say(&format!("key {key} {state:?}")),
            _ => {}
        }
    }
}

impl Dispatch<wl_pointer::WlPointer, ()> for App {
    fn event(_: &mut Self, _: &wl_pointer::WlPointer, event: wl_pointer::Event, _: &(), _: &Connection, _: &QueueHandle<Self>) {
        match event {
            wl_pointer::Event::Enter { surface_x, surface_y, .. } => say(&format!("pointer enter {surface_x:.0},{surface_y:.0}")),
            wl_pointer::Event::Leave { .. } => say("pointer leave"),
            wl_pointer::Event::Button { button, state, .. } => say(&format!("button {button:#x} {state:?}")),
            _ => {}
        }
    }
}

impl Dispatch<xdg_wm_base::XdgWmBase, ()> for App {
    fn event(_: &mut Self, base: &xdg_wm_base::XdgWmBase, event: xdg_wm_base::Event, _: &(), _: &Connection, _: &QueueHandle<Self>) {
        if let xdg_wm_base::Event::Ping { serial } = event {
            base.pong(serial);
        }
    }
}

impl Dispatch<zwlr_layer_surface_v1::ZwlrLayerSurfaceV1, ()> for App {
    fn event(app: &mut Self, ls: &zwlr_layer_surface_v1::ZwlrLayerSurfaceV1, event: zwlr_layer_surface_v1::Event, _: &(), _: &Connection, qh: &QueueHandle<Self>) {
        match event {
            zwlr_layer_surface_v1::Event::Configure { serial, width, height } => {
                ls.ack_configure(serial);
                let w = if width > 0 { width } else { app.opts.size.0 };
                let h = if height > 0 { height } else { app.opts.size.1 };
                say(&format!("layer configure {width}x{height}"));
                let first = app.configured == (0, 0);
                app.configured = (w, h);
                if let Some((surface, _)) = app.layer_surface.clone() {
                    if let Err(err) = app.show(&surface, w, h, app.opts.color, qh) {
                        say(&format!("error {err}"));
                    }
                }
                if first && app.opts.popup {
                    if let Err(err) = app.open_popup(qh) {
                        say(&format!("error {err}"));
                    }
                }
            }
            zwlr_layer_surface_v1::Event::Closed => {
                say("layer closed");
                app.done = true;
            }
            _ => {}
        }
    }
}

impl Dispatch<xdg_surface::XdgSurface, ()> for App {
    fn event(app: &mut Self, xs: &xdg_surface::XdgSurface, event: xdg_surface::Event, _: &(), _: &Connection, qh: &QueueHandle<Self>) {
        if let xdg_surface::Event::Configure { serial } = event {
            xs.ack_configure(serial);
            if let Some((surface, ..)) = app.popup.clone() {
                if let Err(err) = app.show(&surface, 220, 140, 0xFFE0A030, qh) {
                    say(&format!("error {err}"));
                }
            }
        }
    }
}

impl Dispatch<xdg_popup::XdgPopup, ()> for App {
    fn event(_: &mut Self, _: &xdg_popup::XdgPopup, event: xdg_popup::Event, _: &(), _: &Connection, _: &QueueHandle<Self>) {
        match event {
            xdg_popup::Event::Configure { x, y, width, height } => say(&format!("popup configure {x},{y} {width}x{height}")),
            xdg_popup::Event::PopupDone => say("popup done"),
            _ => {}
        }
    }
}

impl Dispatch<ext_session_lock_v1::ExtSessionLockV1, ()> for App {
    fn event(app: &mut Self, _: &ext_session_lock_v1::ExtSessionLockV1, event: ext_session_lock_v1::Event, _: &(), _: &Connection, _: &QueueHandle<Self>) {
        match event {
            ext_session_lock_v1::Event::Locked => {
                say("locked");
                app.locked_at = Some(app.start.elapsed().as_secs_f64());
            }
            ext_session_lock_v1::Event::Finished => {
                say("finished");
                // Unless it is to try unlocking a lock it never got (at a
                // time, or when a check tells it).
                app.done = app.opts.force_unlock_at.is_none() && !app.opts.stdin;
            }
            _ => {}
        }
    }
}

impl Dispatch<ext_session_lock_surface_v1::ExtSessionLockSurfaceV1, ()> for App {
    fn event(app: &mut Self, ls: &ext_session_lock_surface_v1::ExtSessionLockSurfaceV1, event: ext_session_lock_surface_v1::Event, _: &(), _: &Connection, qh: &QueueHandle<Self>) {
        if let ext_session_lock_surface_v1::Event::Configure { serial, width, height } = event {
            ls.ack_configure(serial);
            say(&format!("lock surface configure {width}x{height}"));
            let surface = app.lock_surfaces.iter().find(|(_, s)| s == ls).map(|(s, _)| s.clone());
            if let Some(surface) = surface {
                if let Err(err) = app.show(&surface, width, height, app.opts.color, qh) {
                    say(&format!("error {err}"));
                }
            }
        }
    }
}

impl Dispatch<ext_foreign_toplevel_list_v1::ExtForeignToplevelListV1, ()> for App {
    fn event(_: &mut Self, _: &ext_foreign_toplevel_list_v1::ExtForeignToplevelListV1, event: ext_foreign_toplevel_list_v1::Event, _: &(), _: &Connection, _: &QueueHandle<Self>) {
        if let ext_foreign_toplevel_list_v1::Event::Finished = event {
            say("ext finished");
        }
    }

    wayland_client::event_created_child!(App, ext_foreign_toplevel_list_v1::ExtForeignToplevelListV1, [
        ext_foreign_toplevel_list_v1::EVT_TOPLEVEL_OPCODE => (ext_foreign_toplevel_handle_v1::ExtForeignToplevelHandleV1, ()),
    ]);
}

impl Dispatch<ext_foreign_toplevel_handle_v1::ExtForeignToplevelHandleV1, ()> for App {
    fn event(app: &mut Self, handle: &ext_foreign_toplevel_handle_v1::ExtForeignToplevelHandleV1, event: ext_foreign_toplevel_handle_v1::Event, _: &(), _: &Connection, _: &QueueHandle<Self>) {
        use ext_foreign_toplevel_handle_v1::Event;
        let id = handle.id().protocol_id();
        let entry = app.ext.entry(id).or_default();
        match event {
            Event::Title { title } => entry.title = title,
            Event::AppId { app_id } => entry.app_id = app_id,
            Event::Done => say(&format!("ext done {id} app_id={} title={:?}", entry.app_id, entry.title)),
            Event::Closed => {
                say(&format!("ext closed {id} app_id={}", entry.app_id));
                app.ext.remove(&id);
                handle.destroy();
            }
            _ => {}
        }
    }
}

impl Dispatch<zwlr_foreign_toplevel_manager_v1::ZwlrForeignToplevelManagerV1, ()> for App {
    fn event(_: &mut Self, _: &zwlr_foreign_toplevel_manager_v1::ZwlrForeignToplevelManagerV1, event: zwlr_foreign_toplevel_manager_v1::Event, _: &(), _: &Connection, _: &QueueHandle<Self>) {
        if let zwlr_foreign_toplevel_manager_v1::Event::Finished = event {
            say("wlr finished");
        }
    }

    wayland_client::event_created_child!(App, zwlr_foreign_toplevel_manager_v1::ZwlrForeignToplevelManagerV1, [
        zwlr_foreign_toplevel_manager_v1::EVT_TOPLEVEL_OPCODE => (zwlr_foreign_toplevel_handle_v1::ZwlrForeignToplevelHandleV1, ()),
    ]);
}

impl Dispatch<zwlr_foreign_toplevel_handle_v1::ZwlrForeignToplevelHandleV1, ()> for App {
    fn event(app: &mut Self, handle: &zwlr_foreign_toplevel_handle_v1::ZwlrForeignToplevelHandleV1, event: zwlr_foreign_toplevel_handle_v1::Event, _: &(), _: &Connection, _: &QueueHandle<Self>) {
        use zwlr_foreign_toplevel_handle_v1::Event;
        let id = handle.id().protocol_id();
        let (_, entry) = app.wlr.entry(id).or_insert_with(|| (handle.clone(), Listed::default()));
        match event {
            Event::Title { title } => entry.title = title,
            Event::AppId { app_id } => entry.app_id = app_id,
            Event::State { state } => {
                entry.state = state.as_chunks::<4>().0.iter().map(|c| u32::from_ne_bytes([c[0], c[1], c[2], c[3]])).collect();
            }
            Event::OutputEnter { .. } => say(&format!("wlr output_enter {id}")),
            Event::Done => {
                let names: Vec<&str> = entry
                    .state
                    .iter()
                    .map(|s| match s {
                        0 => "maximized",
                        1 => "minimized",
                        2 => "activated",
                        3 => "fullscreen",
                        _ => "?",
                    })
                    .collect();
                say(&format!("wlr done {id} app_id={} title={:?} state=[{}]", entry.app_id, entry.title, names.join(",")));
            }
            Event::Closed => {
                say(&format!("wlr closed {id} app_id={}", entry.app_id));
                app.wlr.remove(&id);
                handle.destroy();
            }
            _ => {}
        }
    }
}
