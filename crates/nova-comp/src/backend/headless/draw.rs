// SPDX-License-Identifier: FSL-1.1-ALv2
// Copyright (c) 2026 Sergey Nemesh <snemesh@gmail.com>
//! Frames of the virtual monitors, paced as a real monitor paces them: a
//! monitor is drawn after a dispatch when something on it changed, and
//! then waits for its next virtual vblank, which a timer brings. While
//! nothing changes nothing wakes, as with the udev backend; while a client
//! animates it gets a frame callback per vblank.

use super::{cadence::Cadence, read_back, shot_path, write_png, GpuTimer, Screens, FRAME};
use crate::{
    screen::capture,
    frame::clock::pace::{self, Landing},
    frame::profile::{
        steps::{self, Step},
        Built, Stopwatch,
    },
    render,
    state::NovaState,
};
use nova_core::OutputId;
use smithay::{
    backend::{
        allocator::Fourcc,
        renderer::{damage::OutputDamageTracker, element::RenderElementStates, gles::GlesRenderer, Bind, ExportMem},
    },
    reexports::calloop::timer::{TimeoutAction, Timer},
    utils::Rectangle,
};
use std::{cell::RefCell, path::PathBuf, rc::Rc, time::Instant};

/// What a run of the headless backend is for besides showing the desktop:
/// a screenshot at its deadline, every frame for a check, or the voice
/// bench's cadence.
pub(super) struct Run {
    pub screenshot: Option<PathBuf>,
    /// Where every frame that drew something is written (`--frames`).
    pub frames: Option<PathBuf>,
    /// The deadline passed with a screenshot to take: the next frame is
    /// drawn on every monitor, saved, and NovaOS exits.
    pub shot_due: bool,
    pub deadline: Instant,
    pub voice_bench: usize,
    pub cadence: Cadence,
    /// Frames shown, for presentation feedback.
    pub seq: u64,
    /// What waits for a monitor's next frame to be read back ([`read_back`]).
    pub read_backs: read_back::ReadBacks,
    /// Frames drawn slowly for a check ([`super::slow`]).
    pub slow: super::slow::Slow,
    /// Whether the renderer's context was lost to a GPU reset ([`super::reset`]).
    pub reset: crate::backend::gpu_reset::Watch,
}

impl Run {
    pub fn new(screenshot: Option<PathBuf>, frames: Option<PathBuf>, deadline: Instant, voice_bench: usize, reset: crate::backend::gpu_reset::Watch) -> Self {
        let slow = super::slow::Slow::from_env();
        let read_backs = Default::default();
        Self { screenshot, frames, shot_due: false, deadline, voice_bench, cadence: Cadence::default(), seq: 0, read_backs, slow, reset }
    }
}

/// Whether the frames of the virtual monitors are drawn into their buffers.
#[derive(Debug, Clone, Copy, PartialEq, Eq)]
pub(super) enum Raster {
    /// Every frame, as a monitor shows it: a headless NovaOS and its checks.
    Always,
    /// Only frames whose pixels something asks for — a screenshot, an
    /// agent's `ui_*`, a capture; the others lay out the shell's scene
    /// only. The remote backend's: its client draws the desktop itself.
    OnRequest,
}

impl Raster {
    /// How the frames of `backend` are drawn.
    pub(super) fn of(backend: crate::BackendKind) -> Self {
        match backend {
            crate::BackendKind::Headless | crate::BackendKind::Winit | crate::BackendKind::Udev => Raster::Always,
            crate::BackendKind::Remote => Raster::OnRequest,
        }
    }
}

/// What asks for the pixels of a monitor's next frame.
#[derive(Debug, Clone, Copy, Default, PartialEq, Eq)]
pub(super) struct Asked {
    /// `--screenshot` is due.
    pub shot: bool,
    /// A capture waits for this monitor ([`capture::Capture::asks_on`]).
    pub capture: bool,
    /// A check wants every frame: `--frames`, `NOVA_SCENE=compare`, the voice bench.
    pub check: bool,
}

/// What one frame of a monitor does.
#[derive(Debug, Clone, Copy, PartialEq, Eq)]
pub(super) enum Work {
    /// The shell's scene is laid out and handed on (hit testing, the
    /// remote export); nothing is drawn, no glass is made.
    Scene,
    /// Drawn into the buffer, captures served. `whole`: frames without a
    /// raster came since the scene kept, which is older than the shell's
    /// now — it is built whole, not brought up to date.
    Raster { whole: bool },
}

/// A monitor's frames, one after another: what each of them does.
#[derive(Debug)]
pub(super) struct Rasters {
    raster: Raster,
    /// Frames went undrawn since the last drawn one (or none was drawn yet).
    undrawn: bool,
}

impl Rasters {
    pub(super) fn new(raster: Raster) -> Self {
        Self { raster, undrawn: true }
    }

    /// What the next frame does, with `asked` asking for its pixels.
    pub(super) fn next(&mut self, asked: Asked) -> Work {
        if self.raster == Raster::Always {
            return Work::Raster { whole: false };
        }
        if !(asked.shot || asked.capture || asked.check) {
            self.undrawn = true;
            return Work::Scene;
        }
        Work::Raster { whole: std::mem::take(&mut self.undrawn) }
    }
}

thread_local! {
    /// The timer of [`gpu_profile`] frames, made with the first of them
    /// (`None` inside: the driver has no timer queries).
    static GPU_TIMER: std::cell::RefCell<Option<Option<GpuTimer>>> = const { std::cell::RefCell::new(None) };
}

/// `NOVA_PROFILE_GPU=1`: headless frames wait for their GPU work while
/// profiled ([`draw`]).
/// The GPU timer was the old renderer's: the next profiled frame makes one
/// on the new ([`super::reset`]).
pub(super) fn forget_gpu_timer() {
    GPU_TIMER.with(|t| t.borrow_mut().take());
}

fn gpu_profile() -> bool {
    static ON: std::sync::OnceLock<bool> = std::sync::OnceLock::new();
    *ON.get_or_init(|| std::env::var_os("NOVA_PROFILE_GPU").is_some_and(|v| v == "1"))
}

/// Draw every virtual monitor that has something new and no frame waiting
/// for its vblank (all of them when a screenshot is due).
pub(super) fn draw(screens_rc: &Rc<RefCell<Screens>>, renderer_rc: &Rc<RefCell<GlesRenderer>>, run_rc: &Rc<RefCell<Run>>, state: &mut NovaState) {
    let (Ok(mut screens), Ok(mut renderer), Ok(mut run)) = (screens_rc.try_borrow_mut(), renderer_rc.try_borrow_mut(), run_rc.try_borrow_mut()) else { return };
    let renderer: &mut GlesRenderer = &mut renderer;
    // A renderer lost to a GPU reset and not made anew yet draws nothing.
    if !super::reset::ready(&mut run.reset, renderer, &mut screens, state) {
        return;
    }
    let changes = state.frame.take_changes();
    let shot_due = run.shot_due;
    let several = screens.list.len() > 1;
    let pointer = state.input.pointer_pos();
    let mut waiting = Vec::new();
    let mut retries = Vec::new();
    let mut done = false;
    let plugged: Vec<OutputId> = screens.list.iter().map(|s| s.id).collect();
    let mut answered = run.read_backs.orphans(&plugged);
    // Motion steps once per pass that draws, however many monitors it draws (`NOVA_MOTION_FRAMES`).
    let mut stepped = false;
    for (i, screen) in screens.list.iter_mut().enumerate() {
        // As on a monitor: a shown pointer that moves draws a frame on its
        // output (the overlay's hover with it).
        let here = state.input.show_cursor() && state.wm.desktop().output_at(pointer.x, pointer.y) == Some(screen.id);
        screen.frame.take(&changes, screen.id, here);
        screen.frame.dirty |= screen.chrome.orb.poll();
        // As on a monitor: variable refresh while a fullscreen window shows
        // ([`crate::outputs::vrr`]); headless only tells it.
        let vrr = screen.vrr_policy.wanted(state.wm.fullscreen_on(screen.id));
        if vrr != screen.vrr {
            screen.vrr = vrr;
            tracing::info!(output = %screen.output.name(), on = vrr, policy = screen.vrr_policy.name(), "variable refresh");
            state.vrr_switched(&screen.output.name(), vrr);
        }
        let reading = run.read_backs.asks_on(screen.id);
        let changed = screen.frame.due() || state.capture.due_on(screen.id) || reading;
        if !shot_due && (screen.frame.pending || !changed) {
            continue;
        }
        // Remote: the client draws the desktop, so a frame nothing asks the
        // pixels of only lays out the shell's scene, for hit testing and the
        // export ([`Rasters`]): no glass, no render.
        let check = run.frames.is_some() || super::compare::on() || run.voice_bench > 0;
        let work = screen.rasters.next(Asked { shot: shot_due || reading, capture: state.capture.asks_on(screen.id), check });
        let (raster, whole) = match work {
            Work::Scene => (false, false),
            Work::Raster { whole } => (true, whole),
        };
        let profile = state.frame.profile().is_some();
        let mut watch = Stopwatch::start(profile);
        // `NOVA_PROFILE_GPU=1`: the GPU's own time of all the frame asked
        // for, the wallpaper's bake and the glass made for it included.
        let gpu_timer = profile && gpu_profile() && GPU_TIMER.with(|t| t.borrow_mut().get_or_insert_with(|| GpuTimer::new(renderer)).is_some());
        if gpu_timer {
            GPU_TIMER.with(|t| t.borrow().as_ref().and_then(Option::as_ref).map(|t| t.begin(renderer)));
        }
        let locked = state.lock.hides_desktop();
        let started = Instant::now();
        // `NOVA_SLOW_FRAMES` (checks): a GPU too slow for its monitor.
        run.slow.frame();
        if !stepped {
            nova_anim::clock::frame_drawn(started);
            stepped = true;
        }
        // The same scene as a monitor's ([`render::bring`]): a frame in which
        // only windows drew new buffers makes just their content anew in the
        // last scene, one in which only the wallpaper twinkled or drifted
        // only the wallpaper, one in which only the pointer moved draws it
        // as it is; a marked scene, or a screenshot, is built whole. The
        // pointer is kept apart for captures.
        let windows = std::mem::take(&mut screen.frame.content);
        let (content, wallpaper) = (!windows.is_empty(), screen.frame.wallpaper);
        // Windows or the shell drew: the waves wait for quiet ([`crate::chrome::ambient`]).
        if content || screen.frame.dirty {
            state.shell.ambient_mut().busy(started);
        }
        let changed = render::Changed { scene: shot_due || whole || screen.frame.dirty, wallpaper, windows: &windows };
        screen.chrome.makes_glass(raster);
        let mut live = render::Live { renderer, chrome: &mut screen.chrome, state, output: screen.id, scale: screen.scale };
        let render::Brought { last, refused } = render::bring(screen.last.take(), &changed, &mut live);
        if let (Some(why), Some(stats)) = (refused, state.frame.profile_mut()) {
            stats.refused(why);
        }
        let mut frame = render::frame_elements(renderer, &mut screen.chrome, state, screen.id, screen.scale, state.input.show_cursor(), last);
        // Pictures taken between frames ([`Backend::offscreen`]) have their glass.
        screen.chrome.makes_glass(true);
        let built = Instant::now();
        let build = watch.lap();
        let clear = render::clear_color(state);
        let (phys, age) = (screen.phys, screen.age);
        // The panel's pixels turned as the user sees them: the space the elements are in.
        let turn = screen.output.current_transform();
        let shown = crate::outputs::turn::upright(turn, phys);
        let path = run.screenshot.as_deref().map(|p| shot_path(p, &screen.output.name(), several));
        let voice_bench = run.voice_bench;
        let (frames, seq, name) = (run.frames.clone(), run.seq + 1, screen.output.name());
        let (compare, output_id, scale) = (super::compare::on(), screen.id, screen.scale);
        let mut read = None;
        let result = if !raster {
            laid_out(&screen.output, &frame.elements)
        } else {
            // Drawn as built, or what moves over a flat layer of what lies still
            // ([`render::compose`]); captures and the kept scene keep the elements.
            let (elements, start) = (&frame.elements, frame.scene_start());
            let render::compose::Composition { elements: composed, flat } =
                steps::time(Step::Compose, || screen.chrome.compose(renderer, elements, start, shown, screen.scale, clear));
            renderer.bind(&mut screen.buffer).map_err(anyhow::Error::from).and_then(|mut fb| {
                let rendered = steps::time(Step::Render, || screen.damage.render_output(renderer, &mut fb, age, &composed, clear));
                let rendered = rendered.map_err(|e| anyhow::anyhow!("{e:?}"))?;
                let empty = rendered.damage.is_none();
                let damaged: u64 = rendered.damage.map_or(0, |rects| rects.iter().map(|r| (r.size.w.max(0) as u64) * (r.size.h.max(0) as u64)).sum());
                if voice_bench > 0 {
                    let _ = rendered.sync.wait();
                }
                // With the profile on and `NOVA_PROFILE_GPU=1`, the render step
                // takes in what the GPU still had to do once the frame was handed
                // to it (a monitor's fence tells it as `gpu after queue`):
                // headless frames then weigh their GPU work, glass made for them
                // included. Off by default: checks compare `render` with
                // baselines of CPU time.
                if profile && gpu_profile() && !empty {
                    steps::time(Step::Render, || rendered.sync.wait()).ok();
                }
                if shot_due {
                    let path = path.as_deref().expect("a screenshot is due only with a path");
                    let mapping = renderer.copy_framebuffer(&fb, Rectangle::from_size(phys.into()), Fourcc::Abgr8888)?;
                    let pixels = renderer.map_texture(&mapping)?;
                    write_png(path, phys, pixels)?;
                    tracing::info!(path = %path.display(), "screenshot saved");
                }
                if reading {
                    read = Some(read_back::copy(renderer, &fb, phys));
                }
                if let (Some(dir), false) = (frames.as_deref(), empty) {
                    // Written here, as the screenshot is: only a check asks for
                    // it, of a headless NovaOS of its own, and it wants every
                    // frame — slower frames sample a motion more sparsely, a
                    // dropped one would hide what it looks for.
                    let mapping = renderer.copy_framebuffer(&fb, Rectangle::from_size(phys.into()), Fourcc::Abgr8888)?;
                    let pixels = renderer.map_texture(&mapping)?;
                    std::fs::write(dir.join(frame_name(seq, &name, phys)), pixels)?;
                }
                if compare && !empty {
                    let mapping = renderer.copy_framebuffer(&fb, Rectangle::from_size(phys.into()), Fourcc::Abgr8888)?;
                    let drawn = renderer.map_texture(&mapping)?.to_vec();
                    super::compare::check(renderer, output_id, phys.into(), (scale, turn), &frame.elements, clear, &drawn);
                }
                let mut states = rendered.states;
                render::compose::merge(flat, &mut states);
                Ok((empty, damaged, states))
            })
        };
        if let Some(picture) = read {
            answered.extend(run.read_backs.answer(screen.id, &picture));
        }
        let (empty, damaged, states) = match result {
            Ok(drawn) => drawn,
            Err(err) => {
                // The windows it took to draw are due again, and the try
                // after it needs a wake of its own: no vblank comes for a
                // frame that was not shown, and the monitor would wait for
                // one for good.
                let failed = screen.frame.failed(windows, Instant::now());
                if let Some(in_a_row) = failed.tell {
                    tracing::error!(%err, output = %screen.output.name(), in_a_row, "headless frame failed: it is tried again");
                }
                retries.extend(failed.wake.map(|at| (screen.id, at)));
                continue;
            }
        };
        if let Some(failed) = screen.frame.recovered() {
            tracing::info!(output = %screen.output.name(), failed, "headless frames are drawn again");
        }
        let (glass, glass_parts) = screen.chrome.frame_glass();
        if let Some(stats) = state.frame.profile_mut() {
            let built = Built::of(frame.fresh.is_some(), content, wallpaper, build);
            stats.glass(built, glass, glass_parts);
            if let Some(ms) = gpu_timer.then(|| GPU_TIMER.with(|t| t.borrow().as_ref().and_then(Option::as_ref).and_then(|t| t.end(renderer)))).flatten() {
                stats.gpu(ms);
            }
            stats.frame(built, watch.lap(), empty);
            if !empty {
                stats.reshaded(built, damaged);
                let commit = stats.take_commit();
                stats.pace_mut().presented(Instant::now(), landed(screen.frame.last_vblank, started), commit);
            }
        }
        // Checks hear headless frames for the look's level (`NOVA_QUALITY_HEADLESS`).
        if !empty && state.frame.quality().hears_headless() {
            state.frame_landed(landed(screen.frame.last_vblank, started), false);
        }
        // No monitor: a frame counts as shown once it is drawn.
        crate::session::startup::frame_shown();
        run.seq += 1;
        if !empty {
            let (covered, unfilled) = state.note_covered(&screen.output, &states);
            if let Some(stats) = state.frame.profile_mut() {
                stats.pace_mut().heard(crate::frame::profile::Heard { covered, unfilled, ..Default::default() });
            }
        }
        let feedback = state.presentation_feedback(&screen.output, &states);
        state.protocols.present_now(feedback, FRAME, run.seq);
        if locked {
            state.lock_frame_shown(screen.id);
        }
        // A frame laid out only left the buffer and its damage as they were.
        if raster {
            screen.age = 1;
        }
        screen.frame.drawn();
        // Laid out only, no capture waits for this output's pixels (they
        // ask for them): the parked ones are tried, which draw a window
        // of their own.
        let shown = capture::Frame { output: screen.id, cursor: frame.cursor(), scene: frame.scene(), clear };
        capture::serve(renderer, state, &shown, &mut screen.chrome);
        if let Some(fresh) = frame.fresh.take() {
            state.scene_drawn(screen.id, fresh);
            screen.chrome.end_frame();
        }
        screen.last = Some(frame.into_kept());
        if i == 0 && voice_bench > 0 && Instant::now() >= run.deadline {
            let (now, cadence) = (Instant::now(), &mut run.cadence);
            cadence.record(now, screen.chrome.orb.frame_time(), screen.chrome.orb.frame_age());
            cadence.build.push(built.duration_since(started).as_secs_f64() * 1000.);
            cadence.draw.push(built.elapsed().as_secs_f64() * 1000.);
            if cadence.intervals.len() >= voice_bench {
                cadence.report();
                done = true;
            }
        }
        // Its clients hear now; the next frame waits for the vblank anyway.
        state.send_frames(&screen.output, state.start.elapsed());
        waiting.push((screen.id, screen.frame.shown_virtually(Instant::now())));
    }
    super::reset::after_pass(&mut run.reset, renderer, &mut screens, state);
    drop((screens, run));
    for (done, picture) in answered {
        done(state, picture);
    }
    if shot_due || done {
        state.loop_signal.stop();
        return;
    }
    for (id, at) in retries {
        let screens = screens_rc.clone();
        let armed = state.loop_handle.insert_source(Timer::from_deadline(at), move |_, _, _| {
            try_again(&screens, id);
            TimeoutAction::Drop
        });
        if let Err(err) = armed {
            // Without the timer, the next pass tries rather than freeze the monitor.
            tracing::warn!(error = %err.error, "cannot wait to try a failed frame again");
            try_again(screens_rc, id);
        }
    }
    for (id, at) in waiting {
        let screens = screens_rc.clone();
        let armed = state.loop_handle.insert_source(Timer::from_deadline(at), move |_, _, state| {
            vblank(&screens, state, id, at);
            TimeoutAction::Drop
        });
        if let Err(err) = armed {
            // Without the timer, carry on at once rather than freeze the monitor.
            tracing::warn!(error = %err.error, "cannot wait for the next virtual vblank");
            vblank(screens_rc, state, id, at);
        }
    }
}

/// A frame of `elements` on `output` laid out and not drawn: what a render
/// of all of it would have drawn and what skipped as covered, for the
/// windows' presentation feedback and covers ([`crate::frame::occlusion`]).
/// Its own damage tracker: the monitor's keeps what its buffer holds.
/// How a frame drawn from `started` until now landed. Drawn at once,
/// shown on the next virtual vblank: a frame whose draw (its GPU's too,
/// with `NOVA_PROFILE_GPU`) ran past the vblank after its start came a
/// period late. Here that measures a frame's cost against the period; the
/// plan of a frame is judged on a monitor (`backend/udev`).
fn landed(last_vblank: Option<Instant>, started: Instant) -> Option<Landing> {
    let now = Instant::now();
    last_vblank.map(|last| {
        let (aimed, shown) = (pace::next_vblank(last, FRAME, started), pace::next_vblank(last, FRAME, now));
        Landing { late: pace::late_by(aimed, shown, FRAME), off_ms: shown.saturating_duration_since(aimed).as_secs_f64() * 1000.0, slack_ms: None }
    })
}

fn laid_out(output: &smithay::output::Output, elements: &[render::NovaElement]) -> anyhow::Result<(bool, u64, RenderElementStates)> {
    let mut damage = OutputDamageTracker::from_output(output);
    let (_, states) = damage.damage_output(0, elements).map_err(|e| anyhow::anyhow!("laying out a frame: {e:?}"))?;
    Ok((false, 0, states))
}

/// The virtual vblank of monitor `id` at `at`: its next frame may be drawn
/// (after this dispatch, if anything changed meanwhile).
fn vblank(screens: &Rc<RefCell<Screens>>, state: &mut NovaState, id: OutputId, at: Instant) {
    let Ok(mut screens) = screens.try_borrow_mut() else { return };
    let first = screens.list.first().map(|s| s.id);
    // The monitor may have gone, or been changed since.
    let Some(screen) = screens.list.iter_mut().find(|s| s.id == id && s.frame.pending) else { return };
    screen.frame.pending = false;
    screen.frame.last_vblank = Some(at);
    // Animation wakes in phase with the first monitor.
    if first == Some(id) {
        state.frame.set_last_vblank(Some(at));
    }
}

/// The wake of monitor `id`'s failed frame came: the pass after this
/// dispatch draws it again. The monitor may have gone, or shown a frame since.
fn try_again(screens: &Rc<RefCell<Screens>>, id: OutputId) {
    let Ok(mut screens) = screens.try_borrow_mut() else { return };
    if let Some(screen) = screens.list.iter_mut().find(|s| s.id == id) {
        screen.frame.unflipped_vblank();
    }
}

/// The voice bench's audio, a level that rises and falls with pauses, fed
/// at the monitor's pace: the bench measures a talking orb.
pub(super) fn voice_bench_level(state: &mut NovaState) {
    let t = state.frame.started().elapsed().as_secs_f32(); // wall time: the bench's audio, not motion
    let level = if (t % 6.) < 1. { 0. } else { (0.45 + 0.35 * (t * 3.7).sin() + 0.2 * (t * 11.).sin()).clamp(0., 1.) };
    state.voice.hud_mut().audio_level(level, Instant::now());
}

/// The file of frame `seq` of `output` (`--frames`): its rows top to
/// bottom, 4 bytes RGBA a pixel, `w`×`h` as the name says; names sort in
/// the order the frames were drawn.
fn frame_name(seq: u64, output: &str, (w, h): (i32, i32)) -> String {
    format!("{seq:08}-{output}-{w}x{h}.rgba")
}

#[cfg(test)]
mod tests {
    use crate::frame::clock::OutputFrame;
    use std::time::{Duration, Instant};

    /// The pace [`super::draw`] keeps: a drawn monitor waits for its
    /// virtual vblank, and [`super::vblank`] lets the next frame through,
    /// in phase.
    #[test]
    fn a_drawn_frame_waits_for_its_virtual_vblank() {
        let hz60 = Duration::from_nanos(16_666_667);
        let t0 = Instant::now();
        let mut frame = OutputFrame::new(hz60);
        frame.drawn();
        let at = frame.shown_virtually(t0);
        assert!(frame.pending, "no other frame until then");
        assert_eq!(at, t0 + hz60, "no vblank yet: one period on");
        // The vblank comes: in phase from now on, however long the next frame waited.
        frame.pending = false;
        frame.last_vblank = Some(at);
        assert_eq!(frame.shown_virtually(at + Duration::from_millis(1000)), t0 + hz60 * 61);
    }

    use super::{Asked, Raster, Rasters, Work};
    use crate::BackendKind;

    /// Frames in a row with nothing asking for their pixels.
    fn quiet(rasters: &mut Rasters, n: usize) -> Vec<Work> {
        (0..n).map(|_| rasters.next(Asked::default())).collect()
    }

    /// Remote: a frame in which a window scrolled or the shell moved lays
    /// out the scene that goes to the client and draws no pixels — no
    /// llvmpipe on the way of the window's frame callback.
    #[test]
    fn remote_frame_exports_without_raster() {
        assert_eq!(Raster::of(BackendKind::Remote), Raster::OnRequest, "the client draws the desktop: the server only on request");
        let mut rasters = Rasters::new(Raster::of(BackendKind::Remote));
        assert_eq!(quiet(&mut rasters, 120), vec![Work::Scene; 120], "two seconds of scrolling at 60 Hz: not one raster");
    }

    /// Remote: a screenshot, an agent's `ui_*` or a capture gets one
    /// drawn frame, up to date, and the frames after it go back to the
    /// scene alone.
    #[test]
    fn shot_request_rasters_once() {
        let mut rasters = Rasters::new(Raster::OnRequest);
        quiet(&mut rasters, 30);
        let capture = Asked { capture: true, ..Default::default() };
        assert_eq!(rasters.next(capture), Work::Raster { whole: true }, "the kept scene is 30 frames old: built whole, so the picture is today's");
        assert_eq!(quiet(&mut rasters, 10), vec![Work::Scene; 10], "served: no more rasters until asked again");
        let shot = Asked { shot: true, ..Default::default() };
        assert_eq!(rasters.next(shot), Work::Raster { whole: true }, "--screenshot is a request too");
        assert_eq!(rasters.next(Asked::default()), Work::Scene);
    }

    /// Remote: a recording asks for frame after frame; each is drawn, and
    /// one right after a drawn one may bring the kept scene up to date.
    #[test]
    fn a_raster_right_after_one_brings_the_kept_scene_up_to_date() {
        let mut rasters = Rasters::new(Raster::OnRequest);
        let capture = Asked { capture: true, ..Default::default() };
        quiet(&mut rasters, 3);
        assert_eq!(rasters.next(capture), Work::Raster { whole: true });
        assert_eq!(rasters.next(capture), Work::Raster { whole: false }, "nothing went undrawn between them");
        assert_eq!(rasters.next(capture), Work::Raster { whole: false });
        assert_eq!(rasters.next(Asked::default()), Work::Scene, "the recording stopped");
        assert_eq!(rasters.next(capture), Work::Raster { whole: true }, "one frame undrawn: whole again");
    }

    /// Remote: a check that wants every frame (`--frames`, compare, the
    /// voice bench) gets every frame drawn, as before.
    #[test]
    fn checks_get_every_frame_in_remote_too() {
        let mut rasters = Rasters::new(Raster::OnRequest);
        let check = Asked { check: true, ..Default::default() };
        let first = rasters.next(check);
        assert!(matches!(first, Work::Raster { .. }), "{first:?}");
        for _ in 0..10 {
            assert_eq!(rasters.next(check), Work::Raster { whole: false });
        }
    }

    /// A headless NovaOS (not remote) draws every frame as before, kept
    /// scene brought up to date as before, asked or not.
    #[test]
    fn local_backend_still_rasters() {
        assert_eq!(Raster::of(BackendKind::Headless), Raster::Always);
        let mut rasters = Rasters::new(Raster::of(BackendKind::Headless));
        assert_eq!(quiet(&mut rasters, 60), vec![Work::Raster { whole: false }; 60]);
        for asked in [Asked { shot: true, ..Default::default() }, Asked { capture: true, ..Default::default() }, Asked { check: true, ..Default::default() }] {
            assert_eq!(rasters.next(asked), Work::Raster { whole: false }, "{asked:?}");
        }
    }

    /// What two remote monitors' next `n` frames do with `capture` waiting,
    /// asked as [`super::draw`] asks them; each frame is one a capture is
    /// due on, so it is laid out (and serves it) at the least.
    fn remote_frames(capture: &crate::screen::capture::Capture, n: usize) -> [Vec<Work>; 2] {
        use nova_core::OutputId;
        let mut monitors = [Rasters::new(Raster::OnRequest), Rasters::new(Raster::OnRequest)];
        let mut frames = [Vec::new(), Vec::new()];
        for (o, rasters) in monitors.iter_mut().enumerate() {
            let id = OutputId(o as u64);
            for _ in 0..n {
                frames[o].push(rasters.next(Asked { capture: capture.asks_on(id), ..Default::default() }));
            }
        }
        frames
    }

    /// T14b. Remote: recording or showing one window draws it into the
    /// capture's buffer; neither monitor is rastered for it, while frames
    /// still come to serve it.
    #[test]
    fn remote_window_capture_rasters_no_monitor() {
        use crate::screen::capture::{Capture, Source};
        use nova_core::{OutputId, WindowId};
        for wait_damage in [false, true] {
            let mut capture = Capture::default();
            capture.queue_for_test(Source::Window(WindowId(7)), wait_damage, false);
            if !wait_damage {
                assert!(capture.due_on(OutputId(0)) && capture.due_on(OutputId(1)), "the window's capture still gets its frame");
            }
            let [first, second] = remote_frames(&capture, 60);
            assert_eq!(first, vec![Work::Scene; 60], "wait_damage {wait_damage}: a second of a window's recording, no raster of monitor 0");
            assert_eq!(second, vec![Work::Scene; 60], "wait_damage {wait_damage}: nor of monitor 1");
        }
    }

    /// T14b. Remote: a recording of a monitor's screen rasters that
    /// monitor every frame, and not the other one.
    #[test]
    fn remote_screen_capture_rasters_its_monitor_only() {
        use crate::screen::capture::{Capture, Source};
        use nova_core::OutputId;
        let mut capture = Capture::default();
        capture.queue_for_test(Source::Output { output: OutputId(0), region: None }, true, false);
        let [first, second] = remote_frames(&capture, 4);
        let mut drawn = vec![Work::Raster { whole: true }];
        drawn.extend([Work::Raster { whole: false }; 3]);
        assert_eq!(first, drawn, "the recorded screen: every frame drawn, the first one whole");
        assert_eq!(second, vec![Work::Scene; 4], "the other monitor is not rastered for it");
    }

    #[test]
    fn frame_files_sort_as_they_were_drawn_and_say_their_size() {
        assert_eq!(super::frame_name(7, "NOVA-HEADLESS-1", (1920, 1200)), "00000007-NOVA-HEADLESS-1-1920x1200.rgba");
        assert!(super::frame_name(9, "A", (1, 1)) < super::frame_name(10, "A", (1, 1)));
    }
}
