// SPDX-License-Identifier: FSL-1.1-ALv2
// Copyright (c) 2026 Sergey Nemesh <snemesh@gmail.com>
//! T55b,
//! the daemon's side. (1) A scroll a click waits for is met when the new
//! frame of the program has no `Scroll` hint of its key any more (the
//! page the Mac scrolled left the window): the click goes then, with no
//! warning. (2) What the client put in while a click was held goes to the
//! compositor in the order it came: a pointer motion before a press goes
//! before it, one after it after it, the last of each run of motions is
//! enough; a drag ends where the pointer stopped, not at the press.
//!
//! The clock is the tests' own (`Instant`s passed in): nothing waits.

use super::*;
use nova_remote_protocol::input::button;

fn scroll_hint(key: &str, serial: u32, laid: f32) -> HintW {
    HintW::Scroll { key: key.into(), axis: AxisW::Vertical, range: (0, 3), view: RECT, laid, max: 4000.0, serial, stiff: false }
}

fn rows(n: usize) -> Vec<Piece> {
    (0..n).map(|k| text(&format!("строка {k}"))).collect()
}

fn scroll_at(key: &str, offset: f32, serial: u32, frame: u64) -> Input {
    Input::ScrollAt { surface: W, key: key.into(), offset, serial, frame }
}

fn press(pressed: bool, x: f64, y: f64) -> Input {
    Input::Button { button: button::LEFT, pressed, x, y, time: 1 }
}

fn motion(seq: u32, x: f64, y: f64) -> PointerMotion {
    PointerMotion { seq, x, y, time: 1 }
}

/// The program's frame heard and met by the compositor's commit `serial`.
fn drawn(scenes: &mut Scenes, blobs: &mut Blobs, app: &mut Program, list: Vec<Piece>, hints: Option<Vec<u8>>, serial: u64, now: Instant) -> Vec<Do> {
    let (seq, bytes) = app.frame(list, hints);
    let mut dos = scenes.heard(W, &bytes, None, blobs, now);
    dos.extend(scenes.commit(W, serial, seq, now));
    dos
}

/// What `dos` hands the compositor of the client's input, in order: the
/// buttons and the pointer motions.
fn handed(dos: &[Do]) -> Vec<ToCompositor> {
    dos.iter()
        .filter_map(|d| match d {
            Do::Compositor(msg @ (ToCompositor::Input(Input::Button { .. }) | ToCompositor::Pointer(_))) => Some(msg.clone()),
            _ => None,
        })
        .collect()
}

fn buttons(dos: &[Do]) -> usize {
    handed(dos).iter().filter(|m| matches!(m, ToCompositor::Input(_))).count()
}

fn warnings(lines: &[(Level, String)]) -> Vec<&String> {
    lines.iter().filter(|(level, _)| *level == Level::WARN).map(|(_, line)| line).collect()
}

/// A window whose list `page` the client has at serial 2, scrolled by
/// the client to serial 3 from commit 5, and a click held behind it.
fn held_behind_page() -> (Scenes, Blobs, Program, Instant) {
    let t = Instant::now();
    let (mut scenes, mut blobs) = scenes();
    let mut app = welcomed(&mut scenes, &mut blobs, W, t);
    drawn(&mut scenes, &mut blobs, &mut app, rows(40), Some(hints(&[scroll_hint("page", 2, 300.0), scroll_hint("sidebar", 1, 0.0)])), 5, t);
    scenes.input(scroll_at("page", 340.0, 3, 5), t + ms(1));
    let held = scenes.input(press(true, 40.0, 50.0), t + ms(2));
    assert_eq!(buttons(&held), 0, "ScrollAt 3 is in no frame of the program: the click waits; got {}", brief(&held));
    (scenes, blobs, app, t)
}

/// (1) Settings' page coasts on the Mac, a section is clicked: the
/// program puts another page in the window, its list under another key,
/// and the old page's `Scroll` hint is gone from its frame. The scroll the
/// click waits for is of a list no longer there: the click goes with that
/// frame, at once, and no warning says a scroll was not drawn — not then,
/// not 100 ms on.
#[test]
fn click_goes_when_the_list_left_the_hints() {
    let (mut scenes, mut blobs, mut app, t) = held_behind_page();
    let new_page = hints(&[scroll_hint("page.network", 0, 0.0), scroll_hint("sidebar", 1, 0.0)]);
    let (dos, lines) = logged(|| drawn(&mut scenes, &mut blobs, &mut app, rows(30), Some(new_page), 6, t + ms(20)));
    assert_eq!(handed(&dos), vec![ToCompositor::Input(press(true, 40.0, 50.0))], "the page left the window's hints: the click goes with this frame; got {}", brief(&dos));
    assert!(warnings(&lines).is_empty(), "an ordinary section change: no warning: {lines:#?}");
    assert!(scenes.wake().is_none_or(|at| at > t + ms(20) + HOLD), "nothing is held any more: no wake for the hold: {:?}", scenes.wake());

    let (late, lines) = logged(|| scenes.tick(t + ms(200)));
    assert_eq!(buttons(&late), 0, "the click went once, not again: {}", brief(&late));
    assert!(warnings(&lines).is_empty(), "no late warning either: {lines:#?}");
    let next = scenes.input(press(false, 40.0, 50.0), t + ms(201));
    assert_eq!(buttons(&next), 1, "nothing waits: the next button goes at once; got {}", brief(&next));
}

/// (1) A frame whose hints say no `Scroll` at all (a page with no list)
/// meets the scroll the same way.
#[test]
fn click_goes_when_the_window_has_no_list_any_more() {
    let (mut scenes, mut blobs, mut app, t) = held_behind_page();
    let (dos, lines) = logged(|| drawn(&mut scenes, &mut blobs, &mut app, rows(3), Some(hints(&[])), 6, t + ms(20)));
    assert_eq!(buttons(&dos), 1, "no Scroll hint of page in the new frame: the click goes; got {}", brief(&dos));
    assert!(warnings(&lines).is_empty(), "no warning: {lines:#?}");
}

/// Guard (1): a frame that says no hints keeps the last ones (the daemon
/// keeps what it has), so the page is still there at serial 2 and the
/// click still waits; so it does behind a frame where the page is, at a
/// serial older than the scroll's.
#[test]
fn click_still_waits_while_the_list_is_there() {
    let (mut scenes, mut blobs, mut app, t) = held_behind_page();
    let dos = drawn(&mut scenes, &mut blobs, &mut app, rows(41), None, 6, t + ms(10));
    assert_eq!(buttons(&dos), 0, "a frame with no hints said keeps page at serial 2 < 3: still held; got {}", brief(&dos));
    let dos = drawn(&mut scenes, &mut blobs, &mut app, rows(42), Some(hints(&[scroll_hint("page", 2, 300.0)])), 7, t + ms(20));
    assert_eq!(buttons(&dos), 0, "page still there at serial 2: still held; got {}", brief(&dos));
    let dos = drawn(&mut scenes, &mut blobs, &mut app, rows(42), Some(hints(&[scroll_hint("page", 3, 340.0)])), 8, t + ms(30));
    assert_eq!(buttons(&dos), 1, "serial 3 drawn: the click goes; got {}", brief(&dos));
}

/// (1) The Mac's `ScrollAt` of the old page comes after the program
/// already put the new page in (its frame went, without the page's
/// hint): a click after it waits for no frame that never comes — it goes
/// with the program's next frame at the latest, without a warning.
#[test]
fn scroll_at_of_a_list_already_gone_holds_no_click_for_long() {
    let t = Instant::now();
    let (mut scenes, mut blobs) = scenes();
    let mut app = welcomed(&mut scenes, &mut blobs, W, t);
    drawn(&mut scenes, &mut blobs, &mut app, rows(40), Some(hints(&[scroll_hint("page", 2, 300.0)])), 5, t);
    drawn(&mut scenes, &mut blobs, &mut app, rows(30), Some(hints(&[scroll_hint("page.network", 0, 0.0)])), 6, t + ms(5));
    scenes.input(scroll_at("page", 360.0, 3, 5), t + ms(6));
    let mut out = scenes.input(press(true, 40.0, 50.0), t + ms(7));
    let (dos, lines) = logged(|| drawn(&mut scenes, &mut blobs, &mut app, rows(30), Some(hints(&[scroll_hint("page.network", 0, 0.0)])), 7, t + ms(20)));
    out.extend(dos);
    assert_eq!(buttons(&out), 1, "the page is in no hint of the window: the click goes by the next frame; got {}", brief(&out));
    assert!(warnings(&lines).is_empty(), "no warning: {lines:#?}");
}

/// (2) Held behind a scroll: a press, the pointer moved twice, the
/// release, moved twice more, another press, moved once. They go in that
/// order, each run of motions as its last: the motion before the second
/// press goes before it, the one after the first press after it.
#[test]
fn held_motions_keep_their_place_among_the_buttons() {
    let (mut scenes, mut blobs, mut app, t) = held_behind_page();
    let mut out = Vec::new();
    out.extend(scenes.pointer(motion(1, 41.0, 52.0)));
    out.extend(scenes.pointer(motion(2, 42.0, 54.0)));
    out.extend(scenes.input(press(false, 42.0, 54.0), t + ms(3)));
    out.extend(scenes.pointer(motion(3, 60.0, 70.0)));
    out.extend(scenes.pointer(motion(4, 80.0, 90.0)));
    out.extend(scenes.input(press(true, 80.0, 90.0), t + ms(4)));
    out.extend(scenes.pointer(motion(5, 85.0, 95.0)));
    assert!(handed(&out).is_empty(), "all of it waits behind the click: {}", brief(&out));

    let dos = drawn(&mut scenes, &mut blobs, &mut app, rows(40), Some(hints(&[scroll_hint("page", 3, 340.0)])), 6, t + ms(20));
    assert_eq!(
        handed(&dos),
        vec![
            ToCompositor::Input(press(true, 40.0, 50.0)),
            ToCompositor::Pointer(motion(2, 42.0, 54.0)),
            ToCompositor::Input(press(false, 42.0, 54.0)),
            ToCompositor::Pointer(motion(4, 80.0, 90.0)),
            ToCompositor::Input(press(true, 80.0, 90.0)),
            ToCompositor::Pointer(motion(5, 85.0, 95.0)),
        ],
        "in their order, the last motion of each run; got {}",
        brief(&dos)
    );
}

/// (2) A drag held behind a scroll: pressed at A, the pointer taken to B
/// and stopped there, the button still down. The press lands at A (it
/// carries its point) and the pointer ends at B: the compositor's last
/// word of the pointer is B, not the press's A.
#[test]
fn a_held_drag_ends_where_the_pointer_stopped() {
    let (mut scenes, mut blobs, mut app, t) = held_behind_page();
    scenes.pointer(motion(1, 40.0, 70.0));
    scenes.pointer(motion(2, 40.0, 90.0));
    let dos = drawn(&mut scenes, &mut blobs, &mut app, rows(40), Some(hints(&[scroll_hint("page", 3, 340.0)])), 6, t + ms(20));
    assert_eq!(
        handed(&dos),
        vec![ToCompositor::Input(press(true, 40.0, 50.0)), ToCompositor::Pointer(motion(2, 40.0, 90.0))],
        "the press at its point, then the pointer at B; got {}",
        brief(&dos)
    );
}

/// (2) The same order when the click goes after [`HOLD`] with no frame.
#[test]
fn held_motions_keep_their_place_after_the_hold_too() {
    let (mut scenes, _blobs, _app, t) = held_behind_page();
    scenes.pointer(motion(1, 40.0, 90.0));
    scenes.input(press(false, 40.0, 90.0), t + ms(3));
    let (late, _) = logged(|| scenes.tick(t + ms(2) + HOLD + ms(1)));
    assert_eq!(
        handed(&late),
        vec![ToCompositor::Input(press(true, 40.0, 50.0)), ToCompositor::Pointer(motion(1, 40.0, 90.0)), ToCompositor::Input(press(false, 40.0, 90.0))],
        "past the hold: the same order; got {}",
        brief(&late)
    );
}

/// Guard: a motion with nothing held goes at once, as before.
#[test]
fn a_motion_with_nothing_held_goes_at_once() {
    let t = Instant::now();
    let (mut scenes, mut blobs) = scenes();
    let mut app = welcomed(&mut scenes, &mut blobs, W, t);
    drawn(&mut scenes, &mut blobs, &mut app, rows(4), Some(hints(&[scroll_hint("page", 0, 0.0)])), 5, t);
    let dos = scenes.pointer(motion(1, 10.0, 10.0));
    assert_eq!(handed(&dos), vec![ToCompositor::Pointer(motion(1, 10.0, 10.0))]);
}
