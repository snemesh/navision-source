// SPDX-License-Identifier: FSL-1.1-ALv2
// Copyright (c) 2026 Sergey Nemesh <snemesh@gmail.com>
//! The frame clock tracks pending changes, output pacing, and animations.
//! Its timer wakes the loop for time-based work. Nothing polls: the loop sleeps
//! until a client, an input device, a worker or that timer wakes it.
//!
//! Everything that changes the screen just says so here
//! ([`FrameClock::redraw`] with its [`Redraw`] cause, [`FrameClock::move_cursor`],
//! [`FrameClock::wallpaper_changed`], [`FrameClock::animate`]); a backend
//! using [`OutputFrame`] distributes the changes to each output's state,
//! which tracks queued frames and its own vblank pace.

pub mod blind;
pub mod client_time;
pub mod failed;
pub mod heed;
pub mod margin;
pub mod pace;
pub mod predict;
mod redraw;
pub mod shown;
mod taken;

pub use redraw::Redraw;
pub use taken::Taken;

use crate::{frame::profile::FrameStats, state::NovaState};
use shown::OutputPace;
use nova_core::{OutputId, WindowId};
use smithay::reexports::calloop::{
    timer::{TimeoutAction, Timer},
    LoopHandle, RegistrationToken,
};
use std::time::{Duration, Instant};

/// Something on screen that moves by itself between input events.
#[derive(Debug, Clone, Copy, PartialEq, Eq)]
pub enum Motion {
    /// A glass button going in or springing back ([`crate::chrome::press`]).
    Press,
    /// Dock icons bouncing while their apps start.
    Launch,
    /// A toast sliding in over the dock ([`crate::chrome::toast`]).
    Toast,
    /// The indicator of a key coming in, its bar running, it fading ([`crate::chrome::hud`]).
    Hud,
    /// The Помощник's banner sliding in ([`crate::agent::service::notices`]).
    Notice,
    /// A new accent easing in on every surface ([`nova_theme::Recolor`]).
    Accent,
    /// A new wallpaper dissolving in over the one before ([`crate::chrome::wallpaper`]).
    Wallpaper,
    /// The dock sliding out of sight or back ([`crate::chrome::dock_bar`]).
    Dock,
    /// The top bar drawing in to its clock or back out.
    Bar,
    /// The night mode's warm layer fading in or out ([`crate::chrome::night`]).
    Night,
    /// The control centre growing out of its pill, its sheets and its ring ([`crate::chrome::control`]).
    Control,
    /// Windows flying into the dock and back out ([`crate::windows::minimize`]).
    Minimize,
    /// A dialog growing in, a scrim over its parent fading ([`crate::windows::dialogs`]).
    Dialog,
    /// A window growing in, a closed one fading out, focus lighting a
    /// frame up ([`crate::windows::motion`]).
    Window,
    /// A new theme opening in a circle over the old one ([`crate::chrome::reveal`]).
    Theme,
    /// A segment's plate sliding to a new choice ([`crate::chrome::segments`]).
    Segment,
    /// The command bar growing out of the centre pill, its rows sliding and
    /// fading, its selection moving ([`crate::chrome::command_bar`]).
    CommandBar,
    /// The light round the Помощник's window while an agent works ([`crate::chrome::spark`]).
    Spark,
    /// Desktops sliding sideways, or held by the fingers ([`crate::windows::desk_slide`]).
    Desk,
    /// A menu or popover growing in, or one that closed fading out ([`crate::chrome::menus`]).
    Menu,
    /// A new tab's drop flying to it and its screen opening ([`crate::windows::tabs::drop`]).
    TabDrop,
}

impl Motion {
    /// An indicator of an agent's work (the light round the Помощник's
    /// window): drawn while it moves, but no change for agents waiting for
    /// the screen to settle, as the agents' ring is not (#769): the agent
    /// that waits is what keeps it moving (#831).
    pub fn indicates_work(self) -> bool {
        self == Motion::Spark
    }
}

/// Where a motion shows: the outputs whose scene it changes.
#[derive(Debug, Clone, PartialEq)]
pub enum Where {
    Everywhere,
    /// On these outputs only (none: nowhere now).
    On(Vec<OutputId>),
}

pub struct FrameClock {
    started: Instant,
    /// Something on screen changed, and the first cause of it since the
    /// last frame: the next frame builds the scene again.
    redraw: Option<Redraw>,
    /// Outputs whose scene changed (a motion shown only there moved):
    /// they build theirs again, the others keep their last frame.
    scene_on: Vec<OutputId>,
    /// One of those marks counts as the screen changing for «the screen
    /// settled»: not when the only ones are an indicator's steps
    /// ([`Self::indicator_changed_on`]).
    scene_counts: bool,
    /// Windows whose content changed and nothing else of them (a client
    /// committed a new buffer), with the outputs that draw them: those
    /// outputs make only that content anew in their last frame's scene,
    /// the others keep their last frame.
    content: Vec<(OutputId, WindowId)>,
    /// Only the cursor moved or changed its image: a backend that draws the
    /// cursor ([`crate::input::InputState::show_cursor`]) redraws it over the
    /// last frame's elements instead of building the whole scene again.
    cursor_moved: bool,
    /// The cursor may look otherwise ([`Self::move_cursor`]), not only stand
    /// elsewhere.
    cursor_look: bool,
    /// When the pointer last moved, and the time from the motion before.
    last_motion: Option<Instant>,
    motion_gap: Option<Duration>,
    /// `NOVA_PROFILE`: the kernel's stamps of the first and the last
    /// pointer motion that moved the cursor and are in no frame yet
    /// ([`Self::pointer_input`]).
    pointer_at: Option<Motions>,
    /// Outputs on which only the wallpaper changed (its stars twinkled, its
    /// waves drifted, see [`crate::chrome::ambient`]): a backend that keeps the last
    /// frame's elements draws only the wallpaper anew under them.
    wallpaper: Vec<OutputId>,
    /// Refresh period and last vblank used when the backend does not
    /// publish per-output pacing data.
    interval: Duration,
    last_vblank: Option<Instant>,
    /// The one timer for time-based work, and when it fires.
    wakeup: Option<(RegistrationToken, Instant)>,
    /// What moved in its last tick, and where ([`Self::animate_on`]): while
    /// anything does, the frames of the outputs it shows on build the scene
    /// again and the loop wakes at every vblank; once all of it settles,
    /// nothing does.
    moving: Vec<(Motion, Where)>,
    /// Frame statistics enabled by `NOVA_PROFILE` or `nova-ctl profile on`.
    profile: Option<FrameStats>,
    /// The look's level, by how frames land ([`crate::frame::quality`]).
    quality: crate::frame::quality::Regulator,
    /// The last line of them logged (`nova-ctl profile`).
    profile_last: Option<String>,
    /// When a frame last took a scene change (not the pointer, not the
    /// wallpaper): what «the screen settled» is measured by.
    scene_taken: Option<Instant>,
    /// When the last frame took a change of the compositor's own (its
    /// scene or a motion), clients' frames apart: [`Self::own_changed_at`].
    own_taken: Option<Instant>,
    /// What that frame took ([`Self::last_taken`]).
    taken: Taken,
    /// How each monitor draws late ([`pace`]), published by the backend;
    /// empty where frames are drawn at once and their vblank is not known
    /// ahead (headless, nested): animations then tick to the time of the
    /// wake, and the loop wakes at the next vblank for them.
    paces: Vec<OutputPace>,
    /// The time the last tick advanced animations to: the next is never earlier.
    ticked: Option<Instant>,
}

impl FrameClock {
    /// Compositor-local origin for animation phases and headless samples.
    pub fn started(&self) -> Instant { self.started }

    /// The first frame is due; 60 Hz until a backend knows its monitor.
    pub fn new() -> Self {
        Self {
            started: Instant::now(),
            redraw: Some(Redraw::Outputs),
            scene_on: Vec::new(),
            scene_counts: false,
            content: Vec::new(),
            cursor_moved: false,
            cursor_look: false,
            last_motion: None,
            motion_gap: None,
            pointer_at: None,
            wallpaper: Vec::new(),
            interval: Duration::from_nanos(1_000_000_000 / 60),
            last_vblank: None,
            wakeup: None,
            moving: Vec::new(),
            profile: FrameStats::from_env(),
            quality: Default::default(),
            profile_last: None,
            scene_taken: None,
            own_taken: None,
            taken: Taken::default(),
            paces: Vec::new(),
            ticked: None,
        }
    }

    /// `NOVA_PROFILE`: a pointer motion the kernel stamped `at` moved the
    /// cursor; the frame that draws it tells when it came on screen
    /// ([`OutputFrame::take_shown_pointer`]).
    pub fn pointer_input(&mut self, at: Instant) {
        self.pointer_at = Some(Motions::of(self.pointer_at, Motions { first: at, last: at }));
    }

    /// The time animations advance to in a tick at `now`: when the frame
    /// they go into will be on screen — the nearest next frame, held or
    /// planned, of the monitors where something moves ([`shown::tick_target`])
    /// — or `now` where that is not known. Never earlier than the last
    /// tick's, so nothing steps back.
    pub fn tick_time(&mut self, now: Instant) -> Instant {
        let shown = shown::tick_target(&self.paces, self.moving.iter().map(|(_, at)| at), now);
        let at = shown.unwrap_or(now).max(now).max(self.ticked.unwrap_or(now));
        self.ticked = Some(at);
        at
    }

    /// Whether `what` moves now (its last tick moved it, or it came to rest
    /// in it and its last frame is still due).
    pub fn moves(&self, what: Motion) -> bool {
        self.moving.iter().any(|(m, _)| *m == what)
    }

    /// `what`, shown on every output, moved in this tick (`true`), or is
    /// at rest ([`Self::animate_on`]).
    pub fn animate(&mut self, what: Motion, moving: bool) {
        self.animate_on(what, Where::Everywhere, moving);
    }

    /// `what`, shown `at`, moved in this tick (`true`), or is at rest:
    /// while it moves, a frame is due where it shows; the tick it comes to
    /// rest in gets one more, which shows it settled, there and where it
    /// moved before.
    pub fn animate_on(&mut self, what: Motion, at: Where, moving: bool) {
        let was = self.moving.iter().position(|(m, _)| *m == what).map(|i| self.moving.swap_remove(i).1);
        let indicator = what.indicates_work();
        if let Some(was) = &was {
            self.scene_changed(was, indicator);
        }
        if moving || was.is_some() {
            self.scene_changed(&at, indicator);
        }
        if moving {
            self.moving.push((what, at));
            if let Some(stats) = &mut self.profile {
                stats.moving(what);
            }
        }
    }

    /// The scene changed `at`; by an `indicator`'s step only, which is
    /// drawn but no change for «settled» on the outputs it names.
    fn scene_changed(&mut self, at: &Where, indicator: bool) {
        match at {
            Where::Everywhere => self.redraw(Redraw::Motion),
            Where::On(outputs) if indicator => outputs.iter().for_each(|&o| self.indicator_changed_on(o)),
            Where::On(outputs) => outputs.iter().for_each(|&o| self.scene_changed_on(o)),
        }
    }

    /// Something on screen changed for `why`: the next frame builds the
    /// whole scene again. The first cause since the last frame is kept for
    /// the profile ([`Self::redraw_cause`]).
    pub fn redraw(&mut self, why: Redraw) {
        self.redraw.get_or_insert(why);
    }

    /// The whole scene was asked for ([`Self::redraw`]) and no frame took it yet.
    pub fn redraw_asked(&self) -> bool {
        self.redraw.is_some()
    }

    /// The first cause of the whole scene waiting for a frame.
    pub fn redraw_cause(&self) -> Option<Redraw> {
        self.redraw
    }

    /// The pointer moved at `now` (a device's or the hands' motion, not an
    /// image change): how its frame is planned ([`pace::alone`]); the cursor
    /// moves where it is drawn, its look stays.
    pub fn pointer_motion(&mut self, now: Instant) {
        self.motion_gap = self.last_motion.map(|l| now.saturating_duration_since(l));
        self.last_motion = Some(now);
        self.cursor_moved = true;
    }

    /// The last pointer motion came alone for a monitor of `interval` whose
    /// last flip was at `flipped` ([`pace::alone`]).
    pub fn pointer_alone(&self, interval: Duration, flipped: Option<Instant>) -> bool {
        self.last_motion.is_some_and(|at| pace::alone(self.motion_gap, at, flipped, interval))
    }

    /// Only the cursor moved or changed its image: a backend that draws the
    /// cursor redraws it over the last frame's elements. Its look may have
    /// changed (a pointer that only moved is [`Self::pointer_motion`]).
    pub fn move_cursor(&mut self) {
        self.cursor_moved = true;
        self.cursor_look = true;
    }

    /// The cursor moved and no frame drew it yet.
    pub fn cursor_moved(&self) -> bool {
        self.cursor_moved
    }

    /// Frame statistics, when `NOVA_PROFILE` (or `nova-ctl profile`) asked for them.
    pub fn profile(&self) -> Option<&FrameStats> {
        self.profile.as_ref()
    }

    pub fn profile_mut(&mut self) -> Option<&mut FrameStats> {
        self.profile.as_mut()
    }

    /// The look's level the frames chose ([`crate::frame::quality`]).
    pub fn quality(&self) -> &crate::frame::quality::Regulator {
        &self.quality
    }

    pub fn quality_mut(&mut self) -> &mut crate::frame::quality::Regulator {
        &mut self.quality
    }

    /// `nova-ctl profile on|off`: start counting, or stop and hand back what was counted.
    pub fn set_profile(&mut self, stats: Option<FrameStats>) -> Option<FrameStats> {
        std::mem::replace(&mut self.profile, stats)
    }

    /// The last line of the statistics logged.
    pub fn profile_last(&self) -> Option<&str> {
        self.profile_last.as_deref()
    }

    pub fn set_profile_last(&mut self, line: String) {
        self.profile_last = Some(line);
    }

    /// The (primary) monitor refreshes every `interval`.
    pub fn set_interval(&mut self, interval: Duration) {
        self.interval = interval;
    }

    /// The (primary) monitor's last vblank: `None` when its mode changed and none is known yet.
    pub fn set_last_vblank(&mut self, at: Option<Instant>) {
        self.last_vblank = at;
    }

    /// How each monitor draws late, published by the backend after each pass.
    pub fn set_paces(&mut self, paces: impl IntoIterator<Item = OutputPace>) {
        self.paces.clear();
        self.paces.extend(paces);
    }

    /// The scene of `output` changed, and no other's.
    pub fn scene_changed_on(&mut self, output: OutputId) {
        self.indicator_changed_on(output);
        self.scene_counts = true;
    }

    /// An indicator of work under way on `output` stepped (the agents'
    /// ring in the top bar): its scene is built again, but the screen is
    /// not «changing» for agents waiting for it to settle: the agent that
    /// waits is what turns the ring (#769).
    pub fn indicator_changed_on(&mut self, output: OutputId) {
        if !self.scene_on.contains(&output) {
            self.scene_on.push(output);
        }
    }

    /// The whole scene of some output is marked changed: its next frame
    /// builds it.
    pub fn scene_marked(&self) -> bool {
        self.redraw.is_some() || !self.scene_on.is_empty()
    }

    /// Something moves: the next frame is due at the next vblank.
    pub fn animating(&self) -> bool {
        !self.moving.is_empty()
    }

    /// Whether the loop needs a wake of its own at the next vblank while
    /// something moves. Not where the backend paces its monitors
    /// ([`Self::paces`]): what moves marks their scene, their frame is
    /// planned and its late draw wakes the loop on the frame clock's
    /// timer, then its vblank event; a wake of its own at the expected
    /// vblank would only come between those, and one a little before the
    /// vblank event would tick to the vblank after.
    pub fn wakes_for_motion(&self) -> bool {
        self.animating() && self.paces.is_empty()
    }

    /// The first expected vblank after `now` of any monitor, each in its
    /// own phase ([`shown::next_vblank`]); the primary's where the backend
    /// publishes no paces (headless, nested).
    pub fn next_vblank(&self, now: Instant) -> Instant {
        self.next_vblank_where(|_| true, now)
    }

    /// The first expected vblank after `now` among outputs matching `pick`.
    /// If none match, consider all outputs, then fall back to the primary timing.
    pub fn next_vblank_where(&self, pick: impl Fn(OutputId) -> bool, now: Instant) -> Instant {
        shown::next_vblank(&self.paces, |p| pick(p.id), now)
            .or_else(|| shown::next_vblank(&self.paces, |_| true, now))
            .unwrap_or_else(|| next_frame(self.last_vblank, self.interval, now))
    }

    /// The refresh period of the first monitor `pick` takes, else the primary's.
    pub fn interval_where(&self, pick: impl Fn(OutputId) -> bool) -> Duration {
        self.paces.iter().find(|p| pick(p.id)).map_or(self.interval, |p| p.interval)
    }

    /// Only the content of `window`, drawn on `output`, changed.
    pub fn content_changed_on(&mut self, output: OutputId, window: WindowId) {
        if !self.content.contains(&(output, window)) {
            self.content.push((output, window));
        }
    }

    /// Only the wallpaper of `output` changed.
    pub fn wallpaper_changed(&mut self, output: OutputId) {
        if !self.wallpaper.contains(&output) {
            self.wallpaper.push(output);
        }
    }

    /// When the screen last changed: now, if a change waits for its frame
    /// or a motion still moves. A motion is a change until it comes to rest,
    /// however long a frame of it takes: on a loaded runner one frame can
    /// take longer than a settle's quiet time, and a motion that moves by
    /// frames drawn (`NOVA_MOTION_FRAMES`) takes longer still (#1166).
    /// The pointer, the wallpaper's drift and an indicator's steps are not changes.
    pub fn scene_changed_at(&self, now: Instant) -> Option<Instant> {
        if self.settle_counts() || self.any_moves() {
            Some(now)
        } else {
            self.scene_taken
        }
    }

    /// [`Self::scene_changed_at`] of the compositor's own changes only: its
    /// scene and its motions, not clients' frames (`nova-ctl settle --own`).
    pub fn own_changed_at(&self, now: Instant) -> Option<Instant> {
        if self.redraw.is_some() || self.scene_counts || self.any_moves() {
            Some(now)
        } else {
            self.own_taken
        }
    }

    /// A motion that is no indicator of an agent's work still moves.
    fn any_moves(&self) -> bool {
        self.moving.iter().any(|&(m, _)| !m.indicates_work())
    }

    /// What the last frame that took a scene change took: what kept the
    /// screen from settling, for a client whose wait ran out.
    pub fn last_taken(&self) -> &Taken {
        &self.taken
    }

    /// Keep one timer armed for `at`; an earlier deadline replaces a later
    /// one. The timer only wakes the loop: the work itself runs in
    /// [`NovaState::after_dispatch`].
    pub fn arm_wakeup(&mut self, loop_handle: &LoopHandle<'static, NovaState>, at: Instant) {
        if let Some((token, armed)) = self.wakeup {
            if armed <= at {
                return;
            }
            loop_handle.remove(token);
            self.wakeup = None;
        }
        let inserted = loop_handle.insert_source(Timer::from_deadline(at), |_, _, state| {
            // The source is dropped on return: its token must not be removed later.
            state.frame.wakeup = None;
            if let Some(stats) = state.frame.profile_mut() {
                stats.timer();
            }
            TimeoutAction::Drop
        });
        match inserted {
            Ok(token) => self.wakeup = Some((token, at)),
            Err(err) => tracing::warn!(error = %err.error, "cannot arm the wake-up timer"),
        }
    }
}

/// One output's own pace: what it must draw, whether a frame of it waits
/// for its vblank, and its monitor's refresh.
#[derive(Debug, Clone)]
pub struct OutputFrame {
    /// Its scene must be built again.
    pub dirty: bool,
    /// Windows whose content alone changed: unless the scene is built
    /// again anyway, only their elements are made anew in the last one.
    pub content: Vec<WindowId>,
    /// Only the pointer moved over it (or off it): the cursor is drawn
    /// again over its last frame's elements.
    pub cursor: bool,
    /// Only its wallpaper changed: the wallpaper is drawn anew under its
    /// last frame's other elements.
    pub wallpaper: bool,
    /// The pointer was drawn in its last frame.
    pub cursor_shown: bool,
    /// Of `cursor`: it may look otherwise, not only stand elsewhere.
    pub cursor_look: bool,
    /// A frame is queued and waits for its vblank — or a render failed and
    /// the frame is tried again at the vblank it would have had.
    pub pending: bool,
    /// Its last frame flipped nothing: the vblank it would have had, when
    /// its clients hear their callbacks ([`Self::wait_unflipped`]).
    pub unflipped: Option<Instant>,
    pub interval: Duration,
    pub last_vblank: Option<Instant>,
    /// `NOVA_PROFILE`: the stamps of the pointer motions waiting to be
    /// drawn here, and of those the last drawn frame carries.
    pointer_at: Option<Motions>,
    drawn_pointer: Option<Motions>,
    /// Frames that failed in a row ([`failed`]).
    failing: failed::Failing,
}

impl OutputFrame {
    /// A new output draws its first frame at once; `interval` is its
    /// refresh period.
    pub fn new(interval: Duration) -> Self {
        Self {
            dirty: true,
            content: Vec::new(),
            cursor: false,
            wallpaper: false,
            cursor_shown: false,
            cursor_look: false,
            pending: false,
            unflipped: None,
            interval,
            last_vblank: None,
            pointer_at: None,
            drawn_pointer: None,
            failing: Default::default(),
        }
    }

    /// Its frame had no damage, so no vblank event will come: its clients
    /// hear their callbacks at the time the vblank would have come, and the
    /// backend wakes it then (`Some`: arm that wake; `None`: armed already).
    /// So a client that redraws on every callback while nothing of it shows
    /// (a video under a maximized window) keeps the monitor's pace instead
    /// of spinning the compositor.
    ///
    /// The monitor itself waits for nothing: nothing is queued, and a change
    /// that comes meanwhile is drawn for the same vblank. Before, it waited
    /// as for a flip, and a client's answer to an input that came right
    /// after an empty frame (the agent's gesture ending marks the cursor;
    /// on the cursor plane that is no damage) waited for the fictive vblank
    /// and then the late draw after it — a click shown two to three periods
    /// later (live, 2026-10-27).
    pub fn wait_unflipped(&mut self, now: Instant) -> Option<Instant> {
        if self.unflipped.is_some() {
            return None;
        }
        let at = next_frame(self.last_vblank, self.interval, now);
        self.unflipped = Some(at);
        Some(at)
    }

    /// A frame was shown where vblanks are virtual (headless): nothing
    /// more is drawn on it until the next one, which comes at the time
    /// returned, in phase with the last.
    pub fn shown_virtually(&mut self, now: Instant) -> Instant {
        self.flip_queued();
        next_frame(self.last_vblank, self.interval, now)
    }

    /// A frame was queued: its vblank will come, and its clients hear then.
    pub fn flip_queued(&mut self) {
        self.pending = true;
        self.unflipped = None;
    }

    /// The vblank a frame that flipped nothing would have had came: whether
    /// one was waiting for it (its clients hear now). A failed frame may be
    /// drawn again; a queued flip since then is waited for still.
    pub fn unflipped_vblank(&mut self) -> bool {
        if self.unflipped.take().is_none() {
            return false;
        }
        self.pending = false;
        true
    }

    /// Take on what changed since the last look for output `id`: a new
    /// scene concerns every output; a window's content, the outputs named
    /// with it; a moving pointer only those it is over or was drawn on; a
    /// wallpaper only those named.
    pub fn take(&mut self, changes: &Changes, id: OutputId, pointer_here: bool) {
        self.dirty |= changes.scene || changes.scene_on.contains(&id);
        for &(_, w) in changes.content.iter().filter(|(o, _)| *o == id) {
            if !self.content.contains(&w) {
                self.content.push(w);
            }
        }
        let cursor = changes.cursor && (pointer_here || self.cursor_shown);
        self.cursor |= cursor;
        self.cursor_look |= cursor && changes.cursor_look;
        if let (true, Some(at)) = (cursor, changes.pointer_at) {
            self.pointer_at = Some(Motions::of(self.pointer_at, at));
        }
        self.wallpaper |= changes.wallpaper.contains(&id);
    }

    /// Something waits to be drawn on it.
    pub fn due(&self) -> bool {
        self.dirty || !self.content.is_empty() || self.cursor || self.wallpaper
    }

    /// The cursor was moved outside a frame: the frame owes it nothing; the
    /// stamps of the motions it showed (`NOVA_PROFILE`).
    pub fn cursor_moved_aside(&mut self) -> Option<Motions> {
        self.cursor = false;
        self.cursor_look = false;
        self.pointer_at.take()
    }

    /// Its frame is drawn: nothing waits to be drawn on it. A frame that
    /// flipped nothing never has a vblank: the next drawn one replaces what
    /// it carried.
    pub fn drawn(&mut self) {
        self.drawn_pointer = self.pointer_at.take();
        self.cursor_look = false;
        self.dirty = false;
        self.content.clear();
        self.cursor = false;
        self.wallpaper = false;
    }
}

impl OutputFrame {
    /// The stamps of the pointer motions the frame on screen now drew
    /// (`NOVA_PROFILE`), taken once: the backend calls it on the vblank.
    pub fn take_shown_pointer(&mut self) -> Option<Motions> {
        self.drawn_pointer.take()
    }
}

/// The kernel's stamps of the first and the last of pointer motions
/// (`NOVA_PROFILE`): the first tells how long a motion waited at most,
/// the last how fresh the cursor on screen is.
#[derive(Debug, Clone, Copy, PartialEq, Eq)]
pub struct Motions {
    pub first: Instant,
    pub last: Instant,
}

impl Motions {
    fn of(old: Option<Motions>, new: Motions) -> Motions {
        old.map_or(new, |o| Motions { first: o.first.min(new.first), last: o.last.max(new.last) })
    }
}

/// What changed since the last look ([`FrameClock::take_changes`]).
#[derive(Debug, Default)]
pub struct Changes {
    pub scene: bool,
    /// Outputs whose scene changed, when not all.
    pub scene_on: Vec<OutputId>,
    /// Windows whose content alone changed, with the outputs drawing them.
    pub content: Vec<(OutputId, WindowId)>,
    pub cursor: bool,
    /// Of `cursor`: it may look otherwise, not only stand elsewhere.
    pub cursor_look: bool,
    /// `NOVA_PROFILE`: the stamps of the pointer motions of `cursor`.
    pub pointer_at: Option<Motions>,
    /// Outputs on which only the wallpaper changed.
    pub wallpaper: Vec<OutputId>,
}

impl FrameClock {
    /// A change waits for its frame that counts for «the screen settled».
    fn settle_counts(&self) -> bool {
        self.redraw.is_some() || self.scene_counts || !self.content.is_empty()
    }

    /// What changed since the last look, for the outputs to [`OutputFrame::take`].
    pub fn take_changes(&mut self) -> Changes {
        if self.redraw.is_some() || self.scene_counts {
            self.own_taken = Some(Instant::now());
        }
        if self.settle_counts() {
            self.scene_taken = Some(Instant::now());
            let moving = self.moving.iter().map(|&(m, _)| m).filter(|m| !m.indicates_work());
            self.taken.set(moving, self.redraw, !self.scene_on.is_empty(), self.content.iter().map(|&(_, w)| w));
        }
        if let (true, Some(stats)) = (self.scene_marked(), &mut self.profile) {
            stats.marks_taken();
        }
        self.scene_counts = false;
        Changes {
            scene: self.redraw.take().is_some(),
            scene_on: std::mem::take(&mut self.scene_on),
            content: std::mem::take(&mut self.content),
            cursor: std::mem::take(&mut self.cursor_moved),
            cursor_look: std::mem::take(&mut self.cursor_look),
            pointer_at: self.pointer_at.take(),
            wallpaper: std::mem::take(&mut self.wallpaper),
        }
    }
}

/// The first expected vblank after `now`, from the last one seen.
fn next_frame(last_vblank: Option<Instant>, interval: Duration, now: Instant) -> Instant {
    match last_vblank.filter(|&l| l <= now) {
        Some(last) => pace::next_vblank(last, interval, now),
        None => now + interval,
    }
}

#[cfg(test)]
mod tests {
    use super::{next_frame, Changes, OutputFrame};
    use nova_core::{OutputId, WindowId};
    use std::time::{Duration, Instant};

    fn changes(scene: bool, cursor: bool) -> Changes {
        Changes { scene, cursor, ..Default::default() }
    }

    #[test]
    fn a_moving_pointer_redraws_only_the_outputs_it_touches() {
        let mut left = OutputFrame::new(Duration::from_millis(16));
        let mut right = OutputFrame::new(Duration::from_millis(7));
        left.dirty = false;
        right.dirty = false;
        left.cursor_shown = true;
        let (l, r) = (OutputId(1), OutputId(2));
        // The pointer crosses from left to right: both draw it again.
        left.take(&changes(false, true), l, false);
        right.take(&changes(false, true), r, true);
        assert!(left.cursor && right.cursor && !left.dirty && !right.dirty);
        // It moves on the right only.
        left = OutputFrame { cursor: false, cursor_shown: false, ..left };
        right.cursor = false;
        left.take(&changes(false, true), l, false);
        right.take(&changes(false, true), r, true);
        assert!(!left.cursor && right.cursor);
        // A changed scene concerns every output.
        left.take(&changes(true, false), l, false);
        right.take(&changes(true, false), r, true);
        assert!(left.dirty && right.dirty);
    }

    #[test]
    fn a_window_drawn_on_one_output_redraws_only_its_content_there() {
        let (l, r) = (OutputId(1), OutputId(2));
        let w = nova_core::WindowId(7);
        let mut clock = super::FrameClock::new();
        clock.redraw = None;
        clock.content_changed_on(r, w);
        clock.content_changed_on(r, w);
        let taken = clock.take_changes();
        assert_eq!(taken.content, [(r, w)], "named once");
        assert!(clock.take_changes().content.is_empty(), "taken");
        let (mut left, mut right) = (OutputFrame::new(Duration::from_millis(16)), OutputFrame::new(Duration::from_millis(16)));
        left.drawn();
        right.drawn();
        left.take(&taken, l, false);
        right.take(&taken, r, false);
        assert!(left.content.is_empty() && !left.dirty, "the other monitor keeps its frame and its fast paths");
        assert_eq!(right.content, [w]);
        assert!(!right.dirty, "the scene is not built again for it");
        right.take(&taken, r, false);
        assert_eq!(right.content, [w], "a window waits once, however often it committed");
        right.drawn();
        assert!(right.content.is_empty());
    }

    #[test]
    fn a_wallpaper_change_redraws_only_the_outputs_named() {
        let (l, r) = (OutputId(1), OutputId(2));
        let mut clock = super::FrameClock::new();
        clock.redraw = None;
        clock.wallpaper_changed(r);
        clock.wallpaper_changed(r);
        let taken = clock.take_changes();
        assert_eq!(taken.wallpaper, [r], "named once");
        assert!(clock.take_changes().wallpaper.is_empty(), "taken");
        let (mut left, mut right) = (OutputFrame::new(Duration::from_millis(16)), OutputFrame::new(Duration::from_millis(16)));
        left.drawn();
        right.drawn();
        left.take(&taken, l, true);
        right.take(&taken, r, true);
        assert!(!left.wallpaper && right.wallpaper && !right.dirty);
        right.drawn();
        assert!(!right.wallpaper);
    }

    #[test]
    fn an_indicator_step_is_drawn_but_the_screen_still_settles() {
        // The agents' ring turns while the agent that waits for the screen
        // to settle works: its steps build the bar again, but are no change
        // for «settled» (#769). A real change on the same output still is.
        let bar = OutputId(1);
        let mut clock = super::FrameClock::new();
        clock.redraw = None;
        let t0 = Instant::now();
        assert_eq!(clock.scene_changed_at(t0), None);
        clock.indicator_changed_on(bar);
        assert_eq!(clock.scene_changed_at(t0), None, "a step of the ring is not a change");
        assert_eq!(clock.take_changes().scene_on, [bar], "but the bar is drawn again");
        assert_eq!(clock.scene_changed_at(t0), None, "nor once its frame took it");
        clock.indicator_changed_on(bar);
        clock.scene_changed_on(bar);
        assert_eq!(clock.scene_changed_at(t0), Some(t0), "a real change with it counts");
        clock.take_changes();
        let taken = clock.scene_changed_at(t0 + Duration::from_secs(1));
        assert!(taken.is_some_and(|t| t != t0 + Duration::from_secs(1)), "from the frame that took it");
        clock.indicator_changed_on(bar);
        clock.take_changes();
        assert_eq!(clock.scene_changed_at(t0 + Duration::from_secs(1)), taken, "a later ring step leaves it");
    }

    #[test]
    fn the_light_round_the_assistant_is_drawn_but_the_screen_still_settles() {
        // While an agent works, the light round the Помощник's window moves
        // every frame: the agent waiting for the screen to settle keeps it
        // moving, so it is no change for «settled» (#831). Its frames still come.
        use super::{Motion, Where};
        let window = OutputId(2);
        let mut clock = super::FrameClock::new();
        clock.redraw = None;
        let t0 = Instant::now();
        for _ in 0..3 {
            clock.animate_on(Motion::Spark, Where::On(vec![window]), true);
            assert!(clock.animating(), "frames come while it moves");
            assert_eq!(clock.scene_changed_at(t0), None, "a step of the light is not a change");
            assert_eq!(clock.take_changes().scene_on, [window], "but the window's output is drawn again");
        }
        clock.animate_on(Motion::Spark, Where::On(vec![window]), false);
        assert_eq!(clock.scene_changed_at(t0), None, "nor its coming to rest");
        clock.take_changes();
        clock.animate_on(Motion::Spark, Where::On(vec![window]), true);
        clock.animate_on(Motion::Toast, Where::On(vec![window]), true);
        assert_eq!(clock.scene_changed_at(t0), Some(t0), "a real motion with it counts");
        clock.take_changes();
        let why = clock.last_taken().describe(|_| String::new());
        assert!(why.contains("Toast") && !why.contains("Spark"), "and is what is named: {why}");
    }

    #[test]
    fn a_motion_keeps_the_screen_changing_until_it_rests() {
        // Its frame taken, a moving sheet is still a change: the next frame
        // may come later than a settle's quiet time on a slow runner (#1166).
        use super::{FrameClock, Motion};
        let mut clock = FrameClock::new();
        clock.redraw = None;
        let t0 = Instant::now();
        let later = t0 + Duration::from_secs(2);
        clock.animate(Motion::Control, true);
        clock.take_changes();
        assert_eq!(clock.scene_changed_at(later), Some(later), "between two frames of it");
        clock.animate(Motion::Control, false);
        clock.take_changes();
        assert_ne!(clock.scene_changed_at(later), Some(later), "at rest the quiet counts from its last frame");
    }

    #[test]
    fn a_clients_frames_are_no_change_of_its_own() {
        // A probe window draws all the time: `settle --own` still sees the
        // compositor's motion come to rest (#1166).
        use super::{FrameClock, Motion};
        let mut clock = FrameClock::new();
        clock.redraw = None;
        let probe = nova_core::WindowId(7);
        let t0 = Instant::now();
        let later = t0 + Duration::from_secs(2);
        clock.animate(Motion::Control, true);
        assert_eq!(clock.own_changed_at(later), Some(later), "while the sheet moves");
        clock.animate(Motion::Control, false);
        clock.take_changes();
        let rested = clock.own_changed_at(later);
        assert!(rested.is_some_and(|t| t < later), "from the frame that took its last step");
        clock.content_changed_on(OutputId(1), probe);
        assert_eq!(clock.scene_changed_at(later), Some(later), "the probe keeps the screen changing");
        assert_eq!(clock.own_changed_at(later), rested, "but not the compositor's own");
        clock.take_changes();
        assert_eq!(clock.own_changed_at(later), rested, "nor once its frame took it");
    }

    #[test]
    fn frames_are_due_only_while_something_moves() {
        use super::{FrameClock, Motion};
        let mut clock = FrameClock::new();
        clock.take_changes();
        clock.animate(Motion::Press, false);
        assert!(!clock.animating() && !clock.take_changes().scene, "at rest it costs nothing");
        clock.animate(Motion::Press, true);
        clock.animate(Motion::Toast, true);
        assert!(clock.animating() && clock.take_changes().scene);
        clock.animate(Motion::Press, false);
        assert!(clock.animating(), "the toast still slides");
        assert!(clock.take_changes().scene, "a last frame shows the button at rest");
        clock.animate(Motion::Toast, false);
        clock.take_changes();
        assert!(!clock.animating());
        clock.animate(Motion::Press, false);
        clock.animate(Motion::Toast, false);
        assert!(!clock.take_changes().scene, "and then nothing more");
    }

    #[test]
    fn a_motion_shown_on_one_output_redraws_only_that_one() {
        use super::{FrameClock, Motion, Where};
        let (l, r) = (OutputId(1), OutputId(2));
        let mut clock = FrameClock::new();
        clock.take_changes();
        clock.animate_on(Motion::Toast, Where::On(vec![r]), true);
        let taken = clock.take_changes();
        assert!(!taken.scene && taken.scene_on == [r], "{taken:?}");
        let (mut left, mut right) = (OutputFrame::new(Duration::from_millis(16)), OutputFrame::new(Duration::from_millis(16)));
        left.drawn();
        right.drawn();
        left.take(&taken, l, false);
        right.take(&taken, r, false);
        assert!(!left.dirty && right.dirty);
        // It moves over to the left one and comes to rest there: one more
        // frame on both, the one it left showing it gone.
        clock.animate_on(Motion::Toast, Where::On(vec![l]), false);
        let mut last = clock.take_changes().scene_on;
        last.sort_by_key(|o| o.0);
        assert_eq!(last, [l, r]);
        clock.animate_on(Motion::Toast, Where::On(vec![l]), false);
        assert!(clock.take_changes().scene_on.is_empty(), "and then nothing more");
        assert!(!clock.animating());
    }

    #[test]
    fn a_frame_that_flips_nothing_waits_for_the_next_vblank() {
        let hz60 = Duration::from_nanos(16_666_667);
        let t0 = Instant::now();
        let mut frame = OutputFrame { last_vblank: Some(t0), ..OutputFrame::new(hz60) };
        let at = frame.wait_unflipped(t0 + Duration::from_millis(5));
        assert_eq!(at, Some(t0 + hz60), "its clients hear at the vblank it would have had");
        assert!(!frame.pending, "a change meanwhile is drawn for that vblank");
        // A client answers right after it (a click's reply): due at once.
        frame.drawn();
        frame.take(&Changes { content: vec![(OutputId(1), WindowId(7))], ..Default::default() }, OutputId(1), false);
        assert!(frame.due() && !frame.pending, "drawn now, not after the vblank that never comes");
        assert_eq!(frame.wait_unflipped(t0 + Duration::from_millis(6)), None, "one wake for it");
        assert!(frame.unflipped_vblank() && !frame.unflipped_vblank(), "heard once");
        // A flip queued meanwhile: its own vblank tells the clients.
        frame.wait_unflipped(t0 + Duration::from_millis(5));
        frame.flip_queued();
        assert!(!frame.unflipped_vblank() && frame.pending, "the queued flip is waited for");
    }

    #[test]
    fn a_failed_render_waits_for_the_vblank_it_would_have_had() {
        let hz60 = Duration::from_nanos(16_666_667);
        let t0 = Instant::now();
        let mut frame = OutputFrame { last_vblank: Some(t0), ..OutputFrame::new(hz60) };
        assert_eq!(frame.failed(Vec::new(), t0 + Duration::from_millis(5)).wake, Some(t0 + hz60));
        assert!(frame.pending, "nothing more is drawn on it until then");
        assert!(frame.unflipped_vblank() && !frame.pending, "then it is tried again");
    }

    #[test]
    fn a_wake_once_a_frame_comes_on_every_monitors_vblank() {
        // #1628: the primary's phase alone: a 144 Hz monitor beside it stepped at 60 Hz.
        use super::{shown::OutputPace, FrameClock};
        let (hz60, hz144) = (Duration::from_nanos(16_666_667), Duration::from_nanos(6_944_444));
        let t0 = Instant::now();
        let mut clock = FrameClock::new();
        clock.set_interval(hz60);
        clock.set_last_vblank(Some(t0));
        let fast = OutputPace { last_vblank: Some(t0 + Duration::from_millis(3)), ..OutputPace::new(OutputId(2), hz144) };
        let slow = OutputPace { last_vblank: Some(t0), ..OutputPace::new(OutputId(1), hz60) };
        clock.set_paces([slow, fast]);
        let now = t0 + Duration::from_millis(4);
        assert_eq!(clock.next_vblank(now), t0 + Duration::from_millis(3) + hz144);
        assert_eq!(clock.next_vblank_where(|id| id == OutputId(1), now), t0 + hz60);
        assert_eq!(clock.interval_where(|id| id == OutputId(2)), hz144);
        assert_eq!(clock.interval_where(|id| id == OutputId(9)), hz60, "off every monitor: the primary's");
        clock.set_paces([]);
        assert_eq!(clock.next_vblank(now), t0 + hz60, "no paces (headless): the primary's");
    }

    #[test]
    fn animation_wakes_at_the_next_vblank() {
        let hz60 = Duration::from_nanos(16_666_667);
        let t0 = Instant::now();
        // Right after a vblank, and just before the next one.
        assert_eq!(next_frame(Some(t0), hz60, t0 + Duration::from_millis(3)), t0 + hz60);
        assert_eq!(next_frame(Some(t0), hz60, t0 + Duration::from_millis(16)), t0 + hz60);
        // Exactly on one: the following one, never `now` itself (no busy loop).
        assert_eq!(next_frame(Some(t0), hz60, t0 + hz60), t0 + hz60 * 2);
        // Frames were skipped while idle: still in phase with the monitor.
        assert_eq!(next_frame(Some(t0), hz60, t0 + Duration::from_millis(1000)), t0 + hz60 * 60);
        // No vblank yet (headless, nested): one period from now.
        let now = t0 + Duration::from_millis(5);
        assert_eq!(next_frame(None, hz60, now), now + hz60);
    }

    #[test]
    fn animations_tick_to_the_time_their_frame_is_shown() {
        use super::{pace::Plan, shown::OutputPace, FrameClock, Motion};
        let hz120 = Duration::from_nanos(8_333_333);
        let ms = Duration::from_millis(1);
        let t0 = Instant::now();
        let mut clock = FrameClock::new();
        assert_eq!(clock.tick_time(t0), t0, "headless: the time of the wake");
        clock.animate(Motion::Press, true);
        assert!(clock.wakes_for_motion(), "headless wakes at the next vblank for what moves");
        let monitor = OutputPace { last_vblank: Some(t0), budget: Some(2 * ms), ..OutputPace::new(OutputId(1), hz120) };
        clock.paces = vec![monitor];
        assert!(!clock.wakes_for_motion(), "a paced monitor's late draw and vblank wake it");
        assert_eq!(clock.tick_time(t0 + ms), t0 + hz120, "the vblank its frame is planned for");
        let held = Plan { render_at: t0 + hz120 - 2 * ms, shown_at: Some(t0 + hz120), late: true };
        clock.paces = vec![OutputPace { held: Some(held), ..monitor }];
        assert_eq!(clock.tick_time(held.render_at + ms / 2), t0 + hz120, "a wake a little late keeps the held frame's vblank");
        // A frame is queued for the next vblank: the one after.
        clock.paces = vec![OutputPace { budget: None, queued: true, ..monitor }];
        assert_eq!(clock.tick_time(t0 + 7 * ms), t0 + hz120 * 2);
        // The monitor went away: never back in time.
        clock.paces.clear();
        assert_eq!(clock.tick_time(t0 + 8 * ms), t0 + hz120 * 2);
    }

    /// `NOVA_PROFILE`: a motion's stamp goes with the cursor change to the
    /// outputs that draw it, and the frame drawn there carries it to its
    /// vblank; a frame that flipped nothing hands it to the next drawn one
    /// no further.
    #[test]
    fn a_motion_stamp_rides_the_frame_that_draws_the_cursor() {
        let t0 = Instant::now();
        let ms = Duration::from_millis(1);
        let mut clock = super::FrameClock::new();
        let (a, b) = (OutputId(1), OutputId(2));
        let mut fa = OutputFrame::new(ms * 8);
        let mut fb = OutputFrame::new(ms * 8);
        fa.drawn();
        fb.drawn();
        clock.cursor_moved = true;
        clock.pointer_input(t0 + ms);
        clock.pointer_input(t0);
        let changes = clock.take_changes();
        fa.take(&changes, a, true);
        fb.take(&changes, b, false);
        fa.drawn();
        fb.drawn();
        assert_eq!(fa.take_shown_pointer(), Some(super::Motions { first: t0, last: t0 + ms }), "the first and the last motion");
        assert_eq!(fa.take_shown_pointer(), None, "taken once");
        assert_eq!(fb.take_shown_pointer(), None, "the pointer is not on b");
        // A cursor change of no motion (a new image) carries no stamp.
        clock.cursor_moved = true;
        fa.take(&clock.take_changes(), a, true);
        fa.drawn();
        assert_eq!(fa.take_shown_pointer(), None);
        // A frame drawn without its vblank coming: the next one replaces it.
        clock.cursor_moved = true;
        clock.pointer_input(t0 + 2 * ms);
        fa.take(&clock.take_changes(), a, true);
        fa.drawn();
        fa.dirty = true;
        fa.drawn();
        assert_eq!(fa.take_shown_pointer(), None);
    }
}
