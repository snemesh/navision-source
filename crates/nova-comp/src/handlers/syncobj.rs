// SPDX-License-Identifier: FSL-1.1-ALv2
// Copyright (c) 2026 Sergey Nemesh <snemesh@gmail.com>
//! linux-drm-syncobj-v1 (explicit sync): a GPU client tells when its buffer
//! is drawn (an acquire point) and learns when NovaOS is done with it (a
//! release point), instead of fences hidden in the dmabuf. NVIDIA's driver
//! has no implicit sync, so without this NovaOS could show a window's
//! buffer mid-drawing (#1513). Mesa's Vulkan and Xwayland use it too.
//!
//! Offered only where the kernel driver waits on a syncobj through an
//! eventfd (Smithay's `supports_syncobj_eventfd`, as Mutter checks): the
//! loop then sleeps until the point signals, no polling. The acquire wait
//! is [`super::buffer_ready`]'s; the release point is signalled when the
//! last reference to the buffer goes (Smithay's renderer state, scan-out).
//! The handler itself sits beside linux-dmabuf's ([`super::dmabuf`]).

use smithay::{
    backend::drm::DrmDeviceFd,
    reexports::{
        wayland_protocols::wp::linux_drm_syncobj::v1::server::wp_linux_drm_syncobj_manager_v1::WpLinuxDrmSyncobjManagerV1,
        wayland_server::{DisplayHandle, GlobalDispatch},
    },
    wayland::drm_syncobj::{supports_syncobj_eventfd, DrmSyncobjGlobalData, DrmSyncobjState},
};

/// Whether explicit sync is offered: `NOVA_EXPLICIT_SYNC=0` turns it off
/// (a driver that misbehaves with it), anything else leaves it on.
fn wanted(env: Option<&str>) -> bool {
    env != Some("0")
}

/// The global on `device` (the GPU the compositor draws with), when it is
/// wanted and the kernel driver can wait on syncobjs.
pub(super) fn offer<D>(dh: &DisplayHandle, device: &DrmDeviceFd, driver: Option<&str>) -> Option<DrmSyncobjState>
where
    D: GlobalDispatch<WpLinuxDrmSyncobjManagerV1, DrmSyncobjGlobalData> + 'static,
{
    let driver = driver.unwrap_or("?");
    if !wanted(std::env::var("NOVA_EXPLICIT_SYNC").ok().as_deref()) {
        tracing::info!("linux-drm-syncobj off (NOVA_EXPLICIT_SYNC=0)");
        return None;
    }
    if !supports_syncobj_eventfd(device) {
        tracing::info!(driver, "linux-drm-syncobj not offered: the driver has no syncobj eventfd");
        return None;
    }
    tracing::info!(driver, "linux-drm-syncobj enabled (explicit sync)");
    Some(DrmSyncobjState::new::<D>(dh, device.clone()))
}

#[cfg(test)]
mod tests {
    use super::wanted;

    #[test]
    fn explicit_sync_is_on_unless_turned_off() {
        assert!(wanted(None));
        assert!(wanted(Some("1")));
        assert!(!wanted(Some("0")));
    }
}
