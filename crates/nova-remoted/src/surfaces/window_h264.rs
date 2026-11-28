// SPDX-License-Identifier: FSL-1.1-ALv2
// Copyright (c) 2026 Sergey Nemesh <snemesh@gmail.com>
//! A window's H.264 stream as the daemon keeps it (У3): which stream the region's frames are of,
//! when it closes, and its openh264 encoder — opened, used and destroyed
//! only off the hub's thread.

use crate::video::{
    h264::{self, Frame, Stream},
    jpeg,
};
use nova_remote_protocol::surface::{Rect, SurfaceId, SurfaceUpdate, Tile};
use std::time::{Duration, Instant};

/// How long a window whose encoder failed goes without H.264 (its region
/// goes JPEG meanwhile): the same 30 s as the JPEG detector's.
pub(super) const OFF: Duration = jpeg::DETECTOR_OFF;
/// The streams a connection's `Resend`s may break before H.264 is off for it.
pub(super) const MAX_BROKEN: u8 = 3;

/// A stage of a window's encoder, as the tests' hook sees it.
#[derive(Clone, Copy, Debug, PartialEq, Eq)]
pub(crate) enum H264Stage {
    Open,
    Encode,
    /// Right before the encoder: `Err` is a frame it skips (no output).
    Skip,
    Drop,
}

/// The tests' hook: called on the thread that does a stage, right before it.
pub(crate) type H264Fault = fn(SurfaceId, H264Stage) -> Result<(), String>;

fn stage(fault: Option<H264Fault>, id: SurfaceId, stage: H264Stage) -> Result<(), String> {
    fault.map_or(Ok(()), |f| f(id, stage))
}

/// The openh264 of one stream; destroyed on a blocking thread, wherever
/// what holds it is dropped.
pub(super) struct Enc {
    inner: Option<h264::Encoder>,
    id: SurfaceId,
    fault: Option<H264Fault>,
    /// The time of the stream's first commit: the frames' times count from it.
    since: Instant,
}

impl Drop for Enc {
    fn drop(&mut self) {
        let Some(inner) = self.inner.take() else { return };
        let (id, fault) = (self.id, self.fault);
        let work = move || {
            match nova_panic::catch(|| stage(fault, id, H264Stage::Drop)) {
                Some(Ok(())) => {}
                Some(Err(err)) => tracing::debug!(?id, %err, "remote: the hook of an H.264 encoder's destruction erred"),
                None => tracing::debug!(?id, "remote: the hook of an H.264 encoder's destruction panicked"),
            }
            drop(inner);
        };
        match tokio::runtime::Handle::try_current() {
            Ok(runtime) => drop(runtime.spawn_blocking(work)),
            // No runtime (the daemon going down): nothing else runs here.
            Err(_) => work(),
        }
    }
}

/// The frame of a commit back from its blocking thread.
pub(super) struct Back {
    pub(super) frame: Frame,
    /// The encoder, to stay with the window while its stream lives.
    pub(super) enc: Option<Enc>,
    /// The frame went into the commit, `Tile::H264` its last tile (no
    /// change in the region makes none).
    pub(super) made: bool,
    /// The encoder skipped the frame: no tile, the stream goes on.
    pub(super) skipped: bool,
    /// Why the encoder failed (did not open, erred or panicked).
    pub(super) failed: Option<String>,
}

/// `frame` of the BGRA rows `pixels` (`stride` bytes a row) at `at`, with
/// the stream's encoder `enc` or a new one; on the blocking thread. No
/// tile when the encoder skipped the frame.
pub(super) fn encode(
    id: SurfaceId,
    frame: Frame,
    enc: Option<Enc>,
    fault: Option<H264Fault>,
    pixels: &[u8],
    stride: usize,
    at: Instant,
) -> Result<(Enc, Option<Tile>), String> {
    let work = || -> Result<(Enc, Option<Tile>), String> {
        let mut enc = match enc {
            Some(enc) => enc,
            None => {
                stage(fault, id, H264Stage::Open)?;
                Enc { inner: Some(h264::Encoder::new(frame.rect.w, frame.rect.h)?), id, fault, since: at }
            }
        };
        stage(fault, id, H264Stage::Encode)?;
        let since = at.saturating_duration_since(enc.since);
        let inner = enc.inner.as_mut().ok_or("the H.264 encoder is gone")?;
        let started = Instant::now();
        let out = match stage(fault, id, H264Stage::Skip) {
            Ok(()) => inner.encode(pixels, stride, frame.rect, since)?,
            Err(_) => h264::Encoded { sps: Vec::new(), pps: Vec::new(), data: Vec::new() },
        };
        if out.is_empty() {
            tracing::trace!(?id, seq = frame.seq, took = ?started.elapsed(), "remote: the H.264 encoder skipped a frame");
            return Ok((enc, None));
        }
        let (key, bytes) = (!out.sps.is_empty(), out.sps.len() + out.pps.len() + out.data.len());
        tracing::trace!(?id, seq = frame.seq, key, bytes, took = ?started.elapsed(), "remote: an H.264 frame");
        let (stream, seq, rect) = (frame.stream, frame.seq, frame.rect);
        Ok((enc, Some(Tile::H264 { rect, stream, seq, sps: out.sps, pps: out.pps, data: out.data })))
    };
    nova_panic::catch(work).unwrap_or_else(|| Err(format!("the H.264 encoder panicked on {:?}", frame.rect)))
}

/// The bytes of `tile` if it is an H.264 frame: they go to the pace.
pub(super) fn bytes(tile: &Tile) -> u64 {
    match tile {
        Tile::H264 { sps, pps, data, .. } => (sps.len() + pps.len() + data.len()) as u64,
        _ => 0,
    }
}

/// The H.264 frame thrown out of a commit's `updates`, its bytes with it.
pub(super) fn throw(updates: &mut Result<(Vec<SurfaceUpdate>, u64), String>) {
    if let Ok((updates, total)) = updates {
        for update in updates {
            update.tiles.retain(|tile| {
                *total = total.saturating_sub(bytes(tile));
                !matches!(tile, Tile::H264 { .. })
            });
        }
    }
}

/// A window's H.264: its stream, and its encoder between commits.
#[derive(Default)]
pub(super) struct H264 {
    stream: Stream,
    /// The open stream's number; `None` when closed: the next frame starts
    /// a new stream from a key frame.
    pub(super) live: Option<u32>,
    /// Frames of the open stream, for the log.
    frames: u32,
    /// The open stream's encoder, at home between commits.
    pub(super) enc: Option<Enc>,
    /// No H.264 for the window until then: its encoder failed.
    off_until: Option<Instant>,
    /// The region logged as too big for H.264.
    big: Option<Rect>,
    /// The region's last lossy frame went as H.264: a `Resend` then closes
    /// a stream, it does not stop the JPEG detector.
    pub(super) went: bool,
    /// The serial of the commit whose key frame of the open stream went.
    key_serial: Option<u64>,
    /// The client presented that commit or a later one: a `Resend` then
    /// is no broken stream (the client let its copy go).
    shown: bool,
}

impl H264 {
    pub(super) fn off(&self, at: Instant) -> bool {
        self.off_until.is_some_and(|until| at < until)
    }

    /// Whether detector rectangle `rect` goes as H.264 by its size; a debug
    /// once a region when it does not.
    pub(super) fn fits(&mut self, id: SurfaceId, rect: Rect) -> bool {
        let fits = h264::fits(h264::even(rect));
        if !fits && self.big != Some(rect) {
            tracing::debug!(?id, ?rect, "remote: a video region too big for H.264 (over 3840×2160): it goes as JPEG");
            self.big = Some(rect);
        }
        fits
    }

    /// The frame of a commit of detector rectangle `rect` on memory
    /// `generation`, numbered from the connection's `streams`, and the
    /// encoder that is to make it (`None`: a new stream, a new encoder).
    pub(super) fn next(&mut self, id: SurfaceId, rect: Rect, generation: u64, streams: &mut u32) -> (Frame, Option<Enc>) {
        let frame = self.stream.next(rect, generation, streams);
        if frame.new {
            if let Some(stream) = self.live {
                tracing::debug!(?id, stream, frames = self.frames, reason = "the region moved or the window has new memory", "remote: an H.264 stream closed");
            }
            self.enc = None;
            self.live = Some(frame.stream);
            (self.frames, self.key_serial, self.shown) = (0, None, false);
            let bitrate = h264::bitrate(frame.rect);
            tracing::debug!(?id, rect = ?frame.rect, stream = frame.stream, bitrate, "remote: an H.264 stream opened");
        }
        self.frames += 1;
        (frame, self.enc.take())
    }

    /// The open stream closes for `reason`: the next frame starts a new
    /// one, its encoder is destroyed off the hub. The stream it was, if open.
    pub(super) fn close(&mut self, id: SurfaceId, reason: &str) -> Option<u32> {
        self.stream.close();
        self.enc = None;
        (self.key_serial, self.shown) = (None, false);
        let stream = self.live.take()?;
        tracing::debug!(?id, stream, frames = self.frames, reason, "remote: an H.264 stream closed");
        Some(stream)
    }

    /// `frame` of the open stream goes with commit `serial`; a key marks it.
    pub(super) fn sent(&mut self, frame: Frame, serial: u64) {
        if frame.seq == 0 {
            (self.key_serial, self.shown) = (Some(serial), false);
        }
    }

    /// The encoder skipped `frame`, the stream's last: its `seq` is the next's.
    pub(super) fn skipped(&mut self, frame: Frame) {
        self.stream.skipped(frame);
        self.frames = self.frames.saturating_sub(1);
    }

    /// The client presented commit `serial`.
    pub(super) fn presented(&mut self, serial: u64) {
        if self.live.is_some() && self.key_serial.is_some_and(|key| serial >= key) {
            self.shown = true;
        }
    }

    /// The client presented the open stream's key frame.
    pub(super) fn shown(&self) -> bool {
        self.shown
    }

    /// The encoder failed at `at`: the stream closed, no H.264 for the window for [`OFF`].
    pub(super) fn failed(&mut self, id: SurfaceId, at: Instant) {
        self.close(id, "the encoder failed");
        self.off_until = Some(at + OFF);
    }
}
