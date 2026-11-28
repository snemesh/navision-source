// SPDX-License-Identifier: FSL-1.1-ALv2
// Copyright (c) 2026 Sergey Nemesh <snemesh@gmail.com>
//! T44: a program's message counted before it is read, the pace of a
//! scene window, a new compositor, and pictures in a turn's `leaving`.

use super::*;

// ---- a program's message counted before it is read ----

/// The CBOR of a program's frame whose `Delta.middle` is one element
/// holding `n` nulls: valid CBOR that reads, without a count, as a piece
/// of no kind the daemon knows (`Lenient::Unknown`, a placeholder).
fn nulls_in_the_middle(seq: u32, n: u32) -> Vec<u8> {
    let frame = ToDaemon::Frame { seq, epoch: PROGRAM_EPOCH, body: Delta { front: 0, back: 0, middle: vec![Lenient::Unknown] }, hints: None, size: None, scale: None, motion: None };
    let bytes = wire::encode(&frame).unwrap();
    // "middle" (a text of 6), then its array of one null.
    let key = [&[0x66][..], b"middle", &[0x81, 0xf6]].concat();
    let at = bytes.windows(key.len()).position(|w| w == key).expect("the frame's middle") + key.len() - 1;
    let mut nulls = vec![0x9a];
    nulls.extend(n.to_be_bytes());
    nulls.resize(nulls.len() + n as usize, 0xf6);
    [&bytes[..at], &nulls[..], &bytes[at + 1..]].concat()
}

#[test]
fn a_middle_over_the_element_limit_is_gone_unread() {
    let small = nulls_in_the_middle(1, 3);
    match wire::decode::<ToDaemon>(&small) {
        Ok(ToDaemon::Frame { body, .. }) => assert_eq!(body.middle, vec![Lenient::Unknown], "the test's CBOR reads as a placeholder"),
        other => panic!("the test's frame does not read: {other:?}"),
    }
    let n = u32::try_from(MAX_ELEMENTS).unwrap() + 1;
    let bytes = nulls_in_the_middle(1, n);
    assert!(bytes.len() < wire::MAX_FRAME, "it fits one message");

    let t = Instant::now();
    let (mut scenes, mut blobs) = scenes();
    welcomed(&mut scenes, &mut blobs, W, t);
    let (dos, lines) = logged(|| scenes.heard(W, &bytes, None, &mut blobs, t));
    assert!(told(&dos).contains(&(W, ToApp::Gone)), "a middle of {n} CBOR items: Gone, got {}", brief(&dos));
    let warned: Vec<&String> = lines.iter().filter(|(level, _)| *level == Level::WARN).map(|(_, line)| line).collect();
    assert!(warned.iter().any(|l| l.contains(&MAX_ELEMENTS.to_string())), "a warning says the limit it is over: {lines:#?}");
    let dos = scenes.commit(W, 2, 1, t);
    assert!(sent(&dos).is_empty(), "nothing of it reaches the client: {}", brief(&dos));
}

/// The hints of a frame are a list of numbers on the program's socket
/// (`Option<Vec<u8>>`, no `serde_bytes`): counted with the message, each
/// byte would be an item. A frame with 4.6 MB of real hints (a few
/// thousand items as hints) and a small middle goes on. Hints are not cut
/// between parts (the client takes them from the last part that has some),
/// so this frame's part with its hints is over `BATCH_BYTES` (4 MiB, as
/// many as `MAX_ELEMENTS`): a part may be, within `wire::MAX_FRAME`.
#[test]
fn big_hints_are_counted_apart_from_the_middle() {
    let many: Vec<HintW> = (0..70).map(|k| scroll(&format!("{k:02}{}", "k".repeat(65_534)), (0, 1))).collect();
    let h = hints(&many);
    assert!(h.len() as u64 > MAX_ELEMENTS, "more bytes of hints than items allowed: {}", h.len());
    let mut app = Program::new();
    let (seq, bytes) = app.frame(vec![text("a")], Some(h.clone()));
    assert!(apps::elements(&bytes).is_some_and(|n| n > MAX_ELEMENTS), "counted as a whole, the message is over the limit");
    assert!(bytes.len() < wire::MAX_FRAME);

    let t = Instant::now();
    let (mut scenes, mut blobs) = scenes();
    let mut dos = scenes.open(W, t);
    dos.extend(scenes.heard(W, &Program::hello(), None, &mut blobs, t));
    dos.extend(scenes.heard(W, &bytes, None, &mut blobs, t));
    dos.extend(scenes.commit(W, 3, seq, t));
    assert!(!told(&dos).contains(&(W, ToApp::Gone)), "real hints do not end the scene: {}", brief(&dos));
    let frames = sent(&dos);
    let got = frames.iter().rev().find_map(|(f, _)| f.hints.clone());
    assert_eq!(got.map(|h| h.len()), Some(70), "the frame goes with its 70 hints: {}", brief(&dos));
}

// ---- (5) Allow of a scene window, at most 60 Hz ----

/// A scene window on a Mac of 120 Hz that draws as soon as it may and is
/// shown at once: its `up_to` grows at most once a 60th of a second, from
/// the window's own serial, never twice to the same, and the hub is told
/// when to look again.
#[test]
fn scene_allow_at_most_60hz() {
    let t0 = Instant::now();
    let mut scenes = Scenes::new(120_000, HintKinds::ALL);
    let mut blobs = Blobs::default();
    let mut app = welcomed(&mut scenes, &mut blobs, W, t0);
    // The compositor's count of the window, far from 0.
    let mut last = 1000;
    let mut up_to: Option<u64> = None;
    let mut grown = Vec::new();
    for k in 0..=1000 {
        let now = t0 + ms(k);
        let mut dos = Vec::new();
        if k == 0 || up_to.is_some_and(|u| u > last) {
            last += 1;
            let (seq, bytes) = app.frame(vec![text(&k.to_string())], None);
            dos.extend(scenes.heard(W, &bytes, None, &mut blobs, now));
            dos.extend(scenes.commit(W, last, seq, now));
            assert!(sent(&dos).iter().any(|(f, _)| f.serial == last), "at {k} ms: commit {last} goes: {}", brief(&dos));
            dos.extend(scenes.client(&ToServer::Presented { id: W, serial: last }, now));
        }
        dos.extend(scenes.tick(now));
        for (id, u) in allows(&dos) {
            assert_eq!(id, W);
            assert!(up_to.is_none_or(|p| u > p), "at {k} ms: Allow up to {u} after {up_to:?}: it only grows, never said twice");
            up_to = Some(u);
            grown.push((k, u));
        }
        if up_to.is_some_and(|u| u <= last) {
            let at = scenes.wake().unwrap_or_else(|| panic!("at {k} ms the window waits for its beat, and the hub is not told when"));
            assert!(at <= now + ms(17), "at {k} ms: the next beat by {:?}", at.saturating_duration_since(now));
        }
    }
    assert_eq!(grown.first(), Some(&(0, 1002)), "the first commit (1001) is allowed its next at once: {:?}", &grown[..grown.len().min(3)]);
    let n = grown.len();
    assert!(n <= 61, "{n} Allows in a second at 120 Hz: at most 60 Hz");
    assert!(n >= 55, "{n} Allows in a second: the window draws at 60 Hz");
    let close: Vec<_> = grown.windows(2).filter(|w| w[1].0 - w[0].0 < 16).collect();
    assert!(close.is_empty(), "Allows less than a 60th of a second apart: {close:?}");
}

// ---- (6) a new connection of the compositor wipes the scenes ----

#[test]
fn comp_reconnect_wipes_scenes() {
    let t = Instant::now();
    let mut scenes = Scenes::new(60_000, HintKinds::ALL);
    let mut blobs = Blobs::with_budget(1024);
    let mut app = welcomed(&mut scenes, &mut blobs, W, t);
    let pixels = [9_u8; 8 * 8 * 4];
    let pic = BlobId::of(&pixels);
    let bitmap_msg = wire::encode(&ToDaemon::Bitmap { id: 5, w: 8, h: 8 }).unwrap();
    scenes.heard(W, &bitmap_msg, Some(sealed(8, 8, 9)), &mut blobs, t);
    let (seq, bytes) = app.frame(vec![bitmap(5, 8, 8), text("снимок")], None);
    scenes.heard(W, &bytes, None, &mut blobs, t);
    let frames = sent(&scenes.commit(W, 30, seq, t));
    let Some(AppBody::Whole(list)) = frames.first().map(|(f, _)| f.body.clone()) else { panic!("the first frame, whole") };
    assert!(
        list.iter().any(|p| matches!(p, Lenient::Known(Piece::Bitmap { bitmap, .. }) if bitmap.blob == pic)),
        "the bitmap goes by the hash of its pixels"
    );
    for k in 1..=4 {
        blobs.put(BlobId([k; 32]), vec![k; 256]);
    }
    assert!(blobs.has(&pic), "pinned while the scene shows it");

    // Left half-way: a frame without its commit, a commit without its frame.
    let (old_seq, old_frame) = app.frame(vec![text("ещё")], None);
    scenes.heard(W, &old_frame, None, &mut blobs, t);
    let waiting = old_seq + 1;
    scenes.commit(W, 100, waiting, t);

    scenes.clear(&mut blobs);
    blobs.put(BlobId([5; 32]), vec![5; 256]);
    assert!(!blobs.has(&pic), "its pins let go: the bitmap gives way to new ones");
    let (dos, lines) = logged(|| scenes.heard(W, &old_frame, None, &mut blobs, t));
    assert!(sent(&dos).is_empty(), "the old program's frame goes nowhere: {}", brief(&dos));
    assert!(lines.iter().any(|(level, _)| *level == Level::WARN), "and is warned of: {lines:#?}");

    // The new compositor names the same id a scene: nothing of the old.
    let mut fresh = welcomed(&mut scenes, &mut blobs, W, t);
    let mut mac = Mac::default();
    for serial in 1..=u64::from(waiting) {
        let (seq, bytes) = fresh.frame(vec![text(&format!("новый {serial}"))], None);
        let dos = scenes.heard(W, &bytes, None, &mut blobs, t);
        assert!(sent(&dos).is_empty(), "frame {seq} of the new program waits for its own commit, not the old commit 100: {}", brief(&dos));
        let frames = sent(&scenes.commit(W, serial, seq, t));
        assert!(!frames.is_empty() && frames.iter().all(|(f, _)| f.serial == serial), "frame {seq} with its commit {serial}");
        if serial == 1 {
            assert!(is_whole(&frames[0].0), "the new scene's first frame is whole");
        }
        mac.take_all(&frames);
    }
    assert_eq!(mac.list, fresh.known());
}

/// The hub's own text (as `feed.rs` reads it for `blob_fds`): the
/// scenes are wiped where a new connection to the compositor is made.
#[test]
fn comp_reconnect_wipes_scenes_in_the_hub() {
    let code = hub_code();
    let at = code.find("fn ensure_feed").expect("the hub connects to the compositor in ensure_feed");
    let body = &code[at..];
    let ok = body.find("Ok(feed) =>").expect("its Ok arm");
    let arm = &body[ok..ok + body[ok..].find("Err(err) =>").expect("its Err arm")];
    assert!(arm.contains("scenes") && arm.contains("clear("), "a new compositor connection wipes the scenes: {arm}");
}

/// This daemon takes programs' scenes: every `Attached` the hub sends the
/// compositor says `scenes: true` (the compositor sends `Scene` only to
/// a daemon that said it).
#[test]
fn the_daemon_says_it_takes_scenes() {
    let code = hub_code();
    let said: Vec<&str> = code.match_indices("ToCompositor::Attached {").map(|(at, _)| &code[at..at + code[at..].find(';').unwrap()]).collect();
    assert!(!said.is_empty(), "the hub says Attached");
    for attached in said {
        assert!(attached.contains("scenes: true"), "the daemon says it takes scenes: {attached}");
    }
}

fn hub_code() -> &'static str {
    let hub = include_str!("../../hub.rs");
    &hub[..hub.find("#[cfg(test)]").expect("the hub's tests")]
}

// ---- added by the coordinator (T39): pictures in `Hint::Turn.leaving` ----

#[derive(Deserialize)]
enum OutHint {
    Turn { leaving: Vec<OutLeaving> },
}

#[derive(Deserialize)]
enum OutLeaving {
    Prim(serde::de::IgnoredAny),
    Bitmap { bitmap: BitmapRef },
}

/// The old page of a Settings turn shows a picture (by the program's own
/// number, as the frame does): the client gets it in `leaving` as it gets
/// it in the frame, by the hash of its pixels — not left out with a
/// warning. `leaving` is `Vec<Lenient<Piece>>`, as the frame's body
/// (coordinator, T44): it needs `Hint::Turn` changed in nova-paint and
/// the client's motion/turn.rs, outside T44's files — T44b.
#[test]
fn turn_leaving_pictures_go_as_in_the_frame() {
    let mut apps = Apps::default();
    let mut blobs = Blobs::default();
    apps.open(W, HintKinds::ALL);
    let hello = ToDaemon::Hello { app: "nova-settings-app".into(), build: "t44".into(), version: VERSION };
    assert!(matches!(apps.heard(W, hello, None, &mut blobs), Heard::Say(ToApp::Welcome { .. })));
    let pixels = [7_u8; 8 * 8 * 4];
    assert_eq!(apps.heard(W, ToDaemon::Bitmap { id: 5, w: 8, h: 8 }, Some(sealed(8, 8, 7)), &mut blobs), Heard::Nothing);
    let leaving = vec![
        PieceW::Prim(PrimW::Text { pos: (8.0, 20.0), text: "Обои".into(), style: style() }),
        PieceW::Bitmap { rect: RECT, bitmap: BitmapRef { width: 8, height: 8, blob: local(5) }, src: None },
    ];
    let turn = HintW::Turn { event: 1, ago_ms: 0, page: (0, 2), area: RECT, side: 1.0, leaving };
    let frame = ToDaemon::Frame { seq: 1, epoch: 1, body: diff(&[], &[bitmap(5, 8, 8), text("Экран")]), hints: Some(wire::encode(&vec![turn]).unwrap()), size: None, scale: None, motion: None };
    let (heard, lines) = logged(|| apps.heard(W, frame, None, &mut blobs));
    let Heard::Frame(checked) = heard else { panic!("the frame is taken: {heard:?}") };
    let in_frame: Vec<BitmapRef> = checked
        .body
        .middle
        .iter()
        .filter_map(|p| match p {
            Lenient::Known(Piece::Bitmap { bitmap, .. }) => Some(*bitmap),
            _ => None,
        })
        .collect();
    assert_eq!(in_frame, [BitmapRef { width: 8, height: 8, blob: BlobId::of(&pixels) }], "in the frame: by its hash");
    let out: Vec<OutHint> = wire::decode(&checked.hints.expect("the frame's hints")).expect("the checked hints: the Turn, its leaving prims and pictures");
    let [OutHint::Turn { leaving }] = &out[..] else { panic!("the Turn goes to the client, got {} hints", out.len()) };
    assert_eq!(leaving.len(), 2, "the old page's text and its picture, in their places");
    let pictures: Vec<BitmapRef> = leaving
        .iter()
        .filter_map(|l| match l {
            OutLeaving::Bitmap { bitmap } => Some(*bitmap),
            OutLeaving::Prim(_) => None,
        })
        .collect();
    assert_eq!(pictures, in_frame, "in leaving as in the frame");
    let warned: Vec<&String> = lines.iter().filter(|(level, _)| *level == Level::WARN).map(|(_, l)| l).collect();
    assert!(warned.iter().all(|l| !l.contains("Bitmap")), "the picture is not left out: {warned:#?}");
}
