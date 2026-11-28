// SPDX-License-Identifier: FSL-1.1-ALv2
// Copyright (c) 2026 Sergey Nemesh <snemesh@gmail.com>
//! A drawn frame on its way to the screen: captures served, the kept
//! scene, the queue for its vblank, the pace learnt ([`finish`]) — at once
//! when the frame is ready as drawn, or once the monitor's worker has
//! waited for its GPU and copied it ([`super::super::ready::job`]): until
//! then the frame waits parked in its monitor ([`park`]), the monitor
//! counts as busy (no frame is drawn on it, its clients hear nothing),
//! and the loop goes on with the input, the clients and the other
//! monitors ([`resume`]).

use super::super::{
    cursor_move,
    ready::{
        job::{Done, Job, Outcome},
        Failure, Unready,
    },
    Head, Udev,
};
use super::{client_time, cursor_on, planned, variable, Fence, Moment};
use crate::{
    frame::clock::pace,
    frame::profile::{
        steps::{self, Step},
        Built, Stopwatch,
    },
    render::{self, FrameElements},
    screen::capture,
    state::NovaState,
};
use nova_core::WindowId;
use smithay::{
    backend::{
        drm::DrmNode,
        renderer::gles::GlesRenderer,
    },
    output::Output,
    reexports::{
        calloop::{
            channel,
            timer::{TimeoutAction, Timer},
        },
        drm::control::crtc,
    },
    utils::{Logical, Point},
};
use std::{
    cell::RefCell,
    os::fd::OwnedFd,
    rc::Rc,
    sync::atomic::{AtomicU64, Ordering},
    time::{Duration, Instant},
};

/// A frame waiting on its GPU this long is told in the log: a frame's GPU
/// work takes milliseconds, so this is a GPU that hangs or is being reset
/// (amdgpu's own job timeout is 10 s). Only told: the frame waits on as
/// long as the worker lives ([`super::super::ready::job`]), its monitor
/// keeps showing the last frame, the rest of the session goes on.
const STILL_WAITING: Duration = Duration::from_secs(2);

/// Monitors whose frame flipped nothing, and when their vblank would come.
pub(super) type Unflipped = Vec<(DrmNode, crtc::Handle, Instant)>;

/// Frames parked so far: a worker's answer goes to the frame it is for.
static PARKED: AtomicU64 = AtomicU64::new(0);

/// What the render of a frame gave, when it gave a frame.
pub(super) struct Shown {
    pub empty: bool,
    pub feedback: Option<smithay::desktop::utils::OutputPresentationFeedback>,
    /// The fence of GPU work left, and whether there is some without one.
    pub gpu: (Option<OwnedFd>, bool),
    pub cursor_plane: bool,
    pub reshaded: u64,
}

/// Why the render failed, as Smithay said it (kept as words: a parked
/// frame outlives the borrow its error type carries the types of).
pub(super) struct RenderError(pub String);

impl std::fmt::Debug for RenderError {
    fn fmt(&self, f: &mut std::fmt::Formatter<'_>) -> std::fmt::Result {
        f.write_str(&self.0)
    }
}

/// A drawn frame and what its way to the screen needs from its drawing.
pub(super) struct Drawn {
    pub result: Result<Shown, Failure<RenderError>>,
    pub frame: FrameElements,
    pub windows: Vec<WindowId>,
    pub held: Option<Point<f64, Logical>>,
    pub clear: [f32; 4],
    pub output: Output,
    pub cursor_off: Option<render::cursor_plane::Off>,
    pub plan: pace::Plan,
    pub at_once: bool,
    pub locked: bool,
    pub drawn_at: Point<f64, Logical>,
    pub pointer: bool,
    pub new_look: bool,
    pub content: bool,
    pub build: Duration,
    pub watch: Stopwatch,
    pub now: Instant,
    pub primary: bool,
}

/// A frame parked in its monitor until its worker answers.
pub(in crate::backend::udev) struct Parked {
    id: u64,
    drawn: Drawn,
    since: Instant,
}

/// A frame just parked, its job to hand to the monitor's worker ([`dispatch`]).
pub(super) struct Parking {
    node: DrmNode,
    crtc: crtc::Handle,
    id: u64,
    job: Job,
}

/// Parks `drawn` in `head`: its frame is drawn as far as the monitor's
/// changes go (what comes meanwhile is the next frame's), and waits for `job`.
/// The clients too slow for the late draw hear now, not once it is shown
/// ([`Moment::Drawn`]): the draw took their commits, and they draw their
/// next frame while the GPU finishes this one — on a loop that waited, they
/// heard only after the wait, and a slow GPU cost them a frame on top.
pub(super) fn park(head: &mut Head, state: &mut NovaState, drawn: Drawn, job: Job) -> Parking {
    let id = PARKED.fetch_add(1, Ordering::Relaxed);
    head.frame.drawn();
    // Their callbacks carry when this frame is planned to show.
    let shown = drawn.plan.shown_at.unwrap_or_else(Instant::now).saturating_duration_since(state.start);
    let heard = state.send_frames_at(&drawn.output, shown, Moment::Drawn { late: drawn.plan.late });
    if let Some(stats) = state.frame.profile_mut() {
        stats.pace_mut().heard(heard);
    }
    tracing::debug!(output = %drawn.output.name(), id, "frame parked for its GPU");
    head.parked = Some(Parked { id, drawn, since: Instant::now() });
    Parking { node: head.gpu, crtc: head.crtc, id, job }
}

/// Hands the parked frames' jobs to their monitors' workers. A job no
/// worker takes is made here on the loop, and its frame goes on at once.
pub(super) fn dispatch(data: &Rc<RefCell<Udev>>, state: &mut NovaState, d: &mut Udev, parkings: Vec<Parking>, fences: &mut Vec<Fence>, flat: &mut Unflipped) {
    if parkings.is_empty() {
        return;
    }
    let Some(done) = done_sender(data, state, d) else {
        for Parking { node, crtc, id, job } in parkings {
            let (copy, outcome) = job.run();
            resume(d, state, Done { node, crtc, id, copy, outcome }, fences, flat);
        }
        return;
    };
    for Parking { node, crtc, id, job } in parkings {
        let Some(head) = d.head_mut(node, crtc) else { continue };
        if let Err(job) = head.ready.send((node, crtc), id, job, &done) {
            let (copy, outcome) = job.run();
            resume(d, state, Done { node, crtc, id, copy, outcome }, fences, flat);
            continue;
        }
        arm_watch(data, state, head);
    }
}

/// The channel the workers answer on, made with the first job: its
/// answers come into the loop as events ([`resumed`]).
fn done_sender(data: &Rc<RefCell<Udev>>, state: &NovaState, d: &mut Udev) -> Option<channel::Sender<Done>> {
    if let Some(done) = &d.ready_done {
        return Some(done.clone());
    }
    let (tx, rx) = channel::channel::<Done>();
    let data = data.clone();
    let inserted = state.loop_handle.insert_source(rx, move |event, _, state| {
        if let channel::Event::Msg(done) = event {
            resumed(&data, state, done);
        }
    });
    match inserted {
        Ok(_) => {
            d.ready_done = Some(tx.clone());
            Some(tx)
        }
        Err(err) => {
            tracing::warn!(error = %err.error, "gpu wait: no channel for the workers; frames are made ready on the event loop");
            None
        }
    }
}

/// A worker answered: the frame goes on its way, as a frame drawn now would.
fn resumed(data: &Rc<RefCell<Udev>>, state: &mut NovaState, done: Done) {
    let mut fences = Vec::new();
    let mut unflipped = Vec::new();
    {
        let mut guard = data.borrow_mut();
        resume(&mut guard, state, done, &mut fences, &mut unflipped);
    }
    super::after_pass(data, state, fences, unflipped);
}

/// `done`'s frame, if its monitor still waits for it, goes on: shown when
/// ready, else tried again as a failed render.
fn resume(d: &mut Udev, state: &mut NovaState, done: Done, fences: &mut Vec<Fence>, unflipped: &mut Unflipped) {
    let Udev { heads, renderer, .. } = d;
    // The monitor may have gone, or been reset, since.
    let Some(head) = heads.iter_mut().find(|h| h.gpu == done.node && h.crtc == done.crtc) else { return };
    if head.parked.as_ref().is_none_or(|p| p.id != done.id) {
        return;
    }
    let Parked { mut drawn, since, .. } = head.parked.take().expect("checked above");
    let waited = since.elapsed();
    tracing::debug!(output = %drawn.output.name(), id = done.id, waited_ms = waited.as_secs_f64() * 1000.0, "frame resumed");
    if waited >= STILL_WAITING {
        tracing::info!(output = %drawn.output.name(), waited_ms = waited.as_millis() as u64, "gpu wait: the frame's GPU work is done after all");
    }
    let shadows = head.shadows.clone();
    let unready = match done.outcome {
        Outcome::Ready(took) => {
            if let (Some(copy), Some(took), Some(shadows)) = (&done.copy, took, &shadows) {
                shadows.copied(copy, took);
            }
            None
        }
        Outcome::Unready(why) => Some(why),
        Outcome::CopyRefused(why) => {
            if let Some(shadows) = &shadows {
                shadows.refuse_offload(&why);
            }
            Some(Unready::Copy(why))
        }
    };
    if let Some(why) = unready {
        drawn.result = Err(Failure::Unready(why));
        // Its changes were taken as drawn when it parked: drawn whole again.
        head.frame.dirty = true;
    }
    let (node, crtc) = (head.gpu, head.crtc);
    if let Some(at) = finish_parked(renderer, head, state, drawn, fences) {
        unflipped.push((node, crtc, at));
    }
}

/// The log is told of a monitor whose frame has waited on its GPU for
/// [`STILL_WAITING`]: one timer per monitor, armed when a frame parks and
/// none is armed, again when it fires only while frames still park.
pub(super) fn arm_watch(data: &Rc<RefCell<Udev>>, state: &NovaState, head: &mut Head) {
    if std::mem::replace(&mut head.wait_watched, true) {
        return;
    }
    let (node, crtc) = (head.gpu, head.crtc);
    let id = head.parked.as_ref().map(|p| p.id);
    let data = data.clone();
    let armed = state.loop_handle.insert_source(Timer::from_duration(STILL_WAITING), move |_, _, state| {
        let mut d = data.borrow_mut();
        let Some(head) = d.head_mut(node, crtc) else { return TimeoutAction::Drop };
        head.wait_watched = false;
        match head.parked.as_ref() {
            Some(p) if Some(p.id) == id => {
                let waited = p.since.elapsed();
                let waited_ms = waited.as_millis() as u64;
                let what = "gpu wait: a frame still waits for its GPU; the monitor shows its last frame meanwhile";
                tracing::warn!(output = %p.drawn.output.name(), waited_ms, "{what}");
            }
            // Another frame waits now: watched from now on.
            Some(_) => arm_watch(&data, state, head),
            None => {}
        }
        TimeoutAction::Drop
    });
    if armed.is_err() {
        head.wait_watched = false;
    }
}

/// A frame drawn now goes on its way at once.
pub(super) fn finish(renderer: &mut GlesRenderer, head: &mut Head, state: &mut NovaState, drawn: Drawn, fences: &mut Vec<Fence>) -> Option<Instant> {
    go(renderer, head, state, drawn, fences, false)
}

fn finish_parked(renderer: &mut GlesRenderer, head: &mut Head, state: &mut NovaState, drawn: Drawn, fences: &mut Vec<Fence>) -> Option<Instant> {
    go(renderer, head, state, drawn, fences, true)
}

/// The frame's way to the screen. `parked`: its changes were taken as drawn
/// when it parked ([`park`]), and what came since stays due.
fn go(renderer: &mut GlesRenderer, head: &mut Head, state: &mut NovaState, drawn: Drawn, fences: &mut Vec<Fence>, parked: bool) -> Option<Instant> {
    let Drawn {
        result, mut frame, windows, held, clear, output, cursor_off, plan, at_once,
        locked, drawn_at, pointer, new_look, content, build, mut watch, now, primary,
    } = drawn;
    if result.is_ok() {
        // Screenshots and screen sharing draw the same elements, the
        // pointer where it is, not where the frame left the plane. Asked
        // now, not when the frame was built: a frame parked for its GPU
        // ([`park`]) serves the captures that came while it waited, and a
        // frame's held pointer stays where the plane was last put by a
        // frame, the first one on the monitor while it only moves (#2149).
        let real = (held.is_some() && state.capture.asks_on(head.id)).then(|| cursor_on(renderer, head, state));
        let cursor = real.as_deref().unwrap_or(frame.cursor());
        capture::serve(renderer, state, &capture::Frame { output: head.id, cursor, scene: frame.scene(), clear }, &mut head.chrome);
    }
    let scene = frame.fresh.take();
    head.last = Some(frame.into_kept());
    let Shown { empty, feedback, gpu: (gpu, blind), cursor_plane, reshaded } = match result {
        Ok(shown) => {
            head.cursor_on_plane = shown.cursor_plane;
            shown
        }
        // Nothing flipped and no vblank will come: the monitor waits for the
        // one it would have had, its clients hear their callbacks then, and
        // the frame — still due, the windows it took with it — is drawn
        // again; a GPU that keeps failing is tried slowly ([`failed`]).
        Err(err) => {
            if let Failure::Unready(_) = err {
                head.surface.with_compositor(|c| c.reset_buffer_ages());
            }
            let failed = head.frame.failed(windows, Instant::now());
            if let Some(in_a_row) = failed.tell {
                tracing::warn!(%err, output = %output.name(), in_a_row, "frame not shown: it is tried again");
            }
            return failed.wake;
        }
    };
    let mut refusal = None;
    let queued = !empty
        && match steps::time(Step::Queue, || head.surface.queue_frame(feedback)) {
            Ok(()) => true,
            Err(err) => {
                refusal = Some(err);
                false
            }
        };
    // What the kernel refused is due whole again: the try after it draws it.
    let refused = refusal.is_some();
    let unflipped = if queued {
        if let Some(failed) = head.frame.recovered() {
            tracing::info!(output = %output.name(), failed, "frames are shown again");
        }
        crate::session::startup::frame_shown();
        head.frame.flip_queued();
        head.flip_at = Some(Instant::now());
        cursor_move::queued(head, drawn_at, cursor_plane && pointer, new_look);
        head.pending_locked = locked;
        let frame = head.pace.queued(plan);
        let done = Instant::now();
        match gpu {
            Some(fd) => {
                head.gpu_gate.queued();
                fences.push(Fence { node: head.gpu, crtc: head.crtc, fd, from: plan.render_at, queued: done, frame });
            }
            // Drawn whole by now (waited for, or reached): its time is all of it.
            None if !blind => {
                let took = done.saturating_duration_since(plan.render_at);
                head.pace.ready(frame, done);
                head.pace.learn(frame, took, done);
            }
            // GPU work left and no fence out of it: unseen (#1628).
            None => head.pace.blind(frame, done.saturating_duration_since(plan.render_at), done),
        }
        if let Some(stats) = state.frame.profile_mut() {
            head.pending_commit = stats.take_commit();
            let budget = plan.shown_at.filter(|_| plan.late).map(|shown| shown - plan.render_at);
            stats.pace_mut().paced(planned(head, plan, at_once), budget, now.saturating_duration_since(plan.render_at), cursor_plane);
            if let Some(why) = cursor_off {
                stats.pace_mut().cursor_off(why);
            }
            if primary {
                stats.pace_mut().vrr(variable(head));
                stats.pace_mut().drawn(done.saturating_duration_since(now), head.pace.predict.spread(), head.pace.margin);
            }
        }
        None
    } else {
        if empty && locked {
            // Nothing changed: the screen already shows the locked frame.
            state.lock_frame_shown(head.id);
        }
        // A frame without damage holds nothing up; one the kernel refused
        // is tried again at the vblank it would have had, as a failed render.
        Some(match refusal {
            None => head.frame.wait_unflipped(Instant::now()),
            Some(err) => {
                let failed = head.frame.failed(Vec::new(), Instant::now());
                if let Some(in_a_row) = failed.tell {
                    tracing::warn!(?err, output = %output.name(), in_a_row, "queue frame failed: it is tried again");
                }
                failed.wake
            }
        })
    };
    let (glass, glass_parts) = head.chrome.frame_glass();
    if let Some(stats) = state.frame.profile_mut() {
        let built = Built::of(scene.is_some(), content, head.frame.wallpaper, build);
        stats.glass(built, glass, glass_parts);
        stats.frame(built, watch.lap(), empty);
        if !empty {
            stats.reshaded(built, reshaded);
        }
    }
    if !parked {
        head.frame.drawn();
    }
    head.frame.dirty |= refused;
    if let Some(scene) = scene {
        state.scene_drawn(head.id, scene);
        head.chrome.end_frame();
    }
    // A flipped frame's clients hear on its vblank, those too slow for the
    // late draw right now ([`Moment::Drawn`]; a parked frame's heard when it
    // parked: [`park`]); an unflipped one's at the time its vblank would come.
    if unflipped.is_none() && !parked {
        let heard = state.send_frames_at(&output, client_time(head, state.start, Instant::now()), Moment::Drawn { late: plan.late });
        if let Some(stats) = state.frame.profile_mut() {
            stats.pace_mut().heard(heard);
        }
    }
    unflipped.flatten()
}
