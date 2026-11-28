// SPDX-License-Identifier: FSL-1.1-ALv2
// Copyright (c) 2026 Sergey Nemesh <snemesh@gmail.com>
//! Headless backend: renders on the GPU render node (or, with none, Mesa's
//! software rasteriser, [`gpu`]) into offscreen buffers.
//!
//! Used on servers without a monitor, for automated checks and for screenshots.
//! No input devices; frames are produced only when the scene changed, at
//! most one per virtual vblank, and the loop sleeps in between ([`draw`]).
//!
//! One virtual monitor of `--size` (logical: `--size 1920x1080 --scale 2`
//! is a 4K monitor) and `--scale`, or several side by side
//! (`--outputs 1920x1080@2,1280x1024`), each with its own buffer, damage
//! and frame. `--screenshot out.png` saves each of them (`out-NAME.png`
//! when there are several). The control socket plugs virtual monitors in
//! and out while it runs (`nova-ctl output-add`, `output-remove`), which is
//! how hotplug is tested without hardware. Their modes, scale and variable
//! refresh change as a real monitor's do ([`monitors`]), so Settings →
//! Мониторы is checked here too. `--bench` times frames instead ([`mod@bench`]).
//! A check reads back what a monitor shows while NovaOS runs on
//! (`nova-ctl scanout`, [`read_back`]) instead of stopping it at a deadline,
//! and ends it with SIGTERM ([`term`]).

mod adapter;
mod bench;
use bench::GpuTimer;
mod cadence;
mod compare;
mod draw;
mod gpu;
mod monitors;
mod read_back;
mod reset;
mod slow;
mod term;

use crate::{
    frame::clock::OutputFrame,
    ipc::Plug,
    outputs::{self, modes::Offered, Virtual},
    render,
    state::NovaState,
    BackendKind, Options,
};
use anyhow::Context;
use nova_core::{OutputId, Rect};
use smithay::{
    backend::{
        allocator::Fourcc,
        renderer::{
            damage::OutputDamageTracker,
            gles::{GlesRenderbuffer, GlesRenderer},
            ImportDma, Offscreen,
        },
        drm::DrmNode,
    },
    output::{Mode, Output, PhysicalProperties, Scale, Subpixel},
    reexports::{
        calloop::{
            timer::{TimeoutAction, Timer},
            EventLoop,
        },
        wayland_server::backend::GlobalId,
    },
    utils::{Buffer, Size, Transform},
};
use std::{
    cell::RefCell,
    path::{Path, PathBuf},
    rc::Rc,
    time::{Duration, Instant},
};

const FRAME: Duration = Duration::from_nanos(1_000_000_000 / 60);

/// One virtual monitor.
struct Screen {
    id: OutputId,
    output: Output,
    global: GlobalId,
    scale: f64,
    /// Size in pixels.
    phys: (i32, i32),
    buffer: GlesRenderbuffer,
    damage: OutputDamageTracker,
    chrome: render::Chrome,
    age: usize,
    frame: OutputFrame,
    /// The last frame's scene, for a frame in which only windows drew new
    /// buffers ([`render::Kept`]); every other frame builds the scene.
    last: Option<render::Kept>,
    /// What it offers ([`monitors::offered`]) and which of them it runs.
    modes: Vec<Offered>,
    mode: usize,
    /// The scale it was plugged in with: the one the settings leave alone.
    base_scale: f64,
    /// Which way its panel is turned (as `--outputs` said): the one the
    /// settings leave alone, as a real panel's `panel orientation`.
    base_transform: Transform,
    /// Variable refresh now, and when it is on ([`crate::outputs::vrr`]).
    vrr: bool,
    vrr_policy: crate::outputs::vrr::VrrPolicy,
    /// Which of its frames are drawn, and which only lay out the scene.
    rasters: draw::Rasters,
}

/// The virtual monitors.
struct Screens {
    list: Vec<Screen>,
    /// How their frames are drawn: every one, or on request (remote).
    raster: draw::Raster,
}

impl Screens {
    /// The number the next monitor is named with: the lowest free one, so
    /// that unplugging `NOVA-HEADLESS-2` and plugging a monitor in again
    /// brings the same name back, as a real connector does.
    fn free_number(&self) -> u32 {
        (1..).find(|n| !self.list.iter().any(|s| s.output.name() == format!("NOVA-HEADLESS-{n}"))).expect("unbounded")
    }
}

/// A virtual monitor `NOVA-HEADLESS-n` of `v` at `at` (logical), its frames drawn as `raster` says.
fn plug_in(renderer: &mut GlesRenderer, state: &mut NovaState, n: u32, v: Virtual, at: (f32, f32), raster: draw::Raster) -> anyhow::Result<Screen> {
    let chrome = render::Chrome::new(renderer, state)?;
    let phys = v.phys();
    let buffer_size: Size<i32, Buffer> = phys.into();
    let buffer: GlesRenderbuffer = renderer.create_buffer(Fourcc::Abgr8888, buffer_size).context("allocating offscreen buffer")?;
    let output = Output::new(
        format!("NOVA-HEADLESS-{n}"),
        PhysicalProperties { size: (0, 0).into(), subpixel: Subpixel::Unknown, make: "NovaOS".into(), model: "Headless".into() },
    );
    // Its own size at the fastest refresh, as a real monitor starts.
    let modes = monitors::offered(phys);
    let current = outputs::modes::pick_mode(&modes, None).unwrap_or(0);
    let mode = Mode { size: phys.into(), refresh: modes[current].refresh_mhz as i32 };
    let location = (at.0.round() as i32, at.1.round() as i32);
    let name = output.name();
    let setting = outputs::settings_for(state.settings.outputs(), &monitors::identity(&name).key(), &name).and_then(|c| c.transform.clone());
    let turn = outputs::turn::chosen(setting.as_deref(), Some(v.transform), &name);
    output.change_current_state(Some(mode), Some(turn), Some(Scale::Fractional(v.scale)), Some(location.into()));
    output.set_preferred(mode);
    let global = output.create_global::<NovaState>(&state.dh);
    let (w, h) = outputs::turn::logical_size(turn, phys, v.scale);
    let id = state.add_output(output.clone(), Rect::new(at.0, at.1, w, h));
    let damage = OutputDamageTracker::from_output(&output);
    let (frame, rasters) = (OutputFrame::new(FRAME), draw::Rasters::new(raster));
    let (scale, base_scale, mode) = (v.scale, v.scale, current);
    let (vrr, vrr_policy) = (false, Default::default());
    let base_transform = v.transform;
    let (age, last) = (0, None);
    Ok(Screen { id, output, global, scale, phys, buffer, damage, chrome, age, frame, last, modes, mode, base_scale, base_transform, vrr, vrr_policy, rasters })
}

/// Where the screenshot of `name` goes: `path` itself with one monitor,
/// `path` with `-NAME` before the extension with several.
fn shot_path(path: &Path, name: &str, several: bool) -> PathBuf {
    if !several {
        return path.to_path_buf();
    }
    let stem = path.file_stem().and_then(|s| s.to_str()).unwrap_or("shot");
    let file = match path.extension().and_then(|e| e.to_str()) {
        Some(ext) => format!("{stem}-{name}.{ext}"),
        None => format!("{stem}-{name}"),
    };
    path.with_file_name(file)
}

pub fn init(event_loop: &mut EventLoop<'static, NovaState>, state: &mut NovaState, opts: &Options) -> anyhow::Result<()> {
    // Not a monitor's GPU: no virtual machine's glass or pacing here, even
    // inside one ([`nova_render::gpu::decide_device`]).
    nova_render::gpu::decide_device(None);
    let (egl, node) = gpu::open()?;
    // A context that hears of GPU resets, made anew after one ([`reset`]);
    // a check may stage one.
    let (mut renderer, probe) = super::gpu_reset::renderer(&egl).context("creating the GLES renderer")?;
    let reset = super::gpu_reset::Watch::new(super::gpu_reset::Staged::from_env(probe));

    let virtuals = if opts.outputs.is_empty() {
        vec![Virtual { size: opts.size, scale: if opts.scale > 0.0 { opts.scale } else { 1.0 }, transform: Transform::Normal }]
    } else {
        opts.outputs.clone()
    };
    let sizes: Vec<_> = virtuals.iter().map(|v| ((v.size.0 as f32, v.size.1 as f32), None)).collect();
    // Remote: the client draws the desktop, the server only what is asked of it.
    let mut screens = Screens { list: Vec::new(), raster: draw::Raster::of(opts.backend) };
    for (v, at) in virtuals.into_iter().zip(nova_core::outputs::arrange(&sizes)) {
        let screen = plug_in(&mut renderer, state, screens.free_number(), v, at, screens.raster)?;
        screens.list.push(screen);
    }

    let deadline = Instant::now() + opts.after;
    let (bench, voice_bench) = (opts.bench, opts.voice_bench);

    // GPU clients hand over their buffers, as on a real monitor; on the
    // software renderer, only when asked ([`gpu::software_dmabuf`]); never
    // in remote mode ([`advertise_dmabuf`]). Recording takes the GPU path
    // whenever the renderer can import.
    let renderer = Rc::new(RefCell::new(renderer));
    let gpu = node.as_deref().map(DrmNode::from_path).and_then(Result::ok);
    let importable = gpu.is_some() || (node.is_none() && gpu::software_dmabuf());
    if advertise_dmabuf(opts.backend, importable) {
        let formats = renderer.borrow().dmabuf_formats();
        let importer = renderer.clone();
        state.init_dmabuf(gpu, formats, move |dmabuf| importer.borrow_mut().import_dmabuf(dmabuf, None).is_ok());
        // Explicit sync as on a monitor's GPU: the render node waits on syncobjs too.
        if let Some(device) = node.as_deref().and_then(gpu::sync_device) {
            state.init_syncobj(&device, None);
        }
    }
    if importable {
        state.capture.set_dmabuf(gpu.map(|g| g.dev_id()), renderer.borrow().egl_context().dmabuf_render_formats().clone());
    }
    let screens = Rc::new(RefCell::new(screens));
    let run = Rc::new(RefCell::new(draw::Run::new(opts.screenshot.clone(), opts.frames.clone(), deadline, voice_bench, reset)));
    // Frames are drawn after every dispatch, each monitor at its own pace
    // ([`draw`]); captures finish on this renderer; virtual monitors are
    // plugged in and out from the control socket.
    state.backend = Some(Rc::new(adapter::Adapter { screens: screens.clone(), renderer: renderer.clone(), run: run.clone() }));
    state.refresh_monitors();
    // The check at login runs here only for a test that names its stand-ins (`NOVA_GPU_CHECK`).
    crate::system::gpu_check::start(state, false, None);

    // Only the checks and benches wake the loop by the clock here.
    let handle = event_loop.handle();
    // A check ends its desk with SIGTERM once it has what it waited for ([`term`]).
    if opts.backend == BackendKind::Headless {
        term::stop_on_term(&handle, |state: &mut NovaState| state.loop_signal.stop())?;
    }
    let at_deadline = Timer::from_deadline(deadline);
    let armed = if bench > 0 {
        handle.insert_source(at_deadline, move |_, _, state| {
            if let (Ok(mut renderer), Ok(mut screens)) = (renderer.try_borrow_mut(), screens.try_borrow_mut()) {
                if let Some(first) = screens.list.first_mut() {
                    bench::run(&mut renderer, first, state, bench, run.borrow().screenshot.as_deref());
                }
            }
            state.loop_signal.stop();
            TimeoutAction::Drop
        })
    } else if opts.screenshot.is_some() && voice_bench == 0 {
        // The next frame is drawn on every monitor and saved.
        handle.insert_source(at_deadline, move |_, _, _| {
            run.borrow_mut().shot_due = true;
            TimeoutAction::Drop
        })
    } else if voice_bench > 0 {
        // A talking orb, fed at the monitor's pace.
        handle.insert_source(Timer::immediate(), move |_, _, state| {
            draw::voice_bench_level(state);
            TimeoutAction::ToDuration(FRAME)
        })
    } else {
        return Ok(());
    };
    armed.map_err(|e| anyhow::anyhow!("event source: {}", e.error))?;
    Ok(())
}

/// The control socket's test hook: a virtual monitor plugged in right of
/// the others, or one unplugged, as a real one would be.
fn plug_virtual(renderer: &mut GlesRenderer, screens: &mut Screens, state: &mut NovaState, plug: Plug) -> Result<(), String> {
    match plug {
        Plug::Add(spec) => {
            let v = outputs::parse_virtual(&spec)?;
            let taken: Vec<(f32, f32)> = state.wm.desktop().outputs().iter().map(|o| (o.screen().x, o.screen().x + o.screen().w)).collect();
            let at = (leftmost_free(&taken, v.size.0 as f32), 0.0);
            let screen = plug_in(renderer, state, screens.free_number(), v, at, screens.raster).map_err(|e| format!("cannot add a monitor: {e:#}"))?;
            screens.list.push(screen);
            Ok(())
        }
        Plug::Remove(name) => {
            let i = screens.list.iter().position(|s| s.output.name() == name).ok_or_else(|| format!("{name} is not a virtual monitor"))?;
            let screen = screens.list.remove(i);
            state.remove_output(&screen.output);
            super::withdraw_global(state, screen.global);
            Ok(())
        }
        // A new size changes the monitor's mode ([`monitors::resize`]).
        Plug::Resize { name, .. } => Err(format!("{name} is resized in place, not plugged")),
    }
}

/// Where a monitor `w` wide goes in the row of those `taken` (each its
/// left and right edge): the first gap from 0 it fits in. Monitors plugged
/// one after another stand side by side as before; one plugged in for
/// another (Remote Navision's new screen, the new comes before the old
/// goes) takes the room the one before it left, so the row stays near 0.
/// X11 knows positions only up to 32767: past that Xwayland's apps take a
/// press on their edge for one elsewhere.
fn leftmost_free(taken: &[(f32, f32)], w: f32) -> f32 {
    let mut sorted = taken.to_vec();
    sorted.sort_by(|a, b| a.0.total_cmp(&b.0));
    let mut x = 0.0_f32;
    for (left, right) in sorted {
        if x + w <= left {
            break;
        }
        x = x.max(right);
    }
    x
}

fn write_png(path: &Path, (w, h): (i32, i32), rgba: &[u8]) -> anyhow::Result<()> {
    let file = std::io::BufWriter::new(std::fs::File::create(path)?);
    let mut enc = png::Encoder::new(file, w as u32, h as u32);
    enc.set_color(png::ColorType::Rgba);
    enc.set_depth(png::BitDepth::Eight);
    enc.write_header()?.write_image_data(&rgba[..(w * h * 4) as usize])?;
    Ok(())
}

/// Whether clients are offered linux-dmabuf, when the renderer can import it.
/// Not in remote mode: it copies only `wl_shm` pixels to the client, and a
/// window drawn into a dmabuf would never reach the Mac.
fn advertise_dmabuf(backend: BackendKind, importable: bool) -> bool {
    importable && backend != BackendKind::Remote
}

#[cfg(test)]
mod tests {
    use super::{advertise_dmabuf, leftmost_free, shot_path};
    use crate::BackendKind;
    use std::path::Path;

    #[test]
    fn a_monitor_takes_the_first_room_from_zero() {
        assert_eq!(leftmost_free(&[], 1280.0), 0.0, "the first at 0");
        assert_eq!(leftmost_free(&[(0.0, 1280.0)], 1920.0), 1280.0, "the next right of it");
        assert_eq!(leftmost_free(&[(0.0, 1280.0), (1280.0, 3200.0)], 800.0), 3200.0);
        // A screen resized, again and again: the new one comes before the old goes.
        let mut at = 0.0;
        for w in [1664.0, 1823.0, 1700.0, 1823.0] {
            let new = leftmost_free(&[(at, at + 1800.0)], w);
            assert!(new < 4000.0, "the row stays near 0, not {new}");
            at = new;
        }
        assert_eq!(leftmost_free(&[(1823.0, 3646.0)], 1700.0), 0.0, "into the room left at 0");
    }

    #[test]
    fn several_monitors_get_a_screenshot_each() {
        assert_eq!(shot_path(Path::new("/tmp/out.png"), "NOVA-HEADLESS-1", false), Path::new("/tmp/out.png"));
        assert_eq!(shot_path(Path::new("/tmp/out.png"), "NOVA-HEADLESS-2", true), Path::new("/tmp/out-NOVA-HEADLESS-2.png"));
        assert_eq!(shot_path(Path::new("out"), "X", true), Path::new("out-X"));
    }

    #[test]
    fn remote_mode_never_offers_dmabuf() {
        assert!(!advertise_dmabuf(BackendKind::Remote, true), "remote copies only wl_shm");
        assert!(advertise_dmabuf(BackendKind::Headless, true), "headless with a GPU takes dmabuf");
        assert!(!advertise_dmabuf(BackendKind::Headless, false), "nothing to import into");
    }
}
