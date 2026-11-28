// SPDX-License-Identifier: FSL-1.1-ALv2
// Copyright (c) 2026 Sergey Nemesh <snemesh@gmail.com>
//! Nested backend: NovaOS as a window of another Wayland (or X11) desktop —
//! for development on a workstation, and «Стол агента» (`--agent-desk`,
//! [`crate::agent::desk`]): the agent's own NovaOS in a window of the user's.
//!
//! The window is one output at the host's scale. Input in the window is the
//! nested desktop's real input: it reaches the seat as device events do, so a
//! user who clicks into the window takes over from the agent's gesture there.
//! Frames are drawn only when something changed ([`crate::frame::clock`]), at
//! most one a [`FRAME`], and only the damage goes to the host — an idle
//! nested desktop costs the host nothing. The pace is its own, not the
//! host's frame callbacks: a host does not call back a window it does not
//! show, and the agent desk must go on drawing for the agent (its apps'
//! frames, its screenshots) while the user looks at another desktop.

use crate::{
    backend::Backend,
    screen::capture,
    frame::clock::OutputFrame,
    frame::profile::{Built, Stopwatch},
    render,
    state::NovaState,
};
use nova_core::{OutputId, Rect};
use smithay::{
    backend::{
        allocator::dmabuf::Dmabuf,
        egl::EGLDevice,
        renderer::{damage::OutputDamageTracker, gles::GlesRenderer, ImportDma},
        winit::{self, WinitEvent, WinitGraphicsBackend},
    },
    output::{Mode, Output, PhysicalProperties, Scale, Subpixel},
    reexports::{
        calloop::EventLoop,
        winit::{dpi::LogicalSize, platform::wayland::WindowAttributesExtWayland, window::Window},
    },
    utils::{Physical, Size, Transform},
};
use std::{
    cell::RefCell,
    rc::Rc,
    time::{Duration, Instant},
};

/// The shortest time between two frames: the host's refresh is not known
/// here, 60 Hz is what most monitors do.
const FRAME: Duration = Duration::from_nanos(1_000_000_000 / 60);

/// The window as the nested desktop asks for it.
pub struct WindowLook {
    pub title: String,
    /// Wayland app id: how the host tells the window apart.
    pub app_id: String,
    /// Logical size.
    pub size: (i32, i32),
}

impl WindowLook {
    /// The window for these options: «Стол агента» for `--agent-desk`,
    /// «Стенд · NAME» for `--stand NAME`.
    pub fn new(opts: &crate::Options) -> Self {
        if let Some(name) = &opts.stand {
            return Self { title: nova_ipc::stand_title(name), app_id: nova_ipc::stand_app_id(name), size: opts.size };
        }
        if opts.agent_desk {
            return Self { title: crate::agent::desk::TITLE.into(), app_id: crate::agent::desk::APP_ID.into(), size: opts.size };
        }
        // Without --size, the size a development window always had.
        Self { title: "NovaOS".into(), app_id: "nova-nested".into(), size: if opts.size_set { opts.size } else { (1280, 800) } }
    }
}

/// What the event source and the frame hook share.
struct Nested {
    backend: WinitGraphicsBackend<GlesRenderer>,
    output: Output,
    id: OutputId,
    damage: OutputDamageTracker,
    chrome: render::Chrome,
    frame: OutputFrame,
    /// When the last frame was drawn: the next waits a [`FRAME`] after it.
    last_draw: Option<Instant>,
    /// The window is new or resized: its buffers have no age to ask for
    /// (EGL complains), the whole frame is drawn.
    fresh: bool,
    seq: u64,
    /// The window's surface would not bind: frames wait longer each time.
    backoff: Backoff,
}

/// The longest wait between two tries to draw into a surface that keeps
/// refusing to bind.
const BACKOFF_MAX: Duration = Duration::from_secs(1);

/// A surface that will not bind leaves the frame due; tried again at the
/// frame pace it would wake the loop 60 times a second for nothing. Each
/// failure doubles the wait (from two [`FRAME`]s up to [`BACKOFF_MAX`]); a
/// frame that binds ends it.
#[derive(Debug, Default)]
struct Backoff {
    failures: u32,
    until: Option<Instant>,
}

impl Backoff {
    fn failed(&mut self, now: Instant) {
        self.failures = self.failures.saturating_add(1);
        let wait = FRAME.saturating_mul(1 << self.failures.min(8)).min(BACKOFF_MAX);
        self.until = Some(now + wait);
    }

    fn bound(&mut self) {
        *self = Backoff::default();
    }

    /// When the next frame may be drawn: a [`FRAME`] after the last one
    /// (`last_draw`), and not before the wait after failures ends.
    fn next(&self, last_draw: Option<Instant>) -> Option<Instant> {
        let paced = last_draw.map(|t| t + FRAME);
        match (paced, self.until) {
            (Some(a), Some(b)) => Some(a.max(b)),
            (a, b) => a.or(b),
        }
    }
}

pub fn init(event_loop: &mut EventLoop<'static, NovaState>, state: &mut NovaState, look: WindowLook) -> anyhow::Result<()> {
    // Not a monitor's GPU: no virtual machine's glass or pacing here, even
    // inside one ([`nova_render::gpu::decide_device`]).
    nova_render::gpu::decide_device(None);
    let attributes = Window::default_attributes()
        .with_title(look.title)
        .with_name(look.app_id, "")
        .with_inner_size(LogicalSize::new(look.size.0 as f64, look.size.1 as f64))
        .with_visible(true);
    let (mut backend, winit) = winit::init_from_attributes::<GlesRenderer>(attributes).map_err(|e| anyhow::anyhow!("winit: {e}"))?;
    swap_without_waiting(&mut backend);
    let scale = backend.scale_factor();
    let size = backend.window_size();
    let output = Output::new(
        "NOVA-NESTED-1".into(),
        PhysicalProperties { size: (0, 0).into(), subpixel: Subpixel::Unknown, make: "NovaOS".into(), model: "Nested".into() },
    );
    output.create_global::<NovaState>(&state.dh);
    let mode = Mode { size, refresh: 60_000 };
    output.change_current_state(Some(mode), Some(Transform::Flipped180), Some(Scale::Fractional(scale)), Some((0, 0).into()));
    output.set_preferred(mode);
    let id = state.add_output(output.clone(), logical(size, scale));
    let gpu = EGLDevice::device_for_display(backend.renderer().egl_context().display()).ok().and_then(|d| d.try_get_render_node().ok().flatten());
    let formats = backend.renderer().dmabuf_formats();
    let render_formats = backend.renderer().egl_context().dmabuf_render_formats().clone();
    let damage = OutputDamageTracker::from_output(&output);
    let chrome = render::Chrome::new(backend.renderer(), state)?;
    let nested = Rc::new(RefCell::new(Nested { backend, output, id, damage, chrome, frame: OutputFrame::new(FRAME), last_draw: None, fresh: true, seq: 0, backoff: Backoff::default() }));

    // GPU clients hand over their buffers, as on a monitor.
    if let Some(gpu) = gpu {
        let importer = nested.clone();
        state.init_dmabuf(Some(gpu), formats, move |dmabuf: &Dmabuf| importer.try_borrow_mut().is_ok_and(|mut n| n.backend.renderer().import_dmabuf(dmabuf, None).is_ok()));
        state.capture.set_dmabuf(Some(gpu.dev_id()), render_formats);
    }
    state.backend = Some(Rc::new(Adapter(nested.clone())));

    // The host went away (it ended or restarted): winit's source is
    // dropped, and so is this guard with it — the nested desktop ends too
    // instead of running on without a window.
    let host = HostGone(state.loop_signal.clone());
    event_loop
        .handle()
        .insert_source(winit, move |event, _, state| {
            let _held = &host;
            match event {
                WinitEvent::Resized { size, scale_factor } => {
                    let mut n = nested.borrow_mut();
                    n.fresh = true;
                    n.output.change_current_state(Some(Mode { size, refresh: 60_000 }), None, Some(Scale::Fractional(scale_factor)), None);
                    state.output_changed(&n.output, logical(size, scale_factor));
                }
                WinitEvent::Input(event) => state.process_input_event(event),
                // The host wants the window drawn (it was exposed or configured):
                // the hook draws it after this dispatch.
                WinitEvent::Redraw => nested.borrow_mut().frame.dirty = true,
                WinitEvent::CloseRequested => state.loop_signal.stop(),
                WinitEvent::Focus(_) => {}
            }
        })
        .map_err(|e| anyhow::anyhow!("event source: {}", e.error))?;
    Ok(())
}

/// The nested backend's side of [`Backend`]: after every dispatch a frame
/// when one is due (at its own pace, [`Nested::tick`]), and captures
/// finished on its renderer. It has no virtual devices and no monitors to
/// change: those stay the defaults.
struct Adapter(Rc<RefCell<Nested>>);

impl Backend for Adapter {
    fn draw(&self, state: &mut NovaState) {
        if let Ok(mut n) = self.0.try_borrow_mut() {
            n.tick(state);
        }
    }

    /// Captures whose read-back the GPU finished complete when its fence says so.
    fn finish_captures(&self, state: &mut NovaState) {
        if let Ok(mut n) = self.0.try_borrow_mut() {
            capture::finish(n.backend.renderer(), state);
        }
    }

    fn offscreen(&self, _output: OutputId, draw: &mut dyn FnMut(&mut GlesRenderer, &mut render::Chrome, f64)) {
        let Ok(mut n) = self.0.try_borrow_mut() else { return };
        let scale = n.backend.scale_factor();
        let Nested { backend, chrome, .. } = &mut *n;
        draw(backend.renderer(), chrome, scale);
    }
}

/// Stops the event loop when dropped: held by winit's event source, which
/// goes when the connection to the host does.
struct HostGone(smithay::reexports::calloop::LoopSignal);

impl Drop for HostGone {
    fn drop(&mut self) {
        tracing::info!("the host desktop is gone: the nested one ends");
        self.0.stop();
    }
}

/// A swap never waits for the host: EGL's default (interval 1) blocks in
/// `eglSwapBuffers` until the host calls the window back, which a host
/// never does for a window it does not show — the whole nested desktop
/// would hang there, its control socket too. Frames are paced here instead.
fn swap_without_waiting(backend: &mut WinitGraphicsBackend<GlesRenderer>) {
    use smithay::backend::egl::ffi::egl;
    // The interval belongs to the surface current on the context (smithay
    // makes it current only when it draws).
    let display = **backend.renderer().egl_context().display().get_display_handle();
    let context = backend.renderer().egl_context().get_context_handle();
    let surface = backend.egl_surface().get_surface_handle();
    // SAFETY: valid, initialized handles of this backend; the renderer makes
    // its context current again whenever it draws.
    if unsafe { egl::MakeCurrent(display, surface, surface, context) } != egl::TRUE || unsafe { egl::SwapInterval(display, 0) } != egl::TRUE {
        tracing::warn!("nested: swap interval 0 refused; a hidden window may stall frames");
    }
}

/// The window's logical frame.
fn logical(size: Size<i32, Physical>, scale: f64) -> Rect {
    let scale = if scale > 0.0 { scale } else { 1.0 };
    Rect::new(0.0, 0.0, (size.w as f64 / scale) as f32, (size.h as f64 / scale) as f32)
}

impl Nested {
    /// Take in what changed; a frame is due: draw it now, or wake the loop
    /// when a [`FRAME`] since the last one has passed.
    fn tick(&mut self, state: &mut NovaState) {
        let changes = state.frame.take_changes();
        self.frame.take(&changes, self.id, state.input.show_cursor());
        self.frame.dirty |= self.chrome.orb.poll();
        if !(self.frame.due() || state.capture.due_on(self.id)) {
            return;
        }
        let now = Instant::now();
        match self.backoff.next(self.last_draw).filter(|&next| next > now) {
            Some(next) => state.frame.arm_wakeup(&state.loop_handle, next),
            None => self.draw(state, now),
        }
    }

    /// Draw what is there now.
    fn draw(&mut self, state: &mut NovaState, now: Instant) {
        self.last_draw = Some(now);
        state.poll_voice();
        let scale = self.backend.scale_factor();
        let clear = render::clear_color(state);
        let mut watch = Stopwatch::start(state.frame.profile().is_some());
        let locked = state.lock.hides_desktop();
        // A buffer's age is only known while its surface is current (a
        // capture in between leaves the context surfaceless): bind first.
        let age = if std::mem::take(&mut self.fresh) || self.backend.bind().is_err() { 0 } else { self.backend.buffer_age().unwrap_or(0) };
        let Nested { backend, damage, chrome, id, output, backoff, .. } = self;
        let (renderer, mut fb) = match backend.bind() {
            Ok(bound) => {
                backoff.bound();
                bound
            }
            Err(err) => {
                // The frame stays due; the next try waits longer.
                if backoff.failures == 0 {
                    tracing::error!(?err, "cannot bind nested backend");
                }
                backoff.failed(now);
                return;
            }
        };
        // The host draws its own pointer; NovaOS's is drawn while it is
        // shown (the agent drives it), kept apart for captures.
        let mut drawn = render::frame_elements(renderer, chrome, state, *id, scale, state.input.show_cursor(), None);
        let build = watch.lap();
        let rendered = match damage.render_output(renderer, &mut fb, age, &drawn.elements, clear) {
            Ok(rendered) => Some((rendered.damage.cloned(), state.presentation_feedback(output, &rendered.states))),
            Err(err) => {
                tracing::error!(?err, "nested frame failed");
                None
            }
        };
        drop(fb);
        capture::serve(renderer, state, &capture::Frame { output: *id, scene: drawn.scene(), cursor: drawn.cursor(), clear }, chrome);
        if let Some(fresh) = drawn.fresh.take() {
            state.scene_drawn(*id, fresh);
        }
        chrome.end_frame();
        self.frame.drawn();
        let Some((damaged, feedback)) = rendered else { return };
        if let Some(stats) = state.frame.profile_mut() {
            stats.frame(Built::Scene(build), watch.lap(), damaged.is_none());
        }
        // Nothing changed on screen: nothing goes to the host.
        if let Some(damaged) = damaged {
            if let Err(err) = self.backend.submit(Some(&damaged)) {
                tracing::error!(?err, "submit failed");
            }
        }
        // The host shows the frame; when exactly is not known here.
        self.seq += 1;
        state.protocols.present_now(feedback, FRAME, self.seq);
        if locked {
            state.lock_frame_shown(self.id);
        }
        state.send_frames(&self.output, state.start.elapsed());
    }
}

#[cfg(test)]
mod tests {
    use super::*;

    #[test]
    fn a_surface_that_will_not_bind_is_tried_less_and_less_often() {
        let start = Instant::now();
        let mut b = Backoff::default();
        assert_eq!(b.next(Some(start)), Some(start + FRAME), "no failures: the frame pace");
        assert_eq!(b.next(None), None, "never drawn: at once");
        let mut waits = Vec::new();
        let mut now = start;
        for _ in 0..10 {
            b.failed(now);
            let next = b.next(Some(now)).unwrap();
            waits.push(next - now);
            now = next;
        }
        assert_eq!(waits[0], FRAME * 2);
        assert!(waits.windows(2).all(|w| w[1] >= w[0]), "{waits:?}");
        assert_eq!(*waits.last().unwrap(), BACKOFF_MAX, "at most a second: {waits:?}");
        // Ten failures in about four seconds rather than ten frames.
        assert!(now - start > Duration::from_secs(3), "{:?}", now - start);
        b.bound();
        assert_eq!(b.next(Some(now)), Some(now + FRAME), "bound again: the frame pace");
    }
}
