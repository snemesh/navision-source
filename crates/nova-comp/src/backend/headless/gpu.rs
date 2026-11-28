// SPDX-License-Identifier: FSL-1.1-ALv2
// Copyright (c) 2026 Sergey Nemesh <snemesh@gmail.com>
//! Which GPU the headless renderer draws on: the first render node in
//! `/dev/dri`, or Mesa's software rasteriser (llvmpipe) where there is none
//! (a CI runner) or `NOVA_SOFTWARE_RENDER=1` asks for it. Software frames
//! draw the same scene, slower: the checks look at what is drawn and how
//! much, not how fast.
//!
//! The software device shares no buffers with clients unless
//! `NOVA_SOFTWARE_DMABUF=1` asks it to: then llvmpipe takes the linear
//! dmabufs clients make themselves out of memory (udmabuf), and captures
//! draw into them as into a GPU's (`scripts/check-capture` on a runner).

use anyhow::Context;
use smithay::backend::{
    allocator::gbm::GbmDevice,
    egl::{EGLDevice, EGLDisplay},
};
use std::path::PathBuf;

/// The EGL display to render on and the render node behind it: `None` for
/// the software device, which shares no buffers with clients (they draw
/// into shared memory, as a software client does anyway).
pub(super) fn open() -> anyhow::Result<(EGLDisplay, Option<PathBuf>)> {
    if !asked(std::env::var("NOVA_SOFTWARE_RENDER").ok().as_deref()) {
        if let Some(node) = find_render_node() {
            // A node this user may not open (a desk started over SSH, away
            // from the seat that has it) draws on the software device.
            match on_node(&node) {
                Ok(egl) => {
                    tracing::info!(node = %node.display(), "headless GPU renderer ready");
                    return Ok((egl, Some(node)));
                }
                Err(err) => tracing::warn!(node = %node.display(), error = %format!("{err:#}"), "headless: the GPU does not open; software rendering"),
            }
        }
    }
    let device = EGLDevice::enumerate()
        .context("listing EGL devices")?
        .find(EGLDevice::is_software)
        .context("no GPU render node in /dev/dri and no software EGL device (Mesa's llvmpipe)")?;
    // Safety: the device is Mesa's own and lives as long as the process.
    let egl = unsafe { EGLDisplay::new(device) }.context("creating software EGL display")?;
    tracing::info!("headless software renderer ready (llvmpipe)");
    Ok((egl, None))
}

/// An EGL display on render node `node`.
fn on_node(node: &std::path::Path) -> anyhow::Result<EGLDisplay> {
    let file = std::fs::OpenOptions::new().read(true).write(true).open(node).with_context(|| format!("opening {}", node.display()))?;
    let gbm = GbmDevice::new(file).context("creating GBM device")?;
    // Safety: the GBM device outlives the EGL display (moved into it).
    unsafe { EGLDisplay::new(gbm) }.context("creating EGL display")
}

/// The render node `node` opened once more, for explicit sync's syncobjs
/// ([`crate::state::NovaState::init_syncobj`]); `None` if it does not open.
pub(super) fn sync_device(node: &std::path::Path) -> Option<smithay::backend::drm::DrmDeviceFd> {
    let file = std::fs::OpenOptions::new().read(true).write(true).open(node).ok()?;
    Some(smithay::backend::drm::DrmDeviceFd::new(smithay::utils::DeviceFd::from(std::os::fd::OwnedFd::from(file))))
}

/// The software renderer takes client dmabufs: `NOVA_SOFTWARE_DMABUF=1`.
/// Off by default: no client of a desktop without a GPU makes them, and
/// what a check needs stays out of every other run.
pub(super) fn software_dmabuf() -> bool {
    asked(std::env::var("NOVA_SOFTWARE_DMABUF").ok().as_deref())
}

/// A switch of the environment is on with `1` only.
fn asked(var: Option<&str>) -> bool {
    var == Some("1")
}

fn find_render_node() -> Option<PathBuf> {
    let mut nodes: Vec<PathBuf> = std::fs::read_dir("/dev/dri")
        .ok()?
        .filter_map(|e| e.ok().map(|e| e.path()))
        .filter(|p| p.file_name().and_then(|n| n.to_str()).is_some_and(|n| n.starts_with("renderD")))
        .collect();
    nodes.sort();
    nodes.into_iter().next()
}

#[cfg(test)]
mod tests {
    use super::asked;

    #[test]
    fn switches_are_on_only_with_one() {
        assert!(asked(Some("1")));
        assert!(!asked(Some("0")));
        assert!(!asked(Some("")));
        assert!(!asked(None));
    }
}
