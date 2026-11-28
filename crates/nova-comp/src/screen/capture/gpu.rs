// SPDX-License-Identifier: FSL-1.1-ALv2
// Copyright (c) 2026 Sergey Nemesh <snemesh@gmail.com>
//! Drawing a capture into its buffer on the GPU and reading it back:
//! a client's dmabuf directly, shm and memory through an offscreen
//! texture. The read-back is fenced; the fence's fd wakes the loop, and
//! [`finish`] copies the pixels out and tells the client.

use super::{pixels, Capture, Captured, Failure, Inflight, Order, Request, Session, Target};
use crate::state::NovaState;
use smithay::{
    backend::{
        allocator::{dmabuf::Dmabuf, Fourcc},
        egl::fence::EGLFence,
        renderer::{
            damage::OutputDamageTracker,
            element::{Element, RenderElement},
            gles::{Capability, GlesMapping, GlesRenderer, GlesTexture},
            Bind, ExportMem, Offscreen, Texture as _,
        },
    },
    reexports::{
        calloop::{generic::Generic, Interest, Mode, PostAction},
        wayland_server::protocol::wl_buffer::WlBuffer,
    },
    utils::{Buffer as BufferCoords, Physical, Rectangle, Size, Transform},
    wayland::shm,
};
use std::{os::fd::OwnedFd, time::Instant};

/// What drawing a capture came to.
pub(super) enum Drawn {
    /// Nothing changed since the session's previous frame.
    Waiting(Request),
    Failed(Request),
    /// The GPU is at it; `fence` turns readable once it is done.
    Copying { req: Request, mapping: Option<(GlesMapping, Order)>, damage: Vec<Rectangle<i32, Physical>>, fence: Option<OwnedFd> },
}

pub(super) fn draw<E: RenderElement<GlesRenderer>>(
    renderer: &mut GlesRenderer,
    capture: &mut Capture,
    req: Request,
    elements: &[E],
    size: Size<i32, Physical>,
    scale: f64,
    clear: [f32; 4],
) -> Drawn {
    let mut scratch = Session::default();
    let session = match req.session.and_then(|id| capture.sessions.get_mut(&id)) {
        Some(session) => session,
        None => &mut scratch,
    };
    let damage = session.damage(size, scale, elements);
    if req.wait_damage && damage.is_empty() {
        return Drawn::Waiting(req);
    }
    let result = match &req.target {
        Target::Dmabuf(dmabuf) => draw_dmabuf(renderer, dmabuf.clone(), elements, size, scale, clear).map(|fence| (None, fence)),
        Target::Shm(buffer) => {
            let order = shm::with_buffer_contents(buffer, |_, _, data| Order::of_shm(data.format)).ok().flatten().unwrap_or(Order::Bgra);
            draw_and_read(renderer, session, elements, size, scale, clear, order).map(|(m, fence)| (Some(m), fence))
        }
        Target::Memory => draw_and_read(renderer, session, elements, size, scale, clear, Order::Rgba).map(|(m, fence)| (Some(m), fence)),
    };
    match result {
        Ok((mapping, fence)) => Drawn::Copying { req, mapping, damage, fence },
        Err(err) => {
            tracing::warn!(%err, "capture failed");
            Drawn::Failed(req)
        }
    }
}

impl Session {
    /// What changed since the previous call, which is all of it the first
    /// time and whenever the size or scale changed.
    fn damage<E: Element>(&mut self, size: Size<i32, Physical>, scale: f64, elements: &[E]) -> Vec<Rectangle<i32, Physical>> {
        if !matches!(&self.tracker, Some((s, sc, _)) if *s == size && *sc == scale) {
            self.tracker = Some((size, scale, OutputDamageTracker::new(size, scale, Transform::Normal)));
        }
        let Some((_, _, tracker)) = &mut self.tracker else { unreachable!("set above") };
        match tracker.damage_output(1, elements) {
            Ok((Some(damage), _)) => damage.clone(),
            Ok((None, _)) => Vec::new(),
            Err(_) => vec![Rectangle::from_size(size)],
        }
    }
}

/// Draw everything (the client's buffer holds anything) into its dmabuf.
fn draw_dmabuf<E: RenderElement<GlesRenderer>>(
    renderer: &mut GlesRenderer,
    mut dmabuf: Dmabuf,
    elements: &[E],
    size: Size<i32, Physical>,
    scale: f64,
    clear: [f32; 4],
) -> anyhow::Result<Option<OwnedFd>> {
    let mut fb = renderer.bind(&mut dmabuf).map_err(|e| anyhow::anyhow!("binding the client's dmabuf: {e:?}"))?;
    let mut tracker = OutputDamageTracker::new(size, scale, Transform::Normal);
    let rendered = tracker.render_output(renderer, &mut fb, 0, elements, clear).map_err(|e| anyhow::anyhow!("drawing: {e:?}"))?;
    Ok(rendered.sync.export())
}

/// Draw everything into the session's offscreen texture and start reading
/// it back in `order`; the fence turns readable once the pixels are there.
fn draw_and_read<E: RenderElement<GlesRenderer>>(
    renderer: &mut GlesRenderer,
    session: &mut Session,
    elements: &[E],
    size: Size<i32, Physical>,
    scale: f64,
    clear: [f32; 4],
    order: Order,
) -> anyhow::Result<((GlesMapping, Order), Option<OwnedFd>)> {
    let buffer_size: Size<i32, BufferCoords> = (size.w, size.h).into();
    if session.offscreen.as_ref().is_none_or(|t| t.size() != buffer_size) {
        // The headless output's format: the same blending, the same pixels.
        let texture: GlesTexture = renderer.create_buffer(Fourcc::Abgr8888, buffer_size).map_err(|e| anyhow::anyhow!("offscreen buffer: {e:?}"))?;
        session.offscreen = Some(texture);
    }
    let texture = session.offscreen.as_mut().expect("made above");
    let mut fb = renderer.bind(texture).map_err(|e| anyhow::anyhow!("binding the offscreen buffer: {e:?}"))?;
    let mut tracker = OutputDamageTracker::new(size, scale, Transform::Normal);
    tracker.render_output(renderer, &mut fb, 0, elements, clear).map_err(|e| anyhow::anyhow!("drawing: {e:?}"))?;
    let all = Rectangle::from_size(buffer_size);
    // BGRA read-back needs EXT_read_format_bgra; without it red and blue
    // are swapped on the CPU.
    let (mapping, order) = match renderer.copy_framebuffer(&fb, all, order.fourcc()) {
        Ok(mapping) => (mapping, order),
        Err(_) => (renderer.copy_framebuffer(&fb, all, Fourcc::Abgr8888).map_err(|e| anyhow::anyhow!("read-back: {e:?}"))?, Order::Rgba),
    };
    drop(fb);
    Ok(((mapping, order), read_fence(renderer)))
}

/// A fence after the read-back just issued, as an fd that turns readable
/// once the GPU is done; `None` without native fences (the pixels are then
/// mapped right away, waiting for the GPU).
fn read_fence(renderer: &mut GlesRenderer) -> Option<OwnedFd> {
    if !renderer.capabilities().contains(&Capability::ExportFence) {
        return None;
    }
    let fence = EGLFence::create(renderer.egl_context().display()).ok()?;
    // The fence exists for others only once the commands before it are flushed.
    renderer.with_context(|gl| unsafe { gl.Flush() }).ok()?;
    fence.export().ok()
}

/// Wait for `fence` without blocking: its fd wakes the loop, and the
/// backend completes the capture.
pub(super) fn launch(state: &mut NovaState, flight: Inflight, fence: Option<OwnedFd>) {
    if let Some(fd) = fence {
        let ready = flight.ready.clone();
        let source = Generic::new(fd, Interest::READ, Mode::OneShot);
        let inserted = state.loop_handle.insert_source(source, move |_, _, state| {
            ready.set(true);
            if let Some(backend) = state.backend.clone() {
                backend.finish_captures(state);
            }
            Ok(PostAction::Remove)
        });
        match inserted {
            Ok(_) => {
                state.capture.inflight.push(flight);
                return;
            }
            Err(err) => tracing::warn!(error = %err.error, "capture: cannot wait for the GPU, mapping now"),
        }
    }
    flight.ready.set(true);
    state.capture.inflight.push(flight);
}

/// Copy what the GPU has read back into the clients' buffers and tell
/// them. Runs when a fence wakes the loop, and around [`super::serve`].
pub fn finish(renderer: &mut GlesRenderer, state: &mut NovaState) {
    if !state.capture.inflight.iter().any(|f| f.ready.get()) {
        return;
    }
    let (ready, waiting): (Vec<_>, Vec<_>) = std::mem::take(&mut state.capture.inflight).into_iter().partition(|f| f.ready.get());
    state.capture.inflight = waiting;
    for flight in ready {
        let started = Instant::now();
        let gpu = flight.drawn.elapsed();
        let Inflight { req, mapping, damage, size, time, cost, .. } = flight;
        let (w, h) = (size.w as usize, size.h as usize);
        let result = match (&req.target, mapping) {
            (Target::Dmabuf(_), _) => Ok(None),
            (Target::Shm(buffer), Some((mapping, order))) => map(renderer, &mapping).and_then(|px| write_shm(buffer, px, order, (w, h))).map(|()| None),
            (Target::Memory, Some((mapping, order))) => map(renderer, &mapping).map(|px| {
                let mut rgba = vec![0; w * h * 4];
                pixels::copy_rows(px, order, &mut rgba, w * 4, Order::Rgba, (w, h));
                Some(rgba)
            }),
            _ => Err(Failure::Unknown),
        };
        tracing::debug!(
            width = w,
            height = h,
            draw_ms = cost.as_secs_f64() * 1e3,
            gpu_ms = gpu.as_secs_f64() * 1e3,
            copy_ms = started.elapsed().as_secs_f64() * 1e3,
            "capture done"
        );
        (req.done)(state, result.map(|pixels| Captured { damage, size, time, pixels }));
    }
}

/// The read-back pixels; the GPU is done with them, so this does not wait.
fn map<'a>(renderer: &mut GlesRenderer, mapping: &'a GlesMapping) -> Result<&'a [u8], Failure> {
    renderer.map_texture(mapping).map_err(|err| {
        tracing::warn!(?err, "capture: mapping the read-back");
        Failure::Unknown
    })
}

/// Write read-back rows into a client's shm buffer, in its byte order.
fn write_shm(buffer: &WlBuffer, px: &[u8], from: Order, (w, h): (usize, usize)) -> Result<(), Failure> {
    shm::with_buffer_contents_mut(buffer, |ptr, len, data| {
        let to = Order::of_shm(data.format).ok_or(Failure::Constraints)?;
        let (offset, stride) = (data.offset as usize, data.stride as usize);
        if (data.width as usize, data.height as usize) != (w, h) || stride < w * 4 {
            return Err(Failure::Constraints);
        }
        let need = stride * (h - 1) + w * 4;
        if offset + need > len {
            return Err(Failure::Unknown);
        }
        // Safety: the pool is mapped for `len` bytes while this closure
        // runs, and `offset + need` lies within them.
        let dst = unsafe { std::slice::from_raw_parts_mut(ptr.add(offset), need) };
        pixels::copy_rows(px, from, dst, stride, to, (w, h));
        Ok(())
    })
    .map_err(|_| Failure::Unknown)?
}
