// SPDX-License-Identifier: FSL-1.1-ALv2
// Copyright (c) 2026 Sergey Nemesh <snemesh@gmail.com>
//! What the daemon takes from a NovaOS program that draws its window as a
//! scene (`nova_remote_feed::app`, the socket of `ToDaemon::Scene`), and
//! what it lets through: the program says `Hello`, the daemon answers
//! `Welcome` with the kinds of hints the client moves itself, or `Gone`
//! when it cannot take the scene, and the window goes as pixels.
//!
//! The program cannot trust the daemon into a fault or show what is not
//! its own: a bitmap is a sealed memfd of at least `w·h·4` bytes, at most
//! 16384² ([`nova_remote_feed::app::Sealed`]); a frame names its bitmaps
//! by the program's own number, and the daemon puts the hash of the pixels
//! it got in its place; prims that are not the program's to draw
//! (`Content`, `Layers`, `Orb`) reach the client as a placeholder in
//! their place (`Lenient::Unknown`, which it does not draw), while a
//! `Wallpaper` is the program's own backdrop and goes through, so that
//! the positions the program gives (the frame's `front` and `back`, the
//! hints' ranges) are the client's too; the list, its strings
//! and its bytes are bounded ([`MAX_PIECES`], [`MAX_STRING`],
//! [`MAX_LIST_BYTES`]). The hints go through the same checks, and only of
//! the kinds the client moves. The bitmaps of the windows' current lists,
//! and those sent for their next frames, are pinned in [`Blobs`]: only the
//! others give way to new ones. What a scene pins is bounded by the
//! window's share of the store and, with the other scenes', by the
//! programs' share ([`Blobs::window_share`], [`Blobs::apps_share`]); a
//! bitmap is weighed by its `w·h·4` before its memfd is opened.
//!
//! Pure: the hub reads the sockets and passes each message here; what the
//! program said becomes [`Heard`]. Joining a frame with the compositor's
//! `SceneCommit` and sending it to the client is T41's.

use crate::blobs::Blobs;
use nova_paint::{
    hint::{Face, HintKind},
    Prim,
};
use nova_remote_feed::app::{Sealed, ToApp, ToDaemon, MAX_SIDE, VERSION};
use nova_remote_protocol::{
    blob::BlobId,
    scene::{local::HintKinds, BitmapRef, Delta, Lenient, Piece},
    surface::{Hint, SurfaceId},
    wire,
};
use std::{
    collections::{hash_map::Entry, BTreeSet, HashMap},
    os::fd::OwnedFd,
};

/// Pieces in one window's list, after a frame is applied. Why: the longest
/// lists are of a folder or a mailbox laid out past their view, so that a
/// scroll on the Mac has its rows (a few thousand rows of a handful of
/// prims each); 65536 is ten times that. What it cuts: a program that
/// lays out more goes as pixels.
pub const MAX_PIECES: usize = 1 << 16;

/// Bytes of one string the program sends: a text, a prim's id, its name.
/// Why: a text prim is a line or a paragraph of a window; 64 KiB is a few
/// pages of it. What it cuts: a longer one ends the scene.
pub const MAX_STRING: usize = 1 << 16;

/// Bytes of one window's whole list, its pieces as the wire has them.
/// Why: the client keeps every window's list; twice the most one message
/// carries (`wire::MAX_FRAME`, 16 MiB) lets the list grow over a few
/// frames past what one frame can send. What it cuts: a larger list ends
/// the scene, and the window goes as pixels.
pub const MAX_LIST_BYTES: usize = 32 << 20;

/// CBOR items at every level of a program's hints, counted before they
/// are read (read, each takes tens of bytes, a null of the wire's one).
/// Why: a whole list of [`MAX_PIECES`] scroll hints (~29 items each) is
/// about two million; a press or segment hint carries its glass style
/// (~260 items), so some 16 thousand of those fit. Real apps send tens of
/// thousands of items a frame. What it cuts: one hint that holds 16
/// million nulls (they fit in one message) ends the scene before it is
/// read; what still passes, ~4 million one-byte items, reads into about
/// 0.2 GiB — accepted (T36d).
pub const MAX_ELEMENTS: u64 = 1 << 22;

/// The scales a program may say for its window. Why: a Mac's screens are
/// at 1 or 2, 3 at most; 8 leaves room, 0.25 is a window drawn at a
/// quarter of a pixel a point. What it cuts: a scale off these (or not
/// finite) goes as if the program had not said it, with one warning.
pub const MIN_SCALE: f64 = 0.25;
pub const MAX_SCALE: f64 = 8.0;

/// Bytes of a placeholder on the wire (`Lenient::Unknown`: CBOR's null).
const PLACEHOLDER: usize = 1;

/// What the daemon does after a message of a window's program.
#[derive(Clone, Debug, PartialEq)]
pub enum Heard {
    /// Nothing goes anywhere: a bitmap kept, one forgotten, a message
    /// after the scene ended.
    Nothing,
    /// Say this to the program (`Welcome`).
    Say(ToApp),
    /// A frame checked, for the client.
    Frame(Checked),
    /// The scene is over: say `Gone` to the program; the window goes as
    /// pixels.
    Gone,
}

/// A program's frame as it may reach the client.
#[derive(Clone, Debug, PartialEq)]
pub struct Checked {
    /// The program's number of the frame (`SceneCommit.seq`).
    pub seq: u32,
    pub epoch: u64,
    /// From the list the client had after the window's last checked frame
    /// to this one: bitmaps named by the hash of their pixels, no prim off
    /// the list of what a program may draw (a placeholder in its place),
    /// `front` and `back` the program's.
    pub body: Delta,
    /// The hints, checked (CBOR of `Vec<Lenient<surface::Hint>>`): only of
    /// the kinds the client moves, their pieces off the same list as a
    /// frame's (a picture by the hash of its pixels), their strings bounded. `None`: the program sent none, the last ones hold.
    pub hints: Option<Vec<u8>>,
    /// The window in logical points and its scale, as the program said
    /// them; `None` from a program before T44c (the `Surface`'s stand).
    pub size: Option<(f32, f32)>,
    pub scale: Option<f64>,
    /// Settings' motion switch the program drew with; `None` from a
    /// program before T38c: things move.
    pub motion: Option<bool>,
}

/// The windows whose programs draw scenes.
#[derive(Default)]
pub struct Apps {
    windows: HashMap<SurfaceId, Window>,
    /// Pins of a scene that ended in [`Apps::open`], which has no store:
    /// let go at the next call that has one.
    orphans: Vec<BlobId>,
}

struct Window {
    /// The kinds of hints the client moves.
    kinds: HintKinds,
    state: State,
}

enum State {
    /// Named a scene by the compositor; the program has not said `Hello`.
    Waiting,
    Scene(Scene),
    /// Over: what the program says after goes nowhere.
    Gone,
}

#[derive(Default)]
struct Scene {
    /// The program's bitmaps by its own numbers, until it forgets them.
    locals: HashMap<u64, BitmapRef>,
    /// The program's list, one slot per piece.
    list: Vec<Slot>,
    /// The wire bytes of the list as the client has it.
    bytes: usize,
    /// What this window pins in the store, and the bytes of each: the
    /// bitmaps its list shows and those sent since its last frame.
    pinned: HashMap<BlobId, usize>,
    /// The bytes of `pinned`.
    held: usize,
    /// What the list leaves out, as last warned of.
    left_out: BTreeSet<&'static str>,
    /// What the last hints left out, as last warned of.
    hints_left_out: BTreeSet<&'static str>,
    /// Whether a size or scale out of bounds was warned of.
    warned_bounds: bool,
}

/// One piece of the program's list, as the client has it.
#[derive(Clone, Copy)]
struct Slot {
    /// Its bytes on the wire.
    bytes: usize,
    /// The bitmap it shows.
    blob: Option<BitmapRef>,
    /// Why it is left out, a placeholder in its place.
    left_out: Option<&'static str>,
}

impl Apps {
    /// Window `id`'s program draws a scene from now on (`ToDaemon::Scene`);
    /// `hints` are the kinds the client moves itself (`Draws.hints`).
    pub fn open(&mut self, id: SurfaceId, hints: HintKinds) {
        if let Some(Window { state: State::Scene(old), .. }) = self.windows.remove(&id) {
            tracing::debug!(window = id.0, "remote: a window named a scene again; its last scene is over");
            self.orphans.extend(old.pinned.into_keys());
        }
        self.windows.insert(id, Window { kinds: hints, state: State::Waiting });
    }

    /// A message of window `id`'s program, `fd` the descriptor that came
    /// with it; the bitmaps it brings go to `blobs`.
    pub fn heard(&mut self, id: SurfaceId, msg: ToDaemon, fd: Option<OwnedFd>, blobs: &mut Blobs) -> Heard {
        self.let_go(blobs);
        let others: usize = self.windows.iter().filter(|(other, _)| **other != id).map(|(_, w)| w.held()).sum();
        let share = blobs.window_share().min(blobs.apps_share().saturating_sub(others));
        let Some(window) = self.windows.get_mut(&id) else {
            tracing::warn!(window = id.0, msg = what(&msg), "remote: a program's message for a window that is not a scene; dropped");
            return Heard::Nothing;
        };
        let heard = match &mut window.state {
            State::Gone => return Heard::Nothing,
            State::Scene(scene) => scene.heard(id, window.kinds, msg, fd, share, blobs),
            State::Waiting => {
                let said = hello(id, window.kinds, msg);
                if said.is_ok() {
                    window.state = State::Scene(Scene::default());
                }
                said
            }
        };
        heard.unwrap_or_else(|why| {
            tracing::warn!(window = id.0, why = %why, "remote: a program's scene refused; the window goes as pixels");
            window.end(blobs);
            Heard::Gone
        })
    }

    /// Whether window `id` goes as its scene: its program said a `Hello`
    /// the daemon takes, and no `Gone` since.
    pub fn is_scene(&self, id: SurfaceId) -> bool {
        self.windows.get(&id).is_some_and(|w| matches!(w.state, State::Scene(_)))
    }

    /// Window `id`'s scene is over (its socket closed, the window is gone,
    /// the client left): its bitmaps are no longer pinned.
    pub fn close(&mut self, id: SurfaceId, blobs: &mut Blobs) {
        self.let_go(blobs);
        if let Some(mut window) = self.windows.remove(&id) {
            window.end(blobs);
        }
    }

    fn let_go(&mut self, blobs: &mut Blobs) {
        for blob in self.orphans.drain(..) {
            blobs.unpin(&blob);
        }
    }
}

impl Window {
    /// The scene is over: its pins go.
    fn end(&mut self, blobs: &mut Blobs) {
        if let State::Scene(scene) = std::mem::replace(&mut self.state, State::Gone) {
            for blob in scene.pinned.keys() {
                blobs.unpin(blob);
            }
        }
    }

    /// The bytes its scene pins.
    fn held(&self) -> usize {
        match &self.state {
            State::Scene(scene) => scene.held,
            State::Waiting | State::Gone => 0,
        }
    }
}

/// The program's first word, which must be a `Hello` of this version.
fn hello(id: SurfaceId, kinds: HintKinds, msg: ToDaemon) -> Result<Heard, String> {
    let ToDaemon::Hello { app, build, version } = msg else { return Err(format!("{} before Hello", what(&msg))) };
    if app.len() > MAX_STRING || build.len() > MAX_STRING {
        return Err(format!("Hello with a name of {} bytes and a build of {}, at most {MAX_STRING} each", app.len(), build.len()));
    }
    if version != VERSION {
        return Err(format!("Hello of version {version}, this daemon speaks {VERSION}"));
    }
    tracing::info!(window = id.0, app = %app, build = %build, version, hints = ?kinds, "remote: a program draws its window as a scene");
    let bits = HintKind::ALL.iter().enumerate().filter(|(_, kind)| kinds.has(**kind)).fold(0, |bits, (n, _)| bits | 1 << n);
    Ok(Heard::Say(ToApp::Welcome { hints: bits }))
}

/// A message by its kind, for the log.
fn what(msg: &ToDaemon) -> &'static str {
    match msg {
        ToDaemon::Hello { .. } => "Hello",
        ToDaemon::Frame { .. } => "Frame",
        ToDaemon::Bitmap { .. } => "Bitmap",
        ToDaemon::Forget { .. } => "Forget",
    }
}

impl Scene {
    /// `share`: the bytes this scene may pin, of the window's share and of
    /// what the other scenes leave of the programs'.
    fn heard(&mut self, id: SurfaceId, kinds: HintKinds, msg: ToDaemon, fd: Option<OwnedFd>, share: usize, blobs: &mut Blobs) -> Result<Heard, String> {
        match msg {
            ToDaemon::Hello { .. } => Err("a second Hello".into()),
            ToDaemon::Bitmap { id: local, w, h } => self.bitmap(local, w, h, fd, share, blobs),
            ToDaemon::Forget { id: local } => {
                self.locals.remove(&local);
                Ok(Heard::Nothing)
            }
            ToDaemon::Frame { seq, epoch, body, hints, size, scale, motion } => {
                let hints = hints.map(|bytes| self.hints(id, kinds, &bytes)).transpose()?;
                let body = self.frame(id, seq, body, share, blobs)?;
                let (size, scale) = self.bounded(id, seq, size, scale);
                Ok(Heard::Frame(Checked { seq, epoch, body, hints, size, scale, motion }))
            }
        }
    }

    /// The size and scale the program said, each out of bounds as if not
    /// said: each side finite, over 0 and at most [`MAX_SIDE`] points; the
    /// scale finite, [`MIN_SCALE`] to [`MAX_SCALE`]. Warned of once a window.
    fn bounded(&mut self, id: SurfaceId, seq: u32, size: Option<(f32, f32)>, scale: Option<f64>) -> (Option<(f32, f32)>, Option<f64>) {
        let side = |s: f32| s.is_finite() && s > 0.0 && s <= MAX_SIDE as f32;
        let kept = (size.filter(|&(w, h)| side(w) && side(h)), scale.filter(|s| s.is_finite() && (MIN_SCALE..=MAX_SCALE).contains(s)));
        let dropped = kept.0.is_some() != size.is_some() || kept.1.is_some() != scale.is_some();
        if dropped && !self.warned_bounds {
            self.warned_bounds = true;
            let why = "remote: a program's size or scale out of bounds goes as not said; not warned again for this window";
            tracing::warn!(window = id.0, seq, size = ?size, scale = ?scale, "{why}");
        }
        kept
    }

    /// The program's bitmap `local`: weighed against the room the scene has
    /// left of `share` before its memfd is opened, then its sealed memfd
    /// read, its pixels kept under their hash and pinned until the frame
    /// after.
    fn bitmap(&mut self, local: u64, w: u32, h: u32, fd: Option<OwnedFd>, share: usize, blobs: &mut Blobs) -> Result<Heard, String> {
        let fd = fd.ok_or_else(|| format!("bitmap {local} of {w}x{h} came without its memfd"))?;
        let bytes = u64::from(w) * u64::from(h) * 4;
        let room = share.saturating_sub(self.held);
        if bytes > room as u64 {
            return Err(format!("bitmap {local} of {w}x{h} is {bytes} bytes; the scene pins {} and may pin {share}", self.held));
        }
        let sealed = Sealed::open(fd, w, h).map_err(|err| format!("bitmap {local}: {err}"))?;
        let blob = BlobId::of(sealed.pixels());
        if let Entry::Vacant(entry) = self.pinned.entry(blob) {
            entry.insert(bytes as usize);
            self.held += bytes as usize;
            blobs.pin(blob);
        }
        blobs.put(blob, sealed.pixels().to_vec());
        self.locals.insert(local, BitmapRef { width: w, height: h, blob });
        Ok(Heard::Nothing)
    }

    /// The program's frame applied to its list: what of it the client gets.
    /// The bitmaps the list shows after it are within `share`.
    fn frame(&mut self, id: SurfaceId, seq: u32, body: Delta, share: usize, blobs: &mut Blobs) -> Result<Delta, String> {
        let Delta { front: at_front, back: at_back, middle } = body;
        let (front, back, len) = (at_front as usize, at_back as usize, self.list.len());
        if front.checked_add(back).is_none_or(|kept| kept > len) {
            return Err(format!("frame {seq} keeps {front} + {back} pieces of a list of {len}"));
        }
        let pieces = front + back + middle.len();
        if pieces > MAX_PIECES {
            return Err(format!("frame {seq} makes a list of {pieces} pieces, at most {MAX_PIECES}"));
        }
        let mut slots = Vec::with_capacity(middle.len());
        let mut sent = Vec::with_capacity(middle.len());
        for piece in middle {
            let (piece, slot) = self.check(piece)?;
            sent.push(piece);
            slots.push(slot);
        }
        let replaced = &self.list[front..len - back];
        let bytes = self.bytes - replaced.iter().map(|s| s.bytes).sum::<usize>() + slots.iter().map(|s| s.bytes).sum::<usize>();
        if bytes > MAX_LIST_BYTES {
            return Err(format!("frame {seq} makes a list of {bytes} bytes, at most {MAX_LIST_BYTES}"));
        }
        let after = self.list[..front].iter().chain(&slots).chain(&self.list[len - back..]);
        let shown: HashMap<BlobId, usize> = after.filter_map(|s| s.blob).map(|b| (b.blob, b.width as usize * b.height as usize * 4)).collect();
        let held: usize = shown.values().sum();
        if held > share {
            return Err(format!("frame {seq} shows {held} bytes of bitmaps; the scene may pin {share}"));
        }
        self.list.splice(front..len - back, slots);
        self.bytes = bytes;
        self.pin(shown, blobs);
        let left_out: BTreeSet<&'static str> = self.list.iter().filter_map(|s| s.left_out).collect();
        if left_out != self.left_out {
            if !left_out.is_empty() {
                let why = "remote: not a program's to draw, left out of its scene (a placeholder in its place); warned again when this changes";
                tracing::warn!(window = id.0, seq, left_out = ?left_out, "{why}");
            }
            self.left_out = left_out;
        }
        Ok(Delta { front: at_front, back: at_back, middle: sent })
    }

    /// One piece of a frame: as the client gets it and its slot, a
    /// placeholder when it is left out; a refusal for a string too long.
    fn check(&self, piece: Lenient<Piece>) -> Result<(Lenient<Piece>, Slot), String> {
        let leave = |what: &'static str| Ok((Lenient::Unknown, Slot { bytes: PLACEHOLDER, blob: None, left_out: Some(what) }));
        let (piece, blob) = match piece {
            Lenient::Unknown => return leave("a prim of a kind this daemon does not know"),
            Lenient::Known(Piece::Prim(prim)) => {
                long(&prim)?;
                if let Some(kind) = foreign(&prim).or_else(|| misfit(&prim)) {
                    return leave(kind);
                }
                (Piece::Prim(prim), None)
            }
            Lenient::Known(Piece::Bitmap { rect, bitmap, src }) => match self.local(&bitmap.blob) {
                Some(bitmap) => (Piece::Bitmap { rect, bitmap, src }, Some(bitmap)),
                None => return leave("a bitmap the program did not send or forgot"),
            },
        };
        let bytes = wire::encode(&piece).map_err(|err| format!("a piece that does not encode: {err}"))?.len();
        Ok((Lenient::Known(piece), Slot { bytes, blob, left_out: None }))
    }

    /// The bitmap the program names `blob`: its number in the first 8
    /// bytes, little-endian, the rest zeros (nova-app's `blob_of`).
    fn local(&self, blob: &BlobId) -> Option<BitmapRef> {
        let (number, rest) = blob.0.split_at(8);
        if rest.iter().any(|b| *b != 0) {
            return None;
        }
        let number = u64::from_le_bytes(number.try_into().ok()?);
        self.locals.get(&number).copied()
    }

    /// Pin what the list shows now (`shown`, with the bytes of each), and
    /// nothing else: the bitmaps sent for this frame that it does not show
    /// are let go.
    fn pin(&mut self, shown: HashMap<BlobId, usize>, blobs: &mut Blobs) {
        for blob in self.pinned.keys().filter(|blob| !shown.contains_key(*blob)) {
            blobs.unpin(blob);
        }
        for blob in shown.keys().filter(|blob| !self.pinned.contains_key(*blob)) {
            blobs.pin(*blob);
        }
        self.held = shown.values().sum();
        self.pinned = shown;
    }

    /// The program's hints as the client may get them: at most
    /// [`MAX_PIECES`] of them and [`MAX_ELEMENTS`] CBOR items at every
    /// level, counted before they are read (read, a byte of CBOR grows to
    /// a whole hint or value in memory); of the kinds
    /// the client moves, their strings bounded, the leaving page's pieces
    /// checked as a frame's (a picture by the hash of its pixels, what is
    /// left out of a frame dropped), a launcher's picture one the program
    /// sent.
    fn hints(&mut self, id: SurfaceId, kinds: HintKinds, bytes: &[u8]) -> Result<Vec<u8>, String> {
        match items(bytes) {
            Some(n) if n <= MAX_PIECES as u64 => {}
            Some(n) => return Err(format!("{n} hints, at most {MAX_PIECES}")),
            None => return Err("hints that are not a list of a stated length".into()),
        }
        match elements(bytes) {
            Some(n) if n <= MAX_ELEMENTS => {}
            Some(n) => return Err(format!("hints of {n} CBOR items at every level, at most {MAX_ELEMENTS}")),
            None => return Err("hints whose CBOR items cannot be counted from their heads".into()),
        }
        let read: Vec<Lenient<Hint>> = wire::decode(bytes).map_err(|err| format!("hints that do not read: {err}"))?;
        let (mut kept, mut left_out) = (Vec::new(), BTreeSet::new());
        for hint in read {
            match hint {
                Lenient::Unknown => {
                    left_out.insert("a hint of a kind this daemon does not know");
                }
                Lenient::Known(hint) => kept.extend(self.hint(kinds, hint, &mut left_out)?),
            }
        }
        if left_out != self.hints_left_out {
            if !left_out.is_empty() {
                tracing::warn!(window = id.0, left_out = ?left_out, "remote: hints left out of a program's frames; warned again when this changes");
            }
            self.hints_left_out = left_out;
        }
        wire::encode(&kept).map_err(|err| format!("the checked hints do not encode: {err}"))
    }

    fn hint(&self, kinds: HintKinds, mut hint: Hint, left_out: &mut BTreeSet<&'static str>) -> Result<Option<Hint>, String> {
        if !kinds.has(hint.kind()) {
            left_out.insert("a hint of a kind the client does not move");
            return Ok(None);
        }
        match &mut hint {
            Hint::Press { id, .. } | Hint::Segment { id, .. } => bounded(id)?,
            Hint::Scroll { key, .. } => bounded(key)?,
            Hint::Turn { leaving, .. } => {
                let mut kept = Vec::with_capacity(leaving.len());
                for piece in leaving.drain(..) {
                    let (piece, slot) = self.check(piece)?;
                    match slot.left_out {
                        Some(why) => {
                            left_out.insert(why);
                        }
                        None => kept.push(piece),
                    }
                }
                *leaving = kept;
            }
            Hint::Wave { cells, .. } => {
                for cell in cells.iter_mut() {
                    bounded(&cell.id)?;
                    match &mut cell.face {
                        Face::Own { .. } => {}
                        Face::Letter { letter, .. } => bounded(letter)?,
                        // By the hash of its pixels, as the frame's pictures.
                        Face::Picture { blob, width, height } => match self.local(&BlobId(*blob)) {
                            Some(bitmap) => (*blob, *width, *height) = (bitmap.blob.0, bitmap.width, bitmap.height),
                            None => {
                                left_out.insert("a wave with a picture the program did not send");
                                return Ok(None);
                            }
                        },
                    }
                }
            }
        }
        Ok(Some(hint))
    }
}

/// The kind of `prim` when it is not a program's to draw: another
/// window's pixels, the layers of other programs and the dictation orb
/// are the shell's; pixels go only as a `Piece::Bitmap`, by hash. A
/// `Wallpaper` is the program's own backdrop (its glass is drawn over it)
/// and goes through.
fn foreign(prim: &Prim) -> Option<&'static str> {
    match prim {
        Prim::Content { .. } => Some("Content"),
        Prim::Layers(_) => Some("Layers"),
        Prim::Orb { .. } => Some("Orb"),
        Prim::Bitmap { .. } => Some("Bitmap"),
        Prim::Shadow { .. } | Prim::Plate { .. } | Prim::Backdrop { .. } | Prim::Wallpaper { .. } => None,
        Prim::Text { .. } | Prim::Icon { .. } | Prim::Opacity(_) | Prim::TextEffect { .. } | Prim::Clip(_) => None,
    }
}

/// What `prim` is when it is the program's to draw but not at its size:
/// a `Wallpaper` whose rect is not a number (NaN, infinite) or has a side
/// past [`MAX_SIDE`] points, which the client would bake a miniature of
/// at that size (T63i).
fn misfit(prim: &Prim) -> Option<&'static str> {
    match prim {
        Prim::Wallpaper { rect, .. } => {
            let finite = [rect.x, rect.y, rect.w, rect.h].iter().all(|v| v.is_finite());
            let side = |s: f32| s.abs() <= MAX_SIDE as f32;
            (!finite || !side(rect.w) || !side(rect.h)).then_some("Wallpaper of a rect not a number or wider than MAX_SIDE")
        }
        _ => None,
    }
}

/// A refusal when a string of `prim` is longer than [`MAX_STRING`].
fn long(prim: &Prim) -> Result<(), String> {
    match prim {
        Prim::Shadow { id, .. } | Prim::Plate { id, .. } | Prim::Backdrop { id, .. } | Prim::Wallpaper { id, .. } => bounded(id),
        Prim::Text { text, .. } => bounded(text),
        Prim::Content { .. } | Prim::Icon { .. } | Prim::Orb { .. } | Prim::Bitmap { .. }
        | Prim::Layers(_) | Prim::Opacity(_) | Prim::TextEffect { .. } | Prim::Clip(_) => Ok(()),
    }
}

/// The length of the CBOR array `bytes` begins with, read from its head
/// alone; `None` when they begin with anything else, or with an array of
/// no stated length.
fn items(bytes: &[u8]) -> Option<u64> {
    let (&head, rest) = bytes.split_first()?;
    if head >> 5 != 4 {
        return None;
    }
    let number = |len: usize| rest.get(..len).map(|be| be.iter().fold(0, |n, b| n << 8 | u64::from(*b)));
    match head & 0x1f {
        small @ 0..=23 => Some(u64::from(small)),
        24 => number(1),
        25 => number(2),
        26 => number(4),
        27 => number(8),
        _ => None,
    }
}

/// The data items of the CBOR `bytes` at every level, the outermost one
/// included and a map's key and value two, counted from their heads alone
/// in one pass over the bytes, nothing of them read into memory; `None`
/// when they do not begin with one item of stated lengths that ends within
/// them (an indefinite length, a tag, a head or a string cut short, a
/// length past what fits). For a program's hints, and for a whole
/// `ToDaemon` before it is read (T44: `Delta.middle`).
pub fn elements(bytes: &[u8]) -> Option<u64> {
    walk(bytes).map(|(counted, _)| counted)
}

/// [`elements`] of the item `bytes` begin with, and where it ends: the
/// bytes past it are the next item's.
pub fn walk(bytes: &[u8]) -> Option<(u64, usize)> {
    // `due`: the items still to come; an array of n adds n, a map 2n.
    let (mut at, mut due, mut counted) = (0_usize, 1_u64, 0_u64);
    while due > 0 {
        let head = *bytes.get(at)?;
        let (major, info) = (head >> 5, head & 0x1f);
        let width = match info {
            0..=23 => 0,
            24 => 1,
            25 => 2,
            26 => 4,
            27 => 8,
            _ => return None,
        };
        let arg = match width {
            0 => u64::from(info),
            _ => bytes.get(at + 1..at + 1 + width)?.iter().fold(0, |n, b| n << 8 | u64::from(*b)),
        };
        at += 1 + width;
        due -= 1;
        counted += 1;
        match major {
            0 | 1 | 7 => {}
            2 | 3 => at = at.checked_add(usize::try_from(arg).ok()?).filter(|end| *end <= bytes.len())?,
            4 => due = due.checked_add(arg)?,
            5 => due = due.checked_add(arg.checked_mul(2)?)?,
            _ => return None,
        }
    }
    Some((counted, at))
}

fn bounded(text: &str) -> Result<(), String> {
    match text.len() {
        len if len > MAX_STRING => Err(format!("a string of {len} bytes, at most {MAX_STRING}")),
        _ => Ok(()),
    }
}

#[cfg(test)]
mod tests {
    // ---- T36 ----
    //
    // A program's socket against `Apps`, as `nova-app` talks on it
    // (`client/scene.rs`): `Hello`, bitmaps as sealed memfds before the
    // frame that shows them, frames as the `diff` of its whole lists. What
    // the client gets is the checked frames applied one after another.

    use super::*;
    use crate::blobs::tests::logged;
    use nova_remote_feed::{
        app::{Pixels, MAX_SIDE, VERSION},
        Mirror,
    };
    use nova_remote_protocol::{
        blob::BlobId,
        scene::{diff, BitmapRef, Lenient, Piece},
        wire,
    };
    use serde::Serialize;
    use tracing::Level;

    const APP: &str = "nova-files-app";
    const BUILD: &str = "9c5a9658";

    // ---- prims as the wire has them ----
    //
    // nova-remoted does not link nova-paint: the prims are written in their
    // wire shape and read as `Piece`s (`read` checks each reads as the
    // prim it is meant to be, so no test passes on an `Unknown`).

    #[derive(Clone, Copy, Serialize)]
    struct Rect {
        x: f32,
        y: f32,
        w: f32,
        h: f32,
    }

    #[derive(Clone, Copy, Serialize)]
    struct Color {
        r: f32,
        g: f32,
        b: f32,
        a: f32,
    }

    #[derive(Serialize)]
    struct TextStyle {
        size: f32,
        weight: u16,
        color: Color,
        mono: bool,
        tracking: f32,
        italic: bool,
    }

    #[derive(Serialize)]
    #[serde(rename_all = "lowercase")]
    enum WallStyle {
        Satin,
    }

    #[derive(Serialize)]
    struct WallpaperLook {
        style: WallStyle,
        base: Color,
        colors: [Color; 5],
        dark: bool,
    }

    #[derive(Serialize)]
    enum OrbPhase {
        Recording,
    }

    #[derive(Serialize)]
    struct OrbChannels {
        energy: f32,
        speed: f32,
        glow: f32,
        off_mul: f32,
        sat: f32,
        level: f32,
        flow: f32,
        hue_shift: f32,
        kick: f32,
        time: f32,
    }

    #[derive(Serialize)]
    struct OrbView {
        phase: OrbPhase,
        level: f32,
        time: f32,
        opacity: f32,
        motion: bool,
        channels: OrbChannels,
    }

    #[derive(Serialize)]
    enum LayerSlot {
        Top,
    }

    #[derive(Serialize)]
    enum Prim {
        Content { window: u64 },
        Text { pos: (f32, f32), text: String, style: TextStyle },
        Orb { rect: Rect, view: OrbView },
        Wallpaper { id: String, rect: Rect, radius: f32, look: WallpaperLook },
        Layers(LayerSlot),
        Opacity(f32),
    }

    #[derive(Serialize)]
    enum Wire {
        Prim(Prim),
        Bitmap { rect: Rect, bitmap: BitmapRef, src: Option<Rect> },
    }

    const R: Rect = Rect { x: 4.0, y: 4.0, w: 32.0, h: 16.0 };
    const INK: Color = Color { r: 0.1, g: 0.2, b: 0.3, a: 1.0 };

    /// `piece` as the daemon reads it; `kind` is what it must read as.
    fn read(piece: Wire, kind: &str) -> Piece {
        let bytes = wire::encode(&piece).unwrap();
        match wire::decode::<Lenient<Piece>>(&bytes).unwrap() {
            Lenient::Known(read) if format!("{read:?}").contains(kind) => read,
            other => panic!("the test's {kind} does not read as one: {other:?}"),
        }
    }

    fn text(text: &str) -> Piece {
        let style = TextStyle { size: 13.0, weight: 400, color: INK, mono: false, tracking: 0.0, italic: false };
        read(Wire::Prim(Prim::Text { pos: (8.0, 20.0), text: text.into(), style }), "Text {")
    }

    fn opacity(alpha: f32) -> Piece {
        read(Wire::Prim(Prim::Opacity(alpha)), "Opacity(")
    }

    fn content(window: u64) -> Piece {
        read(Wire::Prim(Prim::Content { window }), "Content {")
    }

    fn layers() -> Piece {
        read(Wire::Prim(Prim::Layers(LayerSlot::Top)), "Layers(")
    }

    fn wallpaper() -> Piece {
        wallpaper_named("wall")
    }

    /// A program's own backdrop (Мониторинг, Диски) under the id `id`.
    fn wallpaper_named(id: &str) -> Piece {
        wallpaper_at(id, R)
    }

    /// A program's own backdrop `id` at `rect`.
    fn wallpaper_at(id: &str, rect: Rect) -> Piece {
        let look = WallpaperLook { style: WallStyle::Satin, base: INK, colors: [INK; 5], dark: true };
        read(Wire::Prim(Prim::Wallpaper { id: id.into(), rect, radius: 12.0, look }), "Wallpaper {")
    }

    fn orb() -> Piece {
        let channels = OrbChannels {
            energy: 0.5,
            speed: 0.35,
            glow: 0.45,
            off_mul: 1.0,
            sat: 1.0,
            level: 0.0,
            flow: 0.0,
            hue_shift: 0.0,
            kick: 0.0,
            time: 0.0,
        };
        let view = OrbView { phase: OrbPhase::Recording, level: 0.3, time: 1.0, opacity: 1.0, motion: true, channels };
        read(Wire::Prim(Prim::Orb { rect: R, view }), "Orb {")
    }

    /// How the program names its bitmap `local` in a frame: its number in
    /// the first 8 bytes, little-endian, the rest zeros (nova-app
    /// `client/scene.rs`, `blob_of`).
    fn local(id: u64) -> BlobId {
        let mut bytes = [0; 32];
        bytes[..8].copy_from_slice(&id.to_le_bytes());
        BlobId(bytes)
    }

    /// A bitmap piece naming the program's bitmap `id` of `w`×`h`.
    fn bitmap(id: u64, w: u32, h: u32) -> Piece {
        read(Wire::Bitmap { rect: R, bitmap: BitmapRef { width: w, height: h, blob: local(id) }, src: None }, "Bitmap {")
    }

    /// The bitmaps a list names.
    fn refs(list: &[Piece]) -> Vec<BitmapRef> {
        list.iter()
            .filter_map(|p| match p {
                Piece::Bitmap { bitmap, .. } => Some(*bitmap),
                Piece::Prim(_) => None,
            })
            .collect()
    }

    /// Pixels the program wrote, every byte `fill`.
    fn pixels(w: u32, h: u32, fill: u8) -> Vec<u8> {
        vec![fill; (w * h * 4) as usize]
    }

    /// A bitmap memfd made as nova-app makes it: written, unmapped, sealed.
    fn sealed(w: u32, h: u32, fill: u8) -> OwnedFd {
        let mut memfd = Pixels::create(w, h).expect("a new bitmap memfd");
        memfd.pixels_mut().fill(fill);
        memfd.seal().expect("unmapped and sealed")
    }

    /// One window's program and its daemon, the client's copy of the list.
    struct Window {
        id: SurfaceId,
        seq: u32,
        /// The program's last list, for the next `diff`.
        sent: Vec<Piece>,
        /// The client's list: the checked frames applied.
        client: Vec<Lenient<Piece>>,
    }

    impl Window {
        fn new(apps: &mut Apps, id: u64, hints: HintKinds) -> Self {
            let id = SurfaceId(id);
            apps.open(id, hints);
            Self { id, seq: 0, sent: Vec::new(), client: Vec::new() }
        }

        fn say(&self, apps: &mut Apps, blobs: &mut Blobs, msg: ToDaemon, fd: Option<OwnedFd>) -> Heard {
            apps.heard(self.id, msg, fd, blobs)
        }

        fn hello(&self, apps: &mut Apps, blobs: &mut Blobs) -> Heard {
            self.say(apps, blobs, ToDaemon::Hello { app: APP.into(), build: BUILD.into(), version: VERSION }, None)
        }

        /// `Hello` that the daemon takes.
        fn welcomed(apps: &mut Apps, blobs: &mut Blobs, id: u64) -> Self {
            let window = Self::new(apps, id, HintKinds::ALL);
            let heard = window.hello(apps, blobs);
            assert!(matches!(heard, Heard::Say(ToApp::Welcome { .. })), "Hello of this release: Welcome, got {heard:?}");
            window
        }

        /// The program's bitmap `id`, `w`×`h`, every byte `fill`.
        fn bitmap(&self, apps: &mut Apps, blobs: &mut Blobs, id: u64, w: u32, h: u32, fill: u8) -> Heard {
            self.say(apps, blobs, ToDaemon::Bitmap { id, w, h }, Some(sealed(w, h, fill)))
        }

        /// The program's next frame: `list` as a `diff` from its last one.
        fn frame(&mut self, apps: &mut Apps, blobs: &mut Blobs, list: Vec<Piece>) -> Heard {
            self.hinted(apps, blobs, list, None)
        }

        /// The program's next frame with `hints` (CBOR of its hints).
        fn hinted(&mut self, apps: &mut Apps, blobs: &mut Blobs, list: Vec<Piece>, hints: Option<Vec<u8>>) -> Heard {
            self.seq += 1;
            let body = diff(&self.sent, &list);
            self.sent = list;
            self.say(apps, blobs, ToDaemon::Frame { seq: self.seq, epoch: 3, body, hints, size: None, scale: None, motion: None }, None)
        }

        /// The program's next frame, which the daemon must pass on: what the
        /// client shows after it.
        fn show(&mut self, apps: &mut Apps, blobs: &mut Blobs, list: Vec<Piece>) -> Vec<Piece> {
            let heard = self.frame(apps, blobs, list);
            self.shown(heard)
        }

        /// What the client shows after `heard`, which must be a frame: the
        /// pieces it can draw.
        fn shown(&mut self, heard: Heard) -> Vec<Piece> {
            let Heard::Frame(checked) = heard else { panic!("a frame for the client, got {heard:?}") };
            assert_eq!((checked.seq, checked.epoch), (self.seq, 3), "the program's numbers go with the frame");
            checked.body.apply(&mut self.client).unwrap_or_else(|err| panic!("the checked frames apply one after another: {err}"));
            self.client.iter().filter_map(|p| p.known().cloned()).collect()
        }
    }

    /// Guard: the prims written above read as what they are meant to be
    /// (a field off their shape would make them `Unknown`, and the tests
    /// below would pass without a `Content` ever reaching the daemon).
    #[test]
    fn the_tests_prims_read_as_prims() {
        let pieces = [text("a"), opacity(0.5), content(42), layers(), wallpaper(), orb(), bitmap(5, 2, 1)];
        for (piece, kind) in pieces.iter().zip(["Text", "Opacity", "Content", "Layers", "Wallpaper", "Orb", "Bitmap"]) {
            assert!(format!("{piece:?}").contains(kind), "{piece:?}");
        }
        let Piece::Bitmap { bitmap, .. } = &pieces[6] else { panic!("{:?}", pieces[6]) };
        assert_eq!(*bitmap, BitmapRef { width: 2, height: 1, blob: local(5) });
    }

    fn warns(lines: &[(Level, String)]) -> Vec<&str> {
        lines.iter().filter(|(level, _)| *level == Level::WARN).map(|(_, line)| line.as_str()).collect()
    }

    /// (1) A `Hello` of another version: a warning naming it, `Gone`, the
    /// window pixels, and the program's frames after go nowhere. Of this
    /// version: `Welcome` with the kinds of hints the client declared, and
    /// an info line naming the window's program, its build and version (6).
    #[test]
    fn incompatible_version_gone() {
        let (mut apps, mut blobs) = (Apps::default(), Blobs::default());
        for (n, version) in [(1, VERSION + 1), (2, VERSION - 1), (3, u32::MAX)] {
            let mut window = Window::new(&mut apps, n, HintKinds::ALL);
            let hello = ToDaemon::Hello { app: APP.into(), build: BUILD.into(), version };
            let (heard, lines) = logged(|| window.say(&mut apps, &mut blobs, hello, None));
            assert_eq!(heard, Heard::Gone, "Hello of version {version}, this daemon's is {VERSION}");
            let warned = warns(&lines);
            assert!(warned.iter().any(|w| w.contains(&version.to_string())), "a warning names version {version}: {lines:#?}");
            assert!(!apps.is_scene(window.id), "version {version}: the window goes as pixels");
            assert_eq!(window.frame(&mut apps, &mut blobs, vec![opacity(1.0)]), Heard::Nothing, "after Gone a frame goes nowhere");
            assert!(!apps.is_scene(window.id));
        }

        for (n, kinds) in [(4, HintKinds::ALL), (5, HintKinds::NONE)] {
            let window = Window::new(&mut apps, n, kinds);
            assert!(!apps.is_scene(window.id), "pixels until Hello");
            let (heard, lines) = logged(|| window.hello(&mut apps, &mut blobs));
            let Heard::Say(ToApp::Welcome { hints }) = heard else { panic!("Hello of version {VERSION}: Welcome, got {heard:?}") };
            assert_eq!(wire::encode(&hints).unwrap(), wire::encode(&kinds).unwrap(), "Welcome takes the kinds the client declared: {kinds:?}");
            if kinds == HintKinds::NONE {
                assert_eq!(hints, 0, "a client that moves no hints: none");
            }
            assert!(apps.is_scene(window.id), "the window goes as its scene");
            let info = lines.iter().any(|(level, line)| *level == Level::INFO && line.contains(APP) && line.contains(BUILD));
            assert!(info, "an info line names the program and its build: {lines:#?}");
            assert!(warns(&lines).is_empty(), "nothing to warn of: {lines:#?}");
        }
    }

    /// (2) A bitmap the daemon cannot read safely: refused with a warning,
    /// `Gone`, the window pixels; its pixels are not kept, and a frame after
    /// goes nowhere. A sealed one of the right size is kept and the scene
    /// goes on.
    #[test]
    fn unsealed_refused() {
        let (mut apps, mut blobs) = (Apps::default(), Blobs::default());
        let window = Window::welcomed(&mut apps, &mut blobs, 1);
        let (heard, lines) = logged(|| window.bitmap(&mut apps, &mut blobs, 1, 4, 4, 7));
        assert_eq!(heard, Heard::Nothing, "a sealed bitmap of the right size is kept");
        assert!(warns(&lines).is_empty(), "{lines:#?}");
        assert!(apps.is_scene(window.id));
        assert!(blobs.has(&BlobId::of(&pixels(4, 4, 7))), "kept under the hash of its pixels");

        let unsealed = || {
            let mut memory = Mirror::create(4, 4).unwrap();
            memory.pixels_mut().fill(9);
            memory.fd().try_clone_to_owned().unwrap()
        };
        let wide = MAX_SIDE + 1;
        // What is said, what comes with it, and the pixels behind it.
        type Case = (&'static str, ToDaemon, Option<OwnedFd>, Vec<Vec<u8>>);
        let cases: Vec<Case> = vec![
            ("no seals", ToDaemon::Bitmap { id: 2, w: 4, h: 4 }, Some(unsealed()), vec![pixels(4, 4, 9)]),
            ("2x2 sealed, said 3x3", ToDaemon::Bitmap { id: 2, w: 3, h: 3 }, Some(sealed(2, 2, 5)), vec![pixels(2, 2, 5), pixels(3, 3, 5)]),
            ("wider than 16384", ToDaemon::Bitmap { id: 2, w: wide, h: 1 }, Some(sealed(wide, 1, 6)), vec![pixels(wide, 1, 6)]),
            ("no memfd", ToDaemon::Bitmap { id: 2, w: 4, h: 4 }, None, vec![]),
        ];
        for (n, (what, msg, fd, never)) in (10..).zip(cases) {
            let mut window = Window::welcomed(&mut apps, &mut blobs, n);
            let (heard, lines) = logged(|| window.say(&mut apps, &mut blobs, msg, fd));
            assert_eq!(heard, Heard::Gone, "{what}: refused");
            assert!(!warns(&lines).is_empty(), "{what}: a warning says why: {lines:#?}");
            assert!(!apps.is_scene(window.id), "{what}: the window goes as pixels");
            for bytes in &never {
                assert!(!blobs.has(&BlobId::of(bytes)), "{what}: its pixels are not kept");
            }
            assert_eq!(window.frame(&mut apps, &mut blobs, vec![bitmap(2, 4, 4)]), Heard::Nothing, "{what}: after Gone a frame goes nowhere");
        }
        assert!(apps.is_scene(window.id), "another window's refusal leaves this one a scene");
    }

    /// (3) `Content`, `Layers` and `Orb` are not a program's to draw: they
    /// do not reach the client, with a warning naming each; the rest of the
    /// frame does (a `Wallpaper` too, T63b: a program's own backdrop), and
    /// the next frames (the program's `diff`s of its whole lists) still
    /// line up on the client.
    #[test]
    fn content_prim_dropped_with_warn() {
        let (mut apps, mut blobs) = (Apps::default(), Blobs::default());
        let mut window = Window::welcomed(&mut apps, &mut blobs, 7);
        assert_eq!(window.bitmap(&mut apps, &mut blobs, 5, 2, 1, 3), Heard::Nothing);
        let list = vec![text("Файлы"), content(42), opacity(0.5), layers(), bitmap(5, 2, 1), wallpaper(), orb(), text("Документы")];
        let (heard, lines) = logged(|| window.frame(&mut apps, &mut blobs, list));
        let shown = window.shown(heard);
        let allowed = [text("Файлы"), opacity(0.5), wallpaper(), text("Документы")];
        let prims: Vec<_> = shown.iter().filter(|p| matches!(p, Piece::Prim(_))).cloned().collect();
        assert_eq!(prims, allowed, "only what a program may draw reaches the client, its Wallpaper too");
        assert_eq!(refs(&shown).len(), 1, "the bitmap too: {shown:?}");
        let warned = warns(&lines).join("\n");
        for kind in ["Content", "Layers", "Orb"] {
            assert!(warned.contains(kind), "a warning names {kind}: {lines:#?}");
        }
        assert!(!warned.contains("Wallpaper"), "a program's Wallpaper is not left out: {lines:#?}");
        assert!(warned.contains('7'), "and the window: {warned}");
        assert!(apps.is_scene(window.id), "one of each is dropped, not the scene");

        // The program changes one text between a dropped prim and another:
        // its diff keeps pieces on both sides of them.
        let next = vec![text("Файлы"), content(42), opacity(0.5), layers(), bitmap(5, 2, 1), wallpaper(), orb(), text("Загрузки")];
        let heard = window.frame(&mut apps, &mut blobs, next);
        let shown = window.shown(heard);
        let prims: Vec<_> = shown.iter().filter(|p| matches!(p, Piece::Prim(_))).cloned().collect();
        assert_eq!(prims, [text("Файлы"), opacity(0.5), wallpaper(), text("Загрузки")], "the next delta lines up on the client");
        assert_eq!(refs(&shown).len(), 1);

        // And a frame that drops them all, then adds a text at the front.
        let last = vec![text("Новое"), text("Файлы"), bitmap(5, 2, 1)];
        let heard = window.frame(&mut apps, &mut blobs, last);
        let shown = window.shown(heard);
        let prims: Vec<_> = shown.iter().filter(|p| matches!(p, Piece::Prim(_))).cloned().collect();
        assert_eq!(prims, [text("Новое"), text("Файлы")]);
        assert_eq!(refs(&shown).len(), 1);
    }

    /// T63b: a `Wallpaper` in a program's scene is its own backdrop (the
    /// cards of Мониторинг and Диски are glass over it): it reaches the
    /// client as the program sent it, without a warning, where the program
    /// put it, and stays through the next frames. Its id is bounded as any
    /// string: at [`MAX_STRING`] bytes it goes, one byte more is `Gone`.
    #[test]
    fn wallpaper_prim_reaches_the_client() {
        let (mut apps, mut blobs) = (Apps::default(), Blobs::default());
        let mut window = Window::welcomed(&mut apps, &mut blobs, 9);
        let list = vec![wallpaper_named("monitor-backdrop"), text("Процессор"), opacity(0.8)];
        let (heard, lines) = logged(|| window.frame(&mut apps, &mut blobs, list.clone()));
        let shown = window.shown(heard);
        assert_eq!(shown, list, "the program's Wallpaper reaches the client as it was sent, in its place");
        assert!(warns(&lines).is_empty(), "nothing is left out, nothing to warn of: {lines:#?}");
        assert!(apps.is_scene(window.id));

        // The next frame changes only the text after it: the Wallpaper stays.
        let next = vec![wallpaper_named("monitor-backdrop"), text("Память"), opacity(0.8)];
        let shown = window.show(&mut apps, &mut blobs, next.clone());
        assert_eq!(shown, next, "the next delta keeps the Wallpaper on the client");

        // The id is a string: at the bound it goes, past it the scene ends.
        let at = "w".repeat(MAX_STRING);
        let shown = window.show(&mut apps, &mut blobs, vec![wallpaper_named(&at)]);
        assert_eq!(shown, [wallpaper_named(&at)], "an id of {MAX_STRING} bytes goes");
        let (heard, lines) = logged(|| window.frame(&mut apps, &mut blobs, vec![wallpaper_named(&format!("{at}w")), opacity(1.0)]));
        assert_eq!(heard, Heard::Gone, "an id of {} bytes", MAX_STRING + 1);
        assert!(!warns(&lines).is_empty(), "a warning: {lines:#?}");
        assert!(!apps.is_scene(window.id));
    }

    /// (3) The bounds of a window's scene: pieces in its list, bytes of one
    /// string, bytes of the whole list; at the bound it goes on, past it
    /// a warning and `Gone`. A delta that does not fit the list: the same.
    #[test]
    fn limits_enforced() {
        let (mut apps, mut blobs) = (Apps::default(), Blobs::default());
        const { assert!(MAX_PIECES >= 10_000 && MAX_STRING >= 4096, "room for a real window: 10 000 pieces, 4 KiB a string") };
        let pieces = MAX_LIST_BYTES / MAX_STRING + 1;
        assert!(pieces < MAX_PIECES, "the list's bytes are reached before its pieces");

        // Pieces: a list of MAX_PIECES, then one more.
        let mut window = Window::welcomed(&mut apps, &mut blobs, 1);
        let full = vec![opacity(1.0); MAX_PIECES];
        let shown = window.show(&mut apps, &mut blobs, full.clone());
        assert_eq!(shown.len(), MAX_PIECES, "at the bound the frame goes");
        let mut over = full;
        over.push(opacity(0.5));
        let (heard, lines) = logged(|| window.frame(&mut apps, &mut blobs, over));
        assert_eq!(heard, Heard::Gone, "{} pieces: past the bound", MAX_PIECES + 1);
        assert!(!warns(&lines).is_empty(), "a warning: {lines:#?}");
        assert!(!apps.is_scene(window.id));

        // A string: a text of MAX_STRING bytes, then one byte more.
        let mut window = Window::welcomed(&mut apps, &mut blobs, 2);
        let long = "ж".repeat(MAX_STRING / 2);
        assert_eq!(long.len(), MAX_STRING);
        window.show(&mut apps, &mut blobs, vec![text(&long)]);
        let (heard, lines) = logged(|| window.frame(&mut apps, &mut blobs, vec![text(&format!("{long}.")), opacity(1.0)]));
        assert_eq!(heard, Heard::Gone, "a text of {} bytes", MAX_STRING + 1);
        assert!(!warns(&lines).is_empty(), "a warning: {lines:#?}");
        // The program's name is a string too.
        let window = Window::new(&mut apps, 3, HintKinds::ALL);
        let hello = ToDaemon::Hello { app: "a".repeat(MAX_STRING + 1), build: BUILD.into(), version: VERSION };
        let (heard, lines) = logged(|| window.say(&mut apps, &mut blobs, hello, None));
        assert_eq!(heard, Heard::Gone, "a name of {} bytes", MAX_STRING + 1);
        assert!(!warns(&lines).is_empty(), "a warning: {lines:#?}");

        // The whole list: texts of MAX_STRING bytes added a few at a time,
        // half the bound goes, past it the scene ends.
        let mut window = Window::welcomed(&mut apps, &mut blobs, 4);
        let block = vec![text(&"x".repeat(MAX_STRING)); 32];
        let mut list = Vec::new();
        let mut ended = None;
        while list.len() < pieces + block.len() {
            list.extend(block.iter().cloned());
            let (heard, lines) = logged(|| window.frame(&mut apps, &mut blobs, list.clone()));
            if heard == Heard::Gone {
                assert!(!warns(&lines).is_empty(), "a warning: {lines:#?}");
                ended = Some(list.len());
                break;
            }
            window.shown(heard);
        }
        let ended = ended.unwrap_or_else(|| panic!("{} texts of {MAX_STRING} bytes, past {MAX_LIST_BYTES}: the scene goes on", list.len()));
        assert!(ended * MAX_STRING > MAX_LIST_BYTES / 2, "ended at {ended} texts of {MAX_STRING} bytes, under half of {MAX_LIST_BYTES}");
        assert!(!apps.is_scene(window.id));

        // A delta that keeps more than the list has.
        let mut window = Window::welcomed(&mut apps, &mut blobs, 5);
        window.show(&mut apps, &mut blobs, vec![opacity(1.0)]);
        let body = Delta { front: 2, back: 1, middle: vec![] };
        let (heard, lines) = logged(|| window.say(&mut apps, &mut blobs, ToDaemon::Frame { seq: 9, epoch: 3, body, hints: None, size: None, scale: None, motion: None }, None));
        assert_eq!(heard, Heard::Gone, "a frame that does not fit the list");
        assert!(!warns(&lines).is_empty(), "a warning: {lines:#?}");
    }

    /// (4) A frame names a bitmap by the program's number; the client gets
    /// it by the hash of the pixels the daemon took, its size as it was.
    /// The same pixels under two numbers are one hash. `Forget` ends a
    /// number: a frame naming it after does not pass the number on.
    #[test]
    fn local_id_maps_to_hash() {
        let (mut apps, mut blobs) = (Apps::default(), Blobs::default());
        let mut window = Window::welcomed(&mut apps, &mut blobs, 7);
        let icon = pixels(2, 1, 4);
        let hash = BlobId::of(&icon);
        assert_eq!(window.bitmap(&mut apps, &mut blobs, 5, 2, 1, 4), Heard::Nothing);
        assert_eq!(window.bitmap(&mut apps, &mut blobs, 6, 2, 1, 4), Heard::Nothing, "the same pixels under another number");
        let cover = pixels(3, 2, 8);
        assert_eq!(window.bitmap(&mut apps, &mut blobs, u64::from(u32::MAX) + 1, 3, 2, 8), Heard::Nothing);
        assert!(blobs.has(&hash) && blobs.has(&BlobId::of(&cover)), "the pixels are kept under their hashes");
        assert!(!blobs.has(&local(5)), "not under the program's number");

        let list = vec![text("a"), bitmap(5, 2, 1), bitmap(6, 2, 1), bitmap(u64::from(u32::MAX) + 1, 3, 2)];
        let shown = window.show(&mut apps, &mut blobs, list);
        let want = [
            BitmapRef { width: 2, height: 1, blob: hash },
            BitmapRef { width: 2, height: 1, blob: hash },
            BitmapRef { width: 3, height: 2, blob: BlobId::of(&cover) },
        ];
        assert_eq!(refs(&shown), want, "by hash: {shown:?}");
        assert_eq!(blobs.get(&hash), Some(icon.clone()), "the client asks for the hash and gets the pixels");

        // A memfd bigger than w·h·4: the bitmap is its first w·h·4 bytes.
        let mut memfd = Pixels::create(4, 4).unwrap();
        for (i, byte) in memfd.pixels_mut().iter_mut().enumerate() {
            *byte = i as u8;
        }
        let first: Vec<u8> = (0..2 * 2 * 4).map(|i| i as u8).collect();
        let heard = window.say(&mut apps, &mut blobs, ToDaemon::Bitmap { id: 9, w: 2, h: 2 }, Some(memfd.seal().unwrap()));
        assert_eq!(heard, Heard::Nothing);
        assert!(blobs.has(&BlobId::of(&first)), "the 2x2 bitmap of a 4x4 memfd: its first 16 bytes");

        // `Forget{5}`: 6 still names the same pixels.
        assert_eq!(window.say(&mut apps, &mut blobs, ToDaemon::Forget { id: 5 }, None), Heard::Nothing);
        let shown = window.show(&mut apps, &mut blobs, vec![text("a"), bitmap(6, 2, 1)]);
        assert_eq!(refs(&shown), [BitmapRef { width: 2, height: 1, blob: hash }], "6 is not forgotten with 5");

        // A frame naming the forgotten 5: a warning, and the client never
        // sees the program's number (it is no hash).
        let (heard, lines) = logged(|| window.frame(&mut apps, &mut blobs, vec![text("a"), bitmap(6, 2, 1), bitmap(5, 2, 1)]));
        assert!(!warns(&lines).is_empty(), "a frame naming a bitmap the daemon does not have: a warning: {lines:#?}");
        if heard != Heard::Gone {
            let shown = window.shown(heard);
            assert!(refs(&shown).iter().all(|r| r.blob != local(5)), "the program's number does not reach the client: {shown:?}");
        }
    }

    /// The coordinator's addition: a picture over 16 MiB (a 4K screenshot
    /// nova-view shows) reaches the daemon whole through its memfd, which
    /// a feed message (`wire::frame`, 16 MiB) could not carry.
    #[test]
    fn a_4k_bitmap_comes_whole_through_its_memfd() {
        let (mut apps, mut blobs) = (Apps::default(), Blobs::default());
        let mut window = Window::welcomed(&mut apps, &mut blobs, 7);
        let (w, h) = (3840, 2160);
        let mut memfd = Pixels::create(w, h).unwrap();
        for (i, byte) in memfd.pixels_mut().iter_mut().enumerate() {
            *byte = (i / 4096 % 251) as u8;
        }
        let shot: Vec<u8> = (0..(w * h * 4) as usize).map(|i| (i / 4096 % 251) as u8).collect();
        assert!(shot.len() > nova_remote_protocol::wire::MAX_FRAME, "over what one message carries");
        let heard = window.say(&mut apps, &mut blobs, ToDaemon::Bitmap { id: 1, w, h }, Some(memfd.seal().unwrap()));
        assert_eq!(heard, Heard::Nothing);
        let hash = BlobId::of(&shot);
        let shown = window.show(&mut apps, &mut blobs, vec![bitmap(1, w, h)]);
        assert_eq!(refs(&shown), [BitmapRef { width: w, height: h, blob: hash }]);
        assert!(blobs.get(&hash).is_some_and(|kept| kept == shot), "kept whole for the client");
    }

    /// (4) The bitmaps of every window's current list are pinned, and so
    /// is one sent for the next frame: new ones push out only the others,
    /// as the store turns over again and again. A bitmap leaves the pins
    /// when no list shows it and its program forgot it, or its window
    /// closed; then it is pushed out as any other.
    ///
    /// T36c: the store is 16 bitmaps and each round of the shell's pictures
    /// is 20 (it was 3 and 8): what the scenes pin is now within their
    /// share of the budget ([`Blobs::window_share`]), so "every bitmap
    /// pinned and over the budget" no longer happens.
    #[test]
    fn pinned_blobs_not_evicted() {
        const SIDE: u32 = 4;
        const ONE: usize = (SIDE * SIDE * 4) as usize;
        const ROUND: u8 = 20;
        let mut blobs = Blobs::with_budget(16 * ONE);
        let mut apps = Apps::default();
        let filler = |blobs: &mut Blobs, from: u8| {
            for fill in from..from + ROUND {
                let bytes = vec![fill; ONE];
                blobs.put(BlobId::of(&bytes), bytes);
            }
        };
        let a = BlobId::of(&pixels(SIDE, SIDE, 1));
        let c = BlobId::of(&pixels(SIDE, SIDE, 3));

        let mut seven = Window::welcomed(&mut apps, &mut blobs, 7);
        assert_eq!(seven.bitmap(&mut apps, &mut blobs, 1, SIDE, SIDE, 1), Heard::Nothing);
        seven.show(&mut apps, &mut blobs, vec![text("a"), bitmap(1, SIDE, SIDE)]);
        filler(&mut blobs, 100);
        assert!(blobs.has(&a), "a shown bitmap stays as the store turns over");
        assert!(!blobs.has(&BlobId::of(&[100; ONE])), "the oldest unpinned one went");
        assert!(blobs.has(&BlobId::of(&[119; ONE])), "the newest is kept");

        // Forgotten, but still in the list: pinned.
        assert_eq!(seven.say(&mut apps, &mut blobs, ToDaemon::Forget { id: 1 }, None), Heard::Nothing);
        filler(&mut blobs, 120);
        assert!(blobs.has(&a), "the list still shows it");

        // Window 8 shows C; new ones still go in and out.
        let mut eight = Window::welcomed(&mut apps, &mut blobs, 8);
        assert_eq!(eight.bitmap(&mut apps, &mut blobs, 1, SIDE, SIDE, 3), Heard::Nothing);
        eight.show(&mut apps, &mut blobs, vec![bitmap(1, SIDE, SIDE)]);
        filler(&mut blobs, 140);
        assert!(blobs.has(&a) && blobs.has(&c), "both windows' bitmaps stay");

        // Sent, not yet shown: the program sends a bitmap before the frame
        // that shows it, and the pictures of other windows and of the shell
        // that come between do not push it out.
        assert_eq!(eight.bitmap(&mut apps, &mut blobs, 2, SIDE, SIDE, 4), Heard::Nothing);
        assert_eq!(eight.bitmap(&mut apps, &mut blobs, 3, SIDE, SIDE, 5), Heard::Nothing);
        filler(&mut blobs, 160);
        for fill in [4, 5] {
            assert!(blobs.has(&BlobId::of(&pixels(SIDE, SIDE, fill))), "bitmap {fill}, sent for the next frame, stays");
        }
        let more = vec![bitmap(1, SIDE, SIDE), bitmap(2, SIDE, SIDE), bitmap(3, SIDE, SIDE)];
        eight.show(&mut apps, &mut blobs, more);
        filler(&mut blobs, 180);
        for fill in [1, 3, 4, 5] {
            assert!(blobs.has(&BlobId::of(&pixels(SIDE, SIDE, fill))), "pinned bitmap {fill} stays");
        }

        // 7's list leaves A (already forgotten): A goes like any other.
        seven.show(&mut apps, &mut blobs, vec![text("a")]);
        filler(&mut blobs, 200);
        assert!(!blobs.has(&a), "neither shown nor kept by its program: pushed out");

        // Window 8 closes: its bitmaps go too.
        apps.close(eight.id, &mut blobs);
        assert!(!apps.is_scene(eight.id));
        filler(&mut blobs, 220);
        assert!(!blobs.has(&c), "the closed window's bitmap is pushed out");
        assert!(blobs.has(&BlobId::of(&[239; ONE])), "and the store goes on");
    }

    /// (5) A program of the release before has no global: the compositor
    /// never names its window a scene, and it goes as pixels beside the
    /// windows that are scenes. A program whose first word is not `Hello`
    /// is not taken: a warning, `Gone`, pixels.
    #[test]
    fn program_n_minus_1_with_daemon_n() {
        let (mut apps, mut blobs) = (Apps::default(), Blobs::default());
        let older = SurfaceId(3);
        assert!(!apps.is_scene(older), "a window the compositor never named a scene");
        let mut window = Window::welcomed(&mut apps, &mut blobs, 7);
        window.show(&mut apps, &mut blobs, vec![text("a")]);
        assert!(apps.is_scene(window.id));
        assert!(!apps.is_scene(older), "the older program's window stays pixels beside a scene");

        let mut silent = Window::new(&mut apps, 8, HintKinds::ALL);
        assert!(!apps.is_scene(silent.id), "named a scene, no Hello yet: pixels");
        let (heard, lines) = logged(|| silent.frame(&mut apps, &mut blobs, vec![text("a")]));
        assert_eq!(heard, Heard::Gone, "a frame before Hello");
        assert!(!warns(&lines).is_empty(), "a warning: {lines:#?}");
        assert!(!apps.is_scene(silent.id));
        assert_eq!(silent.hello(&mut apps, &mut blobs), Heard::Nothing, "after Gone the socket says nothing more");
        assert!(!apps.is_scene(silent.id));

        // Closing a scene: back to pixels; the others are untouched.
        apps.close(window.id, &mut blobs);
        assert!(!apps.is_scene(window.id));
    }

    // ---- T36c ----
    //
    // What a program's scene may hold of the daemon's memory: the bitmaps
    // its list shows and those sent since its last frame, within the
    // window's share of the store ([`Blobs::window_share`]) and, with the
    // other windows', within the programs' share ([`Blobs::apps_share`]);
    // past it a warning and `Gone`, its pins let go, the window pixels.
    // What is left out of a frame reaches the client as a placeholder in
    // its place, so that the hints' positions are the program's.

    use nova_paint::hint::{Axis, WaveCell};

    /// The test bitmaps: EDGE×EDGE, BITMAP bytes each; a store of 16.
    const EDGE: u32 = 16;
    const BITMAP: usize = (EDGE * EDGE * 4) as usize;

    fn small() -> Blobs {
        Blobs::with_budget(16 * BITMAP)
    }

    /// The shell's pictures as the compositor puts them: `n` of BITMAP
    /// bytes, every byte of the k-th `from + k`.
    fn shell(blobs: &mut Blobs, from: u8, n: u8) -> Vec<BlobId> {
        (from..from + n)
            .map(|fill| {
                let bytes = vec![fill; BITMAP];
                let id = BlobId::of(&bytes);
                blobs.put(id, bytes);
                id
            })
            .collect()
    }

    fn square(fill: u8) -> BlobId {
        BlobId::of(&pixels(EDGE, EDGE, fill))
    }

    /// A rect of the wire's shape, as the hints carry it.
    fn rect() -> Piece {
        bitmap(0, 1, 1)
    }

    fn scroll(range: (u32, u32)) -> Hint {
        let Piece::Bitmap { rect: view, .. } = rect() else { unreachable!() };
        Hint::Scroll { key: "files".into(), axis: Axis::Vertical, range, view, laid: 0.0, max: 400.0, serial: 0, stiff: false }
    }

    fn turn(page: (u32, u32)) -> Hint {
        let Piece::Bitmap { rect: area, .. } = rect() else { unreachable!() };
        Hint::Turn { event: 1, ago_ms: 0, page, area, side: 1.0, leaving: vec![] }
    }

    /// A wave of one cell whose face is the picture `blob`.
    fn wave(range: (u32, u32), blob: BlobId) -> Hint {
        let Piece::Bitmap { rect, .. } = rect() else { unreachable!() };
        let face = Face::Picture { blob: blob.0, width: EDGE, height: EDGE };
        Hint::Wave { event: 1, ago_ms: 0, cells: vec![WaveCell { range, row: 0, col: 0, rect, id: "apps-0".into(), face }] }
    }

    impl Window {
        /// `heard`, which must be a frame, applied to the client's list as
        /// it is (the placeholders kept): the frame.
        fn took(&mut self, heard: Heard) -> Checked {
            let Heard::Frame(checked) = heard else { panic!("a frame for the client, got {heard:?}") };
            checked.body.clone().apply(&mut self.client).unwrap_or_else(|err| panic!("the checked frames apply one after another: {err}"));
            checked
        }

        /// Bitmaps `fills` of EDGE×EDGE under the program's numbers `fill`.
        fn squares(&self, apps: &mut Apps, blobs: &mut Blobs, fills: impl IntoIterator<Item = u8>) {
            for fill in fills {
                assert_eq!(self.bitmap(apps, blobs, u64::from(fill), EDGE, EDGE, fill), Heard::Nothing, "bitmap {fill} within the share");
                assert!(apps.is_scene(self.id));
            }
        }
    }

    /// A program sends bitmaps and no frame: up to its room in the store it
    /// goes on; the bitmap past it is a warning and `Gone`, is not kept,
    /// and the window's pins go (the shell's pictures push its bitmaps out).
    /// The daemon goes on: another window keeps its bitmap and its frames,
    /// a new one is welcomed.
    #[test]
    fn over_the_share_without_a_frame_gone() {
        let (mut apps, mut blobs) = (Apps::default(), small());
        let mut other = Window::welcomed(&mut apps, &mut blobs, 2);
        other.squares(&mut apps, &mut blobs, [200]);
        other.show(&mut apps, &mut blobs, vec![text("b"), bitmap(200, EDGE, EDGE)]);

        let room = blobs.window_share().min(blobs.apps_share() - BITMAP) / BITMAP;
        assert!((2..100).contains(&room), "room for {room} test bitmaps");
        let window = Window::welcomed(&mut apps, &mut blobs, 1);
        window.squares(&mut apps, &mut blobs, 1..=room as u8);
        let past = room as u8 + 1;
        let (heard, lines) = logged(|| window.bitmap(&mut apps, &mut blobs, u64::from(past), EDGE, EDGE, past));
        assert_eq!(heard, Heard::Gone, "bitmap {past}, past the room of {room}");
        assert!(!warns(&lines).is_empty(), "a warning says why: {lines:#?}");
        assert!(!apps.is_scene(window.id), "the window goes as pixels");
        assert!(!blobs.has(&square(past)), "the bitmap past the share is not kept");

        shell(&mut blobs, 100, 20);
        for fill in 1..=room as u8 {
            assert!(!blobs.has(&square(fill)), "bitmap {fill} of the window that is gone: no longer pinned, pushed out");
        }
        assert!(blobs.has(&square(200)), "the other window keeps its bitmap");
        let shown = other.show(&mut apps, &mut blobs, vec![text("c"), bitmap(200, EDGE, EDGE)]);
        assert_eq!(refs(&shown), [BitmapRef { width: EDGE, height: EDGE, blob: square(200) }], "and its frames go on");
        let mut new = Window::welcomed(&mut apps, &mut blobs, 3);
        new.show(&mut apps, &mut blobs, vec![text("d")]);
        assert_eq!(window.bitmap(&mut apps, &mut blobs, 50, EDGE, EDGE, 50), Heard::Nothing, "after Gone the socket says nothing more");
    }

    /// The same with frames: what the list shows and what was sent after
    /// count; a frame that shows only some lets the others go, and the
    /// program may send as many again; one past the room ends the scene.
    #[test]
    fn over_the_share_with_a_frame_gone() {
        let (mut apps, mut blobs) = (Apps::default(), small());
        let room = (blobs.window_share().min(blobs.apps_share()) / BITMAP) as u8;
        assert!((2..100).contains(&room), "room for {room} test bitmaps");
        let half = room / 2;
        let mut window = Window::welcomed(&mut apps, &mut blobs, 1);
        window.squares(&mut apps, &mut blobs, 1..=room);
        let list: Vec<Piece> = (1..=half).map(|n| bitmap(u64::from(n), EDGE, EDGE)).collect();
        assert_eq!(refs(&window.show(&mut apps, &mut blobs, list)).len(), half as usize);

        // The list shows `half`: the rest were let go, and room for as many.
        window.squares(&mut apps, &mut blobs, room + 1..=room + (room - half));
        let mut list: Vec<Piece> = (1..=half).chain(room + 1..=2 * room - half).map(|n| bitmap(u64::from(n), EDGE, EDGE)).collect();
        list.push(text("full"));
        assert_eq!(refs(&window.show(&mut apps, &mut blobs, list)).len(), room as usize, "a list at its room goes");

        let past = 2 * room - half + 1;
        let (heard, lines) = logged(|| window.bitmap(&mut apps, &mut blobs, u64::from(past), EDGE, EDGE, past));
        assert_eq!(heard, Heard::Gone, "a bitmap past the room of {room} its list fills");
        assert!(!warns(&lines).is_empty(), "a warning says why: {lines:#?}");
        assert!(!apps.is_scene(window.id));
        assert!(!blobs.has(&square(past)));
        shell(&mut blobs, 100, 20);
        assert!(!blobs.has(&square(1)), "the list of the window that is gone is no longer pinned");

        // A frame pins again what an earlier frame let go and the program
        // did not forget: a frame past the room ends the scene too.
        let mut again = Window::welcomed(&mut apps, &mut blobs, 2);
        let base = 20;
        again.squares(&mut apps, &mut blobs, base..base + room);
        let list: Vec<Piece> = (base..base + half).map(|n| bitmap(u64::from(n), EDGE, EDGE)).collect();
        again.show(&mut apps, &mut blobs, list);
        again.squares(&mut apps, &mut blobs, base + room..base + 2 * room - half);
        let all: Vec<Piece> = (base..base + 2 * room - half).map(|n| bitmap(u64::from(n), EDGE, EDGE)).collect();
        let (heard, lines) = logged(|| again.frame(&mut apps, &mut blobs, all));
        assert_eq!(heard, Heard::Gone, "a frame showing {} bitmaps, past the room of {room}", 2 * room - half);
        assert!(!warns(&lines).is_empty(), "a warning says why: {lines:#?}");
        assert!(!apps.is_scene(again.id));
        shell(&mut blobs, 100, 20);
        for fill in base..base + 2 * room - half {
            assert!(!blobs.has(&square(fill)), "bitmap {fill} of the window that is gone is pushed out");
        }
    }

    /// Every window within its own share, together past the programs':
    /// `Gone` to the one whose bitmap crosses it; those before it keep
    /// theirs.
    #[test]
    fn every_window_together_within_the_apps_share() {
        let (mut apps, mut blobs) = (Apps::default(), small());
        let (each, all) = (blobs.window_share() / BITMAP, blobs.apps_share() / BITMAP);
        assert!(each >= 1 && all >= each, "{each} a window, {all} together");
        let (mut fill, mut kept, mut gone) = (1u8, Vec::new(), None);
        'windows: for n in 1..=(all / each + 2) as u64 {
            let window = Window::welcomed(&mut apps, &mut blobs, n);
            for _ in 0..each {
                let (heard, lines) = logged(|| window.bitmap(&mut apps, &mut blobs, u64::from(fill), EDGE, EDGE, fill));
                if heard == Heard::Gone {
                    assert!(!warns(&lines).is_empty(), "a warning says why: {lines:#?}");
                    gone = Some((window.id, fill));
                    break 'windows;
                }
                assert_eq!(heard, Heard::Nothing);
                kept.push((window.id, fill));
                fill += 1;
            }
        }
        let (id, past) = gone.unwrap_or_else(|| panic!("{} bitmaps pinned, past the {all} of every window together", kept.len()));
        assert_eq!(kept.len(), all, "the scenes pin up to their share together, no more");
        assert!(!apps.is_scene(id) && !blobs.has(&square(past)));
        shell(&mut blobs, 100, 20);
        for (window, fill) in kept {
            if window != id {
                assert!(apps.is_scene(window), "window {} stays a scene", window.0);
                assert!(blobs.has(&square(fill)), "window {} keeps bitmap {fill}", window.0);
            }
        }
    }

    /// Windows that pin as much as they are let leave the shell its part
    /// of the store: its pictures put after (the wallpaper, icons sent once
    /// a connection) are all kept, and so are the windows'.
    #[test]
    fn the_shell_keeps_its_share() {
        let (mut apps, mut blobs) = (Apps::default(), small());
        let each = blobs.window_share() / BITMAP;
        let mut fill = 1u8;
        let mut windows = Vec::new();
        for n in 1..=4 {
            let window = Window::welcomed(&mut apps, &mut blobs, n);
            let mut sent = Vec::new();
            for _ in 0..each {
                if window.bitmap(&mut apps, &mut blobs, u64::from(fill), EDGE, EDGE, fill) == Heard::Gone {
                    break;
                }
                sent.push(fill);
                fill += 1;
            }
            windows.push((window.id, sent));
        }
        let room = (16 * BITMAP - blobs.apps_share()) / BITMAP;
        let theirs = shell(&mut blobs, 150, room as u8);
        for (n, id) in theirs.iter().enumerate() {
            assert!(blobs.has(id), "the shell's picture {n} of {room}: kept beside the windows' pins");
        }
        for (id, sent) in windows.iter().filter(|(id, _)| apps.is_scene(*id)) {
            assert!(sent.iter().all(|fill| blobs.has(&square(*fill))), "window {} keeps its bitmaps", id.0);
        }
    }

    /// The size a bitmap is said to be is weighed before its memfd is
    /// looked at: one past the window's room is refused for that, its
    /// memfd not opened (were it opened, the refusal would be of its
    /// seals: a memfd that is not sealed says which came first), nor its
    /// pixels hashed or kept. A 16384² one (1 GiB) on the daemon's own
    /// store; one that is small but more than the room the window has left.
    #[test]
    fn a_bitmap_over_the_share_is_not_read() {
        let unsealed = |w: u32, h: u32| {
            let memory = Mirror::create(w, h).unwrap();
            memory.fd().try_clone_to_owned().unwrap()
        };
        let opened = |fd: &OwnedFd, w: u32, h: u32| Sealed::open(fd.try_clone().unwrap(), w, h).map(|_| ()).unwrap_err().to_string();

        let (mut apps, mut blobs) = (Apps::default(), Blobs::default());
        assert!(u64::from(MAX_SIDE).pow(2) * 4 > blobs.window_share() as u64, "16384² is past a window's share");
        let window = Window::welcomed(&mut apps, &mut blobs, 1);
        let fd = unsealed(4, 4);
        let seals = opened(&fd, MAX_SIDE, MAX_SIDE);
        let (heard, lines) = logged(|| window.say(&mut apps, &mut blobs, ToDaemon::Bitmap { id: 1, w: MAX_SIDE, h: MAX_SIDE }, Some(fd)));
        assert_eq!(heard, Heard::Gone, "16384²: past the share");
        let warned = warns(&lines).join("\n");
        assert!(!warned.is_empty(), "a warning: {lines:#?}");
        assert!(!warned.contains(&seals), "refused for its size, before its memfd is opened: {warned}");

        // Small, sealed, past the room: refused, not kept.
        let (mut apps, mut blobs) = (Apps::default(), small());
        let room = (blobs.window_share().min(blobs.apps_share()) / BITMAP) as u32;
        let window = Window::welcomed(&mut apps, &mut blobs, 1);
        let (heard, lines) = logged(|| window.bitmap(&mut apps, &mut blobs, 1, EDGE, EDGE * (room + 1), 9));
        assert_eq!(heard, Heard::Gone, "one bitmap of {} test bitmaps' bytes, past the room of {room}", room + 1);
        assert!(!warns(&lines).is_empty(), "a warning: {lines:#?}");
        assert!(!blobs.has(&BlobId::of(&pixels(EDGE, EDGE * (room + 1), 9))), "not kept");

        // Within the share alone, past what the window has left of it.
        let window = Window::welcomed(&mut apps, &mut blobs, 2);
        window.squares(&mut apps, &mut blobs, 1..room as u8);
        let fd = unsealed(EDGE, EDGE * 2);
        let seals = opened(&fd, EDGE, EDGE * 2);
        let (heard, lines) = logged(|| window.say(&mut apps, &mut blobs, ToDaemon::Bitmap { id: 99, w: EDGE, h: EDGE * 2 }, Some(fd)));
        assert_eq!(heard, Heard::Gone, "two bitmaps' bytes with room for one");
        let warned = warns(&lines).join("\n");
        assert!(!warned.is_empty() && !warned.contains(&seals), "refused for its size, its memfd not opened: {warned}");
    }

    /// The hints are weighed before they are read: more of them than a
    /// list has pieces is `Gone` with a warning (read one by one, each a
    /// byte of CBOR would grow to a whole hint in memory). A few go.
    #[test]
    fn hints_past_the_bound_gone_unread() {
        let (mut apps, mut blobs) = (Apps::default(), Blobs::default());
        let mut window = Window::welcomed(&mut apps, &mut blobs, 1);
        let few = wire::encode(&vec![scroll((0, 1)), turn((0, 1))]).unwrap();
        let heard = window.hinted(&mut apps, &mut blobs, vec![text("a")], Some(few));
        let checked = window.took(heard);
        let passed: Vec<Hint> = wire::decode(checked.hints.as_deref().expect("the hints go")).unwrap();
        assert_eq!(passed.len(), 2, "a few hints go");

        let many = wire::encode(&vec![Lenient::<Hint>::Unknown; MAX_PIECES + 1]).unwrap();
        let (heard, lines) = logged(|| window.hinted(&mut apps, &mut blobs, vec![text("b")], Some(many)));
        assert_eq!(heard, Heard::Gone, "{} hints", MAX_PIECES + 1);
        assert!(!warns(&lines).is_empty(), "a warning says why: {lines:#?}");
        assert!(!apps.is_scene(window.id));
    }

    /// A piece left out of a frame (a prim not the program's to draw, a
    /// bitmap it did not send) reaches the client as a placeholder in its
    /// place (`Lenient::Unknown`, which the client keeps and does not draw):
    /// the client's list is as long as the program's, the frame's `front`
    /// and `back` are the program's, and the ranges of `Scroll`, `Turn` and
    /// a wave's cells, passed as they are, lie on the same pieces.
    #[test]
    fn a_left_out_piece_keeps_its_place() {
        let (mut apps, mut blobs) = (Apps::default(), Blobs::default());
        let mut window = Window::welcomed(&mut apps, &mut blobs, 7);
        assert_eq!(window.bitmap(&mut apps, &mut blobs, 5, EDGE, EDGE, 5), Heard::Nothing);
        let Piece::Bitmap { rect, src, .. } = bitmap(5, EDGE, EDGE) else { unreachable!() };
        let by_hash = Piece::Bitmap { rect, bitmap: BitmapRef { width: EDGE, height: EDGE, blob: square(5) }, src };
        let k = |piece: Piece| Lenient::Known(piece);
        let u = || Lenient::<Piece>::Unknown;

        let one = vec![text("title"), content(42), text("r1"), text("r2"), orb(), text("r3"), bitmap(5, EDGE, EDGE), bitmap(6, EDGE, EDGE), text("end")];
        let hints = vec![scroll((2, 6)), turn((1, 6)), wave((6, 7), local(5))];
        let heard = window.hinted(&mut apps, &mut blobs, one.clone(), Some(wire::encode(&hints).unwrap()));
        let checked = window.took(heard);
        let want = vec![k(text("title")), u(), k(text("r1")), k(text("r2")), u(), k(text("r3")), k(by_hash.clone()), u(), k(text("end"))];
        assert_eq!(window.client, want, "a placeholder where a piece is left out");
        let passed: Vec<Hint> = wire::decode(checked.hints.as_deref().expect("the hints go")).unwrap();
        // T40: the wave's picture by the hash of its pixels, as the frame's.
        let by_hash_hints = vec![scroll((2, 6)), turn((1, 6)), wave((6, 7), square(5))];
        assert_eq!(passed, by_hash_hints, "the hints' positions are the program's, and lie on the same pieces");

        // r2 changes: the program keeps 3 in front and 5 at the back,
        // counting what was left out; so does the client.
        let mut two = one.clone();
        two[3] = text("r2'");
        let expected = diff(&one, &two);
        let heard = window.frame(&mut apps, &mut blobs, two.clone());
        let checked = window.took(heard);
        assert_eq!((checked.body.front, checked.body.back), (expected.front, expected.back), "front and back as the program's");
        assert_eq!(window.client.len(), two.len());
        assert_eq!(window.client[3], k(text("r2'")));

        // The Content goes: one fewer on both sides.
        let mut three = two.clone();
        three.remove(1);
        let expected = diff(&two, &three);
        let heard = window.frame(&mut apps, &mut blobs, three.clone());
        let checked = window.took(heard);
        assert_eq!((checked.body.front, checked.body.back), (expected.front, expected.back));
        let want = vec![k(text("title")), k(text("r1")), k(text("r2'")), u(), k(text("r3")), k(by_hash), u(), k(text("end"))];
        assert_eq!(window.client, want);
    }

    /// What is left out is warned of once a window, when the set of what it
    /// leaves out changes, not on every frame (up to 60 a second, the whole
    /// session long); each window has its own. The same for hints.
    #[test]
    fn a_left_out_kind_warned_once_per_change() {
        let (mut apps, mut blobs) = (Apps::default(), Blobs::default());
        let mut window = Window::welcomed(&mut apps, &mut blobs, 1);
        let warned = |window: &mut Window, apps: &mut Apps, blobs: &mut Blobs, list: Vec<Piece>| {
            let (heard, lines) = logged(|| window.frame(apps, blobs, list));
            window.took(heard);
            warns(&lines).iter().map(|line| line.to_string()).collect::<Vec<_>>()
        };
        let first = warned(&mut window, &mut apps, &mut blobs, vec![content(100), text("0")]);
        assert_eq!(first.len(), 1, "the first Content: {first:#?}");
        assert!(first[0].contains("Content"));
        for n in 1..6 {
            let again = warned(&mut window, &mut apps, &mut blobs, vec![content(100 + n), text(&n.to_string())]);
            assert_eq!(again, Vec::<String>::new(), "frame {n}: the same left out again");
        }

        let mut other = Window::welcomed(&mut apps, &mut blobs, 2);
        let theirs = warned(&mut other, &mut apps, &mut blobs, vec![content(200), text("0")]);
        assert_eq!(theirs.len(), 1, "another window's own warning: {theirs:#?}");

        let more = warned(&mut window, &mut apps, &mut blobs, vec![content(110), layers(), text("6")]);
        assert_eq!(more.len(), 1, "Layers too: the set changed: {more:#?}");
        assert!(more[0].contains("Layers"));
        let again = warned(&mut window, &mut apps, &mut blobs, vec![content(111), layers(), text("7")]);
        assert_eq!(again, Vec::<String>::new(), "the same set again");
        let fewer = warned(&mut window, &mut apps, &mut blobs, vec![content(112), text("8")]);
        assert!(fewer.len() <= 1, "back to Content alone: at most once: {fewer:#?}");
        let again = warned(&mut window, &mut apps, &mut blobs, vec![content(113), text("9")]);
        assert_eq!(again, Vec::<String>::new());
        // The set is of the window's list, not of one frame's middle: the
        // Content kept in front while a text changes, then sent again.
        let kept = warned(&mut window, &mut apps, &mut blobs, vec![content(113), text("10")]);
        assert_eq!(kept, Vec::<String>::new(), "the Content kept in front: nothing new left out");
        let back = warned(&mut window, &mut apps, &mut blobs, vec![content(114), text("10")]);
        assert_eq!(back, Vec::<String>::new(), "the same Content sent again: the window's set has not changed");

        // Hints of a kind the client does not move, every frame.
        let mut still = Window::new(&mut apps, 3, HintKinds::NONE);
        assert!(matches!(still.hello(&mut apps, &mut blobs), Heard::Say(_)));
        let hints = || Some(wire::encode(&vec![scroll((0, 1))]).unwrap());
        for n in 0..6 {
            let (heard, lines) = logged(|| still.hinted(&mut apps, &mut blobs, vec![text(&n.to_string())], hints()));
            still.took(heard);
            assert_eq!(warns(&lines).len(), usize::from(n == 0), "frame {n}: hints left out warned of once: {lines:#?}");
        }
    }

    /// T63i: a `Wallpaper` whose rect is not a number (NaN, infinite) or
    /// has a side past [`MAX_SIDE`] is left out of the scene with a warning
    /// naming it, as the other prims not to draw: the client would bake its
    /// miniature at that size. The rest of the frame goes, a backdrop of a
    /// sane size too.
    #[test]
    fn a_wallpaper_of_a_bad_size_dropped_with_warn() {
        let (mut apps, mut blobs) = (Apps::default(), Blobs::default());
        let mut window = Window::welcomed(&mut apps, &mut blobs, 11);
        let wide = wallpaper_at("wide", Rect { x: 0.0, y: 0.0, w: 20000.0, h: 10.0 });
        let nan = wallpaper_at("nan", Rect { x: 0.0, y: 0.0, w: f32::NAN, h: 10.0 });
        let far = wallpaper_at("far", Rect { x: f32::INFINITY, y: 0.0, w: 10.0, h: 10.0 });
        let at_bound = wallpaper_at("edge", Rect { x: 0.0, y: 0.0, w: MAX_SIDE as f32, h: 10.0 });
        let list = vec![wide, text("Процессор"), nan, wallpaper(), far, at_bound.clone()];
        let (heard, lines) = logged(|| window.frame(&mut apps, &mut blobs, list));
        let shown = window.shown(heard);
        assert_eq!(shown, [text("Процессор"), wallpaper(), at_bound], "only the backdrops of a sane size reach the client");
        let warned = warns(&lines).join("\n");
        assert!(warned.contains("Wallpaper"), "a warning names the Wallpaper: {lines:#?}");
        assert!(warned.contains("11"), "and the window: {warned}");
        assert!(apps.is_scene(window.id), "the backdrop is left out, not the scene");
    }

    // ---- T36d ----
    //
    // A program's CBOR counted at every level before it is read: the top
    // level alone lets one element hold millions. What a call takes of
    // memory is seen by the test binary's allocator, per thread (the tests
    // run in parallel).

    use std::{
        alloc::{GlobalAlloc, Layout, System},
        cell::Cell,
    };

    /// `System`, and the bytes each thread holds counted (its most since
    /// [`peak`] began), so that a test sees what one call takes.
    struct Counted;

    thread_local! {
        static HELD: Cell<isize> = const { Cell::new(0) };
        static MOST: Cell<isize> = const { Cell::new(0) };
    }

    fn count(by: isize) {
        // try_with: a thread's last frees come after its locals are gone.
        let _ = HELD.try_with(|held| {
            let now = held.get() + by;
            held.set(now);
            let _ = MOST.try_with(|most| most.set(most.get().max(now)));
        });
    }

    // SAFETY: every call goes to `System` as it came; only the counts are ours.
    unsafe impl GlobalAlloc for Counted {
        unsafe fn alloc(&self, layout: Layout) -> *mut u8 {
            let at = System.alloc(layout);
            if !at.is_null() {
                count(layout.size() as isize);
            }
            at
        }

        unsafe fn alloc_zeroed(&self, layout: Layout) -> *mut u8 {
            let at = System.alloc_zeroed(layout);
            if !at.is_null() {
                count(layout.size() as isize);
            }
            at
        }

        unsafe fn realloc(&self, at: *mut u8, layout: Layout, size: usize) -> *mut u8 {
            let to = System.realloc(at, layout, size);
            if !to.is_null() {
                count(size as isize - layout.size() as isize);
            }
            to
        }

        unsafe fn dealloc(&self, at: *mut u8, layout: Layout) {
            System.dealloc(at, layout);
            count(-(layout.size() as isize));
        }
    }

    #[global_allocator]
    static COUNTED: Counted = Counted;

    /// What `run` returns, and the most memory it held on this thread at
    /// once, over what the thread held before it.
    fn peak<T>(run: impl FnOnce() -> T) -> (T, usize) {
        let before = HELD.with(Cell::get);
        MOST.with(|most| most.set(before));
        let out = run();
        let most = MOST.with(Cell::get);
        (out, (most - before).max(0) as usize)
    }

    /// CBOR of a list of one element, an array of `n` nulls:
    /// `81 9A <n> F6 F6 …`.
    fn nulls_in_one(n: u32) -> Vec<u8> {
        let mut bytes = vec![0x81, 0x9a];
        bytes.extend(n.to_be_bytes());
        bytes.resize(bytes.len() + n as usize, 0xf6);
        bytes
    }

    /// CBOR of `depth` arrays, each the one element of the one around it,
    /// a null inside: `81 81 … F6`.
    fn nested(depth: usize) -> Vec<u8> {
        let mut bytes = vec![0x81; depth];
        bytes.push(0xf6);
        bytes
    }

    const KIB: usize = 1 << 10;
    const MIB: usize = 1 << 20;

    /// Guard: the count sees what a call holds (else the tests below would
    /// pass on a count that never moves).
    #[test]
    fn the_count_sees_what_a_call_takes() {
        let (held, took) = peak(|| vec![7_u8; 8 * MIB]);
        assert!(took >= 8 * MIB, "a vec of 8 MiB: {took} bytes");
        drop(held);
        let ((), took) = peak(|| {
            let held = vec![7_u8; 8 * MIB];
            drop(held);
        });
        assert!(took >= 8 * MIB, "held and let go inside: the most is still 8 MiB, got {took}");
        let ((), took) = peak(|| ());
        assert!(took < KIB, "nothing: {took} bytes");
    }

    /// The acceptance: hints of one element that holds 16 million nulls,
    /// 16 MiB of CBOR (within what one message carries). The top level
    /// counts one; read, they would be an array of 16 million values
    /// (~0.75 GiB at its most) before the element turns out a hint of no
    /// kind it knows. Counted at every level before they are read: `Gone`
    /// with a warning, next to nothing of memory taken for it, and the
    /// daemon goes on with other windows.
    #[test]
    fn nested_nulls_in_hints_gone_unread() {
        let (mut apps, mut blobs) = (Apps::default(), Blobs::default());
        let mut window = Window::welcomed(&mut apps, &mut blobs, 1);
        let hints = nulls_in_one(16_000_000);
        assert!(hints.len() <= wire::MAX_FRAME, "{} bytes: within what one message carries", hints.len());

        let ((heard, lines), took) = peak(|| logged(|| window.hinted(&mut apps, &mut blobs, vec![text("a")], Some(hints))));
        assert_eq!(heard, Heard::Gone, "16 million nulls in one hint: counted at every level, past the bound");
        assert!(!warns(&lines).is_empty(), "a warning says why: {lines:#?}");
        assert!(!apps.is_scene(window.id));
        assert!(took < MIB, "refused before it is read: {took} bytes taken, at most {MIB}");

        let mut other = Window::welcomed(&mut apps, &mut blobs, 2);
        assert_eq!(other.show(&mut apps, &mut blobs, vec![text("b")]), vec![text("b")], "another window's frames go on");
    }

    /// Guard: hints nested a million deep are `Gone` too, without a stack
    /// that grows with them.
    #[test]
    fn deep_hints_gone() {
        let (mut apps, mut blobs) = (Apps::default(), Blobs::default());
        let mut window = Window::welcomed(&mut apps, &mut blobs, 1);
        let hints = nested(MIB);
        let (heard, took) = peak(|| logged(|| window.hinted(&mut apps, &mut blobs, vec![text("a")], Some(hints))).0);
        assert_eq!(heard, Heard::Gone, "a million arrays deep");
        assert!(!apps.is_scene(window.id));
        assert!(took < MIB, "{took} bytes taken, at most {MIB}");
    }

    /// Guard, the other side of the bound: ordinary frames go. A whole
    /// list of real hints (each one a map of a dozen items and more) and a
    /// frame of a whole list of pieces: the count of every level must
    /// leave room for these.
    #[test]
    fn ordinary_frames_with_their_hints_go() {
        let (mut apps, mut blobs) = (Apps::default(), Blobs::default());
        let mut window = Window::welcomed(&mut apps, &mut blobs, 1);
        let hints: Vec<Hint> = (0..MAX_PIECES as u32).map(|n| scroll((n, n + 1))).collect();
        let list: Vec<Piece> = (0..MAX_PIECES).map(|n| text(&n.to_string())).collect();
        let heard = window.hinted(&mut apps, &mut blobs, list, Some(wire::encode(&hints).unwrap()));
        let checked = window.took(heard);
        let passed: Vec<Hint> = wire::decode(checked.hints.as_deref().expect("the hints go")).unwrap();
        assert_eq!(passed.len(), MAX_PIECES, "{MAX_PIECES} scroll hints");
        assert_eq!(window.client.len(), MAX_PIECES, "{MAX_PIECES} texts");

        let few = wire::encode(&vec![scroll((0, 1)), turn((0, 1))]).unwrap();
        let heard = window.hinted(&mut apps, &mut blobs, vec![text("a"), opacity(0.5)], Some(few));
        let checked = window.took(heard);
        let passed: Vec<Hint> = wire::decode(checked.hints.as_deref().expect("the hints go")).unwrap();
        assert_eq!(passed.len(), 2);
        assert!(apps.is_scene(window.id));
    }

    /// Every item at every level, the outermost one included; a map's key
    /// and value two; numbers of every width and floats one each.
    #[test]
    fn elements_count_every_level() {
        let cases: [(&[u8], u64); 6] = [
            (&[0x80], 1),                                     // []
            (&[0xf6], 1),                                     // null
            (&[0x82, 0xf6, 0xf6], 3),                         // [null, null]
            (&[0x81, 0x83, 0xf6, 0xf6, 0xf6], 5),             // [[null, null, null]]
            (&[0xa2, 0x01, 0x81, 0xf6, 0x61, b'a', 0x02], 6), // {1: [null], "a": 2}
            (&[0x81, 0x80], 2),                               // [[]]
        ];
        for (bytes, n) in cases {
            assert_eq!(elements(bytes), Some(n), "{bytes:02x?}");
        }
        // [1.5 as f16, f32, f64, u8, u16, u32, u64, -1, true, false]
        let mut widths = vec![0x8a, 0xf9, 0x3e, 0x00, 0xfa, 0x3f, 0xc0, 0x00, 0x00, 0xfb];
        widths.extend([0x3f, 0xf8, 0, 0, 0, 0, 0, 0]);
        widths.extend([0x18, 0xff, 0x19, 0xff, 0xff, 0x1a, 0xff, 0xff, 0xff, 0xff, 0x1b]);
        widths.extend([0xff; 8]);
        widths.extend([0x20, 0xf5, 0xf4]);
        assert_eq!(elements(&widths), Some(11), "numbers of every width: {widths:02x?}");
    }

    /// A string's bytes are skipped by its length, not read as heads (else
    /// a byte string holding `9A FF FF FF FF` would count 4 billion).
    #[test]
    fn elements_skip_what_strings_hold() {
        // [h'9AFFFFFFFF', "\x9b", null]
        let bytes = [0x83, 0x45, 0x9a, 0xff, 0xff, 0xff, 0xff, 0x62, 0xc2, 0x9b, 0xf6];
        assert_eq!(elements(&bytes), Some(4), "{bytes:02x?}");
        // [a text of 300 bytes, bytes of 70 000 that look like heads]: their lengths in 2 and 4 bytes.
        let mut long = vec![0x82, 0x79, 0x01, 0x2c];
        long.resize(long.len() + 300, b'x');
        long.extend([0x5a, 0x00, 0x01, 0x11, 0x70]);
        long.resize(long.len() + 70_000, 0x9b);
        assert_eq!(elements(&long), Some(3), "a text of 300 bytes and bytes of 70 000");
    }

    /// The same count serves a whole program's message before it is read
    /// (T44: `Delta.middle` arrives read): a `ToDaemon::Frame`, a map at
    /// the top with its pieces deep inside, counts each piece's items
    /// whole: one more piece is exactly the items of that piece more.
    #[test]
    fn elements_of_a_whole_message() {
        let frame = |middle: Vec<Lenient<Piece>>| {
            let hints = Some(wire::encode(&vec![scroll((0, 1)), turn((1, 2))]).unwrap());
            wire::encode(&ToDaemon::Frame { seq: 7, epoch: 3, body: Delta { front: 1, back: 2, middle }, hints, size: None, scale: None, motion: None }).unwrap()
        };
        let pieces = vec![Lenient::Known(text("a")), Lenient::Known(bitmap(5, 2, 1)), Lenient::Unknown];
        let one = elements(&frame(pieces.clone())).expect("a frame counts");
        assert!(one > pieces.len() as u64 + 4, "{one} items: the pieces' own items counted");
        let more = Lenient::Known(opacity(0.5));
        let piece = elements(&wire::encode(&more).unwrap()).expect("a piece counts");
        let two = elements(&frame([pieces, vec![more]].concat())).expect("a frame counts");
        assert_eq!(two, one + piece, "one more piece: its {piece} items more");

        let hints = wire::encode(&vec![scroll((0, 1)); 3]).unwrap();
        let each = elements(&wire::encode(&scroll((0, 1))).unwrap()).expect("a hint counts");
        assert!(each > 8, "a scroll hint is a map of its fields: {each} items");
        assert_eq!(elements(&hints), Some(1 + 3 * each), "a list of three");
    }

    /// What cannot be counted from its heads is `None`, never a panic or a
    /// guess: an indefinite length, a tag, a head or a string cut short, a
    /// length of 2⁶⁴−1 (the sum must not wrap), a head of no meaning.
    #[test]
    fn elements_refuse_what_they_cannot_count() {
        let max = [0xff; 8];
        let cases: Vec<(&str, Vec<u8>)> = vec![
            ("nothing", vec![]),
            ("an indefinite array", vec![0x9f, 0xf6, 0xff]),
            ("an indefinite array inside", vec![0x81, 0x9f, 0xff]),
            ("an indefinite map", vec![0xbf, 0xff]),
            ("an indefinite text", vec![0x7f, 0x61, b'a', 0xff]),
            ("a tag", vec![0x81, 0xc1, 0x00]),
            ("fewer items than stated", vec![0x83, 0xf6, 0xf6]),
            ("a head cut short", vec![0x81, 0x1a, 0x00, 0x00]),
            ("a string cut short", vec![0x81, 0x45, 0x01, 0x02]),
            ("a string of 2⁶⁴−1 bytes", [&[0x81, 0x5b][..], &max].concat()),
            ("an array of 2⁶⁴−1", [&[0x9b][..], &max].concat()),
            ("a map of 2⁶⁴−1 pairs", [&[0xbb][..], &max].concat()),
            ("a map of 2⁶³ pairs, two items each", [&[0xbb, 0x80][..], &[0; 7]].concat()),
            ("a reserved head", vec![0x81, 0x1c]),
        ];
        for (what, bytes) in cases {
            assert_eq!(elements(&bytes), None, "{what}: {bytes:02x?}");
        }
    }

    /// The count takes no memory of its own, however many the items and
    /// however deep: 16 million nulls in one array, four million arrays
    /// one inside the other.
    #[test]
    fn elements_take_no_memory() {
        let flat = nulls_in_one(16_000_000);
        let (n, took) = peak(|| elements(&flat));
        assert_eq!(n, Some(16_000_002), "the list, the array, its nulls");
        assert!(took < 64 * KIB, "16 million nulls: {took} bytes taken");

        let depth = 4 * MIB;
        let deep = nested(depth);
        let (n, took) = peak(|| elements(&deep));
        assert!(matches!(n, None | Some(4_194_305)), "{depth} arrays deep and a null, or refused: {n:?}");
        assert!(took < 64 * KIB, "{depth} arrays deep: {took} bytes taken");
    }
}
