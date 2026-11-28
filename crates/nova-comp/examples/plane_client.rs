// SPDX-License-Identifier: FSL-1.1-ALv2
// Copyright (c) 2026 Sergey Nemesh <snemesh@gmail.com>
//! Test client for direct scan-out: an xdg window whose one buffer is a
//! linear XRGB8888 dmabuf made with GBM on a KMS device — the vkms card of
//! `scripts/check-kms` — so that the display can take it on an overlay
//! plane as it is. The picture: `--color` with darker stripes every 32 px,
//! so a part of it missing or moved shows in a comparison. Not shipped
//! with NovaOS:
//!
//! ```text
//! cargo build --release --example plane_client
//! plane_client --device /dev/dri/card0 [--size WxH] [--color RRGGBB] [--for SECS]
//! ```
//!
//! Lines: `configure W H`, `dmabuf W H modifier M stride S`, `shown`, or
//! `error …` when the device or the compositor refuses the buffer.

use std::{fs::File, io::Write, os::fd::AsFd, time::{Duration, Instant}};
use wayland_client::{
    delegate_noop,
    globals::{registry_queue_init, GlobalListContents},
    protocol::{wl_buffer::WlBuffer, wl_compositor::WlCompositor, wl_registry::WlRegistry, wl_surface::WlSurface},
    Connection, Dispatch, QueueHandle,
};
use wayland_protocols::{
    wp::linux_dmabuf::zv1::client::{zwp_linux_buffer_params_v1::{self, ZwpLinuxBufferParamsV1}, zwp_linux_dmabuf_v1::{self, ZwpLinuxDmabufV1}},
    xdg::shell::client::{xdg_surface::{self, XdgSurface}, xdg_toplevel::{self, XdgToplevel}, xdg_wm_base::{self, XdgWmBase}},
};

type Res<T> = Result<T, Box<dyn std::error::Error>>;

/// XRGB8888 as DRM and Wayland name it.
const XRGB8888: u32 = u32::from_le_bytes(*b"XR24");
const LINEAR: u64 = 0;
const INVALID: u64 = 0x00ff_ffff_ffff_ffff;

#[derive(Default)]
struct App {
    /// The modifiers the compositor takes XRGB8888 in (linux-dmabuf v3).
    modifiers: Vec<u64>,
    configured: Option<u32>,
    size: Option<(i32, i32)>,
    closed: bool,
}

impl Dispatch<WlRegistry, GlobalListContents> for App {
    fn event(_: &mut Self, _: &WlRegistry, _: wayland_client::protocol::wl_registry::Event, _: &GlobalListContents, _: &Connection, _: &QueueHandle<Self>) {}
}

impl Dispatch<ZwpLinuxDmabufV1, ()> for App {
    fn event(app: &mut Self, _: &ZwpLinuxDmabufV1, event: zwp_linux_dmabuf_v1::Event, _: &(), _: &Connection, _: &QueueHandle<Self>) {
        if let zwp_linux_dmabuf_v1::Event::Modifier { format, modifier_hi, modifier_lo } = event {
            if format == XRGB8888 {
                app.modifiers.push((u64::from(modifier_hi) << 32) | u64::from(modifier_lo));
            }
        }
    }
}

impl Dispatch<XdgWmBase, ()> for App {
    fn event(_: &mut Self, base: &XdgWmBase, event: xdg_wm_base::Event, _: &(), _: &Connection, _: &QueueHandle<Self>) {
        if let xdg_wm_base::Event::Ping { serial } = event {
            base.pong(serial);
        }
    }
}

impl Dispatch<XdgSurface, ()> for App {
    fn event(app: &mut Self, _: &XdgSurface, event: xdg_surface::Event, _: &(), _: &Connection, _: &QueueHandle<Self>) {
        if let xdg_surface::Event::Configure { serial } = event {
            app.configured = Some(serial);
        }
    }
}

impl Dispatch<XdgToplevel, ()> for App {
    fn event(app: &mut Self, _: &XdgToplevel, event: xdg_toplevel::Event, _: &(), _: &Connection, _: &QueueHandle<Self>) {
        match event {
            xdg_toplevel::Event::Configure { width, height, .. } if width > 0 && height > 0 => app.size = Some((width, height)),
            xdg_toplevel::Event::Close => app.closed = true,
            _ => {}
        }
    }
}

delegate_noop!(App: ignore WlCompositor);
delegate_noop!(App: ignore WlSurface);
delegate_noop!(App: ignore WlBuffer);
delegate_noop!(App: ignore ZwpLinuxBufferParamsV1);

fn value<'a>(args: &'a [String], name: &str) -> Option<&'a str> {
    args.iter().position(|a| a == name).and_then(|i| args.get(i + 1)).map(String::as_str)
}

fn main() {
    if let Err(err) = run() {
        say(&format!("error {err}"));
        std::process::exit(1);
    }
}

fn run() -> Res<()> {
    let args: Vec<String> = std::env::args().skip(1).collect();
    let device = value(&args, "--device").ok_or("--device /dev/dri/cardN")?;
    let (w, h) = match value(&args, "--size") {
        Some(s) => {
            let (w, h) = s.split_once('x').ok_or("--size WxH")?;
            (w.parse::<u32>()?, h.parse::<u32>()?)
        }
        None => (400, 300),
    };
    let color = u32::from_str_radix(value(&args, "--color").unwrap_or("d02090"), 16)?;
    let life = Duration::from_secs_f64(value(&args, "--for").map_or(Ok(600.0), str::parse)?);

    let conn = Connection::connect_to_env()?;
    let (globals, mut queue) = registry_queue_init::<App>(&conn)?;
    let qh = queue.handle();
    let compositor: WlCompositor = globals.bind(&qh, 4..=6, ())?;
    let base: XdgWmBase = globals.bind(&qh, 1..=6, ())?;
    // Version 3: the formats and modifiers come as events (4 sends a feedback instead).
    let dmabuf: ZwpLinuxDmabufV1 = globals.bind(&qh, 3..=3, ()).map_err(|e| format!("no linux-dmabuf: {e}"))?;

    let surface = compositor.create_surface(&qh, ());
    let xdg = base.get_xdg_surface(&surface, &qh, ());
    let toplevel = xdg.get_toplevel(&qh, ());
    toplevel.set_title("plane".into());
    toplevel.set_app_id("nova-plane-client".into());
    surface.commit();
    let mut app = App::default();
    while app.configured.is_none() {
        queue.blocking_dispatch(&mut app)?;
    }
    let (cw, ch) = app.size.unwrap_or((0, 0));
    say(&format!("configure {cw} {ch}"));
    xdg.ack_configure(app.configured.take().unwrap_or_default());

    // On the KMS device itself: a buffer its planes can show as it is.
    let card = File::options().read(true).write(true).open(device).map_err(|e| format!("{device}: {e}"))?;
    let gbm = gbm::Device::new(card)?;
    let mut bo = gbm
        .create_buffer_object::<()>(w, h, gbm::Format::Xrgb8888, gbm::BufferObjectFlags::SCANOUT | gbm::BufferObjectFlags::LINEAR)
        .map_err(|e| format!("gbm on {device}: {e}"))?;
    let (r, g, b) = ((color >> 16) as u8, (color >> 8) as u8, color as u8);
    bo.map_mut(0, 0, w, h, |m| {
        let stride = m.stride() as usize;
        for (y, row) in m.buffer_mut().chunks_mut(stride).take(h as usize).enumerate() {
            let stripe = (y / 32) % 2 == 1;
            for px in row[..(w * 4) as usize].as_chunks_mut::<4>().0 {
                let dim = |c: u8| if stripe { c / 2 } else { c };
                *px = [dim(b), dim(g), dim(r), 255];
            }
        }
    })?;
    // A driver without modifiers (kms_swrast) says "invalid" of a buffer
    // asked linear: say linear when the compositor takes it, so that the
    // planes, which list linear, take the buffer too.
    let modifier = match u64::from(bo.modifier()) {
        INVALID if app.modifiers.contains(&LINEAR) => LINEAR,
        m => m,
    };
    say(&format!("modifiers {:x?}", app.modifiers));
    let fd = bo.fd()?;
    let params = dmabuf.create_params(&qh, ());
    params.add(fd.as_fd(), 0, bo.offset(0), bo.stride(), (modifier >> 32) as u32, modifier as u32);
    let buffer = params.create_immed(w as i32, h as i32, XRGB8888, zwp_linux_buffer_params_v1::Flags::empty(), &qh, ());
    say(&format!("dmabuf {w} {h} modifier {modifier:#x} stride {}", bo.stride()));
    surface.attach(Some(&buffer), 0, 0);
    surface.damage_buffer(0, 0, w as i32, h as i32);
    surface.commit();
    queue.roundtrip(&mut app)?;
    say("shown");

    let until = Instant::now() + life;
    while !app.closed && Instant::now() < until {
        // Configures go on (a move, a focus): each is acknowledged, the buffer stays.
        queue.blocking_dispatch(&mut app)?;
        if let Some(serial) = app.configured.take() {
            xdg.ack_configure(serial);
            surface.commit();
        }
    }
    Ok(())
}

fn say(line: &str) {
    let mut out = std::io::stdout().lock();
    let _ = writeln!(out, "{line}");
    let _ = out.flush();
}
