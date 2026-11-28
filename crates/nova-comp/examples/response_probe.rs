// SPDX-License-Identifier: FSL-1.1-ALv2
// Copyright (c) 2026 Sergey Nemesh <snemesh@gmail.com>
//! Response probe: a window that redraws when something happens to it — a
//! pointer motion, a button, a key, a new size from the compositor — and
//! asks wp_presentation when that frame reached the screen. It measures how
//! fast NovaOS answers a person (`docs/TEST-PLAN.md`, «Отклик»): input →
//! screen for an app, and configure → screen while a window is resized,
//! for `scripts/response_probe.py` to read. Not shipped with NovaOS:
//!
//! ```text
//! cargo build --release -p nova-comp --example response_probe
//! response_probe [--for SECS] [--size WxH] [--title TITLE] [--draw-ms MS] [--no-frame]
//! ```
//!
//! It draws as a well-behaved app does: at most one frame per frame
//! callback, the newest state, nothing at all while nothing happens. The
//! whole window is one magenta (a shade that alternates frame by frame), so
//! a screenshot tells its buffer from NovaOS's frame round it
//! (`scripts/check-resize-response`); a white square follows the pointer.
//! `--draw-ms` makes each frame take that long before its commit, as a
//! slow app's would. Without `--no-frame` it asks for NovaOS's frame
//! (xdg-decoration server side), as foot and the NovaOS apps get.
//!
//! One line per happening on stdout, written as it comes (a probe killed
//! midway keeps what it heard); times are CLOCK_MONOTONIC nanoseconds, the
//! clock NovaOS stamps presentation with:
//!
//! - `E IDX KIND TIME_MS RECV_NS` — an input event (`motion`, `button`,
//!   `key`, `enter`): the compositor's own stamp in ms (CLOCK_MONOTONIC for a
//!   real device, libinput's; for the agent's hands NovaOS's clock since its
//!   start — the reader tells them apart) and when the probe read it;
//! - `C IDX SERIAL W H RECV_NS` — a configure (W H 0 = the probe chooses);
//! - `P COMMIT_NS PRESENT_NS SEQ REFRESH_NS FLAGS E_FROM E_TO C_FROM C_TO W H`
//!   — a frame shown, with the events and configures it answers (indexes
//!   `FROM..TO`, end excluded) and its buffer size;
//! - `D COMMIT_NS E_FROM E_TO C_FROM C_TO W H` — a frame discarded.
//!
//! FLAGS are wp_presentation_feedback's kind bits (1 vsync, 2 hw clock,
//! 4 hw completion, 8 zero copy); without vsync (headless, nested) a frame
//! is reported as shown once drawn. It ends after `--for` seconds, when its
//! window is closed, or on SIGTERM.

use std::{
    io::Write,
    os::fd::{AsFd, AsRawFd, FromRawFd, OwnedFd},
    time::{Duration, Instant},
};
use wayland_client::{
    delegate_noop,
    globals::{registry_queue_init, GlobalListContents},
    protocol::{
        wl_buffer::{self, WlBuffer},
        wl_callback::{self, WlCallback},
        wl_compositor::WlCompositor,
        wl_keyboard, wl_pointer,
        wl_registry::WlRegistry,
        wl_seat, wl_shm,
        wl_shm_pool::WlShmPool,
        wl_surface::WlSurface,
    },
    Connection, Dispatch, QueueHandle, WEnum,
};
use wayland_protocols::{
    wp::presentation_time::client::{wp_presentation::{self, WpPresentation}, wp_presentation_feedback as fb},
    xdg::{
        decoration::zv1::client::{zxdg_decoration_manager_v1::ZxdgDecorationManagerV1, zxdg_toplevel_decoration_v1::{self, ZxdgToplevelDecorationV1}},
        shell::client::{xdg_surface, xdg_toplevel, xdg_wm_base},
    },
};

type Res<T> = Result<T, Box<dyn std::error::Error>>;

/// The largest buffer the probe can draw, physical px: a 4K monitor's
/// whole area. Each of its two slots is this big in a sparse memfd; only
/// the pages a frame touches take memory.
const MAX_PX: usize = 3840 * 2160;
/// The marker square that follows the pointer, px.
const MARK: i32 = 16;

/// Now on CLOCK_MONOTONIC, in nanoseconds (`Instant` hides its value).
fn mono_ns() -> u64 {
    let mut ts = libc::timespec { tv_sec: 0, tv_nsec: 0 };
    // SAFETY: a valid pointer to a timespec; CLOCK_MONOTONIC always exists.
    unsafe { libc::clock_gettime(libc::CLOCK_MONOTONIC, &mut ts) };
    ts.tv_sec as u64 * 1_000_000_000 + ts.tv_nsec as u64
}

fn say(line: std::fmt::Arguments) {
    let mut out = std::io::stdout().lock();
    let _ = out.write_fmt(line);
    let _ = out.write_all(b"\n");
    let _ = out.flush();
}

struct Opts {
    run_for: Option<f64>,
    size: (i32, i32),
    title: String,
    draw: Duration,
    frame: bool,
}

impl Opts {
    fn parse(args: &[String]) -> Res<Self> {
        let mut o = Opts { run_for: None, size: (480, 320), title: "response-probe".into(), draw: Duration::ZERO, frame: true };
        let mut it = args.iter();
        while let Some(a) = it.next() {
            let mut val = || it.next().ok_or_else(|| format!("{a} needs a value"));
            match a.as_str() {
                "--for" => {
                    let secs: f64 = val()?.parse()?;
                    if !(secs.is_finite() && secs > 0.0) {
                        return Err("--for takes a positive number of seconds".into());
                    }
                    o.run_for = Some(secs);
                }
                "--size" => {
                    let v = val()?;
                    let (w, h) = v.split_once('x').ok_or("--size WxH")?;
                    o.size = (w.parse()?, h.parse()?);
                }
                "--title" => o.title = val()?.clone(),
                "--draw-ms" => {
                    let ms: f64 = val()?.parse()?;
                    if !(ms.is_finite() && ms >= 0.0) {
                        return Err("--draw-ms takes a number of milliseconds".into());
                    }
                    o.draw = Duration::from_secs_f64(ms / 1000.0);
                }
                "--no-frame" => o.frame = false,
                _ => return Err(format!("unknown option {a}").into()),
            }
        }
        if o.size.0 <= 0 || o.size.1 <= 0 || (o.size.0 * o.size.1) as usize > MAX_PX {
            return Err("--size must be positive and at most 3840x2160".into());
        }
        Ok(o)
    }
}

/// What a frame answers, carried to its presentation feedback.
#[derive(Clone, Copy)]
struct Answers {
    commit: u64,
    events: (u64, u64),
    configures: (u64, u64),
    size: (i32, i32),
}

/// Two buffer slots in one shared mapping, each `MAX_PX` pixels.
struct Slots {
    pool: WlShmPool,
    map: *mut u32,
    busy: [bool; 2],
    _fd: OwnedFd,
}

impl Slots {
    fn new(shm: &wl_shm::WlShm, qh: &QueueHandle<App>) -> Res<Self> {
        let bytes = MAX_PX * 4 * 2;
        // SAFETY: a NUL-terminated name; the fd is owned from here on.
        let fd = unsafe { libc::memfd_create(c"response-probe".as_ptr(), libc::MFD_CLOEXEC) };
        if fd < 0 {
            return Err(std::io::Error::last_os_error().into());
        }
        // SAFETY: fd was just created and is not owned elsewhere.
        let fd = unsafe { OwnedFd::from_raw_fd(fd) };
        // SAFETY: a valid fd; the length fits off_t.
        if unsafe { libc::ftruncate(fd.as_raw_fd(), bytes as libc::off_t) } != 0 {
            return Err(std::io::Error::last_os_error().into());
        }
        // SAFETY: a shared mapping of the whole file, which lives as long as `Slots`.
        let map = unsafe { libc::mmap(std::ptr::null_mut(), bytes, libc::PROT_READ | libc::PROT_WRITE, libc::MAP_SHARED, fd.as_raw_fd(), 0) };
        if map == libc::MAP_FAILED {
            return Err(std::io::Error::last_os_error().into());
        }
        let pool = shm.create_pool(fd.as_fd(), bytes as i32, qh, ());
        Ok(Slots { pool, map: map.cast(), busy: [false; 2], _fd: fd })
    }

    fn pixels(&mut self, slot: usize, len: usize) -> &mut [u32] {
        // SAFETY: slot < 2 and len ≤ MAX_PX (sizes are clamped), inside the mapping.
        unsafe { std::slice::from_raw_parts_mut(self.map.add(slot * MAX_PX), len) }
    }
}

struct App {
    surface: WlSurface,
    presentation: WpPresentation,
    slots: Slots,
    draw: Duration,
    size: (i32, i32),
    /// The size the next configure brings (0 0: the probe keeps its own).
    asked: (i32, i32),
    pointer: Option<(f64, f64)>,
    /// Events and configures heard, and how many of each the last frame answered.
    events: u64,
    configures: u64,
    answered: (u64, u64),
    /// Something to show that no frame has shown yet.
    dirty: bool,
    /// A frame callback is outstanding: the next frame waits for it.
    waiting: bool,
    frames: u64,
    closed: bool,
    seat_pointer: Option<wl_pointer::WlPointer>,
    seat_keyboard: Option<wl_keyboard::WlKeyboard>,
}

impl App {
    fn heard(&mut self, kind: &str, time: u32, qh: &QueueHandle<Self>) {
        say(format_args!("E {} {kind} {time} {}", self.events, mono_ns()));
        self.events += 1;
        self.want(qh);
    }

    /// Something changed: draw now, or once the compositor asks for a frame.
    fn want(&mut self, qh: &QueueHandle<Self>) {
        self.dirty = true;
        self.draw(qh);
    }

    fn draw(&mut self, qh: &QueueHandle<Self>) {
        if !self.dirty || self.waiting || self.closed {
            return;
        }
        let Some(slot) = (0..2).find(|&i| !self.slots.busy[i]) else { return };
        let (w, h) = self.size;
        if !self.draw.is_zero() {
            std::thread::sleep(self.draw);
        }
        let shade: u32 = if self.frames.is_multiple_of(2) { 0xff } else { 0xf4 };
        let magenta = 0xff00_0000 | shade << 16 | shade;
        let px = self.slots.pixels(slot, (w * h) as usize);
        px.fill(magenta);
        if let Some((x, y)) = self.pointer {
            let (x, y) = (x as i32, y as i32);
            // Only well inside: an edge stays magenta for the screenshot's
            // bounding box.
            if x >= MARK && y >= MARK && x + 2 * MARK < w && y + 2 * MARK < h {
                for row in y..y + MARK {
                    px[(row * w + x) as usize..(row * w + x + MARK) as usize].fill(0xffff_ffff);
                }
            }
        }
        let buffer = self.slots.pool.create_buffer((slot * MAX_PX * 4) as i32, w, h, w * 4, wl_shm::Format::Xrgb8888, qh, slot);
        self.slots.busy[slot] = true;
        self.surface.attach(Some(&buffer), 0, 0);
        self.surface.damage_buffer(0, 0, w, h);
        self.surface.frame(qh, ());
        let a = Answers { commit: mono_ns(), events: (self.answered.0, self.events), configures: (self.answered.1, self.configures), size: (w, h) };
        self.presentation.feedback(&self.surface, qh, a);
        self.surface.commit();
        self.answered = (self.events, self.configures);
        self.dirty = false;
        self.waiting = true;
        self.frames += 1;
    }
}

fn main() -> Res<()> {
    let args: Vec<String> = std::env::args().skip(1).collect();
    let o = Opts::parse(&args)?;
    let conn = Connection::connect_to_env()?;
    let (globals, mut queue) = registry_queue_init::<App>(&conn)?;
    let qh = queue.handle();
    let compositor: WlCompositor = globals.bind(&qh, 4..=6, ())?;
    let shm: wl_shm::WlShm = globals.bind(&qh, 1..=1, ())?;
    let wm: xdg_wm_base::XdgWmBase = globals.bind(&qh, 1..=6, ())?;
    let _seat: wl_seat::WlSeat = globals.bind(&qh, 1..=7, ())?;
    let presentation: WpPresentation = globals.bind(&qh, 1..=1, ()).map_err(|e| format!("no wp_presentation: {e}"))?;
    let slots = Slots::new(&shm, &qh)?;

    let surface = compositor.create_surface(&qh, ());
    let xdg = wm.get_xdg_surface(&surface, &qh, ());
    let toplevel = xdg.get_toplevel(&qh, ());
    toplevel.set_title(o.title.clone());
    toplevel.set_app_id("nova-response-probe".into());
    let _decoration = if o.frame {
        let manager: Option<ZxdgDecorationManagerV1> = globals.bind(&qh, 1..=1, ()).ok();
        manager.map(|m| {
            let d = m.get_toplevel_decoration(&toplevel, &qh, ());
            d.set_mode(zxdg_toplevel_decoration_v1::Mode::ServerSide);
            d
        })
    } else {
        None
    };
    surface.commit();

    let mut app = App {
        surface,
        presentation,
        slots,
        draw: o.draw,
        size: o.size,
        asked: (0, 0),
        pointer: None,
        events: 0,
        configures: 0,
        answered: (0, 0),
        dirty: false,
        waiting: false,
        frames: 0,
        closed: false,
        seat_pointer: None,
        seat_keyboard: None,
    };
    say(format_args!("# response-probe clock=monotonic size={}x{} start={}", o.size.0, o.size.1, mono_ns()));
    // The end of the run, `--for` from now: the probe hears nothing while
    // nothing happens, so it waits on the socket with the time left
    // instead of blocking in dispatch.
    let end = o.run_for.map(|s| Instant::now() + Duration::from_secs_f64(s));
    while !app.closed && end.is_none_or(|end| Instant::now() < end) {
        queue.dispatch_pending(&mut app)?;
        conn.flush()?;
        let Some(guard) = queue.prepare_read() else { continue };
        let left = end.map_or(-1, |end| end.saturating_duration_since(Instant::now()).as_millis().min(i32::MAX as u128) as i32);
        let mut fd = libc::pollfd { fd: guard.connection_fd().as_raw_fd(), events: libc::POLLIN, revents: 0 };
        // SAFETY: one valid pollfd for the duration of the call.
        let ready = unsafe { libc::poll(&mut fd, 1, left) };
        if ready > 0 {
            if let Err(err) = guard.read() {
                if !matches!(&err, wayland_client::backend::WaylandError::Io(e) if e.kind() == std::io::ErrorKind::WouldBlock) {
                    return Err(err.into());
                }
            }
        } else if ready < 0 && std::io::Error::last_os_error().kind() != std::io::ErrorKind::Interrupted {
            return Err(std::io::Error::last_os_error().into());
        }
    }
    say(format_args!("# frames {} events {} configures {}", app.frames, app.events, app.configures));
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

impl Dispatch<xdg_toplevel::XdgToplevel, ()> for App {
    fn event(app: &mut Self, _: &xdg_toplevel::XdgToplevel, e: xdg_toplevel::Event, _: &(), _: &Connection, _: &QueueHandle<Self>) {
        match e {
            xdg_toplevel::Event::Configure { width, height, .. } => app.asked = (width, height),
            xdg_toplevel::Event::Close => app.closed = true,
            _ => {}
        }
    }
}

impl Dispatch<xdg_surface::XdgSurface, ()> for App {
    fn event(app: &mut Self, xdg: &xdg_surface::XdgSurface, e: xdg_surface::Event, _: &(), _: &Connection, qh: &QueueHandle<Self>) {
        if let xdg_surface::Event::Configure { serial } = e {
            let (w, h) = app.asked;
            say(format_args!("C {} {serial} {w} {h} {}", app.configures, mono_ns()));
            app.configures += 1;
            if w > 0 && h > 0 && (w as usize) * (h as usize) <= MAX_PX {
                app.size = (w, h);
            }
            xdg.ack_configure(serial);
            app.want(qh);
        }
    }
}

impl Dispatch<wl_seat::WlSeat, ()> for App {
    fn event(app: &mut Self, seat: &wl_seat::WlSeat, e: wl_seat::Event, _: &(), _: &Connection, qh: &QueueHandle<Self>) {
        if let wl_seat::Event::Capabilities { capabilities: WEnum::Value(caps) } = e {
            if caps.contains(wl_seat::Capability::Pointer) && app.seat_pointer.is_none() {
                app.seat_pointer = Some(seat.get_pointer(qh, ()));
            }
            if caps.contains(wl_seat::Capability::Keyboard) && app.seat_keyboard.is_none() {
                app.seat_keyboard = Some(seat.get_keyboard(qh, ()));
            }
        }
    }
}

impl Dispatch<wl_pointer::WlPointer, ()> for App {
    fn event(app: &mut Self, _: &wl_pointer::WlPointer, e: wl_pointer::Event, _: &(), _: &Connection, qh: &QueueHandle<Self>) {
        match e {
            // `enter` has no time of its own: 0, and the reader leaves it out of latencies.
            wl_pointer::Event::Enter { surface_x, surface_y, .. } => {
                app.pointer = Some((surface_x, surface_y));
                app.heard("enter", 0, qh);
            }
            wl_pointer::Event::Leave { .. } => app.pointer = None,
            wl_pointer::Event::Motion { time, surface_x, surface_y } => {
                app.pointer = Some((surface_x, surface_y));
                app.heard("motion", time, qh);
            }
            wl_pointer::Event::Button { time, .. } => app.heard("button", time, qh),
            _ => {}
        }
    }
}

impl Dispatch<wl_keyboard::WlKeyboard, ()> for App {
    fn event(app: &mut Self, _: &wl_keyboard::WlKeyboard, e: wl_keyboard::Event, _: &(), _: &Connection, qh: &QueueHandle<Self>) {
        // The keymap's fd is closed as the event is dropped.
        if let wl_keyboard::Event::Key { time, state: WEnum::Value(wl_keyboard::KeyState::Pressed), .. } = e {
            app.heard("key", time, qh);
        }
    }
}

impl Dispatch<WlCallback, ()> for App {
    fn event(app: &mut Self, _: &WlCallback, e: wl_callback::Event, _: &(), _: &Connection, qh: &QueueHandle<Self>) {
        if let wl_callback::Event::Done { .. } = e {
            app.waiting = false;
            app.draw(qh);
        }
    }
}

impl Dispatch<WlBuffer, usize> for App {
    fn event(app: &mut Self, buffer: &WlBuffer, e: wl_buffer::Event, slot: &usize, _: &Connection, qh: &QueueHandle<Self>) {
        if let wl_buffer::Event::Release = e {
            // A buffer per frame (its size may change): gone once released.
            buffer.destroy();
            app.slots.busy[*slot] = false;
            app.draw(qh);
        }
    }
}

impl Dispatch<fb::WpPresentationFeedback, Answers> for App {
    fn event(_: &mut Self, _: &fb::WpPresentationFeedback, e: fb::Event, a: &Answers, _: &Connection, _: &QueueHandle<Self>) {
        let (e0, e1, c0, c1, (w, h)) = (a.events.0, a.events.1, a.configures.0, a.configures.1, a.size);
        match e {
            fb::Event::Presented { tv_sec_hi, tv_sec_lo, tv_nsec, refresh, seq_hi, seq_lo, flags } => {
                let secs = (u64::from(tv_sec_hi) << 32) | u64::from(tv_sec_lo);
                let at = secs * 1_000_000_000 + u64::from(tv_nsec);
                let seq = (u64::from(seq_hi) << 32) | u64::from(seq_lo);
                let flags = match flags {
                    WEnum::Value(v) => v.bits(),
                    WEnum::Unknown(u) => u,
                };
                say(format_args!("P {} {at} {seq} {refresh} {flags} {e0} {e1} {c0} {c1} {w} {h}", a.commit));
            }
            fb::Event::Discarded => say(format_args!("D {} {e0} {e1} {c0} {c1} {w} {h}", a.commit)),
            _ => {}
        }
    }
}

impl Dispatch<WpPresentation, ()> for App {
    fn event(_: &mut Self, _: &WpPresentation, e: wp_presentation::Event, _: &(), _: &Connection, _: &QueueHandle<Self>) {
        // Probe times are CLOCK_MONOTONIC; the reader refuses another clock.
        if let wp_presentation::Event::ClockId { clk_id } = e {
            say(format_args!("# clock_id {clk_id}"));
        }
    }
}

delegate_noop!(App: ignore WlCompositor);
delegate_noop!(App: ignore wl_shm::WlShm);
delegate_noop!(App: ignore WlShmPool);
delegate_noop!(App: ignore WlSurface);
delegate_noop!(App: ZxdgDecorationManagerV1);
delegate_noop!(App: ignore ZxdgToplevelDecorationV1);
