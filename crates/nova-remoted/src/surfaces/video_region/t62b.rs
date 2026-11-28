// SPDX-License-Identifier: FSL-1.1-ALv2
// Copyright (c) 2026 Sergey Nemesh <snemesh@gmail.com>
//! T62b: what a video region costs on the way to the client.
//!
//! (1) A region drawn again without loss (it stood still, the JPEG failed,
//!     the client asked again) goes alone: the tile encoder forgets the
//!     region's tiles only (`Encoder::forget_rect`), not the window — on a
//!     big browser window with a small video the window is megabytes of
//!     zstd for every pause. Those bytes go through the client's pace
//!     (`Pacer::sent`), or the pace lets the next frames go after them as
//!     if the link were free.
//! (2) The region's tiles are hashed before the JPEG: a commit that did not
//!     change them makes no JPEG and feeds the detector nothing, so a
//!     paused film in a program that declares its whole window damaged
//!     every frame (SDL, games, some GTK/Qt/Electron) goes lossless after
//!     150 ms and stays so; the changed tiles are given to the detector
//!     with their bytes (at least the density threshold), so a film that
//!     changes under half of the region a frame stays JPEG and does not
//!     flip to lossless and back.
//! (3) The budget comes from the channel: on a short congestion window the
//!     quality goes down a step a frame, on a wide one up to the highest,
//!     one encoding a strip ([`video::QUALITY_STEP`]).
//!
//! The windows here are 2560×1440 at most, not 4K: the workspace's crates
//! are built without optimisation in the tests, and hashing and applying a
//! 4K window costs seconds there; 2560×1440 with a 640×384 region is the
//! same ratio of a small video to a big page.

use super::*;
use crate::{pace::Lane, video::QUALITY_STEP};
use nova_remote_link::{cert::Identity, server, Client as Far};
use nova_remote_protocol::{hello::Welcome, Answer, Auth, Hello, Peer as Who};

/// The big window and its small film, on the grid (10×6 tiles).
const BW: u32 = 2560;
const BH: u32 = 1440;
const BIG_REGION: Rect = Rect { x: 1280, y: 640, w: 640, h: 384 };
/// A commit every 16 ms: a program at 60 frames a second.
const FRAME: Duration = Duration::from_millis(16);

/// A background that is not one colour on any tile (a page of a browser):
/// a window sent whole is not a few solid rectangles.
fn page(rig: &mut Rig, id: SurfaceId) {
    let win = rig.wins.get_mut(&id).unwrap();
    let width = win.memory.width;
    for (i, p) in win.memory.pixels_mut().as_chunks_mut::<4>().0.iter_mut().enumerate() {
        let (x, y) = (i as u32 % width, i as u32 / width);
        p.copy_from_slice(&[(x ^ y) as u8, (x / 3 + y) as u8, (y / 2) as u8 ^ 0x5a, 0xff]);
    }
}

/// A solid square of colour `k` in `rect` of window `id`: an interface
/// animation (no bytes after zstd, never a film).
fn square(rig: &mut Rig, id: SurfaceId, rect: Rect, k: u8) {
    let win = rig.wins.get_mut(&id).unwrap();
    let width = win.memory.width as usize;
    let px = win.memory.pixels_mut();
    for y in rect.y as usize..(rect.y + rect.h) as usize {
        let row = &mut px[(y * width + rect.x as usize) * 4..(y * width + (rect.x + rect.w) as usize) * 4];
        row.as_chunks_mut::<4>().0.iter_mut().for_each(|p| p.copy_from_slice(&[k, k.wrapping_mul(3), 0x80, 0xff]));
    }
}

/// Commit the next serial of `id` with `damage` at `at`: its updates.
async fn commit_with(rig: &mut Rig, id: SurfaceId, damage: Vec<Rect>, at: Instant) -> Vec<SurfaceUpdate> {
    let serial = {
        let win = rig.wins.get_mut(&id).unwrap();
        win.serial += 1;
        win.serial
    };
    assert!(rig.s.commit_at(id, serial, damage, true, at).is_none(), "the harness: commit {serial} of {id:?} goes to be encoded");
    rig.encoded(Duration::from_secs(5)).await.unwrap_or_else(|| panic!("commit {serial} of {id:?} encoded within 5 s"))
}

/// Every encoding that comes within 200 ms of the last, after a first
/// within 5 s: a region drawn again with no commit (and a commit that
/// waited for it).
async fn again(rig: &mut Rig) -> Vec<SurfaceUpdate> {
    let mut all = rig.encoded(Duration::from_secs(5)).await.expect("the still region drawn again without loss, without a commit");
    while let Some(more) = rig.encoded(Duration::from_millis(200)).await {
        all.extend(more);
    }
    all
}

/// The tiles of updates outside `rect`, of any kind (pixels, solid, moved).
fn outside(updates: &[SurfaceUpdate], rect: &Rect) -> Vec<Rect> {
    updates.iter().flat_map(|u| &u.tiles).map(Tile::rect).filter(|r| !within(r, rect)).collect()
}

/// The bytes of the tiles of updates.
fn bytes(updates: &[SurfaceUpdate]) -> u64 {
    updates
        .iter()
        .flat_map(|u| &u.tiles)
        .map(|t| match t {
            Tile::Pixels { data, .. } | Tile::Jpeg { data, .. } => data.len() as u64,
            _ => 0,
        })
        .sum()
}

/// Whether a tile of any kind of updates touches `rect`.
fn any_over(updates: &[SurfaceUpdate], rect: &Rect) -> bool {
    updates.iter().flat_map(|u| &u.tiles).any(|t| crosses(&t.rect(), rect))
}

/// The big window with its page, sent whole once, and its film made hot
/// (JPEG): the time of the film's last commit.
async fn big_film(rig: &mut Rig, id: SurfaceId) -> Instant {
    rig.window(id, BW, BH);
    page(rig, id);
    let t0 = rig.t0;
    commit_with(rig, id, vec![Rect::new(0, 0, BW, BH)], t0).await;
    assert!(rig.exact(id), "the harness: the first commit gives the client the big window");
    let (commits, last) = rig.film(id, BIG_REGION, t0 + STEP).await;
    assert!(!jpegs(&commits[HOT - 1]).is_empty(), "the harness: the film of the big window goes JPEG");
    last
}

/// T62b (1): a film that stutters (a video call, a buffering video) in a
/// big window: it goes JPEG, stops for 200 ms, goes on. Each pause draws
/// the region again without loss — and only the region: no tile outside
/// it, its bytes about the region's raw pixels at most — and the client's
/// copy is the window, bit for bit. Through `tick` (the hub woke for the
/// still region) and through the next commit (no tick came between).
#[tokio::test]
async fn a_still_region_of_a_big_window_goes_again_alone() {
    const ID: SurfaceId = SurfaceId(6201);
    let mut rig = Rig::new(Some(&jpeg_client()));
    let mut last = big_film(&mut rig, ID).await;
    let raw = BIG_REGION.area() * 4;
    for pause in 0..3 {
        rig.s.tick_at(last + detect::STILL + Duration::from_millis(1));
        let redrawn = again(&mut rig).await;
        let out = outside(&redrawn, &BIG_REGION);
        let first = &out[..out.len().min(4)];
        assert!(out.is_empty(), "pause {pause}: the still region {BIG_REGION:?} went again with {} tiles outside it: {first:?}…", out.len());
        assert!(bytes(&redrawn) <= raw + raw / 8, "pause {pause}: {} B drawn again, the region's raw pixels are {raw} B", bytes(&redrawn));
        assert!(jpegs(&redrawn).is_empty(), "pause {pause}: the still region goes without loss");
        assert!(rig.exact(ID), "pause {pause}: after the region went again the client's copy is the window, bit for bit");
        // The film goes on after 200 ms, hot again in a few frames.
        let from = last + Duration::from_millis(200);
        for k in 0..8 {
            last = from + STEP * k;
            rig.noise(ID, BIG_REGION);
            let c = commit_with(&mut rig, ID, vec![BIG_REGION], last).await;
            assert!(outside(&c, &BIG_REGION).is_empty(), "pause {pause}, frame {k} after it: tiles outside the film");
        }
    }

    // A pause with no tick between: the next commit finds the region still.
    rig.noise(ID, BIG_REGION);
    let c = commit_with(&mut rig, ID, vec![BIG_REGION], last + Duration::from_millis(200)).await;
    let out = outside(&c, &BIG_REGION);
    assert!(out.is_empty(), "the commit after a pause with no tick drew {} tiles outside the region: {:?}…", out.len(), &out[..out.len().min(4)]);
    assert!(rig.exact(ID), "after it the client's copy is the window");
}

/// T62b (1), «сбой»: the JPEG encoder fails while the film of a big window
/// goes JPEG. That commit draws the region without loss — the region only,
/// not the window — and the client's copy is the window.
#[tokio::test]
async fn a_failed_jpeg_of_a_big_window_draws_the_region_alone() {
    const ID: SurfaceId = SurfaceId(6202);
    static BROKEN: std::sync::atomic::AtomicBool = std::sync::atomic::AtomicBool::new(false);
    /// Fails once the test breaks it: the region is open and went JPEG.
    fn fails_later(pixels: &[u8], stride: usize, rect: Rect, quality: u8) -> Result<Vec<u8>, String> {
        if BROKEN.load(Ordering::SeqCst) {
            return Err("the test's encoder broke".into());
        }
        jpeg::encode(pixels, stride, rect, quality)
    }
    let mut rig = Rig::new(Some(&jpeg_client()));
    rig.s.jpeg_with(fails_later);
    let mut last = big_film(&mut rig, ID).await;
    BROKEN.store(true, Ordering::SeqCst);
    let mut failed = None;
    for k in 1..=3 {
        last += STEP;
        rig.noise(ID, BIG_REGION);
        let c = commit_with(&mut rig, ID, vec![BIG_REGION], last).await;
        if jpegs(&c).is_empty() {
            failed = Some((k, c));
            break;
        }
    }
    let (k, c) = failed.expect("the harness: the broken encoder leaves the next commit without JPEG");
    let out = outside(&c, &BIG_REGION);
    assert!(out.is_empty(), "commit {k}, whose JPEG failed, drew {} tiles outside the region: {:?}…", out.len(), &out[..out.len().min(4)]);
    assert!(rig.exact(ID), "the commit whose JPEG failed leaves the client's copy the window");
}

/// A welcomed connection on this machine: the daemon's client on the
/// server's side, its connection (for the pace), and what must outlive
/// it (the server's endpoint, the far end, the client's events).
async fn client() -> (Client, quinn::Connection, (quinn::Endpoint, Far, mpsc::UnboundedReceiver<Event>)) {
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
    let conn = peer.conn.clone();
    let (events, hub) = mpsc::unbounded_channel();
    let client = Client::start(peer, 1, "test".into(), &[], &crate::sound::Source::PwRecord, events);
    (client, conn, (ep, far, hub))
}

/// The next encoding, sent to `client` (so the pace hears it): its updates
/// and the bytes the daemon counted for it.
async fn sent(rig: &mut Rig, client: &mut Client, wait: Duration) -> Option<(Vec<SurfaceUpdate>, u64)> {
    let done = loop {
        match tokio::time::timeout(wait, rig.rx.recv()).await {
            Err(_) => return None,
            Ok(event) => {
                if let Event::Encoded(done) = event.expect("the events live") {
                    break done;
                }
            }
        }
    };
    let (updates, counted) = done.updates.clone().unwrap_or_else(|e| panic!("{:?} encodes: {e}", done.id));
    let win = rig.wins.get_mut(&done.id).unwrap();
    for tile in updates.iter().flat_map(|u| &u.tiles) {
        win.canvas.apply(tile).unwrap_or_else(|e| panic!("the client applies {}: {e}", Short(tile)));
    }
    let _ = rig.s.encoded(done, Some(client));
    Some((updates, counted))
}

fn in_flight(rig: &Rig, id: SurfaceId) -> (usize, u64) {
    rig.s.pacer.as_ref().expect("the harness: a client's pace").0.pace.in_flight(Lane::Pixels(id))
}

/// T62b (1): the region drawn again goes through the client's pace: its
/// bytes are in flight until the client presents it, as a commit's are.
/// T62 sent it past the pace (`again` skipped `Pacer::sent`): the pace saw
/// a free link and let the next frames go behind megabytes.
#[tokio::test]
async fn a_region_drawn_again_is_paced() {
    const ID: SurfaceId = SurfaceId(6203);
    let (mut client, conn, _keep) = client().await;
    let mut rig = Rig::new(Some(&jpeg_client()));
    rig.s.pace(60_000, conn);
    rig.window(ID, W, H);
    let t0 = rig.t0;
    let mut last = t0;
    for k in 0..=HOT as u32 {
        last = t0 + STEP * k;
        let serial = {
            let win = rig.wins.get_mut(&ID).unwrap();
            win.serial += 1;
            win.serial
        };
        if k > 0 {
            rig.noise(ID, REGION);
        }
        let damage = if k == 0 { Rect::new(0, 0, W, H) } else { REGION };
        rig.s.paced(|p, now| p.committed(ID, serial, now));
        assert!(rig.s.commit_at(ID, serial, vec![damage], true, last).is_none(), "the harness: commit {serial} goes to be encoded");
        sent(&mut rig, &mut client, Duration::from_secs(5)).await.expect("the harness: a commit encoded within 5 s");
        rig.s.heard_client(&surface::ToServer::Presented { id: ID, serial });
    }
    assert_eq!(in_flight(&rig, ID), (0, 0), "the harness: every commit presented, nothing in flight");

    rig.s.tick_at(last + detect::STILL + Duration::from_millis(1));
    let (updates, counted) = sent(&mut rig, &mut client, Duration::from_secs(5)).await.expect("the still region drawn again within 5 s");
    let on_wire = bytes(&updates);
    assert!(on_wire > 0, "the harness: the region drawn again carries the film's pixels");
    assert!(counted >= on_wire, "the daemon counted {counted} B for {on_wire} B of tiles");
    let (frames, held) = in_flight(&rig, ID);
    assert!(
        frames >= 1 && held >= on_wire,
        "the region drawn again ({on_wire} B) is not in the client's pace: {frames} frames, {held} B in flight"
    );
}

/// T62b (2): a program that declares its whole window damaged every frame,
/// a film in it paused, an animation beside it at 60 Hz. While the region
/// does not change no JPEG is made; 150 ms after the film's last change the
/// region is drawn again without loss — the client's copy bit for bit —
/// and after that nothing of the region goes at all while it stands. When
/// the film goes on, JPEG again.
#[tokio::test]
async fn a_paused_film_in_a_window_damaged_whole_goes_lossless_and_stays() {
    const ID: SurfaceId = SurfaceId(6204);
    let whole = Rect::new(0, 0, W, H);
    let anim = Rect::new(512, 320, 64, 64);
    let mut rig = Rig::new(Some(&jpeg_client()));
    rig.window(ID, W, H);
    let t0 = rig.t0;
    commit_with(&mut rig, ID, vec![whole], t0).await;
    let mut last = t0;
    let mut tick = 0u8;
    for k in 1..=HOT as u32 {
        last = t0 + STEP * k;
        rig.noise(ID, REGION);
        tick = tick.wrapping_add(1);
        square(&mut rig, ID, anim, tick);
        let c = commit_with(&mut rig, ID, vec![whole], last).await;
        if k == HOT as u32 {
            assert!(!jpegs(&c).is_empty(), "the harness: the film of a window damaged whole goes JPEG");
        }
    }

    // Paused for a second: the animation goes on, the region stands.
    let film_last = last;
    let mut exact_at = None;
    for k in 1..=60u32 {
        let at = film_last + FRAME * k;
        tick = tick.wrapping_add(1);
        square(&mut rig, ID, anim, tick);
        let c = commit_with(&mut rig, ID, vec![whole], at).await;
        let since = at - film_last;
        assert!(jpegs(&c).is_empty(), "{since:?} into the pause: the region did not change, yet {} JPEG tiles went", jpegs(&c).len());
        match exact_at {
            None if rig.exact(ID) => exact_at = Some(since),
            None => assert!(since < detect::STILL + FRAME * 3, "{since:?} into the pause the region is still the JPEG: never drawn again without loss"),
            Some(_) => {
                assert!(!any_over(&c, &REGION), "{since:?} into the pause, the region drawn again already: its tiles went again");
                assert!(rig.exact(ID), "{since:?} into the pause the client's copy is no longer the window");
            }
        }
    }
    let exact_at = exact_at.expect("checked above");
    assert!(exact_at >= detect::STILL, "the region drawn without loss {exact_at:?} into the pause, before it stood {:?}", detect::STILL);

    // The film goes on: the region changes, JPEG again within a few frames.
    let from = film_last + FRAME * 60;
    let mut lossy = 0;
    for k in 1..=6u32 {
        rig.noise(ID, REGION);
        tick = tick.wrapping_add(1);
        square(&mut rig, ID, anim, tick);
        lossy += usize::from(!jpegs(&commit_with(&mut rig, ID, vec![whole], from + STEP * k).await).is_empty());
    }
    assert!(lossy >= 3, "the film went on in its open region: {lossy} of 6 commits as JPEG");
}

/// T62b (2): a film that changes about 40% of the region's tiles a frame
/// (a talking head on a still background) at 30 frames a second, each
/// changed tile damaged: every commit goes JPEG, none draws a tile of the
/// region without loss, and nothing is drawn again without a commit — no
/// flipping between JPEG and lossless every 150 ms.
#[tokio::test]
async fn a_film_changing_under_half_the_region_stays_jpeg() {
    const ID: SurfaceId = SurfaceId(6205);
    let mut rig = Rig::new(Some(&jpeg_client()));
    rig.window(ID, W, H);
    let t0 = rig.t0;
    commit_with(&mut rig, ID, vec![Rect::new(0, 0, W, H)], t0).await;
    let (_, mut last) = rig.film(ID, REGION, t0 + STEP).await;
    let tiles: Vec<Rect> = (0..3).flat_map(|r| (0..5).map(move |c| Rect::new(REGION.x + c * 64, REGION.y + r * 64, 64, 64))).collect();
    let mut dice: u32 = 0x2545_f491;
    for k in 0..30 {
        last += STEP;
        let mut changed = Vec::new();
        for &tile in &tiles {
            dice ^= dice << 13;
            dice ^= dice >> 17;
            dice ^= dice << 5;
            if dice % 5 < 2 {
                changed.push(tile);
            }
        }
        if changed.is_empty() {
            changed.push(tiles[k % tiles.len()]);
        }
        for &tile in &changed {
            rig.noise(ID, tile);
        }
        let n = changed.len();
        let c = commit_with(&mut rig, ID, changed, last).await;
        assert!(!jpegs(&c).is_empty(), "frame {k} ({n} of 15 tiles changed): the film went without JPEG");
        assert!(!pixels_over(&c, &REGION), "frame {k} ({n} of 15 tiles changed): tiles of the region went without loss beside its JPEG");
    }
    assert!(rig.encoded(Duration::from_millis(100)).await.is_none(), "the region was drawn again with no commit while the film went on");
}

/// T62b (3): the tests' encoder that counts its calls, encoding as the
/// daemon's does.
static COUNTED: AtomicUsize = AtomicUsize::new(0);

fn counted(pixels: &[u8], stride: usize, rect: Rect, quality: u8) -> Result<Vec<u8>, String> {
    COUNTED.fetch_add(1, Ordering::SeqCst);
    jpeg::encode(pixels, stride, rect, quality)
}

/// The quality of each commit's JPEG (one for all its strips) and the
/// encoder's calls for it, through `frames` commits of the film.
async fn qualities(rig: &mut Rig, id: SurfaceId, last: &mut Instant, frames: usize) -> Vec<u8> {
    let mut out = Vec::new();
    for k in 0..frames {
        *last += STEP;
        rig.noise(id, REGION);
        let calls = COUNTED.load(Ordering::SeqCst);
        let c = rig.commit(id, REGION, *last).await;
        let calls = COUNTED.load(Ordering::SeqCst) - calls;
        let tiles = jpegs(&c);
        assert!(calls <= 2 * tiles.len().max(1), "commit {k}: {calls} encodings for {} strips, want one (two at most) a strip", tiles.len());
        let Some(&(_, q)) = tiles.first() else { continue };
        assert!(tiles.iter().all(|&(_, t)| t == q), "commit {k}: the strips of one frame at qualities {tiles:?}, want the window's one");
        out.push(q);
    }
    out
}

/// T62b (3): the region's quality follows the channel a step a frame: a
/// congestion window of 32 KiB (a few KiB a frame: far under a JPEG of
/// noise) takes it down to the lowest one step at a time; a wide one
/// (1 GiB) takes it back up to the highest the same way.
#[tokio::test]
async fn the_quality_follows_the_channel_a_step_a_frame() {
    const ID: SurfaceId = SurfaceId(6206);
    let channel = |cwnd| crate::pace::Path { rtt: Duration::from_millis(20), min_rtt: Duration::from_millis(20), cwnd };
    let mut rig = Rig::new(Some(&jpeg_client()));
    rig.s.jpeg_with(counted);
    rig.s.path_with(channel(32 << 10));
    rig.window(ID, W, H);
    let t0 = rig.t0;
    rig.commit(ID, Rect::new(0, 0, W, H), t0).await;
    let mut last = t0;
    let down = qualities(&mut rig, ID, &mut last, 2 * HOT).await;
    assert!(down.len() >= 20, "the harness: the film goes JPEG ({} commits)", down.len());
    for pair in down.windows(2) {
        assert!(pair[1] <= pair[0], "short channel: the quality went up, {} → {} (all: {down:?})", pair[0], pair[1]);
        assert!(pair[0] - pair[1] <= QUALITY_STEP, "short channel: {} → {} in one frame, more than a step (all: {down:?})", pair[0], pair[1]);
    }
    assert_eq!(down.last().copied(), Some(jpeg::MIN_QUALITY), "32 KiB of congestion window: the quality ends at the lowest (all: {down:?})");

    rig.s.path_with(channel(1 << 30));
    let up = qualities(&mut rig, ID, &mut last, 2 * HOT).await;
    for pair in up.windows(2) {
        assert!(pair[1] >= pair[0], "wide channel: the quality went down, {} → {} (all: {up:?})", pair[0], pair[1]);
        assert!(pair[1] - pair[0] <= QUALITY_STEP, "wide channel: {} → {} in one frame, more than a step (all: {up:?})", pair[0], pair[1]);
    }
    assert_eq!(up.last().copied(), Some(jpeg::MAX_QUALITY), "1 GiB of congestion window: the quality ends at the highest (all: {up:?})");
}
