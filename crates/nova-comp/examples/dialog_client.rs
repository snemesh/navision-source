// SPDX-License-Identifier: FSL-1.1-ALv2
// Copyright (c) 2026 Sergey Nemesh <snemesh@gmail.com>
//! Test client for dialogs: an orange window that draws its own frame, and
//! after a moment a white dialog of it (`xdg_toplevel.set_parent`) with a
//! translucent black shadow of `--shadow` px around it, said with
//! `xdg_surface.set_window_geometry`, as a GTK dialog draws one. For
//! `scripts/check-dialogs`; not shipped with NovaOS:
//!
//! ```text
//! cargo build --release --example dialog_client
//! dialog_client [--title TITLE] [--app-id ID] [--size WxH] [--dialog WxH] [--shadow N] [--modeless] [--after SECS] [--for SECS] [--export] [--slow MS]
//! ```
//!
//! `--export`: no dialog of its own; the window is exported with
//! xdg-foreign v2 and the client says `exported HANDLE`, for another app's
//! dialog of it (the portal's file chooser, `scripts/check-picker`).
//! `--modeless`: the dialog says it is not modal (xdg-dialog v1). `--slow`:
//! every configure after the first is answered and drawn MS later, as a
//! slow app on a busy machine does (`scripts/check-motion`). Lines:
//! `configure window|dialog W H` (0 0: the client chooses), `focus
//! window|dialog`, `dialog shown`, `dialog closed` (when NovaOS asks it to
//! close, the dialog goes and the window stays).

use std::{io::Write, os::fd::AsFd, time::Duration};
use wayland_client::{
    delegate_noop,
    globals::{registry_queue_init, GlobalListContents},
    protocol::{
        wl_buffer::WlBuffer, wl_callback::WlCallback, wl_compositor::WlCompositor, wl_keyboard, wl_registry::WlRegistry, wl_seat, wl_shm, wl_shm_pool::WlShmPool, wl_surface::WlSurface,
    },
    Connection, Dispatch, QueueHandle,
};
use wayland_protocols::xdg::{
    dialog::v1::client::{xdg_dialog_v1::XdgDialogV1, xdg_wm_dialog_v1::XdgWmDialogV1},
    foreign::zv2::client::{
        zxdg_exported_v2::{self, ZxdgExportedV2},
        zxdg_exporter_v2::ZxdgExporterV2,
    },
    shell::client::{xdg_surface, xdg_toplevel, xdg_wm_base},
};

type Res<T> = Result<T, Box<dyn std::error::Error>>;

/// What the two windows are filled with.
const WINDOW: u32 = 0xFFFF9020;
const DIALOG: u32 = 0xFFFFFFFF;
const SHADOW: u32 = 0x60000000;

fn say(line: &str) {
    let mut out = std::io::stdout().lock();
    let _ = writeln!(out, "{line}");
    let _ = out.flush();
}

struct Opts {
    title: String,
    app_id: Option<String>,
    size: (u32, u32),
    dialog: (u32, u32),
    shadow: u32,
    modeless: bool,
    after: f64,
    run_for: Option<f64>,
    export: bool,
    /// Milliseconds before a configure after the first is answered.
    slow: u64,
}

fn size(v: &str) -> Res<(u32, u32)> {
    let (w, h) = v.split_once('x').ok_or("sizes are WxH")?;
    Ok((w.parse()?, h.parse()?))
}

impl Opts {
    fn parse(args: &[String]) -> Res<Self> {
        let mut o = Opts { title: "dialog client".into(), app_id: None, size: (900, 600), dialog: (360, 180), shadow: 24, modeless: false, after: 0.3, run_for: None, export: false, slow: 0 };
        let mut it = args.iter();
        while let Some(a) = it.next() {
            let mut val = || it.next().ok_or_else(|| format!("{a} needs a value"));
            match a.as_str() {
                "--title" => o.title = val()?.clone(),
                "--app-id" => o.app_id = Some(val()?.clone()),
                "--size" => o.size = size(val()?)?,
                "--dialog" => o.dialog = size(val()?)?,
                "--shadow" => o.shadow = val()?.parse()?,
                "--modeless" => o.modeless = true,
                "--after" => o.after = val()?.parse()?,
                "--for" => o.run_for = Some(val()?.parse()?),
                "--export" => o.export = true,
                "--slow" => o.slow = val()?.parse()?,
                _ => return Err(format!("unknown option {a}").into()),
            }
        }
        Ok(o)
    }
}

/// Which of the two toplevels an event is for.
#[derive(Clone, Copy, PartialEq)]
enum Which {
    Window,
    Dialog,
}

impl Which {
    fn name(self) -> &'static str {
        match self {
            Which::Window => "window",
            Which::Dialog => "dialog",
        }
    }
}

struct Part {
    surface: WlSurface,
    toplevel: xdg_toplevel::XdgToplevel,
    /// Its size without its shadow.
    size: (u32, u32),
    shadow: u32,
    fill: u32,
}

struct App {
    compositor: WlCompositor,
    wm_base: xdg_wm_base::XdgWmBase,
    wm_dialog: Option<XdgWmDialogV1>,
    opts: Opts,
    shm: wl_shm::WlShm,
    window: Part,
    dialog: Option<Part>,
    closed: bool,
    /// The window answered its first configure.
    answered: bool,
}

impl App {
    fn part(&self, which: Which) -> Option<&Part> {
        match which {
            Which::Window => Some(&self.window),
            Which::Dialog => self.dialog.as_ref(),
        }
    }

    /// A part and its shadow: a translucent margin, then its fill.
    fn draw(&self, qh: &QueueHandle<Self>, which: Which) -> Res<()> {
        let Some(p) = self.part(which) else { return Ok(()) };
        let s = p.shadow;
        let (w, h) = (p.size.0 + 2 * s, p.size.1 + 2 * s);
        let mut data = Vec::with_capacity((w * h * 4) as usize);
        for y in 0..h {
            for x in 0..w {
                let inside = x >= s && y >= s && x < w - s && y < h - s;
                data.extend_from_slice(&(if inside { p.fill } else { SHADOW }).to_le_bytes());
            }
        }
        let path = std::env::temp_dir().join(format!("dialog-client-{}", std::process::id()));
        let mut file = std::fs::OpenOptions::new().read(true).write(true).create(true).truncate(true).open(&path)?;
        std::fs::remove_file(&path)?;
        file.write_all(&data)?;
        let pool = self.shm.create_pool(file.as_fd(), data.len() as i32, qh, ());
        let buffer = pool.create_buffer(0, w as i32, h as i32, (w * 4) as i32, wl_shm::Format::Argb8888, qh, ());
        pool.destroy();
        p.surface.attach(Some(&buffer), 0, 0);
        p.surface.damage_buffer(0, 0, w as i32, h as i32);
        p.surface.commit();
        Ok(())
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
    let wm_base: xdg_wm_base::XdgWmBase = globals.bind(&qh, 1..=6, ())?;
    let wm_dialog: Option<XdgWmDialogV1> = globals.bind(&qh, 1..=1, ()).ok();
    let seat: wl_seat::WlSeat = globals.bind(&qh, 1..=7, ())?;
    let _keyboard = seat.get_keyboard(&qh, ());

    let surface = compositor.create_surface(&qh, ());
    let xdg = wm_base.get_xdg_surface(&surface, &qh, Which::Window);
    let toplevel = xdg.get_toplevel(&qh, Which::Window);
    toplevel.set_title(o.title.clone());
    if let Some(id) = &o.app_id {
        toplevel.set_app_id(id.clone());
    }
    surface.commit();
    // Exported, the window waits for another app's dialog instead of its own.
    let exported: Option<ZxdgExportedV2> = if o.export {
        let exporter: ZxdgExporterV2 = globals.bind(&qh, 1..=1, ())?;
        Some(exporter.export_toplevel(&surface, &qh, ()))
    } else {
        None
    };
    let _exported = exported;
    let window = Part { surface, toplevel, size: o.size, shadow: 0, fill: WINDOW };
    // A moment later the dialog opens: the sync's callback wakes the queue.
    let (after, run_for) = (o.after, o.run_for);
    let (wake, waker) = (conn.clone(), qh.clone());
    std::thread::spawn(move || {
        std::thread::sleep(Duration::from_secs_f64(after));
        wake.display().sync(&waker, ());
        let _ = wake.flush();
    });
    if let Some(secs) = run_for {
        std::thread::spawn(move || {
            std::thread::sleep(Duration::from_secs_f64(secs));
            std::process::exit(0);
        });
    }
    let mut app = App { compositor, wm_base, wm_dialog, opts: o, shm, window, dialog: None, closed: false, answered: false };
    while !app.closed {
        queue.blocking_dispatch(&mut app)?;
    }
    Ok(())
}

impl App {
    /// The dialog of the window, with its shadow around its window geometry.
    fn open_dialog(&mut self, qh: &QueueHandle<Self>) {
        let s = self.opts.shadow as i32;
        let surface = self.compositor.create_surface(qh, ());
        let xdg = self.wm_base.get_xdg_surface(&surface, qh, Which::Dialog);
        let toplevel = xdg.get_toplevel(qh, Which::Dialog);
        toplevel.set_parent(Some(&self.window.toplevel));
        toplevel.set_title(format!("{} dialog", self.opts.title));
        if let (true, Some(wm)) = (self.opts.modeless, &self.wm_dialog) {
            let d: XdgDialogV1 = wm.get_xdg_dialog(&toplevel, qh, ());
            d.unset_modal();
        }
        xdg.set_window_geometry(s, s, self.opts.dialog.0 as i32, self.opts.dialog.1 as i32);
        surface.commit();
        self.dialog = Some(Part { surface, toplevel, size: self.opts.dialog, shadow: self.opts.shadow, fill: DIALOG });
        say("dialog shown");
    }
}

impl Dispatch<WlCallback, ()> for App {
    fn event(app: &mut Self, _: &WlCallback, _: <WlCallback as wayland_client::Proxy>::Event, _: &(), _: &Connection, qh: &QueueHandle<Self>) {
        if app.dialog.is_none() && !app.opts.export {
            app.open_dialog(qh);
        }
    }
}

impl Dispatch<xdg_surface::XdgSurface, Which> for App {
    fn event(app: &mut Self, xdg: &xdg_surface::XdgSurface, event: xdg_surface::Event, which: &Which, _: &Connection, qh: &QueueHandle<Self>) {
        if let xdg_surface::Event::Configure { serial } = event {
            if *which == Which::Window && std::mem::replace(&mut app.answered, true) && app.opts.slow > 0 {
                std::thread::sleep(Duration::from_millis(app.opts.slow));
            }
            xdg.ack_configure(serial);
            if let Err(err) = app.draw(qh, *which) {
                say(&format!("cannot draw: {err}"));
            }
        }
    }
}

impl Dispatch<xdg_toplevel::XdgToplevel, Which> for App {
    fn event(app: &mut Self, _: &xdg_toplevel::XdgToplevel, event: xdg_toplevel::Event, which: &Which, _: &Connection, _: &QueueHandle<Self>) {
        match event {
            xdg_toplevel::Event::Configure { width, height, .. } => {
                say(&format!("configure {} {width} {height}", which.name()));
                // The window takes the size it is given; the dialog keeps its own.
                if *which == Which::Window && width > 0 && height > 0 {
                    app.window.size = (width as u32, height as u32);
                }
            }
            xdg_toplevel::Event::Close if *which == Which::Window => app.closed = true,
            // Asked to close, the dialog goes away; the window stays.
            xdg_toplevel::Event::Close => {
                if let Some(d) = app.dialog.take() {
                    d.toplevel.destroy();
                    d.surface.destroy();
                    say("dialog closed");
                }
            }
            _ => {}
        }
    }
}

impl Dispatch<wl_keyboard::WlKeyboard, ()> for App {
    fn event(app: &mut Self, _: &wl_keyboard::WlKeyboard, event: wl_keyboard::Event, _: &(), _: &Connection, _: &QueueHandle<Self>) {
        if let wl_keyboard::Event::Enter { surface, .. } = event {
            let which = if surface == app.window.surface { "window" } else { "dialog" };
            say(&format!("focus {which}"));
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

impl Dispatch<WlRegistry, GlobalListContents> for App {
    fn event(_: &mut Self, _: &WlRegistry, _: <WlRegistry as wayland_client::Proxy>::Event, _: &GlobalListContents, _: &Connection, _: &QueueHandle<Self>) {}
}

delegate_noop!(App: ignore WlCompositor);
delegate_noop!(App: ignore WlSurface);
delegate_noop!(App: ignore wl_shm::WlShm);
delegate_noop!(App: ignore WlShmPool);
delegate_noop!(App: ignore WlBuffer);
delegate_noop!(App: ignore wl_seat::WlSeat);
delegate_noop!(App: ignore XdgWmDialogV1);
delegate_noop!(App: ignore XdgDialogV1);
delegate_noop!(App: ignore ZxdgExporterV2);

impl Dispatch<ZxdgExportedV2, ()> for App {
    fn event(_: &mut Self, _: &ZxdgExportedV2, event: zxdg_exported_v2::Event, _: &(), _: &Connection, _: &QueueHandle<Self>) {
        if let zxdg_exported_v2::Event::Handle { handle } = event {
            say(&format!("exported {handle}"));
        }
    }
}
