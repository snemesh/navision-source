// SPDX-License-Identifier: FSL-1.1-ALv2
// Copyright (c) 2026 Sergey Nemesh <snemesh@gmail.com>
//! TTY backend: drives every connected monitor through DRM/KMS and reads
//! input through libinput. Access to the GPU and input devices comes from
//! systemd-logind via libseat, so no root is needed.
//!
//! Every connected connector of the primary GPU gets a CRTC and a
//! `DrmOutput` of its own, paced by its own vblank ([`draw`]): when nothing
//! changes nothing is drawn and the loop sleeps. Monitors come and go with
//! udev's change events (hotplug), probed in a worker, and run the mode,
//! scale and variable refresh their settings ask for ([`heads`]). They are
//! laid out left to right in connector order unless settings.json places
//! them ([`crate::outputs`]); the first one lit has the dock.

mod adapter;
mod color;
mod connectors;
mod copy;
mod cursor_move;
mod cursor_thread;
mod early;
mod flip_watch;
mod gpu;
mod gpu_gate;
mod gpu_info;
mod draw;
mod heads;
mod orientation;
mod probing;
mod ready;
mod reset;
mod scanout;
mod slow_gpu;
mod takeover;
mod test_monitor;
mod usable;
mod which_gpu;

use crate::{
    frame::clock::{heed::Moment, pace::{self, Pace}, OutputFrame},
    outputs::edid::Identity,
    render::{self, Chrome},
    state::NovaState,
    Options,
};
use crate::frame::clock::Redraw;
use anyhow::{anyhow, Context};
use nova_core::OutputId;
use smithay::{
    backend::{
        allocator::{format::FormatSet, gbm::GbmAllocator},
        drm::{
            output::{DrmOutput, DrmOutputManager},
            DrmDeviceFd, DrmDeviceNotifier, DrmEvent, DrmEventMetadata, DrmEventTime, DrmNode, NodeType,
        },
        egl::EGLDisplay,
        input::{Device, DeviceCapability, InputEvent},
        libinput::{LibinputInputBackend, LibinputSessionInterface},
        renderer::{gles::GlesRenderer, ImportDma},
        session::{libseat::LibSeatSession, Event as SessionEvent, Session},
        udev::{all_gpus, primary_gpu, UdevBackend, UdevEvent},
    },
    desktop::utils::OutputPresentationFeedback,
    output::Output,
    reexports::{
        calloop::{
            timer::{TimeoutAction, Timer},
            EventLoop, LoopHandle, RegistrationToken,
        },
        drm::control::{connector::{self, Interface}, crtc, Device as _, Mode},
        input::Libinput,
        wayland_server::backend::GlobalId,
    },
    utils::{Logical, Point},
};
use std::{
    cell::RefCell,
    rc::Rc,
    time::Instant,
};

type Allocator = GbmAllocator<DrmDeviceFd>;
type Exporter = copy::Exporter;
/// A queued frame carries the presentation feedback of what it shows.
type Feedback = Option<OutputPresentationFeedback>;
type Manager = DrmOutputManager<Allocator, Exporter, Feedback, DrmDeviceFd>;
type Surface = DrmOutput<Allocator, Exporter, Feedback, DrmDeviceFd>;

/// How far around a monitor the pointer is still drawn on it: an arrow
/// at the edge of one reaches onto its neighbour.
const CURSOR_REACH: f64 = 64.0;

/// One lit monitor: a connector and the CRTC that drives it.
struct Head {
    id: OutputId,
    /// The device it is plugged into.
    gpu: DrmNode,
    /// Its device only shows the renderer's frames: no window on its planes.
    shows_only: bool,
    /// Its device's own buffers, filled by the CPU when they are on ([`copy`]).
    shadows: Option<Rc<copy::Shadows>>,
    output: Output,
    global: GlobalId,
    connector: connector::Handle,
    crtc: crtc::Handle,
    mode: Mode,
    /// Every mode the monitor offers, as the last probe found them.
    modes: Vec<Mode>,
    /// Who the monitor is (EDID): its settings follow it.
    identity: Identity,
    /// Which way its panel is mounted, as the kernel says ([`orientation`]).
    panel: Option<smithay::utils::Transform>,
    /// The monitor can vary its refresh (FreeSync, Adaptive-Sync).
    vrr_capable: bool,
    /// …and turn it on and off without a modeset (a blank screen): only
    /// then it follows fullscreen windows ([`heads::follow_vrr`]). Tried
    /// on every capable monitor; false once the kernel asked a modeset.
    vrr_switchable: bool,
    /// When it runs variable refresh, as its settings say.
    vrr_policy: crate::outputs::vrr::VrrPolicy,
    surface: Surface,
    chrome: Chrome,
    scale: f64,
    /// The last frame's scene, without the cursor and the overlay, kept for
    /// frames in which only the pointer moves, the wallpaper changes or
    /// windows draw new buffers ([`render::Kept`]).
    last: Option<render::Kept>,
    /// What it must draw, whether a frame waits for its vblank, its pace.
    frame: OutputFrame,
    /// The queued frame was drawn while the session is locked: its vblank
    /// tells a waiting locker this monitor shows `locked`.
    pending_locked: bool,
    /// When its frames are drawn: late, by what they took ([`pace`]).
    pace: Pace,
    /// The first client commit the queued frame carries (`NOVA_PROFILE`).
    pending_commit: Option<Instant>,
    /// The last frame put the pointer on the cursor plane.
    cursor_on_plane: bool,
    /// Where Smithay last placed the cursor plane (desktop px): frames draw
    /// the pointer there while the plane is moved outside them, and whether
    /// the queued frame's commit carries the plane ([`cursor_move`]).
    cursor_placed: Option<Point<f64, Logical>>,
    cursor_in_flight: bool,
    /// When its last frame came on screen (`NOVA_PROFILE`: the gaps between
    /// vblanks of frames that follow each other).
    shown_at: Option<Instant>,
    /// What its windows learn of the formats its planes take ([`scanout`]).
    scanout: Option<scanout::Scanout>,
    /// Where the pointer reached and what was on planes in its last frame:
    /// the window under the pointer stays off them ([`scanout::PointerOverPlanes`]).
    pointer_planes: scanout::PointerOverPlanes,
    /// A virtual GPU's flips wait for its fences ([`gpu_gate`]).
    gpu_gate: gpu_gate::GpuGate,
    /// When the flip it waits for was queued ([`flip_watch`]).
    flip_at: Option<Instant>,
    /// Read-backs of a test monitor that wait for the queued frame to
    /// land ([`test_monitor::read_back`]).
    read_backs: Vec<crate::backend::ReadBack>,
    /// Its drawn frame waits for its GPU work or copy ([`ready::job`]).
    parked: Option<draw::Parked>,
    /// The worker that does that, started with its first job.
    ready: ready::job::Worker,
    /// The timer that tells of a frame waiting long on its GPU is armed.
    wait_watched: bool,
}

impl Head {
    /// A frame is on its way: queued for its vblank, or parked for its GPU.
    fn busy(&self) -> bool {
        self.frame.pending || self.parked.is_some()
    }
}

struct Udev {
    renderer: GlesRenderer,
    /// The seat, through which every device is opened.
    session: LibSeatSession,
    /// What a device that only shows takes of the renderer's ([`gpu::Gpu::showing`]).
    share: gpu::Share,
    /// The devices monitors are plugged into; the first is the renderer's.
    gpus: Vec<gpu::Gpu>,
    /// The lit monitors of every device; the first is the primary one (the dock's).
    heads: Vec<Head>,
    /// `--scale` for monitors the settings leave alone; 0: automatic.
    cli_scale: f64,
    /// Our session owns the TTY (false while switched to another VT).
    active: bool,
    /// The renderer's display and render nodes and the formats clients
    /// render in: each monitor's scan-out feedback is made of them ([`scanout`]).
    nodes: (DrmNode, DrmNode),
    client_formats: FormatSet,
    /// A check's own KMS device (`--drm`), not the seat's monitors.
    test: bool,
    /// The timer of [`flip_watch`] is armed.
    flip_watched: bool,
    /// Which GPUs may come later: any of the seat's (`None`), or a test
    /// monitor's own devices that only show (`--drm`).
    hotplug: Option<Vec<std::path::PathBuf>>,
    /// Where the monitors' workers answer, made with their first job ([`ready::job`]).
    ready_done: Option<smithay::reexports::calloop::channel::Sender<ready::job::Done>>,
    /// Whether the renderer's context was lost to a GPU reset ([`reset`]).
    reset: super::gpu_reset::Watch,
}

impl Udev {
    fn gpu(&self, node: DrmNode) -> Option<&gpu::Gpu> {
        self.gpus.iter().find(|g| g.node == node)
    }

    fn gpu_mut(&mut self, node: DrmNode) -> Option<&mut gpu::Gpu> {
        self.gpus.iter_mut().find(|g| g.node == node)
    }

    /// The monitor `crtc` of device `node` drives: CRTC handles of two
    /// devices may be the same number.
    fn head_mut(&mut self, node: DrmNode, crtc: crtc::Handle) -> Option<&mut Head> {
        self.heads.iter_mut().find(|h| h.gpu == node && h.crtc == crtc)
    }
}

pub fn init(event_loop: &mut EventLoop<'static, NovaState>, state: &mut NovaState, opts: &Options) -> anyhow::Result<()> {
    let test = !opts.drm.is_empty();
    if test {
        test_monitor::seat_allowed(std::env::var("LIBSEAT_BACKEND").ok().as_deref())?;
    }
    let (mut session, notifier) = LibSeatSession::new().map_err(|e| anyhow!("cannot open a seat session (run from a TTY login): {e}"))?;
    let seat = session.seat();
    let (path, showing) = match opts.drm.split_first() {
        Some((device, rest)) => (device.clone(), rest.to_vec()),
        None => {
            let all = which_gpu::seat_gpus(all_gpus(&seat).unwrap_or_default(), which_gpu::is_test_display);
            let path = which_gpu::choose(primary_gpu(&seat)?, all.clone(), which_gpu::monitors).context("no GPU on this seat")?;
            let showing = which_gpu::showing(&all, &path, which_gpu::connectors);
            (path, showing)
        }
    };
    let node = DrmNode::from_path(&path)?;
    // Whether this GPU is a virtual machine's: glass, pacing and the flips'
    // wait for the host follow it ([`nova_render::gpu`], [`gpu_gate`]).
    let driver = gpu::driver_of(node.dev_id());
    nova_render::gpu::decide_device(driver.as_deref());
    tracing::info!(gpu = %path.display(), %seat, "opening GPU");

    // A test monitor starts from nothing: no keep-mode, no seat holder.
    let takeover: Box<dyn takeover::Takeover> = if test { Box::new(takeover::Modeset) } else { takeover::chosen() };
    if !takeover.reset_on_open() {
        let holder = std::env::var("NOVA_HOLD_SEAT").is_ok_and(|v| v == "1");
        tracing::info!(seat = if holder { "nova-hold" } else { "logind" }, "keep-mode: a monitor already in its mode is taken without a modeset");
    }
    let (opened, drm_events) = gpu::open(&mut session, &path, takeover)?;
    let fd = opened.fd.clone();
    if test {
        test_monitor::opened(&fd);
    }
    let gbm = opened.gbm.clone();
    // Safety: the GBM device lives as long as the display that wraps it.
    let egl = unsafe { EGLDisplay::new(gbm.clone()) }?;
    // A context that hears of GPU resets, made anew after one ([`reset`]).
    let (mut renderer, probe) = super::gpu_reset::renderer(&egl)?;
    // A check's test monitor may stage a reset (`scripts/check-gpu-reset --kms`).
    let probe = if test { super::gpu_reset::Staged::from_env(probe) } else { probe };
    let gl_renderer = gpu_info::report(driver.as_deref(), &mut renderer);
    if let Some(name) = &gl_renderer {
        state.frame.quality_mut().drawing_with(name);
    }
    let render_formats = renderer.egl_context().dmabuf_render_formats().clone();
    let client_formats = renderer.dmabuf_formats();
    let render_node = node.node_with_type(NodeType::Render).and_then(Result::ok).unwrap_or(node);
    state.capture.set_dmabuf(Some(render_node.dev_id()), render_formats.clone());

    // Client buffers are marked with `render_node` once imported (below):
    // the exporter puts on a plane only buffers of that node. A display
    // without a render node of its own (vkms, a test monitor) is its own.
    let share = gpu::Share { gbm: gbm.clone(), formats: render_formats.clone() };
    let primary = gpu::Gpu::new(opened, gpu::allocator(&gbm), Some(render_node), render_formats);
    // What the session before ours left on (gamescope's HDR), before the first frame.
    if let Err(err) = color::reset(&fd) {
        tracing::warn!(%err, "cannot reset the colour state");
    }

    state.input.set_show_cursor(true);
    state.session.set_libseat(session.clone());
    // The game mode switches this seat's consoles; a test monitor has none.
    if !test {
        state.game_init(std::sync::Arc::new(crate::session::game::Unit::for_user(&std::env::var("USER").unwrap_or_default())));
        // Once a session on a monitor: is the card's driver as NovaOS needs it (#1630)?
        let drawn = driver.as_deref().zip(gl_renderer.as_deref());
        crate::system::gpu_check::start(state, true, drawn);
    }
    let udev = Rc::new(RefCell::new(Udev { renderer, session: session.clone(), share, gpus: vec![primary], heads: Vec::new(), cli_scale: opts.scale, active: true, nodes: (node, render_node), client_formats: client_formats.clone(), test, flip_watched: false, hotplug: test.then(|| showing.clone()), ready_done: None, reset: super::gpu_reset::Watch::new(probe) }));
    // The monitors connected now: probed here, before the first frame.
    match connectors::probe(&fd) {
        Ok(found) => {
            heads::adopt(&udev, state, node, &found);
            heads::scan(&udev, state, node, found);
        }
        Err(err) => tracing::warn!(%err, "cannot read the monitors"),
    }
    let source = listen(&event_loop.handle(), &udev, node, drm_events)?;
    udev.borrow_mut().gpus[0].source = Some(source);
    // The other GPUs' monitors show the frames drawn here.
    for path in &showing {
        if let Err(err) = add_showing(&udev, state, path) {
            tracing::warn!(gpu = %path.display(), "cannot show frames on this GPU's monitors: {err:#}");
        }
    }
    state.backend = Some(Rc::new(adapter::Adapter(udev.clone())));
    state.refresh_monitors();
    if udev.borrow().heads.is_empty() {
        tracing::warn!("no monitor connected yet: waiting for one");
    }

    // GPU clients hand over their buffers; each one is test-imported first.
    // One that imports was made on this GPU's render node, and says so:
    // the framebuffer exporter puts on a plane only a buffer of its own
    // node (`GbmFramebufferExporter::can_add_framebuffer`), and Smithay
    // sets the node only through the multi-GPU renderer. Without it no
    // window ever went on a plane, and the frames said no reason why
    // ([`scanout`], live 2026-10-30).
    let data = udev.clone();
    // Explicit sync on the same GPU (handlers/syncobj.rs).
    state.init_syncobj(&fd, driver.as_deref());
    state.init_dmabuf(Some(node), client_formats, move |dmabuf| {
        let imported = data.borrow_mut().renderer.import_dmabuf(dmabuf, None).is_ok();
        if imported {
            dmabuf.set_node(render_node);
        }
        imported
    });

    // Frames are drawn after every dispatch ([`adapter::Adapter`]): the next
    // vblank, an input event, a client commit or a worker's answer reaches
    // the screen right away.

    // Hotplug: a monitor plugged in or out, or its modes changed.
    let data = udev.clone();
    event_loop
        .handle()
        .insert_source(UdevBackend::new(&seat)?, move |event, _, state| match event {
            UdevEvent::Changed { device_id } => {
                let Some(node) = data.borrow().gpus.iter().map(|g| g.node).find(|n| n.dev_id() == device_id) else { return };
                if data.borrow().active {
                    heads::probe_later(&data, state, node);
                } else if let Some(gpu) = data.borrow_mut().gpu_mut(node) {
                    gpu.rescan = true;
                }
            }
            UdevEvent::Added { device_id, path } => gpu_added(&data, state, device_id, &path),
            UdevEvent::Removed { device_id } => gpu_removed(&data, state, device_id),
        })
        .map_err(|e| anyhow!("udev source: {}", e.error))?;

    // Input: a test monitor's comes from the control socket, never from
    // the machine's devices (`virtual_input`).
    let mut libinput = if test { None } else { Some(input(event_loop, &session, &seat)?) };

    // VT switching: release and re-acquire the GPU and input devices.
    let data = udev.clone();
    event_loop
        .handle()
        .insert_source(notifier, move |event, _, state| match event {
            SessionEvent::PauseSession => {
                tracing::info!("session paused");
                state.session.set_active(false);
                // The game's console may be next: it wakes.
                state.game_novaos_shown(false);
                if let Some(libinput) = libinput.as_mut() {
                    libinput.suspend();
                }
                let mut d = data.borrow_mut();
                for gpu in &mut d.gpus {
                    gpu.manager.pause();
                }
                d.active = false;
            }
            SessionEvent::ActivateSession => {
                tracing::info!("session resumed");
                state.session.set_active(true);
                if let Err(err) = libinput.as_mut().map_or(Ok(()), |l| l.resume()) {
                    tracing::error!(?err, "libinput resume");
                }
                resumed(&data, state);
            }
        })
        .map_err(|e| anyhow!("session source: {}", e.error))?;

    // Wake the loop once so that the first frame is drawn.
    event_loop
        .handle()
        .insert_source(Timer::immediate(), |_, _, _| TimeoutAction::Drop)
        .map_err(|e| anyhow!("timer source: {}", e.error))?;
    Ok(())
}

/// Open the GPU at `path` to show the renderer's frames on its monitors,
/// and light the monitors connected now.
fn add_showing(data: &Rc<RefCell<Udev>>, state: &mut NovaState, path: &std::path::Path) -> anyhow::Result<()> {
    let test = data.borrow().test;
    let takeover: Box<dyn takeover::Takeover> = if test { Box::new(takeover::Modeset) } else { takeover::chosen() };
    let mut session = data.borrow().session.clone();
    let (opened, events) = gpu::open(&mut session, path, takeover)?;
    let (node, fd) = (opened.node, opened.fd.clone());
    // A GPU without outputs (a laptop's dGPU that only renders) is let go:
    // held open, it would never sleep.
    let output = |c: connector::Handle| fd.get_connector(c, false).is_ok_and(|i| i.interface() != Interface::Writeback);
    let outputs = fd.resource_handles().map(|r| r.connectors().iter().filter(|&&c| output(c)).count());
    if outputs.as_ref().is_ok_and(|n| *n == 0) {
        tracing::info!(gpu = %path.display(), "a GPU without outputs: left alone");
        return Ok(());
    }
    if test {
        test_monitor::opened(&fd);
    }
    let driver = gpu::driver_of(node.dev_id());
    tracing::info!(gpu = %path.display(), driver = driver.as_deref().unwrap_or("?"), "opening a GPU that shows the frames");
    if let Err(err) = color::reset(&fd) {
        tracing::warn!(%err, gpu = %node, "cannot reset the colour state");
    }
    let mut shows = gpu::Gpu::showing(opened, &data.borrow().share);
    shows.source = Some(listen(&state.loop_handle, data, node, events)?);
    data.borrow_mut().gpus.push(shows);
    match connectors::probe(&fd) {
        Ok(found) => {
            heads::adopt(data, state, node, &found);
            heads::scan(data, state, node, found);
        }
        Err(err) => tracing::warn!(%err, gpu = %node, "cannot read the monitors"),
    }
    Ok(())
}

/// Vblanks of device `node`: a monitor's queued frame is on screen, and
/// the next may be drawn.
fn listen(handle: &LoopHandle<'static, NovaState>, udev: &Rc<RefCell<Udev>>, node: DrmNode, events: DrmDeviceNotifier) -> anyhow::Result<RegistrationToken> {
    let data = udev.clone();
    let token = handle
        .insert_source(events, move |event, meta, state| match event {
            DrmEvent::VBlank(crtc) => {
                // A virtual GPU's flip may come before the GPU drew the frame:
                // it is held until the fence signals ([`gpu_gate`]).
                let take = data.borrow_mut().head_mut(node, crtc).is_none_or(|h| h.gpu_gate.flipped());
                if take {
                    vblank(&data, state, node, crtc, meta.as_ref());
                }
            }
            DrmEvent::Error(err) => tracing::error!(?err, gpu = %node, "DRM error"),
        })
        .map_err(|e| anyhow!("drm source: {}", e.error))?;
    Ok(token)
}

/// A GPU came (an eGPU plugged in, a driver loaded late): its monitors
/// show the frames drawn on the renderer's, as at start. A test monitor's
/// backend takes back only the devices of its own `--drm`, never the
/// machine's.
fn gpu_added(data: &Rc<RefCell<Udev>>, state: &mut NovaState, device_id: libc::dev_t, path: &std::path::Path) {
    let (known, allowed) = {
        let d = data.borrow();
        (d.gpus.iter().any(|g| g.node.dev_id() == device_id), d.hotplug.as_ref().is_none_or(|own| own.iter().any(|p| p == path)))
    };
    // Its connectors are not asked of sysfs here: the card's uevent comes
    // before the kernel registers them there ([`add_showing`] asks the device).
    // A test display is opened by name only (`--drm`): the session takes none in.
    if known || !allowed || (data.borrow().hotplug.is_none() && which_gpu::is_test_display(path)) {
        return;
    }
    tracing::info!(gpu = %path.display(), "a GPU came");
    if let Err(err) = add_showing(data, state, path) {
        tracing::warn!(gpu = %path.display(), "cannot show frames on this GPU's monitors: {err:#}");
    }
    state.refresh_monitors();
    state.frame.redraw(Redraw::Outputs);
}

/// A GPU went away (an eGPU unplugged, its driver unloaded): its monitors
/// go as unplugged ones do, and their windows move to the monitors left.
/// The renderer's own leaves nothing to draw with: that is said, and the
/// session needs a restart on the GPUs left.
fn gpu_removed(data: &Rc<RefCell<Udev>>, state: &mut NovaState, device_id: libc::dev_t) {
    let Some(node) = data.borrow().gpus.iter().map(|g| g.node).find(|n| n.dev_id() == device_id) else { return };
    if node == data.borrow().gpus[0].node {
        let left = data.borrow().gpus.len() - 1;
        tracing::error!(gpu = %node, gpus_left = left, "the GPU that draws went away: nothing is drawn until NovaOS starts again on the GPUs left");
        return;
    }
    let lit = data.borrow().heads.iter().filter(|h| h.gpu == node).count();
    tracing::info!(gpu = %node, monitors = lit, "a GPU that shows went away: its monitors go as unplugged");
    heads::scan(data, state, node, Vec::new());
    let gone = {
        let mut d = data.borrow_mut();
        let i = d.gpus.iter().position(|g| g.node == node);
        i.map(|i| d.gpus.remove(i))
    };
    if let Some(source) = gone.as_ref().and_then(|g| g.source) {
        state.loop_handle.remove(source);
    }
    // Dropped here, its device closed — paused first: the state it found
    // cannot be put back on a device that is gone.
    if let Some(mut gpu) = gone {
        gpu.manager.pause();
    }
    state.refresh_monitors();
    state.frame.redraw(Redraw::Outputs);
}

/// The seat's input devices through libinput, read on the loop.
fn input(event_loop: &mut EventLoop<'static, NovaState>, session: &LibSeatSession, seat: &str) -> anyhow::Result<Libinput> {
    let mut libinput = Libinput::new_with_udev::<LibinputSessionInterface<LibSeatSession>>(session.clone().into());
    libinput.udev_assign_seat(seat).map_err(|()| anyhow!("libinput cannot use seat {seat}"))?;
    event_loop
        .handle()
        .insert_source(LibinputInputBackend::new(libinput.clone()), move |event, _, state| {
            // Mice and trackpads take Settings → Мышь и трекпад as they come.
            match &event {
                InputEvent::DeviceAdded { device } if Device::has_capability(device, DeviceCapability::Pointer) => {
                    let prefs = state.settings.pointer();
                    state.input.pointer_devices_mut().added(Box::new(device.clone()), &prefs);
                }
                InputEvent::DeviceRemoved { device } => state.input.pointer_devices_mut().removed(device),
                _ => {}
            }
            // `NOVA_PROFILE`: from the kernel's stamp, the event's way to
            // the clients and, for a motion, the cursor's to the screen.
            let Some(stats) = state.frame.profile_mut() else { return state.process_input_event(event) };
            let now = Instant::now();
            let stamp = crate::input::clock::stamp_of(&event, now, pace::monotonic_now());
            if let Some(at) = stamp {
                stats.input_mut().read(at, now);
            }
            let motion = matches!(event, InputEvent::PointerMotion { .. } | InputEvent::PointerMotionAbsolute { .. });
            state.process_input_event(event);
            if let (true, true, Some(at)) = (motion, state.frame.cursor_moved(), stamp) {
                state.frame.pointer_input(at);
            }
        })
        .map_err(|e| anyhow!("libinput source: {}", e.error))?;
    Ok(libinput)
}

/// Vblank of one monitor: its queued frame is on screen; the next may be
/// drawn. `meta`: the kernel's event (none for a flip held for a virtual
/// GPU's fence: shown when the GPU finished, [`gpu_gate`]).
fn vblank(data: &Rc<RefCell<Udev>>, state: &mut NovaState, node: DrmNode, crtc: crtc::Handle, meta: Option<&DrmEventMetadata>) {
    // The kernel's stamp of the flip, not the time the event
    // was read: the phase of the next vblanks follows the
    // monitor, however late the loop got to it.
    let now = Instant::now();
    let mono_now = pace::monotonic_now();
    let stamp = meta.and_then(|m| match m.time {
        DrmEventTime::Monotonic(t) => pace::trusted_stamp(t, mono_now),
        DrmEventTime::Realtime(_) => None,
    });
    let shown = stamp.map_or(now, |t| pace::instant_of(t, now, mono_now));
    let mut guard = data.borrow_mut();
    let d = &mut *guard;
    let Some(i) = d.heads.iter().position(|h| h.gpu == node && h.crtc == crtc) else { return };
    let head = &mut d.heads[i];
    head.frame.last_vblank = Some(shown);
    // The primary's, for what knows no monitor's pace (each wakes on its own, [`shown::next_vblank`]).
    if i == 0 {
        state.frame.set_last_vblank(Some(shown));
    }
    let variable = draw::variable(head);
    let landing = head.pace.presented(shown, head.frame.interval, variable);
    if let Some(l) = landing.filter(|l| l.late > 0) {
        tracing::debug!(output = %head.output.name(), late = l.late, slack_ms = ?l.slack_ms, variable, margin = %head.pace.margin, "a frame missed its vblank");
    }
    // The look steps down where frames keep missing ([`crate::frame::quality`]).
    state.frame_landed(landing, variable);
    let pointer = head.frame.take_shown_pointer();
    if let Some(stats) = state.frame.profile_mut() {
        stats.pace_mut().presented(shown, landing, head.pending_commit.take());
        if let Some(m) = pointer {
            stats.input_mut().shown(m.first, m.last, shown);
        }
        // Up to three periods: frames that follow each other, not a pause.
        let gap = head.shown_at.map(|at| shown.saturating_duration_since(at)).filter(|&g| g <= head.frame.interval * 3);
        if let (0, Some(gap)) = (i, gap) {
            stats.pace_mut().vblank_gap(gap);
        }
    }
    head.shown_at = Some(shown);
    match head.surface.frame_submitted() {
        Ok(Some(Some(feedback))) => state.protocols.present_vblank(feedback, meta, head.frame.interval, variable),
        Ok(_) => {}
        Err(err) => tracing::warn!(?err, output = %head.output.name(), "frame submit"),
    }
    head.frame.pending = false;
    head.flip_at = None;
    let read_backs = std::mem::take(&mut head.read_backs);
    // The commit is done: the plane may move outside the frames again.
    cursor_move::landed(head);
    let locked = std::mem::take(&mut head.pending_locked).then_some(head.id);
    // The frame is on screen: its clients hear now, and what they
    // draw makes the late draw of this period (KWin and Mutter
    // send them after presentation too).
    let output = head.output.clone();
    let time = draw::client_time(head, state.start, now);
    draw::publish(&guard, state);
    let Some(fd) = guard.gpu(node).map(|g| g.fd.clone()) else { return };
    drop(guard);
    // Before the next frame is queued: the writeback's commit
    // would find the CRTC busy.
    for done in read_backs {
        done(state, test_monitor::read_back(&fd, crtc));
    }
    if let Some(id) = locked {
        state.lock_frame_shown(id);
    }
    // Early callbacks: the vblank only settles; fast surfaces
    // hear before the late draw ([`early`], FRAME-PACING 5i, 6e).
    let heard = state.send_frames_at(&output, time, Moment::Settle);
    // Out to the clients now, not at the end of this pass: a late
    // draw in the same pass would otherwise go before they hear.
    let _ = state.dh.flush_clients();
    if let Some(head) = data.borrow_mut().head_mut(node, crtc) {
        head.pace.called(Instant::now());
    }
    if let Some(stats) = state.frame.profile_mut() {
        stats.pace_mut().heard(heard);
    }
    early::arm(data, state, node, crtc, Instant::now());
}

/// Watch the flips queued now, unless they are watched already: one that
/// never comes back is given up, and its monitor draws again ([`flip_watch`]).
fn watch_flips(data: &Rc<RefCell<Udev>>, state: &mut NovaState) {
    let at = {
        let mut d = data.borrow_mut();
        if d.flip_watched {
            return;
        }
        let Some(first) = d.heads.iter().filter_map(|h| h.flip_at).min() else { return };
        d.flip_watched = true;
        first + flip_watch::FLIP_WAIT
    };
    let watched = data.clone();
    let armed = state.loop_handle.insert_source(Timer::from_deadline(at), move |_, _, state| {
        let now = Instant::now();
        let mut gave_up = false;
        {
            let mut d = watched.borrow_mut();
            d.flip_watched = false;
            let active = d.active;
            for head in d.heads.iter_mut().filter(|_| active) {
                if let Some(waited) = flip_watch::overdue(head.flip_at, now) {
                    let (output, waited_ms) = (head.output.name(), waited.as_millis() as u64);
                    tracing::warn!(%output, waited_ms, "a page flip never came back (sleep, a GPU reset or the driver lost it): the monitor draws again");
                    flip_watch::give_up(head);
                    gave_up = true;
                }
            }
        }
        if gave_up {
            state.frame.redraw(Redraw::Outputs);
        }
        // Flips queued since are watched in their turn.
        watch_flips(&watched, state);
        TimeoutAction::Drop
    });
    if let Err(err) = armed {
        tracing::warn!(error = %err.error, "cannot watch for lost page flips");
        data.borrow_mut().flip_watched = false;
    }
}

/// Our session has the GPU again: the monitors as they are now, from a
/// fresh frame.
fn resumed(data: &Rc<RefCell<Udev>>, state: &mut NovaState) {
    let rescan: Vec<DrmNode> = {
        let mut d = data.borrow_mut();
        d.active = true;
        for gpu in &mut d.gpus {
            if let Err(err) = gpu.manager.activate(false) {
                tracing::error!(?err, gpu = %gpu.node, "DRM activate");
            }
            // gamescope (the game mode) may have left HDR and colour tables on.
            if let Err(err) = color::reset(&gpu.fd) {
                tracing::warn!(%err, gpu = %gpu.node, "cannot reset the colour state");
            }
            gpu.cursor.resume();
        }
        for head in &mut d.heads {
            // A flip queued before the pause whose event never came is still
            // awaited by Smithay: the next frame would only be put behind it
            // and never sent, and the monitor would stand still for good
            // (#994). It counts as shown; a flip that did come left nothing.
            flip_watch::give_up(head);
        }
        d.gpus.iter_mut().filter_map(|g| std::mem::take(&mut g.rescan).then_some(g.node)).collect()
    };
    for node in rescan {
        heads::probe_later(data, state, node);
    }
    // Leaving Steam may have ended the game session meanwhile;
    // one that runs sleeps from here on.
    state.game_novaos_shown(true);
    state.frame.redraw(Redraw::Outputs);
}
