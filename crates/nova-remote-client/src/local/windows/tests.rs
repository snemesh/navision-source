// SPDX-License-Identifier: FSL-1.1-ALv2
// Copyright (c) 2026 Sergey Nemesh <snemesh@gmail.com>
use super::*;
use crate::local::parts::Drawing;
use crate::local::testkit::Mono;
use nova_remote_protocol::scene::local::windows::{DeskLook, Desks, SurfaceAt};
use nova_remote_protocol::scene::local::{Part, Slot};
use nova_remote_protocol::surface::SurfaceId;
use nova_theme::{Mode, Theme};

fn look(motion: bool) -> Look {
    let theme = Theme::from_json(include_str!("../../../../../design/tokens.json")).unwrap();
    Look { theme, mode: Mode::Dark, blur: true, solid: false, motion, recolor: None }
}

const ZONE: RectF = RectF { x: 0.0, y: 32.0, w: 1280.0, h: 768.0 };

fn rest(id: u64, frame: RectF, focused: bool) -> RestWindow {
    RestWindow {
        id: WindowId(id),
        frame,
        title: format!("Окно {id}"),
        app_id: "foot".into(),
        focused,
        maximized: false,
        fullscreen: false,
        decorated: true,
        strip: None,
        clear: false,
        shadow: true,
        input: frame,
        dialog: false,
        scale: 1.0,
        alpha: 1.0,
        shade: 0.0,
        tabs: vec![],
        content: (0.0, 44.0),
        surfaces: vec![SurfaceAt { surface: SurfaceId(id), at: (0.0, 0.0), size: (frame.w, frame.h - 44.0), root: true }],
        spark: false,
        parent: None,
        modal: false,
    }
}

fn two() -> Vec<RestWindow> {
    vec![rest(1, RectF::new(80.0, 120.0, 600.0, 400.0), false), rest(2, RectF::new(400.0, 200.0, 700.0, 500.0), true)]
}

fn model(windows: Vec<RestWindow>, starts: Vec<(u64, WinStart)>) -> Model {
    Model::Windows(Box::new(WindowsModel { zone: ZONE, windows, starts, spark: false, desks: Default::default() }))
}

/// The same while an agent works or not, window 2 the Помощник's.
fn working(spark: bool) -> Model {
    let mut windows = two();
    windows[1].spark = true;
    Model::Windows(Box::new(WindowsModel { zone: ZONE, windows, starts: vec![], spark, desks: Default::default() }))
}

/// Where the light round window 2 is drawn, if it is.
fn light(prims: &[Prim]) -> Option<RectF> {
    prims.iter().find_map(|p| match p {
        Prim::Shadow { id, frame, .. } if id.starts_with("w2-spark-core") => Some(*frame),
        _ => None,
    })
}

/// The server's windows at rest: the whole shell built with them, their spans.
fn servers(look: &Look, windows: &[RestWindow], hover: Option<&Hit>) -> Vec<Prim> {
    let infos: Vec<WinInfo> = windows
        .iter()
        .map(|w| WinInfo {
            id: w.id,
            frame: w.frame,
            title: w.title.clone(),
            app_id: w.app_id.clone(),
            focused: w.focused,
            maximized: w.maximized,
            fullscreen: w.fullscreen,
            decorated: w.decorated,
            strip: w.strip,
            clear: w.clear,
            shadow: w.shadow,
            input: w.input,
            dialog: w.dialog,
            alpha: 1.0,
            shade: w.shade,
            scale: 1.0,
            lit: if w.focused { 1.0 } else { 0.0 },
            picture: false,
            spark: None,
            tabs: vec![],
            tab_drop: None,
        })
        .collect();
    // The pointer rests on the middle of what it lights, as the server's would.
    let pointer = hover.map_or((0.0, 0.0), |h| (h.rect.x + h.rect.w / 2.0, h.rect.y + h.rect.h / 2.0));
    let input = ShellInput { windows: &infos, blur: look.blur, hover, pointer, ..ShellInput::bare((1280.0, 800.0), ZONE, &look.theme, look.mode, look.solid) };
    let scene = nova_shell_ui::build(&input, &mut Mono);
    scene.parts.windows.iter().flat_map(|(_, r)| scene.prims[r.clone()].to_vec()).collect()
}

fn drawing(look: &Look) -> Drawing {
    let mut d = Drawing::default();
    d.look(look.clone());
    d
}

const SLOT: [Slot; 1] = [Slot { part: Part::Windows, at: 1 }];

fn prims(d: &mut Drawing, now: Instant) -> Vec<Prim> {
    d.prims(&mut Mono, &mut |_| None, now).into_iter().find(|(p, _)| *p == Part::Windows).map(|(_, p)| p).unwrap_or_default()
}

fn frame_of(prims: &[Prim], id: u64) -> Option<RectF> {
    prims.iter().find_map(|p| match p {
        Prim::Shadow { id: name, frame, .. } if name.starts_with(&format!("w{id}-")) => Some(*frame),
        _ => None,
    })
}

#[test]
fn at_rest_the_clients_windows_are_the_servers_and_their_pixels_where_the_server_puts_them() {
    let (look, t0) = (look(true), Instant::now());
    let mut d = drawing(&look);
    d.frame(vec![model(two(), vec![])], &SLOT, t0);
    assert_eq!(prims(&mut d, t0), servers(&look, &two(), None), "prim for prim");
    assert!(!d.step(t0 + Duration::from_millis(16)), "nothing moves: no frames due");
    let places = d.places();
    assert_eq!(places.len(), 2);
    assert_eq!(places[1].rect, RectF::new(400.0, 244.0, 700.0, 456.0), "under its title bar");
    assert_eq!((places[1].radius, places[1].alpha), (look.theme.radius.outer, 1.0));
}

#[test]
fn a_window_comes_in_on_this_clock_and_its_pixels_grow_with_it() {
    let (look, t0) = (look(true), Instant::now());
    let mut d = drawing(&look);
    d.frame(vec![model(two()[..1].to_vec(), vec![])], &SLOT, t0);
    prims(&mut d, t0);
    d.frame(vec![model(two(), vec![(1, WinStart::Mapped { id: WindowId(2), shown: true, from: None })])], &SLOT, t0);
    let first = prims(&mut d, t0);
    let grown = frame_of(&first, 2).expect("drawn as it comes");
    assert!(grown.w < 700.0, "smaller than it rests: {grown:?}");
    let place = d.places()[1];
    assert!(place.rect.w < 700.0 && place.alpha < 1.0, "its pixels with it: {place:?}");
    let mut t = t0;
    while d.step(t) {
        t += Duration::from_millis(8);
        assert!(t - t0 < Duration::from_secs(3), "it comes to rest");
    }
    assert_eq!(prims(&mut d, t), servers(&look, &two(), None), "at rest: the server's");
    // The same start again (in the next model) does not start it again.
    d.frame(vec![model(two(), vec![(1, WinStart::Mapped { id: WindowId(2), shown: true, from: None })])], &SLOT, t);
    assert!(!d.step(t + Duration::from_millis(8)));
}

#[test]
fn a_closed_window_goes_here_as_it_went_there() {
    let (look, t0) = (look(true), Instant::now());
    let mut d = drawing(&look);
    d.frame(vec![model(two(), vec![])], &SLOT, t0);
    prims(&mut d, t0);
    d.frame(vec![model(two()[..1].to_vec(), vec![(4, WinStart::Closed(WindowId(2)))])], &SLOT, t0);
    let going = prims(&mut d, t0);
    assert!(frame_of(&going, 2).is_some(), "still drawn, going");
    assert!(d.places().iter().any(|p| p.window == WindowId(2)), "its last pixels with it");
    let mut t = t0;
    while d.step(t) {
        t += Duration::from_millis(8);
        assert!(t - t0 < Duration::from_secs(3), "it goes");
    }
    assert!(frame_of(&prims(&mut d, t), 2).is_none(), "gone");
    assert!(d.places().iter().all(|p| p.window != WindowId(2)));
}

#[test]
fn tiles_glide_from_where_the_server_had_them() {
    let (look, t0) = (look(true), Instant::now());
    let mut d = drawing(&look);
    let before = two();
    d.frame(vec![model(before.clone(), vec![])], &SLOT, t0);
    prims(&mut d, t0);
    let mut after = two();
    after[0].frame = RectF::new(0.0, 32.0, 640.0, 768.0);
    after[0].input = after[0].frame;
    after[0].surfaces[0].size = (640.0, 724.0);
    let moved = vec![(WindowId(1), RectF::new(80.0, 120.0, 640.0, 768.0))];
    after[0].frame.w = 640.0;
    d.frame(vec![model(after.clone(), vec![(9, WinStart::Relaid { before: moved })])], &SLOT, t0);
    let gliding = frame_of(&prims(&mut d, t0), 1).unwrap();
    assert!((gliding.x - 80.0).abs() < 1.0, "from where it was: {gliding:?}");
    let mut t = t0;
    while d.step(t) {
        t += Duration::from_millis(8);
    }
    assert_eq!(frame_of(&prims(&mut d, t), 1).map(|f| (f.x, f.y)), Some((0.0, 32.0)), "to its new place");
}

#[test]
fn a_title_bar_button_lights_under_this_pointer_at_once() {
    let (look, t0) = (look(true), Instant::now());
    let mut d = drawing(&look);
    d.frame(vec![model(two(), vec![])], &SLOT, t0);
    prims(&mut d, t0);
    let close = d.parts_laid(Part::Windows).hits.iter().find(|h| h.action == Action::Close(WindowId(2))).unwrap().clone();
    let at = (close.rect.x + close.rect.w / 2.0, close.rect.y + close.rect.h / 2.0);
    assert!(d.takes_pointer(at), "the frame's button is the windows'");
    assert!(d.pointer(Some(at), t0), "it lights");
    assert_eq!(prims(&mut d, t0), servers(&look, &two(), Some(&close)), "as the server's lights");
    let content = (700.0, 500.0);
    assert!(!d.takes_pointer(content), "the app's content is not the frame's");
}

#[test]
fn a_window_pressed_by_its_title_moves_with_the_pointer_before_the_server_drags_it() {
    let (look, t0) = (look(true), Instant::now());
    let mut d = drawing(&look);
    d.frame(vec![model(two(), vec![])], &SLOT, t0);
    prims(&mut d, t0);
    let at = (600.0, 220.0);
    assert!(d.takes_pointer(at));
    assert_eq!(d.click(at, t0), None, "the press goes to the server where it was made");
    d.pointer(Some((650.0, 260.0)), t0);
    assert_eq!(frame_of(&prims(&mut d, t0), 2).map(|f| (f.x, f.y)), Some((450.0, 240.0)), "along with the pointer");
    assert_eq!(d.places()[1].rect.x, 450.0, "its pixels too");
    // The server drags it now: its frame and the trail say where.
    d.drag(Some((WindowId(2), (5.0, 0.0))));
    assert_eq!(frame_of(&prims(&mut d, t0), 2).map(|f| (f.x, f.y)), Some((405.0, 200.0)));
    d.drag(None);
    d.release(t0);
    assert_eq!(frame_of(&prims(&mut d, t0), 2).map(|f| (f.x, f.y)), Some((400.0, 200.0)), "where the server has it");
}

#[test]
fn let_go_before_the_server_heard_it_stays_until_the_server_moved_it() {
    let (look, t0) = (look(true), Instant::now());
    let mut d = drawing(&look);
    d.frame(vec![model(two(), vec![])], &SLOT, t0);
    prims(&mut d, t0);
    d.click((600.0, 220.0), t0);
    d.pointer(Some((700.0, 220.0)), t0);
    d.release(t0);
    assert_eq!(frame_of(&prims(&mut d, t0), 2).map(|f| f.x), Some(500.0), "where it was let go");
    let mut moved = two();
    moved[1].frame.x = 500.0;
    d.frame(vec![model(moved, vec![])], &SLOT, t0);
    assert_eq!(frame_of(&prims(&mut d, t0), 2).map(|f| f.x), Some(500.0), "the server's place, not shifted again");
}

#[test]
fn a_window_pressed_by_its_edge_grows_with_the_pointer_here_its_pixels_stretched() {
    let (look, t0) = (look(true), Instant::now());
    let mut d = drawing(&look);
    d.frame(vec![model(two(), vec![])], &SLOT, t0);
    prims(&mut d, t0);
    let corner = d.parts_laid(Part::Windows).hits.iter().find(|h| h.action == Action::Resize(WindowId(2), Edge::BottomRight)).cloned();
    let corner = corner.expect("window 2's corner");
    let at = (corner.rect.x + corner.rect.w / 2.0, corner.rect.y + corner.rect.h / 2.0);
    assert!(d.takes_pointer(at), "the edge is this side's to follow");
    assert_eq!(d.click(at, t0), None, "the press goes to the server where it was made, which resizes it too");
    d.pointer(Some((at.0 + 100.0, at.1 + 50.0)), t0);
    let grown = frame_of(&prims(&mut d, t0), 2).expect("window 2");
    assert_eq!((grown.x, grown.y, grown.w, grown.h), (400.0, 200.0, 800.0, 550.0), "its corner with the pointer, at once");
    assert!((d.places()[1].rect.w - 800.0).abs() < 0.01, "its pixels stretched to it");
    d.pointer(Some((at.0 - 2000.0, at.1)), t0);
    assert_eq!(frame_of(&prims(&mut d, t0), 2).map(|f| f.w), Some(MIN_FRAME.0), "no smaller than a window can be");
    // Let go: drawn so until the server has the size let go at.
    d.pointer(Some((at.0 + 100.0, at.1 + 50.0)), t0);
    d.release(t0);
    let mut lagging = two();
    lagging[1].frame = RectF::new(400.0, 200.0, 760.0, 530.0);
    d.frame(vec![model(lagging, vec![])], &SLOT, t0);
    assert_eq!(frame_of(&prims(&mut d, t0), 2).map(|f| f.w), Some(800.0), "the server is still on its way");
    let mut there = two();
    there[1].frame = RectF::new(400.0, 200.0, 800.0, 550.0);
    d.frame(vec![model(there, vec![])], &SLOT, t0);
    assert_eq!(frame_of(&prims(&mut d, t0), 2).map(|f| f.w), Some(800.0), "the server's own now");
    assert!(!d.takes_pointer((10.0, 10.0)), "nothing held any more");
}

#[test]
fn the_light_runs_round_the_assistants_window_on_this_clock_while_an_agent_works() {
    let (look, t0) = (look(true), Instant::now());
    let at = |ms: u64| t0 + Duration::from_millis(ms);
    let mut d = drawing(&look);
    d.frame(vec![working(false)], &SLOT, t0);
    assert!(!d.step(t0) && light(&prims(&mut d, t0)).is_none(), "no work: no light, no frames");
    d.frame(vec![working(true)], &SLOT, t0);
    assert!(d.step(at(0)) && d.step(at(600)), "an agent works: frames run");
    let one = light(&prims(&mut d, at(600))).expect("the light shows");
    assert!(d.step(at(1500)));
    let two = light(&prims(&mut d, at(1500))).expect("still");
    assert_ne!(one, two, "it went on round the window, with no frame from the server");
    d.frame(vec![working(false)], &SLOT, at(1500));
    let mut t = 1500;
    while d.step(at(t)) {
        t += 16;
        assert!(t < 3500, "it fades out and rests");
    }
    assert!(light(&prims(&mut d, at(t))).is_none());
}

/// Window 2 with a modal dialog over it.
fn with_dialog() -> Vec<RestWindow> {
    let mut dialog = rest(3, RectF::new(550.0, 300.0, 400.0, 300.0), true);
    (dialog.dialog, dialog.parent, dialog.modal) = (true, Some(WindowId(2)), true);
    let mut windows = two();
    windows[1].focused = false;
    windows.push(dialog);
    windows
}

#[test]
fn a_dialog_grows_in_on_this_clock_and_darkens_its_window() {
    let (look, t0) = (look(true), Instant::now());
    let at = |ms: u64| t0 + Duration::from_millis(ms);
    let mut d = drawing(&look);
    d.frame(vec![model(two(), vec![])], &SLOT, t0);
    prims(&mut d, t0);
    d.frame(vec![model(with_dialog(), vec![])], &SLOT, at(16));
    assert!(d.step(at(16)) && d.step(at(60)), "it comes in: frames run, with none from the server");
    let growing = frame_of(&prims(&mut d, at(60)), 3).expect("drawn as it grows");
    assert!(growing.w < 400.0 && growing.w > 0.9 * 400.0, "from 94 %: {growing:?}");
    let mut t = 60;
    while d.step(at(t)) {
        t += 16;
        assert!(t < 2000, "it comes to rest");
    }
    assert_eq!(frame_of(&prims(&mut d, at(t)), 3), Some(RectF::new(550.0, 300.0, 400.0, 300.0)), "where the server has it");
}

#[test]
fn dialogs_there_before_the_client_came_are_in_at_once() {
    let (look, t0) = (look(true), Instant::now());
    let mut d = drawing(&look);
    d.frame(vec![model(with_dialog(), vec![])], &SLOT, t0);
    assert_eq!(frame_of(&prims(&mut d, t0), 3), Some(RectF::new(550.0, 300.0, 400.0, 300.0)));
    assert!(!d.step(t0 + Duration::from_millis(16)), "nothing to grow");
}

/// Window `id` showing its tabs 1 and 5.
fn tabbed(id: u64) -> Vec<RestWindow> {
    let mut w = rest(id, RectF::new(200.0, 150.0, 800.0, 500.0), true);
    w.tabs = vec![(WindowId(1), "Окно 1".into()), (WindowId(5), "Окно 5".into())];
    vec![w]
}

/// Whether a tab's drop of glass is drawn.
fn a_drop(prims: &[Prim]) -> bool {
    prims.iter().any(|p| format!("{p:?}").contains("-drop\""))
}

#[test]
fn a_new_tab_s_drop_flies_here_and_the_tab_shows_once_the_server_showed_it() {
    let (look, t0) = (look(true), Instant::now());
    let at = |ms: u64| t0 + Duration::from_millis(ms);
    let mut d = drawing(&look);
    d.frame(vec![model(tabbed(1), vec![])], &SLOT, t0);
    prims(&mut d, t0);
    d.frame(vec![model(tabbed(1), vec![(3, WinStart::TabDrop { from: WindowId(1), to: WindowId(5) })])], &SLOT, at(16));
    assert!(d.step(at(16)) && d.step(at(60)), "it flies: frames run, with none from the server");
    assert!(a_drop(&prims(&mut d, at(60))), "the drop is drawn");
    let mut t = 60;
    while d.step(at(t)) {
        t += 16;
        assert!(t < 2000, "it comes to rest over its tab");
    }
    assert!(!a_drop(&prims(&mut d, at(t))), "spread into its tab's plate, still until the terminal drew");
    assert!(!d.step(at(t + 500)), "nothing moves while it waits");
    // The server shows the tab: its terminal drew.
    d.frame(vec![model(tabbed(5), vec![(4, WinStart::TabShown(WindowId(5)))])], &SLOT, at(t));
    assert!(d.step(at(t + 16)), "the label comes in");
    while d.step(at(t)) {
        t += 16;
        assert!(t < 4000, "and is done");
    }
    assert!(!a_drop(&prims(&mut d, at(t))), "no drop left");
    assert!(!d.step(at(t + 100)), "and nothing moves");
}

/// Window 5 on desktop 1 of three, desktop 0 with windows 1 and 2.
fn on_desk_1(starts: Vec<(u64, WinStart)>) -> Model {
    let desks = Desks { shown: 1, count: 3, others: vec![(0, two())], look: None };
    let windows = vec![rest(5, RectF::new(300.0, 150.0, 600.0, 400.0), true)];
    Model::Windows(Box::new(WindowsModel { zone: ZONE, windows, starts, spark: false, desks }))
}

#[test]
fn desktops_slide_by_here_with_the_windows_of_both() {
    let (look, t0) = (look(true), Instant::now());
    let at = |ms: u64| t0 + Duration::from_millis(ms);
    let mut d = drawing(&look);
    d.frame(vec![model(two(), vec![])], &SLOT, t0);
    prims(&mut d, t0);
    // The server switched at once, and says so.
    d.frame(vec![on_desk_1(vec![(4, WinStart::Desk { from: 0, to: 1, look: DeskLook::Slide })])], &SLOT, at(16));
    assert!(d.step(at(16)) && d.step(at(100)), "it slides: frames run, with none from the server");
    let p = prims(&mut d, at(100));
    let (gone, coming) = (frame_of(&p, 1).expect("desktop 0 going out"), frame_of(&p, 5).expect("desktop 1 coming in"));
    assert!(gone.x < 80.0 && gone.w == 600.0, "off to the left: {gone:?}");
    assert!(coming.x > 300.0, "from the right: {coming:?}");
    assert!((coming.x - 300.0 - (gone.x - 80.0) - 1280.0).abs() < 1.0, "a screen apart, side by side");
    let mut t = 100;
    while d.step(at(t)) {
        t += 16;
        assert!(t < 2000, "it rests");
    }
    let p = prims(&mut d, at(t));
    assert_eq!(frame_of(&p, 5), Some(RectF::new(300.0, 150.0, 600.0, 400.0)), "where the server has it");
    assert!(frame_of(&p, 1).is_none(), "the desktop gone is not drawn");
    assert!(!d.step(at(t + 100)), "and nothing moves");
}

#[test]
fn new_win_starts_behave_as_before() {
    // With less motion a new tab's screen shows at once: exactly as when
    // the server sent no start for it. (T61 opens it in a circle with
    // motion: tests/t61.rs. A window minimized or restored flies here
    // since T29: see below.)
    let (look, t0) = (look(false), Instant::now());
    let focused = rest(1, RectF::new(80.0, 120.0, 600.0, 400.0), true);
    let other = rest(2, RectF::new(400.0, 200.0, 700.0, 500.0), false);
    let both = vec![other.clone(), focused.clone()];
    let cases = [("tab reveal", both.clone(), both.clone(), WinStart::TabReveal { id: WindowId(1), event: 1, ago_ms: 0 })];
    for (name, before, after, start) in cases {
        let (mut with, mut without) = (drawing(&look), drawing(&look));
        for d in [&mut with, &mut without] {
            d.frame(vec![model(before.clone(), vec![])], &SLOT, t0);
            prims(d, t0);
        }
        with.frame(vec![model(after.clone(), vec![(1, start)])], &SLOT, t0);
        without.frame(vec![model(after.clone(), vec![])], &SLOT, t0);
        for ms in [0, 16, 150, 1000] {
            let t = t0 + Duration::from_millis(ms);
            assert_eq!(prims(&mut with, t), prims(&mut without, t), "{name} at {ms} ms: drawn as before");
            assert_eq!(with.places(), without.places(), "{name} at {ms} ms: the pixels where they were");
            assert_eq!(with.step(t), without.step(t), "{name} at {ms} ms: moves as before");
        }
        assert_eq!(prims(&mut with, t0), servers(&look, &after, None), "{name}: at rest at once, as the server has the windows");
        assert!(!with.step(t0 + Duration::from_millis(16)), "{name}: nothing moves");

        // A start of a kind this side moves still starts after it, with motion.
        for d in [&mut with, &mut without] {
            d.look(self::look(true));
            prims(d, t0 + Duration::from_millis(1000));
        }
        let third = rest(3, RectF::new(200.0, 150.0, 500.0, 300.0), false);
        let mapped = vec![(2, WinStart::Mapped { id: WindowId(3), shown: true, from: None })];
        let t1 = t0 + Duration::from_secs(2);
        with.frame(vec![model([vec![third.clone()], after.clone()].concat(), mapped.clone())], &SLOT, t1);
        without.frame(vec![model([vec![third], after.clone()].concat(), mapped)], &SLOT, t1);
        assert_eq!(prims(&mut with, t1), prims(&mut without, t1), "{name}: the next window grows in as before");
        assert!(with.step(t1 + Duration::from_millis(16)), "{name}: and it does grow in");
    }
}

// T29: a window flies into its Dock icon and back out of it here, on this
// clock, with the shared flight (`nova_shell_live::windows::minimize`), as
// the compositor flies it: the same poses frame for frame. The compositor's
// flying picture is the window alone with the room its shadow takes
// (`nova-comp/src/render/framed.rs`); here the window's frame and its
// pixels are drawn where that picture would put them.

use nova_shell_live::windows::minimize::{Flights, Placed, Way};

/// Where the Dock icon is, as the server says.
const ICON: RectF = RectF { x: 600.0, y: 740.0, w: 48.0, h: 48.0 };

/// The two windows, neither focused: no frame lights up or dims while
/// they fly (that is not the flight).
fn calm() -> Vec<RestWindow> {
    two().into_iter().map(|w| RestWindow { focused: false, ..w }).collect()
}

/// The compositor's flying picture of a window: where it stands, shadow included.
struct Picture(RectF);

impl Placed for Picture {
    fn place(&self) -> RectF {
        self.0
    }
}

/// The picture the compositor flies of a window with its frame at `frame`
/// and a shadow, as `nova-comp`'s `framed_at` places it.
fn picture(look: &Look, frame: RectF) -> RectF {
    let [left, top, right, bottom] = nova_shell_ui::shadow_reach(&look.theme, look.mode);
    RectF::new(frame.x - left, frame.y - top, frame.w + left + right, frame.h + top + bottom)
}

/// Where `r` (on the picture `pic` at rest) is when the picture is drawn at `at`.
fn within(pic: RectF, at: RectF, r: RectF) -> RectF {
    let (kx, ky) = (at.w / pic.w, at.h / pic.h);
    RectF::new(at.x + (r.x - pic.x) * kx, at.y + (r.y - pic.y) * ky, r.w * kx, r.h * ky)
}

fn close(a: RectF, b: RectF) -> bool {
    [(a.x, b.x), (a.y, b.y), (a.w, b.w), (a.h, b.h)].iter().all(|(p, q)| (p - q).abs() < 0.05)
}

/// What window `id` is drawn as by `w` now: its frame and its one place.
/// A flying window's frame is drawn over the rest (T29d, [`LocalWindows::over`]).
fn drawn_of(w: &mut LocalWindows, look: &Look, id: u64, now: Instant) -> (Option<RectF>, Vec<Place>) {
    let mut prims = w.prims(look, &mut Mono, &mut |_| None, now);
    prims.extend(w.over());
    let places = w.places().into_iter().filter(|p| p.window == WindowId(id)).collect();
    (frame_of(&prims, id), places)
}

/// `w` and the shared flight `f` (window `win` flying, its picture
/// `pic`), a frame every 16 ms from `from` for as long as it flies: each
/// frame `w` draws the window's frame and its pixels where the flight's
/// pose puts them, as opaque, and asks for frames until the flight lands,
/// on the same frame. `along` is said each frame before it is drawn (the
/// server's next model, the pixels this side has). The frames it flew.
fn flies_as(
    name: &str,
    w: &mut LocalWindows,
    f: &mut Flights<Picture>,
    look: &Look,
    win: &RestWindow,
    from: Instant,
    along: &mut dyn FnMut(&mut LocalWindows, &mut Flights<Picture>, u64),
) -> u64 {
    let pic = picture(look, win.frame);
    let s = &win.surfaces[0];
    let content = RectF::new(win.frame.x + win.content.0 + s.at.0, win.frame.y + win.content.1 + s.at.1, s.size.0, s.size.1);
    let mut n = 0;
    loop {
        let now = from + Duration::from_millis(n);
        along(w, f, n);
        let flying = f.tick(now);
        let moving = w.step(now);
        if !flying {
            let (frame, places) = drawn_of(w, look, win.id.0, now);
            let at_rest = !places.iter().any(|p| p.alpha > 0.0 && p.rect != content) && frame.is_none_or(|r| r == win.frame);
            assert!(at_rest, "{name}: landed at {n} ms as the compositor's flight, yet still flying here: {frame:?} {places:?}");
            return n;
        }
        assert!(moving, "{name} at {n} ms: it flies, yet no frame is asked for");
        let pose = f.pose(f.iter().next().expect("one flight"));
        let (frame, places) = drawn_of(w, look, win.id.0, now);
        assert_eq!(places.len(), 1, "{name} at {n} ms: its pixels go once, where the flight is: {places:?}");
        let place = places[0];
        let (alpha, want) = (pose.alpha, within(pic, pose.rect, content));
        assert!((place.alpha - alpha).abs() < 1e-4, "{name} at {n} ms: its pixels {} opaque, the compositor's flight {alpha}", place.alpha);
        assert!(close(place.rect, want), "{name} at {n} ms: its pixels at {:?}, the compositor's at {want:?}", place.rect);
        if pose.alpha > 0.01 {
            let frame = frame.unwrap_or_else(|| panic!("{name} at {n} ms: its frame is not drawn"));
            let want = within(pic, pose.rect, win.frame);
            assert!(close(frame, want), "{name} at {n} ms: its frame at {frame:?}, the compositor's at {want:?}");
        }
        n += 16;
        assert!(n < 3000, "{name}: it never lands");
    }
}

/// The server's next model: `windows`, and the motions it started.
fn heard(windows: Vec<RestWindow>, starts: Vec<(u64, WinStart)>, w: &mut LocalWindows, now: Instant) {
    w.model(model(windows, starts), now);
}

#[test]
fn minimize_flies_like_the_server() {
    for motion in [true, false] {
        let (look, t0) = (look(motion), Instant::now());
        let name = if motion { "into the dock" } else { "into the dock with less motion" };
        let win = calm()[1].clone();
        let mut w = LocalWindows::default();
        heard(calm(), vec![], &mut w, t0);
        w.prims(&look, &mut Mono, &mut |_| None, t0);
        // The server minimized window 2: it is in its model no more, and the start says where it went.
        heard(calm()[..1].to_vec(), vec![(1, WinStart::Minimized { id: WindowId(2), icon: ICON })], &mut w, t0);
        let mut f = Flights::default();
        f.launch(WindowId(2), Way::ToDock, Picture(picture(&look, win.frame)), ICON, t0, motion);
        let landed = flies_as(name, &mut w, &mut f, &look, &win, t0, &mut |_, _, _| {});
        assert!(landed > 16, "{name}: it flew a while");
        let (frame, places) = drawn_of(&mut w, &look, 2, t0 + Duration::from_millis(landed));
        assert!(frame.is_none() && places.is_empty(), "{name}: in the dock, not drawn: {frame:?} {places:?}");
        assert!(!w.step(t0 + Duration::from_millis(landed + 16)), "{name}: nothing moves once it is in");
        // The same start again (in the next model) does not fly it again.
        heard(calm()[..1].to_vec(), vec![(1, WinStart::Minimized { id: WindowId(2), icon: ICON })], &mut w, t0 + Duration::from_millis(landed + 32));
        assert!(!w.step(t0 + Duration::from_millis(landed + 48)), "{name}: told again, it does not fly again");
    }

    // Out of the dock, its pixels here (kept while it was in the dock).
    let (look, t0) = (look(true), Instant::now());
    let win = calm()[1].clone();
    let mut w = LocalWindows::default();
    heard(calm()[..1].to_vec(), vec![], &mut w, t0);
    w.pixels(&[SurfaceId(1), SurfaceId(2)], t0);
    w.prims(&look, &mut Mono, &mut |_| None, t0);
    heard(calm(), vec![(1, WinStart::Restored { id: WindowId(2), icon: ICON })], &mut w, t0);
    let mut f = Flights::default();
    f.launch(WindowId(2), Way::FromDock, Picture(picture(&look, win.frame)), ICON, t0, true);
    let landed = flies_as("out of the dock", &mut w, &mut f, &look, &win, t0, &mut |w, _, _| w.pixels(&[SurfaceId(1), SurfaceId(2)], t0));
    let at = t0 + Duration::from_millis(landed);
    let (frame, places) = drawn_of(&mut w, &look, 2, at);
    assert_eq!(frame, Some(win.frame), "out of the dock: where the server has it");
    assert_eq!(places.iter().map(|p| (p.rect, p.alpha)).collect::<Vec<_>>(), [(RectF::new(400.0, 244.0, 700.0, 456.0), 1.0)], "its pixels under its title bar");
    assert_eq!(w.prims(&look, &mut Mono, &mut |_| None, at), servers(&look, &calm(), None), "at rest: the server's");
    assert!(!w.step(at + Duration::from_millis(16)), "nothing moves once it is out");

    // Shown again while on its way in: it turns back from where it is, as the compositor's does.
    let t0 = Instant::now();
    let mut w = LocalWindows::default();
    heard(calm(), vec![], &mut w, t0);
    w.pixels(&[SurfaceId(1), SurfaceId(2)], t0);
    w.prims(&look, &mut Mono, &mut |_| None, t0);
    heard(calm()[..1].to_vec(), vec![(1, WinStart::Minimized { id: WindowId(2), icon: ICON })], &mut w, t0);
    let mut f = Flights::default();
    let pic = picture(&look, win.frame);
    f.launch(WindowId(2), Way::ToDock, Picture(pic), ICON, t0, true);
    let landed = flies_as("turned back at 128 ms", &mut w, &mut f, &look, &win, t0, &mut |w, f, n| {
        if n == 128 {
            let now = t0 + Duration::from_millis(n);
            heard(calm(), vec![(2, WinStart::Restored { id: WindowId(2), icon: ICON })], w, now);
            f.launch(WindowId(2), Way::FromDock, Picture(pic), ICON, now, true);
        }
    });
    assert!(landed > 128, "it went on after it turned");
    assert_eq!(drawn_of(&mut w, &look, 2, t0 + Duration::from_millis(landed)).0, Some(win.frame), "back where the server has it");
}

#[test]
fn restore_without_texture_waits_first_frame() {
    // Window 2 was minimized before this client came: it has never had
    // its pixels. Shown again, it flies out of the dock once its first
    // frame is here, not before (an empty frame flying would be wrong).
    let (look, t0) = (look(true), Instant::now());
    let at = |ms: u64| t0 + Duration::from_millis(ms);
    let win = calm()[1].clone();
    let mut w = LocalWindows::default();
    heard(calm()[..1].to_vec(), vec![], &mut w, t0);
    w.pixels(&[SurfaceId(1)], t0);
    w.prims(&look, &mut Mono, &mut |_| None, t0);
    heard(calm(), vec![(1, WinStart::Restored { id: WindowId(2), icon: ICON })], &mut w, t0);
    for ms in [0, 16, 100, 300] {
        w.pixels(&[SurfaceId(1)], at(ms));
        assert!(!w.step(at(ms)), "at {ms} ms: nothing moves while its pixels are on their way");
        let (frame, places) = drawn_of(&mut w, &look, 2, at(ms));
        assert_eq!(frame, None, "at {ms} ms: not drawn before its pixels are here");
        assert!(!places.is_empty(), "at {ms} ms: its pixels are placed, so that the server is asked for them");
        assert!(places.iter().all(|p| p.alpha == 0.0), "at {ms} ms: and none of them shows: {places:?}");
    }
    // Its first frame came: it flies from now, as the compositor's from its start.
    let mut f = Flights::default();
    f.launch(WindowId(2), Way::FromDock, Picture(picture(&look, win.frame)), ICON, at(316), true);
    // Told again each frame that the pixels are here: it does not start again.
    let landed = flies_as("out of the dock on its first frame", &mut w, &mut f, &look, &win, at(316), &mut |w, _, n| {
        w.pixels(&[SurfaceId(1), SurfaceId(2)], at(316 + n));
    });
    assert!(landed > 16, "it flew a while");
    assert_eq!(drawn_of(&mut w, &look, 2, at(316 + landed)).0, Some(win.frame), "out: where the server has it");
    assert!(!w.step(at(316 + landed + 16)), "and nothing moves");
}

mod t29c;

mod t52;

mod t61;

mod t64b;

/// A window let go after a drag the server did not follow is drawn where
/// it was let go for `LET_GO`, then where the server has it. No frame of
/// the server comes then, so the drawing itself names the moment (#2355).
#[test]
fn a_window_let_go_wakes_the_drawing_when_its_hold_is_over() {
    let (look, t0) = (look(true), Instant::now());
    let mut d = drawing(&look);
    d.frame(vec![model(two(), vec![])], &SLOT, t0);
    prims(&mut d, t0);
    d.click((600.0, 220.0), t0);
    d.pointer(Some((700.0, 220.0)), t0);
    d.release(t0);
    assert_eq!(frame_of(&prims(&mut d, t0), 2).map(|f| f.x), Some(500.0), "where it was let go");
    assert!(!d.step(t0), "the harness: nothing moves, no frame is due by itself");
    assert_eq!(d.next(t0), Some(t0 + LET_GO), "the drawing wakes when the hold is over");
    let then = t0 + LET_GO;
    assert_eq!(frame_of(&prims(&mut d, then), 2).map(|f| f.x), Some(400.0), "back where the server has it");
    assert_eq!(d.next(then), None, "and nothing more to wake for");
}
