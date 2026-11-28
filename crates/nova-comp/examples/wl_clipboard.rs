// SPDX-License-Identifier: FSL-1.1-ALv2
// Copyright (c) 2026 Sergey Nemesh <snemesh@gmail.com>
//! A Wayland app's side of the clipboard, for checking the bridge to X11
//! apps (`x11-probe --copy` / `--paste`) against a headless NovaOS. Not
//! shipped with NovaOS:
//!
//! ```text
//! wl_clipboard copy TEXT [--mime TYPE] [--release SECS] [--for SECS]
//! wl_clipboard paste [--late] [--for SECS]
//! ```
//!
//! With `--mime` (`image/png`, `text/uri-list`…) TEXT is a file whose bytes
//! are offered as that type: a picture on the clipboard.
//!
//! It shows an overlay surface that takes the keyboard (the clipboard
//! belongs to the focused app). `copy` puts TEXT on the clipboard and,
//! after `--release`, gives the keyboard back while it keeps serving the
//! text; `paste` prints what the clipboard holds when it gets the keyboard.
//! With `--late` it makes its data device only once it has the keyboard, as
//! toolkits that set it up from the seat's capabilities do (nova-app,
//! smithay-clipboard), for `scripts/check-shell-protocols`.

use std::{
    io::{Read, Write},
    os::fd::AsFd,
    time::{Duration, Instant},
};
use wayland_client::{
    delegate_noop,
    globals::{registry_queue_init, GlobalListContents},
    protocol::{
        wl_buffer::WlBuffer, wl_compositor::WlCompositor, wl_data_device, wl_data_device_manager::WlDataDeviceManager, wl_data_offer,
        wl_data_source, wl_keyboard, wl_registry::WlRegistry, wl_seat, wl_shm, wl_shm_pool::WlShmPool, wl_surface::WlSurface,
    },
    Connection, Dispatch, QueueHandle, WEnum,
};
use wayland_protocols_wlr::layer_shell::v1::client::{zwlr_layer_shell_v1, zwlr_layer_surface_v1};

type Res<T> = Result<T, Box<dyn std::error::Error>>;
const TEXT: &str = "text/plain;charset=utf-8";

fn say(line: &str) {
    let mut out = std::io::stdout().lock();
    let _ = writeln!(out, "wl_clipboard: {line}");
    let _ = out.flush();
}

#[derive(Default)]
struct App {
    copy: Option<String>,
    /// What `copy` offers: its type and bytes (`--mime`), else TEXT.
    offer: Option<(String, Vec<u8>)>,
    paste: bool,
    /// Make the data device only after the keyboard came.
    late: bool,
    shm: Option<wl_shm::WlShm>,
    seat: Option<wl_seat::WlSeat>,
    devices: Option<WlDataDeviceManager>,
    device: Option<wl_data_device::WlDataDevice>,
    keyboard: Option<wl_keyboard::WlKeyboard>,
    surface: Option<(WlSurface, zwlr_layer_surface_v1::ZwlrLayerSurfaceV1)>,
    source: Option<wl_data_source::WlDataSource>,
    pasted: bool,
}

fn main() -> Res<()> {
    let args: Vec<String> = std::env::args().skip(1).collect();
    let mut app = App::default();
    let mut rest = match args.first().map(String::as_str) {
        Some("copy") => {
            app.copy = Some(args.get(1).ok_or("copy needs TEXT")?.clone());
            &args[2..]
        }
        Some("paste") => {
            app.paste = true;
            &args[1..]
        }
        _ => return Err("usage: wl_clipboard copy TEXT [--release SECS] [--for SECS] | paste [--late] [--for SECS]".into()),
    };
    if let [flag, more @ ..] = rest {
        if flag == "--late" {
            app.late = true;
            rest = more;
        }
    }
    let (mut release, mut run_for) = (None, 5.0);
    while let [flag, value, more @ ..] = rest {
        match flag.as_str() {
            "--release" => release = Some(value.parse::<f64>()?),
            "--for" => run_for = value.parse()?,
            "--mime" => app.offer = Some((value.clone(), std::fs::read(app.copy.as_deref().ok_or("--mime is for copy")?)?)),
            other => return Err(format!("unknown option {other}").into()),
        }
        rest = more;
    }

    let conn = Connection::connect_to_env()?;
    let (globals, mut queue) = registry_queue_init::<App>(&conn)?;
    let qh = queue.handle();
    let compositor: WlCompositor = globals.bind(&qh, 1..=5, ())?;
    app.shm = Some(globals.bind(&qh, 1..=1, ())?);
    app.seat = Some(globals.bind(&qh, 1..=7, ())?);
    app.devices = Some(globals.bind(&qh, 1..=3, ())?);
    let shell: zwlr_layer_shell_v1::ZwlrLayerShellV1 = globals.bind(&qh, 1..=4, ())?;
    let surface = compositor.create_surface(&qh, ());
    let layer = shell.get_layer_surface(&surface, None, zwlr_layer_shell_v1::Layer::Overlay, "wl-clipboard".into(), &qh, ());
    layer.set_size(120, 80);
    layer.set_anchor(zwlr_layer_surface_v1::Anchor::Bottom | zwlr_layer_surface_v1::Anchor::Right);
    layer.set_keyboard_interactivity(zwlr_layer_surface_v1::KeyboardInteractivity::Exclusive);
    surface.commit();
    app.surface = Some((surface, layer));
    if !app.late {
        app.make_device(&qh);
    }

    let start = Instant::now();
    loop {
        queue.roundtrip(&mut app)?;
        let t = start.elapsed().as_secs_f64();
        if release.is_some_and(|r| t >= r) {
            release = None;
            if let Some((surface, layer)) = app.surface.take() {
                layer.destroy();
                surface.destroy();
                say("released the keyboard, still serving the clipboard");
            }
        }
        if t >= run_for {
            return Ok(());
        }
        std::thread::sleep(Duration::from_millis(20));
    }
}

impl App {
    fn make_device(&mut self, qh: &QueueHandle<Self>) {
        if let (Some(devices), Some(seat), None) = (&self.devices, &self.seat, &self.device) {
            self.device = Some(devices.get_data_device(seat, qh, ()));
        }
    }

    fn buffer(&self, w: u32, h: u32, qh: &QueueHandle<Self>) -> Res<WlBuffer> {
        let shm = self.shm.as_ref().ok_or("no wl_shm")?;
        let data: Vec<u8> = (0..w * h).flat_map(|_| 0xFF30A050u32.to_le_bytes()).collect();
        let path = std::env::temp_dir().join(format!("wl-clipboard-{}", std::process::id()));
        let mut file = std::fs::OpenOptions::new().read(true).write(true).create_new(true).open(&path)?;
        std::fs::remove_file(&path)?;
        file.write_all(&data)?;
        let pool = shm.create_pool(file.as_fd(), data.len() as i32, qh, ());
        let buffer = pool.create_buffer(0, w as i32, h as i32, (w * 4) as i32, wl_shm::Format::Argb8888, qh, ());
        pool.destroy();
        Ok(buffer)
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
delegate_noop!(App: ignore WlDataDeviceManager);
delegate_noop!(App: ignore zwlr_layer_shell_v1::ZwlrLayerShellV1);

impl Dispatch<wl_seat::WlSeat, ()> for App {
    fn event(app: &mut Self, seat: &wl_seat::WlSeat, event: wl_seat::Event, _: &(), _: &Connection, qh: &QueueHandle<Self>) {
        if let wl_seat::Event::Capabilities { capabilities: WEnum::Value(caps) } = event {
            if caps.contains(wl_seat::Capability::Keyboard) && app.keyboard.is_none() {
                app.keyboard = Some(seat.get_keyboard(qh, ()));
            }
        }
    }
}

impl Dispatch<zwlr_layer_surface_v1::ZwlrLayerSurfaceV1, ()> for App {
    fn event(app: &mut Self, layer: &zwlr_layer_surface_v1::ZwlrLayerSurfaceV1, event: zwlr_layer_surface_v1::Event, _: &(), _: &Connection, qh: &QueueHandle<Self>) {
        if let zwlr_layer_surface_v1::Event::Configure { serial, width, height } = event {
            layer.ack_configure(serial);
            if let (Some((surface, _)), Ok(buffer)) = (&app.surface, app.buffer(width.max(1), height.max(1), qh)) {
                surface.attach(Some(&buffer), 0, 0);
                surface.commit();
            }
        }
    }
}

impl Dispatch<wl_keyboard::WlKeyboard, ()> for App {
    fn event(app: &mut Self, _: &wl_keyboard::WlKeyboard, event: wl_keyboard::Event, _: &(), _: &Connection, qh: &QueueHandle<Self>) {
        match event {
            wl_keyboard::Event::Enter { serial, .. } => {
                say("keyboard enter");
                if app.late {
                    app.make_device(qh);
                    say("made the data device");
                }
                if let (Some(text), Some(devices), Some(device)) = (&app.copy, &app.devices, &app.device) {
                    if app.source.is_none() {
                        let source = devices.create_data_source(qh, ());
                        source.offer(app.offer.as_ref().map_or(TEXT, |(mime, _)| mime.as_str()).into());
                        device.set_selection(Some(&source), serial);
                        app.source = Some(source);
                        say(&format!("copied {text:?}"));
                    }
                }
            }
            wl_keyboard::Event::Leave { .. } => say("keyboard leave"),
            _ => {}
        }
    }
}

impl Dispatch<wl_data_source::WlDataSource, ()> for App {
    fn event(app: &mut Self, _: &wl_data_source::WlDataSource, event: wl_data_source::Event, _: &(), _: &Connection, _: &QueueHandle<Self>) {
        match event {
            wl_data_source::Event::Send { mime_type, fd } => {
                let mut file = std::fs::File::from(fd);
                let bytes = app.offer.as_ref().map_or(app.copy.as_deref().unwrap_or("").as_bytes(), |(_, b)| b.as_slice());
                let _ = file.write_all(bytes);
                say(&format!("clipboard read as {mime_type}"));
            }
            wl_data_source::Event::Cancelled => say("clipboard taken by another app"),
            _ => {}
        }
    }
}

impl Dispatch<wl_data_device::WlDataDevice, ()> for App {
    fn event(app: &mut Self, _: &wl_data_device::WlDataDevice, event: wl_data_device::Event, _: &(), conn: &Connection, _: &QueueHandle<Self>) {
        if let wl_data_device::Event::Selection { id } = event {
            if !app.paste || app.pasted {
                return;
            }
            let Some(offer) = id else {
                say("pasted nothing: the clipboard is empty");
                return;
            };
            app.pasted = true;
            let Ok((read, write)) = smithay::reexports::rustix::pipe::pipe() else { return };
            offer.receive(TEXT.into(), write.as_fd());
            drop(write);
            let _ = conn.flush();
            let mut text = String::new();
            let _ = std::fs::File::from(read).read_to_string(&mut text);
            say(&format!("pasted {text:?}"));
        }
    }

    wayland_client::event_created_child!(App, wl_data_device::WlDataDevice, [
        wl_data_device::EVT_DATA_OFFER_OPCODE => (wl_data_offer::WlDataOffer, ()),
    ]);
}

impl Dispatch<wl_data_offer::WlDataOffer, ()> for App {
    fn event(_: &mut Self, _: &wl_data_offer::WlDataOffer, event: wl_data_offer::Event, _: &(), _: &Connection, _: &QueueHandle<Self>) {
        if let wl_data_offer::Event::Offer { mime_type } = event {
            say(&format!("offered {mime_type}"));
        }
    }
}
