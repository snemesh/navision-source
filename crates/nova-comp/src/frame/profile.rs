// SPDX-License-Identifier: FSL-1.1-ALv2
// Copyright (c) 2026 Sergey Nemesh <snemesh@gmail.com>
//! Live frame statistics: what the main thread spends its time on.
//!
//! `NOVA_PROFILE=1 nova-comp …` logs one line every [`PERIOD`]: how many
//! frames the backend drew (whole scene built, only the changed windows'
//! content, only the wallpaper or only the pointer redrawn over the last
//! frame, or nothing to show), how many
//! client commits, loop wake-ups (of them, how many the frame clock's timer
//! asked for) and ticks of the wallpaper's animation caused them, what handling the commits, building the scene and
//! rendering cost, and how busy the main thread was. The housekeeping
//! after each wake (the tickers) and every pointer motion are timed in
//! the main thread's CPU time, which a loaded machine does not inflate.
//! On a monitor it also tells the pace of the frames
//! ([`crate::frame::clock::pace`]): how many came on screen and how many a
//! vblank or more after the one they were drawn for, how long the first
//! client commit in a frame took to reach the screen (the kernel's vblank
//! stamp), the budget frames were drawn against, how late the wake that
//! draws a held frame came, and how many frames had the pointer on the cursor
//! plane; for the primary monitor, what its budget is made of — each draw
//! from its start to queued, what the GPU took after that, the edge its
//! predictor expects and the margin. Input
//! latency from the kernel's stamp of each event — to the loop reading it,
//! to the clients, and a pointer motion to the vblank that showed the
//! cursor there — is [`input`]. Two numbers lead the line, the ones the
//! frame architecture's stages are accepted by (`docs/TEST-PLAN.md`,
//! «Архитектура кадра»): hitch time per second ([`pace::Hitch`]) and the
//! megapixels shaded anew per frame. Without the variable the statistics are a
//! `None` in [`crate::frame::clock::FrameClock`]: no counters, no clock reads.

pub mod input;
mod pace;
mod resize;
pub mod steps;
mod why;

pub use pace::{CursorKept, CursorMoves, Heard, PaceReport, PaceStats, Planned};
pub use resize::ResizeStats;
pub use why::Why;
use std::{fmt, time::{Duration, Instant}};

/// How often a line is logged.
pub const PERIOD: Duration = Duration::from_secs(5);

/// `NOVA_PROFILE` turns the statistics on unless it is empty or `0`.
fn enabled(value: Option<&std::ffi::OsStr>) -> bool {
    value.is_some_and(|v| !v.is_empty() && v != "0")
}

/// Sum and maximum of one kind of timing.
#[derive(Debug, Default, Clone, Copy, PartialEq)]
struct Timing {
    total: Duration,
    max: Duration,
    count: u32,
}

impl Timing {
    fn add(&mut self, d: Duration) {
        self.total += d;
        self.max = self.max.max(d);
        self.count += 1;
    }

    fn avg_ms(&self) -> f64 {
        if self.count == 0 { 0.0 } else { self.total.as_secs_f64() * 1000.0 / self.count as f64 }
    }

    fn max_ms(&self) -> f64 {
        self.max.as_secs_f64() * 1000.0
    }
}

/// What a frame built anew ([`FrameStats::frame`]).
#[derive(Debug, Clone, Copy, PartialEq)]
pub enum Built {
    /// The whole scene, which took this long.
    Scene(Duration),
    /// Only the windows whose content changed, in the last frame's scene,
    /// which took this long.
    Content(Duration),
    /// Only the wallpaper and its stars, under the last frame's other elements.
    Wallpaper,
    /// Nothing: only the pointer, over the last frame's elements.
    Cursor,
}

impl Built {
    /// What a frame built that took `build`: the scene when it built one
    /// (`fresh`), else the windows' content when some drew, else the
    /// wallpaper when it changed, else nothing ([`crate::render::bring`]).
    pub fn of(fresh: bool, content: bool, wallpaper: bool, build: Duration) -> Self {
        match () {
            _ if fresh => Built::Scene(build),
            _ if content => Built::Content(build),
            _ if wallpaper => Built::Wallpaper,
            _ => Built::Cursor,
        }
    }
}

/// Counters of the current period.
#[derive(Debug)]
pub struct FrameStats {
    since: Instant,
    /// CPU time of the main thread when the period started.
    cpu_since: Duration,
    /// Frames that built the whole scene.
    full: u32,
    /// Frames that only made the changed windows' content anew in the
    /// last frame's scene.
    content: u32,
    /// Frames that only redrew the wallpaper under the last frame's elements.
    wallpaper: u32,
    /// Frames that only redrew the pointer over the last frame's elements.
    cursor: u32,
    /// Frames (of either kind) without damage: nothing was queued.
    empty: u32,
    /// Client commits and the time spent handling them.
    commits: Timing,
    /// Commits that changed the whole scene, not a window's content alone.
    scene_commits: u32,
    /// What moved by itself during the period ([`crate::frame::clock::Motion`]):
    /// what builds whole scenes frame after frame.
    moving: Vec<String>,
    wakeups: u32,
    /// Times the frame clock's timer fired: wake-ups for time-based work.
    timer: u32,
    /// Ticks of the wallpaper's twinkle and drift ([`crate::chrome::ambient`]).
    ticks: u32,
    /// Scene builds (full frames only).
    build: Timing,
    /// Windows' content made anew (content frames only).
    content_build: Timing,
    /// Rendering and queueing, every frame.
    render: Timing,
    /// The tickers after each wake, in CPU time ([`crate::tick::table::TICKERS`]).
    tickers: Timing,
    /// Pointer motions given out, in CPU time.
    pointer: Timing,
    /// The first client commit not yet in a drawn frame ([`Self::take_commit`]).
    first_commit: Option<Instant>,
    /// Why frames built the whole scene.
    why: Why,
    /// What the frames' time went to.
    steps: steps::Steps,
    /// The scene's marks waiting for a frame are already counted in `why`.
    counted: bool,
    /// The pace of the monitors' frames.
    pace: PaceStats,
    /// What resizing windows did ([`crate::windows::resize`]).
    resize: ResizeStats,
    /// Input latency ([`input`]).
    input: input::InputStats,
    /// Pixels the frames that drew shaded anew ([`Self::reshaded`]).
    reshaded: Pixels,
    /// Of them, the frames that built the whole scene.
    reshaded_scene: Pixels,
    /// One period until counting stops (`nova-ctl profile on --whole`), not
    /// one every [`PERIOD`]: a counted check's steps, however long they take.
    whole: bool,
}

/// A sum of pixels over the frames that told it.
#[derive(Debug, Default, Clone, Copy, PartialEq)]
struct Pixels {
    total: u64,
    frames: u32,
}

impl Pixels {
    fn add(&mut self, px: u64) {
        self.total += px;
        self.frames += 1;
    }

    /// Megapixels per frame; `None` without frames.
    fn mp(self) -> Option<f64> {
        (self.frames > 0).then(|| self.total as f64 / 1e6 / self.frames as f64)
    }

    fn minus(self, part: Pixels) -> Pixels {
        Pixels { total: self.total - part.total, frames: self.frames - part.frames }
    }
}

impl FrameStats {
    /// The pace of the monitors' frames.
    pub fn pace_mut(&mut self) -> &mut PaceStats {
        &mut self.pace
    }

    /// Input latency.
    pub fn input_mut(&mut self) -> &mut input::InputStats {
        &mut self.input
    }

    pub fn from_env() -> Option<Self> {
        enabled(std::env::var_os("NOVA_PROFILE").as_deref()).then(Self::start)
    }

    /// Counting from now (`nova-ctl profile on`), the frames' steps too.
    pub fn start() -> Self {
        steps::set_on(true);
        Self::new(Instant::now(), thread_cpu())
    }

    /// Counting from now in one period that ends when counting stops
    /// ([`Self::finish`]): `nova-ctl profile on --whole`.
    pub fn start_whole() -> Self {
        Self { whole: true, ..Self::start() }
    }

    /// Counting stops (`nova-ctl profile off`): the frames' steps are no
    /// longer timed.
    pub fn stop(self) {
        steps::set_on(false);
    }

    /// Counting stops: the line of a whole period ([`Self::start_whole`])
    /// as it ends `now`; none of periods every [`PERIOD`], which logged theirs.
    pub fn finish(mut self, now: Instant) -> Option<Report> {
        let report = self.whole.then(|| self.take(now, thread_cpu()));
        self.stop();
        report
    }

    fn new(now: Instant, cpu: Duration) -> Self {
        Self {
            since: now,
            cpu_since: cpu,
            full: 0,
            content: 0,
            wallpaper: 0,
            cursor: 0,
            empty: 0,
            commits: Timing::default(),
            scene_commits: 0,
            moving: Vec::new(),
            wakeups: 0,
            timer: 0,
            ticks: 0,
            build: Timing::default(),
            content_build: Timing::default(),
            render: Timing::default(),
            tickers: Timing::default(),
            pointer: Timing::default(),
            first_commit: None,
            why: Why::default(),
            steps: steps::Steps::default(),
            whole: false,
            counted: false,
            pace: PaceStats::default(),
            resize: ResizeStats::default(),
            input: input::InputStats::default(),
            reshaded: Pixels::default(),
            reshaded_scene: Pixels::default(),
        }
    }

    /// The first client commit a frame drawn now carries, if any came since
    /// the last frame took one.
    pub fn take_commit(&mut self) -> Option<Instant> {
        self.first_commit.take()
    }

    /// The tickers of one wake ran, using `cpu` of the main thread.
    pub fn tickers(&mut self, cpu: Duration) {
        self.tickers.add(cpu);
    }

    /// One pointer motion was given out, using `cpu` of the main thread.
    pub fn pointer(&mut self, cpu: Duration) {
        self.pointer.add(cpu);
    }

    /// One client commit, which took `took` to handle.
    /// A commit asked for the whole scene again.
    pub fn scene_commit(&mut self) {
        self.scene_commits += 1;
    }

    /// `what` moved by itself in a tick.
    pub fn moving(&mut self, what: impl fmt::Debug) {
        let name = format!("{what:?}");
        if !self.moving.contains(&name) {
            self.moving.push(name);
        }
    }

    /// The scene was marked changed, `by` a commit, a ticker by its name,
    /// the pointer or other events; only the first mark before a frame
    /// takes them ([`Self::marks_taken`]) is counted.
    pub fn marked(&mut self, by: &'static str) {
        if !std::mem::replace(&mut self.counted, true) {
            self.why.marked.add(by);
        }
    }

    /// A frame took the scene's marks: the next mark is counted again.
    pub fn marks_taken(&mut self) {
        self.counted = false;
    }

    /// A kept scene could not be brought up to date in place, and was
    /// built again.
    pub fn refused(&mut self, why: crate::render::Refused) {
        self.why.refused.add(why.name());
    }

    pub fn commit(&mut self, took: Duration) {
        self.commits.add(took);
        self.first_commit.get_or_insert_with(Instant::now);
    }

    /// What resizing windows did since the last call.
    pub fn resize(&mut self, counts: crate::windows::resize::Counts) {
        self.resize.add(counts);
    }

    pub fn wakeup(&mut self) {
        self.wakeups += 1;
    }

    /// The frame clock's timer fired.
    pub fn timer(&mut self) {
        self.timer += 1;
    }

    /// One tick of the wallpaper's animation.
    pub fn tick(&mut self) {
        self.ticks += 1;
    }

    /// One drawn frame: what it built anew; `render` covers rendering and
    /// queueing; `empty` means there was no damage, so nothing reached the
    /// screen.
    pub fn frame(&mut self, built: Built, render: Duration, empty: bool) {
        match built {
            Built::Scene(d) => {
                self.full += 1;
                self.build.add(d);
            }
            Built::Content(d) => {
                self.content += 1;
                self.content_build.add(d);
            }
            Built::Wallpaper => self.wallpaper += 1,
            Built::Cursor => self.cursor += 1,
        }
        self.render.add(render);
        if empty {
            self.empty += 1;
        }
        self.steps.frame(steps::take());
    }

    /// The GPU's own time of the frame, `ms` (headless, `NOVA_PROFILE_GPU`).
    pub fn gpu(&mut self, ms: f64) {
        self.steps.gpu(ms);
    }

    /// A frame that built `built` and drew shaded `px` physical pixels
    /// anew: today its damage, every pixel of which every element under it
    /// draws again; once animations move cached layers (stage 3 of the
    /// frame architecture), only what was rasterized or shaded anew.
    ///
    /// Frames that built the scene (a window opening, the shell moving) and
    /// the rest (a client's new content, the pointer) are also counted
    /// apart: each kind shades about as much per frame on any machine, but
    /// how many of each a period gets is how fast it draws. On a loaded
    /// software renderer a client's small frames fold into the next scene
    /// frame, and the mean of the two kinds together rose 0.44 → 0.53
    /// Mp/frame on the same scene (#886).
    pub fn reshaded(&mut self, built: Built, px: u64) {
        self.reshaded.add(px);
        if matches!(built, Built::Scene(_)) {
            self.reshaded_scene.add(px);
        }
    }

    /// Backdrops of glass the frame that built `built` made anew, `parts`
    /// of them in part. Those of the frames that built the scene are also
    /// counted apart, as the pixels are ([`Self::reshaded`]): a scene frame
    /// makes glass and a client's frame hardly any, so glass per frame of
    /// both kinds together is how many of each the machine managed (#891).
    pub fn glass(&mut self, built: Built, made: u64, parts: u64) {
        self.steps.glass(made, parts, matches!(built, Built::Scene(_)));
    }

    /// When the current period ends; a whole one ends only when counting stops.
    pub fn deadline(&self) -> Option<Instant> {
        (!self.whole).then(|| self.since + PERIOD)
    }

    /// The finished period's line, starting a new period; `None` before
    /// [`Self::deadline`].
    pub fn report(&mut self, now: Instant) -> Option<Report> {
        if self.deadline().is_none_or(|end| now < end) {
            return None;
        }
        let cpu = thread_cpu();
        Some(self.take(now, cpu))
    }

    fn take(&mut self, now: Instant, cpu: Duration) -> Report {
        let wall = now.saturating_duration_since(self.since);
        let busy = cpu.saturating_sub(self.cpu_since);
        let report = Report {
            secs: wall.as_secs_f64(),
            cpu_percent: if wall.is_zero() { 0.0 } else { busy.as_secs_f64() * 100.0 / wall.as_secs_f64() },
            full: self.full,
            content: self.content,
            wallpaper: self.wallpaper,
            cursor: self.cursor,
            empty: self.empty,
            commits: self.commits.count,
            scene_commits: self.scene_commits,
            moving: std::mem::take(&mut self.moving),
            why: std::mem::take(&mut self.why),
            steps: std::mem::take(&mut self.steps),
            commit_ms: self.commits.total.as_secs_f64() * 1000.0,
            wakeups: self.wakeups,
            timer: self.timer,
            ticks: self.ticks,
            build_avg_ms: self.build.avg_ms(),
            build_max_ms: self.build.max_ms(),
            content_avg_ms: self.content_build.avg_ms(),
            content_max_ms: self.content_build.max_ms(),
            render_avg_ms: self.render.avg_ms(),
            render_max_ms: self.render.max_ms(),
            tickers_avg_us: self.tickers.avg_ms() * 1000.0,
            tickers_max_us: self.tickers.max_ms() * 1000.0,
            pointer: self.pointer.count,
            pointer_avg_us: self.pointer.avg_ms() * 1000.0,
            pointer_max_us: self.pointer.max_ms() * 1000.0,
            pace: self.pace.take(),
            resize: self.resize,
            input: self.input.take(),
            reshaded_mp: self.reshaded.mp(),
            reshaded_scene_mp: self.reshaded_scene.mp(),
            reshaded_rest_mp: self.reshaded.minus(self.reshaded_scene).mp(),
        };
        // A commit waiting for its frame belongs to the next period, and so
        // does an event not yet sent.
        let (first_commit, counted, input) = (self.first_commit, self.counted, std::mem::take(&mut self.input));
        *self = Self::new(now, cpu);
        (self.first_commit, self.counted, self.input) = (first_commit, counted, input);
        report
    }
}

/// `0.42 Mp/frame (scene 0.66, rest 0.11)`: in all, then by kind (`-`:
/// none of it); `unmeasured` when no frame told it.
fn reshaded(all: Option<f64>, scene: Option<f64>, rest: Option<f64>) -> String {
    let kind = |mp: Option<f64>| mp.map_or("-".to_owned(), |mp| format!("{mp:.2}"));
    all.map_or("unmeasured".to_owned(), |mp| format!("{mp:.2} Mp/frame (scene {}, rest {})", kind(scene), kind(rest)))
}

/// CPU time the calling thread has used.
fn thread_cpu() -> Duration {
    use smithay::reexports::rustix::time::{clock_gettime, ClockId};
    let t = clock_gettime(ClockId::ThreadCPUTime);
    Duration::new(t.tv_sec.max(0) as u64, t.tv_nsec.clamp(0, 999_999_999) as u32)
}

/// One logged period.
#[derive(Debug, Clone, PartialEq)]
pub struct Report {
    pub secs: f64,
    /// Main-thread CPU over the period, in percent of one core.
    pub cpu_percent: f64,
    pub full: u32,
    pub content: u32,
    pub wallpaper: u32,
    pub cursor: u32,
    pub empty: u32,
    pub commits: u32,
    /// Of them, those that changed the whole scene.
    pub scene_commits: u32,
    /// What moved by itself.
    pub moving: Vec<String>,
    /// Why frames built the whole scene.
    pub why: Why,
    /// What the frames' time went to, step by step.
    pub steps: steps::Steps,
    /// Time spent handling the commits, in all.
    pub commit_ms: f64,
    pub wakeups: u32,
    pub timer: u32,
    pub ticks: u32,
    pub build_avg_ms: f64,
    pub build_max_ms: f64,
    pub content_avg_ms: f64,
    pub content_max_ms: f64,
    pub render_avg_ms: f64,
    pub render_max_ms: f64,
    /// CPU time of the tickers per wake, in microseconds.
    pub tickers_avg_us: f64,
    pub tickers_max_us: f64,
    /// Pointer motions, and the CPU time each took to give out.
    pub pointer: u32,
    pub pointer_avg_us: f64,
    pub pointer_max_us: f64,
    pub pace: PaceReport,
    pub resize: ResizeStats,
    pub input: input::InputReport,
    /// Megapixels shaded anew per frame that told it; `None`: no frame did
    /// (a backend that does not count them).
    pub reshaded_mp: Option<f64>,
    /// The same, of the frames that built the whole scene and of the rest
    /// ([`FrameStats::reshaded`]): what a check compares, as the mix of the
    /// two kinds is the machine's speed.
    pub reshaded_scene_mp: Option<f64>,
    pub reshaded_rest_mp: Option<f64>,
}

impl Report {
    /// Hitch time per second of the period, ms/s ([`pace::Hitch`]).
    pub fn hitch_ms_per_s(&self) -> f64 {
        if self.secs > 0.0 { self.pace.hitch.late_ms / self.secs } else { 0.0 }
    }
}

impl fmt::Display for Report {
    fn fmt(&self, f: &mut fmt::Formatter<'_>) -> fmt::Result {
        write!(
            f,
            "{:.1}s: main thread {:.1}% cpu, frames {} (full {}, content {}, wallpaper {}, cursor {}, empty {}), hitch {:.2} ms/s (late {:.1} ms), reshaded {}, \
             commits {} (scene {}, {:.2} ms), moving [{}], {}, \
             wakeups {} (timer {}), ambient ticks {}, build avg {:.2} max {:.2} ms, content {:.2} max {:.2} ms, {}, render avg {:.2} max {:.2} ms, \
             tickers cpu avg {:.1} max {:.1} us, pointer motions {} cpu avg {:.1} max {:.1} us, {}, {}, {}",
            self.secs,
            self.cpu_percent,
            self.full + self.content + self.wallpaper + self.cursor,
            self.full,
            self.content,
            self.wallpaper,
            self.cursor,
            self.empty,
            self.hitch_ms_per_s(),
            self.pace.hitch.late_ms,
            reshaded(self.reshaded_mp, self.reshaded_scene_mp, self.reshaded_rest_mp),
            self.commits,
            self.scene_commits,
            self.commit_ms,
            self.moving.join(" "),
            self.why,
            self.wakeups,
            self.timer,
            self.ticks,
            self.build_avg_ms,
            self.build_max_ms,
            self.content_avg_ms,
            self.content_max_ms,
            self.steps,
            self.render_avg_ms,
            self.render_max_ms,
            self.tickers_avg_us,
            self.tickers_max_us,
            self.pointer,
            self.pointer_avg_us,
            self.pointer_max_us,
            self.pace,
            self.resize,
            self.input,
        )
    }
}

/// Reads the clock only while profiling, so instrumented frames cost nothing
/// when the statistics are off.
#[derive(Debug, Clone, Copy)]
pub struct Stopwatch(Option<Instant>);

impl Stopwatch {
    pub fn start(on: bool) -> Self {
        Self(on.then(Instant::now))
    }

    /// Time since the start or the previous lap; zero when off.
    pub fn lap(&mut self) -> Duration {
        let Some(last) = &mut self.0 else { return Duration::ZERO };
        let now = Instant::now();
        let d = now - *last;
        *last = now;
        d
    }
}

/// The main thread's CPU time since the start, read only while profiling.
#[derive(Debug, Clone, Copy)]
pub struct CpuWatch(Option<Duration>);

impl CpuWatch {
    pub fn start(on: bool) -> Self {
        Self(on.then(thread_cpu))
    }

    /// CPU time used since the start; zero when off.
    pub fn took(self) -> Duration {
        self.0.map_or(Duration::ZERO, |at| thread_cpu().saturating_sub(at))
    }
}

#[cfg(test)]
mod tests {
    use super::*;
    use std::ffi::OsStr;

    const MS: Duration = Duration::from_millis(1);

    #[test]
    fn a_whole_period_ends_only_when_counting_stops() {
        // A counted check's steps on a slow runner take longer than PERIOD:
        // their frames stay in one line, logged when counting stops (#1166).
        let t0 = Instant::now();
        let mut s = FrameStats { whole: true, ..FrameStats::new(t0, Duration::ZERO) };
        assert_eq!(s.deadline(), None, "no wake of its own");
        assert!(s.report(t0 + PERIOD * 3).is_none(), "no line every 5 s");
        let r = s.finish(t0 + PERIOD * 3).expect("its line when it stops");
        assert!((r.secs - 15.0).abs() < 0.5, "the whole period: {r:?}");
        assert!(FrameStats::new(t0, Duration::ZERO).finish(t0 + PERIOD / 2).is_none(), "a period every 5 s logged its own");
    }

    #[test]
    fn variable_turns_it_on() {
        assert!(!enabled(None));
        assert!(!enabled(Some(OsStr::new(""))));
        assert!(!enabled(Some(OsStr::new("0"))));
        assert!(enabled(Some(OsStr::new("1"))));
        assert!(enabled(Some(OsStr::new("yes"))));
    }

    #[test]
    fn a_frame_is_counted_by_the_most_it_built() {
        assert_eq!(Built::of(true, true, true, MS), Built::Scene(MS));
        assert_eq!(Built::of(false, true, true, MS), Built::Content(MS));
        assert_eq!(Built::of(false, false, true, MS), Built::Wallpaper);
        assert_eq!(Built::of(false, false, false, MS), Built::Cursor);
    }

    #[test]
    fn period_counts_frames_and_timings() {
        let t0 = Instant::now();
        let mut s = FrameStats::new(t0, Duration::ZERO);
        s.frame(Built::Scene(2 * MS), MS, false);
        s.frame(Built::Scene(4 * MS), 3 * MS, true);
        s.frame(Built::Cursor, 2 * MS, false);
        s.frame(Built::Cursor, 2 * MS, true);
        s.frame(Built::Wallpaper, 2 * MS, false);
        s.frame(Built::Content(MS / 2), MS, false);
        for _ in 0..5 { s.commit(MS / 10); }
        s.scene_commit();
        s.marked("agents");
        s.refused(crate::render::Refused::Moved);
        for what in [crate::frame::clock::Motion::Spark, crate::frame::clock::Motion::Toast, crate::frame::clock::Motion::Spark] {
            s.moving(what);
        }
        for _ in 0..9 { s.wakeup(); }
        for _ in 0..4 { s.timer(); }
        for _ in 0..3 { s.tick(); }
        s.tickers(MS / 100);
        s.tickers(MS / 50);
        s.pointer(MS / 10);
        assert_eq!(s.report(t0 + PERIOD / 2), None, "not due yet");
        let r = s.take(t0 + PERIOD, Duration::from_millis(500));
        assert_eq!((r.full, r.content, r.wallpaper, r.cursor, r.empty, r.commits, r.wakeups, r.timer, r.ticks), (2, 1, 1, 2, 2, 5, 9, 4, 3));
        assert!((r.commit_ms - 0.5).abs() < 1e-9, "{r:?}");
        assert!((r.build_avg_ms - 3.0).abs() < 1e-9, "only full frames build: {r:?}");
        assert!((r.build_max_ms - 4.0).abs() < 1e-9);
        assert!((r.content_avg_ms - 0.5).abs() < 1e-9, "content frames apart: {r:?}");
        assert!((r.render_avg_ms - 11.0 / 6.0).abs() < 1e-9, "every frame renders: {r:?}");
        assert!((r.render_max_ms - 3.0).abs() < 1e-9);
        assert!((r.secs - 5.0).abs() < 1e-9);
        assert!((r.cpu_percent - 10.0).abs() < 1e-9, "0.5 s of 5 s: {r:?}");
        assert!(r.to_string().contains("frames 6 (full 2, content 1, wallpaper 1, cursor 2, empty 2), hitch 0.00 ms/s (late 0.0 ms), reshaded unmeasured, commits"), "{r}");
        assert!(r.to_string().contains("commits 5 (scene 1, 0.50 ms), moving [Spark Toast], scene marked by [agents 1], kept refused [moved 1]"), "{r}");
        assert!(r.to_string().contains("wakeups 9 (timer 4), ambient ticks 3"), "{r}");
        assert!((r.tickers_avg_us - 15.0).abs() < 1e-6 && (r.tickers_max_us - 20.0).abs() < 1e-6, "{r:?}");
        assert!(r.to_string().contains("pointer motions 1 cpu avg 100.0 max 100.0 us"), "{r}");
    }

    #[test]
    fn the_line_leads_with_hitches_and_megapixels() {
        let t0 = Instant::now();
        let mut s = FrameStats::new(t0, Duration::ZERO);
        s.reshaded(Built::Scene(MS), 8_294_400);
        s.reshaded(Built::Content(MS), 1_705_600);
        let late = |late, off_ms| Some(crate::frame::clock::pace::Landing { late, off_ms, slack_ms: None });
        s.pace_mut().presented(t0 + MS, late(1, 8.4), None);
        s.pace_mut().presented(t0 + MS * 2, late(2, 16.6), None);
        let r = s.take(t0 + PERIOD, Duration::ZERO);
        assert!((r.hitch_ms_per_s() - 5.0).abs() < 1e-9, "25 ms late in 5 s: {r:?}");
        assert_eq!(r.reshaded_mp, Some(5.0), "10 Mp over two frames");
        assert!(r.to_string().contains("hitch 5.00 ms/s (late 25.0 ms), reshaded 5.00 Mp/frame (scene 8.29, rest 1.71), commits"), "{r}");
        let idle = s.take(t0 + PERIOD * 2, Duration::ZERO);
        assert_eq!((idle.hitch_ms_per_s(), idle.reshaded_mp), (0.0, None), "counted anew");
    }

    #[test]
    fn each_kind_of_frame_shades_the_same_however_many_of_them_a_period_gets() {
        // One scene on a fast machine and on a slow one: the slow one folds
        // most of a client's small frames into its scene frames (#886).
        let period = |small: u32| {
            let t0 = Instant::now();
            let mut s = FrameStats::new(t0, Duration::ZERO);
            for _ in 0..4 {
                s.reshaded(Built::Scene(MS), 800_000);
            }
            for _ in 0..small {
                s.reshaded(Built::Content(MS), 100_000);
            }
            s.take(t0 + PERIOD, Duration::ZERO)
        };
        let (fast, slow) = (period(8), period(1));
        assert!(slow.reshaded_mp.unwrap() > fast.reshaded_mp.unwrap() * 1.5, "the mean of both is the mix: {fast:?} {slow:?}");
        assert_eq!((fast.reshaded_scene_mp, fast.reshaded_rest_mp), (Some(0.8), Some(0.1)));
        assert_eq!((slow.reshaded_scene_mp, slow.reshaded_rest_mp), (Some(0.8), Some(0.1)), "each kind is its own");
        let none = period(0);
        assert_eq!(none.reshaded_rest_mp, None);
        assert!(none.to_string().contains("reshaded 0.80 Mp/frame (scene 0.80, rest -), commits"), "{none}");
    }

    #[test]
    fn a_report_starts_the_next_period() {
        let t0 = Instant::now();
        let mut s = FrameStats::new(t0, Duration::ZERO);
        s.frame(Built::Scene(MS), MS, false);
        s.tick();
        s.commit(MS);
        let first = s.take(t0 + PERIOD, Duration::from_millis(100));
        assert_eq!(first.full, 1);
        assert_eq!(s.deadline(), Some(t0 + PERIOD * 2));
        let idle = s.take(t0 + PERIOD * 2, Duration::from_millis(100));
        assert_eq!((idle.full, idle.cursor, idle.ticks, idle.commits, idle.commit_ms, idle.build_avg_ms, idle.cpu_percent), (0, 0, 0, 0, 0.0, 0.0, 0.0));
    }

    #[test]
    fn stopwatch_off_reads_nothing() {
        let mut off = Stopwatch::start(false);
        assert_eq!(off.lap(), Duration::ZERO);
        let mut on = Stopwatch::start(true);
        std::thread::sleep(MS);
        assert!(on.lap() >= MS);
        assert!(on.lap() < MS * 100, "a lap restarts the watch");
    }

    #[test]
    fn cpu_watch_off_reads_nothing() {
        assert_eq!(CpuWatch::start(false).took(), Duration::ZERO);
        let on = CpuWatch::start(true);
        let mut x = 0u64;
        for i in 0..2_000_000u64 { x = x.wrapping_mul(31).wrapping_add(i); }
        std::hint::black_box(x);
        assert!(on.took() > Duration::ZERO);
    }

    #[test]
    fn thread_cpu_advances() {
        let a = thread_cpu();
        let mut x = 0u64;
        for i in 0..2_000_000u64 { x = x.wrapping_mul(31).wrapping_add(i); }
        std::hint::black_box(x);
        assert!(thread_cpu() > a);
    }
}
