// SPDX-License-Identifier: FSL-1.1-ALv2
// Copyright (c) 2026 Sergey Nemesh <snemesh@gmail.com>
//! T62: the life of a video region on the way from a
//! window's memory to the client's copy of it.
//!
//! The way is the daemon's: `Surfaces` takes a window's memory and its
//! commits, the encoded commit comes back as `Event::Encoded`, and every
//! tile of its updates is applied to a `nova_remote_tiles::Canvas` as the
//! Mac applies it (zune-jpeg for `Tile::Jpeg`, strict). The window is
//! opaque and its source pixels have alpha 255, so «бит в бит» is the
//! canvas equal to the window's memory.
//!
//! The contract these tests hold `surfaces.rs` and `video/jpeg.rs` to:
//! - `Surfaces::decodes(&who.decodes)`: the client's `Peer.decodes`; a
//!   `Tile::Jpeg` only with `Codec::Jpeg` there; [`Surfaces::clear`]
//!   forgets it.
//! - `Surfaces::commit_at(.., at)` and `Surfaces::tick_at(now)`: the video
//!   detector's clock comes from the caller (`commit`/`tick` are these at
//!   `Instant::now()`), so 150 ms, 3 s and 30 s cost no waiting here.
//! - `Surfaces::wake()` names when the still region is due even with no
//!   client's pace (the hub calls `tick` then; without it the region is
//!   never drawn again without loss).
//! - A region that stood still [`detect::STILL`] goes without loss as an
//!   `Event::Encoded` after `tick_at`, with no commit of the program.
//! - `Surfaces::jpeg_with(f)`: what encodes the JPEG (`video::jpeg::Encode`).
//!   When it errs or panics: a warn naming the window, that commit's tiles
//!   without loss, no JPEG for the window for [`jpeg::DETECTOR_OFF`].
//! - `heard_client(Resend{id})` of a window with a region: the region
//!   closes (debug, with the reason), the window goes whole without loss
//!   and no JPEG for it for [`jpeg::DETECTOR_OFF`] — no loop «a bad JPEG →
//!   Resend → JPEG again».
//! - Debug when a region opens and closes, naming the window (`?id`) and
//!   the rectangle (`?rect`); these lines and the warn are logged on the
//!   hub's thread (where `commit`, `encoded`, `tick` and `heard_client`
//!   run), not on the encoding thread: the tests catch that thread's log.

use super::*;
use crate::video::{detect, jpeg};
use nova_remote_feed::Mirror;
use nova_remote_protocol::{hello::Codec, scene::Lenient, surface::Tile};
use nova_remote_tiles::Canvas;
use std::{
    sync::{
        atomic::{AtomicUsize, Ordering},
        Arc, Mutex,
    },
    time::Duration,
};
use tokio::sync::mpsc;
use tracing::Level;

/// A window of 10×6 tiles, its film in 5×3 tiles of it (320×192 px, over
/// the least area 256×144), on the grid.
const W: u32 = 640;
const H: u32 = 384;
const REGION: Rect = Rect { x: 128, y: 64, w: 320, h: 192 };
/// A commit every 33 ms: a film at 30 frames a second.
const STEP: Duration = Duration::from_millis(33);
/// Commits of a hot second: the region opens after 0.5 s of them.
const HOT: usize = 30;

fn jpeg_client() -> Vec<Lenient<Codec>> {
    vec![Lenient::Unknown, Lenient::Known(Codec::Jpeg)]
}

// ---- the rig ----

/// One window: the compositor's side of its memory, and the client's copy.
struct Win {
    memory: Mirror,
    canvas: Canvas,
    serial: u64,
    seed: u64,
}

struct Rig {
    s: Surfaces,
    rx: mpsc::UnboundedReceiver<Event>,
    wins: HashMap<SurfaceId, Win>,
    t0: Instant,
}

impl Rig {
    /// A daemon whose client decodes `decodes` (`None`: it was never told).
    fn new(decodes: Option<&[Lenient<Codec>]>) -> Self {
        let (tx, rx) = mpsc::unbounded_channel();
        let mut s = Surfaces::new(tx);
        if let Some(decodes) = decodes {
            s.decodes(decodes);
        }
        Self { s, rx, wins: HashMap::new(), t0: Instant::now() }
    }

    /// A new opaque window of `w`×`h`, grey, its memory given to the daemon.
    fn window(&mut self, id: SurfaceId, w: u32, h: u32) {
        let mut memory = Mirror::create(w, h).unwrap();
        memory.pixels_mut().as_chunks_mut::<4>().0.iter_mut().for_each(|p| p.copy_from_slice(&[0x40, 0x48, 0x50, 0xff]));
        let fd = memory.fd().try_clone_to_owned().unwrap();
        self.s.heard_feed(ToDaemon::Surface { id, width: w, height: h, scale: 1.0, opaque: true }, Some(fd), None);
        self.wins.insert(id, Win { memory, canvas: Canvas::new(w, h), serial: 0, seed: id.0 ^ 0x9e37_79b9_7f4a_7c15 });
    }

    /// Fresh noise in `rect` of window `id`, opaque: a film's next frame.
    fn noise(&mut self, id: SurfaceId, rect: Rect) {
        let win = self.wins.get_mut(&id).unwrap();
        let width = win.memory.width as usize;
        let mut x = win.seed;
        let px = win.memory.pixels_mut();
        for y in rect.y as usize..(rect.y + rect.h) as usize {
            let row = &mut px[(y * width + rect.x as usize) * 4..(y * width + (rect.x + rect.w) as usize) * 4];
            for p in row.as_chunks_mut::<4>().0 {
                x ^= x << 13;
                x ^= x >> 7;
                x ^= x << 17;
                p.copy_from_slice(&[x as u8, (x >> 8) as u8, (x >> 16) as u8, 0xff]);
            }
        }
        win.seed = x;
    }

    /// The next commit of window `id` with `damage`, at `at`: its updates
    /// (applied to the client's copy), its memory and encoder back home.
    async fn commit(&mut self, id: SurfaceId, damage: Rect, at: Instant) -> Vec<SurfaceUpdate> {
        let serial = {
            let win = self.wins.get_mut(&id).unwrap();
            win.serial += 1;
            win.serial
        };
        assert!(self.s.commit_at(id, serial, vec![damage], true, at).is_none(), "the harness: commit {serial} of {id:?} goes to be encoded");
        // An encoder that panicked must not lose the commit.
        let updates = self.encoded(Duration::from_secs(5)).await.unwrap_or_else(|| panic!("commit {serial} of {id:?} encoded within 5 s"));
        assert!(updates.iter().all(|u| u.id == id), "the updates of commit {serial} are of {id:?}");
        updates
    }

    /// The next encoded commit within `wait`, applied; `None` if none.
    async fn encoded(&mut self, wait: Duration) -> Option<Vec<SurfaceUpdate>> {
        let done = loop {
            match tokio::time::timeout(wait, self.rx.recv()).await {
                Err(_) => return None,
                Ok(event) => {
                    if let Event::Encoded(done) = event.expect("the events live") {
                        break done;
                    }
                }
            }
        };
        let updates = match &done.updates {
            Ok((updates, _)) => updates.clone(),
            Err(err) => panic!("{:?} encodes: {err}", done.id),
        };
        let win = self.wins.get_mut(&done.id).expect("an encoding of a window of the rig");
        for tile in updates.iter().flat_map(|u| &u.tiles) {
            win.canvas.apply(tile).unwrap_or_else(|e| panic!("the client applies {}: {e}", Short(tile)));
        }
        // Back home, or the next commit finds them away and is not encoded.
        let _ = self.s.encoded(done, None);
        Some(updates)
    }

    /// `HOT` commits of noise in `rect` of `id`, one every `STEP` from
    /// `from`; the updates of each, and the time of the last.
    async fn film(&mut self, id: SurfaceId, rect: Rect, from: Instant) -> (Vec<Vec<SurfaceUpdate>>, Instant) {
        let mut out = Vec::new();
        let mut at = from;
        for k in 0..HOT {
            at = from + STEP * k as u32;
            self.noise(id, rect);
            out.push(self.commit(id, rect, at).await);
        }
        (out, at)
    }

    /// Whether the client's copy of `id` is its memory, bit for bit.
    fn exact(&self, id: SurfaceId) -> bool {
        let win = &self.wins[&id];
        win.canvas.pixels == win.memory.pixels()
    }
}

/// A tile without its bytes, for messages.
struct Short<'a>(&'a Tile);

impl std::fmt::Display for Short<'_> {
    fn fmt(&self, f: &mut std::fmt::Formatter<'_>) -> std::fmt::Result {
        match self.0 {
            Tile::Jpeg { rect, quality, data } => write!(f, "Jpeg({rect:?}, q{quality}, {} B)", data.len()),
            Tile::Pixels { rect, data, .. } => write!(f, "Pixels({rect:?}, {} B)", data.len()),
            other => write!(f, "{other:?}"),
        }
    }
}

/// The JPEG tiles of a commit.
fn jpegs(updates: &[SurfaceUpdate]) -> Vec<(Rect, u8)> {
    updates
        .iter()
        .flat_map(|u| &u.tiles)
        .filter_map(|t| match t {
            Tile::Jpeg { rect, quality, .. } => Some((*rect, *quality)),
            _ => None,
        })
        .collect()
}

/// Whether a lossless pixel tile of a commit touches `rect`.
fn pixels_over(updates: &[SurfaceUpdate], rect: &Rect) -> bool {
    updates.iter().flat_map(|u| &u.tiles).any(|t| matches!(t, Tile::Pixels { .. }) && crosses(&t.rect(), rect))
}

fn crosses(a: &Rect, b: &Rect) -> bool {
    a.x < b.x + b.w && b.x < a.x + a.w && a.y < b.y + b.h && b.y < a.y + a.h
}

fn within(a: &Rect, b: &Rect) -> bool {
    a.x >= b.x && a.y >= b.y && a.x + a.w <= b.x + b.w && a.y + a.h <= b.y + b.h
}

// ---- logs ----

/// Every event logged on this thread while it is the subscriber.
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

/// The process-wide subscriber, as in `surfaces::tests`: drops everything
/// but answers every callsite «sometimes», so a line first reached by
/// another test's thread is still asked of this thread's `Catch`.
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

/// The lines logged: level and text.
type Lines = Arc<Mutex<Vec<(Level, String)>>>;

/// The log of this thread from now on, while the guard lives.
fn catch() -> (Lines, tracing::subscriber::DefaultGuard) {
    QUIET.call_once(|| {
        let _ = tracing::subscriber::set_global_default(Quiet);
    });
    let lines = Arc::new(Mutex::new(Vec::new()));
    let guard = tracing::subscriber::set_default(Catch(lines.clone()));
    (lines, guard)
}

/// The lines at `level` naming window `id`.
fn about(lines: &Mutex<Vec<(Level, String)>>, level: Level, id: SurfaceId) -> Vec<String> {
    let id = format!("{id:?}");
    lines.lock().unwrap().iter().filter(|(l, text)| *l == level && text.contains(&id)).map(|(_, text)| text.clone()).collect()
}

// ---- the tests ----

/// Acceptance T62: a hot film goes as JPEG to a client that decodes it;
/// 150 ms without a change, with no commit, the daemon draws the region
/// again without loss and the client's copy is the window bit for bit.
/// The region's opening is logged (debug: the window, the rectangle).
#[tokio::test]
async fn lossless_after_still() {
    const ID: SurfaceId = SurfaceId(6101);
    let (lines, _guard) = catch();
    let mut rig = Rig::new(Some(&jpeg_client()));
    rig.window(ID, W, H);
    let first = rig.commit(ID, Rect::new(0, 0, W, H), rig.t0).await;
    assert!(jpegs(&first).is_empty(), "the first commit, whole, goes without loss");
    assert!(rig.exact(ID), "the harness: after the first commit the client has the window");

    let (commits, last) = rig.film(ID, REGION, rig.t0 + STEP).await;
    let lossy: Vec<usize> = (0..HOT).filter(|&k| !jpegs(&commits[k]).is_empty()).collect();
    for (k, commit) in commits.iter().enumerate().skip(HOT - 10) {
        let tiles = jpegs(commit);
        assert!(!tiles.is_empty(), "commit {k} of a film hot for {:?}: its region as Tile::Jpeg; commits with JPEG: {lossy:?}", STEP * k as u32);
        for (rect, quality) in &tiles {
            assert!(within(rect, &REGION), "commit {k}: JPEG {rect:?} inside the film {REGION:?}");
            assert!((jpeg::MIN_QUALITY..=jpeg::MAX_QUALITY).contains(quality), "commit {k}: quality {quality}");
        }
        assert!(!pixels_over(commit, &REGION), "commit {k}: the film is not sent twice, lossless beside the JPEG");
    }
    assert!(!rig.exact(ID), "the JPEG of noise is lossy: the client's copy differs from the window until it is drawn again");
    let opened = about(&lines, Level::DEBUG, ID);
    assert!(opened.iter().any(|l| l.contains(&format!("{REGION:?}"))), "debug: the region of {ID:?} opened, with its rectangle {REGION:?}; logged: {opened:?}");

    let wake = rig.s.wake().expect("the daemon wakes to draw the still region again, with no client's pace");
    assert!(wake <= last + detect::STILL, "it wakes {:?} after the last change, want at most {:?}", wake.saturating_duration_since(last), detect::STILL);

    rig.s.tick_at(last + detect::STILL - Duration::from_millis(20));
    assert!(rig.encoded(Duration::from_millis(100)).await.is_none(), "130 ms still: the region still goes as it went, nothing sent");

    rig.s.tick_at(last + detect::STILL + Duration::from_millis(1));
    let again = rig.encoded(Duration::from_secs(5)).await.expect("150 ms still: the region drawn again without loss, without a commit");
    let mut all = again;
    while let Some(more) = rig.encoded(Duration::from_millis(200)).await {
        all.extend(more);
    }
    assert!(jpegs(&all).is_empty(), "the still region goes without loss: {:?}", jpegs(&all));
    assert!(rig.exact(ID), "after the still region is drawn again the client's copy is the window, bit for bit");
}

/// Acceptance T62: `Tile::Jpeg` only to a client whose `Peer.decodes` has
/// JPEG. The same hot film goes JPEG to one, and without loss — the copy
/// exact after every commit — to a client that never said, said only
/// codecs of a later build, or is a new client after one that decoded.
#[tokio::test]
async fn tile_jpeg_only_to_a_client_that_decodes_it() {
    const ID: SurfaceId = SurfaceId(6111);
    async fn film_of(rig: &mut Rig) -> Vec<Vec<SurfaceUpdate>> {
        let t0 = rig.t0;
        rig.commit(ID, Rect::new(0, 0, W, H), t0).await;
        rig.film(ID, REGION, t0 + STEP).await.0
    }

    let mut rig = Rig::new(Some(&jpeg_client()));
    rig.window(ID, W, H);
    let commits = film_of(&mut rig).await;
    assert!(commits.iter().any(|c| !jpegs(c).is_empty()), "a client with Codec::Jpeg gets the hot film as JPEG");

    let unknown = [Lenient::Unknown];
    for (who, decodes) in [("a client that never said", None), ("a client of only unknown codecs", Some(&unknown[..]))] {
        let mut rig = Rig::new(decodes);
        rig.window(ID, W, H);
        let t0 = rig.t0;
        rig.commit(ID, Rect::new(0, 0, W, H), t0).await;
        for k in 0..HOT {
            rig.noise(ID, REGION);
            let c = rig.commit(ID, REGION, t0 + STEP * (k as u32 + 1)).await;
            assert!(jpegs(&c).is_empty(), "{who}: commit {k} has no Tile::Jpeg");
            assert!(rig.exact(ID), "{who}: after commit {k} its copy is the window");
        }
    }

    // A new client after one with JPEG: nothing said yet, nothing lossy.
    let mut rig = Rig::new(Some(&jpeg_client()));
    rig.s.clear();
    rig.window(ID, W, H);
    let commits = film_of(&mut rig).await;
    assert!(commits.iter().all(|c| jpegs(c).is_empty()), "a new client (after clear) that did not say JPEG gets none");
    assert!(rig.exact(ID), "the new client's copy is the window");
}

/// The tests' encoder of [`encoder_failure_falls_back`]: fails at its
/// first call, encodes after.
static FAILS_CALLS: AtomicUsize = AtomicUsize::new(0);

fn fails_first(pixels: &[u8], stride: usize, rect: Rect, quality: u8) -> Result<Vec<u8>, String> {
    if FAILS_CALLS.fetch_add(1, Ordering::SeqCst) == 0 {
        return Err("the test's encoder broke".into());
    }
    jpeg::encode(pixels, stride, rect, quality)
}

/// Acceptance T62: the JPEG encoder fails → warn naming the window, that
/// commit's tiles without loss (the copy exact after every commit), and no
/// JPEG for that window for 30 s while its film goes on — another window's
/// film still goes JPEG; after the 30 s the window's film goes JPEG again.
#[tokio::test]
async fn encoder_failure_falls_back() {
    const A: SurfaceId = SurfaceId(6121);
    const B: SurfaceId = SurfaceId(6122);
    let (lines, _guard) = catch();
    let mut rig = Rig::new(Some(&jpeg_client()));
    rig.s.jpeg_with(fails_first);
    rig.window(A, W, H);
    rig.window(B, W, H);
    let t0 = rig.t0;
    rig.commit(A, Rect::new(0, 0, W, H), t0).await;
    rig.commit(B, Rect::new(0, 0, W, H), t0).await;

    // Both films hot; A commits first, so the first JPEG asked, the one
    // that fails, is A's.
    async fn both(rig: &mut Rig, from: Instant) -> (Vec<Vec<SurfaceUpdate>>, Vec<Vec<SurfaceUpdate>>, Instant) {
        let (mut a, mut b, mut at) = (Vec::new(), Vec::new(), from);
        for k in 0..HOT {
            at = from + STEP * k as u32;
            rig.noise(A, REGION);
            a.push(rig.commit(A, REGION, at).await);
            assert!(rig.exact(A), "after A's commit {k} at {:?} A's copy is its window: no JPEG for it", at - rig.t0);
            rig.noise(B, REGION);
            b.push(rig.commit(B, REGION, at).await);
        }
        (a, b, at)
    }

    let (a, b, last) = both(&mut rig, t0 + STEP).await;
    assert!(FAILS_CALLS.load(Ordering::SeqCst) >= 1, "the region's JPEG goes through the encoder given by jpeg_with");
    assert!(a.iter().all(|c| jpegs(c).is_empty()), "A, whose JPEG failed, gets no Tile::Jpeg");
    assert!(b[HOT - 5..].iter().all(|c| !jpegs(c).is_empty()), "B's film still goes JPEG: the detector is off for A alone");
    let warned = about(&lines, Level::WARN, A);
    let warns: Vec<String> = lines.lock().unwrap().iter().filter(|(l, _)| *l == Level::WARN).map(|(_, t)| t.clone()).collect();
    assert!(!warned.is_empty(), "a warn names {A:?} when its JPEG fails; warns: {warns:?}");

    // 20 s later, within the 30 s: still no JPEG for A.
    let (a, _, _) = both(&mut rig, last + Duration::from_secs(20)).await;
    assert!(a.iter().all(|c| jpegs(c).is_empty()), "20 s after the failure A's film still goes without loss");

    // After the 30 s: A's film goes JPEG again.
    let from = last + jpeg::DETECTOR_OFF + Duration::from_millis(100);
    let mut lossy = 0;
    for k in 0..HOT {
        rig.noise(A, REGION);
        lossy += usize::from(!jpegs(&rig.commit(A, REGION, from + STEP * k as u32).await).is_empty());
    }
    assert!(lossy >= 5, "{:?} after the failure A's hot film goes JPEG again: {lossy} of {HOT} commits", jpeg::DETECTOR_OFF);
}

static PANICS_CALLS: AtomicUsize = AtomicUsize::new(0);

fn panics(_: &[u8], _: usize, _: Rect, _: u8) -> Result<Vec<u8>, String> {
    PANICS_CALLS.fetch_add(1, Ordering::SeqCst);
    panic!("the test's encoder panicked");
}

/// Acceptance T62, «кодировщик упал»: a panic in the JPEG encoder loses no
/// commit (each comes back within 5 s), warns naming the window, and its
/// tiles go without loss; the encoder is not asked again for the window.
#[tokio::test]
async fn encoder_panic_falls_back() {
    const ID: SurfaceId = SurfaceId(6131);
    let (lines, _guard) = catch();
    let mut rig = Rig::new(Some(&jpeg_client()));
    rig.s.jpeg_with(panics);
    rig.window(ID, W, H);
    let t0 = rig.t0;
    rig.commit(ID, Rect::new(0, 0, W, H), t0).await;
    // The calls of the commit it panicked in (several, if a commit's JPEG
    // is made on several threads), and no call after it.
    let (mut commits, mut first) = (Vec::new(), None);
    for k in 0..HOT {
        rig.noise(ID, REGION);
        commits.push(rig.commit(ID, REGION, t0 + STEP * (k as u32 + 1)).await);
        let calls = PANICS_CALLS.load(Ordering::SeqCst);
        if first.is_none() && calls > 0 {
            first = Some(calls);
        }
    }
    let first = first.expect("the region's JPEG goes through the encoder given by jpeg_with");
    assert_eq!(PANICS_CALLS.load(Ordering::SeqCst), first, "after it panicked the encoder is not asked again for the window");
    assert!(commits.iter().all(|c| jpegs(c).is_empty()), "no Tile::Jpeg after the encoder panicked");
    assert!(rig.exact(ID), "the client's copy is the window: the panicked commit went without loss");
    assert!(!about(&lines, Level::WARN, ID).is_empty(), "a warn names {ID:?} when its encoder panicked");
}

/// From the observer of T60: the client asks a window with a region again
/// (`Resend`, e.g. its JPEG did not decode) → the region closes at once
/// (debug, with the reason), the window's next commit goes whole without
/// loss, and no JPEG for it for 30 s while the film goes on — otherwise a
/// JPEG the client cannot read loops «Resend → JPEG → Resend».
///
/// `Resend` by the protocol means the client lost its copy: the window
/// goes whole (the coordinator's decision for T62b; a pause, a move or a
/// failed encoder draw the region alone).
#[tokio::test]
async fn resend_closes_the_region() {
    const ID: SurfaceId = SurfaceId(6141);
    let (lines, _guard) = catch();
    let mut rig = Rig::new(Some(&jpeg_client()));
    rig.window(ID, W, H);
    let t0 = rig.t0;
    rig.commit(ID, Rect::new(0, 0, W, H), t0).await;
    let (commits, last) = rig.film(ID, REGION, t0 + STEP).await;
    assert!(!jpegs(&commits[HOT - 1]).is_empty(), "the harness: the film goes JPEG before the Resend");

    let before = about(&lines, Level::DEBUG, ID).len();
    rig.s.heard_client(&surface::ToServer::Resend { id: ID });
    let closed: Vec<String> = about(&lines, Level::DEBUG, ID).split_off(before);
    assert!(closed.iter().any(|l| l.to_lowercase().contains("resend")), "debug: the region of {ID:?} closed, the reason a Resend; logged after it: {closed:?}");

    // The client lost its copy: nothing of it is the window's.
    rig.wins.get_mut(&ID).unwrap().canvas.pixels.fill(0);
    rig.noise(ID, REGION);
    let again = rig.commit(ID, REGION, last + STEP).await;
    assert!(jpegs(&again).is_empty(), "the commit after the Resend goes without loss");
    assert!(rig.exact(ID), "the commit after the Resend draws the whole window again: the client's copy is the window, bit for bit");

    let (commits, last) = rig.film(ID, REGION, last + STEP * 2).await;
    assert!(commits.iter().all(|c| jpegs(c).is_empty()), "a second of hot film after the Resend: no JPEG for 30 s");
    assert!(rig.exact(ID), "the copy is exact through the film after the Resend");

    let (commits, _) = rig.film(ID, REGION, last + jpeg::DETECTOR_OFF).await;
    assert!(commits[HOT - 5..].iter().all(|c| !jpegs(c).is_empty()), "{:?} after the Resend the hot film goes JPEG again", jpeg::DETECTOR_OFF);
}

/// Acceptance T62 (T62b: at a given channel, 2 MiB of congestion window
/// and 20 ms): a synthetic noisy 720p film at 30 frames a second
/// through the whole way (memory → encoder → JPEG → updates → the client's
/// decoder), in real time: the region holds at least 25 frames a second,
/// its traffic logged as a `METRIC … bytes=…` line (bytes a second of the
/// tiles of the measured second, JPEG and lossless) for T64's decision.
#[tokio::test]
#[ignore = "real time: run alone on an idle machine with --ignored"]
async fn synthetic_720p30_through_the_path() {
    const ID: SurfaceId = SurfaceId(6151);
    const VW: u32 = 1280;
    const VH: u32 = 720;
    let film = Rect::new(0, 0, VW, VH);
    let mut rig = Rig::new(Some(&jpeg_client()));
    // T62b (3): the channel the budget comes from, printed with the bytes.
    let channel = crate::pace::Path { rtt: Duration::from_millis(20), min_rtt: Duration::from_millis(20), cwnd: 2 << 20 };
    rig.s.path_with(channel);
    rig.window(ID, VW, VH);
    let start = tokio::time::Instant::now();
    let frame = Duration::from_micros(33_333);
    // (when it came back, its JPEG bytes, its lossless bytes, its updates)
    let mut done: Vec<(Duration, u64, u64, Vec<SurfaceUpdate>)> = Vec::new();
    let mut first_jpeg: Option<Duration> = None;
    for k in 0u32.. {
        let slot = start + frame * k;
        tokio::time::sleep_until(slot).await;
        rig.noise(ID, film);
        let serial = {
            let win = rig.wins.get_mut(&ID).unwrap();
            win.serial += 1;
            win.serial
        };
        assert!(rig.s.commit_at(ID, serial, vec![film], true, Instant::now()).is_none(), "the harness: commit {serial} goes to be encoded");
        // Applied after the run: the client's decoding is the Mac's work.
        let updates = loop {
            let event = tokio::time::timeout(Duration::from_secs(5), rig.rx.recv()).await.expect("a 720p commit encoded within 5 s").expect("the events live");
            if let Event::Encoded(d) = event {
                let updates = d.updates.as_ref().map(|(u, _)| u.clone()).unwrap_or_else(|e| panic!("commit {serial} encodes: {e}"));
                let _ = rig.s.encoded(d, None);
                break updates;
            }
        };
        let came = start.elapsed();
        let (mut lossy, mut lossless) = (0u64, 0u64);
        for tile in updates.iter().flat_map(|u| &u.tiles) {
            match tile {
                Tile::Jpeg { data, .. } => lossy += data.len() as u64,
                Tile::Pixels { data, .. } => lossless += data.len() as u64,
                _ => {}
            }
        }
        if lossy > 0 && first_jpeg.is_none() {
            first_jpeg = Some(came);
        }
        done.push((came, lossy, lossless, updates));
        let measured = first_jpeg.is_some_and(|f| came >= f + Duration::from_secs(1));
        if measured || came > Duration::from_secs(4) {
            break;
        }
    }
    let first = first_jpeg.expect("a hot 720p film turns JPEG within 4 s");
    let second: Vec<&(Duration, u64, u64, Vec<SurfaceUpdate>)> = done.iter().filter(|(c, ..)| *c >= first && *c < first + Duration::from_secs(1)).collect();
    let fps = second.iter().filter(|(_, lossy, ..)| *lossy > 0).count();
    let bytes: u64 = second.iter().map(|(_, lossy, lossless, _)| lossy + lossless).sum();
    let qualities: Vec<u8> = second.iter().flat_map(|(.., u)| jpegs(u)).map(|(_, q)| q).collect();
    println!(
        "METRIC remote_video_720p30 fps={fps} bytes={bytes} mbit={:.1} cwnd={} min_rtt_ms={} quality_min={} quality_max={}",
        bytes as f64 * 8.0 / 1e6,
        channel.cwnd,
        channel.min_rtt.as_millis(),
        qualities.iter().min().copied().unwrap_or(0),
        qualities.iter().max().copied().unwrap_or(0),
    );
    assert!(fps >= 25, "the 720p region holds {fps} JPEG frames in its first second, want ≥ 25");
    let raw = u64::from(VW * VH * 4);
    assert!(bytes / fps.max(1) as u64 <= raw / 2, "a JPEG frame of 720p noise ({} B) is well under its raw pixels ({raw} B)", bytes / fps.max(1) as u64);

    let mut canvas = Canvas::new(VW, VH);
    for tile in done.iter().flat_map(|(.., u)| u).flat_map(|u| &u.tiles) {
        canvas.apply(tile).unwrap_or_else(|e| panic!("the client applies {}: {e}", Short(tile)));
    }
}

#[cfg(test)]
mod t62b;

#[cfg(test)]
mod t62c;

#[cfg(test)]
mod t62e;

#[cfg(test)]
#[allow(clippy::single_match, reason = "the tests' read of a window's stream (t_h264.rs) matches one message kind")]
mod t_h264;
