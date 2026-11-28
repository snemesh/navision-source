// SPDX-License-Identifier: FSL-1.1-ALv2
// Copyright (c) 2026 Sergey Nemesh <snemesh@gmail.com>
//! Test window for `scripts/check-remote`: a `wl_shm` window whose pixels
//! are known, to compare with what a Remote Navision client put together
//! from the server's tiles. Not shipped with NovaOS:
//!
//! ```text
//! cargo build --release -p nova-comp --example remote_window
//! remote_window [--size WxH] [--dump PATH]
//! ```
//!
//! It scrolls lines of text-like cells up by one line per frame callback
//! (a terminal printing), so it draws only while NovaOS lets it. A key
//! (any) stops it: it draws one still frame with a new stamp in its corner,
//! damaging only the stamp, writes that frame's pixels to `--dump` (rows
//! of B, G, R, 255 as `wl_shm` XRGB8888 lays them) and prints `still N`;
//! the next key starts it again. Lines on stdout: `drew N` per frame,
//! `key CODE` per key pressed. A buffer is drawn into only after NovaOS
//! released it, as a real program does.
//!
//! `--sub PATH`: a 64 × 64 subsurface at (200, 100), as a browser's video
//! is, its pixels written to PATH. `--popup PATH`: the key P (evdev 25)
//! opens a 120 × 80 popup at (40, 60), as a menu is (`popup shown`), and
//! closes it again (`popup closed`); its pixels are written to PATH. Both
//! are drawn once.
//!
//! The top [`HEADER`] points are its own header bar, as a client-side
//! decorated program has: a left press there asks NovaOS to move the
//! window (`xdg_toplevel.move`) and prints `move asked`.

use std::{
    io::Write,
    os::{fd::AsFd, unix::fs::FileExt},
};
use wayland_client::{
    delegate_noop,
    globals::{registry_queue_init, GlobalListContents},
    protocol::{
        wl_buffer::{self, WlBuffer},
        wl_callback::WlCallback,
        wl_compositor::WlCompositor,
        wl_keyboard::{self, WlKeyboard},
        wl_pointer::{self, WlPointer},
        wl_registry::WlRegistry,
        wl_seat::{self, WlSeat},
        wl_shm,
        wl_shm_pool::WlShmPool,
        wl_subcompositor::WlSubcompositor,
        wl_subsurface::WlSubsurface,
        wl_surface::WlSurface,
    },
    Connection, Dispatch, QueueHandle, WEnum,
};
use wayland_protocols::xdg::shell::client::{xdg_popup, xdg_positioner, xdg_surface, xdg_toplevel, xdg_wm_base};

type Res<T> = Result<T, Box<dyn std::error::Error>>;

/// How tall its own header bar is, from the top: a press there moves it.
const HEADER: f64 = 32.0;
/// The left button (evdev `BTN_LEFT`).
const BTN_LEFT: u32 = 0x110;

/// A cell of text: 8 × 16 pixels.
const CELL: (i32, i32) = (8, 16);
/// Where the stamp is, and its size.
const STAMP: (i32, i32, i32, i32) = (16, 16, 96, 48);

fn say(line: std::fmt::Arguments) {
    let mut out = std::io::stdout().lock();
    let _ = out.write_fmt(line);
    let _ = out.write_all(b"\n");
    let _ = out.flush();
}

/// The key that opens and closes the popup: P.
const POPUP_KEY: u32 = 25;
const POPUP: (i32, i32, i32, i32) = (40, 60, 120, 80);
const SUB: (i32, i32, i32, i32) = (200, 100, 64, 64);

/// A buffer of its own, `w` × `h`, drawn once with `seed`'s lines; its
/// pixels go to `dump`.
fn once(shm: &wl_shm::WlShm, qh: &QueueHandle<App>, w: i32, h: i32, seed: u32, dump: &str) -> Res<WlBuffer> {
    let bytes = paint(w, h, seed, seed);
    let file = memfd()?;
    file.set_len(bytes.len() as u64)?;
    file.write_at(&bytes, 0)?;
    std::fs::write(dump, &bytes)?;
    let pool = shm.create_pool(file.as_fd(), bytes.len() as i32, qh, ());
    let buffer = pool.create_buffer(0, w, h, w * 4, wl_shm::Format::Xrgb8888, qh, usize::MAX);
    pool.destroy();
    Ok(buffer)
}

/// A file only the compositor and this program share, gone from the folder at once.
fn memfd() -> Res<std::fs::File> {
    static N: std::sync::atomic::AtomicU32 = std::sync::atomic::AtomicU32::new(0);
    let dir = std::env::var("XDG_RUNTIME_DIR")?;
    let path = format!("{dir}/remote-window-{}-{}", std::process::id(), N.fetch_add(1, std::sync::atomic::Ordering::Relaxed));
    let file = std::fs::File::options().read(true).write(true).create_new(true).open(&path)?;
    std::fs::remove_file(&path)?;
    Ok(file)
}

/// The popup, while it is open.
struct Popup {
    surface: WlSurface,
    xdg: xdg_surface::XdgSurface,
    popup: xdg_popup::XdgPopup,
    buffer: Option<WlBuffer>,
}

/// A small hash, for cells that look like text.
fn mix(a: u32, b: u32) -> u32 {
    let mut h = a.wrapping_mul(0x9E37_79B1) ^ b.wrapping_mul(0x85EB_CA77);
    h ^= h >> 15;
    h = h.wrapping_mul(0x2C1B_3C6D);
    h ^ (h >> 13)
}

/// The window's pixels with its lines scrolled up by `lines` and `stamp`
/// in its corner.
fn paint(w: i32, h: i32, lines: u32, stamp: u32) -> Vec<u8> {
    let mut px = vec![0u8; (w * h * 4) as usize];
    paint_rows(&mut px, w, 0..h, lines, stamp);
    px
}

/// Rows `ys` of `px` as [`paint`] draws them.
fn paint_rows(px: &mut [u8], w: i32, ys: std::ops::Range<i32>, lines: u32, stamp: u32) {
    for y in ys {
        let row = (y / CELL.1) as u32 + lines;
        for x in 0..w {
            let col = (x / CELL.0) as u32;
            let cell = mix(col, row);
            // Blank cells, and ink in the rest where the cell's bits say.
            let ink = !cell.is_multiple_of(5) && (mix(cell, (x % CELL.0 + (y % CELL.1) * CELL.0) as u32) & 3) == 0;
            let mut bgra = if ink { [210, 230, 220, 255] } else { [40, 30, 28, 255] };
            let (sx, sy, sw, sh) = STAMP;
            if (sx..sx + sw).contains(&x) && (sy..sy + sh).contains(&y) {
                let c = mix(stamp, 7);
                bgra = [c as u8, (c >> 8) as u8, (c >> 16) as u8, 255];
            }
            let i = ((y * w + x) * 4) as usize;
            px[i..i + 4].copy_from_slice(&bgra);
        }
    }
}

/// The last frame's pixels, `px` with its lines scrolled up by `lines`,
/// made the next one's as a terminal makes it: the lines that stay move
/// up, only the new ones at the bottom and the stamp are drawn. The same
/// pixels as [`paint`], at a fraction of its cost: a window of 4 Mp draws
/// its frame well within a period of 60 Hz, so what is measured with it
/// is the server, not this program.
fn scroll(px: &mut [u8], w: i32, h: i32, lines: u32, to: u32, stamp: u32) {
    let by = (to - lines) as i32 * CELL.1;
    if by >= h {
        paint_rows(px, w, 0..h, to, stamp);
        return;
    }
    if by > 0 {
        px.copy_within((by * w * 4) as usize.., 0);
        paint_rows(px, w, h - by..h, to, stamp);
    }
    // The stamp moved up with the lines: its rows drawn again, the new one in them.
    let (_, sy, _, sh) = STAMP;
    paint_rows(px, w, 0..(sy + sh).min(h), to, stamp);
}

struct App {
    surface: WlSurface,
    buffers: [WlBuffer; 2],
    /// Attached and not released yet.
    busy: [bool; 2],
    file: std::fs::File,
    size: (i32, i32),
    dump: Option<String>,
    configured: bool,
    /// Waiting for a buffer to draw the next frame into.
    want: bool,
    still: bool,
    lines: u32,
    stamp: u32,
    frames: u64,
    closed: bool,
    shm: wl_shm::WlShm,
    compositor: WlCompositor,
    wm: xdg_wm_base::XdgWmBase,
    xdg: xdg_surface::XdgSurface,
    popup_dump: Option<String>,
    popup: Option<Popup>,
    toplevel: xdg_toplevel::XdgToplevel,
    seat: WlSeat,
    /// The pointer's height in the window; none off it.
    pointer_y: Option<f64>,
    /// The last frame's pixels and its lines, for the next frame ([`scroll`]).
    px: Vec<u8>,
    px_lines: u32,
}

impl App {
    /// Open the popup, or close it.
    fn toggle_popup(&mut self, qh: &QueueHandle<Self>) {
        if let Some(p) = self.popup.take() {
            p.popup.destroy();
            p.xdg.destroy();
            p.surface.destroy();
            if let Some(b) = p.buffer {
                b.destroy();
            }
            say(format_args!("popup closed"));
            return;
        }
        let (x, y, w, h) = POPUP;
        let positioner = self.wm.create_positioner(qh, ());
        positioner.set_size(w, h);
        positioner.set_anchor_rect(x, y, 1, 1);
        positioner.set_anchor(xdg_positioner::Anchor::TopLeft);
        positioner.set_gravity(xdg_positioner::Gravity::BottomRight);
        let surface = self.compositor.create_surface(qh, ());
        let xdg = self.wm.get_xdg_surface(&surface, qh, 1u8);
        let popup = xdg.get_popup(Some(&self.xdg), &positioner, qh, ());
        positioner.destroy();
        surface.commit();
        self.popup = Some(Popup { surface, xdg, popup, buffer: None });
    }

    /// The popup was configured: it draws its only frame.
    fn draw_popup(&mut self, qh: &QueueHandle<Self>) {
        let (_, _, w, h) = POPUP;
        let dump = self.popup_dump.clone().unwrap_or_else(|| "/dev/null".into());
        let Some(p) = self.popup.as_mut().filter(|p| p.buffer.is_none()) else { return };
        match once(&self.shm, qh, w, h, 77, &dump) {
            Ok(buffer) => {
                p.surface.attach(Some(&buffer), 0, 0);
                p.surface.damage_buffer(0, 0, w, h);
                p.surface.commit();
                p.buffer = Some(buffer);
                say(format_args!("popup shown"));
            }
            Err(err) => say(format_args!("# cannot draw the popup: {err}")),
        }
    }

    /// The next frame, into a buffer NovaOS let go of; with none free, it
    /// waits for a release.
    fn draw(&mut self, qh: &QueueHandle<Self>) {
        let Some(i) = (0..2).find(|&i| !self.busy[i]) else {
            self.want = true;
            return;
        };
        self.want = false;
        // A still frame keeps the lines of the last one: only its stamp changes.
        if !self.still && self.frames > 0 {
            self.lines += 1;
        }
        let (w, h) = self.size;
        if self.px.len() == (w * h * 4) as usize && self.px_lines <= self.lines {
            scroll(&mut self.px, w, h, self.px_lines, self.lines, self.stamp);
        } else {
            self.px = paint(w, h, self.lines, self.stamp);
        }
        self.px_lines = self.lines;
        let bytes = &self.px;
        if let Err(err) = self.file.write_at(bytes, i as u64 * (w * h * 4) as u64) {
            say(format_args!("# cannot draw: {err}"));
            self.closed = true;
            return;
        }
        self.surface.attach(Some(&self.buffers[i]), 0, 0);
        self.busy[i] = true;
        if self.still {
            let (x, y, sw, sh) = STAMP;
            self.surface.damage_buffer(x, y, sw, sh);
            if let Some(path) = &self.dump {
                if let Err(err) = std::fs::write(path, bytes) {
                    say(format_args!("# cannot dump: {err}"));
                }
            }
        } else {
            self.surface.damage_buffer(0, 0, w, h);
            self.surface.frame(qh, ());
        }
        self.surface.commit();
        self.frames += 1;
        if self.still {
            say(format_args!("still {}", self.frames));
        } else {
            say(format_args!("drew {}", self.frames));
        }
    }
}

fn main() -> Res<()> {
    let mut size = (640, 400);
    let mut dump = None;
    let mut sub_dump = None;
    let mut popup_dump = None;
    let mut args = std::env::args().skip(1);
    while let Some(a) = args.next() {
        match a.as_str() {
            "--size" => {
                let v = args.next().ok_or("--size WxH")?;
                let (w, h) = v.split_once('x').ok_or("--size WxH")?;
                size = (w.parse()?, h.parse()?);
            }
            "--dump" => dump = Some(args.next().ok_or("--dump PATH")?),
            "--sub" => sub_dump = Some(args.next().ok_or("--sub PATH")?),
            "--popup" => popup_dump = Some(args.next().ok_or("--popup PATH")?),
            _ => return Err(format!("unknown option {a}").into()),
        }
    }
    let conn = Connection::connect_to_env()?;
    let (globals, mut queue) = registry_queue_init::<App>(&conn)?;
    let qh = queue.handle();
    let compositor: WlCompositor = globals.bind(&qh, 4..=6, ())?;
    let shm: wl_shm::WlShm = globals.bind(&qh, 1..=1, ())?;
    let wm: xdg_wm_base::XdgWmBase = globals.bind(&qh, 1..=6, ())?;
    let seat: WlSeat = globals.bind(&qh, 1..=7, ())?;

    let (w, h) = size;
    let len = w * h * 4;
    let dir = std::env::var("XDG_RUNTIME_DIR")?;
    let path = format!("{dir}/remote-window-{}", std::process::id());
    let file = std::fs::File::options().read(true).write(true).create_new(true).open(&path)?;
    // Unlinked at once: the compositor keeps it through the fd.
    std::fs::remove_file(&path)?;
    file.set_len((len * 2) as u64)?;
    let pool = shm.create_pool(file.as_fd(), len * 2, &qh, ());
    let buffers = [0usize, 1].map(|i| pool.create_buffer(i as i32 * len, w, h, w * 4, wl_shm::Format::Xrgb8888, &qh, i));
    pool.destroy();

    let surface = compositor.create_surface(&qh, ());
    let xdg = wm.get_xdg_surface(&surface, &qh, 0u8);
    let toplevel = xdg.get_toplevel(&qh, ());
    toplevel.set_title("remote-window".into());
    toplevel.set_app_id("nova-remote-window".into());
    // The subsurface is drawn once, before the window's first frame takes it in.
    let _sub = match &sub_dump {
        Some(path) => {
            let subcompositor: WlSubcompositor = globals.bind(&qh, 1..=1, ())?;
            let child = compositor.create_surface(&qh, ());
            let sub = subcompositor.get_subsurface(&child, &surface, &qh, ());
            let (x, y, w, h) = SUB;
            sub.set_position(x, y);
            let buffer = once(&shm, &qh, w, h, 33, path)?;
            child.attach(Some(&buffer), 0, 0);
            child.damage_buffer(0, 0, w, h);
            child.commit();
            Some((child, sub, buffer))
        }
        None => None,
    };
    surface.commit();
    let _keyboard = seat.get_keyboard(&qh, ());
    let _pointer = seat.get_pointer(&qh, ());

    let mut app = App {
        surface,
        buffers,
        busy: [false; 2],
        file,
        size,
        dump,
        configured: false,
        want: false,
        still: false,
        lines: 0,
        stamp: 0,
        frames: 0,
        closed: false,
        shm,
        compositor,
        wm,
        xdg,
        popup_dump,
        popup: None,
        toplevel,
        seat,
        pointer_y: None,
        px: Vec::new(),
        px_lines: 0,
    };
    while !app.closed {
        queue.blocking_dispatch(&mut app)?;
    }
    Ok(())
}

impl Dispatch<WlRegistry, GlobalListContents> for App {
    fn event(_: &mut Self, _: &WlRegistry, _: wayland_client::protocol::wl_registry::Event, _: &GlobalListContents, _: &Connection, _: &QueueHandle<Self>) {}
}

impl Dispatch<xdg_wm_base::XdgWmBase, ()> for App {
    fn event(_: &mut Self, wm: &xdg_wm_base::XdgWmBase, e: xdg_wm_base::Event, _: &(), _: &Connection, _: &QueueHandle<Self>) {
        if let xdg_wm_base::Event::Ping { serial } = e {
            wm.pong(serial);
        }
    }
}

impl Dispatch<xdg_surface::XdgSurface, u8> for App {
    fn event(app: &mut Self, xdg: &xdg_surface::XdgSurface, e: xdg_surface::Event, kind: &u8, _: &Connection, qh: &QueueHandle<Self>) {
        if let xdg_surface::Event::Configure { serial } = e {
            xdg.ack_configure(serial);
            if *kind == 1 {
                app.draw_popup(qh);
                return;
            }
            // The first frame starts the chain; frame callbacks carry it on.
            if !app.configured {
                app.configured = true;
                app.draw(qh);
            }
        }
    }
}

impl Dispatch<xdg_toplevel::XdgToplevel, ()> for App {
    fn event(app: &mut Self, _: &xdg_toplevel::XdgToplevel, e: xdg_toplevel::Event, _: &(), _: &Connection, _: &QueueHandle<Self>) {
        if let xdg_toplevel::Event::Close = e {
            app.closed = true;
        }
    }
}

impl Dispatch<WlCallback, ()> for App {
    fn event(app: &mut Self, _: &WlCallback, e: wayland_client::protocol::wl_callback::Event, _: &(), _: &Connection, qh: &QueueHandle<Self>) {
        if let wayland_client::protocol::wl_callback::Event::Done { .. } = e {
            if !app.closed && !app.still {
                app.draw(qh);
            }
        }
    }
}

impl Dispatch<WlBuffer, usize> for App {
    fn event(app: &mut Self, _: &WlBuffer, e: wl_buffer::Event, i: &usize, _: &Connection, qh: &QueueHandle<Self>) {
        if let (wl_buffer::Event::Release, Some(busy)) = (e, app.busy.get_mut(*i)) {
            *busy = false;
            if app.want {
                app.draw(qh);
            }
        }
    }
}

impl Dispatch<WlKeyboard, ()> for App {
    fn event(app: &mut Self, _: &WlKeyboard, e: wl_keyboard::Event, _: &(), _: &Connection, qh: &QueueHandle<Self>) {
        if let wl_keyboard::Event::Key { key, state: WEnum::Value(wl_keyboard::KeyState::Pressed), .. } = e {
            say(format_args!("key {key}"));
            if key == POPUP_KEY {
                app.toggle_popup(qh);
                return;
            }
            app.still = !app.still;
            app.stamp += 1;
            app.draw(qh);
        }
    }
}

impl Dispatch<WlPointer, ()> for App {
    fn event(app: &mut Self, _: &WlPointer, e: wl_pointer::Event, _: &(), _: &Connection, _: &QueueHandle<Self>) {
        match e {
            wl_pointer::Event::Enter { surface, surface_y, .. } => app.pointer_y = (surface == app.surface).then_some(surface_y),
            wl_pointer::Event::Leave { .. } => app.pointer_y = None,
            wl_pointer::Event::Motion { surface_y, .. } => app.pointer_y = app.pointer_y.map(|_| surface_y),
            wl_pointer::Event::Button { serial, button: BTN_LEFT, state: WEnum::Value(wl_pointer::ButtonState::Pressed), .. }
                if app.pointer_y.is_some_and(|y| y < HEADER) =>
            {
                app.toplevel._move(&app.seat, serial);
                say(format_args!("move asked"));
            }
            _ => {}
        }
    }
}

impl Dispatch<WlSeat, ()> for App {
    fn event(_: &mut Self, _: &WlSeat, _: wl_seat::Event, _: &(), _: &Connection, _: &QueueHandle<Self>) {}
}

delegate_noop!(App: ignore WlCompositor);
delegate_noop!(App: ignore wl_shm::WlShm);
delegate_noop!(App: ignore WlShmPool);
delegate_noop!(App: ignore WlSurface);
delegate_noop!(App: ignore WlSubcompositor);
delegate_noop!(App: ignore WlSubsurface);
delegate_noop!(App: ignore xdg_positioner::XdgPositioner);

impl Dispatch<xdg_popup::XdgPopup, ()> for App {
    fn event(app: &mut Self, _: &xdg_popup::XdgPopup, e: xdg_popup::Event, _: &(), _: &Connection, qh: &QueueHandle<Self>) {
        if let xdg_popup::Event::PopupDone = e {
            if app.popup.is_some() {
                app.toggle_popup(qh);
            }
        }
    }
}
