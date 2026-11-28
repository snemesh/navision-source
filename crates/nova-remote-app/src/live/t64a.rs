// SPDX-License-Identifier: FSL-1.1-ALv2
// Copyright (c) 2026 Sergey Nemesh <snemesh@gmail.com>
//! T64a: a new wallpaper dissolves in on this side from the frame that
//! tells of it, whoever draws the frame. `--shots` (`shot.rs`) draws the
//! wallpaper the scene has and never runs the wallpaper's clock
//! (`Live::wall`), so its picture showed the new wallpaper at once while
//! NovaOS's dissolved (`check-remote-app --motion-only`, Wallpaper). The
//! dissolve is known from the frame itself, on the fade of the look that
//! comes with it («Меньше движения» before the first step).

use super::testkit::*;
use super::*;
use nova_anim::Fade;
use nova_remote_protocol::hello::Offers;
use nova_remote_protocol::scene::{Frame, Runs, Wall};
use nova_theme::{Color, WallStyle};

fn looks() -> (WallpaperLook, WallpaperLook) {
    let dawn = WallpaperLook::new(WallStyle::Satin, Color::hex(0xD0A0A0), &[Color::hex(0xE0B0C0); 3], false);
    let night = WallpaperLook::new(WallStyle::Satin, Color::hex(0x101030), &[Color::hex(0x202060); 3], false);
    (dawn, night)
}

/// The screen's frame with a new wallpaper `ago_ms` into its dissolve from
/// `before`, and the look of the server (`motion`: «Меньше движения» off).
fn changed(ago_ms: u32, motion: bool) -> (Frame, WallpaperLook) {
    let (dawn, night) = looks();
    let mut f = frame(1, &[], vec![]);
    f.look = Some(Box::new(look(motion)));
    f.wall = Some(Wall { look: night, phase: 0.0, dust: false, time: 0.0, runs: Runs::default(), change: 1, before: Some(dawn), ago_ms });
    (f, dawn)
}

fn session(now: Instant) -> Live {
    let (mut live, _) = wired();
    welcomed(&mut live, Offers::default(), now);
    live
}

#[test]
fn a_new_wallpaper_dissolves_from_the_frame_that_tells_of_it() {
    let now = Instant::now();
    let mut live = session(now);
    let (f, dawn) = changed(225, true);
    assert!(arrive(&mut live, f, now), "the harness: the frame is taken");
    // As `--shots` draws: the scene's wallpaper, never `Live::wall`.
    let (under, _) = live.dissolve(now);
    let want = nova_shell_live::wallpaper::alpha_told(nova_shell_live::wallpaper::CHANGE, 225, Duration::ZERO);
    let (look, alpha) = under.expect("the new wallpaper dissolves in over the one before it, as NovaOS's does");
    assert_eq!(look, dawn, "over the look before it");
    assert!((alpha - want).abs() < 1e-4, "where NovaOS is into it, 225 ms of 450: {alpha}, NovaOS's {want}");
    let later = live.dissolve(now + nova_shell_live::wallpaper::told_ago(100)).0.map(|(_, a)| a);
    let want = nova_shell_live::wallpaper::alpha_told(nova_shell_live::wallpaper::CHANGE, 325, Duration::ZERO);
    assert!(later.is_some_and(|a| (a - want).abs() < 1e-4), "100 ms of motion on, at 325 ms of NovaOS's: {later:?}, {want}");
}

#[test]
fn with_less_motion_told_in_the_same_frame_it_dissolves_quickly() {
    let now = Instant::now();
    let mut live = session(now);
    let (f, _) = changed(60, false);
    assert!(arrive(&mut live, f, now));
    let (under, _) = live.dissolve(now);
    let want = nova_shell_live::wallpaper::alpha_told(Fade::DISSOLVE, 60, Duration::ZERO);
    let alpha = under.map(|(_, a)| a);
    assert!(alpha.is_some_and(|a| (a - want).abs() < 1e-4), "the short dissolve of the look that came with it: {alpha:?}, {want}");
}

/// The radius NovaOS's circle has `secs` of motion into a theme change of `told`.
fn servers(told: scene::local::RevealModel, secs: f32) -> f32 {
    let origin = nova_shell_live::reveal::Origin { x: told.x, y: told.y, r0: told.r0 };
    let mut r = nova_shell_live::reveal::Reveal::new(origin, told.secs, true);
    r.step(secs);
    match r.mask((0.0, 0.0, 1280.0, 800.0)) {
        nova_shell_live::reveal::Mask::Circle { radius, .. } => radius,
        m => panic!("a dissolve: {m:?}"),
    }
}

/// The theme opens here from where NovaOS's is into it when the frame was
/// made (`RevealModel::ago_ms`, motion time), not from when it came: the
/// frame of a whole new theme comes late (`check-remote-app`, Theme: the
/// circle 45 ms behind). Counted once: the time told, then this clock.
#[test]
fn a_theme_opens_from_where_novaos_is_into_it() {
    let now = Instant::now();
    let mut live = session(now);
    let told = scene::local::RevealModel { serial: 1, x: 1000.0, y: 30.0, r0: 12.0, secs: 0.42, ago_ms: 200 };
    let mut f = frame(1, &[], vec![]);
    f.reveal = Some(told);
    assert!(arrive(&mut live, f, now));
    let (keep, uncover) = live.opening((1280.0, 800.0), 1.0, now);
    assert!(keep, "the frame before it is kept to open over");
    let Some(nova_render_wgpu::Uncover::Circle { radius, .. }) = uncover else { panic!("{uncover:?}") };
    assert!((radius - servers(told, 0.2)).abs() < 1e-3, "200 ms into it as told: {radius}, NovaOS's {}", servers(told, 0.2));
    let later = now + nova_shell_live::wallpaper::told_ago(100);
    let (keep, uncover) = live.opening((1280.0, 800.0), 1.0, later);
    assert!(!keep, "it opens once");
    let Some(nova_render_wgpu::Uncover::Circle { radius, .. }) = uncover else { panic!("{uncover:?}") };
    assert!((radius - servers(told, 0.3)).abs() < 1e-3, "100 ms of motion on: {radius}, NovaOS's {}", servers(told, 0.3));
}
