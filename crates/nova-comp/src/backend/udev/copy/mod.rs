// SPDX-License-Identifier: FSL-1.1-ALv2
// Copyright (c) 2026 Sergey Nemesh <snemesh@gmail.com>
//! The CPU copy of a GPU that only shows (path (b) of
//! docs/adr/0005-second-gpu.md): when its display does not take the
//! renderer's buffers as they are — the import or the test commit refused
//! them (as NVIDIA's display may do with LINEAR buffers of another GPU) —
//! each buffer the renderer draws into gets a shadow: a dumb buffer of the
//! display's own, which is what the display scans out. After a frame is
//! drawn and its GPU work done, what changed since the shadow was last
//! filled is read from the renderer's buffer (LINEAR, `gbm_bo_map`) and
//! written into the shadow. It costs the bus and the CPU a frame's
//! changed pixels; the log says what one took.
//!
//! The copy is made off the event loop where the kernel lets a worker
//! reach both buffers ([`Shadows::job`], [`mapped`]); else here, on it.
//!
//! The exporter of every device ([`Exporter`]) is this one: it hands the
//! renderer's buffers on as they are ([`GbmFramebufferExporter`]) until its
//! [`Shadows`] are switched on.

use smithay::{
    backend::{
        allocator::{gbm::GbmBuffer, Format as DrmFormat, Fourcc, Modifier},
        drm::{
            compositor::PrimarySwapchainElement,
            exporter::{
                gbm::{Error as GbmError, GbmFramebufferExporter},
                ExportBuffer, ExportFramebuffer,
            },
            gbm::GbmFramebuffer,
            DrmDeviceFd, Framebuffer,
        },
        renderer::utils::CommitCounter,
    },
    reexports::drm::{
        buffer::{Buffer as _, Handle as BoHandle, PlanarBuffer},
        control::{dumbbuffer::DumbBuffer, framebuffer, Device as _},
    },
    utils::{Buffer as BufferCoords, Rectangle},
};
mod mapped;

use std::{
    cell::{Cell, RefCell},
    collections::HashMap,
    os::fd::AsFd,
    rc::Rc,
    time::{Duration, Instant},
};

/// Bytes a pixel of the formats a shadow is made in (XRGB/ARGB 8888).
const BPP: usize = 4;

/// The shadows of one device: off until its display refuses the renderer's
/// buffers as they are.
#[derive(Debug, Default)]
pub(super) struct Shadows {
    on: Cell<bool>,
    /// The display is to refuse the renderer's buffers as they are, as one
    /// that cannot import them does (`NOVA_MULTI_GPU_COPY=cpu`, a check's).
    refuse_direct: Cell<bool>,
    /// By the renderer's buffer (its GEM handle on the renderer's device).
    of: RefCell<HashMap<BoHandle, Shadow>>,
    /// The log said what a copy takes.
    told: Cell<bool>,
    /// A copy off the loop failed once (the kernel would not map the
    /// buffers): this device's copies are made on the loop from then on.
    on_loop: Cell<bool>,
}

/// A frame's copy as a worker makes it ([`mapped::Copy`]), and what the
/// loop records once it is done ([`Shadows::copied`]).
#[derive(Debug)]
pub(super) struct CopyJob {
    key: BoHandle,
    commit: CommitCounter,
    size: (u32, u32),
    pub copy: mapped::Copy,
}

#[derive(Debug)]
struct Shadow {
    dumb: DumbBuffer,
    drm: DrmDeviceFd,
    /// The damage commit of the frame it was last filled from.
    filled: Option<CommitCounter>,
}

impl Shadows {
    pub fn switch_on(&self) {
        self.on.set(true);
    }

    pub fn on(&self) -> bool {
        self.on.get()
    }

    pub fn refuse_direct(&self) {
        self.refuse_direct.set(true);
    }

    /// A shadow on `drm` for the renderer's buffer `bo`, as a framebuffer.
    fn add(self: &Rc<Self>, drm: &DrmDeviceFd, bo: &GbmBuffer) -> std::io::Result<ShadowFb> {
        let key = PlanarBuffer::handles(bo)[0].ok_or_else(|| std::io::Error::other("the buffer has no handle"))?;
        let (w, h) = PlanarBuffer::size(bo);
        let code = match PlanarBuffer::format(bo) {
            Fourcc::Argb8888 => Fourcc::Argb8888,
            Fourcc::Xrgb8888 => Fourcc::Xrgb8888,
            other => return Err(std::io::Error::other(format!("a shadow is made in XRGB or ARGB 8888, not {other:?}"))),
        };
        let dumb = drm.create_dumb_buffer((w, h), code, 32)?;
        let fb = match smithay::reexports::drm::control::Device::add_framebuffer(drm, &dumb, 24, 32) {
            Ok(fb) => fb,
            Err(err) => {
                let _ = drm.destroy_dumb_buffer(dumb);
                return Err(err);
            }
        };
        self.of.borrow_mut().insert(key, Shadow { dumb, drm: drm.clone(), filled: None });
        let format = DrmFormat { code, modifier: Modifier::Linear };
        Ok(ShadowFb { fb, format, key, drm: drm.clone(), shadows: self.clone() })
    }

    /// The frame drawn into `e`'s buffer is done on the GPU: what changed
    /// since its shadow was last filled goes there. How long it took.
    pub fn copy(&self, e: &PrimarySwapchainElement<GbmBuffer, Fb>) -> std::io::Result<Duration> {
        let at = Instant::now();
        let bo = e.buffer();
        let key = PlanarBuffer::handles(bo)[0].ok_or_else(|| std::io::Error::other("the buffer has no handle"))?;
        let mut of = self.of.borrow_mut();
        let shadow = of.get_mut(&key).ok_or_else(|| std::io::Error::other("no shadow for this buffer"))?;
        let (w, h) = PlanarBuffer::size(bo);
        let rects = changed(e, shadow, (w, h));
        let pitch = shadow.dumb.pitch() as usize;
        let mut map = shadow.drm.map_dumb_buffer(&mut shadow.dumb)?;
        for r in &rects {
            let (x, y, rw, rh) = (r.loc.x as u32, r.loc.y as u32, r.size.w as u32, r.size.h as u32);
            if rw == 0 || rh == 0 {
                continue;
            }
            bo.map(x, y, rw, rh, |src| {
                let place = Place { x: x as usize, y: y as usize, w: rw as usize, h: rh as usize };
                copy_rect(src.buffer(), src.stride() as usize, map.as_mut(), pitch, place);
            })?;
        }
        drop(map);
        shadow.filled = Some(e.damage.current_commit());
        let took = at.elapsed();
        let pixels: u64 = rects.iter().map(|r| r.size.w.max(0) as u64 * r.size.h.max(0) as u64).sum();
        self.tell(rects.len(), pixels, (w, h), took, "on the loop");
        Ok(took)
    }

    /// The copy of the frame drawn into `e`'s buffer, for a worker to make
    /// off the loop ([`mapped`]). `None` where it is made on the loop: a
    /// copy off it failed before, or the buffers cannot be handed over.
    pub fn job(&self, e: &PrimarySwapchainElement<GbmBuffer, Fb>) -> Option<CopyJob> {
        if self.on_loop.get() {
            return None;
        }
        let bo = e.buffer();
        let key = PlanarBuffer::handles(bo)[0]?;
        let of = self.of.borrow();
        let shadow = of.get(&key)?;
        let (w, h) = PlanarBuffer::size(bo);
        let place = |r: &Rectangle<i32, BufferCoords>| Place { x: r.loc.x as usize, y: r.loc.y as usize, w: r.size.w as usize, h: r.size.h as usize };
        let rects = changed(e, shadow, (w, h)).iter().map(place).collect();
        let fd = match bo.fd() {
            Ok(fd) => fd,
            Err(err) => {
                self.refuse_offload(&format!("the renderer's buffer has no dma-buf: {err}"));
                return None;
            }
        };
        let drm = match shadow.drm.as_fd().try_clone_to_owned() {
            Ok(fd) => fd,
            Err(err) => {
                self.refuse_offload(&format!("the display's device: {err}"));
                return None;
            }
        };
        let source = mapped::Source { fd, offset: PlanarBuffer::offsets(bo)[0] as usize, stride: PlanarBuffer::pitches(bo)[0] as usize, height: h as usize };
        let target = mapped::Target { drm, handle: u32::from(shadow.dumb.handle()), pitch: shadow.dumb.pitch() as usize, height: h as usize };
        Some(CopyJob { key, commit: e.damage.current_commit(), size: (w, h), copy: mapped::Copy { source, target, rects } })
    }

    /// A worker made `job`'s copy in `took`: its shadow holds that frame.
    pub fn copied(&self, job: &CopyJob, took: Duration) {
        if let Some(shadow) = self.of.borrow_mut().get_mut(&job.key) {
            shadow.filled = Some(job.commit);
        }
        self.tell(job.copy.rects.len(), job.copy.pixels(), job.size, took, "off the loop");
    }

    /// Copies off the loop failed: this device's are made on it from now.
    pub fn refuse_offload(&self, why: &str) {
        if !self.on_loop.replace(true) {
            tracing::warn!(%why, "cpu copy: made on the event loop from now on, not by a worker");
        }
    }

    fn tell(&self, rects: usize, pixels: u64, (w, h): (u32, u32), took: Duration, place: &str) {
        let took_ms = took.as_secs_f64() * 1000.0;
        tracing::debug!(rects, took_ms, place, "cpu copy");
        if !self.told.replace(true) {
            tracing::info!(width = w, height = h, pixels, took_ms, place, "cpu copy: the first frame copied to the display's own buffer");
        }
    }
}

/// What changed in `e`'s buffer since `shadow` was last filled from it,
/// within the picture of `size`.
fn changed(e: &PrimarySwapchainElement<GbmBuffer, Fb>, shadow: &Shadow, (w, h): (u32, u32)) -> Vec<Rectangle<i32, BufferCoords>> {
    let whole = Rectangle::<i32, BufferCoords>::from_size((w as i32, h as i32).into());
    match e.damage.damage_since(shadow.filled) {
        Some(set) => set.iter().filter_map(|r| r.intersection(whole)).collect(),
        None => vec![whole],
    }
}

/// A rectangle of a picture, in pixels.
#[derive(Debug, Clone, Copy)]
pub(in crate::backend::udev) struct Place {
    pub x: usize,
    pub y: usize,
    pub w: usize,
    pub h: usize,
}

/// `src`: the rows of `place` alone, `stride` bytes apart; into `dst`,
/// a whole picture `pitch` bytes a row, at `place`.
fn copy_rect(src: &[u8], stride: usize, dst: &mut [u8], pitch: usize, place: Place) {
    let len = place.w * BPP;
    for row in 0..place.h {
        let from = row * stride;
        let to = (place.y + row) * pitch + place.x * BPP;
        if let (Some(s), Some(d)) = (src.get(from..from + len), dst.get_mut(to..to + len)) {
            d.copy_from_slice(s);
        }
    }
}

/// A shadow as Smithay holds it: the framebuffer, which goes with its shadow.
#[derive(Debug)]
pub(super) struct ShadowFb {
    fb: framebuffer::Handle,
    format: DrmFormat,
    key: BoHandle,
    drm: DrmDeviceFd,
    shadows: Rc<Shadows>,
}

impl Drop for ShadowFb {
    fn drop(&mut self) {
        let _ = self.drm.destroy_framebuffer(self.fb);
        if let Some(shadow) = self.shadows.of.borrow_mut().remove(&self.key) {
            let _ = shadow.drm.destroy_dumb_buffer(shadow.dumb);
        }
    }
}

/// A device's framebuffer: the renderer's buffer itself, or its shadow.
#[derive(Debug)]
pub(super) enum Fb {
    Direct(GbmFramebuffer),
    Shadow(ShadowFb),
}

impl AsRef<framebuffer::Handle> for Fb {
    fn as_ref(&self) -> &framebuffer::Handle {
        match self {
            Fb::Direct(fb) => fb.as_ref(),
            Fb::Shadow(fb) => &fb.fb,
        }
    }
}

impl Framebuffer for Fb {
    fn format(&self) -> DrmFormat {
        match self {
            Fb::Direct(fb) => fb.format(),
            Fb::Shadow(fb) => fb.format,
        }
    }
}

#[derive(Debug)]
pub(super) enum Error {
    Direct(GbmError),
    Shadow(std::io::Error),
}

impl std::fmt::Display for Error {
    fn fmt(&self, f: &mut std::fmt::Formatter<'_>) -> std::fmt::Result {
        match self {
            Error::Direct(err) => err.fmt(f),
            Error::Shadow(err) => write!(f, "cannot make the display's own buffer: {err}"),
        }
    }
}

impl std::error::Error for Error {}

/// The framebuffers of a device: the renderer's buffers as they are, or
/// their shadows once [`Shadows::switch_on`].
#[derive(Clone)]
pub(super) struct Exporter {
    direct: GbmFramebufferExporter<DrmDeviceFd>,
    shadows: Rc<Shadows>,
}

impl Exporter {
    pub fn new(direct: GbmFramebufferExporter<DrmDeviceFd>, shadows: Rc<Shadows>) -> Self {
        Self { direct, shadows }
    }
}

impl ExportFramebuffer<GbmBuffer> for Exporter {
    type Framebuffer = Fb;
    type Error = Error;

    fn add_framebuffer(&self, drm: &DrmDeviceFd, buffer: ExportBuffer<'_, GbmBuffer>, use_opaque: bool) -> Result<Option<Fb>, Error> {
        if !self.shadows.on() {
            if self.shadows.refuse_direct.get() {
                return Err(Error::Shadow(std::io::Error::other("refused as NOVA_MULTI_GPU_COPY=cpu asks")));
            }
            return self.direct.add_framebuffer(drm, buffer, use_opaque).map(|fb| fb.map(Fb::Direct)).map_err(Error::Direct);
        }
        match buffer {
            ExportBuffer::Allocator(bo) => self.shadows.add(drm, bo).map(|fb| Some(Fb::Shadow(fb))).map_err(Error::Shadow),
            // A client's buffer is never shadowed: it is drawn.
            _ => Ok(None),
        }
    }

    fn can_add_framebuffer(&self, buffer: &ExportBuffer<'_, GbmBuffer>) -> bool {
        match self.shadows.on() {
            true => matches!(buffer, ExportBuffer::Allocator(_)),
            false => self.direct.can_add_framebuffer(buffer),
        }
    }
}

#[cfg(test)]
mod tests {
    use super::*;

    #[test]
    fn a_changed_rectangle_lands_where_it_is_on_screen() {
        // A 4×3 picture, 16 bytes a row (the display's pitch); the source
        // holds a 2×2 rectangle alone, its rows 12 bytes apart (padded).
        let mut dst = vec![0u8; 16 * 3];
        let mut src = vec![0u8; 12 * 2];
        for (row, fill) in [(0usize, 1u8), (1, 2)] {
            src[row * 12..row * 12 + 8].fill(fill);
        }
        copy_rect(&src, 12, &mut dst, 16, Place { x: 1, y: 1, w: 2, h: 2 });
        let px = |x: usize, y: usize| dst[y * 16 + x * BPP];
        assert_eq!((px(0, 0), px(1, 0), px(1, 1), px(2, 1), px(3, 1), px(1, 2), px(2, 2), px(0, 2)), (0, 0, 1, 1, 0, 2, 2, 0));
    }

    #[test]
    fn a_rectangle_past_the_picture_is_left_out_not_a_panic() {
        let mut dst = vec![0u8; 16];
        let src = vec![9u8; 64];
        copy_rect(&src, 16, &mut dst, 16, Place { x: 2, y: 0, w: 4, h: 4 });
        assert_eq!(dst, vec![0u8; 16]);
    }

    #[test]
    fn shadows_are_off_until_switched_on() {
        let shadows = Shadows::default();
        assert!(!shadows.on());
        shadows.switch_on();
        assert!(shadows.on());
    }
}
