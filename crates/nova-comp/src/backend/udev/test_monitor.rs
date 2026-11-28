// SPDX-License-Identifier: FSL-1.1-ALv2
// Copyright (c) 2026 Sergey Nemesh <snemesh@gmail.com>
//! A test monitor (`nova-comp --drm /dev/dri/cardN`): the udev backend on
//! a KMS device of a check's own — vkms, the kernel's virtual display —
//! instead of the seat's monitors. Frames take the real way to the screen:
//! atomic commits, page flips and their vblanks, the cursor and overlay
//! planes, direct scan-out of windows. What the planes made of a frame is
//! read back through vkms's writeback connector ([`read_back`]), so a
//! check sees what a monitor would show, not the scene drawn again.
//!
//! It is nobody's session: the device is opened straight (libseat's `noop`
//! backend, [`seat_allowed`]), never through logind, which would hand it
//! the user's seat; pointer and keyboard are the control socket's virtual
//! ones, never the machine's devices; and nothing of a desktop session
//! starts with it (`main.rs`).

use smithay::{
    backend::drm::DrmDeviceFd,
    reexports::{
        drm::{
            buffer::{Buffer as _, DrmFourcc},
            control::{atomic::AtomicModeReq, connector, crtc, property, AtomicCommitFlags, Device as _},
            ClientCapability, Device as _,
        },
        rustix::{
            event::{poll, PollFd, PollFlags, Timespec},
            fd::{FromRawFd, OwnedFd},
        },
    },
    utils::{Physical, Size},
};

/// How long the writeback may take to come after its commit. vkms composes
/// the planes in software at the next vblank and signals the fence right
/// after — a few milliseconds, tens on a busy runner. A second means the
/// job never ran: the read-back says so instead of waiting on.
const WRITEBACK_WAIT: Timespec = Timespec { tv_sec: 1, tv_nsec: 0 };

/// A test monitor opens its device without a seat: libseat must use its
/// `noop` backend, which opens files as they are. Any other backend would
/// ask logind, and logind would hand over the user's own seat.
pub(super) fn seat_allowed(backend: Option<&str>) -> anyhow::Result<()> {
    match backend {
        Some("noop") => Ok(()),
        other => anyhow::bail!("a test monitor (--drm) opens its device without a seat: run with LIBSEAT_BACKEND=noop, not {other:?}"),
    }
}

/// The device is open and atomic: its writeback connectors become visible
/// (the kernel shows them only to a client that asks), and the log says
/// what it has to test with.
pub(super) fn opened(fd: &DrmDeviceFd) {
    if let Err(err) = fd.set_client_capability(ClientCapability::WritebackConnectors, true) {
        tracing::warn!(%err, "the test monitor has no writeback: scanout cannot read it back");
    }
    let planes = fd.plane_handles().map(|p| p.len()).unwrap_or(0);
    let writeback = writeback_connector(fd).is_some();
    tracing::info!(planes, writeback, "test monitor: a KMS device of a check's own, input from the control socket");
}

/// The first writeback connector of the device.
fn writeback_connector(fd: &DrmDeviceFd) -> Option<connector::Handle> {
    let res = fd.resource_handles().ok()?;
    res.connectors().iter().copied().find(|&c| fd.get_connector(c, false).is_ok_and(|i| i.interface() == connector::Interface::Writeback))
}

/// What `crtc` shows now, composed by the display: a writeback of its
/// planes into a buffer of ours, read as RGBA rows. Blocks until the
/// display wrote it (the next vblank); call it while no frame of ours is
/// queued on `crtc`, or the kernel refuses the commit as busy.
pub(super) fn read_back(fd: &DrmDeviceFd, crtc: crtc::Handle) -> Result<(Size<i32, Physical>, Vec<u8>), String> {
    let conn = writeback_connector(fd).ok_or("this device has no writeback connector (vkms: load it with enable_writeback=1)")?;
    let (w, h) = fd.get_crtc(crtc).map_err(|e| format!("crtc: {e}"))?.mode().ok_or("the monitor is off")?.size();
    let (w, h) = (u32::from(w), u32::from(h));
    let prop = |name: &str| super::takeover::prop(fd, conn, name).map(|p| p.0).ok_or(format!("the writeback connector has no {name}"));
    let (crtc_id, fb_id, fence_ptr) = (prop("CRTC_ID")?, prop("WRITEBACK_FB_ID")?, prop("WRITEBACK_OUT_FENCE_PTR")?);

    let mut buffer = fd.create_dumb_buffer((w, h), DrmFourcc::Xrgb8888, 32).map_err(|e| format!("dumb buffer: {e}"))?;
    let fb = match fd.add_framebuffer(&buffer, 24, 32) {
        Ok(fb) => fb,
        Err(e) => {
            let _ = fd.destroy_dumb_buffer(buffer);
            return Err(format!("framebuffer: {e}"));
        }
    };
    let result = (|| {
        let mut fence: i32 = -1;
        let mut req = AtomicModeReq::new();
        req.add_property(conn, crtc_id, property::Value::CRTC(Some(crtc)));
        req.add_property(conn, fb_id, property::Value::Framebuffer(Some(fb)));
        req.add_property(conn, fence_ptr, property::Value::UnsignedRange(std::ptr::addr_of_mut!(fence) as u64));
        // The first read-back joins the connector to the CRTC: a modeset
        // on vkms, which has no signal to lose. Later ones only hand it a
        // buffer. Blocking: it returns once the commit is on screen.
        fd.atomic_commit(AtomicCommitFlags::ALLOW_MODESET, req).map_err(|e| format!("writeback commit: {e}"))?;
        if fence >= 0 {
            // Safety: the kernel made this file for us in the commit.
            let fence = unsafe { OwnedFd::from_raw_fd(fence) };
            let mut fds = [PollFd::new(&fence, PollFlags::IN)];
            match poll(&mut fds, Some(&WRITEBACK_WAIT)) {
                Ok(0) => return Err(format!("the writeback did not come in {} s", WRITEBACK_WAIT.tv_sec)),
                Ok(_) => {}
                Err(e) => return Err(format!("waiting for the writeback: {e}")),
            }
        }
        let pitch = buffer.pitch() as usize;
        let map = fd.map_dumb_buffer(&mut buffer).map_err(|e| format!("mapping the writeback: {e}"))?;
        Ok((Size::from((w as i32, h as i32)), xrgb_to_rgba(&map, pitch, w as usize, h as usize)))
    })();
    let _ = fd.destroy_framebuffer(fb);
    let _ = fd.destroy_dumb_buffer(buffer);
    result
}

/// XRGB8888 rows (`B G R X` bytes, `pitch` apart) as tight RGBA, opaque.
fn xrgb_to_rgba(src: &[u8], pitch: usize, w: usize, h: usize) -> Vec<u8> {
    let mut out = Vec::with_capacity(w * h * 4);
    for row in src.chunks(pitch).take(h) {
        for px in row[..w * 4].as_chunks::<4>().0 {
            out.extend_from_slice(&[px[2], px[1], px[0], 255]);
        }
    }
    out
}

#[cfg(test)]
mod tests {
    use super::*;

    #[test]
    fn only_the_noop_seat_opens_a_test_monitor() {
        assert!(seat_allowed(Some("noop")).is_ok());
        assert!(seat_allowed(Some("logind")).is_err(), "logind would hand over the user's seat");
        assert!(seat_allowed(None).unwrap_err().to_string().contains("LIBSEAT_BACKEND=noop"));
    }

    #[test]
    fn writeback_rows_become_tight_rgba() {
        // Two pixels a row, a pitch of 12 bytes (4 of padding), two rows.
        let src = [1, 2, 3, 0, 4, 5, 6, 0, 9, 9, 9, 9, 7, 8, 9, 0, 10, 11, 12, 0, 9, 9, 9, 9];
        assert_eq!(xrgb_to_rgba(&src, 12, 2, 2), vec![3, 2, 1, 255, 6, 5, 4, 255, 9, 8, 7, 255, 12, 11, 10, 255]);
    }
}
