// SPDX-License-Identifier: FSL-1.1-ALv2
// Copyright (c) 2026 Sergey Nemesh <snemesh@gmail.com>
//! T61: a new tab's screen opens in a circle here, as NovaOS
//! opens it. The server tells it as `WinStart::TabReveal{id, event,
//! ago_ms}`; this side cuts the windows' pictures with the shared circle
//! (`nova_shell_live::windows::tab_reveal`) on its own clock, from when it
//! was told: the new tab's screen inside the circle, the tab's before
//! outside it, dimming ([`Drawing::masks`], [`Drawing::places`]).
//!
//! What it is held to is the circle as NovaOS draws it before T61: the
//! growth and the point it opens from from `nova_shell_ui::TabDrop::reveal`,
//! the radius and the dimming as nova-comp's `render/tab_reveal.rs` had
//! them (written out here).

use super::*;
use nova_shell_live::windows::tab_reveal::{Circle, Cut, Side};
use nova_shell_ui::TabDrop;

/// The tab bar's window of `tabbed`.
const FRAME: RectF = RectF { x: 200.0, y: 150.0, w: 800.0, h: 500.0 };
/// Where its content is: under its title bar (`rest`'s `content`), its
/// own surface's size.
const CONTENT: RectF = RectF { x: 200.0, y: 194.0, w: 800.0, h: 456.0 };

/// nova-comp's `covering` before T61, written out.
fn old_covering(cx: f32, c: RectF) -> f32 {
    (cx - c.x).abs().max((c.x + c.w - cx).abs()).hypot(c.h) + 1.0
}

/// The circle NovaOS draws `s` seconds after the new tab (the second of
/// two) was shown: k and the point from `TabDrop::reveal`, the radius from
/// the content it covers.
fn novaos(look: &Look, s: f32) -> (f32, Circle) {
    let drop = TabDrop { from: 0, to: 1, from_id: WindowId(1), at: 10.0, shown: Some(s) };
    let (k, x) = drop.reveal(&look.theme, FRAME, 2).expect("a tab shown opens");
    (k, Circle { x, y: CONTENT.y, radius: old_covering(x, CONTENT) * k })
}

fn reveal(id: u64, event: u32, ago_ms: u32) -> WinStart {
    WinStart::TabReveal { id: WindowId(id), event, ago_ms }
}

/// The cut of surface `id`'s picture, if one cuts it.
fn cut_of(d: &Drawing, id: u64) -> Option<Cut> {
    d.masks().into_iter().find(|(s, _)| *s == SurfaceId(id)).map(|(_, c)| c)
}

fn near(a: f32, b: f32) -> bool {
    (a - b).abs() <= 0.01 + b.abs() * 1e-4
}

/// `got` is `want`'s circle on `side`.
fn assert_cut(name: &str, got: Option<Cut>, want: Circle, side: Side) {
    let got = got.unwrap_or_else(|| panic!("{name}: no circle cuts it (Drawing::masks), NovaOS's is {want:?}"));
    assert_eq!(got.side, side, "{name}: on its side of the circle");
    let c = got.circle;
    assert!(near(c.x, want.x) && near(c.y, want.y), "{name}: about ({}, {}), NovaOS's about ({}, {})", c.x, c.y, want.x, want.y);
    assert!(near(c.radius, want.radius), "{name}: radius {}, NovaOS's {}", c.radius, want.radius);
}

/// A drawing whose window 1 showed its tab drop for tab 5 and rests over
/// it, waiting for the terminal; the moment it rests.
fn dropped(look: &Look, t0: Instant) -> (Drawing, Instant) {
    let at = |ms: u64| t0 + Duration::from_millis(ms);
    let mut d = drawing(look);
    d.frame(vec![model(tabbed(1), vec![])], &SLOT, t0);
    prims(&mut d, t0);
    d.frame(vec![model(tabbed(1), vec![(3, WinStart::TabDrop { from: WindowId(1), to: WindowId(5) })])], &SLOT, at(16));
    let mut t = 16;
    while d.step(at(t)) {
        prims(&mut d, at(t));
        t += 16;
        assert!(t < 2000, "the drop comes to rest over its tab");
    }
    prims(&mut d, at(t));
    (d, at(t))
}

#[test]
fn tab_reveal_like_server() {
    let look = look(true);
    let (mut d, shown) = dropped(&look, Instant::now());
    assert!(d.masks().is_empty(), "nothing cuts the pictures before the tab is shown");
    // The server shows the tab (its terminal drew) and its screen opens.
    let starts = vec![(4, WinStart::TabShown(WindowId(5))), (5, reveal(5, 9, 0))];
    d.frame(vec![model(tabbed(5), starts)], &SLOT, shown);
    for ms in [0u64, 60, 125, 250, 375] {
        let now = shown + Duration::from_millis(ms);
        let s = ms as f32 / 1000.0;
        assert!(d.step(now), "at {ms} ms: it opens, frames run with none from the server");
        prims(&mut d, now);
        let (k, want) = novaos(&look, s);
        let name = format!("at {ms} ms (opened {k:.3})");
        assert_cut(&format!("{name}, the new tab's screen"), cut_of(&d, 5), want, Side::Inside);
        assert_cut(&format!("{name}, the screen before"), cut_of(&d, 1), want, Side::Outside);
        let places = d.places();
        let new = places.iter().position(|p| p.surface == SurfaceId(5));
        let before = places.iter().position(|p| p.surface == SurfaceId(1));
        let (Some(new), Some(before)) = (new, before) else {
            panic!("{name}: both screens are placed, the one before under the new one: {places:?}");
        };
        assert!(before < new, "{name}: the screen before is under the new one: {places:?}");
        let under = places[before];
        assert!(near(under.alpha, 1.0 - 0.6 * k), "{name}: the screen before {} opaque, NovaOS's {}", under.alpha, 1.0 - 0.6 * k);
        assert_eq!(under.rect, CONTENT, "{name}: the screen before where the content goes");
        assert_eq!(places[new].rect, CONTENT, "{name}: the new screen where it rests");
        assert_eq!(places[new].alpha, 1.0, "{name}: the new screen opaque");
    }
    // Open by 500 ms, as NovaOS's: nothing cuts, the tab before is not drawn.
    let mut t = 375;
    while d.step(shown + Duration::from_millis(t)) {
        t += 16;
        assert!(t < 2000, "it is done");
    }
    let end = shown + Duration::from_millis(t);
    prims(&mut d, end);
    assert!(t >= 500, "it opened in its half second, not sooner: {t} ms");
    assert!(d.masks().is_empty(), "open: nothing cuts the pictures: {:?}", d.masks());
    assert!(!d.places().iter().any(|p| p.surface == SurfaceId(1)), "the tab before is gone: {:?}", d.places());
    assert!(!d.step(end + Duration::from_millis(100)), "and nothing moves");
}

/// Observations T51/T31c («двойное вычитание времени»): a reveal is timed
/// from when it started, `ago_ms` before it was told; the same event told
/// again (in a later model, or under another serial) goes on as it goes.
#[test]
fn tab_reveal_told_late_goes_from_where_it_is_and_once() {
    let (look, t0) = (look(true), Instant::now());
    let at = |ms: u64| t0 + Duration::from_millis(ms);
    let mut d = drawing(&look);
    d.frame(vec![model(tabbed(5), vec![])], &SLOT, t0);
    prims(&mut d, t0);
    // Told 200 ms into it (a client that came in late, a slow link).
    d.frame(vec![model(tabbed(5), vec![(7, reveal(5, 3, 200))])], &SLOT, t0);
    assert!(d.step(at(100)));
    prims(&mut d, at(100));
    let (_, want) = novaos(&look, 0.3);
    assert_cut("told 200 ms in, 100 ms on", cut_of(&d, 5), want, Side::Inside);
    // The server tells the same event again, 300 ms in, as it came 100 ms on.
    d.frame(vec![model(tabbed(5), vec![(7, reveal(5, 3, 200)), (8, reveal(5, 3, 300))])], &SLOT, at(100));
    assert!(d.step(at(150)));
    prims(&mut d, at(150));
    let (_, want) = novaos(&look, 0.35);
    assert_cut("the same event told again: it neither starts over nor takes its time twice", cut_of(&d, 5), want, Side::Inside);
    // Told once it was over (ago past its half second): open at once.
    let mut late = drawing(&look);
    late.frame(vec![model(tabbed(5), vec![])], &SLOT, t0);
    prims(&mut late, t0);
    late.frame(vec![model(tabbed(5), vec![(2, reveal(5, 4, 600))])], &SLOT, t0);
    prims(&mut late, at(16));
    assert!(late.masks().is_empty(), "told after it was over: no circle: {:?}", late.masks());
    assert!(!late.step(at(16)), "and nothing moves");
}

/// Observations T54b («Меньше движения до первого шага»): this side
/// knows the look before the first model's starts begin; a reveal in the
/// first frame of all opens with its circle, not as with less motion.
#[test]
fn tab_reveal_in_the_first_frame_opens_with_motion() {
    let (look, t0) = (look(true), Instant::now());
    let at = |ms: u64| t0 + Duration::from_millis(ms);
    let mut d = drawing(&look);
    // No prims before it: the start comes with the very first model.
    d.frame(vec![model(tabbed(5), vec![(1, reveal(5, 1, 0))])], &SLOT, t0);
    assert!(d.step(at(16)), "it opens: a frame is asked for");
    prims(&mut d, at(100));
    let (k, want) = novaos(&look, 0.1);
    assert!(k > 0.0 && k < 1.0);
    assert_cut("the first frame's reveal, 100 ms on", cut_of(&d, 5), want, Side::Inside);
}

/// With less motion NovaOS shows the new tab's screen at once.
#[test]
fn tab_reveal_with_less_motion_shows_at_once() {
    let (look, t0) = (look(false), Instant::now());
    let at = |ms: u64| t0 + Duration::from_millis(ms);
    let mut d = drawing(&look);
    d.frame(vec![model(tabbed(1), vec![])], &SLOT, t0);
    prims(&mut d, t0);
    let starts = vec![(4, WinStart::TabShown(WindowId(5))), (5, reveal(5, 2, 0))];
    d.frame(vec![model(tabbed(5), starts)], &SLOT, at(16));
    prims(&mut d, at(16));
    assert!(d.masks().is_empty(), "no circle: {:?}", d.masks());
    assert!(!d.places().iter().any(|p| p.surface == SurfaceId(1)), "the tab before is not drawn: {:?}", d.places());
    assert!(!d.step(at(32)), "nothing moves");
}

/// What the server did not tell does not open: a server that does not
/// tell the reveal (`Draws.tab_reveal` off) shows the tab with no circle,
/// as before; a reveal of a window this side does not have draws nothing.
#[test]
fn tab_reveal_only_as_told_and_only_of_a_window_here() {
    let (look, t0) = (look(true), Instant::now());
    let at = |ms: u64| t0 + Duration::from_millis(ms);
    let (mut d, shown) = dropped(&look, t0);
    d.frame(vec![model(tabbed(5), vec![(4, WinStart::TabShown(WindowId(5)))])], &SLOT, shown);
    d.step(shown + Duration::from_millis(100));
    prims(&mut d, shown + Duration::from_millis(100));
    assert!(d.masks().is_empty(), "shown with no reveal told: no circle, as before T61: {:?}", d.masks());

    let mut other = drawing(&look);
    other.frame(vec![model(tabbed(5), vec![])], &SLOT, t0);
    prims(&mut other, t0);
    other.frame(vec![model(tabbed(5), vec![(2, reveal(42, 5, 0))])], &SLOT, at(16));
    prims(&mut other, at(50));
    assert!(other.masks().is_empty(), "a window not here: nothing cut: {:?}", other.masks());
    assert!(!other.step(at(66)), "and nothing moves");

    // A window here with no tabs (its tab bar gone meanwhile): nothing to open from.
    let mut bare = drawing(&look);
    let alone = vec![rest(5, FRAME, true)];
    bare.frame(vec![model(alone.clone(), vec![])], &SLOT, t0);
    prims(&mut bare, t0);
    bare.frame(vec![model(alone, vec![(2, reveal(5, 6, 0))])], &SLOT, at(16));
    prims(&mut bare, at(50));
    assert!(bare.masks().is_empty(), "no tabs: nothing cut: {:?}", bare.masks());
}
