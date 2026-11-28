// SPDX-License-Identifier: FSL-1.1-ALv2
// Copyright (c) 2026 Sergey Nemesh <snemesh@gmail.com>
//! Frames of the lit monitors: each one is drawn when something on it
//! changed and its last frame is on screen; a pointer that only moved is
//! drawn over the last frame's elements, a wallpaper that only twinkled or
//! drifted under them, and a window that only drew a new buffer among them. A frame that flipped nothing waits for
//! the vblank it would have had.
//!
//! A due frame is drawn late, just its measured time before the vblank it
//! is for ([`pace`]): the loop sleeps until then on the frame clock's one
//! timer, so the frame takes in every commit and pointer motion that came
//! meanwhile. What it took is measured up to the GPU's fence. Clients hear
//! their frame callbacks when their frame is on screen (the vblank), so
//! what they draw then makes the late draw of the same period
//! ([`crate::frame::clock::heed`]).

mod finish;

pub(super) use finish::Parked;
use super::{cursor_move, cursor_thread::CursorThread, heads, ready::{self, Failure}, Head, Udev, CURSOR_REACH};
use crate::{
    screen::capture,
    frame::clock::{heed::Moment, pace::{self, Work}, shown::OutputPace},
    frame::profile::{
        steps::{self, Step},
        Planned, Stopwatch,
    },
    render::{self, NovaElement},
    state::NovaState,
};
use nova_core::OutputId;
use smithay::{
    backend::{
        drm::{
            compositor::{FrameFlags, PrimaryPlaneElement},
            DrmNode,
        },
        renderer::{element::Element, gles::GlesRenderer},
    },
    reexports::{
        calloop::{
            generic::Generic,
            timer::{TimeoutAction, Timer},
            Interest, Mode, PostAction,
        },
        drm::control::crtc,
    },
    utils::{Logical, Physical, Point, Scale, Size},
};
use std::{
    cell::RefCell,
    os::fd::OwnedFd,
    rc::Rc,
    time::{Duration, Instant},
};

/// A frame's GPU work still running when it was queued: its fence, and
/// when the frame started.
struct Fence {
    node: DrmNode,
    crtc: crtc::Handle,
    fd: OwnedFd,
    from: Instant,
    /// When it was queued (`NOVA_PROFILE`: what the GPU took after that).
    queued: Instant,
    /// Its number in the monitor's pace ([`pace::Pace::ready`]).
    frame: u64,
}

/// Draw every monitor something changed on whose last frame is on screen.
pub(super) fn render(data: &Rc<RefCell<Udev>>, state: &mut NovaState) {
    let mut guard = data.borrow_mut();
    let d = &mut *guard;
    let changes = state.frame.take_changes();
    for head in &mut d.heads {
        let here = pointer_near(state, head.id);
        head.frame.take(&changes, head.id, here);
        // Voice was already advanced: this runs at the end of after_dispatch.
        let orb = head.chrome.orb.poll();
        if let (true, false, Some(stats)) = (orb, head.frame.dirty, state.frame.profile_mut()) {
            stats.marked("orb");
            stats.marks_taken();
        }
        head.frame.dirty |= orb;
        // A changed scene also lets go of the client buffers the old one holds.
        if head.frame.dirty {
            head.last = None;
        }
    }
    if !d.active {
        // Another console has the monitors: nothing of ours is on them, so
        // a locker need not wait; the first frame back is a locked one.
        state.lock_all_shown();
        return;
    }
    // A renderer lost to a GPU reset and not made anew yet draws nothing.
    if !super::reset::ready(d, state) {
        return;
    }
    let mut unflipped = Vec::new();
    let mut fences = Vec::new();
    let mut parkings = Vec::new();
    for (i, head) in d.heads.iter_mut().enumerate() {
        let Some(gpu) = d.gpus.iter_mut().find(|g| g.node == head.gpu) else { continue };
        let plane = gpu.manager.device().cursor_size();
        let plane_size = Size::<i32, Physical>::from((plane.w as i32, plane.h as i32));
        if let Some(at) = render_head(&mut gpu.cursor, &mut d.renderer, head, state, i == 0, plane_size, &mut fences, &mut parkings) {
            unflipped.push((head.gpu, head.crtc, at));
        }
    }
    // Frames whose GPU work or copy a worker does ([`finish::park`]).
    finish::dispatch(data, state, d, parkings, &mut fences, &mut unflipped);
    // What the cursor workers' ioctls took (`NOVA_PROFILE`; taken every pass,
    // so a period counts its own).
    for gpu in &d.gpus {
        let moves = gpu.cursor.take_moves();
        if let Some(stats) = state.frame.profile_mut() {
            stats.pace_mut().cursor_moves(moves);
        }
    }
    super::reset::after_pass(d, state);
    drop(guard);
    after_pass(data, state, fences, unflipped);
}

/// After frames went on their way: the paces told, flips watched, fences
/// waited for, monitors that flipped nothing woken at their vblank.
fn after_pass(data: &Rc<RefCell<Udev>>, state: &mut NovaState, fences: Vec<Fence>, unflipped: finish::Unflipped) {
    publish(&data.borrow(), state);
    super::watch_flips(data, state);
    for fence in fences {
        measure_gpu(data, state, fence);
    }
    for (node, crtc, at) in unflipped {
        let timer_data = data.clone();
        let armed = state.loop_handle.insert_source(Timer::from_deadline(at), move |_, _, state| {
            estimated_vblank(&timer_data, state, node, crtc);
            TimeoutAction::Drop
        });
        if let Err(err) = armed {
            // Without the timer, carry on at once rather than freeze the monitor.
            tracing::warn!(error = %err.error, "cannot wait for the next vblank");
            estimated_vblank(data, state, node, crtc);
        }
    }
}

/// The time a monitor whose frame flipped nothing would have had its
/// vblank: the next frame may be drawn, and clients hear their callbacks.
fn estimated_vblank(data: &Rc<RefCell<Udev>>, state: &mut NovaState, node: DrmNode, crtc: crtc::Handle) {
    let (output, time) = {
        let mut guard = data.borrow_mut();
        // The monitor may have gone, or queued a flip since.
        let Some(head) = guard.head_mut(node, crtc) else { return };
        if !head.frame.unflipped_vblank() {
            return;
        }
        (head.output.clone(), client_time(head, state.start, Instant::now()))
    };
    publish(&data.borrow(), state);
    state.send_frames_at(&output, time, Moment::Estimated);
}

/// The time a frame callback carries: when the frame the client draws on
/// it will be on screen, in the base of input events' times
/// ([`NovaState::start`]). Steady callbacks then carry times exactly a
/// period apart, and a client that animates to them draws each frame
/// where it stands when it shows; the exact time of the vblank that
/// showed a frame comes with wp_presentation. A frame held for its time
/// already says when it shows.
pub(super) fn client_time(head: &Head, start: Instant, now: Instant) -> Duration {
    let held = head.pace.held().and_then(|p| p.shown_at).filter(|_| !head.busy());
    let shown = held.or_else(|| pace::plan(head.frame.last_vblank, head.frame.interval, budget(head), head.busy(), variable(head), now).shown_at);
    shown.unwrap_or(now).saturating_duration_since(start)
}

/// What the animations need of every monitor's pace
/// ([`crate::frame::clock::FrameClock::tick_time`]).
pub(super) fn publish(d: &Udev, state: &mut NovaState) {
    state.frame.set_paces(d.heads.iter().map(|head| OutputPace {
        last_vblank: head.frame.last_vblank,
        budget: budget(head),
        variable: variable(head),
        queued: head.busy(),
        held: head.pace.held(),
        ..OutputPace::new(head.id, head.frame.interval)
    }));
}

/// How long before its vblank the monitor's next frame starts; `None`: at once.
pub(super) fn budget(head: &Head) -> Option<Duration> {
    head.pace.budget()
}

/// The monitor runs variable refresh: a flip shows as soon as it is ready,
/// but not sooner than a period after the last one.
pub(super) fn variable(head: &Head) -> bool {
    head.surface.with_compositor(|c| c.vrr_enabled())
}

/// The frame's time ends when the GPU is done with it: the fence's file
/// descriptor becomes readable then, and wakes the loop once. The frame is
/// ready for the kernel then too: the margin measures its slack from there
/// ([`pace::Pace::ready`]). The wake comes a little after the signal, so
/// the slack it gives is never more than the real one.
fn measure_gpu(data: &Rc<RefCell<Udev>>, state: &mut NovaState, fence: Fence) {
    let Fence { node, crtc, fd, from, queued, frame } = fence;
    let data = data.clone();
    let source = Generic::new(fd, Interest::READ, Mode::OneShot);
    let gate = data.clone();
    let inserted = state.loop_handle.insert_source(source, move |_, _, state| {
        let done = Instant::now();
        let mut held = false;
        // Borrowed for sure, not tried: the gate's count must go down with
        // every fence, or a virtual GPU's monitor would wait for good. The
        // loop runs this between other sources, none of which holds it.
        {
            let mut d = data.borrow_mut();
            if let Some((i, head)) = d.heads.iter_mut().enumerate().find(|(_, h)| h.gpu == node && h.crtc == crtc) {
                let took = done.saturating_duration_since(from);
                head.pace.ready(frame, done.max(queued));
                head.pace.learn(frame, took, done);
                if let (0, Some(stats)) = (i, state.frame.profile_mut()) {
                    stats.pace_mut().gpu_tail(done.saturating_duration_since(queued));
                }
                held = head.gpu_gate.done();
            }
        }
        // A virtual GPU's flip that came first is on screen only now.
        if held {
            super::vblank(&data, state, node, crtc, None);
        }
        Ok(PostAction::Remove)
    });
    if let Err(err) = inserted {
        // Without it the next frames are judged by their CPU time alone,
        // and a miss widens the budget; a virtual GPU's flip is not held for it.
        tracing::debug!(error = %err.error, "cannot wait for the GPU's fence");
        let held = gate.borrow_mut().head_mut(node, crtc).is_some_and(|h| h.gpu_gate.done());
        if held {
            super::vblank(&gate, state, node, crtc, None);
        }
    }
}


/// The pointer is over a monitor or near enough to its edge to show on it.
fn pointer_near(state: &NovaState, id: OutputId) -> bool {
    let s = state.wm.screen(id);
    let p = state.input.pointer_pos();
    let r = CURSOR_REACH;
    p.x >= s.x as f64 - r && p.y >= s.y as f64 - r && p.x < (s.x + s.w) as f64 + r && p.y < (s.y + s.h) as f64 + r
}

/// Where the pointer's hotspot is on `head` (physical px), at `at` on the desktop.
fn on_head(head: &Head, state: &NovaState, at: Point<f64, Logical>) -> Point<i32, Physical> {
    let s = state.wm.screen(head.id);
    (at - Point::<f64, Logical>::from((s.x as f64, s.y as f64))).to_physical(head.scale).to_i32_round()
}

/// Where the pointer's hotspot is on `head` now (physical px).
pub(super) fn hotspot(head: &Head, state: &NovaState) -> Point<i32, Physical> {
    on_head(head, state, state.input.pointer_pos())
}

/// The pointer's elements on a monitor: none where it is not.
pub(super) fn cursor_on(renderer: &mut GlesRenderer, head: &mut Head, state: &NovaState) -> Vec<NovaElement> {
    if !pointer_near(state, head.id) {
        return Vec::new();
    }
    render::cursor_elements(renderer, &mut head.chrome, state, head.id, head.scale)
}

/// Draw one monitor if it is due. `Some(time)`: its frame flipped nothing,
/// and its clients hear at `time`, when its next vblank would come (a wake
/// to arm; `None` too when one is armed already). `primary`:
/// the dock's monitor, whose pace `NOVA_PROFILE` tells; `plane_size`:
/// the device's cursor plane size, for why a pointer stayed off it.
#[allow(clippy::too_many_arguments)] // the draw pass's parts of one monitor, each its own borrow
fn render_head(
    mover: &mut CursorThread,
    renderer: &mut GlesRenderer,
    head: &mut Head,
    state: &mut NovaState,
    primary: bool,
    plane_size: Size<i32, Physical>,
    fences: &mut Vec<Fence>,
    jobs: &mut Vec<finish::Parking>,
) -> Option<Instant> {
    // A pointer that only moved moves the plane now, outside the frames,
    // whether a frame is queued or not ([`cursor_move`]).
    cursor_move::aside(mover, renderer, head, state);
    // Variable refresh while a fullscreen window shows ([`crate::outputs::vrr`]).
    if heads::follow_vrr(head, state.wm.fullscreen_on(head.id)) {
        state.vrr_switched(&head.output.name(), variable(head));
    }
    let capture_due = state.capture.due_on(head.id);
    let changed = head.frame.due() || (capture_due && head.last.is_none());
    // A frame queued, or parked for its GPU ([`finish::park`]): nothing new is drawn.
    if head.busy() || !changed {
        // Nothing new to show (or a frame waits for vblank): a capture
        // that wants a frame now gets the last frame's elements, without
        // a page flip. They are lent, not taken: the next frame builds on
        // them (before, every commit that came while a frame was queued
        // dropped them, and every frame built the whole scene).
        let cursor = if capture_due && head.last.is_some() { cursor_on(renderer, head, state) } else { Vec::new() };
        let (id, clear) = (head.id, render::clear_color(state));
        render::lend(&head.last, capture_due, |scene| {
            let frame = capture::Frame { output: id, scene: &scene.elements, cursor: &cursor, clear };
            capture::serve(renderer, state, &frame, &mut head.chrome);
        });
        return None;
    }
    // Drawn late: the loop sleeps until the frame's time, and every commit
    // and motion that comes meanwhile is in it.
    let now = Instant::now();
    // Why the frame is drawn, the heaviest change in it named ([`Work`]): a scene built anew (without a kept
    // scene every frame builds one), windows' content, the wallpaper, the
    // pointer alone.
    let mut work = match () {
        _ if head.frame.dirty || head.last.is_none() => scene_work(state),
        _ if !head.frame.content.is_empty() => Work::Render,
        _ if head.frame.wallpaper => Work::Ambient,
        _ => Work::Pointer,
    };
    // A pointer motion that came alone moves the cursor now, not late
    // (nothing is queued here): it shows on the next vblank ([`pace::alone`]).
    // A motion that came alone is drawn at once with a wallpaper step too:
    // the first motion after a pause often finds a step waiting, and late
    // it would wait the step's budget (~4.6 ms at 4K) on top of its vblank.
    let pointer_led = work == Work::Pointer || (work == Work::Ambient && head.frame.cursor);
    let at_once = pointer_led && state.frame.pointer_alone(head.frame.interval, head.frame.last_vblank);
    let plan = match at_once {
        true => head.pace.at_once(head.frame.last_vblank, head.frame.interval, variable(head), now),
        false => head.pace.plan(head.frame.last_vblank, head.frame.interval, variable(head), now),
    };
    if plan.render_at > now {
        state.frame.arm_wakeup(&state.loop_handle, plan.render_at);
        return None;
    }
    head.pace.release();
    let locked = state.lock.hides_desktop();
    let mut watch = Stopwatch::start(state.frame.profile().is_some());
    // A pointer that only moved is drawn over the last frame's elements,
    // a wallpaper that only twinkled or drifted under them, and a window
    // that only drew a new buffer among them: building the scene costs far
    // more than the frame itself.
    let windows = std::mem::take(&mut head.frame.content);
    let content = !windows.is_empty();
    let changed = render::Changed { scene: head.frame.dirty, wallpaper: head.frame.wallpaper, windows: &windows };
    let mut live = render::Live { renderer, chrome: &mut head.chrome, state, output: head.id, scale: head.scale };
    let render::Brought { last, refused } = render::bring(head.last.take(), &changed, &mut live);
    if let (Some(why), Some(stats)) = (refused, state.frame.profile_mut()) {
        stats.refused(why);
    }
    // The kept scene could not be brought up to date: this frame builds the
    // scene anew after all, and its time is a scene's.
    if last.is_none() {
        work = scene_work(state);
    }
    // Windows or the shell drew: the waves wait for quiet ([`crate::chrome::ambient`]).
    if matches!(work, Work::Render | Work::Scene | Work::Motion) {
        state.shell.ambient_mut().busy(now);
    }
    // The scene (built, or the last one again), the pointer, the overlay:
    // the screenshot overlay is built every frame, like the pointer, and
    // stays out of captures.
    let pointer = pointer_near(state, head.id);
    // While the plane moves outside the frames, a frame leaves it where it
    // stands: the pointer is drawn where Smithay last placed it, and the
    // patched Smithay keeps the unchanged plane out of the commit
    // ([`cursor_move::held_at`], vendor/smithay/NOVAOS-PATCH.md).
    let held = cursor_move::held_at(mover, head, state);
    let (drawn_at, new_look) = (held.unwrap_or(state.input.pointer_pos()), head.frame.cursor_look);
    let frame = render::frame_elements_at(renderer, &mut head.chrome, state, head.id, head.scale, pointer.then_some(held), last);
    let build = watch.lap();
    // The screen as the user sees it: the mode's pixels turned with the picture.
    let size = crate::outputs::turn::upright(head.output.current_transform(), head.output.current_mode().map_or((0, 0), |m| (m.size.w, m.size.h)));
    head.frame.cursor_shown = !frame.cursor().is_empty();
    let clear = render::clear_color(state);
    let output = head.output.clone();
    // What the frame shows is reported to clients once its vblank comes.
    // The pointer goes to the cursor plane when it fits there (topmost, of
    // kind `Cursor`, ARGB8888 unscaled: [`render::cursor_elements`]):
    // moving it then redraws nothing — the primary plane's damage is empty
    // and only the plane's position changes.
    // Drawn as built, or what moves over a flat layer of what lies still
    // ([`render::compose`]); captures and the kept scene keep the elements.
    let render::compose::Composition { elements: mut composed, flat } = steps::time(Step::Compose, || head.chrome.compose(renderer, &frame.elements, frame.scene_start(), size, head.scale, clear));
    // The window under the pointer stays off the overlay planes, where the
    // display may not show the cursor ([`super::scanout::PointerOverPlanes`]).
    // A virtual GPU's host draws the cursor plane itself, where its own
    // pointer is: it is told where the tip lies in the plane's picture
    // (`HOTSPOT_X/Y`, vendor/smithay/NOVAOS-PATCH.md). Hardware ignores it.
    if let Some(top) = frame.cursor().first() {
        let tip = on_head(head, state, drawn_at) - top.geometry(Scale::from(head.scale)).loc;
        head.surface.with_compositor(|c| c.set_cursor_hotspot(tip));
    }
    let reach = frame.cursor().iter().map(|e| e.geometry(Scale::from(head.scale))).reduce(|a, b| a.merge(b));
    head.pointer_planes.pointer_drawn(on_head(head, state, drawn_at), reach);
    let flags = head.pointer_planes.flags(hotspot(head, state), &super::scanout::window_rects(&composed, &state.wm, &head.output, Scale::from(head.scale)));
    // A device that only shows takes no window's buffer: its planes carry
    // the frame and the cursor.
    let flags = if head.shows_only { flags & FrameFlags::ALLOW_CURSOR_PLANE_SCANOUT } else { flags };
    // What lies only over a window's own margin goes under it, so the
    // window can go on a plane ([`super::scanout::lift`]); not in a frame
    // that puts no window on one.
    if flags.contains(FrameFlags::ALLOW_OVERLAY_PLANE_SCANOUT) {
        super::scanout::lift(&mut composed, &state.wm, &head.output, smithay::utils::Scale::from(head.scale));
    }
    let shadows = head.shadows.as_deref().filter(|s| s.on());
    let slow = super::slow_gpu::of(&output.name());
    let rendered = steps::time(Step::Render, || head.surface.render_frame(renderer, &composed, clear, flags)).map_err(Failure::Render);
    let result = rendered.and_then(|mut r| {
        render::compose::merge(flat, &mut r.states);
        // Where the kernel cannot be handed the frame's fence (NVIDIA's
        // driver before 560.35.3 — not yet seen on hardware, #1726 —, legacy
        // KMS, a GL without native fences: llvmpipe on vkms)
        // nothing holds the flip until the GPU has drawn the frame: Mesa's
        // drivers wait by themselves (implicit sync), NVIDIA's does not, and
        // the screen showed frames half drawn. The frame is waited for here
        // then, as anvil and cosmic-comp do; its time is measured whole.
        // Blind: GPU work left and no fence out of it ([`pace::Pace::blind`]).
        // A display of its own buffers: the frame goes there once drawn
        // ([`super::copy`]). Not drawn or not copied, it is not shown (#1724).
        // Both are a worker's where they can be ([`ready::job`]): the frame
        // waits parked and the loop goes on; else they are made here.
        let mut job = None;
        if let (false, PrimaryPlaneElement::Swapchain(frame)) = (r.is_empty, &r.primary_element) {
            let needs = ready::Needs { wait: r.needs_sync() || slow.is_some(), copy: shadows.is_some() };
            if needs.wait || needs.copy {
                job = ready::job::Job::of(needs, frame, shadows, slow);
                if job.is_none() {
                    ready::prepare(needs, &mut ready::Swapchain { frame, shadows, slow }).map_err(Failure::Unready)?;
                }
            }
        }
        let gpu = match &r.primary_element {
            PrimaryPlaneElement::Swapchain(e) if job.is_none() && !r.is_empty && !e.sync.is_reached() => {
                e.sync.export().map_or((None, true), |fd| (Some(fd), false))
            }
            _ => (None, false),
        };
        let cursor_plane = r.cursor_element.is_some();
        if !r.is_empty {
            head.pointer_planes.planes_used(r.overlay_elements.iter().map(|e| e.geometry(Scale::from(head.scale))).collect());
        }
        // Pixels the primary plane drew anew (`NOVA_PROFILE` `reshaded`):
        // the damage this render added, newest first in the snapshot,
        // merged by Smithay; a plane scanned out straight drew nothing.
        let reshaded: u64 = match &r.primary_element {
            PrimaryPlaneElement::Swapchain(e) if !r.is_empty => e.damage.raw().next().map_or(0, |d| d.map(|r| r.size.w.max(0) as u64 * r.size.h.max(0) as u64).sum()),
            _ => 0,
        };
        if !r.is_empty {
            let (covered, unfilled) = state.note_covered(&output, &r.states);
            if let Some(stats) = state.frame.profile_mut() {
                stats.pace_mut().heard(crate::frame::profile::Heard { covered, unfilled, ..Default::default() });
            }
        }
        // Windows learn the formats the planes take ([`super::scanout`]).
        if let (false, Some(scanout)) = (r.is_empty, head.scanout.as_mut()) {
            scanout.frame(&state.wm, &output, &composed, smithay::utils::Scale::from(head.scale), &r.states, !flags.contains(FrameFlags::ALLOW_OVERLAY_PLANE_SCANOUT));
        }
        let feedback = (!r.is_empty).then(|| state.presentation_feedback(&output, &r.states));
        Ok((finish::Shown { empty: r.is_empty, feedback, gpu, cursor_plane, reshaded }, job))
    });
    // Why the pointer was drawn into the picture (`NOVA_PROFILE`).
    let cursor_off = match (&result, frame.cursor().first(), state.frame.profile()) {
        (Ok((shown, _)), Some(pointer), Some(_)) if !shown.cursor_plane => Some(render::cursor_plane::off(renderer, pointer, head.scale, plane_size)),
        _ => None,
    };
    let (result, job) = match result {
        Ok((shown, job)) => (Ok(shown), job),
        Err(Failure::Render(err)) => (Err(Failure::Render(finish::RenderError(format!("{err:?}")))), None),
        Err(Failure::Unready(why)) => (Err(Failure::Unready(why)), None),
    };
    let drawn = finish::Drawn {
        result, frame, windows, held, clear, output, cursor_off, plan, at_once,
        locked, drawn_at, pointer, new_look, content, build, watch, now, primary,
    };
    match job {
        // Its GPU work and copy go to the monitor's worker ([`finish::park`]).
        Some(job) => {
            jobs.push(finish::park(head, state, drawn, job));
            None
        }
        None => finish::finish(renderer, head, state, drawn, fences),
    }
}

/// The work of a frame that builds the scene anew: windows in motion
/// (coming, going, gliding, lit by focus, or on desktops that slide) or
/// the rest of the shell, each a label of its own ([`Work::of_scene`]).
fn scene_work(state: &NovaState) -> Work {
    Work::of_scene(state.window_motion.moving(), state.frame.moves(crate::frame::clock::Motion::Desk))
}

/// Why a frame was drawn from `plan` (`NOVA_PROFILE`).
fn planned(head: &mut Head, plan: pace::Plan, at_once: bool) -> Planned {
    let interval = head.frame.interval;
    let budget = head.pace.budget();
    match () {
        _ if head.frame.last_vblank.is_none() || budget.is_none() => Planned::Unmeasured,
        _ if at_once => Planned::Pointer,
        _ if pace::capped(budget, interval) => Planned::Capped,
        _ if plan.late => Planned::Late,
        _ => Planned::Variable,
    }
}
