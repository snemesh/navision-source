// SPDX-License-Identifier: FSL-1.1-ALv2
// Copyright (c) 2026 Sergey Nemesh <snemesh@gmail.com>
//! T29c: a window flying into its Dock icon or out of it is drawn here as
//! the compositor's flying picture draws it (`nova-comp/src/render/framed.rs`,
//! `framed_at`): its frame lit as the focused one's whatever has the focus,
//! no scrim of a modal dialog over it; a picture, it takes no pointer
//! (`nova_shell_live::windows::minimize`'s flights are not windows there).
//! At rest it is drawn and pressed as before.
//!
//! T29d: the picture flies over the rest of the screen, the Dock and the
//! bar with it (`nova-comp/src/render.rs`, the flights go over the scene):
//! it is not among the windows' prims, it is drawn over them
//! ([`LocalWindows::over`]). A window coming out of the Dock hides its
//! dialogs while it flies, as NovaOS's does (`render/windows.rs`,
//! `drawn_on`: «its dialogs with it»): they are neither drawn nor pressed
//! until it lands.

use super::*;

/// Window `win` as the compositor's flying picture shows it when the
/// flight is at `pose` (its picture `pic`): `framed_at`'s frame, where the
/// flight puts it.
fn framed_flying(win: &RestWindow, pic: RectF, pose: minimize::Pose) -> WinInfo {
    let map = |r: RectF| within(pic, pose.rect, r);
    WinInfo {
        id: win.id,
        frame: map(win.frame),
        title: win.title.clone(),
        app_id: win.app_id.clone(),
        focused: true,
        maximized: win.maximized,
        fullscreen: win.fullscreen,
        decorated: win.decorated,
        strip: win.strip,
        clear: win.clear,
        shadow: win.shadow,
        input: map(win.input),
        dialog: win.dialog,
        alpha: pose.alpha,
        shade: 0.0,
        scale: pose.rect.w / pic.w,
        lit: 1.0,
        picture: false,
        spark: None,
        tabs: vec![],
        tab_drop: None,
    }
}

/// What the shell draws of `info` alone, with nothing under the pointer.
fn alone(look: &Look, info: WinInfo) -> Vec<Prim> {
    let windows = [info];
    let input = ShellInput {
        windows: &windows,
        blur: look.blur,
        hover: None,
        pointer: (0.0, 0.0),
        ..ShellInput::bare((1280.0, 800.0), ZONE, &look.theme, look.mode, look.solid)
    };
    nova_shell_ui::windows_alone(&input, &mut Mono)
}

/// The hits of the windows' layout that are window `id`'s.
fn hits_of(w: &LocalWindows, id: u64) -> Vec<Hit> {
    let id = format!("WindowId({id})");
    Drawn::laid(w).hits.iter().filter(|h| format!("{:?}", h.action).contains(&id)).cloned().collect()
}

/// `w` and the shared flight `f` (window `win` flying), a frame every
/// 16 ms from `from` for as long as it flies: each frame the window is
/// drawn once, as the compositor's flying picture of it at the flight's
/// pose ([`framed_flying`]), over the windows' prims and not among them
/// ([`LocalWindows::over`]), and nothing of it is a hit; where it is drawn
/// and no window of `others` is near, nothing here takes the pointer. The
/// windows of `hidden` (its dialogs) are neither drawn, nor pressed, nor
/// their pixels shown while it flies. `along` is said each frame before it
/// is drawn. The frames it flew.
#[allow(clippy::too_many_arguments)] // a test step: the case, the windows, what flies, from where and when, and what it is checked against
fn flies_framed(
    name: &str,
    w: &mut LocalWindows,
    f: &mut Flights<Picture>,
    look: &Look,
    win: &RestWindow,
    others: &[RectF],
    hidden: &[WindowId],
    from: Instant,
    along: &mut dyn FnMut(&mut LocalWindows, Instant),
) -> u64 {
    let pic = picture(look, win.frame);
    let near = |r: &RectF, (x, y): (f32, f32)| x > r.x - 16.0 && y > r.y - 16.0 && x < r.x + r.w + 16.0 && y < r.y + r.h + 16.0;
    let mut n = 0;
    loop {
        let now = from + Duration::from_millis(n);
        along(w, now);
        let flying = f.tick(now);
        w.step(now);
        if !flying {
            return n;
        }
        let pose = f.pose(f.iter().next().expect("one flight"));
        let prims = w.prims(look, &mut Mono, &mut |_| None, now);
        let over = w.over();
        // Its dialogs wait for it to land, as NovaOS's do.
        for id in hidden {
            let drawn: Vec<Prim> = prims.iter().chain(&over).cloned().collect();
            assert_eq!(frame_of(&drawn, id.0), None, "{name} at {n} ms: its dialog {id:?} is drawn while it flies; NovaOS shows it once the window lands");
            let hits = hits_of(w, id.0);
            assert!(hits.is_empty(), "{name} at {n} ms: its dialog {id:?} is pressed while it flies: {hits:?}");
            let seen: Vec<Place> = w.places().into_iter().filter(|p| p.window == *id && p.alpha > 0.0).collect();
            assert!(seen.is_empty(), "{name} at {n} ms: its dialog's pixels show while it flies: {seen:?}");
        }
        let want = alone(look, framed_flying(win, pic, pose));
        let count = |prims: &[Prim]| prims.windows(want.len()).filter(|run| *run == &want[..]).count();
        let says = "drawn once as the compositor's flying picture (in focus, no scrim), over the rest of the screen";
        assert_eq!(count(&prims), 0, "{name} at {n} ms: {says}, not among the windows' prims, under the Dock and the bar");
        assert_eq!(count(&over), 1, "{name} at {n} ms: {says}; over them:\n{over:?}\nthe compositor's:\n{want:?}");
        let hits = hits_of(w, win.id.0);
        assert!(hits.is_empty(), "{name} at {n} ms: a flying picture takes no pointer, yet it has hits: {hits:?}");
        // Its title bar where it is drawn now, clear of the windows that stay.
        let frame = within(pic, pose.rect, win.frame);
        let title = (frame.x + frame.w * 0.75, frame.y + 10.0 * pose.rect.w / pic.w);
        if pose.alpha > 0.01 && !others.iter().any(|r| near(r, title)) {
            assert!(!w.takes_pointer(title), "{name} at {n} ms: its title bar at {title:?} takes the pointer while it flies");
            assert!(w.bare(title), "{name} at {n} ms: under its flight is the bare desktop, as far as the windows go");
        }
        n += 16;
        assert!(n < 3000, "{name}: it never lands");
    }
}

/// `w` steps from `from` until nothing moves: when that is.
fn settled(w: &mut LocalWindows, from: Instant) -> Instant {
    let mut t = from;
    while w.step(t) {
        t += Duration::from_millis(16);
        assert!(t - from < Duration::from_secs(5), "it comes to rest");
    }
    t
}

/// What a client that came when `windows` were as they are draws of them,
/// and the hits of its layout.
fn came_to(look: &Look, windows: Vec<RestWindow>, now: Instant) -> (Vec<Prim>, Vec<Hit>) {
    let mut w = LocalWindows::default();
    heard(windows, vec![], &mut w, now);
    w.pixels(&[SurfaceId(1), SurfaceId(2), SurfaceId(3)], now);
    let prims = w.prims(look, &mut Mono, &mut |_| None, now);
    (prims, Drawn::laid(&w).hits.clone())
}

#[test]
fn a_window_flies_into_the_dock_in_focus_with_no_scrim_and_takes_no_pointer() {
    for motion in [true, false] {
        let (look, t0) = (look(motion), Instant::now());
        let name = if motion { "into the dock" } else { "into the dock with less motion" };
        // Window 2 not in focus, a modal dialog of its over it: dark under its scrim.
        let before = with_dialog();
        let win = before[1].clone();
        let mut w = LocalWindows::default();
        heard(before.clone(), vec![], &mut w, t0);
        w.pixels(&[SurfaceId(1), SurfaceId(2), SurfaceId(3)], t0);
        w.prims(&look, &mut Mono, &mut |_| None, t0);
        assert!(!hits_of(&w, 2).is_empty(), "{name}: at rest its frame is pressed");
        // The server minimized it (from the taskbar, say), its dialog with it; window 1 has the focus.
        let after = vec![rest(1, before[0].frame, true)];
        heard(after.clone(), vec![(1, WinStart::Minimized { id: WindowId(2), icon: ICON })], &mut w, t0);
        let mut f = Flights::default();
        f.launch(WindowId(2), Way::ToDock, Picture(picture(&look, win.frame)), ICON, t0, motion);
        let landed = flies_framed(name, &mut w, &mut f, &look, &win, &[after[0].frame], &[], t0, &mut |_, _| {});
        assert!(landed > 16, "{name}: it flew a while");
        // In the dock: drawn and pressed as by a client that came after it went.
        let t = settled(&mut w, t0 + Duration::from_millis(landed));
        let (prims, hits) = came_to(&look, after, t);
        assert_eq!(w.prims(&look, &mut Mono, &mut |_| None, t), prims, "{name}: at rest, as before");
        assert_eq!(Drawn::laid(&w).hits, hits, "{name}: pressed as before");
    }
}

#[test]
fn a_window_flies_out_of_the_dock_in_focus_with_no_scrim_and_takes_no_pointer() {
    let (look, t0) = (look(true), Instant::now());
    let all = [SurfaceId(1), SurfaceId(2), SurfaceId(3)];
    // Window 1 has the focus; window 2 is in the dock, its pixels kept here.
    let before = vec![rest(1, two()[0].frame, true)];
    let mut w = LocalWindows::default();
    heard(before, vec![], &mut w, t0);
    w.pixels(&all, t0);
    w.prims(&look, &mut Mono, &mut |_| None, t0);
    // Shown again with no focus, its modal dialog with it: the model the
    // server sends a client that flies it (nova-comp backend/remote/rest.rs,
    // T29d) has both from the start. The dialog waits for the window to
    // land, as on NovaOS (render/windows.rs `drawn_on`, «its dialogs with it»).
    let after = with_dialog();
    let win = after[1].clone();
    heard(after.clone(), vec![(1, WinStart::Restored { id: WindowId(2), icon: ICON })], &mut w, t0);
    let mut f = Flights::default();
    f.launch(WindowId(2), Way::FromDock, Picture(picture(&look, win.frame)), ICON, t0, true);
    let others = [after[0].frame];
    let landed = flies_framed("out of the dock", &mut w, &mut f, &look, &win, &others, &[after[2].id], t0, &mut |w, now| w.pixels(&all, now));
    assert!(landed > 16, "it flew a while");
    // Out: as before, not in focus, dark under its dialog's scrim, its frame pressed again.
    let t = settled(&mut w, t0 + Duration::from_millis(landed));
    let (prims, hits) = came_to(&look, after, t);
    assert_eq!(w.prims(&look, &mut Mono, &mut |_| None, t), prims, "out of the dock: at rest, as before");
    assert_eq!(Drawn::laid(&w).hits, hits, "pressed as before");
    assert!(hits_of(&w, 2).iter().any(|h| h.action == Action::Close(WindowId(2))), "its title bar's buttons are pressed again");
}
