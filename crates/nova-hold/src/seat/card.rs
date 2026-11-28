// SPDX-License-Identifier: FSL-1.1-ALv2
// Copyright (c) 2026 Sergey Nemesh <snemesh@gmail.com>
//! A compositor's GPU file, when it is done with it: what its monitors show
//! stays on screen (`DRM_IOCTL_MODE_CLOSEFB`, Linux 6.8) until the next
//! compositor flips its own frame, instead of going dark with the file.

use drm::control::Device as _;
use std::os::fd::{AsFd, AsRawFd, BorrowedFd};

/// A GPU file for the `drm` crate's queries.
struct Card<'a>(BorrowedFd<'a>);

impl AsFd for Card<'_> {
    fn as_fd(&self) -> BorrowedFd<'_> {
        self.0
    }
}

impl drm::Device for Card<'_> {}
impl drm::control::Device for Card<'_> {}

/// Leave the frame of every lit CRTC of `card` on screen: its framebuffer
/// is closed without turning the plane off. The number left; a frame of
/// another file (or none) is skipped.
pub fn leave_on_screen(card: BorrowedFd) -> usize {
    let card = Card(card);
    let Ok(res) = card.resource_handles() else { return 0 };
    let mut left = 0;
    for &crtc in res.crtcs() {
        let Some(fb) = card.get_crtc(crtc).ok().and_then(|c| c.framebuffer()) else { continue };
        match close_fb(card.0, fb.into()) {
            Ok(()) => left += 1,
            // ENOENT: the frame is another file's, or closed already.
            Err(err) => crate::note::note!("nova-hold: cannot leave the frame of CRTC {crtc:?} on screen: {err}"),
        }
    }
    left
}

/// `DRM_IOCTL_MODE_CLOSEFB`: `_IOWR('d', 0xD0, struct drm_mode_closefb)`.
const CLOSEFB: u64 = iowr(b'd', 0xD0, std::mem::size_of::<CloseFb>());

/// `struct drm_mode_closefb`.
#[repr(C)]
struct CloseFb {
    fb_id: u32,
    pad: u32,
}

const fn iowr(kind: u8, nr: u8, size: usize) -> u64 {
    (3 << 30) | ((size as u64) << 16) | ((kind as u64) << 8) | nr as u64
}

fn close_fb(card: BorrowedFd, fb: drm::control::RawResourceHandle) -> std::io::Result<()> {
    let mut arg = CloseFb { fb_id: fb.into(), pad: 0 };
    // SAFETY: the request takes a pointer to `struct drm_mode_closefb`,
    // which `arg` is, alive for the call.
    let r = unsafe { libc::ioctl(card.as_raw_fd(), CLOSEFB as _, &mut arg as *mut CloseFb) };
    if r == 0 {
        Ok(())
    } else {
        Err(std::io::Error::last_os_error())
    }
}

#[cfg(test)]
mod tests {
    #[test]
    fn closefb_is_the_kernels_request_number() {
        // DRM_IOWR(0xD0, struct drm_mode_closefb) from <drm/drm.h>.
        assert_eq!(super::CLOSEFB, 0xC008_64D0);
    }

    #[test]
    fn a_file_that_is_no_gpu_leaves_nothing() {
        use std::os::fd::AsFd;
        let null = std::fs::File::open("/dev/null").unwrap();
        assert_eq!(super::leave_on_screen(null.as_fd()), 0);
    }
}
