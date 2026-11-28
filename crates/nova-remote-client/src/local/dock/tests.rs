// SPDX-License-Identifier: FSL-1.1-ALv2
// Copyright (c) 2026 Sergey Nemesh <snemesh@gmail.com>
use super::*;
use crate::local::testkit::Mono;
use nova_anim::RectF;
use nova_remote_protocol::scene::local::{AppLook as WireLook, Starting};
use nova_remote_protocol::BlobId;
use nova_shell_ui::Away;
use nova_theme::{Mode, Theme};
use std::time::Duration;

fn theme() -> Theme {
    Theme::from_json(include_str!("../../../../../design/tokens.json")).unwrap()
}

const SCREEN: (f32, f32) = (1280.0, 800.0);

/// One picture, as the client's bitmap cache gives the same one every time.
fn icon() -> Bitmap {
    static ICON: std::sync::OnceLock<Bitmap> = std::sync::OnceLock::new();
    ICON.get_or_init(|| Bitmap::new(2, 2, vec![200; 16])).clone()
}

fn wire_icon() -> BitmapRef {
    BitmapRef { width: 2, height: 2, blob: BlobId::of(&[200; 16]) }
}

/// The dock a server with a foot window, a minimized tool and a starting
/// Claude has: as the model it sends and as its own shell input.
fn model(peak: f32) -> DockModel {
    DockModel {
        zone: RectF::new(0.0, 0.0, SCREEN.0, SCREEN.1),
        windows: vec![(WindowId(1), "foot".into())],
        minimized: vec![(WindowId(2), "org.example.Tool".into())],
        elsewhere: vec![],
        looks: vec![WireLook { app_id: "org.example.Tool".into(), name: "Tool".into(), icon: Some(wire_icon()) }],
        starting: vec![Starting { entry: "Claude".into(), secs: 0.2 }],
        away: (0.0, 1.0),
        toast: false,
        peak,
    }
}

fn dock(peak: f32, now: Instant) -> LocalDock {
    let mut d = LocalDock::default();
    d.model(model(peak), now);
    d.look(Look { theme: theme(), mode: Mode::Dark, blur: true, solid: false, motion: true, recolor: None });
    d
}

fn bitmaps(r: &BitmapRef) -> Option<Bitmap> {
    (*r == wire_icon()).then(icon)
}

/// What the server's own shell draws for the same dock.
fn server_dock(t: &Theme, lens: DockLens, hover: Option<&Hit>, starting: f32) -> Vec<Prim> {
    server_dock_away(t, lens, hover, Some(starting), Away::HOME)
}

/// The same, the dock `away` as far as that.
fn server_dock_away(t: &Theme, lens: DockLens, hover: Option<&Hit>, starting: Option<f32>, away: Away) -> Vec<Prim> {
    let windows = [window(WindowId(1), "foot")];
    let looks = [AppLook { app_id: "org.example.Tool".into(), name: "Tool".into(), icon: Some(icon()) }];
    let minimized = [(WindowId(2), "org.example.Tool")];
    let starting: Vec<(DockEntry, f32)> = starting.map(|s| (DockEntry::Claude, s)).into_iter().collect();
    let input = ShellInput {
        windows: &windows,
        dock: true,
        dock_away: away,
        dock_lens: lens,
        starting: &starting,
        minimized: &minimized,
        looks: &looks,
        blur: true,
        hover,
        ..ShellInput::bare(SCREEN, RectF::new(0.0, 0.0, SCREEN.0, SCREEN.1), t, Mode::Dark, false)
    };
    let scene = nova_shell_ui::build(&input, &mut Mono);
    scene.parts.dock.clone().map_or_else(Vec::new, |r| scene.prims[r].to_vec())
}

#[test]
fn the_client_draws_the_dock_the_server_would() {
    let t0 = Instant::now();
    let mut d = dock(1.5, t0);
    let prims = d.build(&mut Mono, &mut bitmaps, t0).to_vec();
    assert!(!prims.is_empty());
    let server = server_dock(&theme(), DockLens { at: 0.0, amount: 0.0, peak: 1.5 }, None, 0.2);
    assert_eq!(prims, server, "prim for prim");
    assert!(prims.iter().any(|p| matches!(p, Prim::Bitmap { .. })), "the tool's own icon");
}

#[test]
fn it_grows_under_the_pointer_on_its_own_clock_and_shows_the_name() {
    let t0 = Instant::now();
    let mut d = dock(2.0, t0);
    d.build(&mut Mono, &mut bitmaps, t0);
    assert!(!d.tick(t0 + Duration::from_secs(5)) || !d.model.as_ref().unwrap().starting.is_empty());
    let term = d.laid.hits.iter().find(|h| h.action == nova_shell_ui::Action::Launch("terminal")).unwrap().rect;
    let at = (term.x + term.w / 2.0, term.y + term.h / 2.0);
    assert!(d.pointer(Some(at), t0), "the pointer came onto the dock");
    let mut t = t0;
    for _ in 0..60 {
        t += Duration::from_micros(8333);
        d.tick(t);
    }
    let grown = d.build(&mut Mono, &mut bitmaps, t).to_vec();
    let size = |prims: &[Prim]| {
        prims.iter().find_map(|p| match p {
            Prim::Plate { id, rect, .. } if id == "dock-Терминал" => Some(rect.w),
            _ => None,
        })
    };
    assert!((size(&grown).unwrap() - 2.0 * term.w).abs() < 0.5, "twice its size, with no server: {:?}", size(&grown));
    assert!(grown.iter().any(|p| matches!(p, Prim::Plate { id, .. } if id == "dock-tip")), "its name over it");
    // The same as the server's shell with that lens and that hover.
    let hit = d.laid.top_hit(at.0, at.1).cloned();
    let lens = DockLens { at: at.0, amount: 1.0, peak: 2.0 };
    let since = nova_anim::clock::span(t - t0).as_secs_f32();
    assert_eq!(d.build(&mut Mono, &mut bitmaps, t), server_dock(&theme(), lens, hit.as_ref(), 0.2 + since));
    // Off the dock it shrinks back, and then rests.
    assert!(d.pointer(Some((at.0, 10.0)), t));
    for _ in 0..120 {
        t += Duration::from_micros(8333);
        d.tick(t);
    }
    assert!(d.magnify.lens(2.0).amount == 0.0 && !d.magnify.tick(t), "at rest");
}

#[test]
fn a_click_on_a_grown_icon_lands_on_it_at_rest() {
    let t0 = Instant::now();
    let mut d = dock(2.0, t0);
    d.build(&mut Mono, &mut bitmaps, t0);
    let rest: Vec<Hit> = d.laid.hits.clone();
    let files = rest.iter().find(|h| h.action == nova_shell_ui::Action::OpenFiles).unwrap().rect;
    let at = (files.x + files.w / 2.0 + 6.0, files.y + files.h / 2.0);
    assert_eq!(d.click(at, &mut Mono, &mut bitmaps, t0), None, "nothing grown: it lands where it is");
    d.pointer(Some(at), t0);
    let t = t0 + Duration::from_secs(1);
    d.tick(t);
    d.build(&mut Mono, &mut bitmaps, t);
    let grown = d.laid.hits.iter().find(|h| h.action == nova_shell_ui::Action::OpenFiles).unwrap().rect;
    assert!(grown.w > files.w);
    let edge = (grown.x + grown.w - 2.0, grown.y + 4.0);
    let landed = d.click(edge, &mut Mono, &mut bitmaps, t).expect("moved to the icon at rest");
    assert_eq!(landed, (files.x + files.w / 2.0, files.y + files.h / 2.0));
    // Between two grown icons: between the same two at rest, on no icon.
    let browser = d.laid.hits.iter().find(|h| h.action == nova_shell_ui::Action::Launch("browser")).unwrap().rect;
    let gap = ((grown.x + grown.w + browser.x) / 2.0, browser.y + browser.h - 2.0);
    let (x, y) = d.click(gap, &mut Mono, &mut bitmaps, t).expect("moved to the gap at rest");
    let still_browser = rest.iter().find(|h| h.action == nova_shell_ui::Action::Launch("browser")).unwrap().rect;
    assert_eq!(x, (files.x + files.w + still_browser.x) / 2.0);
    assert!(rest.iter().all(|h| !inside(h.rect, (x, y))), "on no icon at rest");
    assert_eq!(d.click((gap.0, 5.0), &mut Mono, &mut bitmaps, t), None, "off the dock: where it is");
}

#[test]
fn magnification_off_lifts_the_icon_and_never_animates() {
    let t0 = Instant::now();
    let mut d = dock(1.0, t0);
    d.model.as_mut().unwrap().starting.clear();
    d.build(&mut Mono, &mut bitmaps, t0);
    let files = d.laid.hits.iter().find(|h| h.action == nova_shell_ui::Action::OpenFiles).unwrap().rect;
    assert!(d.pointer(Some((files.x + 4.0, files.y + 4.0)), t0), "the hover changed");
    assert!(!d.tick(t0 + Duration::from_millis(16)), "nothing on a spring");
    let lifted = d.build(&mut Mono, &mut bitmaps, t0);
    assert!(lifted.iter().any(|p| matches!(p, Prim::Plate { id, rect, .. } if id == "dock-Файлы" && rect.w > files.w)), "the kit's hover lift");
}

#[test]
fn nothing_is_drawn_before_the_server_says_what() {
    let mut d = LocalDock::default();
    assert!(d.build(&mut Mono, &mut bitmaps, Instant::now()).is_empty());
    assert!(!d.pointer(Some((10.0, 10.0)), Instant::now()));
}

#[test]
fn it_slides_away_on_its_own_clock_where_the_server_rests_it() {
    let t0 = Instant::now();
    let at = |ms: u64| t0 + std::time::Duration::from_millis(ms);
    let mut d = dock(1.0, t0);
    let home = d.build(&mut Mono, &mut bitmaps, t0).to_vec();
    d.model(DockModel { away: (1.0, 0.0), starting: vec![], ..model(1.0) }, at(16));
    assert!(d.tick(at(100)), "the server's dock is gone at once; this one slides");
    let sliding = d.build(&mut Mono, &mut bitmaps, at(100)).to_vec();
    assert!(!sliding.is_empty() && sliding != home, "on its way");
    let mut t = 100;
    while d.tick(at(t)) {
        t += 16;
        assert!(t < 2000, "it comes to rest");
    }
    let gone = d.build(&mut Mono, &mut bitmaps, at(t)).to_vec();
    let lens = DockLens { at: 0.0, amount: 0.0, peak: 1.0 };
    assert_eq!(gone, server_dock_away(&theme(), lens, None, None, Away::GONE), "where the server's rests");
}
