// SPDX-License-Identifier: FSL-1.1-ALv2
// Copyright (c) 2026 Sergey Nemesh <snemesh@gmail.com>
//! A window's video region as the daemon keeps it (C3): the detector,
//! and what of the region the client has.

use super::window_h264::H264;
use crate::video::{
    self,
    detect::{Detector, Region},
    jpeg,
};
use nova_remote_protocol::surface::{Rect, SurfaceId};
use std::time::Instant;

/// What a window's video region is (C3): the detector, and what of it the
/// client has.
pub(super) struct Video {
    pub(super) detector: Detector,
    pub(super) size: (u32, u32),
    /// The region the client has as JPEG: drawn again without loss when
    /// it is no longer the region.
    pub(super) lossy: Option<Rect>,
    /// The region as last logged: open, and where.
    pub(super) open: Option<Rect>,
    /// No JPEG for the window until then: its JPEG failed, or its client
    /// asked for it again.
    pub(super) off_until: Option<Instant>,
    /// The time of the last commit or tick: the detector's clock.
    pub(super) clock: Option<Instant>,
    /// The region's pixels as its last JPEG had them (away with a commit
    /// being encoded): a commit that did not change them makes no JPEG.
    pub(super) seen: Option<Box<video::Seen>>,
    /// The quality of the region's last JPEG and its bytes: the next one
    /// goes a step from it ([`video::next_quality`]).
    pub(super) quality: u8,
    pub(super) jpeg_bytes: u64,
    /// The region a commit scrolled over (the detector answered
    /// `Lossless` to its `Moved`), and when it last did: no region while
    /// the detector holds that rectangle and the scroll is within
    /// [`video::detect::MIN_HOT`], so the page goes by moves, not as JPEG
    /// (T62c (1)). A lone move beside a film that plays on (a pan, T62e)
    /// stops it for no longer than that.
    pub(super) scrolled: Option<(Rect, Instant)>,
    /// The region's H.264 stream (У3).
    pub(super) h264: H264,
}

impl Video {
    pub(super) fn new(width: u32, height: u32) -> Self {
        let detector = Detector::new(width, height);
        let (lossy, open, off_until, clock, seen, scrolled) = (None, None, None, None, None, None);
        let (quality, jpeg_bytes, h264) = (jpeg::MAX_QUALITY, 0, H264::default());
        Self { detector, size: (width, height), lossy, open, off_until, clock, seen, quality, jpeg_bytes, scrolled, h264 }
    }

    pub(super) fn off(&self, at: Instant) -> bool {
        self.off_until.is_some_and(|until| at < until)
    }

    /// Whether a commit scrolled over region `rect` within
    /// [`video::detect::MIN_HOT`] of `at`.
    pub(super) fn scrolling(&self, rect: Rect, at: Instant) -> bool {
        self.scrolled.is_some_and(|(r, since)| r == rect && at.saturating_duration_since(since) < video::detect::MIN_HOT)
    }

    /// The detector said `region` of window `id`: logged when it opened,
    /// moved or closed; a scroll over a region forgotten once the detector
    /// holds another.
    pub(super) fn said(&mut self, id: SurfaceId, region: Region) {
        let now = match region {
            Region::Lossy(rect) | Region::Lossless(rect) => Some(rect),
            Region::None => None,
        };
        if self.scrolled.map(|(rect, _)| rect) != now {
            self.scrolled = None;
        }
        match (self.open, now) {
            (was, Some(rect)) if was != Some(rect) => tracing::debug!(?id, ?rect, ?was, "remote: a video region opened: its tiles go as JPEG"),
            (Some(rect), None) => tracing::debug!(?id, ?rect, reason = "still for 3 s", "remote: a video region closed"),
            _ => {}
        }
        self.open = now;
    }

    /// No JPEG for window `id` for [`jpeg::DETECTOR_OFF`] from `at`, for
    /// `reason`; the detector starts anew after.
    pub(super) fn stop(&mut self, id: SurfaceId, at: Instant, reason: &str) {
        if let Some(rect) = self.open.take() {
            tracing::debug!(?id, ?rect, reason, off = ?jpeg::DETECTOR_OFF, "remote: a video region closed");
        }
        self.detector = Detector::new(self.size.0, self.size.1);
        self.scrolled = None;
        self.off_until = Some(at + jpeg::DETECTOR_OFF);
    }
}
