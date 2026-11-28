// SPDX-License-Identifier: FSL-1.1-ALv2
// Copyright (c) 2026 Sergey Nemesh <snemesh@gmail.com>
//! A window sent as a scene while NovaOS is shown remotely
//! (`nova-remote-scene-v1`): the Mac draws the app's list of prims itself,
//! and the server's GPU-less llvmpipe rasters the window only when it must.
//!
//! This is the core, without Wayland: what the window does with each frame
//! the app laid out. The client binds the global (when the compositor has
//! it: only while shown remotely), calls `get_scene` for its toplevel, hands
//! `wanted`'s socket to [`Scene::wanted`] and `unwanted` to
//! [`Scene::unwanted`], watches [`Scene::socket`] and calls [`Scene::heard`]
//! when it reads — and, only while [`Scene::pending`], for writing too and
//! calls [`Scene::wrote`] when it takes more —, calls [`Scene::frame`] for each frame and does what it
//! says ([`Drawn`]: rasters with `gl.render` or not, a 1×1 buffer stretched
//! by `wp_viewport`, `frame(seq)` before the commit, the tree for assistive
//! clients), arms a timer for [`Scene::rest_at`] and draws then, and calls
//! [`Scene::lost`] when the Wayland connection breaks. Time comes from the
//! caller, so the rules below are tested without a clock.
//!
//! On the socket (`nova_remote_feed::app`): `Hello` when it arrives, then
//! each frame as `Frame{seq}` — the whole list first, then what changed
//! between what the list keeps at its start and at its end
//! (`nova_remote_protocol::scene::diff`); a bitmap goes once per socket, as
//! `Bitmap` with a sealed memfd, before the frame that shows it, and
//! `Forget` after the frame it left (the daemon keeps no bitmap the list
//! has not). What the socket does not take waits for it, up to [`QUEUE`]:
//! past it the daemon is stuck, and the window goes back to pixels. `seq`
//! grows for the life of the scene object, also across `unwanted` and a new
//! `wanted` (nova-remote-scene-v1.xml, `frame`).
//!
//! Pixels while a scene: the window's first frame, a frame after
//! [`REST`] without a new one, and in motion at least every [`STALE`] (the
//! server's snapshots and agents see the window as it is). On a new size a
//! 1×1 buffer instead, rastered once it rests. The tree for assistive
//! clients with each raster: not each frame, but in motion at least every
//! [`STALE`] too, so a screen reader and an action through the tree do not
//! wait for the motion to end. `unwanted`, the daemon's `Gone` or a broken socket:
//! pixels from the very next frame. Without the global every frame is
//! pixels and has its tree, as before.
//!
//! A line with a letter the Mac's bundle has no glyph for (an emoji) goes
//! as its picture, rastered here at the window's scale, in its place
//! ([`nova_raster::cover`]): the Mac would set it in a font of its own.
//!
//! A bitmap is named in the program's frames by its own number
//! ([`Bitmap::id`]), not by the hash of its pixels ([`blob_of`]); the
//! daemon hashes the pixels it got and names the bitmap by that hash in
//! what it passes on.

use crate::{scroll, Bitmap, Prim};
use nova_paint::hint::{self, Hint, HintKind};
use nova_remote_feed::{
    app::{Pixels as Memfd, ToApp, ToDaemon, VERSION},
    conn::Filled,
    Inbox, Outbox,
};
use nova_raster::cover::Pictures;
use nova_remote_protocol::{
    scene::{diff, Lenient, Piece},
    surface, wire, BlobId,
};
use std::{
    borrow::Cow,
    collections::{HashMap, HashSet},
    io,
    os::{
        fd::{AsFd, BorrowedFd, OwnedFd},
        unix::net::UnixStream,
    },
    time::{Duration, Instant},
};

/// How long a window goes without a new frame before it rasters.
pub(super) const REST: Duration = Duration::from_millis(150);

/// In motion, the server's pixels of the window are never older than this.
pub(super) const STALE: Duration = Duration::from_secs(1);

/// The most bytes that may wait for the socket: past it the daemon reads
/// nothing (it is stuck), and the window goes as pixels rather than the
/// queue growing without end. A frame of a mebibyte or two (a long list of
/// text; a bitmap goes as a memfd, not bytes) and a few more of a daemon
/// that reads late fit.
const QUEUE: usize = 16 << 20;

/// The pixels of the commit that shows a frame.
#[derive(Clone, Copy, Debug, PartialEq, Eq)]
pub(super) enum Pixels {
    /// Raster the frame (`gl.render`) at the window's size.
    Raster,
    /// No new buffer: the one the surface has stays.
    Keep,
    /// A 1×1 buffer stretched by `wp_viewport` over the window's new size.
    OnePixel,
}

/// What to do with a frame the app laid out.
#[derive(Clone, Copy, Debug, PartialEq, Eq)]
pub(super) struct Drawn {
    pub pixels: Pixels,
    /// `frame(seq)` before the commit: the scene frame on the socket this
    /// commit shows. `None`: a pixel commit.
    pub seq: Option<u32>,
    /// Publish the tree for assistive clients after it.
    pub access: bool,
}

/// A frame as before the remote scene: rastered, untagged, with its tree.
const AS_PIXELS: Drawn = Drawn { pixels: Pixels::Raster, seq: None, access: true };

/// One window's scene: pixels until `wanted`, then frames on its socket.
pub(super) struct Scene {
    app: String,
    build: String,
    /// The socket of the last `wanted`, while the window is a scene.
    link: Option<Link>,
    /// The number of the last frame sent, on any socket.
    seq: u32,
    /// One more per socket: a new list starts on each. Counted per scene
    /// object, as the compositor counts its `wanted`.
    epochs: u64,
    /// The size of the last frame; `None` before the window's first.
    size: Option<(u32, u32)>,
    /// Buffer pixels per logical point ([`Scene::scaled`]): each frame says
    /// it; 1 until told.
    scale: f64,
    /// Settings' motion switch ([`Scene::motion`]): each frame says it;
    /// on until told.
    motion: bool,
    /// When the last frame went that left the server's pixels or the tree
    /// behind: they come [`REST`] after it.
    owed: Option<Instant>,
    /// The first frame since the last raster: pixels at least [`STALE`]
    /// after it.
    stale: Option<Instant>,
    /// The pictures of lines the Mac's bundle does not cover.
    pictures: Pictures,
    /// The page left of the turns sent last, as drawn: its pictures are
    /// kept while the daemon keeps those turns.
    turning: Vec<Prim>,
}

impl Scene {
    /// A window that is pixels until [`Scene::wanted`]; `app` and `build`
    /// introduce it in `Hello`.
    pub(super) fn new(app: &str, build: &str) -> Self {
        let (app, build, pictures, turning) = (app.into(), build.into(), Pictures::default(), Vec::new());
        Self { app, build, link: None, seq: 0, epochs: 0, size: None, scale: 1.0, motion: true, owed: None, stale: None, pictures, turning }
    }

    /// The compositor's `wanted(fd)`: say `Hello`, send the next frame whole.
    pub(super) fn wanted(&mut self, fd: OwnedFd) {
        // A socket before it closes first: its daemon is done with.
        self.link = None;
        self.epochs += 1;
        match Link::open(fd, self.epochs, &self.app, &self.build) {
            Ok(link) => {
                tracing::info!(app = %self.app, build = %self.build, version = VERSION, "the window goes as a scene to the remote viewer");
                self.link = Some(link);
            }
            Err(err) => tracing::warn!(app = %self.app, %err, "the scene socket does not take Hello; the window stays pixels"),
        }
    }

    /// The compositor's `unwanted`: close the socket, pixels from now on.
    pub(super) fn unwanted(&mut self) {
        if self.link.take().is_some() {
            tracing::debug!(app = %self.app, "the compositor wants the window as pixels again");
        }
    }

    /// The socket has something: read what the daemon said. `true`: the
    /// window draws now — it went back to pixels (`Gone`, the socket
    /// broke), or, still a scene ([`Scene::socket`]), the kinds of hints the
    /// daemon takes changed (the frame sent has the hints of the old ones)
    /// or the viewer scrolled a list whose hint it was sent (the Mac waits
    /// for a frame at its offset).
    pub(super) fn heard(&mut self) -> bool {
        let Some(link) = self.link.as_mut() else { return false };
        match link.hear() {
            Ok(Heard::Nothing) => false,
            Ok(Heard::Draw) => true,
            Ok(Heard::Gone) => {
                tracing::info!(app = %self.app, "the remote daemon let the window's scene go; the window goes as pixels");
                self.link = None;
                true
            }
            Err(err) => {
                tracing::warn!(app = %self.app, %err, "the scene socket broke; the window goes as pixels");
                self.link = None;
                true
            }
        }
    }

    /// The epoch of the socket the window's frames go on, while it is a
    /// scene: `frame(seq, epoch)` tags the commit with it.
    pub(super) fn epoch(&self) -> Option<u32> {
        // The compositor's count is a uint and wraps as this does.
        self.link.as_ref().map(|link| link.epoch as u32)
    }

    /// The socket, while the window is a scene, for the loop to watch.
    pub(super) fn socket(&self) -> Option<BorrowedFd<'_>> {
        self.link.as_ref().map(|link| link.socket.as_fd())
    }

    /// What was sent has a rest the socket did not take yet: the loop
    /// watches [`Scene::socket`] for writing too, and only while this says
    /// so (a socket that takes more, watched by level, would spin it).
    pub(super) fn pending(&self) -> bool {
        self.link.as_ref().is_some_and(|link| !link.out.is_empty())
    }

    /// The socket takes more: write the rest of what was sent. `true`: the
    /// window went back to pixels (the socket broke) and draws now.
    pub(super) fn wrote(&mut self) -> bool {
        let Some(link) = self.link.as_mut() else { return false };
        match link.out.flush(link.socket.as_fd()) {
            Ok(_) => false,
            Err(err) => {
                tracing::warn!(app = %self.app, waiting = link.out.waiting(), %err, "the scene socket broke under a frame's rest; the window goes as pixels");
                self.link = None;
                true
            }
        }
    }

    /// The app laid out `prims` at `size` (logical px) at `now`: send what
    /// changed, if a scene, and say what the commit does.
    pub(super) fn frame(&mut self, prims: &[Prim], size: (u32, u32), now: Instant) -> Drawn {
        let Some(seq) = self.send(prims, size) else {
            (self.size, self.owed, self.stale) = (Some(size), None, None);
            return AS_PIXELS;
        };
        // The compositor maps a window with a buffer: its first frame
        // rasters. A new size is a stretched pixel until the window rests.
        let first = self.size.is_none();
        let resized = self.size.is_some_and(|had| had != size);
        let rested = self.owed.is_some_and(|last| now >= last + REST);
        let stale = self.stale.is_some_and(|since| now >= since + STALE);
        let pixels = if first {
            Pixels::Raster
        } else if resized {
            Pixels::OnePixel
        } else if rested || stale {
            Pixels::Raster
        } else {
            Pixels::Keep
        };
        // The tree goes with each raster, the one of each second in motion
        // too: never with a frame that keeps the old pixels.
        let access = pixels == Pixels::Raster;
        self.size = Some(size);
        self.stale = if pixels == Pixels::Raster { None } else { self.stale.or(Some(now)) };
        self.owed = (!access).then_some(now);
        Drawn { pixels, seq: Some(seq), access }
    }

    /// The window is drawn at `scale` (`Client::scale()`, buffer pixels
    /// per logical point) from the next frame on: each frame sent says it,
    /// with the window's size in points.
    pub(super) fn scaled(&mut self, scale: f64) {
        self.scale = scale;
    }

    /// The window is drawn with Settings' motion switch `on`
    /// (`Look::motion`; off: «Меньше движения») from the next frame on:
    /// each frame sent says it, for the Mac's copies of its motions.
    pub(super) fn motion(&mut self, on: bool) {
        self.motion = on;
    }

    /// `draw` is the app's `App::draw`: while the window is a scene, the
    /// hints it puts ([`nova_paint::hint`]) are recorded — those of the
    /// kinds the daemon's `Welcome` took ([`hint::accepted`] says which
    /// meanwhile) — and go with the next [`Scene::frame`]; while it is
    /// pixels, or its daemon took no kind, the recording stays off and the
    /// app draws as before. When the daemon took scrolling, the app's keyed
    /// scrollers lay out at the offsets of its `Scrolled` and move nothing
    /// themselves, and each `Scroll` hint says the serial its key was last
    /// laid out at.
    pub(super) fn draw<R>(&mut self, draw: impl FnOnce() -> R) -> R {
        let height = self.size.map_or(0.0, |(_, h)| h as f32);
        let Some(link) = self.link.as_mut().filter(|link| link.takes != 0) else { return draw() };
        let takes = link.takes;
        let scrolls = takes & bit(HintKind::Scroll) != 0;
        let ((drawn, viewed), hints) = if scrolls {
            let put = std::mem::take(&mut link.scrolled);
            let keys = link.hinted.clone();
            hint::record_taking(takes, || scroll::moved_by_viewer(height, keys, put, draw))
        } else {
            let (drawn, hints) = hint::record_taking(takes, draw);
            ((drawn, scroll::Viewed::default()), hints)
        };
        let app = &self.app;
        // A part not drawn now (another page shown) keeps the serial, so
        // that its hint confirms it when it comes back (T55b).
        for (key, (offset, serial)) in viewed.left {
            tracing::debug!(app, key, offset, serial, "the remote viewer scrolled a part the window has no scroller of now; the offsets stay");
            link.confirm(key, serial);
        }
        for (key, serial) in viewed.taken {
            link.confirm(key, serial);
        }
        // The frame this draw goes with: a `Scrolled` the viewer began
        // before it is of where the app's part was.
        let next = self.seq.wrapping_add(1);
        for key in viewed.moved {
            link.moved.insert(key, next);
        }
        // The viewer takes over only a list the app laid out in this draw:
        // one it goes on moving by itself (no keyed scroller) stays its own.
        let worked = |hint: &Hint| match hint {
            Hint::Scroll { key, .. } if scrolls && !viewed.worked.contains(key) => {
                tracing::debug!(app, key, "a scroll hint of no keyed scroller laid out in the draw; left out");
                false
            }
            _ => true,
        };
        let mut hints: Vec<Hint> = hints.into_iter().filter(|h| takes & bit(h.kind()) != 0 && worked(h)).collect();
        for hint in &mut hints {
            if let Hint::Scroll { key, serial, .. } = hint {
                *serial = link.serials.get(key).copied().unwrap_or(0);
            }
        }
        link.hints = Some(hints);
        drawn
    }

    /// When the window will have rested long enough to raster the frame
    /// it shows: draw then. `None`: nothing waits for pixels.
    pub(super) fn rest_at(&self) -> Option<Instant> {
        self.link.as_ref().and(self.owed).map(|last| last + REST)
    }

    /// The Wayland connection is gone, and the scene object with it: close
    /// the socket and forget what the daemon was sent; the next object
    /// counts its `wanted` from 1.
    pub(super) fn lost(&mut self) {
        (self.link, self.size, self.owed, self.stale) = (None, None, None, None);
        self.epochs = 0;
        self.turning.clear();
    }

    /// Send `prims` as the next frame: its number, or `None` when the
    /// window is pixels (no socket, or it broke under the write).
    fn send(&mut self, prims: &[Prim], size: (u32, u32)) -> Option<u32> {
        let link = self.link.as_mut()?;
        let seq = self.seq.wrapping_add(1);
        let prims = pictured(&mut self.pictures, prims, self.scale);
        match &mut link.hints {
            Some(hints) => {
                self.turning.clear();
                for hint in hints {
                    if let Hint::Turn { leaving, .. } = hint {
                        self.turning.extend_from_slice(leaving);
                        *leaving = pictured(&mut self.pictures, leaving, self.scale).into_owned();
                    }
                }
            }
            // The daemon keeps the turns it has: so are their pictures.
            None => {
                pictured(&mut self.pictures, &self.turning, self.scale);
            }
        }
        self.pictures.end_frame();
        match link.send(&prims, seq, size, self.scale, self.motion) {
            Ok(()) => {
                self.seq = seq;
                Some(seq)
            }
            Err(err) => {
                tracing::warn!(app = %self.app, seq, %err, "a scene frame was not sent; the window goes as pixels");
                self.link = None;
                None
            }
        }
    }
}

/// The socket of one `wanted`, non-blocking, and what its daemon was sent.
struct Link {
    socket: UnixStream,
    out: Outbox,
    inbox: Inbox,
    /// The list the daemon has; empty before the first frame, which then
    /// goes whole.
    sent: Vec<Piece>,
    /// The bitmaps the daemon has.
    bitmaps: HashSet<u64>,
    epoch: u64,
    /// The kinds of hints the daemon's `Welcome` took, a bit each
    /// ([`HintKind::ALL`]); none before it.
    takes: u32,
    /// The hints of the last draw, for the next frame; `None`: none drawn
    /// since the last frame, the daemon keeps the ones it has.
    hints: Option<Vec<Hint>>,
    /// The offsets the viewer scrolled parts to since the last draw, by
    /// key, with their serial: the last of each.
    scrolled: HashMap<String, (f32, u32)>,
    /// The newest serial of each key the app laid out or set aside.
    serials: HashMap<String, u32>,
    /// The keys whose `Scroll` hint went on this socket: the viewer
    /// scrolls only those, a `Scrolled` of another is a mistake.
    hinted: HashSet<String>,
    /// The frame each key's part was last put elsewhere by the app itself
    /// in: a `Scrolled` begun from a frame before it is dropped.
    moved: HashMap<String, u32>,
    /// The pictures of the page left in the turns of the hints sent last:
    /// shown while the daemon keeps those hints, as the frame's own.
    leaving: Vec<Bitmap>,
}

/// What the daemon said since the last read.
enum Heard {
    /// Nothing the window draws again for.
    Nothing,
    /// The kinds it takes changed, or the viewer scrolled a hinted list.
    Draw,
    /// `Gone`: the window goes as pixels.
    Gone,
}

impl Link {
    /// The socket of `wanted`, `Hello` said on it.
    fn open(fd: OwnedFd, epoch: u64, app: &str, build: &str) -> io::Result<Self> {
        let socket = UnixStream::from(fd);
        socket.set_nonblocking(true)?;
        let (out, inbox) = (Outbox::default(), Inbox::default());
        let (sent, bitmaps, scrolled, serials, moved) = (Vec::new(), HashSet::new(), HashMap::new(), HashMap::new(), HashMap::new());
        let (hinted, leaving) = (HashSet::new(), Vec::new());
        let mut link = Self { socket, out, inbox, sent, bitmaps, epoch, takes: 0, hints: None, scrolled, serials, hinted, moved, leaving };
        let hello = ToDaemon::Hello { app: app.into(), build: build.into(), version: VERSION };
        link.out.push(&hello, None).map_err(|err| io::Error::other(format!("Hello: {err}")))?;
        link.out.flush(link.socket.as_fd())?;
        Ok(link)
    }

    /// The bitmaps the daemon does not have yet (the list's and those of
    /// the page left in the hints' turns), what changed in the list, then
    /// the bitmaps it left. What the socket does not take now waits for it
    /// ([`Scene::wrote`]); an error past [`QUEUE`] of it.
    fn send(&mut self, prims: &[Prim], seq: u32, size: (u32, u32), scale: f64, motion: bool) -> io::Result<()> {
        let hints = self.hints.take().map(|hints| self.wired(hints));
        let mut shown = HashSet::new();
        let listed = prims.iter().filter_map(|prim| match prim {
            Prim::Bitmap { bitmap, .. } => Some(bitmap),
            _ => None,
        });
        for bitmap in listed.chain(&self.leaving) {
            shown.insert(bitmap.id());
            if self.bitmaps.insert(bitmap.id()) {
                let msg = ToDaemon::Bitmap { id: bitmap.id(), w: bitmap.width, h: bitmap.height };
                let fd = sealed(bitmap).map_err(|err| io::Error::new(err.kind(), format!("{bitmap:?}: {err}")))?;
                self.out.push(&msg, Some(fd)).map_err(|err| io::Error::other(format!("{bitmap:?}: {err}")))?;
            }
        }
        let pieces: Vec<Piece> = prims.iter().map(|prim| Piece::of(prim, &mut blob_of)).collect();
        let hints = hints.map(|hints| wire::encode(&hints));
        let hints = hints.transpose().map_err(|err| io::Error::other(format!("the hints of frame {seq}: {err}")))?;
        // The compositor's `Surface` says the buffer's pixels at 1 (drawn
        // at the real resolution): the Mac takes the window's points and
        // scale from here.
        let (size, scale) = (Some((size.0 as f32, size.1 as f32)), Some(scale));
        let frame = ToDaemon::Frame { seq, epoch: self.epoch, body: diff(&self.sent, &pieces), hints, size, scale, motion: Some(motion) };
        self.out.push(&frame, None).map_err(|err| io::Error::other(format!("frame {seq}: {err}")))?;
        self.sent = pieces;
        let left: Vec<u64> = self.bitmaps.difference(&shown).copied().collect();
        for id in left {
            self.bitmaps.remove(&id);
            self.out.push(&ToDaemon::Forget { id }, None).map_err(|err| io::Error::other(format!("Forget {id}: {err}")))?;
        }
        self.out.flush(self.socket.as_fd())?;
        let waiting = self.out.waiting();
        if waiting > QUEUE {
            return Err(io::Error::other(format!("the daemon reads nothing: {waiting} bytes wait for the socket, at most {QUEUE}")));
        }
        Ok(())
    }

    /// The draw's `hints` as the daemon reads them: the page left of a turn
    /// as a frame's body, each picture by [`blob_of`], and its pictures
    /// shown from now on ([`Link::leaving`]); the keys of the `Scroll`s
    /// hinted on this socket.
    fn wired(&mut self, hints: Vec<Hint>) -> Vec<surface::Hint> {
        self.leaving.clear();
        let wired = |hint: Hint| {
            if let Hint::Scroll { key, .. } = &hint {
                self.hinted.insert(key.clone());
            }
            hint.map_leaving(|prims| {
                for prim in &prims {
                    if let Prim::Bitmap { bitmap, .. } = prim {
                        self.leaving.push(bitmap.clone());
                    }
                }
                prims.iter().map(|prim| Lenient::Known(Piece::of(prim, &mut blob_of))).collect()
            })
        };
        hints.into_iter().map(wired).collect()
    }

    /// The `Scroll` hints of `key` say `serial` from now on, or a newer one.
    fn confirm(&mut self, key: String, serial: u32) {
        let newest = self.serials.entry(key).or_default();
        *newest = (*newest).max(serial);
    }

    /// A `Scrolled` of `key` the viewer began from the program's frame
    /// `frame`, before the one where the app put the part elsewhere
    /// itself. 0: a daemon that does not say the frame, never stale.
    fn stale(&self, key: &str, frame: u32) -> bool {
        // Frame numbers wrap: the one before is up to half the range back.
        frame != 0 && self.moved.get(key).is_some_and(|&moved| (moved.wrapping_sub(frame) as i32) > 0)
    }

    /// Read what the daemon said; an error when the socket broke or reads
    /// no more.
    fn hear(&mut self) -> io::Result<Heard> {
        // What the last frame left for the socket, while it is ready.
        self.out.flush(self.socket.as_fd())?;
        let mut draw = false;
        loop {
            while let Some(msg) = self.inbox.read::<ToApp>() {
                match msg {
                    Ok(ToApp::Gone) => return Ok(Heard::Gone),
                    Ok(ToApp::Welcome { hints }) => {
                        tracing::debug!(hints, "the remote daemon took the window's scene");
                        draw |= hints != self.takes;
                        self.takes = hints;
                    }
                    Ok(ToApp::Scrolled { key, offset, serial, frame }) if self.takes & bit(HintKind::Scroll) != 0 && self.stale(&key, frame) => {
                        let moved = self.moved.get(&key);
                        let why = "a scroll the remote viewer began before the app put the part elsewhere; dropped, its serial confirmed";
                        tracing::debug!(key, offset, serial, frame, moved = ?moved, "{why}");
                        // The next hint says the serial: the daemon holds no click for it (T55b).
                        self.confirm(key, serial);
                        draw = true;
                    }
                    Ok(ToApp::Scrolled { key, offset, serial, .. }) if self.takes & bit(HintKind::Scroll) != 0 && self.hinted.contains(&key) => {
                        tracing::debug!(key, offset, serial, "the remote viewer scrolled a part");
                        self.scrolled.insert(key, (offset, serial));
                        draw = true;
                    }
                    Ok(ToApp::Scrolled { key, offset, serial, .. }) if self.takes & bit(HintKind::Scroll) != 0 => {
                        tracing::warn!(key, offset, serial, "the remote viewer scrolled a part the window sent no hint of; skipped");
                    }
                    Ok(ToApp::Scrolled { key, offset, serial, .. }) => {
                        tracing::warn!(key, offset, serial, hints = self.takes, "a scroll of the remote viewer, which took no scrolling; skipped");
                    }
                    Err(err) if err.is_fatal() => return Err(io::Error::new(io::ErrorKind::InvalidData, err)),
                    Err(err) => tracing::debug!(%err, "a message of a newer daemon skipped"),
                }
            }
            match self.inbox.fill(self.socket.as_fd()) {
                Ok(Filled::Bytes(_)) => {}
                Ok(Filled::Closed) => return Err(io::Error::new(io::ErrorKind::UnexpectedEof, "the daemon closed its end")),
                Err(err) if err.kind() == io::ErrorKind::WouldBlock => return Ok(if draw { Heard::Draw } else { Heard::Nothing }),
                Err(err) => return Err(err),
            }
        }
    }
}

/// `prims` with each line the Mac's bundle does not cover as its picture
/// at `scale`, in the line's place. The picture is opaque: a line not so
/// goes at its alpha by an `Opacity` around it, the one before after it.
fn pictured<'a>(pictures: &mut Pictures, prims: &'a [Prim], scale: f64) -> Cow<'a, [Prim]> {
    let mut out: Option<Vec<Prim>> = None;
    let mut opacity = 1.0;
    for (i, prim) in prims.iter().enumerate() {
        let picture = match prim {
            Prim::Opacity(o) => {
                opacity = *o;
                None
            }
            Prim::Text { pos, text, style } => {
                let picture = pictures.of(text, style, scale);
                picture.map(|(bitmap, (w, h))| (Prim::Bitmap { rect: nova_anim::RectF::new(pos.0, pos.1, w, h), bitmap, src: None }, style.color.a))
            }
            _ => None,
        };
        match (picture, &mut out) {
            (Some((picture, alpha)), out) => {
                let out = out.get_or_insert_with(|| prims[..i].to_vec());
                if alpha < 1.0 {
                    out.extend([Prim::Opacity(opacity * alpha), picture, Prim::Opacity(opacity)]);
                } else {
                    out.push(picture);
                }
            }
            (None, Some(out)) => out.push(prim.clone()),
            (None, None) => {}
        }
    }
    out.map_or(Cow::Borrowed(prims), Cow::Owned)
}

/// The bit of `kind` in `Welcome`'s hints ([`HintKind::ALL`]).
fn bit(kind: HintKind) -> u32 {
    HintKind::ALL.iter().position(|k| *k == kind).map_or(0, |n| 1 << n)
}

/// `bitmap`'s pixels in a sealed memfd, for the daemon to map.
fn sealed(bitmap: &Bitmap) -> io::Result<OwnedFd> {
    let mut memfd = Memfd::create(bitmap.width, bitmap.height)?;
    memfd.pixels_mut().copy_from_slice(&bitmap.rgba);
    memfd.seal()
}

/// What names a bitmap in the program's frames: its own number
/// ([`Bitmap::id`]) in the first 8 bytes, little-endian, the rest zeros —
/// not the hash of its pixels, which the program would compute for every
/// new bitmap. The daemon hashes the pixels of each `Bitmap` it gets and
/// puts that hash in place of this one when it passes a frame on (T25,
/// T26), so the viewer sees only real hashes.
fn blob_of(bitmap: &Bitmap) -> BlobId {
    let mut bytes = [0; 32];
    bytes[..8].copy_from_slice(&bitmap.id().to_le_bytes());
    BlobId(bytes)
}

// T17: the core against a fake daemon on the other end of a socket pair,
// time given by the test.
#[cfg(test)]
mod tests {
    use super::*;
    use crate::{Bitmap, RectF};
    use nova_remote_feed::{
        app::{Sealed, ToApp, ToDaemon},
        conn::Filled,
        Inbox, Outbox,
    };
    use nova_paint::{
        hint::{self, Hint, HintKind},
        Glass, Ground, Press, TextStyle, Tint,
    };
    use nova_remote_protocol::{
        scene::{Delta, Lenient, Piece},
        wire,
    };
    use nova_theme::Color;
    use std::{
        io,
        os::{fd::AsFd, fd::AsRawFd, unix::net::UnixStream},
        sync::{Arc, Mutex},
    };

    const APP: &str = "nova-files-app";
    const BUILD: &str = "9c5a9658";
    const SIZE: (u32, u32) = (640, 480);
    /// One frame of a 60 Hz screen, in ms.
    const TICK: u64 = 16;
    /// How long the fake daemon waits for the program's next bytes: only a
    /// broken test waits it out.
    const WAIT_MS: i32 = 5000;

    fn at(t0: Instant, ms: u64) -> Instant {
        t0 + Duration::from_millis(ms)
    }

    fn pixels() -> Drawn {
        Drawn { pixels: Pixels::Raster, seq: None, access: true }
    }

    fn clip(x: f32) -> Prim {
        Prim::Clip(Some(RectF::new(x, 0.0, 100.0, 20.0)))
    }

    /// A list of four prims; `n` changes only the second.
    fn list(n: u64) -> Vec<Prim> {
        vec![Prim::Opacity(1.0), clip(n as f32), Prim::Clip(None), Prim::Opacity(0.5)]
    }

    fn icon() -> Bitmap {
        Bitmap::new(2, 1, (1..=8).collect())
    }

    /// [`list`] with `icon` drawn last.
    fn with(icon: &Bitmap, n: u64) -> Vec<Prim> {
        let mut prims = list(n);
        prims.push(Prim::Bitmap { rect: RectF::new(4.0, 4.0, 32.0, 16.0), bitmap: icon.clone(), src: None });
        prims
    }

    fn known(prim: Prim) -> Lenient<Piece> {
        Lenient::Known(Piece::Prim(prim))
    }

    /// About a mebibyte of text: a frame far bigger than a socket's buffer
    /// (on Linux about 200 KiB). `n` changes it, so each frame sends it.
    const BIG: usize = 1 << 20;

    /// A frame of [`BIG`] text, a new one for each `n`.
    fn big(n: u64) -> Vec<Prim> {
        let style = TextStyle { size: 13.0, weight: 400, color: Color::WHITE, mono: false, read: 0, tracking: 0.0, italic: false };
        vec![Prim::Opacity(1.0), Prim::Text { pos: (0.0, 0.0), text: format!("{n} {}", "a".repeat(BIG)), style }]
    }

    /// `fd` is ready for `events` (`POLLIN`, `POLLOUT`) within [`WAIT_MS`].
    fn ready(fd: BorrowedFd<'_>, events: libc::c_short) -> bool {
        let mut fd = libc::pollfd { fd: fd.as_raw_fd(), events, revents: 0 };
        // SAFETY: one valid pollfd for the length of the call.
        unsafe { libc::poll(&mut fd, 1, WAIT_MS) > 0 }
    }

    /// A frame the program sent, and the bitmaps that came just before it.
    struct Sent {
        seq: u32,
        epoch: u64,
        body: Delta,
        bitmaps: Vec<(u64, u32, u32, OwnedFd)>,
        /// The `Forget`s that came between the frame before and this one.
        forgotten: Vec<u64>,
        /// Its hints, as the socket carries them.
        hints: Option<Vec<u8>>,
        /// The window in logical points and its scale, as the frame says (T44c).
        size: Option<(f32, f32)>,
        scale: Option<f64>,
        /// Settings' motion switch the frame was drawn with (T38c).
        motion: Option<bool>,
    }

    /// The daemon's end of the program's socket.
    struct Daemon {
        end: UnixStream,
        inbox: Inbox,
    }

    /// The program's end (for `wanted`) and the daemon on the other.
    fn socket() -> (OwnedFd, Daemon) {
        let (program, daemon) = UnixStream::pair().unwrap();
        (program.into(), Daemon { end: daemon, inbox: Inbox::default() })
    }

    impl Daemon {
        /// The socket has bytes or its end within [`WAIT_MS`].
        fn readable(&self) -> bool {
            ready(self.end.as_fd(), libc::POLLIN)
        }

        /// Read all the socket has now, without waiting: the program's
        /// side is empty after it. `false` when the program closed its end.
        fn drain(&mut self) -> bool {
            loop {
                match self.inbox.fill(self.end.as_fd()) {
                    Ok(Filled::Bytes(_)) => {}
                    Ok(Filled::Closed) => return false,
                    Err(err) if err.kind() == io::ErrorKind::WouldBlock => return true,
                    Err(err) => panic!("the daemon's end does not read: {err}"),
                }
            }
        }

        /// One read of the socket: `false` when the program closed its end.
        fn fill(&mut self) -> bool {
            match self.inbox.fill(self.end.as_fd()) {
                Ok(Filled::Bytes(_)) => true,
                Ok(Filled::Closed) => false,
                Err(err) if err.kind() == io::ErrorKind::WouldBlock => true,
                Err(err) => panic!("the daemon's end does not read: {err}"),
            }
        }

        /// A whole message already read, with the memfd of a `Bitmap`.
        fn read(&mut self) -> Option<(ToDaemon, Option<OwnedFd>)> {
            let msg = self.inbox.read::<ToDaemon>()?.expect("the program's message reads");
            let fd = matches!(msg, ToDaemon::Bitmap { .. }).then(|| self.inbox.take_fd().expect("a Bitmap comes with its memfd"));
            Some((msg, fd))
        }

        /// The program's next message.
        fn next(&mut self) -> (ToDaemon, Option<OwnedFd>) {
            loop {
                if let Some(msg) = self.read() {
                    return msg;
                }
                assert!(self.readable(), "the program sent nothing more");
                assert!(self.fill(), "the program closed the socket before its next message");
            }
        }

        /// `Hello`, naming the program: the version it says.
        fn hello(&mut self) -> u32 {
            match self.next().0 {
                ToDaemon::Hello { app, build, version } => {
                    assert_eq!((app.as_str(), build.as_str()), (APP, BUILD), "Hello names the program");
                    version
                }
                other => panic!("the first message on a new socket is Hello, got {other:?}"),
            }
        }

        /// The next `Frame`, with the bitmaps sent and forgotten before it.
        fn frame(&mut self) -> Sent {
            let (mut bitmaps, mut forgotten) = (Vec::new(), Vec::new());
            loop {
                match self.next() {
                    (ToDaemon::Bitmap { id, w, h }, fd) => bitmaps.push((id, w, h, fd.unwrap())),
                    (ToDaemon::Forget { id }, _) => forgotten.push(id),
                    (ToDaemon::Frame { seq, epoch, body, hints, size, scale, motion }, _) => return Sent { seq, epoch, body, bitmaps, forgotten, hints, size, scale, motion },
                    (other, _) => panic!("between frames only bitmaps and Forget, got {other:?}"),
                }
            }
        }

        /// The program closed its end: what came before the end, read.
        /// Fails when the socket stays open.
        fn hangs_up(&mut self) -> Vec<ToDaemon> {
            let mut left = Vec::new();
            loop {
                while let Some((msg, _)) = self.read() {
                    left.push(msg);
                }
                assert!(self.readable(), "the program keeps the socket open");
                if !self.fill() {
                    return left;
                }
            }
        }

        /// The daemon closes its end, at once. Not by `drop` alone: a
        /// test of this binary that starts a process (`fc-list`, the
        /// binary itself) has a copy of every descriptor until its `exec`,
        /// and the socket stays open while that copy lives — the program's
        /// write then waits for room instead of breaking (T49d). `shutdown`
        /// closes the socket itself, whoever holds a descriptor of it.
        fn closes(self) {
            self.end.shutdown(std::net::Shutdown::Both).expect("the daemon's end shuts down");
        }

        fn say(&mut self, msg: &ToApp) {
            let mut out = Outbox::default();
            out.push(msg, None).unwrap();
            assert!(out.flush(self.end.as_fd()).unwrap(), "the daemon's message went at once");
        }
    }

    /// A window drawn once as pixels at `t0`, then wanted, `Hello` read.
    fn shown() -> (Scene, Daemon, Instant) {
        let t0 = Instant::now();
        let mut scene = Scene::new(APP, BUILD);
        assert_eq!(scene.frame(&list(0), SIZE, t0), pixels(), "before wanted the window is pixels");
        let (fd, mut daemon) = socket();
        scene.wanted(fd);
        daemon.hello();
        (scene, daemon, t0)
    }

    /// Levels of what was logged on this thread.
    #[derive(Clone, Default)]
    struct Logs(Arc<Mutex<Vec<tracing::Level>>>);

    impl Logs {
        fn count(&self, at_least: tracing::Level) -> usize {
            self.0.lock().unwrap().iter().filter(|level| **level <= at_least).count()
        }
    }

    impl tracing::Subscriber for Logs {
        fn enabled(&self, _: &tracing::Metadata<'_>) -> bool {
            true
        }
        fn new_span(&self, _: &tracing::span::Attributes<'_>) -> tracing::span::Id {
            tracing::span::Id::from_u64(1)
        }
        fn record(&self, _: &tracing::span::Id, _: &tracing::span::Record<'_>) {}
        fn record_follows_from(&self, _: &tracing::span::Id, _: &tracing::span::Id) {}
        fn event(&self, event: &tracing::Event<'_>) {
            self.0.lock().unwrap().push(*event.metadata().level());
        }
        fn enter(&self, _: &tracing::span::Id) {}
        fn exit(&self, _: &tracing::span::Id) {}
    }

    /// `wanted` → `Hello`; the first frame is the whole list with its bitmap
    /// before it (a sealed memfd of its pixels); each next one only what
    /// changed between the kept start and end, in the same epoch, numbers
    /// growing, each commit tagged with the frame it shows. What the daemon
    /// builds from them is the program's list.
    #[test]
    fn hello_then_whole_then_deltas() {
        let (mut scene, mut daemon, t0) = shown();
        daemon.say(&ToApp::Welcome { hints: 0 });
        assert!(!scene.heard(), "Welcome keeps the scene");
        let icon = icon();

        let drawn = scene.frame(&with(&icon, 1), SIZE, at(t0, TICK));
        let whole = daemon.frame();
        assert_eq!(drawn.seq, Some(whole.seq), "the commit is tagged with the frame just sent");
        assert_eq!(whole.bitmaps.len(), 1, "the icon goes before the frame that shows it");
        let (id, w, h, fd) = whole.bitmaps.into_iter().next().unwrap();
        assert_eq!((id, w, h), (icon.id(), 2, 1));
        let sealed = Sealed::open(fd, w, h).expect("the bitmap's memfd is sealed and big enough");
        assert_eq!(sealed.pixels(), icon.rgba.as_slice(), "the memfd holds the icon's pixels");
        assert_eq!((whole.body.front, whole.body.back), (0, 0), "the first frame is whole");
        let mut mirror = Vec::new();
        whole.body.apply(&mut mirror).unwrap();
        assert_eq!(mirror.len(), 5, "one piece per prim");
        assert_eq!(mirror[..4], list(1).into_iter().map(known).collect::<Vec<_>>()[..]);
        let Lenient::Known(Piece::Bitmap { rect, bitmap, src: None }) = &mirror[4] else { panic!("the icon is a bitmap piece: {:?}", mirror[4]) };
        assert_eq!((*rect, bitmap.width, bitmap.height), (RectF::new(4.0, 4.0, 32.0, 16.0), 2, 1));

        let mut last = whole.seq;
        for n in 2..6 {
            let drawn = scene.frame(&with(&icon, n), SIZE, at(t0, n * TICK));
            let sent = daemon.frame();
            assert!(sent.bitmaps.is_empty(), "frame {n}: the icon went once");
            assert!(sent.seq > last, "frame {n}: numbers grow ({} after {last})", sent.seq);
            assert_eq!(drawn.seq, Some(sent.seq), "frame {n}: the commit is tagged with it");
            assert_eq!(sent.epoch, whole.epoch, "frame {n}: a delta of the same generation");
            assert_eq!((sent.body.front, sent.body.back), (1, 3), "frame {n}: the kept start and end");
            assert_eq!(sent.body.middle, vec![known(clip(n as f32))], "frame {n}: only the changed prim");
            sent.body.apply(&mut mirror).unwrap();
            last = sent.seq;
        }
        assert_eq!(mirror[..4], list(5).into_iter().map(known).collect::<Vec<_>>()[..], "the daemon's list is the program's");
    }

    /// `unwanted`: the socket closes with no frame after it, and the very
    /// next frame is pixels with its tree, mid-motion. A new `wanted` starts
    /// a new socket: `Hello`, the whole list, its bitmap again, and a frame
    /// number past every one sent before (the XML: never anew).
    #[test]
    fn unwanted_rasters_at_once() {
        let (mut scene, mut daemon, t0) = shown();
        let icon = icon();
        let mut last = 0;
        for n in 1..6 {
            let drawn = scene.frame(&with(&icon, n), SIZE, at(t0, n * TICK));
            last = daemon.frame().seq;
            assert_eq!(drawn.seq, Some(last));
        }
        scene.unwanted();
        assert!(scene.socket().is_none(), "unwanted: no socket to watch");
        let left = daemon.hangs_up();
        assert!(left.is_empty(), "nothing after unwanted: {left:?}");
        assert_eq!(scene.frame(&with(&icon, 5), SIZE, at(t0, 5 * TICK)), pixels(), "the frame right after unwanted is pixels");
        assert_eq!(scene.frame(&with(&icon, 6), SIZE, at(t0, 6 * TICK)), pixels(), "and so on, in motion");

        let (fd, mut again) = socket();
        scene.wanted(fd);
        again.hello();
        let drawn = scene.frame(&with(&icon, 7), SIZE, at(t0, 7 * TICK));
        let whole = again.frame();
        assert_eq!((whole.body.front, whole.body.back, whole.body.middle.len()), (0, 0, 5), "a new socket starts with the whole list");
        assert_eq!(whole.bitmaps.len(), 1, "the new daemon gets the icon again");
        assert!(whole.seq > last, "the frame number goes on past {last} on the new socket, got {}", whole.seq);
        assert_eq!(drawn.seq, Some(whole.seq));
    }

    /// The daemon's `Gone`, its end closing, and a write that finds it
    /// closed: each time pixels from the next frame (or this one), the
    /// socket closed, and it is logged. The compositor's `unwanted` after
    /// `Gone` changes nothing; a new `wanted` goes on numbering.
    #[test]
    fn gone_falls_back_to_pixels() {
        let logs = Logs::default();
        let _logs = tracing::subscriber::set_default(logs.clone());
        let (mut scene, mut daemon, t0) = shown();
        scene.frame(&list(1), SIZE, at(t0, TICK));
        let first = daemon.frame().seq;

        let before = logs.count(tracing::Level::INFO);
        daemon.say(&ToApp::Gone);
        assert!(scene.heard(), "Gone: the window draws again, as pixels");
        assert!(logs.count(tracing::Level::INFO) > before, "Gone is logged");
        assert!(scene.socket().is_none(), "Gone: no socket to watch");
        assert!(daemon.hangs_up().is_empty(), "Gone: the socket closes, nothing after it");
        assert_eq!(scene.frame(&list(2), SIZE, at(t0, 2 * TICK)), pixels());
        scene.unwanted();
        assert_eq!(scene.frame(&list(3), SIZE, at(t0, 3 * TICK)), pixels(), "unwanted after Gone: still pixels");

        let (fd, mut broken) = socket();
        scene.wanted(fd);
        broken.hello();
        scene.frame(&list(4), SIZE, at(t0, 4 * TICK));
        let second = broken.frame().seq;
        assert!(second > first, "after Gone and a new wanted the number goes on: {second} after {first}");
        let before = logs.count(tracing::Level::WARN);
        broken.closes();
        assert!(scene.heard(), "the daemon's end closed: pixels");
        assert!(logs.count(tracing::Level::WARN) > before, "a broken socket is a warning");
        assert!(scene.socket().is_none());
        assert_eq!(scene.frame(&list(5), SIZE, at(t0, 5 * TICK)), pixels());

        let (fd, mut cut) = socket();
        scene.wanted(fd);
        cut.hello();
        cut.closes();
        let before = logs.count(tracing::Level::WARN);
        assert_eq!(scene.frame(&list(6), SIZE, at(t0, 6 * TICK)), pixels(), "a socket that broke under the write: this frame is pixels");
        assert!(logs.count(tracing::Level::WARN) > before, "a failed write is a warning");
        assert!(scene.socket().is_none());
    }

    /// A configure per frame while an edge is dragged: a 1×1 buffer
    /// stretched to each new size, the scene sent and tagged, no raster and
    /// no tree; once it rests, a raster at the last size. As pixels, a new
    /// size rasters as before.
    #[test]
    fn resize_commits_1x1() {
        let (mut scene, mut daemon, t0) = shown();
        scene.frame(&list(1), SIZE, at(t0, TICK));
        daemon.frame();
        let widths = [660, 680, 700, 720];
        let mut last = t0;
        for (i, w) in (2..).zip(widths) {
            last = at(t0, i * TICK);
            let drawn = scene.frame(&list(i), (w, 480), last);
            let sent = daemon.frame();
            assert_eq!(drawn.pixels, Pixels::OnePixel, "{w}×480: a 1×1 buffer, no raster");
            assert_eq!(drawn.seq, Some(sent.seq), "{w}×480: the scene goes and the commit is tagged");
            assert!(!drawn.access, "{w}×480: no tree while resizing");
        }
        assert_eq!(scene.rest_at(), Some(last + REST), "pixels {REST:?} after the last configure");
        let drawn = scene.frame(&list(5), (720, 480), last + REST);
        assert_eq!(drawn.pixels, Pixels::Raster, "at rest: a raster at the new size");
        assert!(drawn.seq.is_some(), "the rest raster stays a scene commit");
        assert!(drawn.access);

        let mut local = Scene::new(APP, BUILD);
        assert_eq!(local.frame(&list(1), SIZE, t0), pixels());
        assert_eq!(local.frame(&list(1), (700, 480), at(t0, TICK)), pixels(), "as pixels a new size rasters, as before");
    }

    /// The tree for assistive clients goes with each raster (T17b, the
    /// coordinator's rule; was `access_only_at_rest`): every frame as
    /// pixels; as a scene with the raster of each second in motion too — a
    /// screen reader that comes mid-motion and an action through the tree
    /// do not wait for the motion to end — never with a frame that keeps
    /// the old pixels, and with the raster at rest; a change after rest is
    /// motion again.
    #[test]
    fn access_with_each_raster() {
        let (mut scene, mut daemon, t0) = shown();
        let mut trees = 0;
        for n in 1..=156 {
            let drawn = scene.frame(&list(n), SIZE, at(t0, n * TICK));
            daemon.frame();
            assert_eq!(drawn.access, drawn.pixels == Pixels::Raster, "frame {n} in motion ({:?}): the tree with a raster, none without", drawn.pixels);
            trees += usize::from(drawn.access);
        }
        assert!(trees >= 2, "in 2.5 s of motion the raster of each second brings the tree: {trees} trees");
        let rest = scene.rest_at().expect("a frame waits for its raster");
        let drawn = scene.frame(&list(156), SIZE, rest);
        assert_eq!((drawn.pixels, drawn.access), (Pixels::Raster, true), "at rest: the raster and the tree");
        assert_eq!(scene.rest_at(), None, "nothing waits after the rest raster");
        let click = rest + Duration::from_millis(500);
        let drawn = scene.frame(&list(157), SIZE, click);
        assert!(!drawn.access, "a change after rest: no tree yet");
        assert_eq!(scene.rest_at(), Some(click + REST));

        let mut local = Scene::new(APP, BUILD);
        for n in 0..5 {
            assert!(local.frame(&list(n), SIZE, at(t0, n * TICK)).access, "as pixels frame {n} has its tree, as before");
        }
    }

    /// When a scene rasters: its window's first frame (the compositor maps
    /// a window with a buffer); not the first frame of a motion; in motion
    /// at least once a second, not each frame; then after 150 ms at rest.
    #[test]
    fn rasters_first_at_rest_and_each_second_in_motion() {
        let t0 = Instant::now();
        let mut scene = Scene::new(APP, BUILD);
        let (fd, mut daemon) = socket();
        scene.wanted(fd);
        daemon.hello();
        let first = scene.frame(&list(0), SIZE, t0);
        daemon.frame();
        assert_eq!(first.pixels, Pixels::Raster, "the window's first frame rasters");
        assert!(first.seq.is_some(), "and is a scene commit");
        assert_eq!(scene.rest_at(), None, "the first frame is rastered: nothing waits");

        let start = at(t0, 5000);
        let mut rasters = Vec::new();
        let mut end = start;
        for k in 0..=156 {
            end = start + Duration::from_millis(k * TICK);
            let drawn = scene.frame(&list(k + 1), SIZE, end);
            daemon.frame();
            match drawn.pixels {
                Pixels::Raster => rasters.push(end),
                Pixels::Keep => {}
                Pixels::OnePixel => panic!("frame {k}: a 1×1 buffer without a new size"),
            }
            assert!(drawn.seq.is_some(), "frame {k}: a scene commit");
        }
        assert!(rasters.first() != Some(&start), "a motion's first frame goes as a scene: its raster can wait");
        // A raster comes only with a frame: the change after one waits at
        // most a second, and is a frame after it.
        let slack = Duration::from_millis(2 * TICK);
        let mut since = start;
        for when in rasters.iter().chain([&end]) {
            assert!(*when - since <= STALE + slack, "in motion pixels at least every {STALE:?}: {:?} without", *when - since);
            since = *when;
        }
        assert!(rasters.len() <= 3, "in 2.5 s of motion a raster about each second, got {}", rasters.len());

        assert_eq!(scene.rest_at(), Some(end + REST), "pixels {REST:?} after the last frame");
        let drawn = scene.frame(&list(157), SIZE, end + REST);
        assert_eq!(drawn.pixels, Pixels::Raster, "at rest the frame rasters");
    }

    /// The Wayland connection broke: the socket closes with nothing after
    /// it, the window is pixels, and on the new compositor's `wanted` the
    /// daemon gets the whole list and the bitmap again — what the old one
    /// was sent is forgotten.
    #[test]
    fn lost_wayland_resets() {
        let (mut scene, mut daemon, t0) = shown();
        let icon = icon();
        scene.frame(&with(&icon, 1), SIZE, at(t0, TICK));
        daemon.frame();
        scene.frame(&with(&icon, 2), SIZE, at(t0, 2 * TICK));
        daemon.frame();
        scene.lost();
        assert!(scene.socket().is_none(), "lost: no socket");
        assert!(daemon.hangs_up().is_empty(), "lost: the socket closes, nothing after it");
        assert_eq!(scene.frame(&with(&icon, 2), SIZE, at(t0, 3 * TICK)), pixels(), "the window back on the new desktop is pixels");

        let (fd, mut again) = socket();
        scene.wanted(fd);
        again.hello();
        scene.frame(&with(&icon, 2), SIZE, at(t0, 4 * TICK));
        let whole = again.frame();
        assert_eq!((whole.body.front, whole.body.back, whole.body.middle.len()), (0, 0, 5), "the same list goes whole: nothing kept from before");
        assert_eq!(whole.bitmaps.len(), 1, "the icon goes again");
    }

    /// No global (a local NovaOS): every frame is pixels with its tree, no
    /// tag, no timer; reading, `unwanted` and a lost connection change
    /// nothing.
    #[test]
    fn without_the_global_every_frame_is_pixels() {
        let t0 = Instant::now();
        let mut scene = Scene::new(APP, BUILD);
        for n in 0..20 {
            let size = (SIZE.0 + n as u32 * 10, SIZE.1);
            assert_eq!(scene.frame(&list(n % 3), size, at(t0, n * TICK)), pixels(), "frame {n}");
            assert_eq!(scene.rest_at(), None, "frame {n}: no rest timer");
        }
        assert!(scene.socket().is_none());
        assert!(!scene.heard());
        scene.unwanted();
        scene.lost();
        assert_eq!(scene.frame(&list(0), SIZE, at(t0, 400)), pixels());
    }

    /// T17b (2): a bitmap no longer in the list goes to the daemon as
    /// `Forget{id}` — or the daemon keeps every snapshot of nova-view it
    /// was ever sent. It comes once, between frames (with the frame that
    /// drops the bitmap or right after it); a bitmap still shown is not
    /// forgotten; one that comes back goes again with its memfd. A new
    /// socket's daemon has nothing to forget.
    #[test]
    fn forget_bitmaps_that_left() {
        let (mut scene, mut daemon, t0) = shown();
        let (stays, leaves) = (icon(), icon());
        let both = |n| {
            let mut prims = with(&stays, n);
            prims.push(Prim::Bitmap { rect: RectF::new(40.0, 4.0, 32.0, 16.0), bitmap: leaves.clone(), src: None });
            prims
        };
        scene.frame(&both(1), SIZE, at(t0, TICK));
        let first = daemon.frame();
        assert_eq!(first.bitmaps.iter().map(|b| b.0).collect::<Vec<_>>(), [stays.id(), leaves.id()], "both bitmaps go before the frame");
        assert!(first.forgotten.is_empty(), "nothing to forget before the first frame");

        let mut forgotten = Vec::new();
        for n in 2..=3 {
            scene.frame(&with(&stays, n), SIZE, at(t0, n * TICK));
            let sent = daemon.frame();
            assert!(sent.bitmaps.is_empty(), "frame {n}: no bitmap is new");
            forgotten.extend(sent.forgotten);
        }
        assert_eq!(forgotten, [leaves.id()], "the bitmap that left is forgotten once, the one that stays is not");

        scene.frame(&both(4), SIZE, at(t0, 4 * TICK));
        let back = daemon.frame();
        assert_eq!(back.bitmaps.iter().map(|b| b.0).collect::<Vec<_>>(), [leaves.id()], "the bitmap that came back goes again: the daemon forgot it");
        assert!(back.forgotten.is_empty(), "nothing left with frame 4: {:?}", back.forgotten);

        scene.unwanted();
        let (fd, mut again) = socket();
        scene.wanted(fd);
        again.hello();
        for n in 5..=6 {
            scene.frame(&list(n), SIZE, at(t0, n * TICK));
            let sent = again.frame();
            assert!(sent.forgotten.is_empty(), "frame {n}: the new daemon was sent no bitmap, it forgets none: {:?}", sent.forgotten);
        }
    }

    /// T17b (3): the daemon is stuck and reads nothing: the queue of what
    /// waits for the socket does not grow without end — past its bound the
    /// window goes back to pixels with a warning and the socket closes.
    /// The bound lets a whole frame of a mebibyte and one more wait (a
    /// daemon that reads late, [`tail_goes_when_the_socket_takes_it`]) and
    /// gives up before 48 MiB unread.
    #[test]
    fn stuck_daemon_falls_back_to_pixels() {
        let logs = Logs::default();
        let _logs = tracing::subscriber::set_default(logs.clone());
        let (mut scene, mut daemon, t0) = shown();
        let mut gave_up = None;
        for n in 1..=48 {
            let before = logs.count(tracing::Level::WARN);
            let drawn = scene.frame(&big(n), SIZE, at(t0, n * TICK));
            if drawn == pixels() {
                assert!(logs.count(tracing::Level::WARN) > before, "frame {n}: giving up on a stuck daemon is a warning");
                gave_up = Some(n);
                break;
            }
            assert!(drawn.seq.is_some(), "frame {n}: still a scene");
        }
        let n = gave_up.expect("48 MiB the daemon did not read, and the window is still a scene: the queue grows without bound");
        assert!(n > 2, "two frames of a mebibyte wait for a daemon that reads late; the window gave up at frame {n}");
        assert!(scene.socket().is_none(), "gave up: no socket to watch");
        daemon.hangs_up();
        assert_eq!(scene.frame(&big(n + 1), SIZE, at(t0, (n + 1) * TICK)), pixels(), "and pixels after it");
    }

    /// T17b (5): a whole frame bigger than the socket's buffer, the daemon
    /// reading only later. The commit is already tagged with the frame, so
    /// without its rest the daemon has a `SceneCommit` and no `Frame`, and
    /// (after T35) no `Allow` comes, no frame callback, no next frame to
    /// carry the rest. So the core says it has a rest ([`Scene::pending`]:
    /// watch the socket for writing), the loop calls [`Scene::wrote`] when
    /// the socket takes more, and the frame arrives whole with no new frame
    /// of the program; once it all went, `pending` is off (a write watch
    /// left on would spin the loop). A daemon that closes its end under
    /// the rest: pixels, a warning.
    #[test]
    fn tail_goes_when_the_socket_takes_it() {
        let logs = Logs::default();
        let _logs = tracing::subscriber::set_default(logs.clone());
        let (mut scene, mut daemon, t0) = shown();
        let drawn = scene.frame(&big(1), SIZE, at(t0, TICK));
        let seq = drawn.seq.expect("the commit is tagged with the frame");
        assert!(daemon.fill());
        assert!(daemon.read().is_none(), "the frame fits in the socket: the test needs a bigger one");
        assert!(scene.pending(), "the frame's rest waits for the socket: watch it for writing");

        let mut rounds = 0;
        let (got, body) = loop {
            rounds += 1;
            assert!(rounds < 1000, "the frame never came whole");
            assert!(daemon.drain(), "the program closed the socket under the frame");
            if let Some((msg, _)) = daemon.read() {
                match msg {
                    ToDaemon::Frame { seq, body, .. } => break (seq, body),
                    other => panic!("only the frame's rest, got {other:?}"),
                }
            }
            assert!(scene.pending(), "the frame is not whole at the daemon yet, its rest waits (round {rounds})");
            let socket = scene.socket().expect("still a scene");
            assert!(ready(socket, libc::POLLOUT), "the daemon read all: the socket takes more");
            assert!(!scene.wrote(), "round {rounds}: the rest goes, the scene stays");
        };
        assert_eq!(got, seq, "the frame of the tagged commit");
        let mut mirror = Vec::new();
        body.apply(&mut mirror).unwrap();
        assert_eq!(mirror, big(1).into_iter().map(known).collect::<Vec<_>>(), "the whole frame, nothing cut");
        assert!(!scene.pending(), "all went: no write watch");

        scene.frame(&list(2), SIZE, at(t0, 2 * TICK));
        daemon.frame();
        assert!(!scene.pending(), "a small frame goes at once");

        scene.frame(&big(3), SIZE, at(t0, 3 * TICK));
        assert!(scene.pending());
        daemon.closes();
        let before = logs.count(tracing::Level::WARN);
        assert!(scene.wrote(), "the daemon's end closed under the rest: pixels");
        assert!(logs.count(tracing::Level::WARN) > before, "a broken socket is a warning");
        assert!(scene.socket().is_none());
        assert!(!scene.pending(), "pixels: nothing to write");
        assert_eq!(scene.frame(&list(4), SIZE, at(t0, 4 * TICK)), pixels());
    }

    /// T17b (4): `Hello` says the version of the feed's `app` module, the
    /// one the daemon checks (T25), not a number of the program's own that
    /// can drift from it. Checked on the source: today both are 1.
    #[test]
    fn hello_says_the_feeds_version() {
        let mut scene = Scene::new(APP, BUILD);
        let (fd, mut daemon) = socket();
        scene.wanted(fd);
        assert_eq!(daemon.hello(), nova_remote_feed::app::VERSION);
        let source = include_str!("scene.rs");
        let code = &source[..source.find("#[cfg(test)]").expect("scene.rs has its tests")];
        assert!(!code.contains("const VERSION"), "scene.rs keeps a Hello version of its own: take nova_remote_feed::app::VERSION");
    }

    // T27: the hints the app's draw puts go with the frame.

    const SAVE: RectF = RectF { x: 10.0, y: 20.0, w: 80.0, h: 32.0 };

    /// `Welcome.hints` taking only `kind`: its bit in [`HintKind::ALL`].
    fn takes(kind: HintKind) -> u32 {
        1 << HintKind::ALL.iter().position(|k| *k == kind).unwrap()
    }

    /// The daemon's `Welcome` taking `hints`, heard: the window stays a
    /// scene. Whether the window draws again for it is T38b's
    /// ([`welcome_draws_again_with_its_hints`]), not asked here.
    fn welcome(scene: &mut Scene, daemon: &mut Daemon, hints: u32) {
        daemon.say(&ToApp::Welcome { hints });
        scene.heard();
        assert!(scene.socket().is_some(), "Welcome keeps the scene");
    }

    /// A glass button as an app lays it out: pressable, at rest.
    fn button() -> Glass {
        let theme = nova_theme::Theme::from_json(include_str!("../../../../design/tokens.json")).unwrap();
        Glass::button(32.0, Tint::Clear, &Ground::new(theme.palette(nova_theme::Mode::Light), false)).pressed(Press::REST)
    }

    /// The hints of a frame as the daemon reads them.
    fn hints_of(sent: &Sent) -> Option<Vec<Lenient<Hint>>> {
        sent.hints.as_deref().map(|bytes| wire::decode(bytes).unwrap_or_else(|err| panic!("frame {}: its hints do not read: {err:?}", sent.seq)))
    }

    /// A window of pixels draws with the recording off (local NovaOS:
    /// prims as before). A scene's draw records: the pressable glass drawn
    /// in it goes with the next frame as `Press{id, rect, glass}`, the body
    /// the same list as without hints; nothing drawn outside the draw is
    /// in it; a draw that put nothing sends an empty list (`None` would
    /// keep the last). Back to pixels: off again.
    #[test]
    fn hints_collected_during_draw() {
        let t0 = Instant::now();
        let mut scene = Scene::new(APP, BUILD);
        assert!(!scene.draw(hint::recording), "a window of pixels draws with the recording off");
        assert_eq!(scene.frame(&list(0), SIZE, t0), pixels());
        let (fd, mut daemon) = socket();
        scene.wanted(fd);
        daemon.hello();
        welcome(&mut scene, &mut daemon, takes(HintKind::Press));

        let mut prims = list(1);
        let on = scene.draw(|| {
            prims.extend(button().prims("save", SAVE));
            hint::recording()
        });
        assert!(on, "a scene's draw records");
        assert!(!hint::recording(), "off again after the draw");
        button().prims("late", RectF::new(100.0, 20.0, 80.0, 32.0));
        assert!(scene.frame(&prims, SIZE, at(t0, TICK)).seq.is_some(), "the frame goes as a scene");
        let sent = daemon.frame();
        assert_eq!(hints_of(&sent), Some(vec![Lenient::Known(Hint::Press { id: "save".into(), rect: SAVE, glass: button() })]), "the draw's Press goes with its frame");
        let mut mirror = Vec::new();
        sent.body.apply(&mut mirror).unwrap();
        assert_eq!(mirror, prims.iter().cloned().map(known).collect::<Vec<_>>(), "the body is the list drawn");

        scene.draw(|| ());
        scene.frame(&list(2), SIZE, at(t0, 2 * TICK));
        assert_eq!(hints_of(&daemon.frame()), Some(vec![]), "a draw that put nothing says so");

        scene.unwanted();
        assert!(!scene.draw(hint::recording), "back to pixels: the recording is off");
    }

    /// A kind the daemon's `Welcome` did not take is not sent: the program
    /// moves it itself, in frames (a viewer that does not move it).
    #[test]
    fn kinds_the_daemon_did_not_take_are_not_sent() {
        let (mut scene, mut daemon, t0) = shown();
        welcome(&mut scene, &mut daemon, takes(HintKind::Scroll));
        let mut prims = list(1);
        scene.draw(|| prims.extend(button().prims("save", SAVE)));
        scene.frame(&prims, SIZE, at(t0, TICK));
        let hints = hints_of(&daemon.frame()).unwrap_or_default();
        assert!(hints.is_empty(), "no Press for a daemon that took only Scroll: {hints:?}");
    }

    // T38: the viewer scrolls a list itself; the app's scrollers lay out
    // at the offset it says (`Scrolled`) and do not move by themselves.

    use crate::{reach, Look, ScrollSource, Scroller};
    use nova_paint::hint::Axis;

    /// A list seen 200 px high, under a toolbar: not the window's height.
    const VIEW: RectF = RectF { x: 0.0, y: 60.0, w: 640.0, h: 200.0 };

    fn tokens() -> nova_theme::Theme {
        nova_theme::Theme::from_json(include_str!("../../../../design/tokens.json")).unwrap()
    }

    /// The look of the frame drawn at `now`, motion on.
    fn look(theme: &nova_theme::Theme, now: Instant) -> Look<'_> {
        Look { size: (SIZE.0 as f32, SIZE.1 as f32), theme, mode: nova_theme::Mode::Light, focused: true, scale: 1.0, now, motion: true, strip: None }
    }

    /// [`shown`], its daemon taking the hints of scrolling.
    fn scrolling() -> (Scene, Daemon, Instant) {
        let (mut scene, mut daemon, t0) = shown();
        welcome(&mut scene, &mut daemon, takes(HintKind::Scroll));
        (scene, daemon, t0)
    }

    /// `Scrolled` of a daemon that does not say the frame the Mac scrolled
    /// from (0, T38c): taken whatever the program did since.
    fn scrolled(key: &str, offset: f32, serial: u32) -> ToApp {
        ToApp::Scrolled { key: key.into(), offset, serial, frame: 0 }
    }

    /// What `scrolled()` of `nova-shell-ui` puts for a page: it knows no
    /// serial (`nova-shell-ui` does not see the app's scrollers).
    fn page_hint(laid: f32) -> Hint {
        Hint::Scroll { key: "page".into(), axis: Axis::Vertical, range: (1, 3), view: VIEW, laid, max: 800.0, serial: 0, stiff: false }
    }

    /// `Scrolled{key, offset, serial}` is the app putting the offset there
    /// itself: the keyed scroller's next `frame` gives it as it is (the
    /// layout clamps it, not the scroller), halted, no band — a glide it
    /// had stops; another key's scroller keeps its own. Taken once: the
    /// next frames go by the app's offset. Two before a frame: the last.
    /// Each `Scrolled` of a list the Mac was sent the hint of draws a
    /// frame at once (T38b): the Mac waits for one at its offset.
    #[test]
    fn scrolled_moves_offset_as_program_move() {
        let theme = tokens();
        let (mut scene, mut daemon, t0) = scrolling();
        let mut files = Scroller::default().keyed("files");
        let mut other = Scroller::default().keyed("other");
        // The list's hint went to the Mac: it scrolls the list by it. Its
        // scroller is laid out in the same draw (T38c: a hint goes only for
        // a key whose scroller worked in the draw).
        let hint = Hint::Scroll { key: "files".into(), axis: Axis::Vertical, range: (0, 1), view: VIEW, laid: 0.0, max: 900.0, serial: 0, stiff: false };
        let first = look(&theme, t0);
        scene.draw(|| {
            files.frame(&first, 0.0);
            hint::put(hint);
        });
        scene.frame(&list(0), SIZE, t0);
        daemon.frame();
        // A notch the server took before: it would glide on for frames.
        files.scroll(15.0, ScrollSource::Wheel, 1000, false);
        daemon.say(&scrolled("files", 300.0, 1));
        assert!(scene.heard(), "Scrolled: the window draws at once");
        assert!(scene.socket().is_some(), "Scrolled keeps the scene");
        let now = look(&theme, at(t0, TICK));
        let (moved, over, kept) = scene.draw(|| (files.frame(&now, 0.0), files.over(), other.frame(&now, 10.0)));
        assert_eq!((moved, over), (300.0, 0.0), "the frame lays out at the viewer's offset, past no edge");
        assert_eq!(kept, 10.0, "another key's scroller keeps its offset");
        files.laid(300.0);
        assert!(!files.moving(), "halted as by the app: the notch does not glide on, no frames are asked for");

        let now = look(&theme, at(t0, 2 * TICK));
        assert_eq!(scene.draw(|| files.frame(&now, 280.0)), 280.0, "taken once: then the app's own offset (a row brought into sight)");
        files.laid(280.0);

        daemon.say(&scrolled("files", 400.0, 2));
        daemon.say(&scrolled("files", 450.0, 3));
        assert!(scene.heard(), "two Scrolled: the window draws");
        let now = look(&theme, at(t0, 3 * TICK));
        assert_eq!(scene.draw(|| files.frame(&now, 280.0)), 450.0, "two before a frame: the last one");
        files.laid(450.0);

        daemon.say(&scrolled("files", 5000.0, 4));
        assert!(scene.heard(), "past the end too: the window draws");
        let now = look(&theme, at(t0, 4 * TICK));
        assert_eq!(scene.draw(|| files.frame(&now, 450.0)), 5000.0, "as it is: the layout clamps it");
        files.laid(1000.0);
        let now = look(&theme, at(t0, 5 * TICK));
        let (rest, over) = scene.draw(|| (files.frame(&now, 1000.0), files.over()));
        assert_eq!((rest, over), (1000.0, 0.0), "it rests where the layout stopped it, no band at the end");
        assert!(!files.moving() && !files.stretched(), "nothing springs back: the viewer moves it");
    }

    /// The frame after the app laid out at a `Scrolled` says so: each
    /// `Scroll` hint of that key carries its `serial` (the daemon holds a
    /// click until it; Mac sees the program caught up), 0 before any —
    /// also the hint `scrolled()` of `nova-shell-ui` put, which knows no
    /// serial — and keeps it in the frames after.
    #[test]
    fn the_frame_after_a_scrolled_says_its_serial() {
        let theme = tokens();
        let (mut scene, mut daemon, t0) = scrolling();
        let mut files = Scroller::default().keyed("files");
        let mut page = Scroller::default().keyed("page");
        let mut frame = |scene: &mut Scene, daemon: &mut Daemon, n: u64, at_files: f32, at_page: f32| {
            let now = look(&theme, at(t0, n * TICK));
            let laid = scene.draw(|| {
                let laid = (files.frame(&now, at_files).clamp(0.0, 900.0), page.frame(&now, at_page).clamp(0.0, 800.0));
                files.laid(laid.0);
                page.laid(laid.1);
                files.hint(Axis::Vertical, (0, 1), VIEW, 900.0);
                hint::put(page_hint(laid.1));
                laid
            });
            scene.frame(&list(n), SIZE, at(t0, n * TICK));
            (laid, hints_of(&daemon.frame()).expect("a draw's hints go with its frame"))
        };
        let files_hint = |laid: f32, serial: u32| Hint::Scroll { key: "files".into(), axis: Axis::Vertical, range: (0, 1), view: VIEW, laid, max: 900.0, serial, stiff: false };
        let paged = |laid: f32, serial: u32| {
            let Hint::Scroll { key, axis, range, view, max, stiff, .. } = page_hint(laid) else { unreachable!() };
            Lenient::Known(Hint::Scroll { key, axis, range, view, laid, max, serial, stiff })
        };

        let (_, hints) = frame(&mut scene, &mut daemon, 1, 40.0, 0.0);
        assert_eq!(hints, [Lenient::Known(files_hint(40.0, 0)), paged(0.0, 0)], "before the viewer scrolled: serial 0");

        daemon.say(&scrolled("files", 300.0, 5));
        daemon.say(&scrolled("page", 120.0, 7));
        assert!(scene.heard(), "the viewer scrolled both: the window draws at once");
        let (laid, hints) = frame(&mut scene, &mut daemon, 2, 40.0, 0.0);
        assert_eq!(laid, (300.0, 120.0), "both laid out at the viewer's offsets");
        assert_eq!(hints, [Lenient::Known(files_hint(300.0, 5)), paged(120.0, 7)], "each hint says the serial its key was laid out at");

        let (_, hints) = frame(&mut scene, &mut daemon, 3, 300.0, 120.0);
        assert_eq!(hints, [Lenient::Known(files_hint(300.0, 5)), paged(120.0, 7)], "and keeps saying it");
    }

    /// `Scrolled` for a key no scroller of the window has: one warning,
    /// every offset as it was, the scene goes on; it does not come up in
    /// later frames. A known key's is no warning.
    #[test]
    fn unknown_key_warns() {
        let logs = Logs::default();
        let _logs = tracing::subscriber::set_default(logs.clone());
        tracing::callsite::rebuild_interest_cache();
        let theme = tokens();
        let (mut scene, mut daemon, t0) = scrolling();
        let mut files = Scroller::default().keyed("files");
        let mut frame = |scene: &mut Scene, daemon: &mut Daemon, n: u64, at_files: f32| {
            let now = look(&theme, at(t0, n * TICK));
            let laid = scene.draw(|| {
                let laid = files.frame(&now, at_files).clamp(0.0, 900.0);
                files.laid(laid);
                // The list's hint, as the app's layout puts it: the key is known.
                hint::put(Hint::Scroll { key: "files".into(), axis: Axis::Vertical, range: (1, 2), view: VIEW, laid, max: 900.0, serial: 0, stiff: false });
                laid
            });
            scene.frame(&list(n), SIZE, at(t0, n * TICK));
            daemon.frame();
            laid
        };
        frame(&mut scene, &mut daemon, 1, 40.0);
        let before = logs.count(tracing::Level::WARN);
        daemon.say(&scrolled("nope", 500.0, 1));
        assert!(!scene.heard(), "an unknown key: no frame for it (T38b), and the scene goes on");
        assert!(scene.socket().is_some(), "an unknown key does not end the scene");
        assert_eq!(frame(&mut scene, &mut daemon, 2, 40.0), 40.0, "the list stays where it was");
        assert_eq!(logs.count(tracing::Level::WARN) - before, 1, "one warning for the unknown key");
        assert_eq!(frame(&mut scene, &mut daemon, 3, 40.0), 40.0);
        assert_eq!(logs.count(tracing::Level::WARN) - before, 1, "it does not come up again");

        daemon.say(&scrolled("files", 300.0, 2));
        assert!(scene.heard(), "a known key: the window draws at once");
        assert_eq!(frame(&mut scene, &mut daemon, 4, 40.0), 300.0, "a known key moves its list");
        assert_eq!(logs.count(tracing::Level::WARN) - before, 1, "and is no warning");
    }

    /// While the viewer scrolls the window, the app's scrollers make no
    /// motion of their own: fingers past the start pull no band, a notch
    /// does not glide, nothing asks for more frames — the Mac moves it,
    /// and the server's frame would fight its motion. What they took then
    /// does not come back as pixels again; then they move as before.
    /// Only a list whose hint went to the Mac (T38c): it is sent first.
    #[test]
    fn remote_has_no_overscroll() {
        let theme = tokens();
        let (mut scene, mut daemon, t0) = scrolling();
        let mut files = Scroller::default().keyed("files");
        let (_, sent) = hinted(&mut scene, &mut daemon, &mut files, t0, 0);
        assert_eq!(hints_of(&sent), Some(vec![files_hint(40.0)]), "the list's hint went to the Mac");
        let mut time = 1000;
        let mut n = 0;
        let mut frame = |scene: &mut Scene, files: &mut Scroller, at_files: f32| {
            n += 1;
            let now = look(&theme, at(t0, n * TICK));
            let drawn = scene.draw(|| (files.frame(&now, at_files), files.over()));
            files.laid(drawn.0.clamp(0.0, 1000.0));
            drawn
        };
        for k in 0..6 {
            files.scroll(-30.0, ScrollSource::Finger, time, false);
            time += 17;
            assert_eq!(frame(&mut scene, &mut files, 0.0), (0.0, 0.0), "pull {k}: not past the start, no band");
            assert!(!files.stretched(), "pull {k}: not stretched");
        }
        files.scroll(0.0, ScrollSource::Finger, time, true);
        files.scroll(15.0, ScrollSource::Wheel, time, false);
        for k in 0..20 {
            assert_eq!(frame(&mut scene, &mut files, 0.0), (0.0, 0.0), "frame {k} after the lift and a notch: still");
        }
        assert!(!files.moving() && !files.stretched(), "nothing moves by itself: the window asks for no frames");

        scene.unwanted();
        assert_eq!(frame(&mut scene, &mut files, 0.0), (0.0, 0.0), "pixels again: what the scene's frames took does not move it now");
        assert!(!files.moving());
        time += 500;
        files.scroll(15.0, ScrollSource::Wheel, time, false);
        let glide: Vec<f32> = (0..30).map(|_| frame(&mut scene, &mut files, 0.0).0).collect();
        assert!(glide.iter().any(|at| *at > 0.0), "as pixels a notch glides as before: {glide:?}");
    }

    /// A daemon that took no scrolling (a viewer that does not scroll a
    /// list itself): the app scrolls as before, with its glide and band,
    /// and lays out only what is seen.
    #[test]
    fn without_the_scroll_kind_it_moves_itself() {
        let theme = tokens();
        let (mut scene, mut daemon, t0) = shown();
        welcome(&mut scene, &mut daemon, takes(HintKind::Press));
        let mut files = Scroller::default().keyed("files");
        let (mut at_files, mut pulled, mut glided) = (0.0, false, false);
        let mut time = 1000;
        for n in 1..=60u64 {
            match n {
                1..=6 => files.scroll(-30.0, ScrollSource::Finger, time, false),
                7 => files.scroll(0.0, ScrollSource::Finger, time, true),
                30 => files.scroll(15.0, ScrollSource::Wheel, time, false),
                _ => {}
            }
            time += 17;
            let now = look(&theme, at(t0, n * TICK));
            let (wanted, over, reached) = scene.draw(|| (files.frame(&now, at_files), files.over(), reach(VIEW)));
            assert_eq!(reached, VIEW, "frame {n}: what is seen, no more");
            pulled |= over < 0.0;
            at_files = wanted.clamp(0.0, 1000.0);
            glided |= n > 30 && at_files > 0.0;
            files.laid(at_files);
        }
        assert!(pulled, "the fingers pulled the band past the start");
        assert!(glided, "the notch glided");
    }

    /// `reach`: while the viewer scrolls the window, the view and the
    /// window's height (of its last frame) more above and below it; the
    /// view itself outside the app's draw, as pixels, and for a daemon
    /// that took no scrolling.
    #[test]
    fn reach_remote_adds_a_window_each_way() {
        let (mut scene, _daemon, _) = scrolling();
        let h = SIZE.1 as f32;
        let far = RectF::new(VIEW.x, VIEW.y - h, VIEW.w, VIEW.h + 2.0 * h);
        assert_eq!(scene.draw(|| reach(VIEW)), far, "a window's height more each way");
        assert_eq!(reach(VIEW), VIEW, "outside the draw: the view");
        scene.unwanted();
        assert_eq!(scene.draw(|| reach(VIEW)), VIEW, "as pixels: the view");

        let (mut pressing, mut daemon, _) = shown();
        welcome(&mut pressing, &mut daemon, takes(HintKind::Press));
        assert_eq!(pressing.draw(|| reach(VIEW)), VIEW, "a daemon that took presses only: the app scrolls itself, the view");
    }

    /// Inside the app's draw it knows which kinds the daemon took
    /// (`hint::accepted`): to draw a motion at rest with its hint, or move
    /// it itself. A daemon that took scrolling: Scroll yes, the others no;
    /// one that took presses: the other way round; as pixels, before and
    /// after the draw: none.
    #[test]
    fn the_draw_knows_the_kinds_the_daemon_took() {
        let every = || HintKind::ALL.iter().map(|k| hint::accepted(*k)).collect::<Vec<bool>>();
        let only = |kind: HintKind| HintKind::ALL.iter().map(|k| *k == kind).collect::<Vec<bool>>();
        let none = vec![false; HintKind::ALL.len()];
        let mut pixels = Scene::new(APP, BUILD);
        assert_eq!(pixels.draw(every), none, "a window of pixels: none");

        let (mut scene, _daemon, _) = scrolling();
        assert_eq!(every(), none, "outside the draw: none");
        assert_eq!(scene.draw(every), only(HintKind::Scroll), "a daemon that took scrolling: Scroll alone");
        assert_eq!(every(), none, "after the draw: none");

        let (mut pressing, mut daemon, _) = shown();
        welcome(&mut pressing, &mut daemon, takes(HintKind::Press));
        assert_eq!(pressing.draw(every), only(HintKind::Press), "a daemon that took presses: Press alone");
        pressing.unwanted();
        assert_eq!(pressing.draw(every), none, "back to pixels: none");
    }

    // T38b: the compositor's `wanted` draws at once, before the daemon's
    // `Welcome` says which hints it takes; the window draws again when it
    // does, so the first notch of the Mac's wheel after it connected
    // scrolls the list there.

    /// The `Scroll` hint the keyed list of [`hinted`] puts at `laid`.
    fn files_hint(laid: f32) -> Lenient<Hint> {
        Lenient::Known(Hint::Scroll { key: "files".into(), axis: Axis::Vertical, range: (0, 1), view: VIEW, laid, max: 900.0, serial: 0, stiff: false })
    }

    /// The app's draw of frame `n` at `t0`: a pressable button, then the
    /// keyed list `files` the app would put at 40 with its hint; where the
    /// list was laid out, and the frame sent (the body [`list`]).
    fn hinted(scene: &mut Scene, daemon: &mut Daemon, files: &mut Scroller, t0: Instant, n: u64) -> (f32, Sent) {
        let theme = tokens();
        let now = look(&theme, at(t0, n * TICK));
        let laid = scene.draw(|| {
            button().prims("save", SAVE);
            let laid = files.frame(&now, 40.0).clamp(0.0, 900.0);
            files.laid(laid);
            files.hint(Axis::Vertical, (0, 1), VIEW, 900.0);
            laid
        });
        assert!(scene.frame(&list(n), SIZE, at(t0, n * TICK)).seq.is_some(), "frame {n} goes as a scene");
        (laid, daemon.frame())
    }

    fn pressed() -> Lenient<Hint> {
        Lenient::Known(Hint::Press { id: "save".into(), rect: SAVE, glass: button() })
    }

    /// The order of a real connection: the frame drawn right after
    /// `wanted` goes before `Welcome`, with no hints. `Welcome` taking
    /// scrolling: the window draws again (`heard`), still a scene, and that
    /// frame carries the list's `Scroll` hint — a delta on the same socket,
    /// not the list anew. Then it does not draw again by itself. The first
    /// `Scrolled` draws at once: that frame lays the list out where the Mac
    /// scrolled it and says the `Scrolled`'s serial (the daemon holds a
    /// click until it).
    #[test]
    fn welcome_draws_again_with_its_hints() {
        let (mut scene, mut daemon, t0) = shown();
        let mut files = Scroller::default().keyed("files");
        let (_, first) = hinted(&mut scene, &mut daemon, &mut files, t0, 1);
        assert_eq!(first.hints, None, "before Welcome the draw records nothing: the first frame goes with no hints");

        daemon.say(&ToApp::Welcome { hints: takes(HintKind::Scroll) });
        assert!(scene.heard(), "Welcome took scrolling after the frame went without its hint: the window draws again");
        assert!(scene.socket().is_some(), "drawing again, the window stays a scene");
        let (_, again) = hinted(&mut scene, &mut daemon, &mut files, t0, 2);
        assert_eq!(hints_of(&again), Some(vec![files_hint(40.0)]), "the frame drawn for Welcome carries the list's hint");
        assert_eq!((again.epoch, again.body.front, again.body.back), (first.epoch, 1, 2), "a delta on the same socket, not the list anew");
        assert!(!scene.heard(), "nothing more said: the window does not draw again");

        daemon.say(&scrolled("files", 120.0, 1));
        assert!(scene.heard(), "the Mac's first notch: the window draws at once");
        assert!(scene.socket().is_some(), "still a scene");
        let (laid, sent) = hinted(&mut scene, &mut daemon, &mut files, t0, 3);
        assert_eq!(laid, 120.0, "the list lays out where the Mac scrolled it");
        let at_notch = Hint::Scroll { key: "files".into(), axis: Axis::Vertical, range: (0, 1), view: VIEW, laid: 120.0, max: 900.0, serial: 1, stiff: false };
        assert_eq!(hints_of(&sent), Some(vec![Lenient::Known(at_notch)]), "that frame is at the new offset and says the notch's serial");
        assert!(!scene.heard(), "nothing more said: the window does not draw again");
    }

    /// The kinds the daemon takes change: the window draws again, and the
    /// frame carries the hints of the kinds taken now — one more kind, one
    /// fewer; a new socket of a viewer that takes other kinds, the same.
    #[test]
    fn other_kinds_draw_again() {
        let (mut scene, mut daemon, t0) = shown();
        let mut files = Scroller::default().keyed("files");
        welcome(&mut scene, &mut daemon, takes(HintKind::Press));
        let (_, sent) = hinted(&mut scene, &mut daemon, &mut files, t0, 1);
        assert_eq!(hints_of(&sent), Some(vec![pressed()]), "presses taken: the Press alone");

        daemon.say(&ToApp::Welcome { hints: takes(HintKind::Press) | takes(HintKind::Scroll) });
        assert!(scene.heard(), "scrolling taken too: the window draws again");
        assert!(scene.socket().is_some(), "still a scene");
        let (_, sent) = hinted(&mut scene, &mut daemon, &mut files, t0, 2);
        assert_eq!(hints_of(&sent), Some(vec![pressed(), files_hint(40.0)]), "the frame drawn for it carries the Scroll hint too");

        daemon.say(&ToApp::Welcome { hints: takes(HintKind::Press) });
        assert!(scene.heard(), "scrolling no longer taken: the window draws again");
        let (_, sent) = hinted(&mut scene, &mut daemon, &mut files, t0, 3);
        assert_eq!(hints_of(&sent), Some(vec![pressed()]), "and its frame has no Scroll hint");

        scene.unwanted();
        let (fd, mut daemon) = socket();
        scene.wanted(fd);
        daemon.hello();
        let (_, whole) = hinted(&mut scene, &mut daemon, &mut files, t0, 4);
        assert_eq!(whole.hints, None, "a new socket: its first frame goes before its Welcome");
        daemon.say(&ToApp::Welcome { hints: takes(HintKind::Scroll) });
        assert!(scene.heard(), "a viewer that takes scrolling: the window draws again");
        let (_, sent) = hinted(&mut scene, &mut daemon, &mut files, t0, 5);
        assert_eq!(hints_of(&sent), Some(vec![files_hint(40.0)]), "with the Scroll hint");
    }

    /// No redraw where nothing changed for the hints: a `Welcome` that
    /// takes no kind, the same kinds said again, a socket with nothing
    /// more — one frame each would be wasted on an idle window.
    #[test]
    fn welcome_that_changes_nothing_draws_nothing() {
        let (mut scene, mut daemon, t0) = shown();
        let mut files = Scroller::default().keyed("files");
        hinted(&mut scene, &mut daemon, &mut files, t0, 1);
        daemon.say(&ToApp::Welcome { hints: 0 });
        assert!(!scene.heard(), "a Welcome that takes no kind: the frame sent is right as it is");
        assert!(scene.socket().is_some(), "still a scene");

        let (mut scene, mut daemon, t0) = shown();
        welcome(&mut scene, &mut daemon, takes(HintKind::Scroll));
        let (_, sent) = hinted(&mut scene, &mut daemon, &mut files, t0, 1);
        assert_eq!(hints_of(&sent), Some(vec![files_hint(40.0)]));
        daemon.say(&ToApp::Welcome { hints: takes(HintKind::Scroll) });
        assert!(!scene.heard(), "the same kinds again: no frame more");
        assert!(!scene.heard(), "nothing said: no frame more");
        assert!(scene.socket().is_some(), "still a scene");

        // A daemon that took no scrolling: its Scrolled is warned of and
        // skipped, no frame for it.
        let logs = Logs::default();
        let _logs = tracing::subscriber::set_default(logs.clone());
        tracing::callsite::rebuild_interest_cache();
        let (mut scene, mut daemon, t0) = shown();
        welcome(&mut scene, &mut daemon, takes(HintKind::Press));
        hinted(&mut scene, &mut daemon, &mut files, t0, 1);
        let before = logs.count(tracing::Level::WARN);
        daemon.say(&scrolled("files", 300.0, 1));
        assert!(!scene.heard(), "Scrolled with no scrolling taken: no frame for it");
        assert_eq!(logs.count(tracing::Level::WARN) - before, 1, "one warning for it");
        assert!(scene.socket().is_some(), "still a scene");
    }
    // T44b: a Settings page turning (`Hint::Turn`) whose page left shows
    // pictures (the wallpapers' miniatures). The program puts `leaving` as
    // prims; on the socket it goes as a frame's body does, each picture a
    // `Piece::Bitmap` by `blob_of`, and its pictures count as shown.

    /// `Hint::Turn` as the daemon reads it: `leaving` in the form of a
    /// frame's body.
    #[derive(serde::Deserialize)]
    enum TurnOnWire {
        Turn { leaving: Vec<Lenient<Piece>> },
    }

    /// The miniature of the page left, where it was drawn.
    fn miniature(picture: &Bitmap) -> Prim {
        Prim::Bitmap { rect: RectF::new(40.0, 4.0, 32.0, 16.0), bitmap: picture.clone(), src: None }
    }

    /// The turn Settings puts while the page with `picture` is left.
    fn turn_from(picture: &Bitmap, ago_ms: u32) -> Hint {
        let leaving = vec![Prim::Opacity(0.25), miniature(picture)];
        Hint::Turn { event: 1, ago_ms, page: (1, 3), area: RectF::new(0.0, 0.0, 640.0, 480.0), side: 1.0, leaving }
    }

    /// The window of a daemon taking `Turn` that showed `picture` on its
    /// old page (frame 1) and is now turning to `list(2)`: its draw puts
    /// the turn, then the frame.
    fn turning(scene: &mut Scene, daemon: &mut Daemon, picture: &Bitmap, t0: Instant) -> Drawn {
        welcome(scene, daemon, takes(HintKind::Turn));
        scene.frame(&with(picture, 1), SIZE, at(t0, TICK));
        assert_eq!(daemon.frame().bitmaps.len(), 1, "the old page's picture went with it");
        scene.draw(|| hint::put(turn_from(picture, 0)));
        scene.frame(&list(2), SIZE, at(t0, 2 * TICK))
    }

    /// T44b (1): a turn with a picture in `leaving` goes with its frame:
    /// the window stays a scene, nothing is warned of, and the picture is
    /// in `leaving` as in a frame's body, a `Piece::Bitmap` by `blob_of`,
    /// the prims before it as they are.
    #[test]
    fn a_turn_with_a_picture_goes_as_a_scene() {
        let logs = Logs::default();
        let _logs = tracing::subscriber::set_default(logs.clone());
        tracing::callsite::rebuild_interest_cache();
        let (mut scene, mut daemon, t0) = shown();
        let picture = icon();
        let before = logs.count(tracing::Level::WARN);
        let drawn = turning(&mut scene, &mut daemon, &picture, t0);
        assert!(drawn.seq.is_some(), "the frame with the turn goes as a scene, not pixels: {drawn:?}");
        assert!(scene.socket().is_some(), "still a scene");
        assert_eq!(logs.count(tracing::Level::WARN), before, "no warning: the frame was sent");
        let sent = daemon.frame();
        assert_eq!(drawn.seq, Some(sent.seq));
        let bytes = sent.hints.as_deref().expect("the frame's hints");
        let hints: Vec<Lenient<TurnOnWire>> = wire::decode(bytes).expect("the hints read as a list");
        let [Lenient::Known(TurnOnWire::Turn { leaving })] = &hints[..] else { panic!("one Turn the daemon reads, got {} hints, {:?}", hints.len(), hints.iter().map(Lenient::known).map(|h| h.is_some()).collect::<Vec<_>>()) };
        let picture_piece = Piece::of(&miniature(&picture), &mut blob_of);
        assert!(matches!(&picture_piece, Piece::Bitmap { bitmap, .. } if bitmap.blob == blob_of(&picture)), "the test's own check: a picture by blob_of");
        assert_eq!(leaving, &vec![known(Prim::Opacity(0.25)), Lenient::Known(picture_piece)], "leaving as a frame's body: the prim, then the picture by blob_of");
    }

    /// T44b (2): the pictures of `leaving` count as shown: while a turn
    /// that shows the picture goes (with each frame, and with a frame sent
    /// without a draw, whose hints the daemon keeps), the program does not
    /// ask the daemon to forget it, nor sends it again. Once the turn is
    /// over (a draw that puts no turn), it is forgotten, once. A new
    /// socket in the middle of a turn gets the picture before the frame.
    /// A frame's `Forget`s come after it: the daemon reads them with the
    /// next frame ([`Sent::forgotten`]).
    #[test]
    fn pictures_of_leaving_count_as_shown() {
        let (mut scene, mut daemon, t0) = shown();
        let picture = icon();
        assert!(turning(&mut scene, &mut daemon, &picture, t0).seq.is_some(), "the frame with the turn goes as a scene");
        let mut going = vec![daemon.frame()];
        scene.draw(|| hint::put(turn_from(&picture, 125)));
        scene.frame(&list(3), SIZE, at(t0, 3 * TICK));
        going.push(daemon.frame());
        scene.frame(&list(4), SIZE, at(t0, 4 * TICK));
        going.push(daemon.frame());
        assert_eq!(going[2].hints, None, "a frame without a draw: the daemon keeps the last hints, the turn with the picture");
        // The turn over: a draw that puts none.
        scene.draw(|| ());
        scene.frame(&list(5), SIZE, at(t0, 5 * TICK));
        going.push(daemon.frame());
        for (n, sent) in (2..).zip(&going) {
            assert!(sent.forgotten.is_empty(), "the picture of leaving is shown while the turn goes: not forgotten before frame {n}, got {:?}", sent.forgotten);
            assert!(sent.bitmaps.is_empty(), "frame {n}: the daemon has it, not sent again");
        }
        let mut forgotten = Vec::new();
        for n in 6..=7 {
            scene.draw(|| ());
            scene.frame(&list(n), SIZE, at(t0, n * TICK));
            forgotten.extend(daemon.frame().forgotten);
        }
        assert_eq!(forgotten, [picture.id()], "the turn over: the picture is forgotten, once");

        scene.unwanted();
        let (fd, mut again) = socket();
        scene.wanted(fd);
        again.hello();
        welcome(&mut scene, &mut again, takes(HintKind::Turn));
        scene.draw(|| hint::put(turn_from(&picture, 200)));
        assert!(scene.frame(&list(8), SIZE, at(t0, 8 * TICK)).seq.is_some(), "a new socket mid-turn: a scene");
        let sent = again.frame();
        assert_eq!(sent.bitmaps.iter().map(|b| b.0).collect::<Vec<_>>(), [picture.id()], "the new daemon gets the picture of leaving before the frame");
    }

    // ---- T44c: the window's size in points and its scale go with each frame ----

    /// T44c (1): on NovaOS the window is drawn at the real resolution
    /// (`wp_viewport`), so the compositor's `Surface` says the buffer's
    /// pixels at scale 1 (1280×960 for a window of 640×480 points at 2).
    /// The program says what the Mac needs itself: every frame on the
    /// socket carries the window's size in logical points and its scale —
    /// the first, whole one and each delta after it; a new size and a new
    /// scale (the window moved to another screen) from the frame they
    /// come with, though the compositor sends no new `Surface` while the
    /// window is a scene.
    #[test]
    fn each_frame_says_its_size_in_points_and_scale() {
        let (mut scene, mut daemon, t0) = shown();
        scene.scaled(2.0);
        scene.frame(&list(1), SIZE, at(t0, TICK));
        let whole = daemon.frame();
        assert_eq!(whole.size, Some((640.0, 480.0)), "the first frame says the window in points, not its buffer's 1280×960");
        assert_eq!(whole.scale, Some(2.0), "and its scale: the Mac draws 2 pixels a point");
        scene.frame(&list(2), SIZE, at(t0, 2 * TICK));
        let delta = daemon.frame();
        assert_eq!((delta.size, delta.scale), (Some((640.0, 480.0)), Some(2.0)), "a delta says them too");

        for (n, w) in (3..).zip([660, 700, 720]) {
            scene.frame(&list(n), (w, 480), at(t0, n * TICK));
            let sent = daemon.frame();
            assert_eq!(sent.size, Some((w as f32, 480.0)), "an edge dragged to {w}: the frame says the new size");
            assert_eq!(sent.scale, Some(2.0), "{w}×480: the scale stays");
        }

        scene.scaled(1.5);
        scene.frame(&list(6), (720, 480), at(t0, 6 * TICK));
        let moved = daemon.frame();
        assert_eq!((moved.size, moved.scale), (Some((720.0, 480.0)), Some(1.5)), "on a screen of 1.5: the next frame says it");
    }

    /// T44c (1): the scale said before the window becomes a scene goes
    /// with its first frame, and with the first frame on a new socket.
    #[test]
    fn the_scale_said_before_goes_with_the_first_frame() {
        let t0 = Instant::now();
        let mut scene = Scene::new(APP, BUILD);
        scene.scaled(2.0);
        assert_eq!(scene.frame(&list(0), SIZE, t0), pixels(), "pixels before wanted");
        let (fd, mut daemon) = socket();
        scene.wanted(fd);
        daemon.hello();
        scene.frame(&list(1), SIZE, at(t0, TICK));
        let first = daemon.frame();
        assert_eq!((first.size, first.scale), (Some((640.0, 480.0)), Some(2.0)), "the first frame of the scene");

        scene.unwanted();
        scene.frame(&list(2), (800, 600), at(t0, 2 * TICK));
        let (fd, mut again) = socket();
        scene.wanted(fd);
        again.hello();
        scene.frame(&list(3), (800, 600), at(t0, 3 * TICK));
        let first = again.frame();
        assert_eq!((first.size, first.scale), (Some((800.0, 600.0)), Some(2.0)), "the first frame on a new socket, at the size it took as pixels");
    }

    // T38c:
    // (1) a keyed scroller gives up its own motion only once its key's
    // `Scroll` hint went on this socket, and a `Scroll` hint goes only for
    // a key whose scroller worked in the draw; (2) a `Scrolled` the Mac
    // began before the frame where the app put the part elsewhere itself
    // is dropped; (3) each frame says Settings' motion switch.

    /// `Scrolled` of the Mac that scrolled `key` from the program's frame
    /// `frame` (its `seq`).
    fn scrolled_from(key: &str, offset: f32, serial: u32, frame: u32) -> ToApp {
        ToApp::Scrolled { key: key.into(), offset, serial, frame }
    }

    /// The keys of the `Scroll` hints of a frame sent.
    fn scroll_keys(sent: &Sent) -> Vec<String> {
        let hints = hints_of(sent).unwrap_or_else(|| panic!("frame {}: a draw's hints go with it", sent.seq));
        hints
            .into_iter()
            .filter_map(|hint| match hint {
                Lenient::Known(Hint::Scroll { key, .. }) => Some(key),
                _ => None,
            })
            .collect()
    }

    /// Frame `n` of a window with two keyed lists 0 to 1000, `files` and
    /// `disks`, each moved on from `laid` and laid out clamped: `files`
    /// puts its hint, `disks` only when `hint` (a list keyed but not yet
    /// given its hint). What `disks`' scroller asked, its band, the frame.
    fn two_lists(scene: &mut Scene, daemon: &mut Daemon, lists: (&mut Scroller, &mut Scroller), laid: &mut (f32, f32), t0: Instant, n: u64, hint: bool) -> (f32, f32, Sent) {
        let (files, disks) = lists;
        let theme = tokens();
        let now = look(&theme, at(t0, n * TICK));
        let drawn = scene.draw(|| {
            let wanted = (files.frame(&now, laid.0), disks.frame(&now, laid.1));
            let over = disks.over();
            *laid = (wanted.0.clamp(0.0, 1000.0), wanted.1.clamp(0.0, 1000.0));
            files.laid(laid.0);
            disks.laid(laid.1);
            files.hint(Axis::Vertical, (0, 1), VIEW, 1000.0);
            if hint {
                disks.hint(Axis::Vertical, (1, 2), VIEW, 1000.0);
            }
            (wanted.1, over)
        });
        assert!(scene.frame(&list(n), SIZE, at(t0, n * TICK)).seq.is_some(), "frame {n} goes as a scene");
        (drawn.0, drawn.1, daemon.frame())
    }

    /// T38c (1): the daemon took scrolling, but the Mac scrolls only a list
    /// whose hint it was sent. A keyed list with no hint (an app keyed by
    /// T47 before T48 gave it its hint) scrolls on the server as locally:
    /// a notch glides and asks for frames, while the hinted list beside it
    /// stays where the Mac put it. Once its hint went, it too moves nothing
    /// itself. A new socket starts with no hint sent: it moves itself again.
    #[test]
    fn a_keyed_scroller_without_its_hint_sent_moves_itself() {
        let (mut scene, mut daemon, t0) = scrolling();
        let (mut files, mut disks) = (Scroller::default().keyed("files"), Scroller::default().keyed("disks"));
        let mut laid = (40.0, 0.0);
        let mut time = 1000;
        let (_, _, sent) = two_lists(&mut scene, &mut daemon, (&mut files, &mut disks), &mut laid, t0, 1, false);
        assert_eq!(scroll_keys(&sent), ["files"], "only the list with its hint");

        files.scroll(15.0, ScrollSource::Wheel, time, false);
        disks.scroll(15.0, ScrollSource::Wheel, time, false);
        let mut glide = Vec::new();
        for n in 2..=30 {
            time += 17;
            let (wanted, _, _) = two_lists(&mut scene, &mut daemon, (&mut files, &mut disks), &mut laid, t0, n, false);
            glide.push((wanted, disks.moving()));
            assert_eq!(laid.0, 40.0, "frame {n}: the hinted list stays where the Mac has it");
        }
        let moved = glide.iter().filter(|(at, _)| *at > 0.0).count();
        assert!(moved >= 3, "the list without its hint glides on the server over frames: {glide:?}");
        assert!(glide.iter().any(|(_, moving)| *moving), "and asks for frames while it glides: {glide:?}");
        assert!(!files.moving(), "the hinted list asks for none");

        // Its hint goes now: from the next frame on the Mac moves it.
        let (_, _, sent) = two_lists(&mut scene, &mut daemon, (&mut files, &mut disks), &mut laid, t0, 31, true);
        assert_eq!(scroll_keys(&sent), ["files", "disks"], "both hints went");
        let rest = laid.1;
        time += 500;
        disks.scroll(15.0, ScrollSource::Wheel, time, false);
        for n in 32..=50 {
            let (wanted, over, _) = two_lists(&mut scene, &mut daemon, (&mut files, &mut disks), &mut laid, t0, n, true);
            assert_eq!((wanted, over), (rest, 0.0), "frame {n}: its hint went, a notch moves it no more on the server");
        }
        assert!(!disks.moving(), "nothing asks for frames");

        // Another viewer: a new socket, no hint sent on it yet.
        scene.unwanted();
        let (fd, mut daemon) = socket();
        scene.wanted(fd);
        daemon.hello();
        welcome(&mut scene, &mut daemon, takes(HintKind::Scroll));
        two_lists(&mut scene, &mut daemon, (&mut files, &mut disks), &mut laid, t0, 51, false);
        time += 500;
        disks.scroll(15.0, ScrollSource::Wheel, time, false);
        let glide: Vec<f32> = (52..=80).map(|n| two_lists(&mut scene, &mut daemon, (&mut files, &mut disks), &mut laid, t0, n, false).0).collect();
        assert!(glide.iter().any(|at| *at > rest), "a hint of the socket before does not count: it glides again: {glide:?}");
    }

    /// T38c (1): a `Scroll` hint goes only for a key whose scroller worked
    /// in the draw. The page hint `scrolled()` of `nova-shell-ui` puts for
    /// Settings while their page's scroller has no key (T48 before T47),
    /// and the hint of a keyed scroller not laid out in this draw, do not
    /// go: the Mac does not take over a list the app goes on moving by
    /// itself. Not a warning each frame. Its `Scrolled` is then of a key
    /// never hinted: warned of and skipped. Once the page's scroller is
    /// keyed and laid out, its hint goes and the Mac scrolls the page.
    #[test]
    fn a_scroll_hint_goes_only_for_a_scroller_that_worked_in_the_draw() {
        let logs = Logs::default();
        let _logs = tracing::subscriber::set_default(logs.clone());
        tracing::callsite::rebuild_interest_cache();
        let theme = tokens();
        let (mut scene, mut daemon, t0) = scrolling();
        let mut files = Scroller::default().keyed("files");
        let sidebar = Scroller::default().keyed("sidebar");
        let before = logs.count(tracing::Level::WARN);
        for n in 1..=3 {
            let now = look(&theme, at(t0, n * TICK));
            scene.draw(|| {
                let laid = files.frame(&now, 40.0).clamp(0.0, 900.0);
                files.laid(laid);
                files.hint(Axis::Vertical, (0, 1), VIEW, 900.0);
                // The page's, put by the shell's layout, its scroller unkeyed.
                hint::put(page_hint(0.0));
                // A keyed scroller whose part was not laid out this draw.
                sidebar.hint(Axis::Vertical, (1, 2), VIEW, 300.0);
            });
            scene.frame(&list(n), SIZE, at(t0, n * TICK));
            assert_eq!(scroll_keys(&daemon.frame()), ["files"], "frame {n}: only the hint of the scroller laid out in the draw");
        }
        assert!(logs.count(tracing::Level::WARN) - before <= 1, "a hint left out is no warning every frame");

        let before = logs.count(tracing::Level::WARN);
        daemon.say(&scrolled_from("page", 300.0, 1, 3));
        assert!(!scene.heard(), "the page's hint never went: no frame for its Scrolled");
        assert_eq!(logs.count(tracing::Level::WARN) - before, 1, "warned of once");
        assert!(scene.socket().is_some(), "the scene goes on");

        let mut page = Scroller::default().keyed("page");
        let mut frame = |scene: &mut Scene, daemon: &mut Daemon, n: u64, at_page: f32| {
            let now = look(&theme, at(t0, n * TICK));
            let laid = scene.draw(|| {
                let laid = page.frame(&now, at_page).clamp(0.0, 800.0);
                page.laid(laid);
                hint::put(page_hint(laid));
                laid
            });
            scene.frame(&list(n), SIZE, at(t0, n * TICK));
            (laid, daemon.frame())
        };
        let (_, sent) = frame(&mut scene, &mut daemon, 4, 0.0);
        assert_eq!(scroll_keys(&sent), ["page"], "the page's scroller keyed and laid out: its hint goes");
        daemon.say(&scrolled_from("page", 300.0, 2, sent.seq));
        assert!(scene.heard(), "now the Mac scrolls the page: the window draws");
        assert_eq!(frame(&mut scene, &mut daemon, 5, 0.0).0, 300.0, "laid out where the Mac scrolled it");
    }

    /// T38c (2): Settings' page coasts on the Mac and a section is clicked.
    /// The app puts the new page at the top itself (the offset it lays the
    /// page out at is not the one laid last, and no `Scrolled` put it
    /// there); a `Scrolled` the Mac began from a frame before that one is
    /// of the old page and is dropped: the new page stays at the top, a
    /// frame is drawn all the same so that its hint confirms the serial
    /// (T55b), and it is no warning (an ordinary race). The
    /// sidebar, which the app did not move, takes a `Scrolled` from that
    /// frame. One from the frame where the page moved, or later, is taken,
    /// and so is one of an older daemon, which says no frame (0).
    #[test]
    fn a_scrolled_begun_before_the_app_moved_the_part_is_dropped() {
        let logs = Logs::default();
        let _logs = tracing::subscriber::set_default(logs.clone());
        tracing::callsite::rebuild_interest_cache();
        let theme = tokens();
        let (mut scene, mut daemon, t0) = scrolling();
        let (mut page, mut side) = (Scroller::default().keyed("page"), Scroller::default().keyed("sidebar"));
        let mut frame = |scene: &mut Scene, daemon: &mut Daemon, n: u64, at_page: f32, at_side: f32| {
            let now = look(&theme, at(t0, n * TICK));
            let laid = scene.draw(|| {
                let laid = (page.frame(&now, at_page).clamp(0.0, 800.0), side.frame(&now, at_side).clamp(0.0, 400.0));
                page.laid(laid.0);
                side.laid(laid.1);
                hint::put(page_hint(laid.0));
                side.hint(Axis::Vertical, (0, 1), VIEW, 400.0);
                laid
            });
            scene.frame(&list(n), SIZE, at(t0, n * TICK));
            (laid, daemon.frame())
        };
        let (_, first) = frame(&mut scene, &mut daemon, 1, 0.0, 0.0);
        assert_eq!(scroll_keys(&first), ["page", "sidebar"]);
        daemon.say(&scrolled_from("page", 300.0, 1, first.seq));
        daemon.say(&scrolled_from("sidebar", 60.0, 1, first.seq));
        assert!(scene.heard());
        let (laid, coasting) = frame(&mut scene, &mut daemon, 2, 0.0, 0.0);
        assert_eq!(laid, (300.0, 60.0), "both where the Mac scrolled them");

        // Another section: the app puts its page at the top.
        let (laid, section) = frame(&mut scene, &mut daemon, 3, 0.0, 60.0);
        assert_eq!(laid, (0.0, 60.0), "the new page at the top");
        assert!(section.seq > coasting.seq);

        let warned = logs.count(tracing::Level::WARN);
        let said = logs.count(tracing::Level::DEBUG);
        daemon.say(&scrolled_from("page", 350.0, 2, coasting.seq));
        // T55b: dropped, and still drawn again, so that the daemon learns its serial.
        assert!(scene.heard(), "a Scrolled of the page left, begun from frame {} before frame {}: dropped, but the window draws again", coasting.seq, section.seq);
        assert_eq!(logs.count(tracing::Level::WARN), warned, "an ordinary race: no warning");
        assert!(logs.count(tracing::Level::DEBUG) > said, "but logged");
        assert_eq!(frame(&mut scene, &mut daemon, 4, 0.0, 60.0).0, (0.0, 60.0), "the new page stays at the top, not at the old page's 350");

        daemon.say(&scrolled_from("sidebar", 90.0, 2, coasting.seq));
        assert!(scene.heard(), "the sidebar was not moved by the app: its Scrolled from that frame draws");
        assert_eq!(frame(&mut scene, &mut daemon, 5, 0.0, 60.0).0, (0.0, 90.0), "and is taken");

        daemon.say(&scrolled_from("page", 50.0, 3, section.seq));
        assert!(scene.heard(), "a Scrolled from the new page's frame draws");
        assert_eq!(frame(&mut scene, &mut daemon, 6, 0.0, 90.0).0, (50.0, 90.0), "and is taken");

        daemon.say(&scrolled("page", 70.0, 4));
        assert!(scene.heard(), "an older daemon's Scrolled, no frame said: taken");
        assert_eq!(frame(&mut scene, &mut daemon, 7, 50.0, 90.0).0, (70.0, 90.0));
    }

    /// T38d:
    /// Settings' page coasts on the Mac and a section is clicked; the app
    /// puts the new page at the top, and before its next draw a `Scrolled`
    /// comes the Mac began on the old page. The draw lays the page out
    /// where the app put it, not at the Mac's offset (the Mac could not
    /// have seen an offset not yet sent: its `Scrolled` is of the old
    /// page); its serial is still confirmed by the hint, so the daemon
    /// does not wait on it. The page counts as moved by the app in that
    /// frame: a later `Scrolled` from a frame before it is dropped, one
    /// from it is taken. The same with an older daemon, which says no
    /// frame: the app's move wins the draw. The sidebar, not moved, takes
    /// its `Scrolled` as before. An ordinary race: no warning.
    #[test]
    fn a_scrolled_that_comes_between_the_apps_move_and_its_draw_loses() {
        let logs = Logs::default();
        let _logs = tracing::subscriber::set_default(logs.clone());
        tracing::callsite::rebuild_interest_cache();
        let theme = tokens();
        let (mut scene, mut daemon, t0) = scrolling();
        let (mut page, mut side) = (Scroller::default().keyed("page"), Scroller::default().keyed("sidebar"));
        let mut frame = |scene: &mut Scene, daemon: &mut Daemon, n: u64, at_page: f32, at_side: f32| {
            let now = look(&theme, at(t0, n * TICK));
            let laid = scene.draw(|| {
                let laid = (page.frame(&now, at_page).clamp(0.0, 800.0), side.frame(&now, at_side).clamp(0.0, 400.0));
                page.laid(laid.0);
                side.laid(laid.1);
                hint::put(page_hint(laid.0));
                side.hint(Axis::Vertical, (0, 1), VIEW, 400.0);
                laid
            });
            scene.frame(&list(n), SIZE, at(t0, n * TICK));
            (laid, daemon.frame())
        };
        let page_serial = |sent: &Sent| {
            let hints = hints_of(sent).unwrap_or_else(|| panic!("frame {}: a draw's hints go with it", sent.seq));
            hints.into_iter().find_map(|hint| match hint {
                Lenient::Known(Hint::Scroll { key, laid, serial, .. }) if key == "page" => Some((laid, serial)),
                _ => None,
            })
        };
        let (_, first) = frame(&mut scene, &mut daemon, 1, 0.0, 0.0);
        assert_eq!(scroll_keys(&first), ["page", "sidebar"]);
        daemon.say(&scrolled_from("page", 300.0, 1, first.seq));
        assert!(scene.heard());
        let (laid, coasting) = frame(&mut scene, &mut daemon, 2, 0.0, 0.0);
        assert_eq!(laid, (300.0, 0.0), "the page where the Mac scrolled it");

        // Another section is clicked: the app puts its page at the top. Before
        // the window draws, the Mac's next Scrolled of the old page comes.
        let warned = logs.count(tracing::Level::WARN);
        daemon.say(&scrolled_from("page", 640.0, 2, coasting.seq));
        daemon.say(&scrolled_from("sidebar", 60.0, 1, coasting.seq));
        scene.heard();
        let (laid, section) = frame(&mut scene, &mut daemon, 3, 0.0, 0.0);
        assert_eq!(laid.0, 0.0, "the new page opens at the top where the app put it, not at the old page's 640");
        assert_eq!(laid.1, 60.0, "the sidebar, not moved by the app, where the Mac scrolled it");
        assert_eq!(page_serial(&section), Some((0.0, 2)), "the page's hint says it lies at the top and confirms the Scrolled it set aside");

        // The Mac goes on with the old page: Scrolled from frames before the section's.
        daemon.say(&scrolled_from("page", 700.0, 3, coasting.seq));
        // T55b: dropped, and still drawn again, its serial in the page's hint.
        assert!(scene.heard(), "a Scrolled of the old page, begun from frame {} before frame {}: dropped, but the window draws again", coasting.seq, section.seq);
        let (laid, dropped) = frame(&mut scene, &mut daemon, 4, 0.0, 60.0);
        assert_eq!(laid, (0.0, 60.0), "the new page stays at the top, not at the old page's 700");
        assert_eq!(page_serial(&dropped), Some((0.0, 3)), "T55b: the hint confirms the dropped Scrolled's serial 3");
        daemon.say(&scrolled_from("page", 720.0, 4, first.seq));
        assert!(scene.heard(), "an even older one too: dropped, drawn again (T55b)");
        assert_eq!(logs.count(tracing::Level::WARN), warned, "an ordinary race: no warning");

        daemon.say(&scrolled_from("page", 50.0, 5, section.seq));
        assert!(scene.heard(), "a Scrolled from the new page's frame draws");
        assert_eq!(frame(&mut scene, &mut daemon, 5, 0.0, 60.0).0, (50.0, 60.0), "and is taken");

        // An older daemon, which says no frame: the app's move still wins the draw.
        daemon.say(&scrolled("page", 500.0, 6));
        scene.heard();
        let (laid, again) = frame(&mut scene, &mut daemon, 6, 0.0, 60.0);
        assert_eq!(laid.0, 0.0, "a section clicked again: the page at the top, though an older daemon's Scrolled came before the draw");
        assert_eq!(page_serial(&again), Some((0.0, 6)), "its serial confirmed all the same");
        assert_eq!(logs.count(tracing::Level::WARN), warned, "no warning");
    }

    // T55b,
    // the program's side (1): a `Scrolled` the program sets aside — begun
    // before the app put the part elsewhere, or of a part not drawn any
    // more — is still confirmed: the next `Scroll` hint of its key says a
    // serial at least as new, and the window draws again for it, so that
    // the daemon does not hold a click waiting for that serial.

    /// The offset and the serial the `Scroll` hint of `key` says in a frame sent.
    fn scroll_of(sent: &Sent, key: &str) -> Option<(f32, u32)> {
        let hints = hints_of(sent).unwrap_or_else(|| panic!("frame {}: a draw's hints go with it", sent.seq));
        hints.into_iter().find_map(|hint| match hint {
            Lenient::Known(Hint::Scroll { key: k, laid, serial, .. }) if k == key => Some((laid, serial)),
            _ => None,
        })
    }

    /// Settings' page coasts on the Mac and a section is clicked: the app
    /// puts the new page at the top. The Mac's next `Scrolled`s of the old
    /// page (begun from frames before that one) are dropped, yet each
    /// draws a frame whose page hint says its serial: the page stays at
    /// the top. An ordinary race: no warning.
    #[test]
    fn a_dropped_scrolled_is_confirmed_by_the_next_hint() {
        let logs = Logs::default();
        let _logs = tracing::subscriber::set_default(logs.clone());
        tracing::callsite::rebuild_interest_cache();
        let theme = tokens();
        let (mut scene, mut daemon, t0) = scrolling();
        let mut page = Scroller::default().keyed("page");
        let mut frame = |scene: &mut Scene, daemon: &mut Daemon, n: u64, at_page: f32| {
            let now = look(&theme, at(t0, n * TICK));
            let laid = scene.draw(|| {
                let laid = page.frame(&now, at_page).clamp(0.0, 800.0);
                page.laid(laid);
                hint::put(page_hint(laid));
                laid
            });
            scene.frame(&list(n), SIZE, at(t0, n * TICK));
            (laid, daemon.frame())
        };
        let (_, first) = frame(&mut scene, &mut daemon, 1, 0.0);
        daemon.say(&scrolled_from("page", 300.0, 7, first.seq));
        assert!(scene.heard());
        let (laid, coasting) = frame(&mut scene, &mut daemon, 2, 0.0);
        assert_eq!(laid, 300.0, "the page where the Mac scrolled it");
        let (laid, section) = frame(&mut scene, &mut daemon, 3, 0.0);
        assert_eq!(laid, 0.0, "another section: the app puts its page at the top");
        assert_eq!(scroll_of(&section, "page"), Some((0.0, 7)));

        let warned = logs.count(tracing::Level::WARN);
        daemon.say(&scrolled_from("page", 340.0, 8, coasting.seq));
        assert!(scene.heard(), "a dropped Scrolled draws a frame all the same: the daemon must learn serial 8 is done");
        let (laid, sent) = frame(&mut scene, &mut daemon, 4, 0.0);
        assert_eq!(laid, 0.0, "the new page stays at the top, not at the old page's 340");
        let (at, serial) = scroll_of(&sent, "page").expect("the page's hint goes");
        assert_eq!(at, 0.0);
        assert!(serial >= 8, "the hint says serial {serial}: at least the dropped one's 8");

        daemon.say(&scrolled_from("page", 380.0, 9, first.seq));
        assert!(scene.heard(), "an even older one: dropped, drawn again");
        let (laid, sent) = frame(&mut scene, &mut daemon, 5, 0.0);
        assert_eq!(laid, 0.0);
        let serial = scroll_of(&sent, "page").map(|(_, s)| s);
        assert!(serial.is_some_and(|s| s >= 9), "the hint says {serial:?}: at least 9");
        assert_eq!(logs.count(tracing::Level::WARN), warned, "an ordinary race: no warning");

        // A frame later, with nothing new: the serial stays confirmed.
        let (_, sent) = frame(&mut scene, &mut daemon, 6, 0.0);
        let serial = scroll_of(&sent, "page").map(|(_, s)| s);
        assert!(serial.is_some_and(|s| s >= 9), "and keeps saying it: {serial:?}");
    }

    /// Settings shows another section, whose list is not the page: the
    /// page's scroller is not drawn and its hint no longer goes. The Mac's
    /// `Scrolled` of the page, begun before, comes: no scroller takes it,
    /// and the window still draws for it. When the section with the page
    /// comes back, the page lies where the app puts it, and its hint says
    /// a serial at least that `Scrolled`'s.
    #[test]
    fn a_scrolled_of_a_part_no_longer_drawn_is_confirmed_when_it_comes_back() {
        let theme = tokens();
        let (mut scene, mut daemon, t0) = scrolling();
        let (mut page, mut side) = (Scroller::default().keyed("page"), Scroller::default().keyed("sidebar"));
        let mut frame = |scene: &mut Scene, daemon: &mut Daemon, n: u64, with_page: bool| {
            let now = look(&theme, at(t0, n * TICK));
            let laid = scene.draw(|| {
                let at_side = side.frame(&now, 0.0).clamp(0.0, 400.0);
                side.laid(at_side);
                side.hint(Axis::Vertical, (0, 1), VIEW, 400.0);
                with_page.then(|| {
                    let laid = page.frame(&now, 0.0).clamp(0.0, 800.0);
                    page.laid(laid);
                    hint::put(page_hint(laid));
                    laid
                })
            });
            scene.frame(&list(n), SIZE, at(t0, n * TICK));
            (laid, daemon.frame())
        };
        let (_, first) = frame(&mut scene, &mut daemon, 1, true);
        daemon.say(&scrolled_from("page", 300.0, 1, first.seq));
        assert!(scene.heard());
        let (laid, coasting) = frame(&mut scene, &mut daemon, 2, true);
        assert_eq!(laid, Some(300.0));
        assert_eq!(scroll_of(&coasting, "page"), Some((300.0, 1)));

        // Another section: no page in it.
        let (laid, other) = frame(&mut scene, &mut daemon, 3, false);
        assert_eq!(laid, None);
        assert_eq!(scroll_of(&other, "page"), None, "the page's hint is gone with it");
        daemon.say(&scrolled_from("page", 340.0, 2, coasting.seq));
        assert!(scene.heard(), "a Scrolled of the page not drawn: the window draws again for it");
        let (_, after) = frame(&mut scene, &mut daemon, 4, false);
        assert_eq!(scroll_of(&after, "page"), None, "still no page");

        // The page's section again: the app puts it at the top.
        let (laid, back) = frame(&mut scene, &mut daemon, 5, true);
        assert_eq!(laid, Some(0.0), "the page where the app puts it, not at the Mac's 340");
        let serial = scroll_of(&back, "page").map(|(_, s)| s);
        assert!(serial.is_some_and(|s| s >= 2), "its hint says {serial:?}: at least the serial 2 no scroller took");
    }

    /// T38c (3): each frame says Settings' motion switch as the window was
    /// drawn: things move until told otherwise, «Меньше движения»
    /// (`motion(false)`) from the next frame on, and back. What was said
    /// goes with the first frame on a new socket too.
    #[test]
    fn each_frame_says_the_motion_switch() {
        let (mut scene, mut daemon, t0) = shown();
        scene.frame(&list(1), SIZE, at(t0, TICK));
        assert_eq!(daemon.frame().motion, Some(true), "never told: things move");
        scene.motion(false);
        scene.frame(&list(2), SIZE, at(t0, 2 * TICK));
        assert_eq!(daemon.frame().motion, Some(false), "less motion: the next frame says it");
        scene.frame(&list(3), SIZE, at(t0, 3 * TICK));
        assert_eq!(daemon.frame().motion, Some(false), "and each one after");
        scene.motion(true);
        scene.frame(&list(4), SIZE, at(t0, 4 * TICK));
        assert_eq!(daemon.frame().motion, Some(true), "switched back");

        scene.motion(false);
        scene.unwanted();
        scene.frame(&list(5), SIZE, at(t0, 5 * TICK));
        let (fd, mut again) = socket();
        scene.wanted(fd);
        again.hello();
        scene.frame(&list(6), SIZE, at(t0, 6 * TICK));
        assert_eq!(again.frame().motion, Some(false), "the first frame on a new socket says what was said before");
    }

    /// The fonts the Mac's bundle carries are on this machine (the server
    /// has them; a CI runner may not, and says it skips).
    fn bundle_fonts_here() -> bool {
        let has = |family: &str| {
            let out = std::process::Command::new("fc-list").arg(format!(":family={family}")).arg("file").output();
            out.is_ok_and(|out| out.status.success() && !out.stdout.is_empty())
        };
        let here = has("Inter") && has("JetBrains Mono");
        if !here {
            eprintln!("skipped: this system has no Inter or JetBrains Mono");
        }
        here
    }

    fn line(pos: (f32, f32), text: &str) -> Prim {
        let style = TextStyle { size: 13.0, weight: 400, color: Color::WHITE, mono: false, read: 0, tracking: 0.0, italic: false };
        Prim::Text { pos, text: text.into(), style }
    }

    /// T49: a line with a letter the Mac's bundle has no glyph for (an
    /// emoji) goes as a picture rastered here at the window's scale, in
    /// the line's place, sent once while it stays; a Cyrillic line stays
    /// text. At another scale the picture is made anew at it.
    #[test]
    fn emoji_line_goes_as_picture() {
        if !bundle_fonts_here() {
            return;
        }
        let (mut scene, mut daemon, t0) = shown();
        scene.scaled(2.0);
        let prims = vec![Prim::Opacity(1.0), line((10.0, 20.0), "Готово 😀"), line((10.0, 40.0), "Привет")];
        scene.frame(&prims, SIZE, at(t0, TICK));
        let whole = daemon.frame();
        assert_eq!(whole.bitmaps.len(), 1, "the emoji line goes as one picture, before the frame that shows it");
        let (id, w, h, fd) = whole.bitmaps.into_iter().next().unwrap();
        let sealed = Sealed::open(fd, w, h).expect("the picture's memfd is sealed");
        assert!(sealed.pixels().as_chunks::<4>().0.iter().any(|p| p[3] > 0), "the picture has the line's glyphs");
        assert!(h as f32 >= 13.0 * 2.0, "rastered at the window's scale of 2: {w}×{h}");
        let mut mirror = Vec::new();
        whole.body.apply(&mut mirror).unwrap();
        assert_eq!(mirror.len(), 3, "one piece per prim: {mirror:?}");
        assert_eq!(mirror[0], known(Prim::Opacity(1.0)));
        let Lenient::Known(Piece::Bitmap { rect, bitmap, src: None }) = &mirror[1] else { panic!("the emoji line is a picture: {:?}", mirror[1]) };
        assert_eq!((bitmap.width, bitmap.height), (w, h), "the piece names the picture sent");
        assert_eq!(bitmap.blob.0[..8], id.to_le_bytes(), "by its number");
        assert_eq!((rect.x, rect.y), (10.0, 20.0), "in the line's place");
        assert!((rect.w * 2.0 - w as f32).abs() < 0.01 && (rect.h * 2.0 - h as f32).abs() < 0.01, "its pixels over its size in points: {rect:?} for {w}×{h}");
        assert_eq!(mirror[2], known(line((10.0, 40.0), "Привет")), "the Cyrillic line stays text");
        let picture = mirror[1].clone();

        let mut more = prims.clone();
        more.push(Prim::Opacity(0.5));
        scene.frame(&more, SIZE, at(t0, 2 * TICK));
        let next = daemon.frame();
        assert!(next.bitmaps.is_empty(), "the same line's picture went once");
        assert!(next.forgotten.is_empty(), "and stays while the line does");
        next.body.apply(&mut mirror).unwrap();
        assert_eq!(mirror[1], picture, "the same piece in the next frame");

        scene.scaled(1.0);
        scene.frame(&prims, SIZE, at(t0, 3 * TICK));
        let at_one = daemon.frame();
        assert_eq!(at_one.bitmaps.len(), 1, "another scale: the line rastered anew");
        let (_, w1, h1, _) = &at_one.bitmaps[0];
        assert!((*w1 as f32 - w as f32 / 2.0).abs() <= 2.0 && (*h1 as f32 - h as f32 / 2.0).abs() <= 2.0, "half the pixels at 1: {w1}×{h1} after {w}×{h}");
    }

    // T49b (3).

    /// [`line`] in white at `alpha`.
    fn line_at(pos: (f32, f32), text: &str, alpha: f32) -> Prim {
        let Prim::Text { pos, text, style } = line(pos, text) else { unreachable!() };
        Prim::Text { pos, text, style: TextStyle { color: Color::rgba(1.0, 1.0, 1.0, alpha), ..style } }
    }

    /// T49b (3): an emoji line whose colour's alpha changes frame by frame
    /// (it fades in with its popover) is not rastered anew for each
    /// frame: its picture went once, no new one and no `Forget` follows
    /// while it fades, yet the Mac is told the line's alpha (the frame it
    /// gets is not the one at rest); back at rest, the frame is the first
    /// one again. How the alpha goes over the picture is the sender's.
    #[test]
    fn fading_emoji_line_is_not_rastered_each_frame() {
        if !bundle_fonts_here() {
            return;
        }
        let (mut scene, mut daemon, t0) = shown();
        scene.scaled(2.0);
        let frame = |alpha: f32| vec![Prim::Opacity(1.0), line_at((10.0, 20.0), "Готово 😀", alpha), line((10.0, 40.0), "Привет")];
        scene.frame(&frame(1.0), SIZE, at(t0, TICK));
        let whole = daemon.frame();
        assert_eq!(whole.bitmaps.len(), 1, "the line's picture before the frame");
        let mut mirror = Vec::new();
        whole.body.apply(&mut mirror).unwrap();
        let at_rest = mirror.clone();
        for (n, alpha) in (2..).zip([0.1, 0.25, 0.4, 0.55, 0.7, 0.85]) {
            scene.frame(&frame(alpha), SIZE, at(t0, n * TICK));
            let sent = daemon.frame();
            assert!(sent.bitmaps.is_empty(), "frame {n}, alpha {alpha}: no new picture, got {}", sent.bitmaps.len());
            assert!(sent.forgotten.is_empty(), "frame {n}, alpha {alpha}: the picture stays, got Forget {:?}", sent.forgotten);
            sent.body.apply(&mut mirror).unwrap();
            assert_ne!(mirror, at_rest, "frame {n}: the Mac is told the line's alpha {alpha}");
        }
        scene.frame(&frame(1.0), SIZE, at(t0, 8 * TICK));
        let rest = daemon.frame();
        assert!(rest.bitmaps.is_empty() && rest.forgotten.is_empty(), "back at rest: the same picture");
        rest.body.apply(&mut mirror).unwrap();
        assert_eq!(mirror, at_rest, "back at rest: the frame at rest again");
    }

    /// T49b (3): the prims of a turn's page left (`Hint::Turn.leaving`, the
    /// page of Settings going away) are checked as the frame's are: an
    /// emoji line there goes as its picture, sent before the frame and by
    /// `blob_of`, in the line's place; a Cyrillic line stays text. The
    /// picture is not sent again nor forgotten while the turn goes (a
    /// frame without a draw keeps its hints).
    #[test]
    fn emoji_line_in_leaving_goes_as_picture() {
        if !bundle_fonts_here() {
            return;
        }
        let (mut scene, mut daemon, t0) = shown();
        scene.scaled(2.0);
        welcome(&mut scene, &mut daemon, takes(HintKind::Turn));
        scene.frame(&list(1), SIZE, at(t0, TICK));
        assert!(daemon.frame().bitmaps.is_empty(), "the frame has no picture");
        let leaving = vec![Prim::Opacity(0.25), line((10.0, 20.0), "Готово 😀"), line((10.0, 40.0), "Привет")];
        let turn = |ago_ms| Hint::Turn { event: 1, ago_ms, page: (1, 3), area: RectF::new(0.0, 0.0, 640.0, 480.0), side: 1.0, leaving: leaving.clone() };
        scene.draw(|| hint::put(turn(0)));
        assert!(scene.frame(&list(2), SIZE, at(t0, 2 * TICK)).seq.is_some(), "the frame with the turn goes as a scene");
        let sent = daemon.frame();
        assert_eq!(sent.bitmaps.len(), 1, "the picture of the emoji line in leaving goes before the frame");
        let (id, w, h, _) = &sent.bitmaps[0];
        let bytes = sent.hints.as_deref().expect("the frame's hints");
        let hints: Vec<Lenient<TurnOnWire>> = wire::decode(bytes).expect("the hints read as a list");
        let [Lenient::Known(TurnOnWire::Turn { leaving: wired })] = &hints[..] else { panic!("one Turn, got {} hints", hints.len()) };
        assert_eq!(wired.len(), 3, "one piece per prim: {wired:?}");
        assert_eq!(wired[0], known(Prim::Opacity(0.25)));
        let Lenient::Known(Piece::Bitmap { rect, bitmap, src: None }) = &wired[1] else { panic!("the emoji line of leaving is a picture: {:?}", wired[1]) };
        assert_eq!((bitmap.width, bitmap.height), (*w, *h), "the piece names the picture sent");
        assert_eq!(bitmap.blob.0[..8], id.to_le_bytes(), "by its number");
        assert_eq!((rect.x, rect.y), (10.0, 20.0), "in the line's place");
        assert_eq!(wired[2], known(line((10.0, 40.0), "Привет")), "the Cyrillic line stays text");

        scene.frame(&list(3), SIZE, at(t0, 3 * TICK));
        let kept = daemon.frame();
        assert_eq!(kept.hints, None, "a frame without a draw: the daemon keeps the turn");
        assert!(kept.bitmaps.is_empty() && kept.forgotten.is_empty(), "the turn goes: its picture neither sent again nor forgotten");
        scene.draw(|| hint::put(turn(125)));
        scene.frame(&list(4), SIZE, at(t0, 4 * TICK));
        let again = daemon.frame();
        assert!(again.bitmaps.is_empty() && again.forgotten.is_empty(), "the turn drawn again: the same picture, kept");
    }

    // T49c.

    /// T49c: a window's text lines go as text, with no picture, whether
    /// this machine has the bundle's faces or not (a CI runner has none:
    /// nothing is known of what the Mac draws, so it draws them with its
    /// bundle, as before T49). Without the faces even an emoji line is
    /// not known uncovered and goes as text.
    #[test]
    fn without_the_bundles_faces_text_goes_as_text() {
        let here = bundle_fonts_here();
        let (mut scene, mut daemon, t0) = shown();
        scene.scaled(2.0);
        let mut prims = vec![Prim::Opacity(1.0), line((10.0, 20.0), "Привет, мир"), line((10.0, 40.0), "Settings Wi-Fi 5 GHz")];
        if !here {
            prims.push(line((10.0, 60.0), "Готово 😀"));
        }
        scene.frame(&prims, SIZE, at(t0, TICK));
        let sent = daemon.frame();
        assert!(sent.bitmaps.is_empty(), "text lines go as text, no picture: got {} (bundle's faces here: {here})", sent.bitmaps.len());
        let mut mirror = Vec::new();
        sent.body.apply(&mut mirror).unwrap();
        assert_eq!(mirror, prims.iter().cloned().map(known).collect::<Vec<_>>(), "each line as its text (bundle's faces here: {here})");
    }
}
