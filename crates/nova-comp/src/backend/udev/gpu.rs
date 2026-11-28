// SPDX-License-Identifier: FSL-1.1-ALv2
// Copyright (c) 2026 Sergey Nemesh <snemesh@gmail.com>
//! One DRM device of the backend: its display state (the outputs manager,
//! the CRTCs it lights), the probes of its connectors and the thread that
//! moves its cursor planes. The backend has one renderer and draws every
//! monitor with it; a device is where some of those monitors are plugged in.
//!
//! The renderer's own device scans out what it drew. Any other device only
//! shows the renderer's frames (docs/adr/0005-second-gpu.md): its buffers are
//! made on the renderer's GBM in the LINEAR layout — the one two devices
//! read alike — and imported here as framebuffers (PRIME), with no copy.
//! Windows never go on its planes: a client's buffer is the renderer's.
//! A display that refuses them as they are gets a CPU copy ([`super::copy`]).

use super::{
    copy::{Exporter, Shadows},
    cursor_thread::CursorThread,
    probing::Probing,
    takeover::Takeover,
    Allocator, Manager,
};
use anyhow::anyhow;
use smithay::{
    backend::{
        allocator::{
            gbm::{GbmAllocator, GbmBufferFlags, GbmDevice},
            format::FormatSet,
            Fourcc, Modifier,
        },
        drm::{exporter::gbm::GbmFramebufferExporter, DrmDevice, DrmDeviceFd, DrmDeviceNotifier, DrmNode},
        session::{libseat::LibSeatSession, Session},
    },
    reexports::{
        calloop::RegistrationToken,
        drm::control::{connector, crtc},
        rustix::fs::OFlags,
    },
    utils::DeviceFd,
};
use std::{path::Path, rc::Rc};

/// A device as it opens: before the renderer and the outputs manager.
pub(super) struct Opened {
    pub node: DrmNode,
    pub fd: DrmDeviceFd,
    pub drm: DrmDevice,
    pub gbm: GbmDevice<DrmDeviceFd>,
    pub takeover: Box<dyn Takeover>,
}

/// Open the DRM device at `path` through the seat, with `takeover` deciding
/// whether its CRTCs go off as it opens. With it: its vblanks' source.
pub(super) fn open(session: &mut LibSeatSession, path: &Path, takeover: Box<dyn Takeover>) -> anyhow::Result<(Opened, DrmDeviceNotifier)> {
    let node = DrmNode::from_path(path)?;
    let fd = session
        .open(path, OFlags::RDWR | OFlags::CLOEXEC | OFlags::NOCTTY | OFlags::NONBLOCK)
        .map_err(|e| anyhow!("opening {}: {e}", path.display()))?;
    let fd = DrmDeviceFd::new(DeviceFd::from(fd));
    let (drm, events) = DrmDevice::new(fd.clone(), takeover.reset_on_open())?;
    let gbm = GbmDevice::new(fd.clone())?;
    Ok((Opened { node, fd, drm, gbm, takeover }, events))
}

/// A device with its monitors.
pub(super) struct Gpu {
    pub node: DrmNode,
    pub manager: Manager,
    /// The device, for the worker that probes its connectors.
    pub fd: DrmDeviceFd,
    /// The probe that runs, and whether another must follow it.
    pub probing: Probing,
    /// Monitors changed while another VT had the GPU: look again on return.
    pub rescan: bool,
    /// How monitors are taken from the compositor before us ([`super::takeover`]).
    pub takeover: Box<dyn Takeover>,
    /// The CRTC each monitor keeps as it is, until the first scan lights it.
    pub kept: Vec<(connector::Handle, crtc::Handle)>,
    /// Moves the cursor planes outside the frames ([`super::cursor_thread`]).
    pub cursor: CursorThread,
    /// It only shows the renderer's frames: no window on its planes.
    pub shows_only: bool,
    /// Its vblanks' source in the loop: removed with the device.
    pub source: Option<RegistrationToken>,
    /// Its own buffers, when its display does not take the renderer's ([`super::copy`]).
    pub shadows: Rc<Shadows>,
}

/// What a device that only shows needs of the renderer's: its GBM, where
/// the frames' buffers are made, and the formats it draws in.
pub(super) struct Share {
    pub gbm: GbmDevice<DrmDeviceFd>,
    pub formats: FormatSet,
}

impl Gpu {
    /// The device's outputs manager over `opened`, its buffers made by
    /// `allocator` (the renderer's device) in `render_formats`; client
    /// buffers go on its planes only when they were made on `import` (the
    /// renderer's render node, which marks the buffers it imports).
    pub fn new(opened: Opened, allocator: Allocator, import: Option<DrmNode>, render_formats: FormatSet) -> Self {
        let Opened { node, fd, drm, gbm, takeover } = opened;
        let shadows = Rc::new(Shadows::default());
        let exporter = Exporter::new(GbmFramebufferExporter::new(gbm.clone(), import), shadows.clone());
        let manager = Manager::new(drm, allocator, exporter, Some(gbm), [Fourcc::Xrgb8888, Fourcc::Argb8888], render_formats);
        let cursor = CursorThread::new(fd.clone());
        let (probing, kept) = (Default::default(), Vec::new());
        Self { node, manager, fd, probing, rescan: false, takeover, kept, cursor, shows_only: false, source: None, shadows }
    }

    /// A device that only shows the renderer's frames: buffers of `share`'s
    /// GBM in LINEAR, imported on this one. The log says how its frames come.
    pub fn showing(opened: Opened, share: &Share) -> Self {
        let formats = linear(&share.formats);
        let count = formats.iter().count();
        let mut gpu = Self::new(opened, allocator(&share.gbm), None, formats);
        gpu.shows_only = true;
        // A display that takes the buffers as they are made to refuse them:
        // how a check sees the way to the CPU copy taken ([`super::heads`]).
        let cpu = std::env::var("NOVA_MULTI_GPU_COPY").is_ok_and(|v| v == "cpu");
        if cpu {
            gpu.shadows.refuse_direct();
        }
        let path = if cpu { "zero-copy refused (NOVA_MULTI_GPU_COPY=cpu)" } else { "zero-copy" };
        let what = "a GPU that only shows: frames drawn on the renderer's GPU, in LINEAR";
        tracing::info!(gpu = %gpu.node, path, formats = count, "{what}");
        gpu
    }
}

/// The formats of `all` in the LINEAR layout: implicit and tiled modifiers
/// mean nothing on another device (wlroots, Mutter and niri keep to these).
fn linear(all: &FormatSet) -> FormatSet {
    all.iter().filter(|f| f.modifier == Modifier::Linear).copied().collect()
}

/// The buffers a device's frames are drawn into: made on the renderer's
/// device, for rendering and for scan-out.
pub(super) fn allocator(gbm: &GbmDevice<DrmDeviceFd>) -> Allocator {
    GbmAllocator::new(gbm.clone(), GbmBufferFlags::RENDERING | GbmBufferFlags::SCANOUT)
}

/// The kernel driver of the DRM device `dev` (`vmwgfx`, `amdgpu`, …).
pub(super) fn driver_of(dev: libc::dev_t) -> Option<String> {
    let link = std::fs::read_link(format!("/sys/dev/char/{}:{}/device/driver", libc::major(dev), libc::minor(dev))).ok()?;
    Some(link.file_name()?.to_string_lossy().into_owned())
}

#[cfg(test)]
mod tests {
    use super::*;

    #[test]
    fn a_device_that_only_shows_takes_linear_buffers() {
        let f = |code, modifier| smithay::backend::allocator::Format { code, modifier };
        let all: FormatSet = [f(Fourcc::Xrgb8888, Modifier::Linear), f(Fourcc::Xrgb8888, Modifier::Invalid), f(Fourcc::Argb8888, Modifier::from(0x0200_0000_0000_0001)), f(Fourcc::Argb8888, Modifier::Linear)]
            .into_iter()
            .collect();
        let kept = linear(&all);
        assert_eq!(kept.iter().count(), 2);
        assert!(kept.iter().all(|f| f.modifier == Modifier::Linear));
    }

    #[test]
    fn a_device_that_is_not_there_has_no_driver() {
        // dev_t 0:0 is never a DRM device's.
        assert_eq!(driver_of(libc::makedev(0, 0)), None);
    }
}
