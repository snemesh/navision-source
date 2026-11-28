// SPDX-License-Identifier: FSL-1.1-ALv2
// Copyright (c) 2026 Sergey Nemesh <snemesh@gmail.com>
//! T44:
//! a program's scene window on its way to the client. The program talks
//! on its socket as `nova-app` does (`Hello`, frames as the `diff` of its
//! whole lists), the compositor says `SceneCommit`s and pixel commits, the
//! client `Presented` and `Resend`; what reaches the client is applied by
//! [`Mac`] as `nova-remote-client` (`apps/scene.rs`) applies it, so the
//! tests hold the daemon to what the client can draw, not to its own code.
//!
//! The clock is the tests' own (`Instant`s passed in): nothing waits.

use super::*;
use crate::{
    apps::{self, Apps, Heard, MAX_ELEMENTS},
    blobs::tests::logged,
    client::Client,
    hub::Event,
    sound,
};
use nova_remote_protocol::surface::Hint;
use nova_remote_feed::app::{Pixels, ToDaemon, VERSION};
use nova_remote_link::{cert::Identity, quinn, server, Channel, Client as Far, Incoming};
use nova_remote_protocol::{
    blob::BlobId,
    hello::{Takes, Welcome},
    scene::{diff, BitmapRef, Delta, Lenient, Piece},
    surface::{AppBody, AppFrame, SurfaceUpdate, ToServer, BATCH_BYTES},
    wire, Answer, Auth, Hello, Peer as Who,
};
use serde::{Deserialize, Serialize};
use std::{collections::HashMap, time::Duration};
use tokio::sync::mpsc;
use tracing::Level;

/// A window whose id stands out in the log.
const W: SurfaceId = SurfaceId(4401);
/// The program's own generation: never the client's.
const PROGRAM_EPOCH: u64 = 77;
const KIB: usize = 1 << 10;

fn ms(n: u64) -> Duration {
    Duration::from_millis(n)
}

// ---- prims and hints as the wire has them ----

#[derive(Clone, Copy, Serialize)]
struct RectW {
    x: f32,
    y: f32,
    w: f32,
    h: f32,
}

const RECT: RectW = RectW { x: 4.0, y: 4.0, w: 32.0, h: 16.0 };

#[derive(Serialize)]
struct Rgba {
    r: f32,
    g: f32,
    b: f32,
    a: f32,
}

#[derive(Serialize)]
struct Style {
    size: f32,
    weight: u16,
    color: Rgba,
    mono: bool,
    tracking: f32,
    italic: bool,
}

fn style() -> Style {
    Style { size: 13.0, weight: 400, color: Rgba { r: 0.1, g: 0.2, b: 0.3, a: 1.0 }, mono: false, tracking: 0.0, italic: false }
}

#[derive(Serialize)]
enum PrimW {
    Text { pos: (f32, f32), text: String, style: Style },
}

#[derive(Serialize)]
enum PieceW {
    Prim(PrimW),
    Bitmap { rect: RectW, bitmap: BitmapRef, src: Option<RectW> },
}

fn piece(wire_piece: PieceW, kind: &str) -> Piece {
    let bytes = wire::encode(&wire_piece).unwrap();
    match wire::decode::<Lenient<Piece>>(&bytes).unwrap() {
        Lenient::Known(read) if format!("{read:?}").contains(kind) => read,
        other => panic!("the test's {kind} does not read as one: {other:?}"),
    }
}

fn text(s: &str) -> Piece {
    piece(PieceW::Prim(PrimW::Text { pos: (8.0, 20.0), text: s.into(), style: style() }), "Text {")
}

/// How the program names its bitmap `id` in a frame (nova-app `blob_of`).
fn local(id: u64) -> BlobId {
    let mut bytes = [0; 32];
    bytes[..8].copy_from_slice(&id.to_le_bytes());
    BlobId(bytes)
}

fn bitmap(id: u64, w: u32, h: u32) -> Piece {
    piece(PieceW::Bitmap { rect: RECT, bitmap: BitmapRef { width: w, height: h, blob: local(id) }, src: None }, "Bitmap {")
}

/// A sealed bitmap memfd as nova-app makes it, every byte `fill`.
fn sealed(w: u32, h: u32, fill: u8) -> OwnedFd {
    let mut memfd = Pixels::create(w, h).expect("a new bitmap memfd");
    memfd.pixels_mut().fill(fill);
    memfd.seal().expect("unmapped and sealed")
}

#[derive(Serialize)]
enum AxisW {
    Vertical,
}

/// `Turn.leaving` is what the old Settings page showed, as a frame's
/// body carries it (`Vec<Lenient<Piece>>`, the architecture's form): a
/// prim, or a picture by the program's own number (T39's pages have
/// pictures: the wallpapers' miniatures).
#[derive(Serialize)]
enum HintW {
    Scroll { key: String, axis: AxisW, range: (u32, u32), view: RectW, laid: f32, max: f32, serial: u32, stiff: bool },
    Turn { event: u32, ago_ms: u32, page: (u32, u32), area: RectW, side: f32, leaving: Vec<PieceW> },
}

fn scroll(key: &str, range: (u32, u32)) -> HintW {
    HintW::Scroll { key: key.into(), axis: AxisW::Vertical, range, view: RECT, laid: 0.0, max: 400.0, serial: 0, stiff: false }
}

/// The CBOR of `hints` as a program puts it in its frame.
fn hints(list: &[HintW]) -> Vec<u8> {
    let bytes = wire::encode(&list).unwrap();
    let read: Vec<Lenient<Hint>> = wire::decode(&bytes).unwrap();
    assert!(read.iter().all(|h| matches!(h, Lenient::Known(_))), "the test's hints read as hints: {read:?}");
    bytes
}

fn read_hints(bytes: &[u8]) -> Vec<Lenient<Hint>> {
    wire::decode(bytes).unwrap()
}

// ---- the program, the daemon, the client ----

/// A window's program: its last whole list and its count of frames.
struct Program {
    seq: u32,
    list: Vec<Piece>,
    /// What its frames say of the window (T44c): its size in points and
    /// its scale; `None`, as a program before T44c.
    size: Option<(f32, f32)>,
    scale: Option<f64>,
    /// Settings' motion switch its frames say (T38c); `None`, as a program
    /// before T38c.
    motion: Option<bool>,
}

impl Program {
    fn new() -> Self {
        Self { seq: 0, list: Vec::new(), size: None, scale: None, motion: None }
    }

    fn hello() -> Vec<u8> {
        wire::encode(&ToDaemon::Hello { app: "nova-files-app".into(), build: "t44".into(), version: VERSION }).unwrap()
    }

    /// Its next frame, `list` whole: the program sends the `diff` from its
    /// last list. Its number and the message.
    fn frame(&mut self, list: Vec<Piece>, hints: Option<Vec<u8>>) -> (u32, Vec<u8>) {
        self.seq += 1;
        let body = diff(&self.list, &list);
        self.list = list;
        let (size, scale, motion) = (self.size, self.scale, self.motion);
        (self.seq, wire::encode(&ToDaemon::Frame { seq: self.seq, epoch: PROGRAM_EPOCH, body, hints, size, scale, motion }).unwrap())
    }

    fn known(&self) -> Vec<Lenient<Piece>> {
        self.list.iter().cloned().map(Lenient::Known).collect()
    }
}

/// Window `id` named a scene and its program's `Hello` taken.
fn welcomed(scenes: &mut Scenes, blobs: &mut Blobs, id: SurfaceId, now: Instant) -> Program {
    let mut dos = scenes.open(id, now);
    dos.extend(scenes.heard(id, &Program::hello(), None, blobs, now));
    assert!(told(&dos).iter().any(|(to, msg)| *to == id && matches!(msg, ToApp::Welcome { .. })), "Hello of this release: Welcome, got {}", brief(&dos));
    Program::new()
}

/// The scene frames (parts) the client gets, with the priority each is written at.
fn sent(dos: &[Do]) -> Vec<(AppFrame, i32)> {
    dos.iter()
        .filter_map(|d| match d {
            Do::Client { msg: surface::ToClient::Scene(frame), priority, .. } => Some((frame.clone(), *priority)),
            _ => None,
        })
        .collect()
}

fn allows(dos: &[Do]) -> Vec<(SurfaceId, u64)> {
    dos.iter()
        .filter_map(|d| match d {
            Do::Compositor(ToCompositor::Allow { id, up_to }) => Some((*id, *up_to)),
            _ => None,
        })
        .collect()
}

fn told(dos: &[Do]) -> Vec<(SurfaceId, ToApp)> {
    dos.iter()
        .filter_map(|d| match d {
            Do::App(id, msg) => Some((*id, msg.clone())),
            _ => None,
        })
        .collect()
}

/// What `dos` says, without the frames' bytes.
fn brief(dos: &[Do]) -> String {
    let one = |d: &Do| match d {
        Do::Client { id, msg: surface::ToClient::Scene(f), priority } => {
            let body = if matches!(f.body, AppBody::Whole(_)) { "Whole" } else { "Delta" };
            format!("Scene {{ {id:?}, serial {}, epoch {}, {body}, done {} }} at {priority}", f.serial, f.epoch, f.done)
        }
        Do::Client { id, priority, .. } => format!("another message of {id:?} at {priority}"),
        Do::Compositor(msg) => format!("{msg:?}"),
        Do::App(id, msg) => format!("{msg:?} to {id:?}'s program"),
    };
    format!("[{}]", dos.iter().map(one).collect::<Vec<_>>().join(", "))
}

fn is_whole(frame: &AppFrame) -> bool {
    matches!(frame.body, AppBody::Whole(_))
}

/// The client's copy of one window, applied as `nova-remote-client`
/// (`apps/scene.rs`) applies frames: parts joined until `done`, a whole
/// frame replaces the list and starts a newer generation, a delta applies
/// to the list of its own generation.
#[derive(Default)]
struct Mac {
    list: Vec<Lenient<Piece>>,
    epoch: u64,
    serial: u64,
    hints: Option<Vec<Lenient<Hint>>>,
    held: Option<AppFrame>,
}

impl Mac {
    /// One part; whether a frame is done with it.
    fn take(&mut self, part: AppFrame) -> bool {
        assert!(part.epoch >= self.epoch, "frame {}: of generation {} after {}: the client drops it", part.serial, part.epoch, self.epoch);
        let frame = match self.held.take() {
            Some(mut held) => {
                assert!(held.serial == part.serial && held.epoch == part.epoch, "frame {} began before frame {} was done", part.serial, held.serial);
                if let (AppBody::Whole(list), AppBody::Whole(more)) = (&mut held.body, &part.body) {
                    list.extend(more.iter().cloned());
                } else if let (AppBody::Delta(delta), AppBody::Delta(more)) = (&mut held.body, &part.body) {
                    assert_eq!((delta.front, delta.back), (more.front, more.back), "the parts of a delta keep its front and back");
                    delta.middle.extend(more.middle.iter().cloned());
                } else {
                    panic!("the parts of frame {} are of one kind", part.serial);
                }
                if part.hints.is_some() {
                    held.hints = part.hints;
                }
                held.done = part.done;
                held
            }
            None => part,
        };
        if !frame.done {
            self.held = Some(frame);
            return false;
        }
        if let AppBody::Whole(list) = frame.body {
            assert!(frame.epoch > self.epoch, "whole frame {} starts a newer generation than {}: got {}", frame.serial, self.epoch, frame.epoch);
            self.list = list;
        } else if let AppBody::Delta(delta) = frame.body {
            assert_eq!(frame.epoch, self.epoch, "delta {} is of the generation of the list it changes", frame.serial);
            delta.apply(&mut self.list).unwrap_or_else(|e| panic!("frame {}: {e}: the client would ask Resend", frame.serial));
        } else {
            panic!("frame {}: a body the client reads", frame.serial);
        }
        self.epoch = frame.epoch;
        self.serial = frame.serial;
        if frame.hints.is_some() {
            self.hints = frame.hints;
        }
        true
    }

    fn take_all(&mut self, frames: &[(AppFrame, i32)]) {
        for (frame, _) in frames {
            self.take(frame.clone());
        }
    }
}

fn scenes() -> (Scenes, Blobs) {
    (Scenes::new(60_000, HintKinds::ALL), Blobs::default())
}

// ---- (1) the program's frame and the compositor's commit meet by seq ----

#[test]
fn scene_commit_joins_frame_by_seq() {
    let t = Instant::now();
    let (mut scenes, mut blobs) = scenes();
    let mut app = welcomed(&mut scenes, &mut blobs, W, t);
    let mut mac = Mac::default();

    // The frame first, its commit after.
    let (seq, bytes) = app.frame(vec![text("Документы"), text("Загрузки")], None);
    let dos = scenes.heard(W, &bytes, None, &mut blobs, t);
    assert!(sent(&dos).is_empty(), "frame {seq} before its SceneCommit: nothing to the client yet: {}", brief(&dos));
    let dos = scenes.commit(W, 41, seq, t);
    let frames = sent(&dos);
    assert_eq!(frames.len(), 1, "one small frame, one message: {}", brief(&dos));
    let first = frames[0].0.clone();
    assert_eq!((first.id, first.serial, first.done), (W, 41, true), "the compositor's serial 41, not the program's seq {seq}");
    assert!(first.epoch >= 1 && first.epoch != PROGRAM_EPOCH, "the daemon's own generation for the client, not the program's {PROGRAM_EPOCH}: {}", first.epoch);
    assert!(first.hints.is_none(), "the program sent no hints");
    mac.take(first.clone());
    assert_eq!(mac.list, app.known());

    // The commit first, its frame after.
    let next = app.seq + 1;
    let dos = scenes.commit(W, 42, next, t);
    assert!(sent(&dos).is_empty(), "SceneCommit of frame {next} before the frame: nothing yet: {}", brief(&dos));
    let (seq, bytes) = app.frame(vec![text("Документы"), text("Музыка")], None);
    assert_eq!(seq, next);
    let dos = scenes.heard(W, &bytes, None, &mut blobs, t);
    let frames = sent(&dos);
    assert_eq!(frames.len(), 1, "{}", brief(&dos));
    let second = &frames[0].0;
    assert_eq!(second.serial, 42, "the frame goes with the serial its commit brought");
    assert!(!is_whole(second), "the second frame of the scene: a delta");
    assert_eq!(second.epoch, first.epoch, "a delta stays in its generation");
    mac.take(second.clone());
    assert_eq!(mac.list, app.known());

    // Two frames, then their commits: each joins its own.
    let (a, bytes_a) = app.frame(vec![text("Документы"), text("Музыка"), text("Видео")], None);
    let after_a = app.known();
    let (b, bytes_b) = app.frame(vec![text("Фото"), text("Музыка"), text("Видео")], None);
    assert!(sent(&scenes.heard(W, &bytes_a, None, &mut blobs, t)).is_empty());
    assert!(sent(&scenes.heard(W, &bytes_b, None, &mut blobs, t)).is_empty());
    let dos = scenes.commit(W, 43, a, t);
    let frames = sent(&dos);
    assert!(frames.len() == 1 && frames[0].0.serial == 43, "frame {a} with commit 43: {}", brief(&dos));
    mac.take_all(&frames);
    assert_eq!(mac.list, after_a, "commit 43 shows frame {a}, not frame {b}");
    let dos = scenes.commit(W, 44, b, t);
    let frames = sent(&dos);
    assert!(frames.len() == 1 && frames[0].0.serial == 44, "frame {b} with commit 44: {}", brief(&dos));
    mac.take_all(&frames);
    assert_eq!(mac.list, app.known());
}

// ---- (2) the barrier between pixels and scene ----

/// A scene frame whose number is below the commit the window went back to
/// pixels at is dropped, though its commit came before the switch and its
/// frame after; the next scene frame is whole and has the dropped frame's
/// change in it: the program's chain of deltas holds.
#[test]
fn late_scene_after_pixels_dropped() {
    let t = Instant::now();
    let (mut scenes, mut blobs) = scenes();
    let mut app = welcomed(&mut scenes, &mut blobs, W, t);
    let mut mac = Mac::default();
    for (serial, list) in [(5, vec![text("a"), text("b")]), (6, vec![text("a"), text("c")])] {
        let (seq, bytes) = app.frame(list, None);
        scenes.heard(W, &bytes, None, &mut blobs, t);
        mac.take_all(&sent(&scenes.commit(W, serial, seq, t)));
    }
    let late = app.seq + 1;
    assert!(sent(&scenes.commit(W, 7, late, t)).is_empty(), "commit 7 waits for its frame");
    let dos = scenes.pixels(W, 8, t);
    assert!(sent(&dos).is_empty(), "{}", brief(&dos));
    let (seq, bytes) = app.frame(vec![text("a"), text("c"), text("d")], None);
    assert_eq!(seq, late);
    let dos = scenes.heard(W, &bytes, None, &mut blobs, t);
    assert!(sent(&dos).is_empty(), "frame {seq} is commit 7, below the pixels of commit 8: dropped, got {}", brief(&dos));

    let (seq, bytes) = app.frame(vec![text("a"), text("c"), text("d"), text("e")], None);
    scenes.heard(W, &bytes, None, &mut blobs, t);
    let dos = scenes.commit(W, 9, seq, t);
    let frames = sent(&dos);
    assert!(!frames.is_empty() && frames.iter().all(|(f, _)| f.serial == 9), "{}", brief(&dos));
    assert!(is_whole(&frames[0].0), "the first scene frame after pixels is whole: {}", brief(&dos));
    mac.take_all(&frames);
    assert_eq!(mac.list, app.known(), "the dropped frame's change is in the whole one");
}

// ---- (3) the first frame of the scene mode is whole ----

#[test]
fn first_frame_of_mode_whole() {
    let t = Instant::now();
    let (mut scenes, mut blobs) = scenes();
    let mut app = welcomed(&mut scenes, &mut blobs, W, t);
    let mut mac = Mac::default();

    let (seq, bytes) = app.frame(vec![text("a"), text("b")], None);
    scenes.heard(W, &bytes, None, &mut blobs, t);
    let frames = sent(&scenes.commit(W, 5, seq, t));
    assert!(frames.len() == 1 && is_whole(&frames[0].0), "the program sent a delta from nothing; the client gets a whole frame");
    let e1 = frames[0].0.epoch;
    mac.take_all(&frames);
    let (seq, bytes) = app.frame(vec![text("a"), text("c")], None);
    scenes.heard(W, &bytes, None, &mut blobs, t);
    let frames = sent(&scenes.commit(W, 6, seq, t));
    assert!(frames.len() == 1 && !is_whole(&frames[0].0), "the next one: a delta");
    mac.take_all(&frames);

    // Pixels at commit 7 (the program's raster while its scene goes on),
    // then the scene again at 8, on the same socket.
    scenes.pixels(W, 7, t);
    let (seq, bytes) = app.frame(vec![text("a"), text("c"), text("d")], None);
    scenes.heard(W, &bytes, None, &mut blobs, t);
    let dos = scenes.commit(W, 8, seq, t);
    let frames = sent(&dos);
    assert!(!frames.is_empty() && is_whole(&frames[0].0), "the first scene frame after pixels: whole, got {}", brief(&dos));
    let e2 = frames[0].0.epoch;
    assert!(e2 > e1, "a whole frame starts a newer generation: {e2} after {e1}");
    mac.take_all(&frames);
    assert_eq!(mac.list, app.known());

    // Named a scene again (a new socket): a new program, from nothing.
    let mut again = welcomed(&mut scenes, &mut blobs, W, t);
    let (seq, bytes) = again.frame(vec![text("x")], None);
    scenes.heard(W, &bytes, None, &mut blobs, t);
    let dos = scenes.commit(W, 9, seq, t);
    let frames = sent(&dos);
    assert!(!frames.is_empty() && is_whole(&frames[0].0), "the first frame of a new scene: whole, got {}", brief(&dos));
    let e3 = frames[0].0.epoch;
    assert!(e3 > e2, "the client keeps the window: its generation only grows, {e3} after {e2}");
    mac.take_all(&frames);
    assert_eq!(mac.list, again.known(), "nothing of the last scene's list");
}

// ---- (3) priorities: 18 for a scene window, 10 for a big whole frame ----

#[test]
fn scene_stream_priority() {
    assert!(
        Channel::Audio.priority() < 18 && 18 < Channel::Model.priority(),
        "a scene window goes over sound ({}), under the model ({})",
        Channel::Audio.priority(),
        Channel::Model.priority()
    );
    let t = Instant::now();
    let (mut scenes, mut blobs) = scenes();
    let mut app = welcomed(&mut scenes, &mut blobs, W, t);
    let mut all = Vec::new();
    for (serial, list) in [(5, vec![text("a")]), (6, vec![text("b")]), (7, vec![text("b"), text("c")])] {
        let (seq, bytes) = app.frame(list, None);
        scenes.heard(W, &bytes, None, &mut blobs, t);
        all.extend(sent(&scenes.commit(W, serial, seq, t)));
    }
    scenes.pixels(W, 8, t);
    let (seq, bytes) = app.frame(vec![text("d")], None);
    scenes.heard(W, &bytes, None, &mut blobs, t);
    let back = sent(&scenes.commit(W, 9, seq, t));
    assert!(!back.is_empty() && is_whole(&back[0].0), "the scene again: a small whole frame");
    all.extend(back);
    assert_eq!(all.len(), 4);
    for (frame, priority) in &all {
        assert_eq!(*priority, 18, "frame {} (small, {}) on a scene window's stream", frame.serial, if is_whole(frame) { "whole" } else { "a delta" });
    }
}

#[test]
fn whole_frame_written_low() {
    let t = Instant::now();
    let (mut scenes, mut blobs) = scenes();
    let mut app = welcomed(&mut scenes, &mut blobs, W, t);
    let big: Vec<Piece> = (0..10).map(|k| text(&format!("{k} {}", "ж".repeat(2000)))).collect();
    let size = |frame: &AppFrame| wire::encode(&surface::ToClient::Scene(frame.clone())).unwrap().len();

    let (seq, bytes) = app.frame(big.clone(), None);
    scenes.heard(W, &bytes, None, &mut blobs, t);
    let first = sent(&scenes.commit(W, 5, seq, t));
    assert!(is_whole(&first[0].0) && size(&first[0].0) > 32 * KIB, "the test's first frame is whole and over 16 KB");
    for (frame, priority) in &first {
        assert_eq!(*priority, 10, "a whole frame of {} bytes goes at the pixels' priority, set before it is written", size(frame));
    }

    let mut more = big.clone();
    more.push(text("ещё"));
    let (seq, bytes) = app.frame(more, None);
    scenes.heard(W, &bytes, None, &mut blobs, t);
    let delta = sent(&scenes.commit(W, 6, seq, t));
    assert!(delta.len() == 1 && !is_whole(&delta[0].0) && size(&delta[0].0) < 2 * KIB, "a small delta");
    assert_eq!(delta[0].1, 18, "the delta after it: the scene's 18 again");

    let again = sent(&scenes.client(&ToServer::Resend { id: W }, t));
    assert!(!again.is_empty() && is_whole(&again[0].0), "Resend: whole from the daemon's copy");
    assert!(again.iter().all(|(_, p)| *p == 10), "the whole frame of a Resend goes at 10: {:?}", again.iter().map(|(_, p)| p).collect::<Vec<_>>());

    let mut less = big;
    less.truncate(9);
    let (seq, bytes) = app.frame(less, None);
    scenes.heard(W, &bytes, None, &mut blobs, t);
    let after = sent(&scenes.commit(W, 7, seq, t));
    assert!(after.len() == 1 && after[0].1 == 18, "the delta after the Resend: 18");
}

// ---- Resend and a frame the client never got: whole from the daemon's copy ----

#[test]
fn resend_whole_from_the_daemons_copy() {
    let t = Instant::now();
    let (mut scenes, mut blobs) = scenes();
    let mut app = welcomed(&mut scenes, &mut blobs, W, t);
    let mut mac = Mac::default();
    let h = hints(&[scroll("files", (0, 2))]);
    let (seq, bytes) = app.frame(vec![text("a"), text("b")], Some(h.clone()));
    scenes.heard(W, &bytes, None, &mut blobs, t);
    mac.take_all(&sent(&scenes.commit(W, 5, seq, t)));
    let (seq, bytes) = app.frame(vec![text("a"), text("c")], None);
    scenes.heard(W, &bytes, None, &mut blobs, t);
    mac.take_all(&sent(&scenes.commit(W, 6, seq, t)));
    let before = mac.epoch;

    // The client lost its copy: the daemon sends its own, whole.
    let dos = scenes.client(&ToServer::Resend { id: W }, t);
    let frames = sent(&dos);
    assert!(!frames.is_empty(), "Resend of a scene window: a whole frame, got {}", brief(&dos));
    let whole = &frames[0].0;
    assert!(is_whole(whole), "{}", brief(&dos));
    assert_eq!(whole.epoch, before + 1, "the next generation");
    assert_eq!(whole.serial, 6, "the list of commit 6, the last the client was sent");
    let mut fresh = Mac::default();
    fresh.take_all(&frames);
    assert_eq!(fresh.list, app.known(), "the daemon's copy is the program's list");
    assert_eq!(fresh.hints, Some(read_hints(&h)), "with the hints that lie on it");
    mac.take_all(&frames);

    let (seq, bytes) = app.frame(vec![text("a"), text("c"), text("d")], None);
    scenes.heard(W, &bytes, None, &mut blobs, t);
    let frames = sent(&scenes.commit(W, 7, seq, t));
    assert!(frames.len() == 1 && !is_whole(&frames[0].0), "after it, deltas again");
    mac.take_all(&frames);
    assert_eq!(mac.list, app.known());

    let other = scenes.client(&ToServer::Resend { id: SurfaceId(9) }, t);
    assert!(sent(&other).is_empty(), "a Resend of a window that is no scene is not the scenes': {}", brief(&other));
}

/// A frame whose commit never came (its commit was skipped, a later one
/// came) is applied to the daemon's copy; the next frame goes whole, with
/// the hints the program sent last: the chain of deltas does not break.
#[test]
fn a_dropped_frame_does_not_break_the_chain() {
    let t = Instant::now();
    let (mut scenes, mut blobs) = scenes();
    let mut app = welcomed(&mut scenes, &mut blobs, W, t);
    let mut mac = Mac::default();
    let (seq, bytes) = app.frame(vec![text("a"), text("b")], None);
    scenes.heard(W, &bytes, None, &mut blobs, t);
    mac.take_all(&sent(&scenes.commit(W, 10, seq, t)));

    let h2 = hints(&[scroll("files", (1, 3))]);
    let (_, bytes) = app.frame(vec![text("a"), text("b"), text("c")], Some(h2.clone()));
    assert!(sent(&scenes.heard(W, &bytes, None, &mut blobs, t)).is_empty());
    let (seq, bytes) = app.frame(vec![text("a"), text("x"), text("c")], None);
    scenes.heard(W, &bytes, None, &mut blobs, t);
    let dos = scenes.commit(W, 11, seq, t);
    let frames = sent(&dos);
    assert!(!frames.is_empty() && frames.iter().all(|(f, _)| f.serial == 11), "{}", brief(&dos));
    assert!(is_whole(&frames[0].0), "the client never got the frame before: whole, got {}", brief(&dos));
    mac.take_all(&frames);
    assert_eq!(mac.list, app.known());
    assert_eq!(mac.hints, Some(read_hints(&h2)), "the hints of the frame the client never got");

    let (seq, bytes) = app.frame(vec![text("a"), text("x")], None);
    scenes.heard(W, &bytes, None, &mut blobs, t);
    let frames = sent(&scenes.commit(W, 12, seq, t));
    assert!(frames.len() == 1 && !is_whole(&frames[0].0));
    mac.take_all(&frames);
    assert_eq!(mac.list, app.known());
}

// ---- a big frame in parts ----

#[test]
fn big_frame_in_parts() {
    let t = Instant::now();
    let (mut scenes, mut blobs) = scenes();
    let mut app = welcomed(&mut scenes, &mut blobs, W, t);
    let mut mac = Mac::default();
    let h = hints(&[scroll("files", (0, 100))]);
    // 100 texts of 64 KB: 6.4 MB, over BATCH_BYTES.
    let list = |mark: char| (0..100).map(|k| text(&format!("{mark}{k:03}{}", "я".repeat(32_000)))).collect::<Vec<_>>();
    let (seq, bytes) = app.frame(list('a'), Some(h.clone()));
    scenes.heard(W, &bytes, None, &mut blobs, t);
    let dos = scenes.commit(W, 20, seq, t);
    let parts = sent(&dos);
    assert!(parts.len() >= 2, "a frame of 6.4 MB goes in parts of at most {BATCH_BYTES}: {}", brief(&dos));
    let epoch = parts[0].0.epoch;
    for (n, (part, priority)) in parts.iter().enumerate() {
        let size = wire::encode(&surface::ToClient::Scene(part.clone())).unwrap().len();
        assert!(size <= BATCH_BYTES + 64 * KIB, "part {n}: {size} bytes");
        assert_eq!((part.id, part.serial, part.epoch), (W, 20, epoch), "part {n}: one frame's id, serial and generation");
        assert_eq!(part.done, n == parts.len() - 1, "part {n}: done only on the last");
        assert!(is_whole(part), "part {n}: the parts of a whole frame carry its list one after another");
        assert_eq!(*priority, 10, "part {n} of a whole frame: 10");
    }
    let last_hints = parts.iter().rev().find_map(|(p, _)| p.hints.clone());
    assert_eq!(last_hints, Some(read_hints(&h)), "the hints, on the last part that has some");
    for (part, _) in &parts[..parts.len() - 1] {
        mac.take(part.clone());
    }
    assert!(mac.take(parts[parts.len() - 1].0.clone()));
    assert_eq!(mac.list, app.known(), "the parts joined are the list");

    // Every piece changed: a delta of 6.4 MB, in parts of the same front and back.
    let (seq, bytes) = app.frame(list('b'), None);
    scenes.heard(W, &bytes, None, &mut blobs, t);
    let parts = sent(&scenes.commit(W, 21, seq, t));
    assert!(parts.len() >= 2 && parts.iter().all(|(p, _)| !is_whole(p) && p.serial == 21), "a big delta in parts");
    mac.take_all(&parts);
    assert_eq!(mac.list, app.known());
}

mod audit7;
mod limits;
mod stream;
mod t38c;
mod t44c;
mod t44d;
mod t55;
mod t55b;
