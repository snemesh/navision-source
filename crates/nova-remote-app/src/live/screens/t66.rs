// SPDX-License-Identifier: FSL-1.1-ALv2
// Copyright (c) 2026 Sergey Nemesh <snemesh@gmail.com>
//! T66: several screens of the Mac in one session. Each
//! screen has the parts drawn here of its own ([`Drawing`]), made as
//! [`Drawing::other_screen`] makes them, so that what NovaOS keeps once
//! for every screen is one here too: a glass button pressed in the
//! password window goes in on every screen (`ShellPresses`, chrome/press.rs).
//! A frame goes to the parts of the screen it names, its look with it
//! (each screen is told «Меньше движения» by its own frames); `Shown` and
//! `Resync` name that screen. A new connection clears every screen's parts
//! (`Drawing::clear`), and the screens are linked again after it: a press
//! is shared as before, and none held before the reconnect stays in.
//! A frame of a screen the session does not have is drawn nowhere, and the
//! log says so.
//!
//! The window is driven as `app.rs` drives it: the connection's news
//! through [`Live::news`], one frame of the window ([`draw`]), the
//! person's pointer and button on the window's screen ([`Live::pointer`],
//! [`Live::button`]). What a screen draws is read from its parts
//! ([`Live::drawing_on`]).

use crate::live::testkit::*;
use crate::live::*;
use nova_anim::RectF;
use nova_remote_protocol::hello::{Auth, Offers};
use nova_remote_protocol::scene::local::password::{Asks, PasswordModel};
use nova_remote_protocol::scene::local::{Look, Model};
use nova_remote_protocol::scene::{Delta, Frame};
use nova_theme::Mode;

/// The Mac's second screen.
const MAC2: &str = "mac-2";
const SIZE1: (f32, f32) = (1280.0, 800.0);
const SIZE2: (f32, f32) = (1920.0, 1080.0);

fn screen(id: &str, (w, h): (f32, f32)) -> Screen {
    Screen { id: id.into(), width: w as u32, height: h as u32, scale: 1.0, refresh_mhz: 0, primary: id == SCREEN }
}

fn both() -> Vec<Screen> {
    vec![screen(SCREEN, SIZE1), screen(MAC2, SIZE2)]
}

/// The password window for «Дом‑5G» on a screen of `size`, as the wire has it.
fn password(size: (f32, f32)) -> Model {
    let zone = RectF { x: 0.0, y: 0.0, w: size.0, h: size.1 };
    Model::Password(PasswordModel { size, zone, asks: Asks::Network { ssid: "Дом‑5G".into() }, wrong: false, typed: 5, key: None })
}

/// Frame `serial` of screen `id` of `size`, whole, with slots for `parts`,
/// their `models` and the `look`.
fn of(id: &str, size: (f32, f32), serial: u64, parts: &[Part], models: Vec<Model>, look: Option<Look>) -> Frame {
    let mut f = frame(serial, parts, models);
    f.screen = id.into();
    f.size = size;
    f.look = look.map(Box::new);
    f
}

/// Frame `serial` of screen `id` of `size` with the password window up, in the dark look.
fn asking(id: &str, size: (f32, f32), serial: u64) -> Frame {
    of(id, size, serial, &[Part::Password], vec![password(size)], Some(look(true)))
}

/// The password window up on both screens, in the dark look.
fn windows_up(live: &mut Live, t0: Instant) {
    assert!(arrive(live, asking(SCREEN, SIZE1, 1), t0), "the harness: the window's screen takes its frame");
    assert!(arrive(live, asking(MAC2, SIZE2, 1), t0), "the harness: the second screen takes its frame");
    draw(live, t0);
}

/// What `screen`'s parts draw of the password window at `now`.
fn window(live: &mut Live, screen: &str, now: Instant) -> Vec<Prim> {
    let drawing = live.drawing_on(screen).unwrap_or_else(|| panic!("no parts drawn here on {screen}"));
    let parts = drawing.prims(&mut Mono, &mut |_| None, now);
    parts.into_iter().find(|(p, _)| *p == Part::Password).map(|(_, prims)| prims).unwrap_or_default()
}

/// A point on the button «Подключиться» of the window `prims` draw.
fn on_submit(prims: &[Prim]) -> (f64, f64) {
    let pos = prims
        .iter()
        .find_map(|p| match p {
            Prim::Text { pos, text, .. } if text.starts_with("Подключиться") => Some(*pos),
            _ => None,
        })
        .expect("the harness: the window has its button «Подключиться»");
    (f64::from(pos.0 + 4.0), f64::from(pos.1 + 4.0))
}

fn left(live: &mut Live, (x, y): (f64, f64), pressed: bool, now: Instant) {
    live.pointer(PointerMotion { seq: 1, x, y, time: 0 }, now);
    live.button(Input::Button { button: button::LEFT, pressed, x, y, time: 1 }, &mut Mono, now);
}

/// A press on the window's screen, held: the button goes in on `other`
/// too, stepped by the window's tick; let go, it is at rest there again.
fn a_press_goes_in_on(live: &mut Live, other: &str, t0: Instant, what: &str) {
    let rest = window(live, other, t0);
    assert!(!rest.is_empty(), "{what}: the harness: the window is drawn on {other}");
    let first = window(live, SCREEN, t0);
    let at = on_submit(&first);
    left(live, at, true, t0);
    for n in [16, 60] {
        let now = t0 + ms(n);
        assert!(live.tick(now), "{what}: {n} ms in, the button goes in: frames are due");
        assert!(window(live, SCREEN, now) != first, "{what}: the harness: {n} ms in, pressed on the window's screen");
        assert!(window(live, other, now) != rest, "{what}: {n} ms in, the button goes in on {other} too (one press for every screen, as ShellPresses)");
    }
    let up = t0 + ms(80);
    left(live, at, false, up);
    let mut now = up;
    while live.tick(now) {
        window(live, SCREEN, now);
        window(live, other, now);
        now += ms(16);
        assert!(now < t0 + Duration::from_secs(5), "{what}: the button comes to rest");
    }
    assert!(window(live, other, now) == rest, "{what}: let go, the button on {other} is at rest again");
}

#[test]
fn t66_a_frame_goes_to_the_parts_of_its_own_screen() {
    let (mut live, _rx) = wired();
    let t0 = Instant::now();
    welcomed(&mut live, Offers::default(), t0);
    live.screens(both());
    assert_eq!(live.screen.id, SCREEN, "the window's own screen stays first");
    let mut light = look(true);
    light.mode = Mode::Light;
    assert!(arrive(&mut live, of(SCREEN, SIZE1, 1, &[Part::Toast], vec![], Some(look(true))), t0));
    assert!(arrive(&mut live, of(MAC2, SIZE2, 1, &[Part::Password], vec![password(SIZE2)], Some(light)), t0));
    assert_eq!(live.own_parts(), ["Toast"], "the second screen's frame does not change what the window's screen shows");
    let first = live.drawing_on(SCREEN).expect("parts on the window's screen");
    assert_eq!(first.shown(), [Part::Toast]);
    assert_eq!(first.look_now().map(|l| l.mode), Some(Mode::Dark), "the window's screen keeps its own look");
    let second = live.drawing_on(MAC2).expect("parts on the second screen");
    assert_eq!(second.shown(), [Part::Password], "the second screen shows what its frame has a slot for");
    assert_eq!(second.look_now().map(|l| l.mode), Some(Mode::Light), "the second screen takes the look its own frame told");
    assert!(!window(&mut live, MAC2, t0).is_empty(), "the window of the second screen is drawn there");
}

#[test]
fn t66_the_server_is_told_every_screen() {
    let (mut live, mut rx) = wired();
    let t0 = Instant::now();
    welcomed(&mut live, Offers::default(), t0);
    sent(&mut rx);
    live.screens(both());
    let told: Vec<_> = sent(&mut rx).into_iter().filter_map(|m| if let ToNet::Screens(s) = m { Some(s) } else { None }).collect();
    assert_eq!(told, [both()], "the server lays out every screen of the Mac");
    live.screens(both());
    assert!(!sent(&mut rx).iter().any(|m| matches!(m, ToNet::Screens(_))), "the same screens again: nothing to tell");
    // The window's screen moves to 60 Hz, then is resized: the second
    // screen is still there in what the server is told.
    assert!(live.refresh(60_000));
    live.resized(1512, 982, 2.0);
    let told: Vec<_> = sent(&mut rx).into_iter().filter_map(|m| if let ToNet::Screens(s) = m { Some(s) } else { None }).collect();
    let mut one = screen(SCREEN, SIZE1);
    one.refresh_mhz = 60_000;
    let refreshed = vec![one.clone(), screen(MAC2, SIZE2)];
    (one.width, one.height, one.scale) = (1512, 982, 2.0);
    assert_eq!(told, [refreshed, vec![one, screen(MAC2, SIZE2)]], "the window's screen changed, the second stays");
}

#[test]
fn t66_shown_and_resync_name_the_screen_of_the_frame() {
    let (mut live, mut rx) = wired();
    let t0 = Instant::now();
    welcomed(&mut live, Offers::default(), t0);
    live.screens(both());
    assert!(arrive(&mut live, of(SCREEN, SIZE1, 1, &[], vec![], None), t0));
    draw(&mut live, t0);
    live.shown();
    let shown = |screen: &str, serial| scene::ToServer::Shown { screen: screen.into(), serial };
    let scenes = |told: Vec<ToNet>| -> Vec<scene::ToServer> { told.into_iter().filter_map(|m| if let ToNet::Scene(s) = m { Some(s) } else { None }).collect() };
    assert_eq!(scenes(sent(&mut rx)), [shown(SCREEN, 1)], "the harness: the window's frame 1 was told shown");
    assert!(arrive(&mut live, of(MAC2, SIZE2, 1, &[], vec![], None), t0), "the second screen takes its frame 1");
    let mut broken = of(MAC2, SIZE2, 2, &[], vec![], None);
    broken.prims = Delta { front: u32::MAX, back: 0, middle: vec![] };
    assert!(!arrive(&mut live, broken, t0), "the second screen's frame 2 does not fit");
    assert_eq!(
        scenes(sent(&mut rx)),
        [shown(MAC2, 1), scene::ToServer::Resync { screen: MAC2.into() }],
        "the second screen's last frame taken is told shown, then its resync: both name that screen"
    );
    draw(&mut live, t0);
    live.shown();
    let again = scenes(sent(&mut rx));
    assert!(!again.contains(&shown(SCREEN, 1)), "the window's screen told its frame 1 already: the second's resync does not make it tell again");
}

#[test]
fn t66_a_press_goes_in_on_every_screen() {
    let (mut live, _rx) = wired();
    let t0 = Instant::now();
    welcomed(&mut live, Offers::default(), t0);
    live.screens(both());
    windows_up(&mut live, t0);
    a_press_goes_in_on(&mut live, MAC2, t0, "one session");
}

#[test]
fn t66_after_a_reconnect_the_screens_are_linked_again() {
    let (mut live, _rx) = wired();
    let t0 = Instant::now();
    welcomed(&mut live, Offers::default(), t0);
    live.screens(both());
    windows_up(&mut live, t0);
    let rest = window(&mut live, MAC2, t0);
    // The button is held down as the link drops: its release never comes.
    let first = window(&mut live, SCREEN, t0);
    left(&mut live, on_submit(&first), true, t0);
    live.tick(t0 + ms(60));
    assert!(window(&mut live, MAC2, t0 + ms(60)) != rest, "the harness: held in on the second screen");

    // A new connection: every screen's parts start over.
    let t1 = t0 + Duration::from_secs(2);
    live.act(Do::Connect { port: 1, fingerprint: "f".into(), auth: Auth::Ticket("t".into()) });
    let (net, _rx2, _) = Net::faked();
    live.net = Some(net);
    for screen in [SCREEN, MAC2] {
        let drawing = live.drawing_on(screen).unwrap_or_else(|| panic!("{screen} is still a screen of the session after the reconnect"));
        assert!(drawing.shown().is_empty() && drawing.look_now().is_none(), "{screen}: nothing until the server says again");
    }
    left(&mut live, (5.0, 5.0), false, t1);
    let t2 = t1 + ms(100);
    let taken = arrive(&mut live, asking(SCREEN, SIZE1, 1), t2) && arrive(&mut live, asking(MAC2, SIZE2, 1), t2);
    assert!(taken, "the harness: the new connection's whole frames are taken");
    draw(&mut live, t2);
    assert!(window(&mut live, MAC2, t2) == rest, "the press held before the reconnect does not stay in on the second screen");
    a_press_goes_in_on(&mut live, MAC2, t2, "after the reconnect");
}

#[test]
fn t66_a_screen_plugged_in_again_is_linked_to_the_others() {
    let (mut live, _rx) = wired();
    let t0 = Instant::now();
    welcomed(&mut live, Offers::default(), t0);
    live.screens(both());
    windows_up(&mut live, t0);
    live.screens(vec![screen(SCREEN, SIZE1)]);
    assert!(live.drawing_on(MAC2).is_none(), "the second screen unplugged: no parts drawn for it");
    let t1 = t0 + Duration::from_secs(1);
    live.screens(both());
    assert!(arrive(&mut live, asking(MAC2, SIZE2, 2), t1), "the harness: the screen plugged in again takes its frame");
    draw(&mut live, t1);
    a_press_goes_in_on(&mut live, MAC2, t1, "plugged in again");
}

#[test]
fn t66_a_frame_of_a_screen_the_session_does_not_have_is_drawn_nowhere_and_logged() {
    // Guard of the old way too: a session of one screen (no `screens`).
    let (mut live, _rx) = wired();
    let t0 = Instant::now();
    welcomed(&mut live, Offers::default(), t0);
    assert!(arrive(&mut live, of(SCREEN, SIZE1, 1, &[Part::Toast], vec![], Some(look(true))), t0));
    assert_eq!(live.own_parts(), ["Toast"], "the harness: the window's screen shows the toast");
    let (_, lines) = logged(|| arrive(&mut live, asking("mac-9", SIZE2, 1), t0));
    assert_eq!(live.own_parts(), ["Toast"], "a frame of a screen the Mac does not have changes nothing on the window's screen");
    assert!(lines.iter().any(|(_, line)| line.contains("mac-9")), "the log names the screen whose frame was dropped: {lines:?}");
}
