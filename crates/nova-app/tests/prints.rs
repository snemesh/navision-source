// SPDX-License-Identifier: FSL-1.1-ALv2
// Copyright (c) 2026 Sergey Nemesh <snemesh@gmail.com>
//! The print of a list of `Prim`s (`nova_app::prints`) and the frames the
//! ten programs' prints tests are drawn with. A print must change with any
//! bit of any number, with order, words and pixels, and never with what is
//! not drawn (a bitmap's id); the etalon is only compared unless
//! `NOVA_PRINTS_WRITE=1` asks to rewrite it. The frames run on a clock of
//! their own, an hour past the wall clock, and wait for a window's threads
//! only as long as they answer.

use nova_app::prints::{assert_steady, check, print, theme, Frames, Mono, WRITE};
use nova_app::{App, Bitmap, Cx, Event, Look, Measure, Mode, Prim, RectF, Strip, Waker};
use nova_paint::TextStyle;
use nova_theme::Color;
use std::panic::{catch_unwind, AssertUnwindSafe};
use std::path::{Path, PathBuf};
use std::sync::{Arc, Mutex};
use std::time::{Duration, Instant};

/// The write switch is the process's environment: tests that read it take turns.
static ENV: Mutex<()> = Mutex::new(());

fn style(size: f32, color: Color) -> TextStyle {
    TextStyle { size, weight: 400, color, mono: false, read: 0, tracking: 0.0, italic: false }
}

fn text(x: f32, words: &str) -> Prim {
    Prim::Text { pos: (x, 20.0), text: words.into(), style: style(13.0, Color::rgba(0.1, 0.2, 0.3, 1.0)) }
}

fn list() -> Vec<Prim> {
    vec![Prim::Clip(Some(RectF::new(0.0, 0.0, 300.0, 200.0))), Prim::Opacity(0.5), text(10.0, "Файлы"), Prim::Clip(None), Prim::Opacity(1.0)]
}

/// An etalon of this test's own, in a folder no other test uses.
fn etalon(name: &str) -> PathBuf {
    let dir = std::env::temp_dir().join(format!("nova-app-prints-{}", std::process::id()));
    std::fs::create_dir_all(&dir).unwrap();
    let path = dir.join(format!("{name}.txt"));
    let _ = std::fs::remove_file(&path);
    path
}

/// `check` as it would run with the write switch `on` (and the rest of
/// the environment as it is); its panic message if it failed.
fn checked(path: &Path, scenes: &[(&str, Vec<Prim>)], write: bool) -> Result<(), String> {
    let _turn = ENV.lock().unwrap_or_else(|e| e.into_inner());
    if write {
        std::env::set_var(WRITE, "1");
    } else {
        std::env::remove_var(WRITE);
    }
    let result = catch_unwind(AssertUnwindSafe(|| check(path, scenes)));
    std::env::remove_var(WRITE);
    result.map_err(|e| e.downcast_ref::<String>().cloned().or_else(|| e.downcast_ref::<&str>().map(|s| s.to_string())).unwrap_or_default())
}

#[test]
fn prints_of_equal_lists_are_equal() {
    assert_eq!(print(&list()), print(&list()), "built twice, printed twice: the same");
    assert_eq!(print(&[]), print(&[]));
    assert_ne!(print(&list()), print(&[]));
}

#[test]
fn prints_take_every_bit_of_a_number() {
    let a = 0.5f32;
    let next = f32::from_bits(a.to_bits() + 1);
    assert_ne!(print(&[Prim::Opacity(a)]), print(&[Prim::Opacity(next)]), "one unit in the last place apart");
    assert_ne!(print(&[Prim::Opacity(0.0)]), print(&[Prim::Opacity(-0.0)]), "−0 is not 0 to a print");
    let at = |x: f32| print(&[text(x, "a")]);
    assert_ne!(at(10.0), at(f32::from_bits(10.0f32.to_bits() + 1)), "a position by its bits");
    let colored = |g: f32| print(&[Prim::Text { pos: (0.0, 0.0), text: "a".into(), style: style(13.0, Color::rgba(0.1, g, 0.3, 1.0)) }]);
    assert_ne!(colored(0.2), colored(f32::from_bits(0.2f32.to_bits() + 1)), "a colour by its bits");
    let sized = |size: f32| print(&[Prim::Text { pos: (0.0, 0.0), text: "a".into(), style: style(size, Color::rgba(0.0, 0.0, 0.0, 1.0)) }]);
    assert_ne!(sized(13.0), sized(13.000001), "a style by its bits");
}

#[test]
fn prints_follow_order_words_and_kind() {
    let mut swapped = list();
    swapped.swap(1, 2);
    assert_ne!(print(&list()), print(&swapped), "drawn in another order");
    assert_ne!(print(&[text(0.0, "Файлы")]), print(&[text(0.0, "Файль")]), "another word");
    assert_ne!(print(&[Prim::Clip(None)]), print(&[Prim::Clip(Some(RectF::new(0.0, 0.0, 0.0, 0.0)))]), "nothing is not an empty rect");
    assert_ne!(print(&[Prim::Opacity(1.0), Prim::Opacity(1.0)]), print(&[Prim::Opacity(1.0)]), "how many");
    // Two lists that would run together if their parts were just joined.
    assert_ne!(print(&[text(0.0, "ab"), text(0.0, "c")]), print(&[text(0.0, "a"), text(0.0, "bc")]), "where one prim ends and the next begins");
}

#[test]
fn prints_see_a_bitmaps_pixels_not_its_id() {
    let rect = RectF::new(0.0, 0.0, 2.0, 1.0);
    let pixels = vec![1, 2, 3, 255, 4, 5, 6, 255];
    let one = Bitmap::new(2, 1, pixels.clone());
    let again = Bitmap::new(2, 1, pixels.clone());
    assert_ne!(one.id(), again.id());
    let drawn = |b: &Bitmap, src: Option<RectF>| print(&[Prim::Bitmap { rect, bitmap: b.clone(), src }]);
    assert_eq!(drawn(&one, None), drawn(&again, None), "the same pixels made twice: the same print");
    let mut other = pixels.clone();
    other[5] = 7;
    assert_ne!(drawn(&one, None), drawn(&Bitmap::new(2, 1, other), None), "one channel of one pixel");
    assert_ne!(drawn(&one, None), drawn(&Bitmap::new(1, 2, pixels), None), "the same bytes in another shape");
    assert_ne!(drawn(&one, None), drawn(&one, Some(RectF::new(0.0, 0.0, 1.0, 1.0))), "a part of them");
}

#[test]
fn prints_check_passes_against_its_own_etalon() {
    let path = etalon("same");
    let scenes = [("покой", list()), ("после прокрутки", vec![text(0.0, "b")])];
    checked(&path, &scenes, true).expect("written");
    let written = std::fs::read_to_string(&path).expect("the etalon is a file");
    assert!(written.contains("покой") && written.contains("после прокрутки"), "it names every scene: {written}");
    assert!(written.contains(&print(&list())), "and holds its print: {written}");
    checked(&path, &scenes, false).expect("the same scenes match");
}

#[test]
fn prints_check_names_the_scene_that_changed_and_leaves_the_etalon() {
    let path = etalon("changed");
    let scenes = [("покой", list()), ("нажата", vec![text(0.0, "b")])];
    checked(&path, &scenes, true).expect("written");
    let before = std::fs::read_to_string(&path).unwrap();
    let moved = [("покой", list()), ("нажата", vec![text(0.5, "b")])];
    let why = checked(&path, &moved, false).expect_err("a scene changed");
    assert!(why.contains("нажата"), "the message names the scene: {why}");
    assert!(!why.contains("покой"), "and only it: {why}");
    assert!(why.contains(WRITE), "and says how to rewrite the etalon: {why}");
    assert_eq!(std::fs::read_to_string(&path).unwrap(), before, "by default the etalon is only read");
}

#[test]
fn prints_check_fails_on_a_scene_added_or_gone() {
    let path = etalon("set");
    checked(&path, &[("покой", list())], true).expect("written");
    let why = checked(&path, &[("покой", list()), ("новая", list())], false).expect_err("a scene the etalon has not seen");
    assert!(why.contains("новая"), "{why}");
    let path = etalon("gone");
    checked(&path, &[("покой", list()), ("старая", list())], true).expect("written");
    let why = checked(&path, &[("покой", list())], false).expect_err("a scene of the etalon no longer made");
    assert!(why.contains("старая"), "{why}");
}

#[test]
fn prints_check_without_an_etalon_fails_and_writes_nothing_unless_asked() {
    let path = etalon("missing");
    let why = checked(&path, &[("покой", list())], false).expect_err("nothing to compare with");
    assert!(why.contains(WRITE), "it says how to make one: {why}");
    assert!(!path.exists(), "and does not make one by itself");
    checked(&path, &[("покой", list())], true).expect("asked: written");
    assert!(path.exists());
    // Rewritten with other prims, the old print is gone.
    checked(&path, &[("покой", vec![text(0.0, "x")])], true).expect("rewritten");
    checked(&path, &[("покой", list())], false).expect_err("the etalon is the new one");
}

#[test]
fn prints_write_switch_is_named() {
    assert_eq!(WRITE, "NOVA_PRINTS_WRITE");
}

/// Marks the copy of this test binary that [`slowed`] starts, and says
/// what it checks: `refuse` or `real`.
const SLOWED: &str = "NOVA_PRINTS_TEST_SLOWED";
/// The etalon that copy checks against.
const SLOWED_ETALON: &str = "NOVA_PRINTS_TEST_ETALON";

/// The test `prints_check_refuses_slowed_motion` run again in a process
/// of its own, with `NOVA_SLOW_MOTION=slow` (animation speed is read
/// once a process, `nova_anim::clock::slowdown`), checking `what`
/// against `etalon`; panics with its output unless it passed.
fn slowed(slow: &str, what: &str, etalon: &Path) {
    let exe = std::env::current_exe().expect("the path of this test binary");
    let args = ["prints_check_refuses_slowed_motion", "--exact", "--nocapture", "--test-threads=1"];
    let run = std::process::Command::new(exe)
        .args(args)
        .env(nova_anim::clock::VAR, slow)
        .env(SLOWED, what)
        .env(SLOWED_ETALON, etalon)
        .env_remove(WRITE)
        .output()
        .expect("this test binary runs");
    let (stdout, stderr) = (String::from_utf8_lossy(&run.stdout), String::from_utf8_lossy(&run.stderr));
    assert!(run.status.success() && stdout.contains("ok. 1 passed"), "{}={slow}, «{what}»: {}\n{stdout}\n{stderr}", nova_anim::clock::VAR, run.status);
}

/// With animations slowed (`NOVA_SLOW_MOTION`) every frame on the way is
/// another than at real speed: `check` fails saying so, and neither
/// compares nor offers to rewrite the etalon, nor writes it when asked.
/// A slowdown of 1 is real speed and checks as ever.
#[test]
fn prints_check_refuses_slowed_motion() {
    match std::env::var(SLOWED).ok().as_deref() {
        Some("refuse") => return refuses_slowed(),
        Some("real") => return checks_at_real_speed(),
        _ => {}
    }
    let path = etalon("slowed");
    let line = format!("{} покой\n", print(&list()));
    std::fs::write(&path, &line).unwrap();
    slowed("4", "refuse", &path);
    assert_eq!(std::fs::read_to_string(&path).unwrap(), line, "the etalon is left as it was");
    slowed("1", "real", &path);
}

/// Inside the slowed copy: a scene that changed, with and without the
/// write switch, and a write to an etalon that is not there.
fn refuses_slowed() {
    let path = PathBuf::from(std::env::var_os(SLOWED_ETALON).expect("the etalon to check"));
    let moved = [("покой", vec![text(0.5, "b")])];
    for write in [false, true] {
        let why = checked(&path, &moved, write).expect_err("slowed motion: no check");
        assert!(why.contains(nova_anim::clock::VAR), "the message names what slows motion (write {write}): {why}");
        assert!(!why.contains(WRITE), "and does not offer to rewrite the etalon with slowed frames (write {write}): {why}");
        assert!(!why.contains("«покой»"), "nor lists scenes as changed (write {write}): {why}");
    }
    let missing = path.with_file_name("slowed-missing.txt");
    let _ = std::fs::remove_file(&missing);
    checked(&missing, &moved, true).expect_err("slowed motion: nothing written");
    assert!(!missing.exists(), "no etalon is made of slowed frames");
}

/// Inside the copy at a slowdown of 1: the etalon matches as ever.
fn checks_at_real_speed() {
    assert_eq!(nova_anim::clock::slowdown(), 1.0);
    let path = PathBuf::from(std::env::var_os(SLOWED_ETALON).expect("the etalon to check"));
    checked(&path, &[("покой", list())], false).expect("real speed: the same scenes match");
}

/// What a frame was drawn at: its time, size, mode and strip.
type Seen = (Instant, (f32, f32), Mode, Option<Strip>);

/// A window that remembers its frames: it moves for `moving` frames after
/// each event, and takes what its thread brings on a wake.
#[derive(Default)]
struct Probe {
    looks: Vec<Seen>,
    /// Settings' motion switch as each frame had it.
    motions: Vec<bool>,
    moving: u32,
    events: Vec<Event>,
    brought: Arc<Mutex<Vec<String>>>,
    shown: Vec<String>,
}

impl App for Probe {
    fn title(&self) -> String {
        "probe".into()
    }
    fn draw(&mut self, look: &Look<'_>, m: &mut dyn Measure, out: &mut Vec<Prim>) {
        self.looks.push((look.now, look.size, look.mode, look.strip));
        self.motions.push(look.motion);
        self.moving = self.moving.saturating_sub(1);
        let style = TextStyle { size: 10.0, weight: 400, color: look.theme.palette(look.mode).text, mono: false, read: 0, tracking: 0.0, italic: false };
        let w = m.text_width("abcd", &style);
        out.push(Prim::Text { pos: (w, self.looks.len() as f32), text: self.shown.join(","), style });
    }
    fn event(&mut self, _cx: &mut Cx, event: Event) {
        self.events.push(event);
        self.moving = 3;
    }
    fn wake(&mut self, _cx: &mut Cx) {
        self.shown.append(&mut self.brought.lock().unwrap());
    }
    fn animating(&self) -> bool {
        self.moving > 0
    }
    fn access(&self, _drawn: &[Prim]) -> Vec<nova_app::access::Node> {
        vec![nova_app::access::Node::new("ok", nova_app::access::Role::Button, "Готово", RectF::new(10.0, 20.0, 40.0, 20.0))]
    }
}

#[test]
fn prints_mono_measures_letters_not_fonts() {
    let st = style(20.0, Color::rgba(0.0, 0.0, 0.0, 1.0));
    assert_eq!(Mono.text_width("Файлы", &st), 5.0 * 20.0 * 0.55, "every letter 0.55 of its size, whatever it is");
    assert_eq!(Mono.text_width("", &st), 0.0);
    let built_in = nova_theme::Theme::from_json(include_str!("../../../design/tokens.json")).unwrap();
    assert_eq!(theme().palette(Mode::Light).text, built_in.palette(Mode::Light).text, "the repository's design tokens, not the machine's");
}

#[test]
fn prints_frames_run_on_their_own_clock() {
    let strip = Some(Strip { height: 52.0, controls: 84.0 });
    let mut f = Frames::new((640.0, 480.0), strip);
    let mut app = Probe::default();
    let before = Instant::now();
    f.frame(&mut app, 16);
    f.frame(&mut app, 100);
    f.mode = Mode::Dark;
    f.frame(&mut app, 0);
    let (t0, size, mode, s) = app.looks[0];
    assert!(t0 >= before + Duration::from_secs(3599), "an hour past the wall clock: what the wall clock timed is at rest");
    assert_eq!((size, mode, s), ((640.0, 480.0), Mode::Light, strip), "the window's size and strip, light by default");
    assert_eq!(app.looks[1].0 - t0, Duration::from_millis(100), "on by exactly what the test says");
    assert_eq!((app.looks[2].0, app.looks[2].2), (app.looks[1].0, Mode::Dark));
    assert_eq!(f.now(), app.looks[2].0);
}

/// Frames move as Settings has motion by default, and with less motion
/// when told: what an app does without motion is printed too.
#[test]
fn prints_frames_draw_with_less_motion_when_asked() {
    let mut f = Frames::new((300.0, 200.0), None);
    let mut app = Probe::default();
    assert!(f.motion, "motion on by default");
    f.frame(&mut app, 16);
    f.motion = false;
    f.frame(&mut app, 16);
    f.click(&mut app, (5.0, 6.0));
    f.settled(&mut app);
    f.motion = true;
    f.frame(&mut app, 16);
    assert_eq!(app.motions, [true, false, false, false, false, true], "each frame as the switch was when it was drawn");
}

#[test]
fn prints_settled_draws_until_nothing_moves() {
    let mut f = Frames::new((300.0, 200.0), None);
    let mut app = Probe::default();
    f.click(&mut app, (5.0, 6.0));
    let last = f.settled(&mut app);
    assert!(!app.animating());
    assert_eq!(app.looks.len(), 3, "a frame per step of the motion, none after");
    assert!(app.looks.windows(2).all(|w| w[1].0 - w[0].0 == Duration::from_millis(16)), "16 ms apart");
    assert!(matches!(&last[0], Prim::Text { pos, .. } if pos.1 == 3.0), "the last frame drawn: {last:?}");
    let click = matches!(app.events[..], [Event::Press { pos: (5.0, 6.0), clicks: 1, .. }, Event::Release { pos: (5.0, 6.0), .. }]);
    assert!(click, "a click is a left press and release: {:?}", app.events);
}

#[test]
fn prints_quiet_waits_for_the_windows_threads() {
    let mut f = Frames::new((300.0, 200.0), None);
    let mut app = Probe::default();
    let (brought, wake): (_, Waker) = (app.brought.clone(), f.waker());
    std::thread::spawn(move || {
        for word in ["один", "два"] {
            std::thread::sleep(Duration::from_millis(60));
            brought.lock().unwrap().push(word.into());
            wake();
        }
    });
    let started = Instant::now();
    let prims = f.quiet(&mut app);
    assert!(matches!(&prims[0], Prim::Text { text, .. } if text == "один,два"), "what the thread brought is in: {prims:?}");
    assert!(started.elapsed() < Duration::from_secs(2), "and it waits no longer than the thread is quiet");
}

#[test]
fn prints_frames_find_and_hold_controls() {
    let mut f = Frames::new((300.0, 200.0), None);
    let mut app = Probe::default();
    let node = f.node(&mut app, |n| n.label == "Готово");
    assert_eq!(node.centre(), (30.0, 30.0));
    f.hold(&mut app, node.centre());
    f.let_go(&mut app, (200.0, 150.0));
    f.wheel(&mut app, (40.0, 50.0), 0.0, 60.0);
    assert!(matches!(app.events[0], Event::Press { pos: (30.0, 30.0), .. }), "held: pressed, not let go: {:?}", app.events);
    let away = matches!(app.events[1..4], [Event::Motion { pos: (200.0, 150.0), .. }, Event::Release { pos: (200.0, 150.0), .. }, Event::Leave]);
    assert!(away, "let go away from it: {:?}", app.events);
    assert!(matches!(app.events[4], Event::Scroll { pos: (40.0, 50.0), dx: 0.0, dy: 60.0, .. }), "{:?}", app.events);
    let missing = catch_unwind(AssertUnwindSafe(|| f.node(&mut Probe::default(), |n| n.label == "Нет такой")));
    let why = missing.expect_err("no such control").downcast::<String>().map(|s| *s).unwrap_or_default();
    assert!(why.contains("Готово"), "the message lists what there is: {why}");
}

#[test]
fn prints_assert_steady_names_what_flickers_or_repeats() {
    let a = [("покой", list()), ("нажата", vec![text(0.0, "b")])];
    assert_steady(&a, &a.clone());
    let fails = |x: &[(&str, Vec<Prim>)], y: &[(&str, Vec<Prim>)]| {
        catch_unwind(AssertUnwindSafe(|| assert_steady(x, y))).expect_err("caught").downcast::<String>().map(|s| *s).unwrap_or_default()
    };
    let other = [("покой", list()), ("нажата", vec![text(1.0, "b")])];
    assert!(fails(&a, &other).contains("нажата"), "drawn otherwise the second time");
    let twice = [("покой", list()), ("нажата", list())];
    let why = fails(&twice, &twice);
    assert!(why.contains("покой") && why.contains("нажата"), "two scenes the same frame: {why}");
    let empty = [("пусто", vec![])];
    assert!(fails(&empty, &empty).contains("пусто"), "a scene that drew nothing");
}

// T57 (test-writer): the checks of the rule of rest, on windows of the
// test's own: one that keeps it passes them, each that breaks it a way
// fails them, naming how.

mod rest {
    use super::*;
    use nova_app::press::Buttons;
    use nova_app::prints::assert_rest;
    use nova_app::{Button, Scroller};
    use nova_paint::hint::{Axis, Hint};
    use nova_paint::{Glass, Ground, Press, Tint};

    const SAVE: RectF = RectF { x: 40.0, y: 40.0, w: 80.0, h: 32.0 };
    const AT: (f32, f32) = (80.0, 56.0);

    #[derive(Clone, Copy, PartialEq)]
    enum Way {
        /// Through `Buttons`, its glass pressable: keeps the rule.
        Kept,
        /// Its own depth while held, whatever the viewer took.
        OwnPress,
        /// A glass not made pressable: no `Hint::Press`.
        Unhinted,
        /// Pressable, but the press is taken 300 px below it.
        Elsewhere,
    }

    struct Pane {
        way: Way,
        buttons: Buttons<u8>,
        held: bool,
    }

    fn pane(way: Way) -> Pane {
        Pane { way, buttons: Buttons::default(), held: false }
    }

    fn hit(way: Way, pos: (f32, f32)) -> bool {
        let r = if way == Way::Elsewhere { RectF { y: SAVE.y + 300.0, ..SAVE } } else { SAVE };
        pos.0 >= r.x && pos.0 < r.x + r.w && pos.1 >= r.y && pos.1 < r.y + r.h
    }

    impl App for Pane {
        fn title(&self) -> String {
            "pane".into()
        }
        fn draw(&mut self, look: &Look<'_>, _m: &mut dyn Measure, out: &mut Vec<Prim>) {
            self.buttons.frame(look.now, look.motion, |_| true);
            let glass = Glass::button(SAVE.h, Tint::Clear, &Ground::new(look.theme.palette(look.mode), false));
            let press = match self.way {
                Way::OwnPress if self.held => Press { depth: 1.0, light: 1.0, at: (0.5, 0.5) },
                _ => self.buttons.look(&0),
            };
            let glass = if self.way == Way::Unhinted { glass } else { glass.pressed(press) };
            out.extend(glass.prims("save", SAVE));
        }
        fn event(&mut self, _cx: &mut Cx, event: Event) {
            match event {
                Event::Press { pos, button: Button::Left, .. } if hit(self.way, pos) => {
                    self.buttons.press(0, SAVE, pos);
                    self.held = true;
                }
                Event::Motion { pos, .. } => {
                    let on = hit(self.way, pos).then_some((&0, SAVE));
                    self.buttons.follow(on, pos);
                }
                Event::Release { pos, .. } => {
                    let on = hit(self.way, pos).then_some(&0);
                    self.buttons.release(on);
                    self.held = false;
                }
                _ => {}
            }
        }
        fn animating(&self) -> bool {
            self.buttons.moving()
        }
    }

    fn frames() -> Frames {
        let mut f = Frames::new((400.0, 400.0), None);
        f.remote = true;
        f
    }

    /// What `body` panicked with; none if it did not.
    fn failed(body: impl FnOnce()) -> Option<String> {
        let e = catch_unwind(AssertUnwindSafe(body)).err()?;
        Some(e.downcast_ref::<String>().cloned().or_else(|| e.downcast_ref::<&str>().map(|s| s.to_string())).unwrap_or_default())
    }

    #[test]
    fn remote_rest_hints_only_in_remote_frames() {
        let mut w = pane(Way::Kept);
        let mut f = Frames::new((400.0, 400.0), None);
        f.frame(&mut w, 16);
        assert!(f.hints().is_empty(), "a local frame records nothing");
        f.remote = true;
        f.frame(&mut w, 16);
        let presses: Vec<_> = f.hints().iter().filter_map(|h| if let Hint::Press { id, rect, .. } = h { Some((id.clone(), *rect)) } else { None }).collect();
        assert_eq!(presses, [("save".to_string(), SAVE)], "the pressable glass, where it is drawn");
    }

    #[test]
    fn remote_rest_kept_passes() {
        let mut w = pane(Way::Kept);
        let mut f = frames();
        f.assert_press_rests(&mut w, AT, "kept");
        let last = f.settled(&mut w);
        assert_eq!(f.assert_presses_local(&mut w, &last, "kept"), 1, "its one glass tried");
        assert!(f.remote, "remote again after");
    }

    #[test]
    fn remote_rest_own_press_fails() {
        let mut w = pane(Way::OwnPress);
        let mut f = frames();
        let why = failed(|| f.assert_press_rests(&mut w, AT, "own")).expect("a glass pressed in the remote frame fails");
        assert!(why.contains("own") && why.contains("held 16 ms") && why.contains("save"), "says what, when, which prim: {why}");
    }

    #[test]
    fn remote_rest_unhinted_glass_fails() {
        let mut w = pane(Way::Unhinted);
        let mut f = frames();
        let why = failed(|| f.assert_press_rests(&mut w, AT, "plain")).expect("a button the Mac cannot press fails");
        assert!(why.contains("no Hint::Press holds"), "{why}");
    }

    #[test]
    fn remote_rest_press_taken_elsewhere_fails() {
        let mut w = pane(Way::Elsewhere);
        let mut f = frames();
        let last = f.settled(&mut w);
        let why = failed(|| {
            f.assert_presses_local(&mut w, &last, "elsewhere");
        })
        .expect("a hinted glass the window does not press at its place fails");
        assert!(why.contains("«save»") && why.contains("do not press it"), "{why}");
    }

    /// A list at rest at its top, its scroller keyed and hinted or not.
    struct List {
        scroller: Scroller,
        at: f32,
    }

    const VIEW: RectF = RectF { x: 0.0, y: 0.0, w: 400.0, h: 400.0 };

    impl App for List {
        fn title(&self) -> String {
            "list".into()
        }
        fn draw(&mut self, look: &Look<'_>, _m: &mut dyn Measure, out: &mut Vec<Prim>) {
            let wanted = self.scroller.frame(look, self.at);
            self.at = wanted.clamp(0.0, 600.0);
            self.scroller.laid(self.at);
            let y = 10.0 - self.at - self.scroller.over();
            let from = out.len() as u32;
            out.push(Prim::Clip(Some(VIEW)));
            out.push(Prim::Text { pos: (10.0, y), text: "строка".into(), style: style(13.0, Color::rgba(0.0, 0.0, 0.0, 1.0)) });
            out.push(Prim::Clip(None));
            self.scroller.hint(Axis::Vertical, (from + 1, from + 2), VIEW, 600.0);
        }
        fn event(&mut self, _cx: &mut Cx, event: Event) {
            if let Event::Scroll { dy, source, time, stop, .. } = event {
                self.scroller.scroll(dy, source, time, stop);
            }
        }
        fn animating(&self) -> bool {
            self.scroller.moving()
        }
    }

    #[test]
    fn remote_rest_hinted_list_does_not_stretch() {
        let mut w = List { scroller: Scroller::default().keyed("list"), at: 0.0 };
        frames().assert_no_stretch(&mut w, (200.0, 200.0), -60.0, "keyed");
    }

    #[test]
    fn remote_rest_list_moving_itself_fails() {
        let mut w = List { scroller: Scroller::default(), at: 0.0 };
        let mut f = frames();
        let why = failed(|| f.assert_no_stretch(&mut w, (200.0, 200.0), -60.0, "unkeyed")).expect("a view stretched in the remote frame fails");
        assert!(why.contains("unkeyed") && why.contains("past the edge") && why.contains("строка"), "{why}");
    }

    #[test]
    fn remote_rest_names_the_first_prim_apart() {
        assert_rest("same", &list(), &list());
        let mut moved = list();
        moved[2] = text(11.0, "Файлы");
        let why = failed(|| assert_rest("moved", &moved, &list())).expect("frames apart fail");
        assert!(why.contains("moved") && why.contains("first apart at 2"), "{why}");
        let why = failed(|| assert_rest("short", &list()[..3], &list())).expect("a shorter frame fails");
        assert!(why.contains("one ends first"), "{why}");
    }
}

/// A window whose thread answers the moment its frames come to rest: it
/// lets its job go just as [`Frames::quiet`] starts looking for wakes.
struct Racer {
    go: Arc<std::sync::atomic::AtomicBool>,
    brought: Arc<Mutex<u32>>,
    shown: u32,
}

impl App for Racer {
    fn title(&self) -> String {
        "racer".into()
    }
    fn draw(&mut self, _look: &Look<'_>, _m: &mut dyn Measure, _out: &mut Vec<Prim>) {}
    fn event(&mut self, _cx: &mut Cx, _event: Event) {}
    fn wake(&mut self, _cx: &mut Cx) {
        self.shown += std::mem::take(&mut *self.brought.lock().unwrap());
    }
    /// The last look of `settled`: the thread is let go now.
    fn animating(&self) -> bool {
        self.go.store(true, std::sync::atomic::Ordering::Release);
        false
    }
}

/// A job that sends its wake and is let go between `quiet`'s look at the
/// wakes and its look at the count still has its answer taken in: the
/// wake is in by then, and none is taken without waking the window (#1200).
/// The two looks are nanoseconds apart, so the race is run many times.
#[test]
fn prints_quiet_takes_in_a_wake_sent_as_it_looks() {
    use std::sync::atomic::{AtomicBool, Ordering};
    let mut f = Frames::new((300.0, 200.0), None).counted();
    let go = Arc::new(AtomicBool::new(false));
    let mut app = Racer { go: go.clone(), brought: Arc::default(), shown: 0 };
    // Other windows' jobs come and go meanwhile: `quiet`'s look at the count
    // waits its turn for the list of jobs, and the race window widens.
    let done = Arc::new(AtomicBool::new(false));
    let others: Vec<_> = (0..4)
        .map(|_| {
            let done = done.clone();
            std::thread::spawn(move || {
                let other: Waker = Arc::new(|| {});
                while !done.load(Ordering::Relaxed) {
                    drop(nova_app::jobs::Job::start(&other));
                }
            })
        })
        .collect();
    const RACES: u32 = 1000;
    for race in 1..=RACES {
        go.store(false, Ordering::Release);
        let (go, brought) = (go.clone(), app.brought.clone());
        let thread = nova_app::jobs::spawn("prints-race", f.waker(), move || {
            while !go.load(Ordering::Acquire) {
                std::hint::spin_loop();
            }
            *brought.lock().unwrap() += 1;
        })
        .unwrap();
        f.quiet(&mut app);
        thread.join().unwrap();
        if app.shown != race {
            done.store(true, Ordering::Relaxed);
            panic!("race {race}: quiet came back with the thread's answer not taken in");
        }
    }
    done.store(true, Ordering::Relaxed);
    others.into_iter().for_each(|t| t.join().unwrap());
}
