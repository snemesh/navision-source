// SPDX-License-Identifier: FSL-1.1-ALv2
// Copyright (c) 2026 Sergey Nemesh <snemesh@gmail.com>
//! T64b: a window flying into the Dock casts the shadow of the
//! compositor's flying picture: NovaOS flies a picture of the window at
//! rest, its shadow in it (`nova-comp/src/render/framed.rs`, `framed_at`),
//! and scales the picture down whole, so the shadow shrinks with the
//! window. Drawn here at its full reach under a window a third of its size,
//! the shadow darkens the Dock under the flight, icons and glass, where
//! NovaOS's does not reach.

use super::*;
use nova_paint::ShadowStyle;

/// The shadows of window `id` among `prims`, their styles bottom first.
fn shadows_of(prims: &[Prim], id: u64) -> Vec<ShadowStyle> {
    let own = format!("w{id}");
    prims.iter().filter_map(|p| if let Prim::Shadow { id, style, .. } = p { id.starts_with(&own).then_some(*style) } else { None }).collect()
}

/// Window `win` alone at rest, as the compositor pictures it before it flies.
fn at_rest(look: &Look, win: &RestWindow) -> Vec<Prim> {
    let info = WinInfo {
        id: win.id,
        frame: win.frame,
        title: win.title.clone(),
        app_id: win.app_id.clone(),
        focused: true,
        maximized: win.maximized,
        fullscreen: win.fullscreen,
        decorated: win.decorated,
        strip: win.strip,
        clear: win.clear,
        shadow: win.shadow,
        input: win.input,
        dialog: win.dialog,
        alpha: 1.0,
        shade: 0.0,
        scale: 1.0,
        lit: 1.0,
        picture: false,
        spark: None,
        tabs: vec![],
        tab_drop: None,
    };
    let windows = [info];
    let input = ShellInput { windows: &windows, blur: look.blur, ..ShellInput::bare((1280.0, 800.0), ZONE, &look.theme, look.mode, look.solid) };
    nova_shell_ui::windows_alone(&input, &mut Mono)
}

#[test]
fn a_flying_window_s_shadow_shrinks_with_it_as_the_compositor_s_picture() {
    let (look, t0) = (look(true), Instant::now());
    let win = calm()[1].clone();
    let mut w = LocalWindows::default();
    heard(calm(), vec![], &mut w, t0);
    w.pixels(&[SurfaceId(1), SurfaceId(2)], t0);
    w.prims(&look, &mut Mono, &mut |_| None, t0);
    heard(calm()[..1].to_vec(), vec![(1, WinStart::Minimized { id: WindowId(2), icon: ICON })], &mut w, t0);
    let rest = shadows_of(&at_rest(&look, &win), 2);
    assert!(!rest.is_empty(), "the harness: at rest the window has shadows");
    let mut seen = 0;
    let mut n = 16;
    while w.step(t0 + Duration::from_millis(n)) {
        let now = t0 + Duration::from_millis(n);
        w.prims(&look, &mut Mono, &mut |_| None, now);
        let over = w.over();
        let Some(frame) = frame_of(&over, 2) else { break };
        let k = frame.w / win.frame.w;
        if k < 0.9 {
            let want: Vec<ShadowStyle> = rest
                .iter()
                .map(|s| ShadowStyle { radius: s.radius * k, offset_y: s.offset_y * k, blur: s.blur * k, spread: s.spread * k, color: s.color })
                .collect();
            let got = shadows_of(&over, 2);
            let near = |a: &ShadowStyle, b: &ShadowStyle| {
                [(a.radius, b.radius), (a.offset_y, b.offset_y), (a.blur, b.blur), (a.spread, b.spread)].iter().all(|(p, q)| (p - q).abs() < 0.01) && a.color == b.color
            };
            assert!(
                got.len() == want.len() && got.iter().zip(&want).all(|(a, b)| near(a, b)),
                "at {n} ms, the window at {k:.2} of its size: its shadow is the picture's, scaled with it\n got {got:?}\nwant {want:?}"
            );
            seen += 1;
        }
        n += 16;
        assert!(n < 3000, "it never lands");
    }
    assert!(seen > 3, "the harness: it flew small a while ({seen} frames)");
}
