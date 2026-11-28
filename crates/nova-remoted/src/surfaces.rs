// SPDX-License-Identifier: FSL-1.1-ALv2
// Copyright (c) 2026 Sergey Nemesh <snemesh@gmail.com>
//! Windows' pixels on their way to the client: each window's shared
//! memory (from the compositor) and its encoder (what the client has, as
//! hashes). A commit is encoded on a blocking thread; the shared memory is
//! handed back to the compositor ([`ToCompositor::Read`]) as soon as the
//! tiles are made, before they cross the network, so the program's next
//! frame is copied while this one travels.
//!
//! What happens to each commit (committed, sent, skipped, presented) goes
//! to the client's [`Pacer`], whose `Allow`s go to the compositor with the
//! `Read`s: a window draws its next frames before the last is presented.

use crate::{
    client::Client,
    hub::Event,
    pace::Path,
    video::{
        self,
        detect::{Change, Region},
        jpeg,
    },
};
use nova_remote_feed::{Mirror, ToCompositor, ToDaemon};
use nova_remote_link::quinn;
use nova_remote_protocol::{
    hello::{Codec, Screen},
    scene::Lenient,
    surface::{self, Rect, SurfaceId, SurfaceUpdate, Tile},
};
use nova_remote_tiles::{Config, Encoder, Frame};
use std::{
    collections::HashMap,
    num::NonZeroUsize,
    os::fd::OwnedFd,
    time::{Instant, SystemTime, UNIX_EPOCH},
};
use tokio::sync::mpsc::UnboundedSender;
pub use pacer::Pacer;
pub(crate) use window_h264::H264Fault;
#[cfg(test)]
pub(crate) use window_h264::H264Stage;
use window_h264::{Back, MAX_BROKEN};
use window_video::Video;

mod pacer;
mod window_h264;
mod window_video;

/// A window as the daemon has it.
struct Window {
    /// Both away on a blocking thread while a commit is encoded.
    mirror: Option<Mirror>,
    encoder: Option<Encoder>,
    opaque: bool,
    /// Grows with every new shared memory of the window: an encoding of an
    /// older one coming back is dropped.
    generation: u64,
    /// The client lost its copy while a commit was being encoded: the
    /// encoder forgets it when it is back.
    forget: bool,
    /// The serial of its last commit: a still video region goes again
    /// under it.
    serial: u64,
    /// A commit that came while a still region was being drawn again,
    /// with its damage and time: encoded when that is back.
    waiting: Option<(u64, Vec<Rect>, Instant)>,
    /// Away for a still region drawn again ([`Surfaces::again`]).
    again: bool,
    video: Video,
}

/// Now as the time of a frame on the wire (`at_us`): microseconds of the
/// daemon's clock; 0 («an older server») only if the clock is before 1970.
pub(crate) fn now_us() -> u64 {
    match SystemTime::now().duration_since(UNIX_EPOCH) {
        Ok(since) => since.as_micros() as u64,
        Err(err) => {
            tracing::warn!(%err, "remote: the clock is before 1970; frames go without their time");
            0
        }
    }
}

/// An encoded commit, back from its thread.
pub struct Done {
    id: SurfaceId,
    serial: u64,
    generation: u64,
    mirror: Mirror,
    encoder: Encoder,
    /// The tiles, and their bytes after compression.
    updates: Result<(Vec<SurfaceUpdate>, u64), String>,
    /// The commit's time, and what it changed for the video detector:
    /// the tiles, and where the encoder found scrolling.
    at: Instant,
    changes: Vec<Change>,
    /// How many of `changes` the lossless encoder measured (the rest: the
    /// region's tiles its JPEG changed, dense by fiat): a scroll is told by these.
    measured: usize,
    moved: Vec<Rect>,
    /// The region that went as JPEG, at what quality and in how many
    /// bytes, or why its JPEG failed (its tiles then went without loss).
    jpeg: Option<Rect>,
    quality: u8,
    jpeg_bytes: u64,
    failed: Option<String>,
    /// The region's pixels as this commit's JPEG had them.
    seen: Option<Box<video::Seen>>,
    /// The region's H.264 frame, when it went as H.264.
    h264: Option<Box<Back>>,
    /// A still region drawn again by the daemon, no commit of the
    /// compositor: nothing to pace, no memory to hand back.
    again: bool,
}

impl std::fmt::Debug for Done {
    fn fmt(&self, f: &mut std::fmt::Formatter<'_>) -> std::fmt::Result {
        write!(f, "Done({:?}, {})", self.id, self.serial)
    }
}

pub struct Surfaces {
    windows: HashMap<SurfaceId, Window>,
    events: UnboundedSender<Event>,
    config: Config,
    generation: u64,
    /// The attached client's pace, and its connection for the path.
    pacer: Option<(Pacer, quinn::Connection)>,
    /// The attached client decodes `Tile::Jpeg`.
    jpeg: bool,
    /// What encodes the JPEG of a region.
    encode_jpeg: jpeg::Encode,
    /// The attached client decodes `Tile::H264`; H.264 is off for it
    /// after [`MAX_BROKEN`] streams broken by its `Resend`s.
    h264: bool,
    h264_off: bool,
    broken_streams: u8,
    /// The number of the next H.264 stream of the connection.
    next_stream: u32,
    /// The tests' hook of the H.264 encoder's stages ([`Surfaces::h264_with`]).
    h264_fault: Option<H264Fault>,
    /// The path the JPEG budget is taken from in the tests, whatever the
    /// client's connection says ([`Surfaces::path_with`]).
    #[cfg(test)]
    path: Option<Path>,
}

impl Surfaces {
    pub fn new(events: UnboundedSender<Event>) -> Self {
        // Half the cores for one commit's compression: the server runs the
        // programs whose windows these are, and the compositor.
        let cores = std::thread::available_parallelism().map_or(1, NonZeroUsize::get);
        let config = Config { threads: NonZeroUsize::new(cores / 2).unwrap_or(NonZeroUsize::MIN), ..Config::default() };
        Self {
            windows: HashMap::new(),
            events,
            config,
            generation: 0,
            pacer: None,
            jpeg: false,
            encode_jpeg: jpeg::encode,
            h264: false,
            h264_off: false,
            broken_streams: 0,
            next_stream: 0,
            h264_fault: None,
            #[cfg(test)]
            path: None,
        }
    }

    /// A new client, or none: the compositor sends every window again.
    pub fn clear(&mut self) {
        self.windows.clear();
        self.pacer = None;
        self.jpeg = false;
        (self.h264, self.h264_off, self.broken_streams, self.next_stream) = (false, false, 0, 0);
    }

    /// The pace of a new client (after [`Surfaces::clear`]) whose screen
    /// refreshes at `refresh_mhz`, on `conn`.
    pub fn pace(&mut self, refresh_mhz: u32, conn: quinn::Connection) {
        let mut pacer = Pacer::new(refresh_mhz);
        pacer.path(Path::from(&conn.stats().path));
        self.pacer = Some((pacer, conn));
    }

    /// The client's screens changed: frames in flight follow the fastest;
    /// the `Allow`s that grew.
    pub fn refresh(&mut self, screens: &[Screen]) -> Vec<ToCompositor> {
        let mhz = refresh_mhz(screens);
        self.paced(|p, now| p.refresh(mhz, now))
    }

    /// When to call [`Surfaces::tick`] with no other event: the pace, or a
    /// video region that will have stood still.
    pub fn wake(&self) -> Option<Instant> {
        // A region gone without loss whose stream lives: ticked until the
        // detector closes it, which closes the stream.
        let still = self.windows.values().filter(|w| w.mirror.is_some()).filter_map(|w| {
            let changed = w.video.detector.changed()?;
            match (w.video.lossy, w.video.h264.live) {
                (Some(_), _) => Some(changed + video::detect::STILL),
                (None, Some(_)) => Some(changed + video::detect::CLOSE),
                (None, None) => None,
            }
        });
        self.pacer.as_ref().and_then(|(pacer, _)| pacer.wake()).into_iter().chain(still).min()
    }

    /// Time passed: what the pace allows now.
    pub fn tick(&mut self) -> Vec<ToCompositor> {
        self.tick_at(Instant::now())
    }

    /// Tell the pacer, if a client is attached, and answer its `Allow`s.
    fn paced(&mut self, f: impl FnOnce(&mut Pacer, Instant) -> Vec<Allow>) -> Vec<ToCompositor> {
        self.pacer.as_mut().map_or_else(Vec::new, |(pacer, _)| to_compositor(f(pacer, Instant::now())))
    }

    /// A window message of the compositor; what to answer it.
    pub fn heard_feed(&mut self, msg: ToDaemon, fd: Option<OwnedFd>, client: Option<&mut Client>) -> Vec<ToCompositor> {
        match msg {
            ToDaemon::Surface { id, width, height, scale, opaque } => {
                let mirror = match fd.map(|fd| Mirror::open(fd, width, height)) {
                    Some(Ok(mirror)) => mirror,
                    Some(Err(err)) => {
                        tracing::warn!(?id, %err, "remote: a window's memory does not map");
                        return Vec::new();
                    }
                    None => {
                        tracing::warn!(?id, "remote: a window came without its memory");
                        return Vec::new();
                    }
                };
                self.generation += 1;
                let encoder = Some(Encoder::new(self.config));
                let video = Video::new(width, height);
                let generation = self.generation;
                let window = Window { mirror: Some(mirror), encoder, opaque, generation, forget: false, serial: 0, waiting: None, again: false, video };
                let old = self.windows.insert(id, window);
                if let Some((pacer, _)) = self.pacer.as_mut() {
                    pacer.surface(id, Instant::now());
                }
                if let Some(client) = client {
                    client.surface(id, surface::ToClient::Size { id, width, height, scale });
                }
                self.unwait(id, old)
            }
            ToDaemon::Commit { id, serial, damage } => {
                // The time the pace held the window before this commit is
                // no pause of its program (T62h).
                if let (Some((pacer, _)), Some(window)) = (self.pacer.as_mut(), self.windows.get_mut(&id)) {
                    if let Some((from, to)) = pacer.held(id) {
                        window.video.detector.held(from, to);
                    }
                }
                let mut out = self.paced(|p, now| p.committed(id, serial, now));
                if let Some(read) = self.commit(id, serial, damage, client.is_some()) {
                    // Not encoded: it will never be sent.
                    out.extend(self.paced(|p, now| p.skipped(id, serial, now)));
                    out.push(read);
                }
                out
            }
            ToDaemon::Gone { id } => {
                let old = self.windows.remove(&id);
                if let Some(client) = client {
                    client.surface(id, surface::ToClient::Gone { id });
                }
                let mut out = self.unwait(id, old);
                out.extend(self.paced(|p, now| p.gone(id, now)));
                out
            }
            _ => Vec::new(),
        }
    }

    /// A commit of `old`, the window `id` was, that waited for a still
    /// region drawn again: never sent, its memory back to the compositor.
    fn unwait(&mut self, id: SurfaceId, old: Option<Window>) -> Vec<ToCompositor> {
        let Some((serial, ..)) = old.and_then(|w| w.waiting) else { return Vec::new() };
        let mut out = self.paced(|p, now| p.skipped(id, serial, now));
        out.push(ToCompositor::Read { id, serial });
        out
    }

    /// The codecs of window pixels the attached client decodes, as its
    /// hello said (`Peer.decodes`): `Tile::Jpeg` goes only to a client
    /// with `Codec::Jpeg` here. None until said, none after [`Surfaces::clear`].
    pub fn decodes(&mut self, codecs: &[Lenient<Codec>]) {
        self.jpeg = codecs.iter().any(|c| c.known() == Some(&Codec::Jpeg));
        self.h264 = codecs.iter().any(|c| c.known() == Some(&Codec::H264));
        for (&id, window) in &mut self.windows {
            window.video.h264.close(id, "the client's codecs changed");
        }
    }

    /// The hook of the H.264 encoder's stages (the tests' failing one).
    #[cfg(test)]
    pub(crate) fn h264_with(&mut self, fault: H264Fault) {
        self.h264_fault = Some(fault);
    }

    /// What encodes the JPEG of a region (the tests' failing one).
    #[cfg(test)]
    pub(crate) fn jpeg_with(&mut self, encode: jpeg::Encode) {
        self.encode_jpeg = encode;
    }

    /// The path every window's JPEG budget is taken from from now on, as
    /// if the client's connection said it, with or without a client's
    /// pace (the tests' channel, T62b (3)).
    #[cfg(test)]
    pub(crate) fn path_with(&mut self, path: Path) {
        self.path = Some(path);
    }

    /// Time passed to `now`: what the pace allows, and each video region
    /// that stood still drawn again without loss (an `Event::Encoded`).
    pub fn tick_at(&mut self, now: Instant) -> Vec<ToCompositor> {
        let still: Vec<SurfaceId> = self
            .windows
            .iter_mut()
            .filter(|(_, w)| w.mirror.is_some() && (w.video.lossy.is_some() || w.video.h264.live.is_some()))
            .filter_map(|(&id, w)| {
                w.video.clock = Some(now);
                let region = w.video.detector.tick(now);
                w.video.said(id, region);
                if region == Region::None {
                    w.video.h264.close(id, "the detector closed the region");
                }
                let lossy = w.video.lossy;
                (lossy.is_some() && !matches!(region, Region::Lossy(rect) if Some(rect) == lossy)).then_some(id)
            })
            .collect();
        for id in still {
            self.again(id);
        }
        let Some((pacer, conn)) = self.pacer.as_mut() else { return Vec::new() };
        pacer.path(Path::from(&conn.stats().path));
        to_compositor(pacer.tick(now))
    }

    /// The video region of `id` is no longer the region: the region again
    /// without loss, with no commit of the compositor. Its memory may
    /// meanwhile take the program's next frame: each tile is hashed before
    /// it is copied, so a tile caught half-written differs from what the
    /// next commit hashes and goes again then.
    fn again(&mut self, id: SurfaceId) {
        let Some(window) = self.windows.get_mut(&id) else { return };
        let (Some(mirror), Some(mut encoder)) = (window.mirror.take(), window.encoder.take()) else { return };
        let Some(rect) = window.video.lossy.take() else {
            window.mirror = Some(mirror);
            window.encoder = Some(encoder);
            return;
        };
        tracing::debug!(?id, ?rect, "remote: a video region stood still: the region again without loss");
        window.again = true;
        window.video.seen = None;
        encoder.forget_rect(rect);
        let (opaque, generation, serial, events) = (window.opaque, window.generation, window.serial, self.events.clone());
        let at = window.video.clock.unwrap_or_else(Instant::now);
        let at_us = now_us();
        tokio::task::spawn_blocking(move || {
            let updates = Frame::new(mirror.width, mirror.height, mirror.width as usize * 4, opaque, mirror.pixels())
                .and_then(|frame| encoder.encode(&frame, &[rect]))
                .map(|commit| {
                    let bytes = commit.stats.bytes;
                    let mut updates = commit.updates(id, serial);
                    updates.iter_mut().for_each(|u| u.at_us = at_us);
                    (updates, bytes)
                })
                .map_err(|e| e.to_string());
            let (changes, measured, moved, jpeg, quality, jpeg_bytes, failed, seen) = (Vec::new(), 0, Vec::new(), None, 0, 0, None, None);
            let (h264, again) = (None, true);
            let done =
                Done { id, serial, generation, mirror, encoder, updates, at, changes, measured, moved, jpeg, quality, jpeg_bytes, failed, seen, h264, again };
            let _ = events.send(Event::Encoded(done));
        });
    }

    /// The bytes a window's frame may take on the client's path now
    /// ([`video::frame_budget`] shared by the windows with a region as
    /// JPEG); no limit with no path known.
    fn budget(&self) -> u64 {
        let paced = self.pacer.as_ref().map(|(pacer, _)| (pacer.path, pacer.pace.frames()));
        #[cfg(test)]
        let paced = self.path.map(|path| (path, paced.map_or_else(|| crate::pace::frames(path.min_rtt, 0), |(_, frames)| frames))).or(paced);
        // One congestion window for the connection: shared by the windows
        // whose region goes as JPEG (T62c (2)).
        let films = self.windows.values().filter(|w| w.video.lossy.is_some()).count().max(1) as u64;
        paced.map_or(u64::MAX, |(path, frames)| (video::frame_budget(path, frames) / films).max(1))
    }

    /// [`Surfaces::commit_at`] now.
    fn commit(&mut self, id: SurfaceId, serial: u64, damage: Vec<Rect>, attached: bool) -> Option<ToCompositor> {
        self.commit_at(id, serial, damage, attached, Instant::now())
    }

    /// Encode commit `serial` of `id`, made at `at`, on a blocking thread,
    /// or hand the memory straight back when there is nobody to send it to.
    /// Its video region, if the window has one, goes as H.264 or JPEG.
    pub(crate) fn commit_at(&mut self, id: SurfaceId, serial: u64, damage: Vec<Rect>, attached: bool, at: Instant) -> Option<ToCompositor> {
        let read = Some(ToCompositor::Read { id, serial });
        let budget = self.budget();
        let Some(window) = self.windows.get_mut(&id).filter(|_| attached) else {
            tracing::debug!(?id, serial, attached, "remote: a commit not encoded (no client, or a window without memory)");
            return read;
        };
        let (Some(mirror), Some(mut encoder)) = (window.mirror.take(), window.encoder.take()) else {
            if window.again && window.waiting.is_none() {
                // Away for a still region drawn again: this one waits.
                window.waiting = Some((serial, damage, at));
                return None;
            }
            // The compositor sends a window's next commit only after this
            // one's `Read`: one in flight means a confused compositor.
            tracing::warn!(?id, serial, "remote: a commit while the last one is still being encoded");
            return read;
        };
        window.serial = serial;
        let video = &mut window.video;
        video.clock = Some(at);
        // The region, and whether the detector's answer closes its stream.
        let (region, why, closes) = if (self.jpeg || self.h264) && !video.off(at) {
            let region = video.detector.tick(at);
            video.said(id, region);
            match region {
                Region::Lossy(rect) if !video.scrolling(rect, at) => (Some(rect), "", false),
                Region::Lossy(_) => (None, "a commit scrolled over it", true),
                Region::Lossless(_) => (None, "it stood still", false),
                Region::None => (None, "the detector closed it", true),
            }
        } else {
            (None, "the detector is off for the window", true)
        };
        // H.264 when the client decodes it, it is on and the region fits
        // it; else JPEG when the client decodes that; else no region.
        let h264_on = self.h264 && !self.h264_off && !video.h264.off(at);
        let as_h264 = region.map(|rect| h264_on && video.h264.fits(id, rect));
        if closes || as_h264 == Some(false) {
            video.h264.close(id, if closes { why } else { "the region goes without H.264" });
        }
        let region = region.filter(|_| as_h264 == Some(true) || self.jpeg);
        let (jpeg, redraw) = match video.lossy {
            Some(rect) if Some(rect) != region => {
                // The client has a JPEG where the region was: that again
                // without loss, the region as JPEG from the next commit.
                let why = if region.is_some() { "the region moved" } else { why };
                tracing::debug!(?id, serial, ?rect, ?region, why, "remote: a video region is no longer there: it goes again without loss");
                video.lossy = None;
                video.seen = None;
                encoder.forget_rect(rect);
                (None, Some(rect))
            }
            _ => (region.filter(|r| damage.iter().any(|d| video::crosses(d, r))), None),
        };
        let h264 = jpeg.filter(|_| as_h264 == Some(true)).map(|rect| video.h264.next(id, rect, window.generation, &mut self.next_stream));
        let quality = video::next_quality(video.quality, video.jpeg_bytes, budget);
        let mut seen = video.seen.take();
        let (opaque, generation, events) = (window.opaque, window.generation, self.events.clone());
        let (encode, threads, fault) = (self.encode_jpeg, self.config.threads.get(), self.h264_fault);
        // The commit's time, as it came: the encoding takes its own.
        let at_us = now_us();
        tokio::task::spawn_blocking(move || {
            let stride = mirror.width as usize * 4;
            let (mut tiles, mut failed, mut fed, mut made) = (Vec::new(), None, Vec::new(), None);
            // What goes lossy: the region, or the even rectangle of its H.264.
            let (mut back, mut cut) = (None, jpeg);
            if let Some(rect) = jpeg {
                // Tiles of the region the commit did not change make no
                // frame and tell the detector nothing.
                let changed = video::changed_tiles(mirror.pixels(), stride, rect, &mut seen);
                let lossy = match h264 {
                    Some((frame, enc)) => {
                        let mut b = Back { frame, enc, made: false, skipped: false, failed: None };
                        let made = if changed.is_empty() {
                            Ok(Vec::new())
                        } else {
                            match window_h264::encode(id, frame, b.enc.take(), fault, mirror.pixels(), stride, at) {
                                Ok((enc, Some(tile))) => {
                                    (b.enc, b.made, cut) = (Some(enc), true, Some(frame.rect));
                                    Ok(vec![tile])
                                }
                                Ok((enc, None)) => {
                                    // Skipped: as if nothing changed, but the
                                    // client has not seen this picture.
                                    (b.enc, b.skipped, seen) = (Some(enc), true, None);
                                    Ok(Vec::new())
                                }
                                Err(err) => {
                                    b.failed = Some(err.clone());
                                    Err(err)
                                }
                            }
                        };
                        back = Some(b);
                        made
                    }
                    None if changed.is_empty() => Ok(Vec::new()),
                    None => video::encode_region(encode, mirror.pixels(), stride, rect, threads, quality),
                };
                match lossy {
                    Ok(t) if t.is_empty() => {}
                    Ok(t) => (tiles, fed, made) = (t, changed, Some(rect)),
                    Err(err) => {
                        // The region without loss: what the client had
                        // of it may be a lossy frame of an earlier commit.
                        failed = back.is_none().then_some(err);
                        seen = None;
                        encoder.forget_rect(rect);
                        cut = None;
                    }
                }
            }
            let mut lossless: Vec<Rect> = match (cut, jpeg) {
                (Some(cut), _) => damage.iter().flat_map(|&d| video::outside(d, cut)).collect(),
                (None, Some(rect)) => damage.iter().copied().chain([rect]).collect(),
                (None, None) => damage.clone(),
            };
            lossless.extend(redraw);
            // A region drawn again is what the client had seen, not a
            // change of the program: the detector does not hear it.
            let heard: Vec<Rect> = match redraw {
                Some(rect) => damage.iter().flat_map(|&d| video::outside(d, rect)).collect(),
                None => damage.clone(),
            };
            let jpeg = made;
            let jpeg_bytes: u64 = tiles.iter().map(|t| if let Tile::Jpeg { data, .. } = t { data.len() as u64 } else { 0 }).sum();
            let h264_bytes: u64 = tiles.iter().map(window_h264::bytes).sum();
            let (mut changes, mut moved, mut measured) = (Vec::new(), Vec::new(), 0);
            let updates = Frame::new(mirror.width, mirror.height, stride, opaque, mirror.pixels())
                .and_then(|frame| encoder.encode(&frame, &lossless))
                .map(|mut commit| {
                    tracing::trace!(?id, serial, stats = ?commit.stats, "remote: encoded");
                    (changes, moved) = video::changes(&commit.batches.concat(), &heard);
                    measured = changes.len();
                    changes.extend(fed);
                    let bytes = commit.stats.bytes + jpeg_bytes + h264_bytes;
                    for tile in tiles {
                        // Each strip its own update: it fits a batch; the
                        // H.264 frame, alone, the last.
                        commit.batches.push(vec![tile]);
                    }
                    let mut updates = commit.updates(id, serial);
                    updates.iter_mut().for_each(|u| u.at_us = at_us);
                    (updates, bytes)
                })
                .map_err(|e| e.to_string());
            let (h264, again) = (back.map(Box::new), false);
            let done =
                Done { id, serial, generation, mirror, encoder, updates, at, changes, measured, moved, jpeg, quality, jpeg_bytes, failed, seen, h264, again };
            let _ = events.send(Event::Encoded(done));
        });
        None
    }

    /// An encoded commit is back: its tiles to the client, the memory back
    /// to the compositor.
    pub fn encoded(&mut self, done: Done, client: Option<&mut Client>) -> Vec<ToCompositor> {
        let Done {
            id, serial, generation, mirror, encoder, mut updates, at, changes, measured, moved, mut jpeg, quality, jpeg_bytes, failed, seen, h264, again,
        } = done;
        let attached = client.is_some();
        let mut sent = None;
        let mut waiting = None;
        if let Some(window) = self.windows.get_mut(&id).filter(|w| w.generation == generation) {
            let mut encoder = encoder;
            if std::mem::take(&mut window.forget) {
                encoder.forget();
            }
            window.mirror = Some(mirror);
            window.encoder = Some(encoder);
            window.again = false;
            waiting = window.waiting.take();
            let video = &mut window.video;
            // The H.264 frame of the commit that is to go.
            let mut frame = None;
            if let Some(Back { frame: made_frame, enc, made, skipped, failed }) = h264.map(|back| *back) {
                if let Some(err) = failed {
                    let (rect, off) = (made_frame.rect, window_h264::OFF);
                    tracing::warn!(?id, serial, ?rect, %err, ?off, "remote: a video region's H.264 encoder failed: the region goes without loss, then as JPEG");
                    video.h264.failed(id, at);
                    video.lossy = None;
                } else if video.h264.live != Some(made_frame.stream) {
                    // Closed while it was encoded: the encoder goes with it.
                    if made {
                        window_h264::throw(&mut updates);
                        jpeg = None;
                        let (stream, seq) = (made_frame.stream, made_frame.seq);
                        tracing::debug!(?id, serial, stream, seq, "remote: a frame of a closed H.264 stream thrown away");
                    }
                } else if made {
                    video.h264.enc = enc;
                    video.h264.sent(made_frame, serial);
                    frame = Some(made_frame);
                } else if skipped {
                    video.h264.enc = enc;
                    video.h264.skipped(made_frame);
                } else {
                    video.h264.close(id, "the commit changed nothing in the region: no frame made");
                }
            }
            if let Some(err) = &failed {
                tracing::warn!(?id, serial, %err, off = ?jpeg::DETECTOR_OFF, "remote: a video region's JPEG failed: its tiles go without loss");
                video.lossy = None;
                video.stop(id, at, "its JPEG failed");
            } else if !again {
                if jpeg.is_some() {
                    video.lossy = jpeg;
                    (video.quality, video.jpeg_bytes) = (quality, jpeg_bytes);
                    video.h264.went = frame.is_some();
                }
                if (self.jpeg || self.h264) && !video.off(at) {
                    let scrolls = video.detector.scrolls(&changes[..measured.min(changes.len())], &moved);
                    let region = video.detector.commit(at, &changes, scrolls);
                    video.said(id, region);
                    if let (Region::Lossless(rect), true) = (region, scrolls) {
                        tracing::debug!(?id, serial, ?rect, ?moved, "remote: a commit scrolled over the video region: no region while the scroll goes on");
                        video.scrolled = Some((rect, at));
                        video.h264.close(id, "a commit scrolled over the region");
                    }
                    if region == Region::None {
                        video.h264.close(id, "the detector closed the region");
                    }
                }
            }
            video.seen = seen.filter(|_| video.lossy.is_some());
            match (updates, client) {
                (Ok((updates, bytes)), Some(client)) => {
                    updates.into_iter().for_each(|u| client.surface(id, surface::ToClient::Update(u)));
                    sent = Some(bytes);
                }
                (Err(err), _) => tracing::warn!(?id, serial, %err, "remote: a commit did not encode"),
                (Ok(_), None) => {}
            }
            if frame.is_some() && sent.is_none() {
                // Its decoder must see every frame of the chain.
                video.h264.close(id, "a frame of it did not go to the client");
            }
        }
        let mut out = Vec::new();
        if again {
            // The region drawn again holds the link as a commit does.
            if let Some(bytes) = sent {
                out = self.paced(|p, now| p.sent(id, serial, bytes, now));
            }
        } else {
            out = match sent {
                Some(bytes) => self.paced(|p, now| p.sent(id, serial, bytes, now)),
                // Its window gone or with new memory, no client, or an error:
                // this commit never goes.
                None => self.paced(|p, now| p.skipped(id, serial, now)),
            };
            out.push(ToCompositor::Read { id, serial });
        }
        if let Some((serial, damage, at)) = waiting {
            if let Some(read) = self.commit_at(id, serial, damage, attached, at) {
                out.extend(self.paced(|p, now| p.skipped(id, serial, now)));
                out.push(read);
            }
        }
        out
    }

    /// What the client said of a window that the encoder or the pace must
    /// know: it lost its copy, or it presented a commit; the `Allow`s that
    /// grew.
    pub fn heard_client(&mut self, msg: &surface::ToServer) -> Vec<ToCompositor> {
        match *msg {
            surface::ToServer::Resend { id } => {
                if let Some(window) = self.windows.get_mut(&id) {
                    match window.encoder.as_mut() {
                        Some(encoder) => encoder.forget(),
                        None => window.forget = true,
                    }
                    let video = &mut window.video;
                    let shown = video.h264.shown();
                    if let Some(stream) = video.h264.close(id, "the client asked for the window again (Resend)") {
                        // A new stream from a key frame, the region and the
                        // detector stay on; broken, if its key was not shown.
                        video.lossy = None;
                        video.seen = None;
                        if shown {
                            return Vec::new();
                        }
                        self.broken_streams = self.broken_streams.saturating_add(1);
                        let broken = self.broken_streams;
                        tracing::info!(?id, stream, broken, "remote: a Resend broke the window's H.264 stream: a new one from a key frame");
                        if broken >= MAX_BROKEN && !self.h264_off {
                            self.h264_off = true;
                            tracing::info!(broken, "remote: H.264 off for the connection after its streams broke: video regions go as JPEG");
                        }
                    } else if !video.h264.went && (video.open.is_some() || video.lossy.is_some()) {
                        // A JPEG it could not read would come again with every
                        // commit: no region for the window for a while.
                        video.lossy = None;
                        video.seen = None;
                        let at = video.clock.unwrap_or_else(Instant::now);
                        video.stop(id, at, "the client asked for the window again (Resend)");
                    }
                }
                Vec::new()
            }
            surface::ToServer::Presented { id, serial } => {
                if let Some(window) = self.windows.get_mut(&id) {
                    window.video.h264.presented(serial);
                }
                if let Some((pacer, conn)) = self.pacer.as_mut() {
                    pacer.path(Path::from(&conn.stats().path));
                }
                self.paced(|p, now| p.presented(id, serial, now))
            }
            _ => Vec::new(),
        }
    }
}

/// The refresh frames are paced by: the fastest of the client's screens
/// (millihertz, 0 when none says).
pub fn refresh_mhz(screens: &[Screen]) -> u32 {
    screens.iter().map(|s| s.refresh_mhz).max().unwrap_or(0)
}

fn to_compositor(allows: Vec<Allow>) -> Vec<ToCompositor> {
    allows.into_iter().map(|Allow { id, up_to }| ToCompositor::Allow { id, up_to }).collect()
}

/// What the pace lets window `id` commit: serials up to `up_to`; the hub
/// sends it to the compositor as `ToCompositor::Allow`.
#[derive(Clone, Copy, Debug, PartialEq, Eq)]
pub struct Allow {
    pub id: SurfaceId,
    pub up_to: u64,
}

#[cfg(test)]
mod tests {
    use super::*;
    use crate::pace::{self, Lane, Path};
    use std::{
        collections::HashMap,
        sync::{Arc, Mutex},
        time::{Duration, Instant},
    };
    use tracing::Level;

    const KIB: u64 = 1 << 10;
    const MIB: u64 = 1 << 20;
    /// A window whose id stands out in the log.
    const W: SurfaceId = SurfaceId(4242);

    fn ms(n: u64) -> Duration {
        Duration::from_millis(n)
    }

    fn pacer(rtt: Duration) -> Pacer {
        let mut p = Pacer::new(60_000);
        p.path(Path { rtt, min_rtt: rtt, cwnd: 1 << 20 });
        p
    }

    /// The compositor described `ids` to the pacer (`ToDaemon::Surface`):
    /// only then do their commits count (T16b).
    fn described(p: &mut Pacer, ids: &[SurfaceId], now: Instant) {
        for &id in ids {
            p.surface(id, now);
        }
    }

    /// What the compositor was allowed, per window.
    #[derive(Default)]
    struct Comp(HashMap<SurfaceId, u64>);

    impl Comp {
        fn hear(&mut self, allows: Vec<Allow>) {
            for a in allows {
                let was = self.0.entry(a.id).or_default();
                assert!(a.up_to > *was, "an Allow that does not raise up_to ({} after {}) for {:?}", a.up_to, was, a.id);
                *was = a.up_to;
            }
        }

        fn of(&self, id: SurfaceId) -> u64 {
            self.0.get(&id).copied().unwrap_or(0)
        }
    }

    /// The window draws whenever it may, 17 ms a frame (T68: at most one
    /// `Allow` a 60 Hz Mac frame), and the client presents nothing: how
    /// many frames go ahead of the first `Presented`.
    fn ahead(p: &mut Pacer, c: &mut Comp, t0: Instant) -> u64 {
        described(p, &[W], t0);
        let mut serial = 0;
        // The first commit goes by the compositor's old rule: nothing sent yet.
        while serial == 0 || serial < c.of(W) {
            serial += 1;
            assert!(serial < 100, "the window is allowed on and on with nothing presented");
            let now = t0 + ms(17 * serial);
            c.hear(p.committed(W, serial, now));
            c.hear(p.sent(W, serial, KIB, now));
        }
        serial
    }

    #[test]
    fn allow_ahead_by_rtt() {
        let t0 = Instant::now();
        for (rtt, want) in [(0, 2), (30, 4), (80, 7)] {
            assert_eq!(pace::frames(ms(rtt), 60_000), want as u32);
            let (mut p, mut c) = (pacer(ms(rtt)), Comp::default());
            let went = ahead(&mut p, &mut c, t0);
            assert_eq!(went, want, "RTT {rtt} ms at 60 Hz: {went} frames in flight before the first Presented, want {want} (pace::frames)");
            c.hear(p.presented(W, 1, t0 + ms(17 * (went + 1) + rtt)));
            assert_eq!(c.of(W), want + 1, "RTT {rtt} ms: frame 1 presented, the window may draw one more");
        }
        // From the least RTT: a queue in the network does not raise it.
        let (mut p, mut c) = (Pacer::new(60_000), Comp::default());
        p.path(Path { rtt: ms(200), min_rtt: ms(30), cwnd: 1 << 20 });
        assert_eq!(ahead(&mut p, &mut c, t0), 4, "RTT 200 ms, least 30 ms: frames from the least RTT");
    }

    #[test]
    fn big_frame_goes() {
        let t0 = Instant::now();
        let b = SurfaceId(4243);
        let (mut p, mut c) = (pacer(Duration::ZERO), Comp::default());
        described(&mut p, &[W, b], t0);
        assert_eq!(pace::FLOOR, 256 * KIB);
        // A's frames are 16 budgets each.
        c.hear(p.committed(W, 1, t0));
        c.hear(p.sent(W, 1, 4 * MIB, t0));
        c.hear(p.presented(W, 1, t0 + ms(5)));
        assert!(c.of(W) >= 2, "nothing in flight: A's next frame goes, though bigger than the whole budget");
        // Long after (the budget follows what was presented in the last
        // least RTT and Mac frame: back at the floor), A draws 2.
        let later = t0 + ms(100);
        c.hear(p.committed(W, 2, later));
        c.hear(p.sent(W, 2, 4 * MIB, later + ms(1)));
        assert_eq!(c.of(W), 2, "one frame of 16 budgets in flight: no second one");
        // B's first frame went by the old rule; A fills the budget, so B
        // gets no second while its first is in flight...
        c.hear(p.committed(b, 1, later + ms(2)));
        c.hear(p.sent(b, 1, KIB, later + ms(2)));
        assert_eq!(c.of(b), 0, "A's big frame fills the budget: B waits for room");
        // ...but once it is presented B has nothing in flight and goes on.
        c.hear(p.presented(b, 1, later + ms(5)));
        assert_eq!(c.of(b), 2, "B has nothing in flight: its frame goes while A's still fill the budget");
        c.hear(p.presented(W, 2, later + ms(6)));
        assert_eq!(c.of(W), 3);
    }

    #[test]
    fn no_allow_old_rule() {
        let t0 = Instant::now();
        let other = SurfaceId(4243);
        let (mut p, mut c) = (pacer(ms(30)), Comp::default());
        // Nothing heard of a window: nothing said of it. The compositor
        // keeps its old rule for it, and the hub sleeps.
        c.hear(p.tick(t0));
        c.hear(p.presented(W, 1, t0));
        assert!(c.0.is_empty(), "Allow for a window that committed nothing: {:?}", c.0);
        assert_eq!(p.wake(), None, "nothing waits: the hub is woken for nothing");
        described(&mut p, &[W, other], t0);
        // The first Allow comes after the first commit (the old rule's frame).
        c.hear(p.committed(W, 1, t0 + ms(1)));
        assert_eq!(c.of(W), 2, "after its first commit the window is allowed its second");
        // Events of other windows and ticks repeat nothing (`Comp::hear`).
        c.hear(p.committed(other, 1, t0 + ms(2)));
        c.hear(p.presented(other, 1, t0 + ms(40)));
        c.hear(p.tick(t0 + ms(50)));
        // A window gone is not allowed again.
        c.hear(p.gone(W, t0 + ms(60)));
        let before = c.of(W);
        c.hear(p.presented(W, 1, t0 + ms(70)));
        c.hear(p.committed(other, 2, t0 + ms(71)));
        c.hear(p.presented(other, 2, t0 + ms(100)));
        c.hear(p.tick(t0 + ms(2000)));
        assert_eq!(c.of(W), before, "an Allow for a window that is gone");
        // A new connection: the compositor's serials go on from 1200.
        let (mut p, mut c) = (pacer(ms(30)), Comp::default());
        described(&mut p, &[W], t0);
        c.hear(p.committed(W, 1200, t0));
        assert_eq!(c.of(W), 1201, "first commit 1200 on a new connection: Allow{{up_to: 1201}}, not 'up to 1', or the window stands");
    }

    #[test]
    fn presented_asks_every_waiting_window_again() {
        let t0 = Instant::now();
        let (b, d) = (SurfaceId(4243), SurfaceId(4244));
        let (mut p, mut c) = (pacer(Duration::ZERO), Comp::default());
        described(&mut p, &[W, b, d], t0);
        for id in [b, d] {
            c.hear(p.committed(id, 1, t0));
            c.hear(p.sent(id, 1, 4 * MIB, t0));
        }
        c.hear(p.committed(W, 1, t0 + ms(1)));
        c.hear(p.sent(W, 1, KIB, t0 + ms(1)));
        assert_eq!(c.of(W), 0, "B and D fill the budget: A waits for room");
        c.hear(p.presented(b, 1, t0 + ms(5)));
        c.hear(p.presented(d, 1, t0 + ms(5)));
        assert_eq!(c.of(W), 2, "B's and D's Presented freed the room, but A (whose own Presented has not come) was not asked again");
    }

    #[test]
    fn skipped_frame_does_not_stop_the_window() {
        let t0 = Instant::now();
        let b = SurfaceId(4243);
        let (mut p, mut c) = (pacer(Duration::ZERO), Comp::default());
        described(&mut p, &[W, b], t0);
        c.hear(p.committed(b, 1, t0));
        c.hear(p.sent(b, 1, 4 * MIB, t0));
        // A's only frame in flight is never sent (hidden): no Presented
        // will come for it, and B's big frame holds the budget.
        c.hear(p.committed(W, 1, t0 + ms(1)));
        assert_eq!(c.of(W), 0, "B fills the budget");
        c.hear(p.skipped(W, 1, t0 + ms(2)));
        assert_eq!(c.of(W), 2, "hidden window: its only frame skipped, nothing in flight, yet no Allow — it stands for good");
        // Its encoding of 2 fails the same way.
        // A Mac frame later (T68: one Allow a period).
        c.hear(p.committed(W, 2, t0 + ms(20)));
        c.hear(p.skipped(W, 2, t0 + ms(21)));
        assert_eq!(c.of(W), 3, "encoding of 2 failed: no Allow for 3");
    }

    #[test]
    fn sent_asks_waiting_windows_again() {
        let t0 = Instant::now();
        let b = SurfaceId(4243);
        let later = t0 + ms(200);
        let (mut p, mut c) = (pacer(Duration::ZERO), Comp::default());
        described(&mut p, &[W, b], t0);
        // A drew a big frame long ago; its frame 2, being encoded, counts as
        // big as that until it is sent.
        c.hear(p.committed(W, 1, t0));
        c.hear(p.sent(W, 1, 4 * MIB, t0));
        c.hear(p.presented(W, 1, t0 + ms(1)));
        c.hear(p.committed(W, 2, later));
        c.hear(p.committed(b, 1, later));
        c.hear(p.sent(b, 1, KIB, later));
        assert_eq!(c.of(b), 0, "A's frame 2 is taken as big as 1: B waits");
        c.hear(p.sent(W, 2, KIB, later + ms(1)));
        assert_eq!(c.of(b), 2, "A's frame 2 was sent small: room for B, but B was not asked again after sent");
    }

    #[test]
    fn gone_window_frees_its_budget() {
        let t0 = Instant::now();
        let (x, y) = (SurfaceId(4243), SurfaceId(4244));
        let (mut p, mut c) = (pacer(Duration::ZERO), Comp::default());
        described(&mut p, &[W, x, y], t0);
        for id in [x, y] {
            c.hear(p.committed(id, 1, t0));
            c.hear(p.sent(id, 1, 4 * MIB, t0));
        }
        c.hear(p.committed(W, 1, t0 + ms(1)));
        c.hear(p.sent(W, 1, KIB, t0 + ms(1)));
        assert_eq!(c.of(W), 0);
        // X closed, Y draws a scene from now on: their pixels in flight
        // will never be presented.
        c.hear(p.gone(x, t0 + ms(2)));
        c.hear(p.gone(y, t0 + ms(2)));
        c.hear(p.tick(t0 + ms(3)));
        assert_eq!(c.of(W), 2, "the frames of gone windows still hold the budget: A waits for good");
        let (ox, oy) = (c.of(x), c.of(y));
        c.hear(p.presented(W, 1, t0 + ms(5)));
        assert_eq!((c.of(x), c.of(y)), (ox, oy), "an Allow for a window that is gone");
    }

    // ---- T16b: the Mac's real screen, commits of the old client, one pass ----

    /// `W` commits on as long as it is allowed, from `serial`, 9 ms a frame
    /// after `t` (T68: one `Allow` a 120 Hz Mac frame), with nothing
    /// presented: the last serial it committed.
    fn on_while_allowed(p: &mut Pacer, c: &mut Comp, mut serial: u64, t: Instant) -> u64 {
        let from = serial;
        while serial < c.of(W) {
            serial += 1;
            assert!(serial < 200, "the window is allowed on and on with nothing presented");
            let now = t + ms(9 * (serial - from));
            c.hear(p.committed(W, serial, now));
            c.hear(p.sent(W, serial, KIB, now));
        }
        serial
    }

    #[test]
    fn pace_by_the_fastest_screen() {
        let screen = |mhz| Screen { id: "mac".into(), width: 1512, height: 982, scale: 2.0, refresh_mhz: mhz, primary: true };
        assert_eq!(refresh_mhz(&[]), 0, "no screens: unknown");
        assert_eq!(refresh_mhz(&[screen(60_000)]), 60_000);
        assert_eq!(refresh_mhz(&[screen(0), screen(120_000), screen(60_000)]), 120_000, "frames are counted by the fastest screen of the session");
    }

    #[test]
    fn unknown_refresh_paces_as_60hz() {
        // The Mac client says 0 (unknown). Measured (05-stage0/t16): 2 frames
        // in flight at least RTT 81 ms, the window at ~21 frames a second.
        let t0 = Instant::now();
        let (mut p, mut c) = (Pacer::new(0), Comp::default());
        p.path(Path { rtt: ms(80), min_rtt: ms(80), cwnd: 1 << 20 });
        let went = ahead(&mut p, &mut c, t0);
        let want = u64::from(pace::frames(ms(80), 60_000));
        assert_eq!(went, want, "refresh unknown (0), least RTT 80 ms: {went} frames in flight, want those of 60 Hz ({want})");
    }

    #[test]
    fn refresh_follows_the_mac_screen() {
        let t0 = Instant::now();
        let (mut p, mut c) = (pacer(ms(80)), Comp::default());
        let went = ahead(&mut p, &mut c, t0);
        assert_eq!(went, 7, "80 ms at 60 Hz");
        // The window went over to the Mac's 120 Hz screen. Nothing is
        // presented yet, so no other event asks the waiting window again.
        // T68: times after `ahead`'s last commit (17 ms a frame).
        let t1 = t0 + ms(17 * (went + 1));
        c.hear(p.refresh(120_000, t1));
        assert_eq!(c.of(W), 8, "the Mac's screen is 120 Hz now, 7 of 12 frames in flight, yet no Allow");
        let from = went;
        let went = on_while_allowed(&mut p, &mut c, went, t1);
        assert_eq!(went, u64::from(pace::frames(ms(80), 120_000)), "80 ms at 120 Hz: frames in flight before the first Presented");
        // Back on a 60 Hz screen: 12 in flight, 7 allowed.
        let t2 = t1 + ms(9 * (went - from + 1));
        c.hear(p.refresh(60_000, t2));
        c.hear(p.presented(W, 5, t2 + ms(60)));
        assert_eq!(c.of(W), went, "60 Hz again: 7 of 7 in flight, yet one more allowed");
        c.hear(p.presented(W, 6, t2 + ms(61)));
        assert_eq!(c.of(W), went + 1, "60 Hz, 6 of 7 in flight: one more");
    }

    #[test]
    fn a_commit_of_the_old_client_gets_no_allow() {
        // The session taken over with no `Detached` (obs-w3-a): W stood at
        // 1200, and the compositor's `Commit{W, 1201}` crossed the new
        // client's `Attached`. After `Attached` the compositor counts W from
        // 1 and describes it (`Surface`) before its first commit.
        let t0 = Instant::now();
        let (mut p, mut c) = (pacer(ms(30)), Comp::default());
        c.hear(p.committed(W, 1201, t0));
        // Not encoded: its window is not known since the new client came.
        c.hear(p.skipped(W, 1201, t0 + ms(1)));
        assert_eq!(c.of(W), 0, "a commit of the old client: Allow{{W, {}}} to a compositor that counts W from 1, W draws unpaced", c.of(W));
        assert_eq!(p.pace.in_flight(Lane::Pixels(W)), (0, 0), "a commit of the old client is in flight");
        assert_eq!(p.wake(), None, "a window never described waits for an Allow");
        c.hear(p.tick(t0 + ms(2000)));
        assert_eq!(c.of(W), 0, "a window never described was allowed after a while");
        // The compositor describes W and counts it from 1.
        p.surface(W, t0 + ms(2001));
        c.hear(p.committed(W, 1, t0 + ms(2002)));
        assert_eq!(c.of(W), 2, "W described, its first commit 1: Allow{{W, 2}}");
    }

    #[test]
    fn a_window_described_again_keeps_its_count() {
        let t0 = Instant::now();
        let (mut p, mut c) = (pacer(ms(80)), Comp::default());
        let went = ahead(&mut p, &mut c, t0);
        // Resized: new memory, `Surface` again, its frames still in flight.
        // T68: times after `ahead`'s last commit (17 ms a frame).
        let t1 = t0 + ms(17 * (went + 1));
        p.surface(W, t1);
        assert_eq!(p.pace.in_flight(Lane::Pixels(W)).0 as u64, went, "Surface again forgot the frames in flight: a resize takes the pace off");
        c.hear(p.presented(W, 1, t1 + ms(1)));
        assert_eq!(c.of(W), went + 1, "one presented of {went}: one more, not a new count");
    }

    #[test]
    fn one_room_freed_lets_one_waiting_window_on() {
        let t0 = Instant::now();
        let x = SurfaceId(4250);
        let waiting = [SurfaceId(4251), SurfaceId(4252), SurfaceId(4253)];
        let (mut p, mut c) = (pacer(Duration::ZERO), Comp::default());
        described(&mut p, &[x], t0);
        described(&mut p, &waiting, t0);
        c.hear(p.committed(x, 1, t0));
        c.hear(p.sent(x, 1, MIB, t0));
        for id in waiting {
            c.hear(p.committed(id, 1, t0 + ms(1)));
            c.hear(p.sent(id, 1, 50 * KIB, t0 + ms(1)));
        }
        assert!(waiting.iter().all(|&id| c.of(id) == 0), "X's frame fills the budget: all three wait");
        // X closes. Nothing presented: the budget is the floor, 192 KiB of it
        // the pixels'. 150 KiB in flight: room for one 50 KiB frame, not three.
        c.hear(p.gone(x, t0 + ms(2)));
        let on = waiting.iter().filter(|&&id| c.of(id) == 2).count();
        assert_eq!(on, 1, "one room freed, {on} of 3 waiting windows allowed: each asked against the same room, the budget overrun by {}", on.saturating_sub(1));
    }

    // ---- logs ----

    /// Every event logged while it is the subscriber: its level and fields.
    struct Catch(Arc<Mutex<Vec<(Level, String)>>>);

    struct Text(String);

    impl tracing::field::Visit for Text {
        fn record_debug(&mut self, field: &tracing::field::Field, value: &dyn std::fmt::Debug) {
            self.0.push_str(&format!("{}={:?} ", field.name(), value));
        }
    }

    impl tracing::Subscriber for Catch {
        fn enabled(&self, _: &tracing::Metadata<'_>) -> bool {
            true
        }
        fn new_span(&self, _: &tracing::span::Attributes<'_>) -> tracing::span::Id {
            tracing::span::Id::from_u64(1)
        }
        fn record(&self, _: &tracing::span::Id, _: &tracing::span::Record<'_>) {}
        fn record_follows_from(&self, _: &tracing::span::Id, _: &tracing::span::Id) {}
        fn event(&self, event: &tracing::Event<'_>) {
            let mut text = Text(String::new());
            event.record(&mut text);
            self.0.lock().unwrap().push((*event.metadata().level(), text.0));
        }
        fn enter(&self, _: &tracing::span::Id) {}
        fn exit(&self, _: &tracing::span::Id) {}
    }

    /// The process-wide subscriber: drops everything, but answers every
    /// callsite "sometimes". tracing caches a callsite's interest for the
    /// whole process when the line is first reached; with a single scoped
    /// `Catch` alive it asks only the subscriber of the thread that got
    /// there first, so a test without `Catch` reaching a line before `logged`
    /// would mark it "never" for the test that catches it. A second, global
    /// subscriber makes tracing ask every subscriber, and "sometimes" makes
    /// it check `enabled` of the current thread's subscriber on every event.
    struct Quiet;

    impl tracing::Subscriber for Quiet {
        fn register_callsite(&self, _: &'static tracing::Metadata<'static>) -> tracing::subscriber::Interest {
            tracing::subscriber::Interest::sometimes()
        }
        fn enabled(&self, _: &tracing::Metadata<'_>) -> bool {
            false
        }
        fn new_span(&self, _: &tracing::span::Attributes<'_>) -> tracing::span::Id {
            tracing::span::Id::from_u64(1)
        }
        fn record(&self, _: &tracing::span::Id, _: &tracing::span::Record<'_>) {}
        fn record_follows_from(&self, _: &tracing::span::Id, _: &tracing::span::Id) {}
        fn event(&self, _: &tracing::Event<'_>) {}
        fn enter(&self, _: &tracing::span::Id) {}
        fn exit(&self, _: &tracing::span::Id) {}
    }

    static QUIET: std::sync::Once = std::sync::Once::new();

    fn logged(run: impl FnOnce()) -> Vec<(Level, String)> {
        QUIET.call_once(|| {
            let _ = tracing::subscriber::set_global_default(Quiet);
        });
        let lines = Arc::new(Mutex::new(Vec::new()));
        tracing::subscriber::with_default(Catch(lines.clone()), run);
        let lines = lines.lock().unwrap().clone();
        lines
    }

    fn about(lines: &[(Level, String)], level: Level) -> Vec<String> {
        lines.iter().filter(|(l, text)| *l == level && text.contains("4242")).map(|(_, text)| text.clone()).collect()
    }

    #[test]
    fn debug_every_five_seconds_per_window() {
        let t0 = Instant::now();
        let lines = logged(|| {
            let (mut p, mut c) = (pacer(ms(2)), Comp::default());
            described(&mut p, &[W], t0);
            // 12 s at 60 frames a second, each presented 2 ms after it went.
            for k in 1..=720u64 {
                let at = t0 + Duration::from_micros(16_667 * k);
                c.hear(p.committed(W, k, at));
                c.hear(p.sent(W, k, 20 * KIB, at));
                c.hear(p.presented(W, k, at + ms(2)));
                c.hear(p.tick(at + ms(2)));
            }
        });
        let debug = about(&lines, Level::DEBUG);
        assert!((2..=3).contains(&debug.len()), "12 s of a window: {} debug lines about it, want one every 5 s: {debug:#?}", debug.len());
        for line in &debug {
            let line = line.to_lowercase();
            assert!(line.contains("rtt") && line.contains("cwnd"), "the line names the RTT and cwnd: {line}");
        }
        assert_eq!(about(&lines, Level::WARN), Vec::<String>::new(), "a window that goes well is warned about");
    }

    #[test]
    fn warn_when_a_window_waits_over_a_second() {
        let t0 = Instant::now();
        let (mut p, mut c) = (pacer(Duration::ZERO), Comp::default());
        described(&mut p, &[W], t0);
        // A window that drew a frame and rests 3 s: not stuck.
        let idle = logged(|| {
            c.hear(p.committed(W, 1, t0));
            c.hear(p.sent(W, 1, KIB, t0));
            c.hear(p.presented(W, 1, t0 + ms(1)));
            c.hear(p.tick(t0 + ms(3000)));
        });
        assert_eq!(about(&idle, Level::WARN), Vec::<String>::new(), "a window that rests is warned about as if it waited");
        // Then two of two frames in flight and no Presented: it waits.
        let stuck = t0 + ms(3000);
        let early = logged(|| {
            for k in 2..=3 {
                c.hear(p.committed(W, k, stuck));
                c.hear(p.sent(W, k, KIB, stuck));
            }
            c.hear(p.tick(stuck + ms(500)));
        });
        assert_eq!(c.of(W), 3, "two of two frames in flight");
        assert_eq!(about(&early, Level::WARN), Vec::<String>::new(), "half a second without an Allow is not yet a warn");
        let wake = p.wake();
        assert!(wake.is_some_and(|at| at <= stuck + ms(1100)), "the window waits, no event will come, and the hub is not woken: no warn ever (wake {wake:?})");
        let late = logged(|| {
            for after in [1100, 1200, 1500] {
                c.hear(p.tick(stuck + ms(after)));
            }
        });
        let warn = about(&late, Level::WARN);
        assert_eq!(warn.len(), 1, "a window without an Allow for over 1 s: one warn, not none and not one per tick: {warn:#?}");
    }

    #[test]
    fn held_names_the_wait_for_an_allow() {
        // T62h: the time a window could not draw goes to its video detector.
        let t0 = Instant::now();
        let (mut p, mut c) = (pacer(Duration::ZERO), Comp::default());
        described(&mut p, &[W], t0);
        for k in 1..=2 {
            c.hear(p.committed(W, k, t0));
            c.hear(p.sent(W, k, KIB, t0));
        }
        assert_eq!(c.of(W), 2, "two of two frames in flight: the window waits");
        assert_eq!(p.held(W), None, "a wait not yet over is no time held");
        c.hear(p.presented(W, 1, t0 + ms(120)));
        assert_eq!(c.of(W), 3, "a frame presented: an Allow for the next");
        assert_eq!(p.held(W), Some((t0, t0 + ms(120))), "the window waited from its commit to the Allow");
        assert_eq!(p.held(W), None, "the wait is told once");
    }

    #[test]
    fn a_commit_of_a_window_not_described_is_logged() {
        let t0 = Instant::now();
        let lines = logged(|| {
            let mut p = pacer(ms(30));
            let _ = p.committed(W, 1201, t0);
        });
        let debug: Vec<String> = about(&lines, Level::DEBUG).into_iter().filter(|line| line.contains("1201")).collect();
        assert_eq!(debug.len(), 1, "a commit of the old client dropped from the pace: one debug line naming the window and serial, got {debug:#?}");
        assert_eq!(about(&lines, Level::WARN), Vec::<String>::new(), "a takeover is ordinary: no warn");
    }

    // ---- T68: pixel windows no faster than the Mac's screen ----

    /// One Mac screen period at `mhz` (0 as 60 Hz).
    fn mac_frame(mhz: u32) -> Duration {
        Duration::from_nanos(1_000_000_000_000 / u64::from(if mhz == 0 { 60_000 } else { mhz }))
    }

    /// A window that commits as soon as it is allowed (250 µs steps), the
    /// hub ticking the pacer at its `wake`, a client `rtt` away presenting
    /// what reached it: at once (`on_receipt`, the probe) or once a frame
    /// of its screen (live.rs). The screen is `from` for 2 s, then `to`
    /// (`Pacer::refresh`). Frames committed in the third second.
    fn pacer_rate(rtt: Duration, from: u32, to: u32, on_receipt: bool) -> u64 {
        let t0 = Instant::now();
        let mut p = Pacer::new(from);
        p.path(Path { rtt, min_rtt: rtt, cwnd: 1 << 20 });
        let mut c = Comp::default();
        described(&mut p, &[W], t0);
        let step = Duration::from_micros(250);
        let (mut serial, mut shown, mut counted) = (0u64, 0u64, 0u64);
        let mut sent: Vec<(Instant, u64)> = Vec::new();
        let (mut mhz, mut mac_next) = (from, t0);
        for i in 0..12_000u32 {
            let now = t0 + step * i;
            if i == 8_000 {
                mhz = to;
                c.hear(p.refresh(to, now));
            }
            let arrived = sent.iter().filter(|&&(at, _)| at + rtt <= now).map(|&(_, s)| s).max().unwrap_or(0);
            if on_receipt || now >= mac_next {
                if arrived > shown {
                    shown = arrived;
                    c.hear(p.presented(W, shown, now));
                }
                while mac_next <= now {
                    mac_next += mac_frame(mhz);
                }
            }
            if p.wake().is_some_and(|at| at <= now) {
                c.hear(p.tick(now));
            }
            if serial == 0 || serial < c.of(W) {
                serial += 1;
                c.hear(p.committed(W, serial, now));
                c.hear(p.sent(W, serial, 10 * KIB, now));
                sent.push((now, serial));
                if i >= 8_000 {
                    counted += 1;
                }
            }
        }
        counted
    }

    #[test]
    fn t68_pacer_allows_a_window_once_a_mac_frame() {
        // Presented once a Mac frame (as live.rs sends it): today two
        // frames go a period at RTT 0, ~2x the screen.
        for (rtt, mhz, want) in [(0, 100_000, 100), (0, 60_000, 60), (30, 60_000, 60), (80, 60_000, 60), (0, 120_000, 120)] {
            let got = pacer_rate(ms(rtt), mhz, mhz, false);
            assert!(
                got <= want + 1 && got + 1 >= want,
                "RTT {rtt} ms, {} Hz Mac, Presented once a Mac frame: the window committed {got} frames a second, want ~{want}",
                mhz / 1000
            );
        }
    }

    #[test]
    fn t68_probe_presenting_on_receipt_at_most_61() {
        // The probe of the acceptance: Presented as soon as a frame comes,
        // 60 Hz, RTT 0/30/80: at most 61 frames a second.
        for rtt in [0, 30, 80] {
            let got = pacer_rate(ms(rtt), 60_000, 60_000, true);
            assert!(got <= 61, "probe, RTT {rtt} ms, 60 Hz Mac: {got} frames a second, want at most 61");
            assert!(got >= 59, "probe, RTT {rtt} ms, 60 Hz Mac: only {got} frames a second, want ~60");
        }
    }

    #[test]
    fn t68_pacer_follows_a_new_refresh() {
        // A new `hello` / the window on another Mac screen: the period
        // follows. 120 → 60 halves the rate; 60 → 120 doubles it.
        for (from, to, want) in [(120_000, 60_000, 60), (60_000, 120_000, 120)] {
            let got = pacer_rate(Duration::ZERO, from, to, true);
            assert!(
                got <= want + 1 && got + 1 >= want,
                "Mac {} Hz then {} Hz: {got} frames a second after, want ~{want}",
                from / 1000,
                to / 1000
            );
        }
    }

    #[test]
    fn t68_pacer_wakes_the_hub_for_the_beat() {
        // RTT 0, 60 Hz. The window's frame 1 is presented 3 ms after it went
        // and the window has frame 2 ready at 4 ms: nothing in flight, but
        // the period's frame is taken. No `Presented` will come: the hub must
        // be woken at the next Mac frame and the tick then allows it.
        let t0 = Instant::now();
        let (mut p, mut c) = (pacer(Duration::ZERO), Comp::default());
        described(&mut p, &[W], t0);
        c.hear(p.committed(W, 1, t0));
        assert_eq!(c.of(W), 2, "after its first commit the window is allowed its second");
        c.hear(p.sent(W, 1, KIB, t0));
        c.hear(p.presented(W, 1, t0 + ms(3)));
        c.hear(p.committed(W, 2, t0 + ms(4)));
        c.hear(p.sent(W, 2, KIB, t0 + ms(4)));
        assert_eq!(c.of(W), 2, "RTT 0, 60 Hz: an Allow for frame 3 4 ms after the one for 2, in the same Mac frame");
        let wake = p.wake().expect("the window is refused by the beat, and the hub is never woken: it stands until a Presented");
        assert!(wake > t0 + ms(4) && wake <= t0 + mac_frame(60_000) + Duration::from_nanos(1), "wake at {:?}, want the next Mac frame (16.7 ms)", wake - t0);
        c.hear(p.tick(wake));
        assert_eq!(c.of(W), 3, "ticked at the time it said, the window is still not allowed");
    }
}

#[cfg(test)]
mod t50;
// Not `mod video`: inside this file that would hide `crate::video` in tests.
#[cfg(test)]
mod video_region;
