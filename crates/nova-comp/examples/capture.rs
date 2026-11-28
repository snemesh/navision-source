// SPDX-License-Identifier: FSL-1.1-ALv2
// Copyright (c) 2026 Sergey Nemesh <snemesh@gmail.com>
//! A screen capture client for checking nova-comp's capture protocols
//! (dev only, not installed). Runs against the compositor of
//! `WAYLAND_DISPLAY`:
//!
//! ```text
//! capture wlr OUT.png [--region X,Y,W,H] [--cursor] [--damage] [--repeat N] [--dmabuf]
//! capture ext OUT.png [--cursor] [--frames N] [--toplevel APP_ID]
//! capture compare A.png B.png [--at X,Y] [--corners R] [--tolerance N]
//! ```
//!
//! `wlr` copies one frame with zwlr_screencopy_manager_v1 (`--damage`: a
//! plain copy, then a `copy_with_damage`, timing how long it waited);
//! `--repeat` times N plain copies; `--dmabuf` copies into a linear dmabuf
//! instead of shm (GBM on the render node; udmabuf without one). `ext` runs an ext-image-copy-capture
//! session on the output (or on the window of an app id listed by
//! ext-foreign-toplevel-list): the first frame and N-1 more, each waiting
//! for a change. `compare` checks B against A (or against the part of A at
//! X,Y), leaving out R pixels at each corner and differences up to N.
//! Pixels are saved as RGBA PNGs; X formats get opaque alpha.

use std::{
    fs::File,
    os::{
        fd::{AsFd, AsRawFd, FromRawFd, OwnedFd},
        unix::fs::FileExt,
    },
    time::{Duration, Instant},
};
use wayland_client::{
    delegate_noop,
    globals::{registry_queue_init, GlobalList, GlobalListContents},
    protocol::{wl_buffer, wl_output, wl_registry, wl_shm, wl_shm_pool},
    Connection, Dispatch, EventQueue, QueueHandle, WEnum,
};
use wayland_protocols::{
    ext::{
        foreign_toplevel_list::v1::client::{ext_foreign_toplevel_handle_v1, ext_foreign_toplevel_list_v1},
        image_capture_source::v1::client::{
            ext_foreign_toplevel_image_capture_source_manager_v1, ext_image_capture_source_v1, ext_output_image_capture_source_manager_v1,
        },
        image_copy_capture::v1::client::{ext_image_copy_capture_frame_v1, ext_image_copy_capture_manager_v1, ext_image_copy_capture_session_v1},
    },
    wp::linux_dmabuf::zv1::client::{zwp_linux_buffer_params_v1, zwp_linux_dmabuf_v1},
};
use wayland_protocols_wlr::screencopy::v1::client::{zwlr_screencopy_frame_v1, zwlr_screencopy_manager_v1};

type Rect = (i32, i32, i32, i32);

#[derive(Default)]
struct App {
    /// wl_shm buffer of the last wlr frame: format, width, height, stride.
    shm: Option<(u32, u32, u32, u32)>,
    linux_dmabuf: Option<(u32, u32, u32)>,
    buffer_done: bool,
    flags: Option<u32>,
    /// Size and shm formats of the ext session.
    size: Option<(u32, u32)>,
    shm_formats: Vec<u32>,
    dmabuf_formats: usize,
    constraints_done: bool,
    stopped: bool,
    damage: Vec<Rect>,
    transform: Option<u32>,
    presented: bool,
    ready: bool,
    failed: Option<u32>,
    /// Windows of ext-foreign-toplevel-list and their app ids.
    toplevels: Vec<(ext_foreign_toplevel_handle_v1::ExtForeignToplevelHandleV1, String)>,
}

fn main() -> Result<(), String> {
    let args: Vec<String> = std::env::args().skip(1).collect();
    let words: Vec<&str> = args.iter().map(String::as_str).collect();
    match words.as_slice() {
        ["compare", a, b, rest @ ..] => compare(a, b, rest),
        [mode @ ("wlr" | "ext"), out, rest @ ..] => {
            let conn = Connection::connect_to_env().map_err(|e| format!("no Wayland compositor: {e}"))?;
            let (globals, mut queue) = registry_queue_init::<App>(&conn).map_err(|e| e.to_string())?;
            let qh = queue.handle();
            let mut app = App::default();
            let shm: wl_shm::WlShm = globals.bind(&qh, 1..=1, ()).map_err(|e| e.to_string())?;
            let output: wl_output::WlOutput = globals.bind(&qh, 1..=4, ()).map_err(|e| e.to_string())?;
            if *mode == "wlr" {
                wlr(&globals, &mut queue, &mut app, &shm, &output, out, rest)
            } else {
                ext(&globals, &mut queue, &mut app, &shm, &output, out, rest)
            }
        }
        _ => Err("usage: capture wlr|ext OUT.png [options] | capture compare A.png B.png [--at X,Y]".into()),
    }
}

fn flag(rest: &[&str], name: &str) -> bool {
    rest.contains(&name)
}

fn value<'a>(rest: &[&'a str], name: &str) -> Option<&'a str> {
    rest.iter().position(|a| *a == name).and_then(|i| rest.get(i + 1)).copied()
}

fn numbers(s: &str) -> Result<Vec<i32>, String> {
    s.split(',').map(|v| v.parse().map_err(|_| format!("not a number: {v}"))).collect()
}

fn wait(queue: &mut EventQueue<App>, app: &mut App, done: impl Fn(&App) -> bool) -> Result<(), String> {
    while !done(app) {
        queue.blocking_dispatch(app).map_err(|e| e.to_string())?;
    }
    Ok(())
}

/// A shm buffer backed by a file in /dev/shm, read back with pread.
struct ShmBuffer {
    file: File,
    buffer: wl_buffer::WlBuffer,
    size: (u32, u32, u32),
    format: u32,
}

impl ShmBuffer {
    fn new(shm: &wl_shm::WlShm, qh: &QueueHandle<App>, (w, h, stride): (u32, u32, u32), format: u32) -> Result<Self, String> {
        let path = format!("/dev/shm/nova-capture-{}-{}", std::process::id(), Instant::now().elapsed().as_nanos());
        let file = File::options().read(true).write(true).create_new(true).open(&path).map_err(|e| e.to_string())?;
        let _ = std::fs::remove_file(&path);
        file.set_len((stride * h) as u64).map_err(|e| e.to_string())?;
        let pool = shm.create_pool(file.as_fd(), (stride * h) as i32, qh, ());
        let wl_format = wl_shm::Format::try_from(format).map_err(|_| format!("unknown shm format {format:#x}"))?;
        let buffer = pool.create_buffer(0, w as i32, h as i32, stride as i32, wl_format, qh, ());
        pool.destroy();
        Ok(ShmBuffer { file, buffer, size: (w, h, stride), format })
    }

    /// The pixels as RGBA rows.
    fn rgba(&self) -> Result<Vec<u8>, String> {
        let (w, h, stride) = self.size;
        let mut raw = vec![0; (stride * h) as usize];
        self.file.read_exact_at(&mut raw, 0).map_err(|e| e.to_string())?;
        let (bgr, opaque) = match wl_shm::Format::try_from(self.format) {
            Ok(wl_shm::Format::Xrgb8888) => (true, true),
            Ok(wl_shm::Format::Argb8888) => (true, false),
            Ok(wl_shm::Format::Xbgr8888) => (false, true),
            Ok(wl_shm::Format::Abgr8888) => (false, false),
            _ => return Err(format!("cannot read format {:#x}", self.format)),
        };
        let mut out = Vec::with_capacity((w * h * 4) as usize);
        for row in raw.chunks(stride as usize).take(h as usize) {
            for p in row[..(w * 4) as usize].as_chunks::<4>().0 {
                let (r, b) = if bgr { (p[2], p[0]) } else { (p[0], p[2]) };
                out.extend_from_slice(&[r, p[1], b, if opaque { 255 } else { p[3] }]);
            }
        }
        Ok(out)
    }
}

/// A linear dmabuf, read back by mapping it: allocated with GBM on the
/// render node, or, with none (NovaOS on the software renderer, a CI
/// runner), made of plain memory by the kernel's udmabuf.
struct DmaBuffer {
    memory: Memory,
    buffer: wl_buffer::WlBuffer,
    size: (u32, u32),
}

enum Memory {
    Gbm(gbm::BufferObject<()>),
    /// The memfd the dmabuf is made of: what the compositor draws into it is here.
    Udmabuf(File),
}

impl DmaBuffer {
    fn new(globals: &GlobalList, qh: &QueueHandle<App>, fourcc: u32, (w, h): (u32, u32)) -> Result<Self, String> {
        let dmabuf: zwp_linux_dmabuf_v1::ZwpLinuxDmabufV1 = globals.bind(qh, 3..=4, ()).map_err(|e| e.to_string())?;
        let params = dmabuf.create_params(qh, ());
        let (memory, stride, modifier) = match File::options().read(true).write(true).open("/dev/dri/renderD128") {
            Ok(node) => {
                let gbm = gbm::Device::new(node).map_err(|e| e.to_string())?;
                let format = gbm::Format::try_from(fourcc).map_err(|_| format!("unknown fourcc {fourcc:#x}"))?;
                let bo = gbm
                    .create_buffer_object::<()>(w, h, format, gbm::BufferObjectFlags::RENDERING | gbm::BufferObjectFlags::LINEAR)
                    .map_err(|e| format!("gbm: {e}"))?;
                let modifier = u64::from(bo.modifier());
                let fd = bo.fd().map_err(|e| e.to_string())?;
                params.add(fd.as_fd(), 0, bo.offset(0), bo.stride(), (modifier >> 32) as u32, modifier as u32);
                let stride = bo.stride();
                (Memory::Gbm(bo), stride, modifier)
            }
            Err(_) => {
                let (memfd, fd) = udmabuf(w as usize * 4 * h as usize)?;
                // Linear: modifier 0.
                params.add(fd.as_fd(), 0, 0, w * 4, 0, 0);
                (Memory::Udmabuf(memfd), w * 4, 0)
            }
        };
        let buffer = params.create_immed(w as i32, h as i32, fourcc, zwp_linux_buffer_params_v1::Flags::empty(), qh, ());
        let kind = if matches!(memory, Memory::Gbm(_)) { "gbm" } else { "udmabuf" };
        println!("dmabuf ({kind}): {w}x{h} fourcc {fourcc:#x} modifier {modifier:#x} stride {stride}");
        Ok(DmaBuffer { memory, buffer, size: (w, h) })
    }

    /// The pixels as RGBA rows (the buffer is XRGB8888).
    fn rgba(&self) -> Result<Vec<u8>, String> {
        let (w, h) = self.size;
        let rows = |data: &[u8], stride: usize| {
            let mut out = Vec::with_capacity((w * h * 4) as usize);
            for row in data.chunks(stride).take(h as usize) {
                for p in row[..(w * 4) as usize].as_chunks::<4>().0 {
                    out.extend_from_slice(&[p[2], p[1], p[0], 255]);
                }
            }
            out
        };
        match &self.memory {
            Memory::Gbm(bo) => bo.map(0, 0, w, h, |m| rows(m.buffer(), m.stride() as usize)).map_err(|e| format!("mapping the dmabuf: {e}")),
            Memory::Udmabuf(memfd) => {
                let mut raw = vec![0; (w * 4 * h) as usize];
                memfd.read_exact_at(&mut raw, 0).map_err(|e| format!("reading the udmabuf: {e}"))?;
                Ok(rows(&raw, (w * 4) as usize))
            }
        }
    }
}

/// `len` bytes of memory as a dmabuf (udmabuf): the memfd it is made of
/// and the dmabuf.
fn udmabuf(len: usize) -> Result<(File, OwnedFd), String> {
    let err = |what: &str| format!("{what}: {}", std::io::Error::last_os_error());
    // udmabuf takes whole pages.
    let len = len.div_ceil(4096) * 4096;
    // SAFETY: a NUL-terminated name; the descriptor returned is ours.
    let memfd = unsafe { libc::memfd_create(c"nova-capture".as_ptr(), libc::MFD_ALLOW_SEALING | libc::MFD_CLOEXEC) };
    if memfd < 0 {
        return Err(err("memfd_create"));
    }
    // SAFETY: just made, owned by nothing else.
    let memfd = unsafe { File::from_raw_fd(memfd) };
    memfd.set_len(len as u64).map_err(|e| e.to_string())?;
    // udmabuf takes only memory that cannot shrink under it.
    // SAFETY: fcntl on a descriptor this owns.
    if unsafe { libc::fcntl(memfd.as_raw_fd(), libc::F_ADD_SEALS, libc::F_SEAL_SHRINK) } < 0 {
        return Err(err("sealing the memfd"));
    }
    let dev = File::options().read(true).write(true).open("/dev/udmabuf").map_err(|e| format!("no render node, and /dev/udmabuf: {e}"))?;
    /// `struct udmabuf_create` of linux/udmabuf.h.
    #[repr(C)]
    struct Create {
        memfd: u32,
        flags: u32,
        offset: u64,
        size: u64,
    }
    const UDMABUF_FLAGS_CLOEXEC: u32 = 1;
    // _IOW('u', 0x42, struct udmabuf_create)
    const UDMABUF_CREATE: u64 = (1 << 30) | ((std::mem::size_of::<Create>() as u64) << 16) | ((b'u' as u64) << 8) | 0x42;
    let create = Create { memfd: memfd.as_raw_fd() as u32, flags: UDMABUF_FLAGS_CLOEXEC, offset: 0, size: len as u64 };
    // SAFETY: the argument is the struct the ioctl reads; the descriptor returned is ours.
    let fd = unsafe { libc::ioctl(dev.as_raw_fd(), UDMABUF_CREATE as _, &create) };
    if fd < 0 {
        return Err(err("UDMABUF_CREATE"));
    }
    // SAFETY: just made, owned by nothing else.
    Ok((memfd, unsafe { OwnedFd::from_raw_fd(fd) }))
}

fn save(path: &str, (w, h): (u32, u32), rgba: &[u8]) -> Result<(), String> {
    let file = std::io::BufWriter::new(File::create(path).map_err(|e| format!("{path}: {e}"))?);
    let mut enc = png::Encoder::new(file, w, h);
    enc.set_color(png::ColorType::Rgba);
    enc.set_depth(png::BitDepth::Eight);
    enc.write_header().and_then(|mut w| w.write_image_data(rgba)).map_err(|e| e.to_string())
}

fn wlr(globals: &GlobalList, queue: &mut EventQueue<App>, app: &mut App, shm: &wl_shm::WlShm, output: &wl_output::WlOutput, out: &str, rest: &[&str]) -> Result<(), String> {
    let qh = queue.handle();
    let manager: zwlr_screencopy_manager_v1::ZwlrScreencopyManagerV1 = globals.bind(&qh, 1..=3, ()).map_err(|e| e.to_string())?;
    let cursor = flag(rest, "--cursor") as i32;
    let region = value(rest, "--region").map(numbers).transpose()?;
    let capture = |app: &mut App| {
        *app = App::default();
        match region.as_deref() {
            Some(&[x, y, w, h]) => manager.capture_output_region(cursor, output, x, y, w, h, &qh, ()),
            _ => manager.capture_output(cursor, output, &qh, ()),
        }
    };
    let frame = capture(app);
    wait(queue, app, |a| a.buffer_done || a.failed.is_some())?;
    let (format, w, h, stride) = app.shm.ok_or("no shm buffer offered")?;
    println!("buffer: shm format {format:#x} {w}x{h} stride {stride}; dmabuf {:?}", app.linux_dmabuf);
    let buffer = ShmBuffer::new(shm, &qh, (w, h, stride), format)?;
    let dma = match (flag(rest, "--dmabuf"), app.linux_dmabuf) {
        (true, Some((fourcc, w, h))) => Some(DmaBuffer::new(globals, &qh, fourcc, (w, h))?),
        (true, None) => return Err("no dmabuf offered".into()),
        (false, _) => None,
    };
    let target = dma.as_ref().map_or(&buffer.buffer, |d| &d.buffer);
    let copy = |queue: &mut EventQueue<App>, app: &mut App, frame: &zwlr_screencopy_frame_v1::ZwlrScreencopyFrameV1, damage: bool| -> Result<Duration, String> {
        let t = Instant::now();
        if damage {
            frame.copy_with_damage(target);
            // Once the compositor has the request, a check makes the change it waits for.
            queue.roundtrip(app).map_err(|e| e.to_string())?;
            println!("copy_with_damage: armed");
        } else {
            frame.copy(target);
        }
        wait(queue, app, |a| a.ready || a.failed.is_some())?;
        if app.failed.is_some() {
            return Err("the copy failed".into());
        }
        frame.destroy();
        Ok(t.elapsed())
    };
    let took = copy(queue, app, &frame, false)?;
    println!("copy: ready after {:.2} ms, flags {:?}", took.as_secs_f64() * 1e3, app.flags);
    if flag(rest, "--damage") {
        let frame = capture(app);
        wait(queue, app, |a| a.buffer_done || a.failed.is_some())?;
        println!("copy_with_damage: waiting for a change…");
        let took = copy(queue, app, &frame, true)?;
        println!("copy_with_damage: ready after {:.2} ms, damage {:?}", took.as_secs_f64() * 1e3, app.damage);
    }
    if let Some(n) = value(rest, "--repeat") {
        let n: usize = n.parse().map_err(|_| "--repeat N")?;
        let mut times = Vec::new();
        for _ in 0..n {
            let frame = capture(app);
            wait(queue, app, |a| a.buffer_done || a.failed.is_some())?;
            times.push(copy(queue, app, &frame, false)?.as_secs_f64() * 1e3);
        }
        report("copy", &mut times);
    }
    match &dma {
        Some(dma) => save(out, (w, h), &dma.rgba()?),
        None => save(out, (w, h), &buffer.rgba()?),
    }
}

fn ext(globals: &GlobalList, queue: &mut EventQueue<App>, app: &mut App, shm: &wl_shm::WlShm, output: &wl_output::WlOutput, out: &str, rest: &[&str]) -> Result<(), String> {
    let qh = queue.handle();
    let manager: ext_image_copy_capture_manager_v1::ExtImageCopyCaptureManagerV1 = globals.bind(&qh, 1..=1, ()).map_err(|e| e.to_string())?;
    let source = match value(rest, "--toplevel") {
        None => {
            let sources: ext_output_image_capture_source_manager_v1::ExtOutputImageCaptureSourceManagerV1 =
                globals.bind(&qh, 1..=1, ()).map_err(|e| e.to_string())?;
            sources.create_source(output, &qh, ())
        }
        Some(app_id) => {
            // The window from ext-foreign-toplevel-list, by its app id.
            let _list: ext_foreign_toplevel_list_v1::ExtForeignToplevelListV1 = globals.bind(&qh, 1..=1, ()).map_err(|e| e.to_string())?;
            queue.roundtrip(app).map_err(|e| e.to_string())?;
            queue.roundtrip(app).map_err(|e| e.to_string())?;
            let handle = app.toplevels.iter().find(|(_, id)| id == app_id).map(|(h, _)| h.clone()).ok_or(format!("no window of {app_id} listed"))?;
            let sources: ext_foreign_toplevel_image_capture_source_manager_v1::ExtForeignToplevelImageCaptureSourceManagerV1 =
                globals.bind(&qh, 1..=1, ()).map_err(|e| e.to_string())?;
            sources.create_source(&handle, &qh, ())
        }
    };
    let options = if flag(rest, "--cursor") { ext_image_copy_capture_manager_v1::Options::PaintCursors } else { ext_image_copy_capture_manager_v1::Options::empty() };
    let session = manager.create_session(&source, options, &qh, ());
    wait(queue, app, |a| a.constraints_done || a.stopped)?;
    if app.stopped {
        return Err("the session stopped".into());
    }
    let (w, h) = app.size.ok_or("no buffer size")?;
    println!("session: {w}x{h}, shm formats {:x?}, {} dmabuf formats", app.shm_formats, app.dmabuf_formats);
    let format = wl_shm::Format::Xrgb8888 as u32;
    if !app.shm_formats.contains(&format) {
        return Err("XRGB8888 is not offered".into());
    }
    let buffer = ShmBuffer::new(shm, &qh, (w, h, w * 4), format)?;
    let frames: usize = value(rest, "--frames").map_or(Ok(1), str::parse).map_err(|_| "--frames N")?;
    let mut times = Vec::new();
    for i in 0..frames {
        app.damage.clear();
        (app.ready, app.failed, app.presented, app.transform) = (false, None, false, None);
        let frame = session.create_frame(&qh, ());
        frame.attach_buffer(&buffer.buffer);
        frame.damage_buffer(0, 0, w as i32, h as i32);
        let t = Instant::now();
        frame.capture();
        wait(queue, app, |a| a.ready || a.failed.is_some())?;
        let took = t.elapsed().as_secs_f64() * 1e3;
        if let Some(reason) = app.failed {
            return Err(format!("frame {i} failed: reason {reason}"));
        }
        println!("frame {i}: ready after {took:.2} ms, transform {:?}, presentation time {}, damage {:?}", app.transform, app.presented, app.damage);
        times.push(took);
        frame.destroy();
    }
    if frames > 2 {
        report("ext frames after the first", &mut times[1..].to_vec());
    }
    session.destroy();
    save(out, (w, h), &buffer.rgba()?)
}

fn report(what: &str, times: &mut [f64]) {
    times.sort_by(f64::total_cmp);
    let mean = times.iter().sum::<f64>() / times.len() as f64;
    println!("{what}: {} frames, mean {mean:.2} ms, min {:.2}, p50 {:.2}, max {:.2}", times.len(), times[0], times[times.len() / 2], times[times.len() - 1]);
}

fn load(path: &str) -> Result<(u32, u32, Vec<u8>), String> {
    let file = File::open(path).map_err(|e| format!("{path}: {e}"))?;
    let mut reader = png::Decoder::new(std::io::BufReader::new(file)).read_info().map_err(|e| format!("{path}: {e}"))?;
    let mut buf = vec![0; reader.output_buffer_size()];
    let info = reader.next_frame(&mut buf).map_err(|e| format!("{path}: {e}"))?;
    if info.color_type != png::ColorType::Rgba || info.bit_depth != png::BitDepth::Eight {
        return Err(format!("{path}: not 8-bit RGBA"));
    }
    buf.truncate(info.buffer_size());
    Ok((info.width, info.height, buf))
}

fn compare(a: &str, b: &str, rest: &[&str]) -> Result<(), String> {
    let (aw, ah, ap) = load(a)?;
    let (bw, bh, bp) = load(b)?;
    let at = value(rest, "--at").map(numbers).transpose()?;
    let (ox, oy) = match at.as_deref() {
        Some(&[x, y]) => (x as u32, y as u32),
        None => (0, 0),
        _ => return Err("--at X,Y".into()),
    };
    if ox + bw > aw || oy + bh > ah {
        return Err(format!("{b} ({bw}x{bh}) at {ox},{oy} does not fit in {a} ({aw}x{ah})"));
    }
    // `--corners R`: differences within R pixels of a corner are counted apart
    // (a window's rounded corners on screen).
    let r = value(rest, "--corners").map(str::parse::<u32>).transpose().map_err(|_| "--corners R")?.unwrap_or(0);
    // `--tolerance N`: channels that differ by N or less count as equal.
    let tolerance = value(rest, "--tolerance").map(str::parse::<u8>).transpose().map_err(|_| "--tolerance N")?.unwrap_or(0);
    let (mut rgb, mut alpha, mut max, mut corners) = (0usize, 0usize, 0u8, 0usize);
    let mut bbox: Option<(u32, u32, u32, u32)> = None;
    for y in 0..bh {
        for x in 0..bw {
            let i = ((y * bw + x) * 4) as usize;
            let j = (((oy + y) * aw + ox + x) * 4) as usize;
            let (p, q) = (&bp[i..i + 4], &ap[j..j + 4]);
            let diff = p[..3].iter().zip(&q[..3]).map(|(p, q)| p.abs_diff(*q)).max().unwrap_or(0);
            if diff > 0 && (x < r || x >= bw - r) && (y < r || y >= bh - r) {
                corners += 1;
            } else if diff > tolerance {
                rgb += 1;
                max = max.max(diff);
                let b = bbox.get_or_insert((x, y, x, y));
                *b = (b.0.min(x), b.1.min(y), b.2.max(x), b.3.max(y));
            }
            alpha += (p[3] != q[3]) as usize;
        }
    }
    let corners = if r > 0 { format!(" (and {corners} within {r} px of a corner)") } else { String::new() };
    println!("{b} vs {a} at {ox},{oy}: {bw}x{bh}, {rgb} pixels differ in RGB (max {max}){corners}, {alpha} in alpha, differing box {bbox:?}");
    if rgb == 0 { Ok(()) } else { Err("pixels differ".into()) }
}

impl Dispatch<wl_registry::WlRegistry, GlobalListContents> for App {
    fn event(_: &mut Self, _: &wl_registry::WlRegistry, _: wl_registry::Event, _: &GlobalListContents, _: &Connection, _: &QueueHandle<Self>) {}
}

delegate_noop!(App: ignore wl_shm::WlShm);
delegate_noop!(App: ignore wl_buffer::WlBuffer);
delegate_noop!(App: ignore wl_output::WlOutput);
delegate_noop!(App: wl_shm_pool::WlShmPool);
delegate_noop!(App: zwlr_screencopy_manager_v1::ZwlrScreencopyManagerV1);
delegate_noop!(App: ext_output_image_capture_source_manager_v1::ExtOutputImageCaptureSourceManagerV1);
delegate_noop!(App: ext_foreign_toplevel_image_capture_source_manager_v1::ExtForeignToplevelImageCaptureSourceManagerV1);

impl Dispatch<ext_foreign_toplevel_list_v1::ExtForeignToplevelListV1, ()> for App {
    fn event(_: &mut Self, _: &ext_foreign_toplevel_list_v1::ExtForeignToplevelListV1, _: ext_foreign_toplevel_list_v1::Event, _: &(), _: &Connection, _: &QueueHandle<Self>) {}

    wayland_client::event_created_child!(App, ext_foreign_toplevel_list_v1::ExtForeignToplevelListV1, [
        ext_foreign_toplevel_list_v1::EVT_TOPLEVEL_OPCODE => (ext_foreign_toplevel_handle_v1::ExtForeignToplevelHandleV1, ()),
    ]);
}

impl Dispatch<ext_foreign_toplevel_handle_v1::ExtForeignToplevelHandleV1, ()> for App {
    fn event(app: &mut Self, handle: &ext_foreign_toplevel_handle_v1::ExtForeignToplevelHandleV1, event: ext_foreign_toplevel_handle_v1::Event, _: &(), _: &Connection, _: &QueueHandle<Self>) {
        if let ext_foreign_toplevel_handle_v1::Event::AppId { app_id } = event {
            match app.toplevels.iter_mut().find(|(h, _)| h == handle) {
                Some(entry) => entry.1 = app_id,
                None => app.toplevels.push((handle.clone(), app_id)),
            }
        }
    }
}
delegate_noop!(App: ext_image_capture_source_v1::ExtImageCaptureSourceV1);
delegate_noop!(App: ext_image_copy_capture_manager_v1::ExtImageCopyCaptureManagerV1);
delegate_noop!(App: ignore zwp_linux_dmabuf_v1::ZwpLinuxDmabufV1);
delegate_noop!(App: ignore zwp_linux_buffer_params_v1::ZwpLinuxBufferParamsV1);

impl Dispatch<zwlr_screencopy_frame_v1::ZwlrScreencopyFrameV1, ()> for App {
    fn event(app: &mut Self, _: &zwlr_screencopy_frame_v1::ZwlrScreencopyFrameV1, event: zwlr_screencopy_frame_v1::Event, _: &(), _: &Connection, _: &QueueHandle<Self>) {
        use zwlr_screencopy_frame_v1::Event;
        match event {
            Event::Buffer { format: WEnum::Value(f), width, height, stride } => app.shm = Some((f as u32, width, height, stride)),
            Event::LinuxDmabuf { format, width, height } => app.linux_dmabuf = Some((format, width, height)),
            Event::BufferDone => app.buffer_done = true,
            Event::Flags { flags } => app.flags = Some(flags.into_result().map(|f| f.bits()).unwrap_or(u32::MAX)),
            Event::Damage { x, y, width, height } => app.damage.push((x as i32, y as i32, width as i32, height as i32)),
            Event::Ready { .. } => app.ready = true,
            Event::Failed => app.failed = Some(0),
            _ => {}
        }
    }
}

impl Dispatch<ext_image_copy_capture_session_v1::ExtImageCopyCaptureSessionV1, ()> for App {
    fn event(app: &mut Self, _: &ext_image_copy_capture_session_v1::ExtImageCopyCaptureSessionV1, event: ext_image_copy_capture_session_v1::Event, _: &(), _: &Connection, _: &QueueHandle<Self>) {
        use ext_image_copy_capture_session_v1::Event;
        match event {
            Event::BufferSize { width, height } => app.size = Some((width, height)),
            Event::ShmFormat { format: WEnum::Value(f) } => app.shm_formats.push(f as u32),
            Event::DmabufFormat { .. } => app.dmabuf_formats += 1,
            Event::Done => app.constraints_done = true,
            Event::Stopped => app.stopped = true,
            _ => {}
        }
    }
}

impl Dispatch<ext_image_copy_capture_frame_v1::ExtImageCopyCaptureFrameV1, ()> for App {
    fn event(app: &mut Self, _: &ext_image_copy_capture_frame_v1::ExtImageCopyCaptureFrameV1, event: ext_image_copy_capture_frame_v1::Event, _: &(), _: &Connection, _: &QueueHandle<Self>) {
        use ext_image_copy_capture_frame_v1::Event;
        match event {
            Event::Transform { transform } => app.transform = Some(transform.into_result().map(|t| t as u32).unwrap_or(u32::MAX)),
            Event::Damage { x, y, width, height } => app.damage.push((x, y, width, height)),
            Event::PresentationTime { .. } => app.presented = true,
            Event::Ready => app.ready = true,
            Event::Failed { reason } => app.failed = Some(reason.into_result().map(|r| r as u32).unwrap_or(u32::MAX)),
            _ => {}
        }
    }
}
