// SPDX-License-Identifier: FSL-1.1-ALv2
// Copyright (c) 2026 Sergey Nemesh <snemesh@gmail.com>
//! Test client for where the pointer lands: an xdg window that draws its
//! own frame with a transparent shadow of `--shadow` px around it and says
//! so with `xdg_surface.set_window_geometry`, as Chromium, Electron and GTK
//! windows do. It prints every pointer position it hears, in its own
//! surface's coordinates (the shadow included), for `scripts/check-pointer`
//! and `scripts/check-resize` to read. Not shipped with NovaOS:
//!
//! ```text
//! cargo build --release --example pointer_client
//! pointer_client [--shadow N] [--resize-border N] [--server-frame] [--size WxH] [--title TITLE] [--app-id ID] [--for SECS] [--drag [--file PATH]] [--drop] [--own-cursor] [--menu] [--stale-menu]
//! ```
//!
//! `--app-id ID`: the app id of its window (`nova-pointer-client` by
//! default), for `scripts/check-dock-icons` to stand in for a program.
//!
//! `--drag`: a press starts a drag (wl_data_device.start_drag) with a 40 px
//! magenta icon at an offset of (-20, -20) from the pointer, for
//! `scripts/check-pointer` to look for. `--own-cursor`: the pointer is a
//! surface of its own (wl_pointer.set_cursor, set again on every motion as
//! Chromium does), redrawn on every frame callback it gets, as an animated
//! cursor is: `cursor frame N` lines.
//! With `--file PATH` the drag carries that file (`text/uri-list`), as a
//! chat's attachment does. `--drop`: it takes drops of files (`text/uri-list`, copied), as a chat
//! does, for `scripts/check-drag`: `drag enter X Y`, `drag leave` and
//! `dropped URI…` lines.
//!
//! `--menu`: a press opens a 200×120 red menu at the pointer, an xdg popup
//! with a grab, as a program's menu is: `menu open` and `menu done` lines
//! (`scripts/check-shot-hover`).
//!
//! `--stale-menu`: a menu as a client that means harm opens one: its grab
//! names a serial that is not the press's, and it keeps the popup when
//! NovaOS dismisses it (`scripts/check-lock-grab`).
//! `--resize-border N`: it takes the pointer N px into its shadow and is
//! resized from there, as Chromium is: it names the edge's cursor
//! (wp_cursor_shape_v1) and asks to be resized on a press
//! (`xdg_toplevel.resize`). `--server-frame`: it asks NovaOS for its frame
//! (xdg-decoration, server side) instead of drawing one. `--min-size WxH`:
//! it cannot be drawn smaller (`xdg_toplevel.set_min_size`), for the
//! frames NovaOS chooses in `scripts/check-resize`.
//!
//! `--hold-commit FILE`: if FILE exists, flush each configure acknowledgement
//! and hold the matching surface commit until FILE is removed (`check-aim-focus`).
//!
//! Lines: `configure W H`, `enter X Y`, `motion X Y`, `leave`,
//! `cursor SHAPE`, `resize EDGE`, `button CODE pressed|released`,
//! `drag started`, `cursor frame N`,
//! `axis h|v VALUE`, `v120 h|v STEPS`, and from the keyboard `focus`,
//! `key CODE pressed|released` (evdev codes) and `mods DEPRESSED LOCKED
//! GROUP` (for `scripts/check-agent-input`).

use std::{io::Write, os::fd::AsFd, time::Duration};
use wayland_client::{
    delegate_noop,
    globals::{registry_queue_init, GlobalListContents},
    protocol::{
        wl_buffer::WlBuffer, wl_callback::WlCallback, wl_compositor::WlCompositor, wl_data_device, wl_data_device_manager::WlDataDeviceManager, wl_data_offer, wl_data_source,
        wl_keyboard, wl_pointer, wl_registry::WlRegistry, wl_seat, wl_shm, wl_shm_pool::WlShmPool, wl_surface::WlSurface,
    },
    Connection, Dispatch, QueueHandle, WEnum,
};
use wayland_client::protocol::wl_region::WlRegion;
use wayland_protocols::{
    wp::cursor_shape::v1::client::{
        wp_cursor_shape_device_v1::{Shape, WpCursorShapeDeviceV1},
        wp_cursor_shape_manager_v1::WpCursorShapeManagerV1,
    },
    xdg::{
        decoration::zv1::client::{
            zxdg_decoration_manager_v1::ZxdgDecorationManagerV1,
            zxdg_toplevel_decoration_v1::{Mode, ZxdgToplevelDecorationV1},
        },
        shell::client::{xdg_popup, xdg_positioner, xdg_surface, xdg_toplevel, xdg_wm_base},
    },
};

type Res<T> = Result<T, Box<dyn std::error::Error>>;

fn say(line: &str) {
    let mut out = std::io::stdout().lock();
    let _ = writeln!(out, "{line}");
    let _ = out.flush();
}

struct Opts {
    shadow: u32,
    border: u32,
    server_frame: bool,
    size: (u32, u32),
    title: String,
    app_id: String,
    run_for: Option<f64>,
    hold_commit: Option<std::path::PathBuf>,
    drag: bool,
    drop: bool,
    file: Option<String>,
    own_cursor: bool,
    min_size: Option<(i32, i32)>,
    menu: bool,
    stale_menu: bool,
}

impl Opts {
    fn parse(args: &[String]) -> Res<Self> {
        let mut o = Opts { shadow: 0, border: 0, server_frame: false, size: (600, 400), title: "pointer client".into(), app_id: "nova-pointer-client".into(), run_for: None, hold_commit: None, drag: false, drop: false, file: None, own_cursor: false, min_size: None, menu: false, stale_menu: false };
        let mut it = args.iter();
        while let Some(a) = it.next() {
            let mut val = || it.next().ok_or_else(|| format!("{a} needs a value"));
            match a.as_str() {
                "--shadow" => o.shadow = val()?.parse()?,
                "--resize-border" => o.border = val()?.parse()?,
                "--server-frame" => o.server_frame = true,
                "--size" => {
                    let v = val()?;
                    let (w, h) = v.split_once('x').ok_or("--size WxH")?;
                    o.size = (w.parse()?, h.parse()?);
                }
                "--title" => o.title = val()?.clone(),
                "--app-id" => o.app_id = val()?.clone(),
                "--hold-commit" => o.hold_commit = Some(val()?.into()),
                "--for" => o.run_for = Some(val()?.parse()?),
                "--drag" => o.drag = true,
                "--drop" => o.drop = true,
                "--file" => o.file = Some(val()?.clone()),
                "--own-cursor" => o.own_cursor = true,
                "--menu" => o.menu = true,
                "--stale-menu" => {
                    o.menu = true;
                    o.stale_menu = true;
                }
                "--min-size" => {
                    let v = val()?;
                    let (w, h) = v.split_once('x').ok_or("--min-size WxH")?;
                    o.min_size = Some((w.parse()?, h.parse()?));
                }
                _ => return Err(format!("unknown option {a}").into()),
            }
        }
        if o.border > o.shadow {
            return Err("--resize-border lies in the shadow: no wider than --shadow".into());
        }
        Ok(o)
    }
}

struct App {
    compositor: WlCompositor,
    hold_commit: Option<std::path::PathBuf>,
    shm: wl_shm::WlShm,
    surface: WlSurface,
    toplevel: xdg_toplevel::XdgToplevel,
    seat: wl_seat::WlSeat,
    pointer: Option<wl_pointer::WlPointer>,
    keyboard: Option<wl_keyboard::WlKeyboard>,
    shapes: Option<WpCursorShapeManagerV1>,
    cursor: Option<WpCursorShapeDeviceV1>,
    shadow: u32,
    /// How far into the shadow it takes the pointer and is resized from.
    border: u32,
    /// The window's size without the shadow: the configured one, or ours.
    size: (u32, u32),
    /// The edge under the pointer, and the serial of its enter.
    edge: Option<xdg_toplevel::ResizeEdge>,
    entered: u32,
    closed: bool,
    /// `--drag`: drags start from it.
    data_device: Option<wl_data_device::WlDataDevice>,
    data_manager: Option<WlDataDeviceManager>,
    /// `--own-cursor`: the pointer's surface, and the frames it was told to draw.
    own_cursor: Option<WlSurface>,
    cursor_frames: u32,
    /// `--drag`: presses start drags.
    drags: bool,
    /// `--file`: what they carry.
    file: Option<String>,
    /// `--drop`: the file drag over the window.
    offer: Option<wl_data_offer::WlDataOffer>,
    /// `--menu`: presses open a menu on the window's xdg surface, and the open one.
    menus: Option<(xdg_wm_base::XdgWmBase, xdg_surface::XdgSurface)>,
    menu: Option<(WlSurface, xdg_popup::XdgPopup)>,
    /// `--stale-menu`: the grab names another serial, a dismissed menu is kept.
    stale_menu: bool,
    pointer_at: (f64, f64),
}

/// The xdg surface of a `--menu` popup.
struct Menu;

/// `--menu`'s size.
const MENU: (u32, u32) = (200, 120);

impl App {
    /// A `w`×`h` buffer of ARGB pixels from `pixel(x, y)`.
    fn buffer(&self, qh: &QueueHandle<Self>, (w, h): (u32, u32), pixel: impl Fn(u32, u32) -> u32) -> Res<WlBuffer> {
        let mut data = Vec::with_capacity((w * h * 4) as usize);
        for y in 0..h {
            for x in 0..w {
                data.extend_from_slice(&pixel(x, y).to_le_bytes());
            }
        }
        let path = std::env::temp_dir().join(format!("pointer-client-{}", std::process::id()));
        let mut file = std::fs::OpenOptions::new().read(true).write(true).create(true).truncate(true).open(&path)?;
        std::fs::remove_file(&path)?;
        file.write_all(&data)?;
        let pool = self.shm.create_pool(file.as_fd(), data.len() as i32, qh, ());
        let buffer = pool.create_buffer(0, w as i32, h as i32, (w * 4) as i32, wl_shm::Format::Argb8888, qh, ());
        pool.destroy();
        Ok(buffer)
    }

    /// The window and its shadow: a transparent margin, then an opaque window.
    fn draw(&self, qh: &QueueHandle<Self>) -> Res<()> {
        let s = self.shadow;
        let (w, h) = (self.size.0 + 2 * s, self.size.1 + 2 * s);
        let buffer = self.buffer(qh, (w, h), |x, y| if x >= s && y >= s && x < w - s && y < h - s { 0xFFF4F4F4 } else { 0x20000000 })?;
        if self.border > 0 {
            // The window and its resize border; the rest of the shadow lets the pointer through.
            let b = self.border as i32;
            let region = self.compositor.create_region(qh, ());
            region.add(s as i32 - b, s as i32 - b, self.size.0 as i32 + 2 * b, self.size.1 as i32 + 2 * b);
            self.surface.set_input_region(Some(&region));
            region.destroy();
        }
        self.surface.attach(Some(&buffer), 0, 0);
        self.surface.damage_buffer(0, 0, w as i32, h as i32);
        self.surface.commit();
        Ok(())
    }

    /// The edge of the window at a point of its surface, in its resize border.
    fn edge_at(&self, x: f64, y: f64) -> Option<xdg_toplevel::ResizeEdge> {
        use xdg_toplevel::ResizeEdge as E;
        if self.border == 0 {
            return None;
        }
        let s = self.shadow as f64;
        let (w, h) = (self.size.0 as f64, self.size.1 as f64);
        let (left, right, top, bottom) = (x < s, x >= s + w, y < s, y >= s + h);
        Some(match (left, right, top, bottom) {
            (true, _, true, _) => E::TopLeft,
            (_, true, true, _) => E::TopRight,
            (true, _, _, true) => E::BottomLeft,
            (_, true, _, true) => E::BottomRight,
            (true, ..) => E::Left,
            (_, true, ..) => E::Right,
            (_, _, true, _) => E::Top,
            (.., true) => E::Bottom,
            _ => return None,
        })
    }

    /// `--own-cursor`: the next picture of the pointer, and a callback for
    /// the one after.
    fn draw_cursor(&mut self, qh: &QueueHandle<Self>) {
        let Some(surface) = self.own_cursor.clone() else { return };
        let shade = if self.cursor_frames.is_multiple_of(2) { 0xFF2060FF } else { 0xFF20C060 };
        let Ok(buffer) = self.buffer(qh, (16, 16), |_, _| shade) else { return };
        surface.frame(qh, ());
        surface.attach(Some(&buffer), 0, 0);
        surface.damage_buffer(0, 0, 16, 16);
        surface.commit();
    }

    /// `--drag`: a drag with a magenta icon whose top left is 20 px up and
    /// left of the pointer.
    fn start_drag(&self, qh: &QueueHandle<Self>, serial: u32) -> Res<()> {
        let (Some(device), Some(manager)) = (&self.data_device, &self.data_manager) else { return Err("no data device".into()) };
        let source = manager.create_data_source(qh, ());
        source.offer(if self.file.is_some() { "text/uri-list" } else { "text/plain" }.into());
        source.set_actions(wayland_client::protocol::wl_data_device_manager::DndAction::Copy);
        let icon = self.compositor.create_surface(qh, ());
        device.start_drag(Some(&source), &self.surface, Some(&icon), serial);
        let buffer = self.buffer(qh, (40, 40), |_, _| 0xFFFF00FF)?;
        // wl_surface 5 moves a surface with `offset`, not with attach's x, y.
        icon.offset(-20, -20);
        icon.attach(Some(&buffer), 0, 0);
        icon.damage_buffer(0, 0, 40, 40);
        icon.commit();
        Ok(())
    }

    /// `--menu`: a popup at the pointer that grabs it with the press's `serial`.
    fn open_menu(&mut self, qh: &QueueHandle<Self>, serial: u32) {
        let Some((base, parent)) = &self.menus else { return };
        if self.menu.is_some() {
            return;
        }
        let positioner = base.create_positioner(qh, ());
        positioner.set_size(MENU.0 as i32, MENU.1 as i32);
        positioner.set_anchor_rect(self.pointer_at.0 as i32 - self.shadow as i32, self.pointer_at.1 as i32 - self.shadow as i32, 1, 1);
        positioner.set_anchor(xdg_positioner::Anchor::TopLeft);
        positioner.set_gravity(xdg_positioner::Gravity::BottomRight);
        let surface = self.compositor.create_surface(qh, ());
        let xdg = base.get_xdg_surface(&surface, qh, Menu);
        let popup = xdg.get_popup(Some(parent), &positioner, qh, ());
        popup.grab(&self.seat, if self.stale_menu { serial.wrapping_add(1000) } else { serial });
        positioner.destroy();
        surface.commit();
        self.menu = Some((surface, popup));
    }

    /// Name the cursor for what the pointer is over now.
    fn point(&mut self, x: f64, y: f64, entered: bool) {
        use xdg_toplevel::ResizeEdge as E;
        let edge = self.edge_at(x, y);
        if edge == self.edge && !entered {
            return;
        }
        self.edge = edge;
        let (shape, name) = match edge {
            Some(E::Top) => (Shape::NResize, "n_resize"),
            Some(E::Bottom) => (Shape::SResize, "s_resize"),
            Some(E::Left) => (Shape::WResize, "w_resize"),
            Some(E::Right) => (Shape::EResize, "e_resize"),
            Some(E::TopLeft) => (Shape::NwResize, "nw_resize"),
            Some(E::TopRight) => (Shape::NeResize, "ne_resize"),
            Some(E::BottomLeft) => (Shape::SwResize, "sw_resize"),
            Some(E::BottomRight) => (Shape::SeResize, "se_resize"),
            _ => (Shape::Default, "default"),
        };
        if let Some(cursor) = &self.cursor {
            cursor.set_shape(self.entered, shape);
            say(&format!("cursor {name}"));
        }
    }
}

fn main() -> Res<()> {
    let args: Vec<String> = std::env::args().skip(1).collect();
    let opts = Opts::parse(&args)?;
    let conn = Connection::connect_to_env()?;
    let (globals, mut queue) = registry_queue_init::<App>(&conn)?;
    let qh = queue.handle();
    let compositor: WlCompositor = globals.bind(&qh, 1..=5, ())?;
    let shm: wl_shm::WlShm = globals.bind(&qh, 1..=1, ())?;
    let base: xdg_wm_base::XdgWmBase = globals.bind(&qh, 1..=5, ())?;
    let seat: wl_seat::WlSeat = globals.bind(&qh, 1..=8, ())?;
    let shapes: Option<WpCursorShapeManagerV1> = if opts.own_cursor { None } else { globals.bind(&qh, 1..=1, ()).ok() };
    let data_manager: Option<WlDataDeviceManager> = if opts.drag || opts.drop { Some(globals.bind(&qh, 3..=3, ())?) } else { None };
    let data_device = data_manager.as_ref().map(|m| m.get_data_device(&seat, &qh, ()));
    let own_cursor = opts.own_cursor.then(|| compositor.create_surface(&qh, ()));
    let surface = compositor.create_surface(&qh, ());
    let xdg = base.get_xdg_surface(&surface, &qh, ());
    let toplevel = xdg.get_toplevel(&qh, ());
    let menus = opts.menu.then(|| (base.clone(), xdg.clone()));
    toplevel.set_title(opts.title.clone());
    toplevel.set_app_id(opts.app_id.clone());
    if let Some((w, h)) = opts.min_size {
        toplevel.set_min_size(w, h);
    }
    let _frame = if opts.server_frame {
        let decorations: ZxdgDecorationManagerV1 = globals.bind(&qh, 1..=1, ())?;
        let decoration = decorations.get_toplevel_decoration(&toplevel, &qh, ());
        decoration.set_mode(Mode::ServerSide);
        Some(decoration)
    } else {
        None
    };
    // Where the window is on its surface: inside the shadow.
    let s = opts.shadow as i32;
    xdg.set_window_geometry(s, s, opts.size.0 as i32, opts.size.1 as i32);
    surface.commit();
    let mut app = App {
        compositor,
        hold_commit: opts.hold_commit,
        shm,
        surface,
        toplevel,
        seat,
        pointer: None,
        keyboard: None,
        shapes,
        cursor: None,
        shadow: opts.shadow,
        border: opts.border,
        size: opts.size,
        edge: None,
        entered: 0,
        closed: false,
        data_device,
        data_manager,
        own_cursor,
        cursor_frames: 0,
        drags: opts.drag,
        file: opts.file.clone(),
        offer: None,
        menus,
        menu: None,
        stale_menu: opts.stale_menu,
        pointer_at: (0.0, 0.0),
    };
    if let Some(secs) = opts.run_for {
        std::thread::spawn(move || {
            std::thread::sleep(Duration::from_secs_f64(secs));
            std::process::exit(0);
        });
    }
    while !app.closed {
        queue.blocking_dispatch(&mut app)?;
    }
    Ok(())
}

impl Dispatch<WlRegistry, GlobalListContents> for App {
    fn event(_: &mut Self, _: &WlRegistry, _: wayland_client::protocol::wl_registry::Event, _: &GlobalListContents, _: &Connection, _: &QueueHandle<Self>) {}
}

delegate_noop!(App: ignore WlCompositor);
delegate_noop!(App: ignore WlSurface);
delegate_noop!(App: ignore WlShmPool);
delegate_noop!(App: ignore WlBuffer);
delegate_noop!(App: ignore WlRegion);
delegate_noop!(App: ignore wl_shm::WlShm);
delegate_noop!(App: ignore WpCursorShapeManagerV1);
delegate_noop!(App: ignore WpCursorShapeDeviceV1);
delegate_noop!(App: ignore ZxdgDecorationManagerV1);
delegate_noop!(App: ignore ZxdgToplevelDecorationV1);
delegate_noop!(App: ignore WlDataDeviceManager);
delegate_noop!(App: ignore wl_data_offer::WlDataOffer);
delegate_noop!(App: ignore xdg_positioner::XdgPositioner);

/// `--menu`: the menu drawn red once configured, gone when NovaOS dismisses it.
impl Dispatch<xdg_surface::XdgSurface, Menu> for App {
    fn event(app: &mut Self, xdg: &xdg_surface::XdgSurface, event: xdg_surface::Event, _: &Menu, _: &Connection, qh: &QueueHandle<Self>) {
        let xdg_surface::Event::Configure { serial } = event else { return };
        xdg.ack_configure(serial);
        let Some((surface, _)) = &app.menu else { return };
        match app.buffer(qh, MENU, |_, _| 0xFFE02020) {
            Ok(buffer) => {
                surface.attach(Some(&buffer), 0, 0);
                surface.damage_buffer(0, 0, MENU.0 as i32, MENU.1 as i32);
                surface.commit();
                say("menu open");
            }
            Err(err) => say(&format!("draw failed: {err}")),
        }
    }
}

impl Dispatch<xdg_popup::XdgPopup, ()> for App {
    fn event(app: &mut Self, _: &xdg_popup::XdgPopup, event: xdg_popup::Event, _: &(), _: &Connection, _: &QueueHandle<Self>) {
        if let xdg_popup::Event::PopupDone = event {
            if app.stale_menu {
                return say("menu done, kept");
            }
            if let Some((surface, popup)) = app.menu.take() {
                popup.destroy();
                surface.destroy();
            }
            say("menu done");
        }
    }
}

/// `--file`: a drop reads the file's URI.
impl Dispatch<wl_data_source::WlDataSource, ()> for App {
    fn event(app: &mut Self, _: &wl_data_source::WlDataSource, event: wl_data_source::Event, _: &(), _: &Connection, _: &QueueHandle<Self>) {
        match event {
            wl_data_source::Event::Send { fd, .. } => {
                if let Some(path) = &app.file {
                    let _ = std::fs::File::from(fd).write_all(format!("file://{path}\r\n").as_bytes());
                }
            }
            wl_data_source::Event::DndFinished => say("drag taken"),
            wl_data_source::Event::Cancelled => say("drag cancelled"),
            _ => {}
        }
    }
}

/// `--drop`: drags of files are taken as a copy, and what is dropped is read.
impl Dispatch<wl_data_device::WlDataDevice, ()> for App {
    fn event(app: &mut Self, _: &wl_data_device::WlDataDevice, event: wl_data_device::Event, _: &(), conn: &Connection, _: &QueueHandle<Self>) {
        use wl_data_device::Event as E;
        use wayland_client::protocol::wl_data_device_manager::DndAction;
        match event {
            E::Enter { serial, x, y, id: Some(offer), .. } if !app.drags => {
                offer.accept(serial, Some("text/uri-list".into()));
                offer.set_actions(DndAction::Copy, DndAction::Copy);
                say(&format!("drag enter {x:.1} {y:.1}"));
                app.offer = Some(offer);
            }
            E::Leave => {
                if app.offer.take().is_some() {
                    say("drag leave");
                }
            }
            E::Drop => {
                let Some(offer) = app.offer.take() else { return };
                match read_offer(conn, &offer) {
                    Ok(text) => say(&format!("dropped {}", text.split_whitespace().collect::<Vec<_>>().join(" "))),
                    Err(err) => say(&format!("drop failed: {err}")),
                }
                offer.finish();
                offer.destroy();
            }
            _ => {}
        }
    }

    wayland_client::event_created_child!(App, wl_data_device::WlDataDevice, [
        wl_data_device::EVT_DATA_OFFER_OPCODE => (wl_data_offer::WlDataOffer, ()),
    ]);
}

/// The file list of a dropped `offer`, read to the end.
fn read_offer(conn: &Connection, offer: &wl_data_offer::WlDataOffer) -> Res<String> {
    use std::{io::Read, os::fd::{FromRawFd, OwnedFd}};
    let mut fds = [0; 2];
    // Safety: `fds` has room for both ends.
    if unsafe { libc::pipe2(fds.as_mut_ptr(), libc::O_CLOEXEC) } != 0 {
        return Err(std::io::Error::last_os_error().into());
    }
    // Safety: pipe2 just made them, and nothing else owns them.
    let (read, write) = unsafe { (OwnedFd::from_raw_fd(fds[0]), OwnedFd::from_raw_fd(fds[1])) };
    offer.receive("text/uri-list".into(), write.as_fd());
    drop(write);
    conn.flush()?;
    let mut text = String::new();
    std::fs::File::from(read).read_to_string(&mut text)?;
    Ok(text)
}

/// `--own-cursor`: the pointer may draw its next picture.
impl Dispatch<WlCallback, ()> for App {
    fn event(app: &mut Self, _: &WlCallback, _: wayland_client::protocol::wl_callback::Event, _: &(), _: &Connection, qh: &QueueHandle<Self>) {
        app.cursor_frames += 1;
        say(&format!("cursor frame {}", app.cursor_frames));
        app.draw_cursor(qh);
    }
}

impl Dispatch<wl_seat::WlSeat, ()> for App {
    fn event(app: &mut Self, seat: &wl_seat::WlSeat, event: wl_seat::Event, _: &(), _: &Connection, qh: &QueueHandle<Self>) {
        if let wl_seat::Event::Capabilities { capabilities: WEnum::Value(caps) } = event {
            if caps.contains(wl_seat::Capability::Pointer) && app.pointer.is_none() {
                let pointer = seat.get_pointer(qh, ());
                app.cursor = app.shapes.as_ref().map(|shapes| shapes.get_pointer(&pointer, qh, ()));
                app.pointer = Some(pointer);
            }
            if caps.contains(wl_seat::Capability::Keyboard) && app.keyboard.is_none() {
                app.keyboard = Some(seat.get_keyboard(qh, ()));
            }
        }
    }
}

impl Dispatch<wl_pointer::WlPointer, ()> for App {
    fn event(app: &mut Self, pointer: &wl_pointer::WlPointer, event: wl_pointer::Event, _: &(), _: &Connection, qh: &QueueHandle<Self>) {
        match event {
            wl_pointer::Event::Enter { serial, surface_x, surface_y, .. } => {
                say(&format!("enter {surface_x:.1} {surface_y:.1}"));
                app.pointer_at = (surface_x, surface_y);
                app.entered = serial;
                app.point(surface_x, surface_y, true);
                if let Some(surface) = &app.own_cursor {
                    pointer.set_cursor(serial, Some(surface), 0, 0);
                    app.draw_cursor(qh);
                }
            }
            wl_pointer::Event::Motion { surface_x, surface_y, .. } => {
                say(&format!("motion {surface_x:.1} {surface_y:.1}"));
                app.pointer_at = (surface_x, surface_y);
                app.point(surface_x, surface_y, false);
                // As Chromium does on every move: the pointer named again.
                if let Some(surface) = &app.own_cursor {
                    pointer.set_cursor(app.entered, Some(surface), 0, 0);
                }
            }
            wl_pointer::Event::Leave { .. } => {
                say("leave");
                app.edge = None;
            }
            wl_pointer::Event::Button { serial, button, state: WEnum::Value(state), .. } => {
                let pressed = state == wl_pointer::ButtonState::Pressed;
                say(&format!("button {button} {}", if pressed { "pressed" } else { "released" }));
                if let Some(edge) = app.edge.filter(|_| pressed) {
                    app.toplevel.resize(&app.seat, serial, edge);
                    say(&format!("resize {edge:?}"));
                } else if pressed && app.menus.is_some() {
                    app.open_menu(qh, serial);
                } else if pressed && app.drags {
                    match app.start_drag(qh, serial) {
                        Ok(()) => say("drag started"),
                        Err(err) => say(&format!("drag failed: {err}")),
                    }
                }
            }
            wl_pointer::Event::Axis { axis: WEnum::Value(axis), value, .. } => {
                say(&format!("axis {} {value:.1}", if axis == wl_pointer::Axis::HorizontalScroll { "h" } else { "v" }));
            }
            wl_pointer::Event::AxisValue120 { axis: WEnum::Value(axis), value120 } => {
                say(&format!("v120 {} {value120}", if axis == wl_pointer::Axis::HorizontalScroll { "h" } else { "v" }));
            }
            _ => {}
        }
    }
}

impl Dispatch<wl_keyboard::WlKeyboard, ()> for App {
    fn event(_: &mut Self, _: &wl_keyboard::WlKeyboard, event: wl_keyboard::Event, _: &(), _: &Connection, _: &QueueHandle<Self>) {
        match event {
            wl_keyboard::Event::Enter { .. } => say("focus"),
            wl_keyboard::Event::Key { key, state: WEnum::Value(state), .. } => {
                say(&format!("key {key} {}", if state == wl_keyboard::KeyState::Pressed { "pressed" } else { "released" }));
            }
            wl_keyboard::Event::Modifiers { mods_depressed, mods_locked, group, .. } => say(&format!("mods {mods_depressed} {mods_locked} {group}")),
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

impl Dispatch<xdg_surface::XdgSurface, ()> for App {
    fn event(app: &mut Self, xdg: &xdg_surface::XdgSurface, event: xdg_surface::Event, _: &(), conn: &Connection, qh: &QueueHandle<Self>) {
        if let xdg_surface::Event::Configure { serial } = event {
            xdg.ack_configure(serial);
            if let Some(path) = app.hold_commit.as_ref().filter(|path| path.exists()) {
                conn.flush().expect("send the ack before holding the commit");
                say("holding commit after ack");
                while path.exists() {
                    std::thread::sleep(Duration::from_millis(10));
                }
            }
            let s = app.shadow as i32;
            xdg.set_window_geometry(s, s, app.size.0 as i32, app.size.1 as i32);
            say(&format!("configure {} {}", app.size.0, app.size.1));
            if let Err(err) = app.draw(qh) {
                say(&format!("draw failed: {err}"));
            }
        }
    }
}

impl Dispatch<xdg_toplevel::XdgToplevel, ()> for App {
    fn event(app: &mut Self, _: &xdg_toplevel::XdgToplevel, event: xdg_toplevel::Event, _: &(), _: &Connection, _: &QueueHandle<Self>) {
        match event {
            xdg_toplevel::Event::Configure { width, height, .. } if width > 0 && height > 0 => app.size = (width as u32, height as u32),
            xdg_toplevel::Event::Close => app.closed = true,
            _ => {}
        }
    }
}
