// SPDX-License-Identifier: FSL-1.1-ALv2
// Copyright (c) 2026 Sergey Nemesh <snemesh@gmail.com>
//! T55: a
//! list the Mac scrolled itself, on the daemon. (1) The client's
//! `Input::ScrollAt` goes to the window's program as `ToApp::Scrolled`,
//! the client's frame number (`AppFrame.serial`) put as the program's own
//! (`Frame.seq`, T38c), 0 when not known. (2) A mouse button waits while a
//! `ScrollAt` is not yet in a frame of the program (its `Scroll` hint for
//! that key says a `serial` at least as new); after 100 ms it goes as it
//! is, with a warning that names the window, the key and the serial.
//! (3) A click after a scroll hits the row the Mac showed under it.
//!
//! The hub hands every client input to [`Scenes::input`] and does what it
//! says; the clock is the tests' own (`Instant`s passed in).

use super::*;
use nova_remote_protocol::input::button;

/// One row of the fake list, in points.
const ROW: f32 = 20.0;

fn scroll_hint(key: &str, serial: u32, laid: f32) -> Vec<u8> {
    hints(&[HintW::Scroll { key: key.into(), axis: AxisW::Vertical, range: (0, 40), view: RECT, laid, max: 4000.0, serial, stiff: false }])
}

fn rows(n: usize) -> Vec<Piece> {
    (0..n).map(|k| text(&format!("строка {k}"))).collect()
}

fn scroll_at(key: &str, offset: f32, serial: u32, frame: u64) -> Input {
    Input::ScrollAt { surface: W, key: key.into(), offset, serial, frame }
}

fn press(pressed: bool, y: f64) -> Input {
    Input::Button { button: button::LEFT, pressed, x: 40.0, y, time: 1 }
}

/// The program's frame heard and met by the compositor's commit `serial`.
fn drawn(scenes: &mut Scenes, blobs: &mut Blobs, app: &mut Program, list: Vec<Piece>, hints: Option<Vec<u8>>, serial: u64, now: Instant) -> Vec<Do> {
    let (seq, bytes) = app.frame(list, hints);
    let mut dos = scenes.heard(W, &bytes, None, blobs, now);
    dos.extend(scenes.commit(W, serial, seq, now));
    dos
}

/// The inputs `dos` lets through to the compositor.
fn inputs(dos: &[Do]) -> Vec<Input> {
    dos.iter()
        .filter_map(|d| match d {
            Do::Compositor(ToCompositor::Input(input)) => Some(input.clone()),
            _ => None,
        })
        .collect()
}

fn buttons(dos: &[Do]) -> Vec<Input> {
    inputs(dos).into_iter().filter(|i| matches!(i, Input::Button { .. })).collect()
}

/// The `Scrolled`s `dos` tells window `W`'s program: key, offset, serial, frame.
fn scrolled(dos: &[Do]) -> Vec<(String, f32, u32, u32)> {
    told(dos)
        .into_iter()
        .filter_map(|(id, msg)| match msg {
            ToApp::Scrolled { key, offset, serial, frame } if id == W => Some((key, offset, serial, frame)),
            _ => None,
        })
        .collect()
}

/// (1) `ScrollAt` becomes `Scrolled` of the same key, offset and serial;
/// its frame is the program's number of the frame the client had under
/// that serial: frames 1 and 2 went as commits 5 and 6.
#[test]
fn scroll_at_becomes_scrolled() {
    let t = Instant::now();
    let (mut scenes, mut blobs) = scenes();
    let mut app = welcomed(&mut scenes, &mut blobs, W, t);
    let mut mac = Mac::default();
    mac.take_all(&sent(&drawn(&mut scenes, &mut blobs, &mut app, rows(10), Some(scroll_hint("files", 0, 0.0)), 5, t)));
    mac.take_all(&sent(&drawn(&mut scenes, &mut blobs, &mut app, rows(11), Some(scroll_hint("files", 0, 0.0)), 6, t)));
    assert_eq!(mac.serial, 6, "the client has commit 6");

    let dos = scenes.input(scroll_at("files", 120.5, 1, 5), t);
    assert_eq!(scrolled(&dos), vec![("files".to_string(), 120.5, 1, 1)], "scrolled from commit 5: the program's frame 1; got {}", brief(&dos));
    let dos = scenes.input(scroll_at("files", 240.0, 2, 6), t);
    assert_eq!(scrolled(&dos), vec![("files".to_string(), 240.0, 2, 2)], "from commit 6: frame 2, not the last frame sent by chance; got {}", brief(&dos));
    let dos = scenes.input(scroll_at("files", 260.0, 3, 0), t);
    assert_eq!(scrolled(&dos), vec![("files".to_string(), 260.0, 3, 0)], "an older client says no frame: 0, not known; got {}", brief(&dos));
    let dos = scenes.input(scroll_at("files", 280.0, 4, 999), t);
    assert_eq!(scrolled(&dos), vec![("files".to_string(), 280.0, 4, 0)], "a commit the client was never sent: 0, not known; got {}", brief(&dos));
}

/// (1) A `ScrollAt` of a window that is no scene reaches no program, with a warning.
#[test]
fn scroll_at_of_no_scene_is_dropped_with_warn() {
    let t = Instant::now();
    let (mut scenes, _blobs) = scenes();
    let (dos, lines) = logged(|| scenes.input(scroll_at("files", 10.0, 1, 5), t));
    assert!(told(&dos).is_empty(), "no scene, no program to tell: {}", brief(&dos));
    let warned: Vec<&String> = lines.iter().filter(|(level, _)| *level == Level::WARN).map(|(_, line)| line).collect();
    assert!(warned.iter().any(|l| l.contains(&W.0.to_string())), "a warning names the window {}: {lines:#?}", W.0);
}

/// (2) A press and its release after a `ScrollAt` wait for the program's
/// frame whose `Scroll` hint of that key says the serial: not an older
/// serial, not another key's. Then both go, in their order, and the next
/// click goes at once.
#[test]
fn click_held_until_serial() {
    let t = Instant::now();
    let (mut scenes, mut blobs) = scenes();
    let mut app = welcomed(&mut scenes, &mut blobs, W, t);
    drawn(&mut scenes, &mut blobs, &mut app, rows(40), Some(scroll_hint("files", 2, 0.0)), 5, t);
    scenes.input(scroll_at("files", 200.0, 3, 5), t);

    let mut out = scenes.input(press(true, 50.0), t + ms(2));
    out.extend(scenes.input(press(false, 50.0), t + ms(3)));
    assert!(buttons(&out).is_empty(), "ScrollAt 3 is in no frame of the program: the click waits; got {}", brief(&out));
    let wake = scenes.wake();
    assert!(wake.is_some_and(|at| at <= t + ms(2) + ms(100)), "the hub is woken by the 100 ms of the held click at the latest: {wake:?}");

    let dos = drawn(&mut scenes, &mut blobs, &mut app, rows(40), Some(scroll_hint("files", 2, 0.0)), 6, t + ms(10));
    assert!(buttons(&dos).is_empty(), "a frame with serial 2 < 3: still held; got {}", brief(&dos));
    let other = hints(&[
        HintW::Scroll { key: "sidebar".into(), axis: AxisW::Vertical, range: (0, 4), view: RECT, laid: 0.0, max: 100.0, serial: 9, stiff: false },
        HintW::Scroll { key: "files".into(), axis: AxisW::Vertical, range: (0, 40), view: RECT, laid: 0.0, max: 4000.0, serial: 2, stiff: false },
    ]);
    let dos = drawn(&mut scenes, &mut blobs, &mut app, rows(40), Some(other), 7, t + ms(20));
    assert!(buttons(&dos).is_empty(), "serial 9 of another list: still held; got {}", brief(&dos));

    let dos = drawn(&mut scenes, &mut blobs, &mut app, rows(40), Some(scroll_hint("files", 3, 200.0)), 8, t + ms(30));
    assert_eq!(buttons(&dos), vec![press(true, 50.0), press(false, 50.0)], "the frame of serial 3 lets the press and the release go, in order: {}", brief(&dos));

    let dos = scenes.input(press(true, 70.0), t + ms(40));
    assert_eq!(buttons(&dos), vec![press(true, 70.0)], "every ScrollAt is in a frame: the next click goes at once");
}

/// (2) The program never draws the serial: after 100 ms the click goes as
/// it is, with a warning naming the window, the key and the serial.
#[test]
fn click_released_after_100ms_with_warn() {
    let t = Instant::now();
    let (mut scenes, mut blobs) = scenes();
    let mut app = welcomed(&mut scenes, &mut blobs, W, t);
    drawn(&mut scenes, &mut blobs, &mut app, rows(40), Some(scroll_hint("t55.list", 36, 0.0)), 5, t);
    scenes.input(scroll_at("t55.list", 300.0, 37, 5), t);
    let held = scenes.input(press(true, 50.0), t);
    assert!(buttons(&held).is_empty(), "held: {}", brief(&held));

    let early = scenes.tick(t + ms(99));
    assert!(buttons(&early).is_empty(), "99 ms: still held; got {}", brief(&early));
    let (late, lines) = logged(|| scenes.tick(t + ms(101)));
    assert_eq!(buttons(&late), vec![press(true, 50.0)], "past 100 ms the click goes as it is: {}", brief(&late));
    let warned: Vec<&String> = lines.iter().filter(|(level, _)| *level == Level::WARN).map(|(_, line)| line).collect();
    assert!(
        warned.iter().any(|l| l.contains(&W.0.to_string()) && l.contains("t55.list") && l.contains("37")),
        "a warning names the window {}, the key and the serial 37: {lines:#?}",
        W.0
    );
}

/// Guard: no `ScrollAt` waits, so a click and a key go at once, as before T55.
#[test]
fn input_without_scroll_goes_at_once() {
    let t = Instant::now();
    let (mut scenes, mut blobs) = scenes();
    let mut app = welcomed(&mut scenes, &mut blobs, W, t);
    drawn(&mut scenes, &mut blobs, &mut app, rows(4), Some(scroll_hint("files", 0, 0.0)), 5, t);
    let click = press(true, 10.0);
    assert_eq!(inputs(&scenes.input(click.clone(), t)), vec![click], "a click with no scroll pending");
    let key = Input::Key { key: nova_remote_protocol::Key(30), pressed: true, time: 2 };
    assert_eq!(inputs(&scenes.input(key.clone(), t)), vec![key], "a key");
}

/// The fake program of (3): its rows of [`ROW`] points, the offset it
/// lays them at, the last `Scrolled` it took; the compositor hands it the
/// clicks the daemon lets through, and it finds the row under each.
struct Rows {
    app: Program,
    offset: f32,
    serial: u32,
    hits: Vec<u32>,
}

impl Rows {
    /// What the daemon said, in its order: a `Scrolled` moves the list,
    /// a press lands on the row under it now.
    fn hear(&mut self, dos: &[Do]) {
        for d in dos {
            match d {
                Do::App(id, ToApp::Scrolled { offset, serial, .. }) if *id == W => {
                    self.offset = *offset;
                    self.serial = *serial;
                }
                Do::Compositor(ToCompositor::Input(Input::Button { pressed: true, y, .. })) => {
                    self.hits.push(((*y as f32 + self.offset) / ROW) as u32);
                }
                _ => {}
            }
        }
    }
}

/// (3) The Mac scrolled the list to 200 and clicked at 50: the row it
/// showed there is 12. The program lays the list at 200 only once its
/// `Scrolled` came; the click reaches it after that, on row 12, not on
/// row 2 of the list the program still showed.
#[test]
fn click_hits_visible_row() {
    let t = Instant::now();
    let (mut scenes, mut blobs) = scenes();
    let app = welcomed(&mut scenes, &mut blobs, W, t);
    let mut prog = Rows { app, offset: 0.0, serial: 0, hits: Vec::new() };
    let mut mac = Mac::default();
    let dos = drawn(&mut scenes, &mut blobs, &mut prog.app, rows(60), Some(scroll_hint("files", 0, 0.0)), 5, t);
    mac.take_all(&sent(&dos));
    prog.hear(&dos);

    let (mac_offset, y) = (200.0, 50.0);
    let shown = ((y as f32 + mac_offset) / ROW) as u32;
    prog.hear(&scenes.input(scroll_at("files", mac_offset, 1, mac.serial), t + ms(1)));
    prog.hear(&scenes.input(press(true, y), t + ms(2)));
    prog.hear(&scenes.input(press(false, y), t + ms(3)));

    // The program draws what it took.
    let hint = scroll_hint("files", prog.serial, prog.offset);
    let dos = drawn(&mut scenes, &mut blobs, &mut prog.app, rows(60), Some(hint), 6, t + ms(16));
    prog.hear(&dos);
    prog.hear(&scenes.tick(t + ms(200)));
    assert_eq!(prog.hits, vec![shown], "the click lands on row {shown}, the one the Mac showed under it");
}
