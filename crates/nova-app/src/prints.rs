// SPDX-License-Identifier: FSL-1.1-ALv2
// Copyright (c) 2026 Sergey Nemesh <snemesh@gmail.com>
//! Prints of what a window draws, for the programs' tests: [`print`] of a
//! list of [`Prim`]s, an etalon of named scenes beside a crate
//! ([`check`]), and the frames a window is driven on ([`Frames`]): a clock
//! of its own, the repository's design tokens ([`theme`]) and letters of
//! one width ([`Mono`]), so that a print is the same on every machine.
//!
//! A print takes every field of every prim, numbers by their bits, a
//! bitmap by its size and pixels (never by its id, which is new for each
//! one made), and is a 64-bit FNV-1a hash of all that: the same on every
//! run and every machine, unlike `std`'s hashers.

use crate::{access, App, Button, Cx, Event, Look, Measure, Mode, Mods, Prim, ScrollSource, Strip, Theme, Waker};
use nova_anim::RectF;
use nova_paint::{BackdropStyle, OrbChannels, OrbView, PlateStyle, ShadowStyle, TextStyle, WallpaperLook};
use nova_theme::Color;
use std::hash::{Hash, Hasher};
use std::path::Path;
use std::sync::{mpsc, Arc, Mutex};
use std::time::{Duration, Instant};

/// The environment variable that, set to `1`, makes [`check`] rewrite the
/// etalon instead of comparing with it.
pub const WRITE: &str = "NOVA_PRINTS_WRITE";

// T57 (test-writer): the rule of rest — frames drawn for a viewer that took
// every kind of hint, and what checks them.
mod rest;
pub use rest::{assert_rest, every_kind, glass, glass_of, presses, remotely, segments, AWAY};

/// 64-bit FNV-1a over bytes fed in order.
struct Fnv(u64);

impl Hasher for Fnv {
    fn write(&mut self, bytes: &[u8]) {
        for b in bytes {
            self.0 ^= u64::from(*b);
            self.0 = self.0.wrapping_mul(0x0100_0000_01b3);
        }
    }

    fn finish(&self) -> u64 {
        self.0
    }
}

impl Fnv {
    fn n(&mut self, n: u64) {
        self.write(&n.to_le_bytes());
    }

    fn f(&mut self, x: f32) {
        self.write(&x.to_bits().to_le_bytes());
    }

    fn b(&mut self, on: bool) {
        self.write(&[u8::from(on)]);
    }

    /// A string with its length, so that two never run together.
    fn s(&mut self, s: &str) {
        self.n(s.len() as u64);
        self.write(s.as_bytes());
    }

    fn color(&mut self, c: &Color) {
        let Color { r, g, b, a } = *c;
        for x in [r, g, b, a] {
            self.f(x);
        }
    }

    fn rect(&mut self, r: &RectF) {
        let RectF { x, y, w, h } = *r;
        for v in [x, y, w, h] {
            self.f(v);
        }
    }

    fn maybe_rect(&mut self, r: &Option<RectF>) {
        self.b(r.is_some());
        if let Some(r) = r {
            self.rect(r);
        }
    }

    fn plate(&mut self, p: &PlateStyle) {
        let PlateStyle {
            radius,
            top,
            bottom,
            across,
            rim,
            edge_in,
            ring,
            ring_w,
            sheen,
            shade,
            rim_w,
            edge_w,
            lit,
            bloom,
            glow,
            glow_w,
            spot,
            spot_mid,
            spot_at,
            grow,
            outline,
            hollow,
        } = p;
        self.b(*across);
        for c in [top, bottom, rim, edge_in, ring, sheen, shade, lit, bloom, glow, spot, spot_mid, outline] {
            self.color(c);
        }
        for x in [radius, ring_w, rim_w, edge_w, glow_w, &spot_at.0, &spot_at.1, grow, hollow] {
            self.f(*x);
        }
    }

    fn shadow(&mut self, s: &ShadowStyle) {
        let ShadowStyle { radius, offset_y, blur, spread, color } = s;
        for x in [radius, offset_y, blur, spread] {
            self.f(*x);
        }
        self.color(color);
    }

    fn backdrop(&mut self, s: &BackdropStyle) {
        let BackdropStyle { radius, blur, saturate, ground, lens, alpha, veil, veil_in } = s;
        for x in [radius, blur, saturate, lens, alpha, veil_in] {
            self.f(*x);
        }
        self.color(ground);
        self.color(veil);
    }

    fn text(&mut self, t: &TextStyle) {
        let TextStyle { size, weight, color, mono, read, tracking, italic } = t;
        self.f(*size);
        self.n(u64::from(*weight));
        self.color(color);
        self.b(*mono);
        // Only a window's own reading family counts: prints of the UI's stay as they were.
        if *read != 0 {
            self.n(u64::from(*read));
        }
        self.f(*tracking);
        self.b(*italic);
    }

    fn orb(&mut self, o: &OrbView) {
        let OrbView { phase, level, time, opacity, motion, channels } = o;
        self.n(*phase as u64);
        for x in [level, time, opacity] {
            self.f(*x);
        }
        self.b(*motion);
        let OrbChannels { energy, speed, glow, off_mul, sat, level, flow, hue_shift, kick, time } = channels;
        for x in [energy, speed, glow, off_mul, sat, level, flow, hue_shift, kick, time] {
            self.f(*x);
        }
    }

    fn wallpaper(&mut self, w: &WallpaperLook) {
        let WallpaperLook { style, base, colors, dark } = w;
        self.n(*style as u64);
        self.color(base);
        for c in colors {
            self.color(c);
        }
        self.b(*dark);
    }

    fn prim(&mut self, p: &Prim) {
        match p {
            Prim::Shadow { id, frame, style } => {
                self.n(0);
                self.s(id);
                self.rect(frame);
                self.shadow(style);
            }
            Prim::Plate { id, rect, style } => {
                self.n(1);
                self.s(id);
                self.rect(rect);
                self.plate(style);
            }
            Prim::Backdrop { id, rect, style } => {
                self.n(2);
                self.s(id);
                self.rect(rect);
                self.backdrop(style);
            }
            Prim::Content { window } => {
                self.n(3);
                self.n(window.0);
            }
            Prim::Text { pos, text, style } => {
                self.n(4);
                self.f(pos.0);
                self.f(pos.1);
                self.s(text);
                self.text(style);
            }
            Prim::Icon { rect, icon, color } => {
                self.n(5);
                self.rect(rect);
                // The derived `Hash`: the variant's index, then its number.
                icon.hash(self);
                self.color(color);
            }
            Prim::Orb { rect, view } => {
                self.n(6);
                self.rect(rect);
                self.orb(view);
            }
            Prim::Bitmap { rect, bitmap, src } => {
                self.n(7);
                self.rect(rect);
                self.n(u64::from(bitmap.width));
                self.n(u64::from(bitmap.height));
                self.write(&bitmap.rgba);
                self.maybe_rect(src);
            }
            Prim::Wallpaper { id, rect, radius, look } => {
                self.n(8);
                self.s(id);
                self.rect(rect);
                self.f(*radius);
                self.wallpaper(look);
            }
            Prim::Layers(slot) => {
                self.n(9);
                self.n(*slot as u64);
            }
            Prim::Opacity(o) => {
                self.n(10);
                self.f(*o);
            }
            Prim::Clip(clip) => {
                self.n(11);
                self.maybe_rect(clip);
            }
            Prim::TextEffect { blur } => {
                self.n(12);
                self.f(*blur);
            }
        }
    }
}

/// The print of `prims`: 16 hex digits that change with any bit of any
/// number, any letter, the order and the count of the prims, and a
/// bitmap's pixels and shape.
pub fn print(prims: &[Prim]) -> String {
    let mut h = Fnv(0xcbf2_9ce4_8422_2325);
    h.n(prims.len() as u64);
    for p in prims {
        h.prim(p);
    }
    format!("{:016x}", h.finish())
}

/// Compares the prints of `scenes` with the etalon at `etalon` (a line
/// «print name» each) and panics naming every scene that differs, is new
/// or is gone. With [`WRITE`]`=1` it writes the etalon instead.
///
/// With animations slowed ([`nova_anim::clock::VAR`]) every frame on the
/// way is another than at real speed: it panics saying so, and neither
/// compares nor writes.
pub fn check(etalon: &Path, scenes: &[(&str, Vec<Prim>)]) {
    let slow = nova_anim::clock::slowdown();
    if slow != 1.0 {
        let var = nova_anim::clock::VAR;
        let why = format!("animations run {slow} times slower ({var} is set): frames on the way differ from real speed");
        panic!("{why}, so {} is neither compared nor written; run without {var}", etalon.display());
    }
    let mine: Vec<(&str, String)> = scenes.iter().map(|(name, prims)| (*name, print(prims))).collect();
    if std::env::var_os(WRITE).is_some_and(|v| v == "1") {
        let text: String = mine.iter().map(|(name, p)| format!("{p} {name}\n")).collect();
        if let Err(e) = std::fs::write(etalon, text) {
            panic!("could not write the etalon {}: {e}", etalon.display());
        }
        return;
    }
    let text = match std::fs::read_to_string(etalon) {
        Ok(text) => text,
        Err(e) => panic!("no etalon {} ({e}): {WRITE}=1 writes it", etalon.display()),
    };
    let theirs: Vec<(&str, &str)> = text.lines().filter_map(|l| l.split_once(' ')).map(|(p, name)| (name, p)).collect();
    let mut bad = Vec::new();
    for (name, p) in &mine {
        match theirs.iter().find(|(n, _)| n == name) {
            Some((_, q)) if q == p => {}
            Some((_, q)) => bad.push(format!("«{name}» {q} → {p}")),
            None => bad.push(format!("«{name}» is new")),
        }
    }
    for (name, _) in &theirs {
        if !mine.iter().any(|(n, _)| n == name) {
            bad.push(format!("«{name}» is gone"));
        }
    }
    if !bad.is_empty() {
        panic!("prints differ from {}: {}; if the change is meant to show, {WRITE}=1 rewrites it", etalon.display(), bad.join(", "));
    }
}

/// Panics unless every scene of `first` printed as in `second`, drew
/// something, and differs from every other scene: a frame taken at rest,
/// not on the way, and one that shows what its scene is about.
pub fn assert_steady(first: &[(&str, Vec<Prim>)], second: &[(&str, Vec<Prim>)]) {
    let names = |s: &[(&str, Vec<Prim>)]| s.iter().map(|(n, _)| n.to_string()).collect::<Vec<_>>();
    if names(first) != names(second) {
        panic!("the scenes differ: {:?} then {:?}", names(first), names(second));
    }
    let prints: Vec<String> = first.iter().map(|(_, p)| print(p)).collect();
    let mut bad = Vec::new();
    for (i, ((name, prims), (_, again))) in first.iter().zip(second).enumerate() {
        if prims.is_empty() {
            bad.push(format!("«{name}» drew nothing"));
        }
        if prints[i] != print(again) {
            bad.push(format!("«{name}» drew otherwise the second time"));
        }
        for (j, (other, _)) in first.iter().enumerate().skip(i + 1) {
            if prints[i] == prints[j] {
                bad.push(format!("«{name}» and «{other}» are the same frame"));
            }
        }
    }
    if !bad.is_empty() {
        panic!("scenes are not steady and distinct: {}", bad.join(", "));
    }
}

/// Marks the copy of a test binary that [`alone`] starts.
const CHILD: &str = "NOVA_PRINTS_CHILD";

/// One child of [`alone`] at a time.
static ONE: Mutex<()> = Mutex::new(());

/// `body`, the work of the test `test`, done in a process of its own:
/// the calling test binary started again for that test alone, with
/// [`CHILD`] set and the rest of the environment ([`WRITE`] among it)
/// as it is. What the scenes put in the environment is then never seen
/// by the other tests, which run beside these in one process.
/// The parent holds [`ONE`] while its child runs and fails with the
/// child's output if that fails or finds no such test.
pub fn alone(test: &str, body: impl FnOnce()) {
    if std::env::var_os(CHILD).is_some() {
        return body();
    }
    let _one = ONE.lock().unwrap_or_else(|e| e.into_inner());
    let args = [test, "--exact", "--nocapture", "--test-threads=1"];
    let exe = std::env::current_exe().expect("the path of this test binary");
    let run = std::process::Command::new(exe).args(args).env(CHILD, "1").output().expect("this test binary runs");
    let (stdout, stderr) = (String::from_utf8_lossy(&run.stdout), String::from_utf8_lossy(&run.stderr));
    assert!(run.status.success() && stdout.contains("ok. 1 passed"), "«{test}» alone: {}\n{stdout}\n{stderr}", run.status);
}

/// [`check`] of `scenes` against `prints.txt` in the crate folder `dir`
/// (`env!("CARGO_MANIFEST_DIR")`), done [`alone`] as the test `test`.
pub fn check_alone(test: &str, dir: &str, scenes: impl FnOnce() -> Vec<(&'static str, Vec<Prim>)>) {
    alone(test, || check(&Path::new(dir).join("prints.txt"), &scenes()));
}

/// Every letter `0.55` of its size wide, whatever font it would be set in.
pub struct Mono;

impl Measure for Mono {
    fn text_width(&mut self, text: &str, style: &TextStyle) -> f32 {
        text.chars().count() as f32 * style.size * 0.55
    }
}

/// The repository's design tokens, not the machine's.
pub fn theme() -> Theme {
    match Theme::from_json(include_str!("../../../design/tokens.json")) {
        Ok(theme) => theme,
        Err(e) => panic!("design/tokens.json: {e:?}"),
    }
}

/// The frames a window is drawn on: light by default ([`Frames::mode`]),
/// with motion on ([`Frames::motion`]), focused, at scale 1, on a clock
/// that starts an hour past the wall clock (what the wall clock timed is
/// at rest by then) and moves only by what the test says. Dates come out
/// in UTC.
pub struct Frames {
    pub mode: Mode,
    /// Settings' motion switch, as [`Look::motion`] gives it to the
    /// window: off, the window draws what it does with less motion.
    pub motion: bool,
    /// Drawn as `nova-app`'s scene draws for a viewer that took every
    /// kind of hint ([`rest`]); off by default, so prints stay as they are.
    pub remote: bool,
    /// The keys of the `Scroll` hints remote frames put, as the scene's.
    hinted: std::collections::HashSet<String>,
    /// The hints the last remote frame put.
    hints: Vec<nova_paint::hint::Hint>,
    size: (f32, f32),
    strip: Option<Strip>,
    theme: Theme,
    now: Instant,
    woke: mpsc::Receiver<()>,
    /// The one waker of the window: its jobs are counted by it ([`crate::jobs`]).
    waker: Waker,
    /// How long the window's threads may be silent, no job in flight,
    /// before it counts as quiet: [`QUIET`], or none ([`Frames::counted`]).
    silence: Duration,
}

/// How long a window's threads may be silent, with no job of theirs in
/// flight ([`crate::jobs`]), before it counts as quiet: a thread spawned
/// without a [`crate::jobs::Job`] still gets this long (none for a window
/// whose threads all count theirs, [`Frames::counted`]).
const QUIET: Duration = Duration::from_millis(250);
/// How long [`Frames::quiet`] waits for its window's jobs to end before it
/// looks for a wake again: a job the window holds itself (Files' reads,
/// `nova-files-app`) ends only once the window is woken. Short, as a wake
/// waits no longer than this to be taken in; it ends the moment the last job does.
const LOOK_AGAIN: Duration = Duration::from_millis(5);
/// Wakes [`Frames::quiet`] takes in before it calls the window restless:
/// far past what any window's threads answer one view with.
const MAX_WAKES: usize = 2000;
/// How long [`Frames::quiet`] and [`Frames::quiet_until`] wait for a
/// worker's result: `nova_jobs`'s, far past a picture's decoding in a debug
/// build on a loaded runner, so only a worker that never answers reaches it.
const PATIENCE: Duration = nova_jobs::PATIENCE;

/// A waker for a part of a window tested without [`Frames`] (a cache over
/// a worker): it wakes nothing, and the jobs its threads take are counted
/// by it for [`rest`].
pub fn waker() -> Waker {
    std::sync::Arc::new(|| {})
}

/// Wait until no job counted by `wake` is in flight: for a part of a
/// window over a worker (a cache, a reader) tested without [`Frames`]. A job
/// still at it after [`PATIENCE`] fails the test.
pub fn rest(wake: &Waker) {
    nova_jobs::rest(wake);
}

impl Frames {
    /// Frames of a window of `size` with the title strip `strip`.
    pub fn new(size: (f32, f32), strip: Option<Strip>) -> Self {
        utc();
        let (tx, woke) = mpsc::channel();
        let now = Instant::now() + Duration::from_secs(3600);
        let waker: Waker = Arc::new(move || {
            if tx.send(()).is_err() {
                tracing::debug!("prints: a window woke frames that are gone");
            }
        });
        let theme = theme();
        let hinted = Default::default();
        Frames { mode: Mode::Light, motion: true, remote: false, hinted, hints: Vec::new(), size, strip, theme, now, woke, waker, silence: QUIET }
    }

    /// Every thread of the window counts the job it does for it
    /// ([`crate::jobs::spawn`], [`crate::worker`]): it is quiet once none is
    /// in flight and no wake waits, with no [`QUIET`] silence to sit out.
    /// What a service tells the window by itself later (a session's new
    /// entries, a list that changed) is news, not an answer: a test that
    /// waits for news waits for what it shows ([`Frames::quiet_until`]).
    pub fn counted(mut self) -> Self {
        self.silence = Duration::ZERO;
        self
    }

    /// The waker to give the window: [`Frames::quiet`] waits for it, and
    /// for the jobs counted by it.
    pub fn waker(&self) -> Waker {
        self.waker.clone()
    }

    /// The time of the last frame.
    pub fn now(&self) -> Instant {
        self.now
    }

    /// The theme the frames are drawn in.
    pub fn theme(&self) -> &Theme {
        &self.theme
    }

    /// The window drawn `ms` after the last frame.
    pub fn frame(&mut self, app: &mut dyn App, ms: u64) -> Vec<Prim> {
        self.now += Duration::from_millis(ms);
        let (size, mode, now, motion, strip) = (self.size, self.mode, self.now, self.motion, self.strip);
        let look = Look { size, theme: &self.theme, mode, focused: true, scale: 1.0, now, motion, strip };
        let mut out = Vec::new();
        if self.remote {
            self.hints = rest::drawn(&mut self.hinted, size.1, || app.draw(&look, &mut Mono, &mut out));
        } else {
            app.draw(&look, &mut Mono, &mut out);
        }
        out
    }

    /// Frames 16 ms apart until nothing moves; the last one.
    pub fn settled(&mut self, app: &mut dyn App) -> Vec<Prim> {
        let mut prims = self.frame(app, 16);
        for _ in 0..600 {
            if !app.animating() {
                return prims;
            }
            prims = self.frame(app, 16);
        }
        panic!("the window «{}» keeps moving after 600 frames", app.title());
    }

    /// [`Frames::settled`], then again after each wake of the window's
    /// threads, until no job of theirs is in flight and they are silent
    /// for [`QUIET`]; the last frame. A job still at it after
    /// [`PATIENCE`] fails the test, naming the window.
    pub fn quiet(&mut self, app: &mut dyn App) -> Vec<Prim> {
        self.quiet_in(app, &mut Cx::default())
    }

    /// [`Frames::quiet`], the window woken in `cx`: what it asks of the
    /// shell meanwhile (a launch, a redraw) stays there for the test.
    pub fn quiet_in(&mut self, app: &mut dyn App, cx: &mut Cx) -> Vec<Prim> {
        let mut prims = self.settled(app);
        let start = Instant::now();
        let mut wakes = 0;
        loop {
            // The count before the wakes: a job sends its wake before it is
            // let go, so with none in flight every wake of theirs is in the
            // channel by the look after. The other way round, a job let go
            // between the two looks had its wake taken unseen (#1200).
            let jobs = crate::jobs::in_flight(&self.waker);
            // A wake waits: the window takes its answers in (and lets go of
            // the jobs it holds itself until then, as Files' reads). A thread
            // that counts no job has `silence` to speak.
            let woke = self.woke.try_recv().is_ok();
            let spoke = !woke && jobs == 0 && !self.silence.is_zero() && self.woke.recv_timeout(self.silence).is_ok();
            if woke || spoke {
                wakes += usize::from(woke);
                if wakes > MAX_WAKES {
                    panic!("the window «{}» never comes to rest: its threads keep waking it", app.title());
                }
                while self.woke.try_recv().is_ok() {}
                app.wake(cx);
                prims = self.settled(app);
                continue;
            }
            if jobs == 0 {
                // No job in flight and no wake: quiet, unless a thread that
                // counts none started a job meanwhile.
                if crate::jobs::in_flight(&self.waker) == 0 {
                    return prims;
                }
                continue;
            }
            if start.elapsed() > PATIENCE {
                panic!("the window «{}» has {jobs} job(s) in flight after {} s: a thread of it never answered", app.title(), PATIENCE.as_secs());
            }
            // A job in flight: its end, or its wake (a job the window holds
            // itself ends only once the window is woken).
            crate::jobs::wait_idle(&self.waker, LOOK_AGAIN);
        }
    }

    /// [`Frames::quiet`] until the frame shows what `done` looks for: a
    /// worker slower than [`QUIET`] (a big picture decoded in a debug
    /// build on a busy runner) is waited for, up to [`PATIENCE`], instead
    /// of the frame before its work landed being taken.
    pub fn quiet_until(&mut self, app: &mut dyn App, done: impl Fn(&[Prim]) -> bool) -> Vec<Prim> {
        let start = Instant::now();
        loop {
            let prims = self.quiet(app);
            if done(&prims) {
                return prims;
            }
            if start.elapsed() > PATIENCE {
                panic!("the window «{}» did not show what was waited for in {} s", app.title(), PATIENCE.as_secs());
            }
            // Its worker is still at it: the next wake brings its work.
            if self.woke.recv_timeout(PATIENCE.saturating_sub(start.elapsed())).is_ok() {
                while self.woke.try_recv().is_ok() {}
                app.wake(&mut Cx::default());
            }
        }
    }

    /// The control of the window's next frame that `what` picks.
    pub fn node(&mut self, app: &mut dyn App, what: impl Fn(&access::Node) -> bool) -> access::Node {
        let drawn = self.frame(app, 16);
        let nodes = app.access(&drawn);
        match nodes.iter().find(|n| what(n)) {
            Some(n) => n.clone(),
            None => {
                let there: Vec<_> = nodes.iter().map(|n| (n.role, n.label.as_str(), n.key.as_str())).collect();
                panic!("no such control among {there:?}");
            }
        }
    }

    /// A left click at `pos`.
    pub fn click(&mut self, app: &mut dyn App, pos: (f32, f32)) {
        self.hold(app, pos);
        app.event(&mut Cx::default(), Event::Release { pos, button: Button::Left, mods: Mods::default() });
    }

    /// The left button pressed at `pos` and held.
    pub fn hold(&mut self, app: &mut dyn App, pos: (f32, f32)) {
        app.event(&mut Cx::default(), Event::Press { pos, button: Button::Left, clicks: 1, mods: Mods::default() });
    }

    /// The held button moved to `pos`, let go there, and the pointer gone.
    pub fn let_go(&mut self, app: &mut dyn App, pos: (f32, f32)) {
        app.event(&mut Cx::default(), Event::Motion { pos, mods: Mods::default() });
        app.event(&mut Cx::default(), Event::Release { pos, button: Button::Left, mods: Mods::default() });
        app.event(&mut Cx::default(), Event::Leave);
    }

    /// A turn of the mouse wheel at `pos` by (`dx`, `dy`).
    pub fn wheel(&mut self, app: &mut dyn App, pos: (f32, f32), dx: f32, dy: f32) {
        app.event(&mut Cx::default(), Event::Scroll { pos, dx, dy, mods: Mods::default(), source: ScrollSource::Wheel, time: 1000, stop: false });
    }
}

// What the programs' tests of scrolling by the viewer (`scroll_reach`)
// drive a window with. Only for tests, behind the `prints` feature.

/// What a window drew while its viewer scrolled its keyed parts itself
/// ([`Frames::viewed`]).
pub struct Viewed {
    pub prims: Vec<Prim>,
    /// The hints the draw put (the viewer took scrolling only).
    pub hints: Vec<nova_paint::hint::Hint>,
    /// The keys whose scroller was laid out in this draw.
    pub worked: std::collections::HashSet<String>,
    /// The keys whose offset, put by the viewer, a scroller took.
    pub taken: std::collections::HashSet<String>,
    /// The keys the app put elsewhere itself, the viewer's offset aside.
    pub moved: std::collections::HashSet<String>,
}

impl Frames {
    /// The window drawn `ms` after the last frame as a scene whose viewer
    /// took scrolling (`Hint::Scroll`) and scrolls the parts of `put`
    /// (key, offset) itself: their scrollers lay out at those offsets and
    /// move nothing themselves, and [`crate::reach`] lays out a window's
    /// height more each way, as `nova-app`'s scene has it.
    pub fn viewed(&mut self, app: &mut dyn App, ms: u64, put: &[(&str, f32)]) -> Viewed {
        use nova_paint::hint::{self, HintKind};
        self.now += Duration::from_millis(ms);
        let (size, mode, now, motion, strip) = (self.size, self.mode, self.now, self.motion, self.strip);
        let look = Look { size, theme: &self.theme, mode, focused: true, scale: 1.0, now, motion, strip };
        let keys = put.iter().map(|(key, _)| key.to_string()).collect();
        let offsets = put.iter().map(|(key, at)| (key.to_string(), (*at, 1))).collect();
        let scroll = HintKind::ALL.iter().position(|k| *k == HintKind::Scroll).map_or(0, |n| 1 << n);
        let mut prims = Vec::new();
        let draw = || app.draw(&look, &mut Mono, &mut prims);
        let ((_, viewed), hints) = hint::record_taking(scroll, || crate::scroll::moved_by_viewer(size.1, keys, offsets, draw));
        Viewed { prims, hints, worked: viewed.worked, taken: viewed.taken.into_keys().collect(), moved: viewed.moved }
    }
}

/// Where `p` lies along y and x (y, h, x, w); none for what has no place
/// of its own. A line of text is 1.3 of its size tall, as wide as it may be.
fn place(p: &Prim) -> Option<(f32, f32, f32, f32)> {
    match p {
        Prim::Plate { rect, .. } | Prim::Backdrop { rect, .. } | Prim::Icon { rect, .. } | Prim::Orb { rect, .. } => Some((rect.y, rect.h, rect.x, rect.w)),
        Prim::Bitmap { rect, .. } | Prim::Wallpaper { rect, .. } => Some((rect.y, rect.h, rect.x, rect.w)),
        Prim::Shadow { frame, .. } => Some((frame.y, frame.h, frame.x, frame.w)),
        Prim::Text { pos, style, .. } => Some((pos.1, style.size * 1.3, f32::MIN / 2.0, f32::MAX)),
        Prim::Content { .. } | Prim::Layers(_) | Prim::Opacity(_) | Prim::TextEffect { .. } | Prim::Clip(_) => None,
    }
}

/// `p` drawn `dy` lower, as the viewer moves a part's prims (what has no
/// place, a clip among them, stays).
fn lowered(p: &mut Prim, dy: f32) {
    match p {
        Prim::Plate { rect, .. } | Prim::Backdrop { rect, .. } | Prim::Icon { rect, .. } | Prim::Orb { rect, .. } => rect.y += dy,
        Prim::Bitmap { rect, .. } | Prim::Wallpaper { rect, .. } => rect.y += dy,
        Prim::Shadow { frame, .. } => frame.y += dy,
        Prim::Text { pos, .. } => pos.1 += dy,
        Prim::Content { .. } | Prim::Layers(_) | Prim::Opacity(_) | Prim::TextEffect { .. } | Prim::Clip(_) => {}
    }
}

/// What of `range` of `prims`, drawn `dy` lower, shows through `view` (more
/// than half a pixel of it): each prim's top there and its print with its
/// top at 0 (and the prim so, to name it), in order.
pub fn seen(prims: &[Prim], range: (u32, u32), view: RectF, dy: f32) -> Vec<(f32, String, String)> {
    let part = prims.get(range.0 as usize..range.1 as usize).unwrap_or_default();
    part.iter()
        .filter_map(|p| {
            let (top, h, x, w) = place(p)?;
            let y = top + dy;
            let shows = y + h > view.y + 0.5 && y < view.y + view.h - 0.5 && x + w > view.x && x < view.x + view.w;
            shows.then(|| {
                let mut at_0 = p.clone();
                lowered(&mut at_0, -top);
                (y, print(std::slice::from_ref(&at_0)), format!("{at_0:?}"))
            })
        })
        .collect()
}

/// How many prims of `range` lie wholly outside `view` along y: laid out
/// beyond what is seen.
pub fn beyond(prims: &[Prim], range: (u32, u32), view: RectF) -> usize {
    let part = prims.get(range.0 as usize..range.1 as usize).unwrap_or_default();
    part.iter().filter_map(place).filter(|(y, h, _, _)| y + h <= view.y || *y >= view.y + view.h).count()
}

/// `got` and `want` ([`seen`]) are the same prims at the same places,
/// within 1/256 px; else panics saying `what` and where they part.
pub fn assert_seen_alike(got: &[(f32, String, String)], want: &[(f32, String, String)], what: &str) {
    let far = got.iter().zip(want).position(|(g, w)| g.1 != w.1 || (g.0 - w.0).abs() > 1.0 / 256.0);
    let at = far.map(|k| format!("first apart at {k}: at {} {} vs at {} {}", got[k].0, got[k].2, want[k].0, want[k].2));
    assert!(far.is_none() && got.len() == want.len(), "{what}: {} prims seen, {} wanted; {}", got.len(), want.len(), at.unwrap_or_default());
}

/// Local time is UTC from here on, whatever the machine's zone: a date a
/// window shows is the same everywhere.
fn utc() {
    static ONCE: std::sync::Once = std::sync::Once::new();
    ONCE.call_once(|| {
        std::env::set_var("TZ", "UTC");
        // SAFETY: tzset takes nothing and only rereads TZ into the C
        // library's zone, which localtime_r reads it from after its first call.
        unsafe { tzset() };
    });
}

extern "C" {
    fn tzset();
}

#[cfg(test)]
mod tests {
    use super::*;
    use crate::jobs::Job;

    /// A window whose thread answers once; it holds a job of its own until
    /// it is woken, as Files holds its reads.
    struct Asking {
        answers: mpsc::Receiver<u32>,
        got: Option<u32>,
        held: Option<Job>,
    }

    impl App for Asking {
        fn title(&self) -> String {
            "asking".into()
        }
        fn draw(&mut self, _: &Look<'_>, _: &mut dyn Measure, _: &mut Vec<Prim>) {}
        fn event(&mut self, _: &mut Cx, _: Event) {}
        fn wake(&mut self, _: &mut Cx) {
            if let Ok(n) = self.answers.try_recv() {
                self.got = Some(n);
                self.held = None;
            }
        }
    }

    fn asking(f: &Frames, hold: bool) -> Asking {
        let (tx, answers) = mpsc::channel();
        let held = hold.then(|| Job::start(&f.waker()));
        crate::jobs::spawn("prints-test", f.waker(), move || {
            std::thread::sleep(Duration::from_millis(30));
            let _ = tx.send(7);
        })
        .unwrap();
        Asking { answers, got: None, held }
    }

    #[test]
    fn quiet_takes_in_the_answer_of_a_counted_thread() {
        let mut f = Frames::new((100.0, 100.0), None).counted();
        let mut app = asking(&f, false);
        f.quiet(&mut app);
        assert_eq!(app.got, Some(7));
    }

    #[test]
    fn a_job_the_window_holds_ends_once_it_is_woken() {
        let mut f = Frames::new((100.0, 100.0), None);
        let mut app = asking(&f, true);
        f.quiet(&mut app);
        assert!(app.got == Some(7) && app.held.is_none() && crate::jobs::in_flight(&f.waker()) == 0);
    }
}
