// SPDX-License-Identifier: FSL-1.1-ALv2
// Copyright (c) 2026 Sergey Nemesh <snemesh@gmail.com>
//! Frame probe: a small window that redraws on every frame callback and asks
//! wp_presentation when each of its frames reached the screen. It measures
//! the compositor, not an app: frames per second, missed vblanks and the
//! time from a client's commit to the screen, for `scripts/frame-probe` to
//! read (`docs/TEST-PLAN.md`, «Плавность»). Not shipped with NovaOS:
//!
//! ```text
//! cargo build --release --example frame_probe
//! frame_probe [--for SECS] [--size WxH] [--title TITLE]
//! ```
//!
//! One line per frame on stdout, written as it comes (a probe killed midway
//! keeps what it heard): `P COMMIT_NS PRESENT_NS SEQ REFRESH_NS FLAGS` for a
//! frame shown, `D COMMIT_NS` for one discarded. Times are CLOCK_MONOTONIC
//! nanoseconds, the clock NovaOS stamps presentation with
//! (`handlers/presentation.rs`, said in a `# clock_id 1` line) and Python's
//! `time.monotonic_ns()` reads, so a scenario's marks line up with the frames. FLAGS are
//! wp_presentation_feedback's kind bits: 1 vsync (SEQ counts vblanks), 2 hw
//! clock, 4 hw completion, 8 zero copy. Without vsync (headless, nested)
//! SEQ only counts frames drawn.
//!
//! The probe draws only while NovaOS sends it frame callbacks: on a hidden
//! desktop or a minimized window it waits, as a real app does. It ends
//! after `--for` seconds, when its window is closed, or on SIGTERM.

use std::{
    io::Write,
    os::{
        fd::{AsFd, AsRawFd},
        unix::fs::FileExt,
    },
    time::{Duration, Instant},
};
use wayland_client::{
    delegate_noop,
    globals::{registry_queue_init, GlobalListContents},
    protocol::{wl_buffer::WlBuffer, wl_callback::WlCallback, wl_compositor::WlCompositor, wl_registry::WlRegistry, wl_shm, wl_shm_pool::WlShmPool, wl_surface::WlSurface},
    Connection, Dispatch, QueueHandle, WEnum,
};
use wayland_protocols::{
    wp::presentation_time::client::{wp_presentation::WpPresentation, wp_presentation_feedback as fb},
    xdg::shell::client::{xdg_surface, xdg_toplevel, xdg_wm_base},
};

type Res<T> = Result<T, Box<dyn std::error::Error>>;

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
}

impl Opts {
    fn parse(args: &[String]) -> Res<Self> {
        let mut o = Opts { run_for: None, size: (160, 160), title: "frame-probe".into() };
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
                _ => return Err(format!("unknown option {a}").into()),
            }
        }
        if o.size.0 <= 0 || o.size.1 <= 0 {
            return Err("--size must be positive".into());
        }
        Ok(o)
    }
}

struct App {
    surface: WlSurface,
    presentation: WpPresentation,
    /// Two buffers in one shm file, drawn in turn.
    buffers: [WlBuffer; 2],
    file: std::fs::File,
    size: (i32, i32),
    configured: bool,
    frames: u64,
    closed: bool,
}

impl App {
    /// The next frame: a colour that walks back and forth, so every frame
    /// differs and has damage, a feedback request and a frame callback.
    fn draw(&mut self, qh: &QueueHandle<Self>) {
        let (w, h) = self.size;
        let half = self.frames % 240;
        let shade = (if half < 120 { half } else { 240 - half } + 60) as u8;
        let px = [shade, 255 - shade, 128, 255];
        let bytes: Vec<u8> = px.iter().copied().cycle().take((w * h * 4) as usize).collect();
        let i = (self.frames % 2) as usize;
        if let Err(err) = self.file.write_at(&bytes, i as u64 * (w * h * 4) as u64) {
            say(format_args!("# cannot draw: {err}"));
            self.closed = true;
            return;
        }
        self.surface.attach(Some(&self.buffers[i]), 0, 0);
        self.surface.damage_buffer(0, 0, w, h);
        self.surface.frame(qh, ());
        let commit = mono_ns();
        self.presentation.feedback(&self.surface, qh, commit);
        self.surface.commit();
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
    let presentation: WpPresentation = globals.bind(&qh, 1..=1, ()).map_err(|e| format!("no wp_presentation: {e}"))?;

    let (w, h) = o.size;
    let len = w * h * 4;
    let dir = std::env::var("XDG_RUNTIME_DIR")?;
    let path = format!("{dir}/frame-probe-{}", std::process::id());
    let file = std::fs::File::options().read(true).write(true).create_new(true).open(&path)?;
    // Unlinked at once: the compositor keeps it through the fd, nothing is left behind.
    std::fs::remove_file(&path)?;
    file.set_len((len * 2) as u64)?;
    let pool = shm.create_pool(file.as_fd(), len * 2, &qh, ());
    let buffers = [0, 1].map(|i| pool.create_buffer(i * len, w, h, w * 4, wl_shm::Format::Xrgb8888, &qh, ()));
    pool.destroy();

    let surface = compositor.create_surface(&qh, ());
    let xdg = wm.get_xdg_surface(&surface, &qh, ());
    let toplevel = xdg.get_toplevel(&qh, ());
    toplevel.set_title(o.title.clone());
    toplevel.set_app_id("nova-frame-probe".into());
    surface.commit();

    let mut app = App { surface, presentation, buffers, file, size: o.size, configured: false, frames: 0, closed: false };
    say(format_args!("# frame-probe clock=monotonic size={w}x{h} start={}", mono_ns()));
    // The end of the run, `--for` from now: the probe may hear nothing for
    // a long time (a hidden desktop sends no frame callbacks), so it waits
    // on the socket with the time left instead of blocking in dispatch.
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
    say(format_args!("# frames {}", app.frames));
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

impl Dispatch<xdg_surface::XdgSurface, ()> for App {
    fn event(app: &mut Self, xdg: &xdg_surface::XdgSurface, e: xdg_surface::Event, _: &(), _: &Connection, qh: &QueueHandle<Self>) {
        if let xdg_surface::Event::Configure { serial } = e {
            xdg.ack_configure(serial);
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
            if !app.closed {
                app.draw(qh);
            }
        }
    }
}

impl Dispatch<fb::WpPresentationFeedback, u64> for App {
    fn event(_: &mut Self, _: &fb::WpPresentationFeedback, e: fb::Event, commit: &u64, _: &Connection, _: &QueueHandle<Self>) {
        match e {
            fb::Event::Presented { tv_sec_hi, tv_sec_lo, tv_nsec, refresh, seq_hi, seq_lo, flags } => {
                let secs = (u64::from(tv_sec_hi) << 32) | u64::from(tv_sec_lo);
                let at = secs * 1_000_000_000 + u64::from(tv_nsec);
                let seq = (u64::from(seq_hi) << 32) | u64::from(seq_lo);
                let flags = match flags {
                    WEnum::Value(v) => v.bits(),
                    WEnum::Unknown(u) => u,
                };
                say(format_args!("P {commit} {at} {seq} {refresh} {flags}"));
            }
            fb::Event::Discarded => say(format_args!("D {commit}")),
            _ => {}
        }
    }
}

delegate_noop!(App: ignore WlCompositor);
delegate_noop!(App: ignore wl_shm::WlShm);
delegate_noop!(App: ignore WlShmPool);
delegate_noop!(App: ignore WlBuffer);
delegate_noop!(App: ignore WlSurface);

impl Dispatch<WpPresentation, ()> for App {
    fn event(_: &mut Self, _: &WpPresentation, e: wayland_protocols::wp::presentation_time::client::wp_presentation::Event, _: &(), _: &Connection, _: &QueueHandle<Self>) {
        // The clock presentation times are on; the probe stamps commits on
        // CLOCK_MONOTONIC, and `scripts/frame_probe.py` refuses another.
        if let wayland_protocols::wp::presentation_time::client::wp_presentation::Event::ClockId { clk_id } = e {
            say(format_args!("# clock_id {clk_id}"));
        }
    }
}
