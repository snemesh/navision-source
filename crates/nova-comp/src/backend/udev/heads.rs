// SPDX-License-Identifier: FSL-1.1-ALv2
// Copyright (c) 2026 Sergey Nemesh <snemesh@gmail.com>
//! The monitors of every device: a probe of a device's connectors in a
//! worker ([`super::connectors`]), lighting a new monitor on a free CRTC
//! of its device, letting go of an unplugged one, bringing each to its
//! settings — mode, scale, variable refresh — and laying them all out
//! side by side.

use crate::frame::clock::Redraw;
use super::{connectors::{self, Probed}, probing::Once, scanout, Head, Udev};
use crate::{
    frame::clock::{margin, pace::Pace, OutputFrame},
    outputs::{
        control::{Monitor, Vrr},
        density,
        edid::Identity,
        link,
        modes::{self, Offered},
        settings_for, turn, OutputSettings,
    },
    render::{Chrome, NovaElement},
    state::NovaState,
};
use anyhow::anyhow;
use nova_core::Rect;
use smithay::{
    backend::{
        allocator::format::FormatSet,
        drm::{output::DrmOutputRenderElements, DrmNode, VrrSupport},
    },
    output::{Mode as WlMode, Output, PhysicalProperties, Scale, Subpixel},
    reexports::{
        calloop::channel,
        drm::control::{connector, crtc, Device as _, Mode, ModeTypeFlags},
    },
    utils::Transform,
};
use std::{cell::RefCell, rc::Rc, time::Duration};

/// Probe in a worker and scan with what it found. A hotplug while a probe
/// runs probes once more after it, so the last state is the one seen.
pub(super) fn probe_later(data: &Rc<RefCell<Udev>>, state: &mut NovaState, node: DrmNode) {
    let fd = {
        let mut d = data.borrow_mut();
        let Some(gpu) = d.gpu_mut(node) else { return };
        if !gpu.probing.begin() {
            return;
        }
        gpu.fd.clone()
    };
    let (sender, found) = channel::channel();
    let back = data.clone();
    let mut ended = Once::default();
    let source = state.loop_handle.insert_source(found, move |event, _, state| {
        // Its answer, or its channel closed without one: the worker died,
        // and the probe is over all the same ([`super::probing`]).
        if !ended.first() {
            return;
        }
        let again = back.borrow_mut().gpu_mut(node).is_some_and(|g| g.probing.end());
        match event {
            channel::Event::Msg(Ok(found)) if back.borrow().active => {
                scan(&back, state, node, found);
                state.refresh_monitors();
            }
            channel::Event::Msg(Ok(_)) => {
                if let Some(gpu) = back.borrow_mut().gpu_mut(node) {
                    gpu.rescan = true;
                }
            }
            channel::Event::Msg(Err(err)) => tracing::warn!(%err, "cannot read the monitors"),
            channel::Event::Closed => tracing::warn!("the monitors' probe ended without an answer"),
        }
        if again {
            probe_later(&back, state, node);
        }
    });
    if let Err(err) = source {
        tracing::warn!(error = %err.error, "cannot wait for the monitors' probe");
        if let Some(gpu) = data.borrow_mut().gpu_mut(node) {
            gpu.probing.end();
        }
        return;
    }
    let spawned = nova_panic::spawn("nova-probe", move || {
        let _ = sender.send(connectors::probe(&fd));
    });
    if let Err(err) = spawned {
        // The sender went with the closure: the channel closes, and the
        // probe ends there.
        tracing::warn!(%err, "cannot start the monitors' probe");
    }
}

fn offered(modes: &[Mode]) -> Vec<Offered> {
    modes
        .iter()
        .map(|m| Offered { size: m.size(), refresh_mhz: WlMode::from(*m).refresh.max(0) as u32, preferred: m.mode_type().contains(ModeTypeFlags::PREFERRED), clock_khz: m.clock() })
        .collect()
}

/// What the settings say for a monitor on `name` with `identity`.
fn wanted<'a>(state: &'a NovaState, identity: &Identity, name: &str) -> Option<&'a OutputSettings> {
    settings_for(state.settings.outputs(), &identity.key(), name)
}

/// The modes to try for a monitor, the one to run first.
fn mode_order(modes: &[Mode], config: Option<&OutputSettings>, name: &str) -> Vec<Mode> {
    let wish = config.and_then(|c| c.mode.as_deref()).and_then(|m| match modes::parse_mode(m) {
        Ok(wish) => Some(wish),
        Err(err) => {
            tracing::warn!(output = %name, %err, "ignoring the mode in the settings");
            None
        }
    });
    modes::candidates(&offered(modes), wish.as_ref()).into_iter().map(|i| modes[i]).collect()
}

fn scale_of(config: Option<&OutputSettings>, cli_scale: f64, mode: Mode, identity: &Identity) -> f64 {
    config.and_then(|c| c.scale).filter(|s| *s > 0.0).unwrap_or(if cli_scale > 0.0 { cli_scale } else { density::auto_scale(mode.size(), identity.size_cm) })
}

/// The screen `mode` at `scale` makes, its picture turned by `turn`.
fn logical_size(mode: Mode, scale: f64, turn: Transform) -> (f32, f32) {
    let (w, h) = mode.size();
    turn::logical_size(turn, (w as i32, h as i32), scale)
}

/// The turn monitor `name` runs with: its setting, else its panel's ([`turn::chosen`]).
fn turn_of(config: Option<&OutputSettings>, panel: Option<Transform>, name: &str) -> Transform {
    turn::chosen(config.and_then(|c| c.transform.as_deref()), panel, name)
}

/// The name of a monitor of device `node` on `info`: the kernel's, told
/// apart from the lit monitors of the other devices ([`connectors::name_of`]).
fn name_on(d: &Udev, node: DrmNode, info: &connector::Info) -> String {
    let taken: Vec<String> = d.heads.iter().filter(|h| h.gpu != node).map(|h| h.output.name()).collect();
    connectors::name_of(info, &format!("card{}", node.minor()), &taken)
}

/// Bring the lit monitors of device `node` up to the probed ones: let go
/// of the unplugged (and of one whose connector now has another monitor on
/// it), bring the rest to their settings, light the new ones, lay them all out.
pub(super) fn scan(data: &Rc<RefCell<Udev>>, state: &mut NovaState, node: DrmNode, found: Vec<Probed>) {
    let mut guard = data.borrow_mut();
    let d = &mut *guard;
    let mut removed = false;
    let gone = |h: &Head| h.gpu == node && !found.iter().any(|p| p.info.handle() == h.connector && same_monitor(&p.identity, &h.identity));
    while let Some(i) = d.heads.iter().position(gone) {
        let head = d.heads.remove(i);
        tracing::info!(output = %head.output.name(), monitor = %head.identity.label(), "monitor unplugged");
        state.remove_output(&head.output);
        super::super::withdraw_global(state, head.global.clone());
        // Dropping its DrmOutput turns its CRTC off.
        drop(head);
        removed = true;
    }
    let Some(gpu) = d.gpus.iter_mut().find(|g| g.node == node) else { return };
    if removed {
        if let Err(err) = gpu.manager.try_to_restore_modifiers::<_, NovaElement>(&mut d.renderer, &DrmOutputRenderElements::default()) {
            tracing::debug!(?err, "cannot restore explicit modifiers");
        }
    }
    // Still there: its modes may have changed (the kernel re-read them).
    for p in &found {
        if let Some(i) = d.heads.iter().position(|h| h.gpu == node && h.connector == p.info.handle()) {
            d.heads[i].modes = p.modes.clone();
            if let Err(err) = configure(d, state, i) {
                tracing::warn!(output = %d.heads[i].output.name(), %err, "cannot bring the monitor to its settings");
            }
        }
    }
    let new: Vec<&Probed> = found.iter().filter(|p| !d.heads.iter().any(|h| h.gpu == node && h.connector == p.info.handle())).collect();
    // Kept as they are ([`adopt`]): only the first scan lights them so.
    let kept = d.gpu_mut(node).map(|g| std::mem::take(&mut g.kept)).unwrap_or_default();
    for p in new {
        let name = name_on(d, node, &p.info);
        let keep = kept.iter().find(|k| k.0 == p.info.handle()).map(|k| k.1).filter(|c| !d.heads.iter().any(|h| h.gpu == node && h.crtc == *c));
        let Some(crtc) = keep.or_else(|| free_crtc(d, node, &p.info)) else {
            tracing::warn!(output = %name, "no CRTC left for this monitor");
            continue;
        };
        // Right of the others for now; the layout below puts it in place.
        let right = d.heads.iter().map(|h| state.wm.screen(h.id)).map(|s| s.x + s.w).fold(0.0, f32::max);
        let mut lit = light(d, state, node, p, crtc, name.clone(), (right, 0.0));
        if let (Err(err), Some(_)) = (&lit, keep) {
            // The kept CRTC would not take it: the usual way, with a modeset.
            tracing::warn!(output = %name, "keep-mode: cannot light the monitor as it is ({err:#}); lighting it anew");
            if let Some(crtc) = free_crtc(d, node, &p.info) {
                lit = light(d, state, node, p, crtc, name.clone(), (right, 0.0));
            }
        }
        if let Err(err) = &lit {
            if copy_instead(d, node, &name, err) {
                lit = light(d, state, node, p, crtc, name.clone(), (right, 0.0));
            }
        }
        match lit {
            Ok(head) => {
                if d.heads.is_empty() {
                    state.frame.set_interval(head.frame.interval);
                }
                d.heads.push(head);
            }
            Err(err) => tracing::error!(output = %name, "cannot light the monitor: {err:#}"),
        }
    }
    layout(d, state);
}

/// A monitor of device `node` could not be lit with the renderer's buffers
/// as they are: if the device only shows, its frames are copied by the CPU
/// from now on ([`super::copy`]). True when that is worth a second try.
fn copy_instead(d: &Udev, node: DrmNode, name: &str, err: &anyhow::Error) -> bool {
    let Some(gpu) = d.gpu(node).filter(|g| g.shows_only && !g.shadows.on()) else { return false };
    tracing::warn!(output = %name, gpu = %node, "the display does not take the renderer's buffers as they are ({err:#}): its frames are copied by the CPU");
    gpu.shadows.switch_on();
    true
}

/// Before the first scan of device `node`: which monitors keep the CRTC and
/// mode they run, by the mode their settings want first ([`super::takeover`]).
/// If the device's state cannot be read or set, it is all turned off, as
/// `DrmDevice::new` does by default, and every monitor gets a modeset.
pub(super) fn adopt(data: &RefCell<Udev>, state: &NovaState, node: DrmNode, found: &[Probed]) {
    let mut guard = data.borrow_mut();
    let d = &mut *guard;
    let wishes: Vec<_> = found
        .iter()
        .map(|p| {
            let name = name_on(d, node, &p.info);
            let config = wanted(state, &p.identity, &name);
            (p.info.handle(), mode_order(&p.modes, config, &name).first().copied())
        })
        .collect();
    let Some(gpu) = d.gpu_mut(node) else { return };
    match gpu.takeover.adopt(&gpu.fd, &wishes) {
        Ok(kept) => gpu.kept = kept,
        Err(err) => {
            tracing::warn!(%err, "keep-mode: cannot take the monitors as they are; resetting the GPU");
            if let Err(err) = gpu.manager.device_mut().reset_state() {
                tracing::warn!(?err, "cannot reset the GPU's state");
            }
        }
    }
}

/// Whether two probes saw the same monitor: the same maker, model and
/// serial. An EDID that could not be read this time says nothing.
fn same_monitor(a: &Identity, b: &Identity) -> bool {
    let (a, b) = (a.key(), b.key());
    a == b || a.is_empty() || b.is_empty()
}

/// Light a connector on `crtc` in the first mode of its settings' order
/// that the GPU takes, at `at` in the shared logical space.
fn light(d: &mut Udev, state: &mut NovaState, node: DrmNode, p: &Probed, crtc: crtc::Handle, name: String, at: (f32, f32)) -> anyhow::Result<Head> {
    let config = wanted(state, &p.identity, &name).cloned();
    let order = mode_order(&p.modes, config.as_ref(), &name);
    let (mm_w, mm_h) = p.info.size().unwrap_or((0, 0));
    let output = Output::new(
        name.clone(),
        PhysicalProperties {
            size: (mm_w as i32, mm_h as i32).into(),
            subpixel: Subpixel::Unknown,
            make: if p.identity.make.is_empty() { "Unknown".into() } else { p.identity.make.clone() },
            model: if p.identity.model.is_empty() { "Unknown".into() } else { p.identity.model.clone() },
        },
    );
    let mut last_err = anyhow!("no mode offered");
    let turned = turn_of(config.as_ref(), p.panel, &name);
    let Some(gpu) = d.gpus.iter_mut().find(|g| g.node == node) else { return Err(anyhow!("the device is gone")) };
    for mode in order.into_iter().take(6) {
        let wl_mode = WlMode::from(mode);
        let scale = scale_of(config.as_ref(), d.cli_scale, mode, &p.identity);
        output.change_current_state(Some(wl_mode), Some(turned), Some(Scale::Fractional(scale)), Some((at.0.round() as i32, at.1.round() as i32).into()));
        output.set_preferred(wl_mode);
        let surface = match gpu.manager.initialize_output::<_, NovaElement>(crtc, mode, &[p.info.handle()], &output, None, &mut d.renderer, &DrmOutputRenderElements::default()) {
            Ok(surface) => surface,
            Err(err) => {
                tracing::warn!(output = %name, width = wl_mode.size.w, height = wl_mode.size.h, refresh_mhz = wl_mode.refresh, ?err, "the GPU refused this mode; trying the next");
                last_err = anyhow!("initializing output: {err:?}");
                continue;
            }
        };
        let vrr_support = surface.with_compositor(|c| c.vrr_supported(p.info.handle())).ok();
        let vrr_capable = vrr_support.is_some_and(|v| v != VrrSupport::NotSupported);
        tracing::info!(output = %name, monitor = %p.identity.label(), width = wl_mode.size.w, height = wl_mode.size.h, refresh_mhz = wl_mode.refresh, scale, vrr_capable, x = at.0, y = at.1, "monitor found");
        if gpu.shows_only {
            let modifiers = surface.with_compositor(|c| format!("{:?}", c.modifiers()));
            let (format, path) = (surface.format(), if gpu.shadows.on() { "cpu copy" } else { "zero-copy" });
            tracing::info!(output = %name, gpu = %node, ?format, %modifiers, path, "its frames come from the renderer's GPU");
        }
        let planes = surface.with_compositor(|c| {
            let p = c.surface().planes();
            p.primary.iter().chain(&p.overlay).flat_map(|i| i.formats.iter().copied()).collect::<FormatSet>()
        });
        // Windows learn of the planes of the renderer's own device: a buffer
        // of theirs goes on no other device's plane.
        let scanout = (node == d.nodes.0).then(|| scanout::Scanout::new(d.nodes.1, d.nodes.0, &d.client_formats, &planes)).flatten();
        let chrome = Chrome::new(&mut d.renderer, state)?;
        let global = output.create_global::<NovaState>(&state.dh);
        let (w, h) = logical_size(mode, scale, turned);
        let id = state.add_output(output.clone(), Rect::new(at.0, at.1, w, h));
        let mut head = Head {
            id,
            gpu: node,
            shows_only: gpu.shows_only,
            shadows: gpu.shows_only.then(|| gpu.shadows.clone()),
            output: output.clone(),
            global,
            connector: p.info.handle(),
            crtc,
            mode,
            modes: p.modes.clone(),
            identity: p.identity.clone(),
            panel: p.panel,
            vrr_capable,
            // Smithay calls VRR on HDMI «needs a modeset» from an old
            // amdgpu flicker (drm/amd#2200) without trying; the kernel is
            // asked instead, the first time it follows a window.
            vrr_switchable: vrr_capable,
            vrr_policy: crate::outputs::vrr::policy(config.as_ref().and_then(|c| c.vrr)),
            surface,
            chrome,
            scale,
            last: None,
            frame: OutputFrame::new(interval_of(wl_mode, config.as_ref(), nova_render::gpu::virtual_gpu().is_some())),
            pending_locked: false,
            pace: Pace::new(vblank_time(mode)),
            pending_commit: None,
            cursor_on_plane: false,
            cursor_placed: None,
            cursor_in_flight: false,
            shown_at: None,
            scanout,
            pointer_planes: Default::default(),
            gpu_gate: super::gpu_gate::GpuGate::new(nova_render::gpu::virtual_gpu().is_some()),
            flip_at: None,
            read_backs: Vec::new(),
            parked: None,
            ready: Default::default(),
            wait_watched: false,
        };
        follow_vrr(&mut head, false);
        return Ok(head);
    }
    Err(last_err)
}

/// The rates a virtual monitor may be paced at ([`OutputSettings::vm_hz`]):
/// below 30 animations stutter, above 240 no host monitor shows them.
const VM_HZ: std::ops::RangeInclusive<u32> = 30..=240;

/// How often frames come on the monitor: its mode's rate, or on a virtual
/// GPU the rate its settings ask for ([`OutputSettings::vm_hz`]).
fn interval_of(mode: WlMode, config: Option<&OutputSettings>, virtual_gpu: bool) -> Duration {
    match config.and_then(|c| c.vm_hz).filter(|hz| virtual_gpu && VM_HZ.contains(hz)) {
        Some(hz) => Duration::from_secs_f64(1.0 / hz as f64),
        None => interval(mode),
    }
}

fn interval(mode: WlMode) -> Duration {
    if mode.refresh > 0 {
        Duration::from_secs_f64(1000.0 / mode.refresh as f64)
    } else {
        Duration::from_nanos(1_000_000_000 / 60)
    }
}

/// How long the mode's vblank interval lasts: the margin of its late frames
/// starts from it ([`crate::frame::clock::margin`]).
fn vblank_time(mode: Mode) -> Duration {
    let (_, vdisplay) = mode.size();
    let (_, _, htotal) = mode.hsync();
    let (_, _, vtotal) = mode.vsync();
    margin::vblank_of(vdisplay, vtotal, htotal, mode.clock()).unwrap_or(margin::VBLANK_UNKNOWN)
}

/// Variable refresh on the monitor as its policy wants it, a fullscreen
/// window showing on it (`fullscreen`) or not ([`crate::outputs::vrr`]).
/// It follows the window only where that takes no modeset: the property
/// goes in the next frame's atomic commit, with nothing blanked. Whether it
/// does is the kernel's answer to a test commit (smithay's `use_vrr`): one
/// that would take a modeset is taken back at once, and that monitor keeps
/// VRR off for fullscreen windows from then on (on «always» it is set
/// once, as before). True when it changed.
pub(super) fn follow_vrr(head: &mut Head, fullscreen: bool) -> bool {
    use crate::outputs::vrr::VrrPolicy;
    let on = match head.vrr_policy {
        VrrPolicy::Fullscreen if !head.vrr_switchable => false,
        policy => policy.wanted(fullscreen),
    };
    if head.vrr_policy != VrrPolicy::Fullscreen {
        return set_vrr(head, on);
    }
    let pending = |head: &Head| head.surface.with_compositor(|c| c.surface().commit_pending());
    let was = (head.surface.with_compositor(|c| c.vrr_enabled()), pending(head));
    let changed = set_vrr(head, on);
    if changed && !was.1 && pending(head) {
        // Only with a modeset: back as it was before any frame commits it.
        let _ = head.surface.with_compositor(|c| c.use_vrr(was.0));
        head.vrr_switchable = false;
        tracing::warn!(output = %head.output.name(), "variable refresh needs a modeset here: it stays off for fullscreen windows");
        return false;
    }
    changed
}

fn set_vrr(head: &mut Head, on: bool) -> bool {
    let on = on && head.vrr_capable;
    if head.surface.with_compositor(|c| c.vrr_enabled()) == on {
        return false;
    }
    match head.surface.with_compositor(|c| c.use_vrr(on)) {
        Ok(()) => {
            tracing::info!(output = %head.output.name(), on, policy = head.vrr_policy.name(), "variable refresh");
            head.frame.dirty = true;
            // A frame queued or held for the other refresh is planned
            // again and judged by nothing ([`Pace::refresh_changed`]).
            head.pace.refresh_changed();
            true
        }
        Err(err) => {
            tracing::warn!(output = %head.output.name(), ?err, "cannot change variable refresh");
            false
        }
    }
}

/// Bring lit monitor `i` to its settings: the first mode of their order
/// the GPU takes (the one it runs, if none), the scale, variable refresh.
/// The layout follows separately.
fn configure(d: &mut Udev, state: &mut NovaState, i: usize) -> Result<(), String> {
    let name = d.heads[i].output.name();
    let config = wanted(state, &d.heads[i].identity, &name).cloned();
    let order = mode_order(&d.heads[i].modes, config.as_ref(), &name);
    let mut result = Ok(());
    let head = &mut d.heads[i];
    for mode in order.into_iter().take(6) {
        if mode == head.mode {
            break;
        }
        match head.surface.use_mode(mode, &mut d.renderer, &DrmOutputRenderElements::<_, NovaElement>::default()) {
            Ok(()) => {
                let wl_mode = WlMode::from(mode);
                head.mode = mode;
                head.output.change_current_state(Some(wl_mode), None, None, None);
                head.output.set_preferred(wl_mode);
                // A new rate: what frames took and when its vblanks came
                // were of the old mode — its first frame would be judged
                // against a vblank that never comes, and widen the margin.
                head.frame.interval = interval_of(wl_mode, config.as_ref(), nova_render::gpu::virtual_gpu().is_some());
                head.frame.last_vblank = None;
                head.pace = Pace::new(vblank_time(mode));
                if i == 0 {
                    state.frame.set_last_vblank(None);
                }
                tracing::info!(output = %name, width = wl_mode.size.w, height = wl_mode.size.h, refresh_mhz = wl_mode.refresh, "mode changed");
                result = Ok(());
                break;
            }
            Err(err) => {
                tracing::warn!(output = %name, ?err, "the GPU refused this mode; trying the next");
                result = Err(format!("the GPU refused {}x{}", mode.size().0, mode.size().1));
            }
        }
    }
    let scale = scale_of(config.as_ref(), d.cli_scale, head.mode, &head.identity);
    if (scale - head.scale).abs() > f64::EPSILON {
        head.scale = scale;
        head.output.change_current_state(None, None, Some(Scale::Fractional(scale)), None);
        tracing::info!(output = %name, scale, "scale changed");
    }
    let turned = turn_of(config.as_ref(), head.panel, &name);
    if turned != head.output.current_transform() {
        head.output.change_current_state(None, Some(turned), None, None);
        tracing::info!(output = %name, transform = turn::name(turned), "the picture turned");
    }
    head.vrr_policy = crate::outputs::vrr::policy(config.as_ref().and_then(|c| c.vrr));
    // A virtual monitor's pace follows its `vm_hz` with no new mode too.
    let interval = interval_of(WlMode::from(head.mode), config.as_ref(), nova_render::gpu::virtual_gpu().is_some());
    if interval != head.frame.interval {
        head.frame.interval = interval;
        head.frame.last_vblank = None;
        if i == 0 {
            state.frame.set_interval(interval);
            state.frame.set_last_vblank(None);
        }
        tracing::info!(output = %name, interval_ms = interval.as_secs_f64() * 1000.0, "pace changed");
    }
    let fullscreen = state.wm.fullscreen_on(head.id);
    follow_vrr(head, fullscreen);
    head.frame.dirty = true;
    head.last = None;
    result
}

/// Put every lit monitor where the settings place it, the rest left to
/// right after them, each as large as its mode and scale make it.
fn layout(d: &mut Udev, state: &mut NovaState) {
    let placed: Vec<nova_core::outputs::Placement> = d
        .heads
        .iter()
        .map(|h| {
            let at = wanted(state, &h.identity, &h.output.name()).and_then(|c| c.position).map(|[x, y]| (x, y));
            (logical_size(h.mode, h.scale, h.output.current_transform()), at)
        })
        .collect();
    let positions = nova_core::outputs::arrange(&placed);
    for (k, head) in d.heads.iter_mut().enumerate() {
        let (x, y) = positions[k];
        let (w, h) = placed[k].0;
        let screen = Rect::new(x, y, w, h);
        if state.wm.screen(head.id) != screen {
            head.output.change_current_state(None, None, None, Some((x.round() as i32, y.round() as i32).into()));
            head.frame.dirty = true;
            head.last = None;
            state.output_changed(&head.output, screen);
        }
    }
    if let Some(first) = d.heads.first() {
        state.frame.set_interval(first.frame.interval);
    }
}

/// A CRTC of device `node` that can drive the connector and no lit monitor uses yet.
fn free_crtc(d: &Udev, node: DrmNode, info: &connector::Info) -> Option<crtc::Handle> {
    let dev = d.gpu(node)?.manager.device();
    let res = dev.resource_handles().ok()?;
    info.encoders()
        .iter()
        .filter_map(|e| dev.get_encoder(*e).ok())
        .flat_map(|enc| res.filter_crtcs(enc.possible_crtcs()))
        .find(|crtc| !d.heads.iter().any(|h| h.gpu == node && h.crtc == *crtc))
}

/// A restart ends: say when each monitor showed its last frame. True if
/// the GPU is to be left as it is for the seat's holder ([`super::takeover`]).
pub(super) fn leave(data: &RefCell<Udev>) -> bool {
    let Ok(d) = data.try_borrow() else { return false };
    if !d.active {
        return false;
    }
    for h in &d.heads {
        let ago_ms = h.shown_at.map(|t| t.elapsed().as_secs_f64() * 1000.0);
        tracing::info!(output = %h.output.name(), ago_ms = ?ago_ms, "restart: the last frame on screen");
    }
    let leave = super::takeover::chosen().leave();
    if leave {
        tracing::info!("keep-mode: the GPU is left lit for the seat's holder");
    }
    leave
}

/// The lit monitors as [`Monitor`]s.
pub(super) fn monitors(data: &RefCell<Udev>) -> Vec<Monitor> {
    let d = data.borrow();
    let driver = |node| d.gpu(node).and_then(|g| smithay::reexports::drm::Device::get_driver(&g.fd).ok()).map(|v| v.name().to_string_lossy().into_owned());
    d.heads
        .iter()
        .map(|h| {
            let modes = offered(&h.modes);
            Monitor {
                output: h.output.name(),
                identity: h.identity.clone(),
                current: h.modes.iter().position(|m| *m == h.mode),
                modes,
                scale: h.scale,
                vrr: match (h.vrr_capable, h.surface.with_compositor(|c| c.vrr_enabled())) {
                    (false, _) => Vrr::Unsupported,
                    (true, false) => Vrr::Off,
                    (true, true) => Vrr::On,
                },
                vrr_policy: h.vrr_policy,
                wire: link::Wire::of(&h.output.name(), &driver(h.gpu).unwrap_or_default()),
            }
        })
        .collect()
}

/// Bring a lit monitor to its settings, and the others where they belong.
pub(super) fn reconfigure(data: &RefCell<Udev>, state: &mut NovaState, output: &str) -> Result<(), String> {
    let mut guard = data.borrow_mut();
    let d = &mut *guard;
    if !d.active {
        return Err("another console has the monitors".into());
    }
    let i = d.heads.iter().position(|h| h.output.name() == output).ok_or_else(|| format!("no monitor {output}"))?;
    let result = configure(d, state, i);
    layout(d, state);
    state.frame.redraw(Redraw::Outputs);
    result
}

#[cfg(test)]
mod tests {
    use super::*;

    #[test]
    fn a_virtual_monitor_is_paced_as_its_settings_ask() {
        let sixty = WlMode { size: (3538, 1919).into(), refresh: 60_000 };
        let asked = |hz| OutputSettings { vm_hz: Some(hz), ..Default::default() };
        let ms = |d: Duration| (d.as_secs_f64() * 1000.0 * 10.0).round() / 10.0;
        assert_eq!(ms(interval_of(sixty, None, true)), 16.7, "the mode's rate without the setting");
        assert_eq!(ms(interval_of(sixty, Some(&asked(120)), true)), 8.3);
        assert_eq!(ms(interval_of(sixty, Some(&asked(120)), false)), 16.7, "a real monitor keeps its mode's");
        assert_eq!(ms(interval_of(sixty, Some(&asked(1000)), true)), 16.7, "out of range: ignored");
    }
}
