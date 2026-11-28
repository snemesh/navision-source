// SPDX-License-Identifier: FSL-1.1-ALv2
// Copyright (c) 2026 Sergey Nemesh <snemesh@gmail.com>
//! T52: a window NovaOS gives another size morphs here as the compositor
//! morphs it (`nova-comp/src/render/windows.rs`, `picture_elements`): its
//! frame springs from where it was to its new one, its picture of the old
//! size drawn stretched to that frame, and once its app has drawn the new
//! size, that fades in over it (`nova_shell_live::windows`'
//! `morph_pictures`). The old picture is the texture the app keeps of the
//! old size ([`old_size`]); the new one is the window's own. With no
//! texture of it here the window morphs as before T52, its pixels stretched.

use super::*;
use nova_shell_live::windows::Shot;

const SMALL: RectF = RectF { x: 200.0, y: 150.0, w: 600.0, h: 400.0 };
const BIG: RectF = RectF { x: 0.0, y: 32.0, w: 1280.0, h: 768.0 };
const S: SurfaceId = SurfaceId(1);

/// Window 1 with its frame at `frame` and its pixels of size `pixels`.
fn sized(frame: RectF, pixels: (f32, f32)) -> RestWindow {
    let mut w = rest(1, frame, true);
    w.surfaces[0].size = pixels;
    w
}

/// The compositor's picture of the window's content as it is in `w`:
/// its frame's size, the content within it (outside it, the margins are
/// less than nothing). Drawn at a frame, it lands where the content of the
/// compositor's whole picture does.
fn content_shot(w: &RestWindow, name: &'static str) -> Shot<&'static str> {
    let s = &w.surfaces[0];
    let (cx, cy) = (w.content.0 + s.at.0, w.content.1 + s.at.1);
    let (fw, fh) = (w.frame.w, w.frame.h);
    Shot { picture: name, frame: (fw, fh), margins: [-cx, -cy, -(fw - cx - s.size.0), -(fh - cy - s.size.1)] }
}

/// Window 1's places as `w` draws it now, and its frame.
fn drawn(w: &mut LocalWindows, look: &Look, now: Instant) -> (Option<RectF>, Vec<Place>) {
    drawn_of(w, look, 1, now)
}

/// The compositor's layers, as places: each picture's surface here, where
/// it goes and how opaque. The old picture is the window's own pixels
/// until the app has kept them apart (`kept`: it took the new size).
fn server_layers(server: &Poses<&'static str, ()>, kept: bool) -> (Option<RectF>, Vec<(SurfaceId, RectF, f32)>) {
    let Some(frame) = server.morphing(WindowId(1)) else { return (None, Vec::new()) };
    let surface = |name: &str| if name == "old" && kept { old_size(S) } else { S };
    let layers = server.morph_pictures(WindowId(1), frame).into_iter().map(|(p, r, a)| (surface(p), r, a)).collect();
    (Some(frame), layers)
}

#[test]
fn old_size_is_no_surface_the_server_streams() {
    assert_ne!(old_size(S), S, "the old texture has an id of its own, else the app could not tell it from the new");
    assert_ne!(old_size(SurfaceId(2)), old_size(S), "one for each surface");
}

#[test]
fn morph_layers_match_server() {
    let (look, t0) = (look(true), Instant::now());
    let at = |n: u64| t0 + Duration::from_millis(n * 16);
    let small = sized(SMALL, (600.0, 356.0));
    let mut w = LocalWindows::default();
    heard(vec![small.clone()], vec![], &mut w, t0);
    w.pixels(&[S], t0);
    drawn(&mut w, &look, t0);

    // Maximized: the server's frame is the new one, its app has not drawn it yet.
    let morph = vec![(1, WinStart::Morph { id: WindowId(1), from: SMALL, to: BIG })];
    heard(vec![sized(BIG, small.surfaces[0].size)], morph.clone(), &mut w, t0);
    let mut server: Poses<&'static str, ()> = Poses::default();
    assert!(server.morph(WindowId(1), SMALL, BIG, Some(content_shot(&small, "old")), true), "the harness: the compositor morphs it");
    let big = sized(BIG, (1280.0, 724.0));
    let new = content_shot(&big, "new");

    let mut n = 0;
    let mut checked = Vec::new();
    loop {
        let now = at(n);
        let moving = w.step(now);
        let server_moving = server.step(now).is_some_and(|s| s.moving);
        match n {
            // The app took the new size: its pixels of the old one stay, under their own id.
            1 => w.pixels(&[old_size(S)], now),
            // The server's model has the new size, its pixels are not here yet: still the old picture alone.
            3 => heard(vec![big.clone()], morph.clone(), &mut w, now),
            // They are: they fade in over the old, on this clock as on the compositor's.
            5 => {
                w.pixels(&[old_size(S), S], now);
                server.arrived(WindowId(1), Shot { picture: "new", frame: new.frame, margins: new.margins }, true);
            }
            _ => {}
        }
        let (frame, places) = drawn(&mut w, &look, now);
        let (want_frame, want) = server_layers(&server, n >= 1);
        if want_frame.is_none() {
            // The compositor draws the window itself again.
            assert!(!server_moving && !moving, "at {} ms: the morph ended there, yet here it asks for frames", n * 16);
            assert_eq!(frame, Some(BIG), "at rest: where the server has it");
            let rest = RectF::new(0.0, 32.0 + 44.0, 1280.0, 724.0);
            let got: Vec<(SurfaceId, RectF, f32)> = places.iter().map(|p| (p.surface, p.rect, p.alpha)).collect();
            assert_eq!(got, vec![(S, rest, 1.0)], "at rest: its own pixels alone, the old texture no longer placed");
            break;
        }
        assert!(moving, "at {} ms: it morphs, yet no frame is asked for", n * 16);
        let want_frame = want_frame.unwrap();
        let frame = frame.unwrap_or_else(|| panic!("at {} ms: its frame is not drawn", n * 16));
        assert!(close(frame, want_frame), "at {} ms: its frame at {frame:?}, the compositor's at {want_frame:?}", n * 16);
        assert_eq!(places.len(), want.len(), "at {} ms: layers {places:?}, the compositor's {want:?}", n * 16);
        for (i, (p, (surface, rect, alpha))) in places.iter().zip(&want).enumerate() {
            assert_eq!(p.surface, *surface, "at {} ms, layer {i} (bottom first): {places:?}, the compositor's {want:?}", n * 16);
            assert!(close(p.rect, *rect), "at {} ms, layer {i}: at {:?}, the compositor's at {rect:?}", n * 16, p.rect);
            assert!((p.alpha - alpha).abs() < 1e-4, "at {} ms, layer {i}: {} opaque, the compositor's {alpha}", n * 16, p.alpha);
        }
        checked.push((n, want.len(), want.last().map(|l| l.2)));
        n += 1;
        assert!(n < 200, "it never comes to rest");
    }
    assert!(checked.iter().any(|c| c.0 == 2 && c.1 == 1), "the old picture alone while the app has not drawn the new size: {checked:?}");
    // The start, the middle of the new picture's fade and the end were all on the way.
    assert!(checked.first().is_some_and(|c| c.0 == 0 && c.1 == 1), "at 0: the old picture alone: {checked:?}");
    assert!(checked.iter().any(|c| c.1 == 2 && c.2.is_some_and(|a| a > 0.2 && a < 0.8)), "the new one half in over the old: {checked:?}");
}

#[test]
fn with_less_motion_it_is_at_its_new_size_at_once() {
    let (look, t0) = (look(false), Instant::now());
    let small = sized(SMALL, (600.0, 356.0));
    let mut w = LocalWindows::default();
    heard(vec![small.clone()], vec![], &mut w, t0);
    w.pixels(&[S], t0);
    drawn(&mut w, &look, t0);
    heard(vec![sized(BIG, (1280.0, 724.0))], vec![(1, WinStart::Morph { id: WindowId(1), from: SMALL, to: BIG })], &mut w, t0);
    w.pixels(&[old_size(S), S], t0);
    let (frame, places) = drawn(&mut w, &look, t0);
    assert_eq!(frame, Some(BIG));
    let got: Vec<(SurfaceId, f32)> = places.iter().map(|p| (p.surface, p.alpha)).collect();
    assert_eq!(got, vec![(S, 1.0)], "no old picture: {places:?}");
}

#[test]
fn with_no_texture_of_it_here_it_morphs_its_pixels_stretched_as_before() {
    let (look, t0) = (look(true), Instant::now());
    let at = |n: u64| t0 + Duration::from_millis(n * 16);
    let small = sized(SMALL, (600.0, 356.0));
    let mut w = LocalWindows::default();
    heard(vec![small.clone()], vec![], &mut w, t0);
    // Its texture went over the budget: no pixels of it here, old or new.
    w.pixels(&[], t0);
    drawn(&mut w, &look, t0);
    heard(vec![sized(BIG, small.surfaces[0].size)], vec![(1, WinStart::Morph { id: WindowId(1), from: SMALL, to: BIG })], &mut w, t0);
    let mut server: Poses<&'static str, ()> = Poses::default();
    server.morph(WindowId(1), SMALL, BIG, Some(content_shot(&small, "old")), true);
    for n in 0..8 {
        let now = at(n);
        assert!(w.step(now), "at {} ms: it morphs", n * 16);
        server.step(now);
        let (frame, places) = drawn(&mut w, &look, now);
        let want = server.morphing(WindowId(1)).expect("the compositor's morph");
        assert!(frame.is_some_and(|f| close(f, want)), "at {} ms: its frame {frame:?} springs as the compositor's {want:?}", n * 16);
        let surfaces: Vec<SurfaceId> = places.iter().map(|p| p.surface).collect();
        assert_eq!(surfaces, vec![S], "at {} ms: its own pixels alone, no old texture asked for", n * 16);
        assert_eq!(places[0].alpha, 1.0);
    }
}
