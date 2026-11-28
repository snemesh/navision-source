// SPDX-License-Identifier: FSL-1.1-ALv2
// Copyright (c) 2026 Sergey Nemesh <snemesh@gmail.com>
//! У3c: a video region goes H.264 — the life of its stream
//! in the daemon.
//!
//! The stand is the daemon's way end to end: `Surfaces` takes a window's
//! memory and commits, each encoded commit goes to a real `Client` on a
//! loopback QUIC connection (a `Done` with no client is a frame that did
//! not go, which closes the stream), and what the far end reads on the
//! window's stream is applied to a `Canvas` with openh264's
//! `FrameDecoder` (`nova-remote-tiles`, feature `h264-test`), as the Mac
//! applies it: `Canvas::apply_with`, the decoder kept beside the canvas.
//! The tiles checked are those the client got, not those of the `Done`.
//!
//! Wiring (the implementer's): `#[cfg(test)] mod t_h264;` at the end of
//! `surfaces/video_region.rs`, and in `nova-remoted/Cargo.toml`
//! `[dev-dependencies] nova-remote-tiles = { path = "../nova-remote-tiles", features = ["h264-test"] }`.
//! Run on the server: `cargo test -p nova-remoted surfaces::video_region --locked`.
//!
//! The contract these tests call, beyond the T62 one (`video_region.rs`):
//! - `Surfaces::decodes` sets `h264` (`Codec::H264` said); the fields
//!   `h264: bool`, `h264_off: bool`, `broken_streams: u8`, `next_stream: u32`
//!   of `Surfaces`; `clear()` puts all four back as `Surfaces::new` has them.
//! - `video.lossy` of a window keeps the detector's rectangle (odd at an
//!   odd window edge); the stream's is `video::h264::even` of it.
//! - `#[cfg(test)] pub(crate) fn Surfaces::h264_with(fault: H264Fault)`,
//!   with `pub(crate) type H264Fault = fn(SurfaceId, H264Stage) -> Result<(), String>`
//!   and `#[derive(Clone, Copy, Debug, PartialEq, Eq)] pub(crate) enum H264Stage { Open, Encode, Skip, Drop }`
//!   in `surfaces` (or re-exported there). It is called on the thread that
//!   does the stage, right before it: `Open` before `h264::Encoder::new`
//!   (`Err` → as if the encoder did not open, with that text), `Encode`
//!   before each `Encoder::encode` (`Err` → as if it erred), `Drop` from
//!   the destruction of an encoder wherever that happens (the `Drop` of
//!   what holds it; its result is ignored). A panic in it is the encoder's
//!   panic. Without `h264_with` the stages go as they are.
//! - Logs (the table of У3), each naming the window as `?id`: debug when a
//!   stream opens and closes, with a field `stream` (closed: and `reason`);
//!   debug when a frame of a closed stream is thrown away in `encoded`,
//!   with `stream` and `seq`; debug once a region that is too big for
//!   H.264 and goes JPEG, its text naming «H.264» (the line «a video region
//!   opened» stays as it is, without «H.264»); warn when the encoder fails;
//!   info when a `Resend` breaks a stream (with `stream`); info, naming
//!   «H.264», when it is off for the connection.
//!
//! Window ids 67xx–68xx.

use super::*;
use nova_remote_link::{cert::Identity, server, Channel, Client as Far, Receiver};
use nova_remote_protocol::{hello::Welcome, Answer, Auth, Hello, Peer as Who};
use nova_remote_tiles::{h264::OpenH264, ApplyError, FrameDecoder};
use std::thread::ThreadId;

pub(super) fn h264_client() -> Vec<Lenient<Codec>> {
    vec![Lenient::Known(Codec::H264), Lenient::Known(Codec::Jpeg)]
}

/// One `Tile::H264` as the client got it, without its bytes.
#[derive(Clone, Copy, Debug, PartialEq, Eq)]
pub(super) struct Vid {
    pub(super) rect: Rect,
    pub(super) stream: u32,
    pub(super) seq: u32,
    pub(super) key: bool,
    pub(super) bytes: usize,
}

pub(super) fn h264s(updates: &[SurfaceUpdate]) -> Vec<Vid> {
    updates
        .iter()
        .flat_map(|u| &u.tiles)
        .filter_map(|t| match t {
            Tile::H264 { rect, stream, seq, sps, pps, data } => {
                let key = !sps.is_empty() && !pps.is_empty();
                Some(Vid { rect: *rect, stream: *stream, seq: *seq, key, bytes: sps.len() + pps.len() + data.len() })
            }
            _ => None,
        })
        .collect()
}

/// What the tests' encoder hook saw: window, stage, thread.
pub(super) static STAGES: Mutex<Vec<(SurfaceId, H264Stage, ThreadId)>> = Mutex::new(Vec::new());

/// A hook that only writes down where each stage of the encoder ran.
pub(super) fn record(id: SurfaceId, stage: H264Stage) -> Result<(), String> {
    STAGES.lock().unwrap_or_else(std::sync::PoisonError::into_inner).push((id, stage, std::thread::current().id()));
    Ok(())
}

/// The stages of window `id` seen so far, with their threads.
pub(super) fn stages(id: SurfaceId) -> Vec<(H264Stage, ThreadId)> {
    STAGES.lock().unwrap_or_else(std::sync::PoisonError::into_inner).iter().filter(|(i, ..)| *i == id).map(|&(_, s, t)| (s, t)).collect()
}

/// Waits (a short loop, 2 s at most) until window `id` has `n` stages `stage`.
pub(super) async fn until_stages(id: SurfaceId, stage: H264Stage, n: usize) -> usize {
    for _ in 0..2000 {
        let seen = stages(id).iter().filter(|(s, _)| *s == stage).count();
        if seen >= n {
            return seen;
        }
        tokio::time::sleep(Duration::from_millis(1)).await;
    }
    stages(id).iter().filter(|(s, _)| *s == stage).count()
}

/// A welcomed loopback connection: the daemon's client, and what must
/// outlive it (the server's endpoint, the client's events) — as `t62b`.
async fn loopback() -> (Client, Far, (quinn::Endpoint, mpsc::UnboundedReceiver<Event>)) {
    let id = Identity::generate("localhost").unwrap();
    let ep = server::endpoint("127.0.0.1:0".parse().unwrap(), &id).unwrap();
    let addr = ep.local_addr().unwrap();
    let welcome = Answer::Welcome(Welcome { version: 1, session: "s".into(), ticket: "t".into(), server: Who::default() });
    let answer = welcome.clone();
    let accepting = tokio::spawn(async move {
        let pending = server::hello(ep.accept().await.unwrap()).await.unwrap();
        let peer = pending.answer(answer).await.unwrap().expect("welcomed");
        (peer, ep)
    });
    let hello = Hello::new(Auth::Token("tok".into()), Who::default(), vec![]);
    let (said, far) = Far::connect(addr, &id.fingerprint(), &hello).await.unwrap();
    assert_eq!(said, welcome, "the harness: the far end is welcomed");
    let (peer, ep) = accepting.await.unwrap();
    let (events, hub) = mpsc::unbounded_channel();
    let client = Client::start(peer, 1, "test".into(), &[], &crate::sound::Source::PwRecord, events);
    (client, far, (ep, hub))
}

/// The daemon, a client on the wire, and that client's copies of windows
/// with a decoder beside each.
pub(super) struct Stand {
    pub(super) rig: Rig,
    client: Client,
    far: Far,
    streams: HashMap<SurfaceId, Receiver>,
    decoders: HashMap<SurfaceId, Box<dyn FrameDecoder>>,
    /// What the client could not apply, by window.
    pub(super) errors: HashMap<SurfaceId, Vec<ApplyError>>,
    /// A tile the client cannot apply fails the test.
    pub(super) strict: bool,
    _keep: (quinn::Endpoint, mpsc::UnboundedReceiver<Event>),
}

impl Stand {
    pub(super) async fn new(decodes: Option<&[Lenient<Codec>]>) -> Self {
        let (client, far, keep) = loopback().await;
        let rig = Rig::new(decodes);
        Self { rig, client, far, streams: HashMap::new(), decoders: HashMap::new(), errors: HashMap::new(), strict: true, _keep: keep }
    }

    /// A new window, openh264 beside its copy.
    pub(super) fn window(&mut self, id: SurfaceId, w: u32, h: u32) {
        self.rig.window(id, w, h);
        self.decoders.entry(id).or_insert_with(|| Box::new(OpenH264::new()));
        self.errors.entry(id).or_default();
    }

    pub(super) fn decoder(&mut self, id: SurfaceId, decoder: Box<dyn FrameDecoder>) {
        self.decoders.insert(id, decoder);
    }

    pub(super) fn serial(&mut self, id: SurfaceId) -> u64 {
        let win = self.rig.wins.get_mut(&id).unwrap();
        win.serial += 1;
        win.serial
    }

    /// Commit `damage` of `id` at `at`, encoded and sent: what the client got.
    pub(super) async fn commit(&mut self, id: SurfaceId, damage: Rect, at: Instant) -> Vec<SurfaceUpdate> {
        let serial = self.serial(id);
        assert!(self.rig.s.commit_at(id, serial, vec![damage], true, at).is_none(), "the harness: commit {serial} of {id:?} goes to be encoded");
        let (got, _, sent) = self.next(Duration::from_secs(5)).await.unwrap_or_else(|| panic!("commit {serial} of {id:?} encoded within 5 s"));
        assert_eq!(got, id, "the harness: the encoding back is of {id:?}");
        sent
    }

    /// Commit `damage` of `id` at `at`, encoded, and back with no client:
    /// a frame that never went.
    pub(super) async fn unsent(&mut self, id: SurfaceId, damage: Rect, at: Instant) -> Vec<SurfaceUpdate> {
        let serial = self.serial(id);
        assert!(self.rig.s.commit_at(id, serial, vec![damage], true, at).is_none(), "the harness: commit {serial} of {id:?} goes to be encoded");
        let done = self.done(Duration::from_secs(5)).await.unwrap_or_else(|| panic!("commit {serial} of {id:?} encoded within 5 s"));
        let made = done.updates.as_ref().map(|(u, _)| u.clone()).unwrap_or_else(|e| panic!("{id:?} encodes: {e}"));
        let _ = self.rig.s.encoded(done, None);
        made
    }

    async fn done(&mut self, wait: Duration) -> Option<Done> {
        loop {
            match tokio::time::timeout(wait, self.rig.rx.recv()).await {
                Err(_) => return None,
                Ok(event) => {
                    if let Event::Encoded(done) = event.expect("the events live") {
                        return Some(done);
                    }
                }
            }
        }
    }

    /// The next encoding within `wait`, sent to the client: its window,
    /// the updates it came back with, those the client got (applied).
    pub(super) async fn next(&mut self, wait: Duration) -> Option<(SurfaceId, Vec<SurfaceUpdate>, Vec<SurfaceUpdate>)> {
        let done = self.done(wait).await?;
        let id = done.id;
        let (made, counted) = done.updates.clone().unwrap_or_else(|e| panic!("{id:?} encodes: {e}"));
        let h264: usize = h264s(&made).iter().map(|v| v.bytes).sum();
        assert!(counted >= h264 as u64, "{id:?}: the daemon counts {counted} B for the pace, under the {h264} B of its H.264 (У3c (11))");
        let _ = self.rig.s.encoded(done, Some(&mut self.client));
        let sent = self.read(id).await;
        self.apply(id, &sent);
        Some((id, made, sent))
    }

    async fn stream(&mut self, id: SurfaceId) -> &mut Receiver {
        while !self.streams.contains_key(&id) {
            let incoming = tokio::time::timeout(Duration::from_secs(5), self.far.accept()).await;
            let incoming = incoming.unwrap_or_else(|_| panic!("the client gets {id:?}'s stream within 5 s")).expect("the far end accepts");
            if let Channel::Surface(of) = incoming.channel {
                self.streams.insert(of, incoming.recv);
            }
        }
        self.streams.get_mut(&id).unwrap()
    }

    /// The updates of one commit on `id`'s stream, to its last (`done`).
    async fn read(&mut self, id: SurfaceId) -> Vec<SurfaceUpdate> {
        let recv = self.stream(id).await;
        let mut out = Vec::new();
        loop {
            let msg = tokio::time::timeout(Duration::from_secs(5), recv.next::<surface::ToClient>()).await;
            let msg = msg.unwrap_or_else(|_| panic!("{id:?}: the client got no update with `done` within 5 s, {} updates before", out.len()));
            match msg.expect("the window's stream reads").expect("the window's stream lives") {
                surface::ToClient::Update(u) => {
                    let done = u.done;
                    out.push(u);
                    if done {
                        return out;
                    }
                }
                _ => {}
            }
        }
    }

    fn apply(&mut self, id: SurfaceId, updates: &[SurfaceUpdate]) {
        let win = self.rig.wins.get_mut(&id).expect("an encoding of a window of the stand");
        let decoder = self.decoders.get_mut(&id).expect("a decoder beside the window");
        for tile in updates.iter().flat_map(|u| &u.tiles) {
            if let Err(err) = win.canvas.apply_with(tile, decoder.as_mut()) {
                assert!(!self.strict, "the client applies {}: {err}", Short(tile));
                self.errors.entry(id).or_default().push(err);
            }
        }
    }

    /// `n` commits of noise in `rect` of `id`, one every `STEP` from `from`.
    pub(super) async fn film_n(&mut self, id: SurfaceId, rect: Rect, from: Instant, n: usize) -> (Vec<Vec<SurfaceUpdate>>, Instant) {
        let (mut out, mut at) = (Vec::new(), from);
        for k in 0..n {
            at = from + STEP * k as u32;
            self.rig.noise(id, rect);
            out.push(self.commit(id, rect, at).await);
        }
        (out, at)
    }

    pub(super) async fn film(&mut self, id: SurfaceId, rect: Rect, from: Instant) -> (Vec<Vec<SurfaceUpdate>>, Instant) {
        self.film_n(id, rect, from, HOT).await
    }

    /// Film in `rect` from `from` until a commit has `Tile::H264` (two hot
    /// seconds at most): that frame and the commit's time.
    pub(super) async fn h264_flowing(&mut self, id: SurfaceId, rect: Rect, from: Instant) -> (Vid, Instant) {
        for k in 0..2 * HOT as u32 {
            let at = from + STEP * k;
            self.rig.noise(id, rect);
            if let Some(&v) = h264s(&self.commit(id, rect, at).await).last() {
                return (v, at);
            }
        }
        panic!("{id:?}: a film in {rect:?} goes H.264 within {:?}", STEP * 2 * HOT as u32);
    }

    /// Whether the client's copy of `id` is its memory in `rect`.
    pub(super) fn exact_in(&self, id: SurfaceId, rect: Rect) -> bool {
        let win = &self.rig.wins[&id];
        let width = win.memory.width as usize;
        (rect.y..rect.y + rect.h).all(|y| {
            let row = (y as usize * width + rect.x as usize) * 4..(y as usize * width + (rect.x + rect.w) as usize) * 4;
            win.canvas.pixels[row.clone()] == win.memory.pixels()[row]
        })
    }

    /// Whether the client's copy of `id` is its memory outside `rect`.
    pub(super) fn exact_outside(&self, id: SurfaceId, rect: Rect) -> bool {
        let (w, h) = (self.rig.wins[&id].memory.width, self.rig.wins[&id].memory.height);
        video::outside(Rect::new(0, 0, w, h), rect).into_iter().all(|r| self.exact_in(id, r))
    }
}

/// A solid square of colour `k` in `rect` of window `id`: an interface
/// animation beside the film.
pub(super) fn square(rig: &mut Rig, id: SurfaceId, rect: Rect, k: u8) {
    let win = rig.wins.get_mut(&id).unwrap();
    let width = win.memory.width as usize;
    let px = win.memory.pixels_mut();
    for y in rect.y as usize..(rect.y + rect.h) as usize {
        let row = &mut px[(y * width + rect.x as usize) * 4..(y * width + (rect.x + rect.w) as usize) * 4];
        row.as_chunks_mut::<4>().0.iter_mut().for_each(|p| p.copy_from_slice(&[k, k.wrapping_mul(3), 0x80, 0xff]));
    }
}

/// The lines at `level` naming `id` logged after the first `from`.
pub(super) fn since(lines: &Lines, level: Level, id: SurfaceId, from: usize) -> Vec<String> {
    about(lines, level, id).split_off(from.min(about(lines, level, id).len()))
}

const WHOLE: Rect = Rect { x: 0, y: 0, w: W, h: H };
/// The film moved: 2×1 tiles right and down, inside the window.
const MOVED: Rect = Rect { x: 256, y: 128, w: 320, h: 192 };
/// A square beside the film, outside it.
const ANIM: Rect = Rect { x: 512, y: 320, w: 64, h: 64 };

/// A window whose film has been going H.264: the stand, the first frame
/// of its stream and the time of the last commit.
async fn hot(id: SurfaceId, decodes: &[Lenient<Codec>]) -> (Stand, Vec<Vec<SurfaceUpdate>>, Instant) {
    let mut st = Stand::new(Some(decodes)).await;
    st.window(id, W, H);
    let t0 = st.rig.t0;
    let first = st.commit(id, WHOLE, t0).await;
    assert!(h264s(&first).is_empty() && jpegs(&first).is_empty(), "the harness: the first commit, whole, goes without loss");
    let (commits, last) = st.film(id, REGION, t0 + STEP).await;
    (st, commits, last)
}

/// Acceptance (1), (3), (12): a client that said `Codec::H264` gets the
/// hot film's region as one `Tile::H264` a commit, in `REGION` (even, on
/// the grid), one stream from a key frame, `seq` by `seq`; no JPEG, the
/// region not sent twice; the stream's opening logged. A new client after
/// it (`clear`) that said nothing gets neither H.264 nor JPEG.
#[tokio::test]
async fn h264_only_to_h264_client() {
    const ID: SurfaceId = SurfaceId(6701);
    const NEW: SurfaceId = SurfaceId(6702);
    let (lines, _guard) = catch();
    let (mut st, commits, last) = hot(ID, &h264_client()).await;
    let frames: Vec<Vid> = commits.iter().flat_map(|c| h264s(c)).collect();
    for (k, c) in commits.iter().enumerate().skip(HOT - 10) {
        let v = h264s(c);
        assert_eq!(v.len(), 1, "commit {k} of a film hot for {:?}: its region as one Tile::H264, got {v:?}", STEP * k as u32);
        assert_eq!(v[0].rect, REGION, "commit {k}: the H.264 frame covers the region {REGION:?}");
        assert!(jpegs(c).is_empty(), "commit {k}: no JPEG to a client of H.264: {:?}", jpegs(c));
        assert!(!pixels_over(c, &REGION), "commit {k}: the film is not sent twice, lossless beside the H.264");
    }
    let first = frames[0];
    assert!(first.key && first.seq == 0, "the stream starts with a key frame, seq 0: {first:?}");
    for pair in frames.windows(2) {
        assert!(pair[1].stream == first.stream && pair[1].seq == pair[0].seq + 1 && !pair[1].key, "one chain, seq by seq: {pair:?}");
    }
    let opened = about(&lines, Level::DEBUG, ID);
    let region = format!("{REGION:?}");
    assert!(
        opened.iter().any(|l| l.contains("stream=") && l.contains(&region)),
        "debug: the stream of {ID:?} opened, with `stream` and the rectangle {REGION:?}; logged: {opened:?}"
    );

    st.rig.s.clear();
    st.window(NEW, W, H);
    let first = st.commit(NEW, WHOLE, last + STEP).await;
    assert!(h264s(&first).is_empty(), "the harness: the first commit of the new client's window goes without loss");
    let (commits, _) = st.film(NEW, REGION, last + STEP * 2).await;
    assert!(commits.iter().all(|c| h264s(c).is_empty() && jpegs(c).is_empty()), "a new client (after clear) that said nothing gets no H.264, no JPEG");
    assert!(st.rig.exact(NEW), "the new client's copy is the window");
}

/// Acceptance (1): a client of JPEG and not H.264 (one before У3, which
/// reads `Codec::H264` as unknown; one of JPEG alone) gets the film as JPEG,
/// never H.264, and no encoder of H.264 is opened for it.
#[tokio::test]
async fn jpeg_client_still_gets_jpeg() {
    for (k, decodes) in [jpeg_client(), vec![Lenient::Known(Codec::Jpeg)]].into_iter().enumerate() {
        let id = SurfaceId(6711 + k as u64);
        let mut st = Stand::new(Some(&decodes)).await;
        st.rig.s.h264_with(record);
        st.window(id, W, H);
        let t0 = st.rig.t0;
        st.commit(id, WHOLE, t0).await;
        let (commits, _) = st.film(id, REGION, t0 + STEP).await;
        assert!(commits.iter().all(|c| h264s(c).is_empty()), "{decodes:?}: no Tile::H264 to a client that did not say it");
        assert!(commits[HOT - 10..].iter().all(|c| !jpegs(c).is_empty()), "{decodes:?}: the hot film still goes JPEG");
        assert!(stages(id).is_empty(), "{decodes:?}: no H.264 encoder opened for a client of JPEG: {:?}", stages(id));
    }
}

/// Acceptance (1): a client of H.264 alone (`decodes: [H264]`): the
/// detector works for it, the film goes H.264, never JPEG.
#[tokio::test]
async fn h264_only_client_gets_region() {
    const ID: SurfaceId = SurfaceId(6721);
    let (_st, commits, _) = hot(ID, &[Lenient::Known(Codec::H264)]).await;
    assert!(commits.iter().all(|c| jpegs(c).is_empty()), "no JPEG to a client of H.264 alone");
    let with: Vec<usize> = (0..HOT).filter(|&k| !h264s(&commits[k]).is_empty()).collect();
    assert!(commits[HOT - 10..].iter().all(|c| h264s(c).len() == 1), "the detector opens the region of a client of H.264 alone: H.264 in {with:?}");
}

/// The last frame of `commits`' stream.
fn last_of(commits: &[Vec<SurfaceUpdate>]) -> Vid {
    *commits.iter().flat_map(|c| h264s(c)).collect::<Vec<_>>().last().expect("the harness: the film went H.264")
}

/// The first H.264 frame of the film going on from `from` in `REGION`,
/// which must follow `was` as a P frame of its stream.
async fn goes_on_as_p(st: &mut Stand, id: SurfaceId, was: Vid, from: Instant) {
    let (next, _) = st.h264_flowing(id, REGION, from).await;
    assert!(!next.key, "the film going on after the still region: a P frame, not a key ({next:?} after {was:?})");
    assert_eq!((next.stream, next.seq), (was.stream, was.seq + 1), "the film going on: the same stream, the next seq ({next:?} after {was:?})");
}

/// Acceptance (5): the film pauses while the window commits a square
/// beside it; 150 ms on, a commit draws the region again without loss —
/// the copy bit for bit — the stream not closed: when the film goes on
/// its next frame is a P frame of the same stream, `seq` + 1.
#[tokio::test]
async fn still_is_lossless_bit_exact_and_stream_lives() {
    const ID: SurfaceId = SurfaceId(6731);
    let (mut st, commits, last) = hot(ID, &h264_client()).await;
    let was = last_of(&commits);
    let (mut exact_at, mut at) = (None, last);
    for k in 1..=10u8 {
        at += STEP;
        square(&mut st.rig, ID, ANIM, k);
        let c = st.commit(ID, ANIM, at).await;
        assert!(h264s(&c).is_empty() && jpegs(&c).is_empty(), "{:?} into the pause: nothing lossy, the region did not change", at - last);
        if exact_at.is_none() && st.rig.exact(ID) {
            exact_at = Some(at - last);
        }
    }
    let exact_at = exact_at.expect("the paused region is drawn again without loss: the client's copy is the window, bit for bit");
    assert!(exact_at <= detect::STILL + STEP * 2, "the still region drawn again {exact_at:?} into the pause, want about {:?}", detect::STILL);
    goes_on_as_p(&mut st, ID, was, at + STEP).await;
}

/// Acceptance (4), (5): no commit at all — the tick draws the still
/// region again without loss after 150 ms, the copy bit for bit; the
/// window is still woken (its stream lives); the film going on is a P
/// frame of the same stream.
#[tokio::test]
async fn still_from_tick_keeps_stream() {
    const ID: SurfaceId = SurfaceId(6741);
    let (mut st, commits, last) = hot(ID, &h264_client()).await;
    let was = last_of(&commits);
    let wake = st.rig.s.wake().expect("the daemon wakes to draw the still region again");
    assert!(wake <= last + detect::STILL, "it wakes {:?} after the last change, want at most {:?}", wake.saturating_duration_since(last), detect::STILL);
    st.rig.s.tick_at(last + detect::STILL + Duration::from_millis(1));
    let (_, _, again) = st.next(Duration::from_secs(5)).await.expect("150 ms still: the region drawn again without loss, without a commit");
    assert!(h264s(&again).is_empty() && jpegs(&again).is_empty(), "the still region goes without loss");
    assert!(st.rig.exact(ID), "after the still region is drawn again the client's copy is the window, bit for bit");
    assert!(st.rig.s.wake().is_some(), "the window with a live H.264 stream is still woken (`lossy` gone, the stream not)");
    goes_on_as_p(&mut st, ID, was, last + detect::STILL + STEP).await;
}

/// Acceptance (3), (12): the film moves (the detector's rectangle another)
/// → a new stream from a key frame, numbered above the old; the window's
/// new memory (`generation`) → a new stream again. The close is logged
/// with its reason.
#[tokio::test]
async fn region_moved_starts_new_stream_with_key() {
    const ID: SurfaceId = SurfaceId(6751);
    let (lines, _guard) = catch();
    let (mut st, commits, last) = hot(ID, &h264_client()).await;
    let old = last_of(&commits);
    let before = about(&lines, Level::DEBUG, ID).len();
    let (moved, last) = st.film_n(ID, MOVED, last + STEP, 2 * HOT).await;
    let frames: Vec<Vid> = moved.iter().flat_map(|c| h264s(c)).collect();
    let there: Vec<&Vid> = frames.iter().filter(|v| v.rect == MOVED).collect();
    let first = **there.first().unwrap_or_else(|| panic!("the moved film goes H.264 in {MOVED:?}: frames {frames:?}"));
    assert!(first.key && first.seq == 0 && first.stream > old.stream, "the moved region starts a new stream from a key: {first:?} after {old:?}");
    assert!(frames.iter().all(|v| v.rect == MOVED || v.stream == old.stream), "frames of the old place stay of the old stream: {frames:?}");
    let closed = since(&lines, Level::DEBUG, ID, before);
    let why = closed.iter().any(|l| l.contains("stream=") && l.contains("reason="));
    assert!(why, "debug: the old stream of {ID:?} closed, with its reason; logged: {closed:?}");

    // New memory of the window (the client gets `Size`, its decoder stays).
    let was = there.last().map_or(first, |v| **v);
    st.rig.window(ID, W, H);
    st.commit(ID, WHOLE, last + STEP).await;
    let (fresh, _) = st.h264_flowing(ID, MOVED, last + STEP * 2).await;
    assert!(fresh.key && fresh.seq == 0 && fresh.stream > was.stream, "new memory of the window starts a new stream from a key: {fresh:?} after {was:?}");
}

/// Acceptance (9): `Resend` while the stream is open → the stream closes,
/// the window goes whole without loss, the region's next commit starts a
/// new stream from a key (within a commit or two, not after 30 s: H.264
/// and the detector stay on); `broken_streams` 1; info naming the window.
#[tokio::test]
async fn resend_opens_new_stream_with_key() {
    const ID: SurfaceId = SurfaceId(6761);
    let (lines, _guard) = catch();
    let (mut st, commits, mut last) = hot(ID, &h264_client()).await;
    let old = last_of(&commits);
    st.rig.s.heard_client(&surface::ToServer::Resend { id: ID });
    let info = about(&lines, Level::INFO, ID);
    assert!(info.iter().any(|l| l.contains("stream=")), "info: a Resend broke the stream of {ID:?}, with `stream`; logged: {info:?}");
    assert_eq!(st.rig.s.broken_streams, 1, "one broken stream on the connection");
    // The client lost its copy: nothing of it is the window's.
    st.rig.wins.get_mut(&ID).unwrap().canvas.pixels.fill(0);
    let mut after = Vec::new();
    for k in 0..12 {
        last += STEP;
        st.rig.noise(ID, REGION);
        let c = st.commit(ID, REGION, last).await;
        if k == 0 {
            assert!(st.exact_outside(ID, REGION), "the commit after the Resend draws the whole window again, without loss");
        }
        assert!(jpegs(&c).is_empty(), "commit {k} after the Resend: no JPEG, H.264 stays on");
        after.push(h264s(&c));
    }
    let key = after.iter().take(3).flatten().next().copied();
    let key = key.unwrap_or_else(|| panic!("a commit or two after the Resend the region goes H.264 again: {after:?}"));
    assert!(key.key && key.seq == 0 && key.stream > old.stream, "after the Resend a new stream from a key: {key:?} after {old:?}");
    assert!(after[3..].iter().all(|v| v.len() == 1), "the detector stays on after the Resend: H.264 every commit {after:?}");
    assert!(!st.rig.s.h264_off, "one broken stream does not turn H.264 off for the connection");
}

/// Acceptance (6), (12): a `Resend` comes while a frame of the stream is
/// being encoded → the client gets that commit without its `Tile::H264`
/// (debug with `stream` and `seq`), the encoder back is destroyed off the
/// hub; the next commits start a new stream from a key.
#[tokio::test]
async fn resend_while_encoding_drops_stale_h264() {
    const ID: SurfaceId = SurfaceId(6791);
    let hub = std::thread::current().id();
    let (lines, _guard) = catch();
    let mut st = Stand::new(Some(&h264_client())).await;
    st.rig.s.h264_with(record);
    st.window(ID, W, H);
    let t0 = st.rig.t0;
    st.commit(ID, WHOLE, t0).await;
    let (old, mut last) = st.h264_flowing(ID, REGION, t0 + STEP).await;
    let drops = stages(ID).iter().filter(|(s, _)| *s == H264Stage::Drop).count();
    last += STEP;
    st.rig.noise(ID, REGION);
    let serial = st.serial(ID);
    assert!(st.rig.s.commit_at(ID, serial, vec![REGION], true, last).is_none(), "the harness: the commit goes to be encoded");
    let before = about(&lines, Level::DEBUG, ID).len();
    st.rig.s.heard_client(&surface::ToServer::Resend { id: ID });
    let (_, made, sent) = st.next(Duration::from_secs(5)).await.expect("the commit encoded within 5 s");
    assert!(!h264s(&made).is_empty(), "the harness: the commit in flight was encoded as H.264 of stream {}", old.stream);
    assert!(h264s(&sent).is_empty(), "the frame of the stream closed by the Resend does not reach the client: {:?}", h264s(&sent));
    let said = since(&lines, Level::DEBUG, ID, before);
    assert!(said.iter().any(|l| l.contains("stream=") && l.contains("seq=")), "debug: the stale frame thrown away, with `stream` and `seq`; logged: {said:?}");
    let now = until_stages(ID, H264Stage::Drop, drops + 1).await;
    assert!(now > drops, "the encoder of the closed stream, back with the frame, is destroyed");
    assert!(stages(ID).iter().all(|(_, t)| *t != hub), "no stage of the encoder on the hub's thread: {:?}", stages(ID));
    let (key, _) = st.h264_flowing(ID, REGION, last + STEP).await;
    assert!(key.key && key.seq == 0 && key.stream > old.stream, "the next frame starts a new stream from a key: {key:?} after {old:?}");
}

/// Acceptance (3): a frame that did not go to the client (`Done` with no
/// client) → the next frame starts a new stream from a key.
#[tokio::test]
async fn unsent_frame_makes_next_key() {
    const ID: SurfaceId = SurfaceId(6801);
    let (mut st, commits, mut last) = hot(ID, &h264_client()).await;
    let old = last_of(&commits);
    last += STEP;
    st.rig.noise(ID, REGION);
    let lost = st.unsent(ID, REGION, last).await;
    assert!(!h264s(&lost).is_empty(), "the harness: the frame that did not go was H.264");
    let (key, _) = st.h264_flowing(ID, REGION, last + STEP).await;
    assert!(key.key && key.seq == 0 && key.stream > old.stream, "after a frame that did not go, a new stream from a key: {key:?} after {old:?}");
}

/// A tall page: 10×16 tiles, its film 5×3 tiles of it, as in `t62c`.
const PW: u32 = 640;
const PH: u32 = 1024;
const OLD: Rect = Rect { x: 128, y: 512, w: 320, h: 192 };
const DY: u32 = 32;

/// A pixel of line `y` of the page, column `x`: dark dots on light, every
/// line its own (so a scroll is found), as in `t62c`.
fn doc(x: u32, y: u32) -> [u8; 4] {
    let mut h = (u64::from(x / 2) << 32 | u64::from(y)).wrapping_mul(0x9e37_79b9_7f4a_7c15);
    h ^= h >> 29;
    h = h.wrapping_mul(0xbf58_476d_1ce4_e5b9);
    h ^= h >> 32;
    if h % 7 == 0 { [0x20, 0x22, 0x28, 0xff] } else { [0xf4, 0xf2, 0xee, 0xff] }
}

fn show(rig: &mut Rig, id: SurfaceId, off: u32) {
    let win = rig.wins.get_mut(&id).unwrap();
    let width = win.memory.width;
    for (i, p) in win.memory.pixels_mut().as_chunks_mut::<4>().0.iter_mut().enumerate() {
        let (x, y) = (i as u32 % width, i as u32 / width);
        p.copy_from_slice(&doc(x, y + off));
    }
}

/// Acceptance (3): the page scrolls over the open region (4 commits down,
/// 4 back up, the film playing at its place on the page) and the film
/// plays on where it was: the same detector rectangle, yet the scroll
/// closed the stream — its next frame is a key of a new stream, never a
/// P frame of the old one.
#[tokio::test]
async fn scroll_over_region_closes_stream() {
    const ID: SurfaceId = SurfaceId(6811);
    let mut st = Stand::new(Some(&h264_client())).await;
    st.window(ID, PW, PH);
    show(&mut st.rig, ID, 0);
    let t0 = st.rig.t0;
    let page = Rect::new(0, 0, PW, PH);
    st.commit(ID, page, t0).await;
    let (old, mut last) = st.h264_flowing(ID, OLD, t0 + STEP).await;
    let (mut moved, mut frames) = (0, Vec::new());
    for (k, off) in [1, 2, 3, 4, 3, 2, 1, 0].into_iter().map(|n| n * DY).enumerate() {
        last += STEP;
        show(&mut st.rig, ID, off);
        st.rig.noise(ID, Rect { y: OLD.y - off, ..OLD });
        let c = st.commit(ID, page, last).await;
        moved += usize::from(c.iter().flat_map(|u| &u.tiles).any(|t| matches!(t, Tile::Moved { .. })));
        // Whether it scrolls is known once the first is encoded.
        frames.extend(h264s(&c).into_iter().filter(|_| k > 0));
    }
    assert!(moved >= 4, "the harness: the page scrolls by Tile::Moved ({moved} of 8 commits)");
    let (more, _) = st.film_n(ID, OLD, last + STEP, 2 * HOT).await;
    frames.extend(more.iter().flat_map(|c| h264s(c)));
    let first = *frames.first().unwrap_or_else(|| panic!("the film plays on in {OLD:?} after the scroll and goes H.264 again"));
    assert!(frames.iter().all(|v| v.stream != old.stream), "no frame of the old stream after the scroll over the region: {frames:?}");
    assert!(first.key && first.seq == 0 && first.stream > old.stream, "after the scroll a new stream from a key: {first:?} after {old:?}");
}

/// Acceptance (3), (4): the film paused, no commit at all; the window is
/// ticked: 150 ms on the region goes again without loss, the window still
/// woken; 3 s on the detector closes the region → the stream closes
/// (debug with the reason), its encoder destroyed off the hub, nothing
/// left to wake for; the film going on starts a new stream from a key.
#[tokio::test]
async fn paused_stream_closes_without_commits() {
    const ID: SurfaceId = SurfaceId(6821);
    let hub = std::thread::current().id();
    let (lines, _guard) = catch();
    let mut st = Stand::new(Some(&h264_client())).await;
    st.rig.s.h264_with(record);
    st.window(ID, W, H);
    let t0 = st.rig.t0;
    st.commit(ID, WHOLE, t0).await;
    let (commits, last) = st.film(ID, REGION, t0 + STEP).await;
    let old = last_of(&commits);
    let before = about(&lines, Level::DEBUG, ID).len();
    let mut again = false;
    for k in 1..=35u32 {
        let now = last + Duration::from_millis(100) * k;
        st.rig.s.tick_at(now);
        if !again && now >= last + detect::STILL {
            let (_, _, c) = st.next(Duration::from_secs(5)).await.expect("the still region drawn again on a tick");
            assert!(h264s(&c).is_empty() && jpegs(&c).is_empty() && st.rig.exact(ID), "the still region goes without loss, bit for bit");
            again = true;
        }
        if now < last + detect::CLOSE - Duration::from_millis(100) {
            assert!(st.rig.s.wake().is_some(), "{:?} into the pause the window with a live stream is still woken", now - last);
        }
    }
    assert!(st.next(Duration::from_millis(50)).await.is_none(), "the pause sends nothing more");
    assert!(until_stages(ID, H264Stage::Drop, 1).await >= 1, "3.5 s of pause: the stream's encoder is destroyed");
    assert!(stages(ID).iter().all(|(_, t)| *t != hub), "the encoder is destroyed off the hub's thread: {:?}", stages(ID));
    let closed = since(&lines, Level::DEBUG, ID, before);
    assert!(closed.iter().any(|l| l.contains("stream=") && l.contains("reason=")), "debug: the stream of {ID:?} closed, with its reason; logged: {closed:?}");
    assert!(st.rig.s.wake().is_none(), "nothing left to wake for once the stream is closed");
    let (key, _) = st.h264_flowing(ID, REGION, last + Duration::from_secs(4)).await;
    assert!(key.key && key.seq == 0 && key.stream > old.stream, "the film going on starts a new stream from a key: {key:?} after {old:?}");
}

/// Acceptance (3) «чётный — только в ключе», (1): a window of odd size,
/// its film to the right and bottom edges (the detector's rectangle odd).
/// The H.264 frame is the even rectangle inside it, the column and the row
/// left over go without loss — bit for bit on the client — and the stream
/// goes on frame by frame (the detector's rectangle is compared with the
/// detector's, not with the even one).
#[tokio::test]
async fn odd_window_edge_goes_lossless() {
    const ID: SurfaceId = SurfaceId(6851);
    const OW: u32 = 641;
    const OH: u32 = 385;
    const FILM: Rect = Rect { x: 128, y: 192, w: 513, h: 193 };
    const EVEN: Rect = Rect { x: 128, y: 192, w: 512, h: 192 };
    let mut st = Stand::new(Some(&h264_client())).await;
    st.window(ID, OW, OH);
    let t0 = st.rig.t0;
    st.commit(ID, Rect::new(0, 0, OW, OH), t0).await;
    let (commits, _) = st.film_n(ID, FILM, t0 + STEP, HOT).await;
    let lossy = st.rig.s.windows[&ID].video.lossy;
    assert_eq!(lossy, Some(FILM), "the harness: the detector holds the whole film, to the window's edges");
    let frames: Vec<Vid> = commits.iter().flat_map(|c| h264s(c)).collect();
    assert!(commits[HOT - 10..].iter().all(|c| h264s(c).len() == 1), "the odd film goes H.264 every commit: {frames:?}");
    assert!(frames.iter().all(|v| v.rect == EVEN), "the H.264 frame is the even {EVEN:?} inside {FILM:?}: {frames:?}");
    for pair in frames.windows(2) {
        assert!(pair[1].stream == pair[0].stream && pair[1].seq == pair[0].seq + 1, "one stream, not one a frame: {pair:?}");
    }
    let edge = [Rect::new(OW - 1, FILM.y, 1, FILM.h), Rect::new(FILM.x, OH - 1, FILM.w, 1)];
    assert!(edge.iter().all(|&r| st.exact_in(ID, r)), "the column and the row past the even rectangle go without loss, bit for bit");
}

/// Acceptance (7): in a commit with tiles beside the film (a square
/// animated, the window damaged whole), the `Tile::H264` is the last tile
/// of the last update (`done`).
#[tokio::test]
async fn h264_tile_is_last_in_commit() {
    const ID: SurfaceId = SurfaceId(6861);
    let mut st = Stand::new(Some(&h264_client())).await;
    st.window(ID, W, H);
    let t0 = st.rig.t0;
    st.commit(ID, WHOLE, t0).await;
    let mut with = 0;
    for k in 1..=HOT as u32 {
        st.rig.noise(ID, REGION);
        square(&mut st.rig, ID, ANIM, k as u8);
        let c = st.commit(ID, WHOLE, t0 + STEP * k).await;
        if h264s(&c).is_empty() {
            continue;
        }
        with += 1;
        assert!(c.iter().flat_map(|u| &u.tiles).filter(|t| !matches!(t, Tile::H264 { .. })).count() > 0, "the harness: tiles beside the film");
        let last = c.last().expect("updates");
        assert!(last.done && matches!(last.tiles.last(), Some(Tile::H264 { .. })), "commit {k}: Tile::H264 is the last tile of the commit");
        assert_eq!(h264s(&c).len(), 1, "commit {k}: one Tile::H264");
    }
    assert!(with >= 10, "the harness: the film went H.264 in {with} commits");
}

#[cfg(test)]
mod fail;

#[cfg(test)]
mod resend;
