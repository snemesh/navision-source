// SPDX-License-Identifier: FSL-1.1-ALv2
// Copyright (c) 2026 Sergey Nemesh <snemesh@gmail.com>
//! Whether a drawn frame may go to the screen: its GPU work done where
//! nothing else holds the flip for it, and copied into the display's own
//! buffer where the display scans out a shadow ([`super::copy`]).
//!
//! A frame that is not ready is not queued (#1724): the display would show
//! a shadow as it was, stale or copied in part, or a frame half drawn, and
//! keep it until the next change. It fails as a render does
//! ([`crate::frame::clock::failed`]: tried again after 1, 2, 4… periods),
//! and the try draws it whole: Smithay's damage tracker has already taken
//! the unshown frame into its history.

use super::copy::{Fb, Shadows};
use smithay::backend::{allocator::gbm::GbmBuffer, drm::compositor::PrimarySwapchainElement};

pub(super) mod job;

/// What a drawn frame still needs before the display may show it.
pub(super) trait Pending {
    /// Wait for the frame's GPU work.
    fn wait(&mut self) -> Result<(), String>;
    /// Copy what changed into the display's own buffer.
    fn copy(&mut self) -> Result<(), String>;
}

/// Which of [`Pending`]'s steps a frame needs.
#[derive(Debug, Clone, Copy)]
pub(super) struct Needs {
    /// Nothing holds the flip until the GPU has drawn (`needs_sync()`).
    pub wait: bool,
    /// The display scans out a shadow of the renderer's buffer.
    pub copy: bool,
}

/// Why a drawn frame is not ready.
#[derive(Debug)]
pub(super) enum Unready {
    Wait(String),
    Copy(String),
}

/// A frame that is not shown: its render failed, or it is not ready.
#[derive(Debug)]
pub(super) enum Failure<E> {
    Render(E),
    Unready(Unready),
}

impl std::fmt::Display for Unready {
    fn fmt(&self, f: &mut std::fmt::Formatter<'_>) -> std::fmt::Result {
        match self {
            Unready::Wait(err) => write!(f, "cannot wait for the frame's GPU work: {err}"),
            Unready::Copy(err) => write!(f, "cpu copy: the frame did not reach the display's own buffer: {err}"),
        }
    }
}

impl<E: std::fmt::Debug> std::fmt::Display for Failure<E> {
    fn fmt(&self, f: &mut std::fmt::Formatter<'_>) -> std::fmt::Result {
        match self {
            Failure::Render(err) => write!(f, "render failed: {err:?}"),
            Failure::Unready(why) => why.fmt(f),
        }
    }
}

/// Does what `frame` needs, in order: the copy reads the frame only once
/// the GPU drew it. A step that failed leaves the frame not ready.
pub(super) fn prepare(needs: Needs, frame: &mut impl Pending) -> Result<(), Unready> {
    if needs.wait || needs.copy {
        frame.wait().map_err(Unready::Wait)?;
    }
    if needs.copy {
        frame.copy().map_err(Unready::Copy)?;
    }
    Ok(())
}

/// A frame drawn into the primary plane's swapchain.
pub(super) struct Swapchain<'a> {
    pub frame: &'a PrimarySwapchainElement<GbmBuffer, Fb>,
    pub shadows: Option<&'a Shadows>,
    /// A check made this GPU slow ([`super::slow_gpu`]).
    pub slow: Option<std::time::Duration>,
}

impl Pending for Swapchain<'_> {
    fn wait(&mut self) -> Result<(), String> {
        let at = std::time::Instant::now();
        if let Some(slow) = self.slow {
            std::thread::sleep(slow);
        }
        let waited = self.frame.sync.wait().map_err(|err| format!("{err:?}"));
        tracing::debug!(took_ms = at.elapsed().as_secs_f64() * 1000.0, "gpu wait");
        waited
    }

    fn copy(&mut self) -> Result<(), String> {
        let shadows = self.shadows.ok_or("the display has no buffers of its own")?;
        shadows.copy(self.frame).map(|_| ()).map_err(|err| err.to_string())
    }
}

#[cfg(test)]
mod tests {
    use super::*;

    /// A frame whose steps fail as told, counting what was done.
    #[derive(Default)]
    struct Fake {
        wait_fails: bool,
        copy_fails: bool,
        waited: u32,
        copied: u32,
    }

    impl Pending for Fake {
        fn wait(&mut self) -> Result<(), String> {
            self.waited += 1;
            if self.wait_fails { Err("wait refused".into()) } else { Ok(()) }
        }

        fn copy(&mut self) -> Result<(), String> {
            self.copied += 1;
            if self.copy_fails { Err("map refused".into()) } else { Ok(()) }
        }
    }

    const COPY: Needs = Needs { wait: false, copy: true };
    const SYNC: Needs = Needs { wait: true, copy: false };

    #[test]
    fn a_frame_whose_copy_failed_is_not_ready() {
        // #1724: the copy's failure was only logged and the frame was queued:
        // the display showed its shadow as it was, stale or copied in part.
        let mut frame = Fake { copy_fails: true, ..Default::default() };
        assert!(matches!(prepare(COPY, &mut frame), Err(Unready::Copy(_))));
        assert_eq!((frame.waited, frame.copied), (1, 1), "the copy reads the frame only once the GPU drew it");
    }

    #[test]
    fn a_frame_not_waited_for_is_not_ready() {
        // #1724: on a driver with no fence for the kernel a failed wait sent
        // a frame half drawn; before a copy, a stale shadow.
        for needs in [SYNC, COPY] {
            let mut frame = Fake { wait_fails: true, ..Default::default() };
            assert!(matches!(prepare(needs, &mut frame), Err(Unready::Wait(_))), "{needs:?}");
            assert_eq!(frame.copied, 0, "nothing is copied from a frame not drawn yet");
        }
    }

    #[test]
    fn a_ready_frame_does_only_what_it_needs() {
        for (needs, done) in [(Needs { wait: false, copy: false }, (0, 0)), (SYNC, (1, 0)), (COPY, (1, 1)), (Needs { wait: true, copy: true }, (1, 1))] {
            let mut frame = Fake::default();
            assert!(prepare(needs, &mut frame).is_ok(), "{needs:?}");
            assert_eq!((frame.waited, frame.copied), done, "{needs:?}");
        }
    }
}
