// SPDX-License-Identifier: FSL-1.1-ALv2
// Copyright (c) 2026 Sergey Nemesh <snemesh@gmail.com>
//! The agent's hands: gestures from the control socket played on the real
//! pointer and keyboard, as a person would, on every backend.
//!
//! A [`nova_ipc::Request::Gesture`] is planned by `nova-motion` from where
//! the pointer is, checked (every key must exist in some layout) and then
//! played: the frame clock's one timer wakes the loop for the next step
//! only while a gesture runs, and each step goes the way a device's event
//! goes ([`apply`]). The reply waits until it is done, like a screenshot's.
//! One gesture at a time: another client's gesture meanwhile is refused.
//!
//! The human comes first: any real input while a gesture runs — a key, a
//! button, the wheel, the mouse moved beyond a jitter — stops it at once,
//! lets go of what the agent holds and answers «the user took over»; the
//! user's event then goes on as usual. The agent's events never count as
//! the user's: they do not reset the idle time (`InputState::last_input`),
//! so an agent working alone does not keep the screen awake. While the
//! screen is locked, the password dialog is open, or the polkit agent's
//! password window has the keyboard or the pointer, the agent has no hands
//! (checked before every step, so a gesture stops as it gets there).
//!
//! The pointer is drawn while the agent drives it, with a halo around it
//! ([`halo`]). [`nova_ipc::Request::WaitSettled`] waits for the screen to
//! stop changing ([`settle`]).

mod apply;
mod front;
pub mod halo;
mod keys;
mod redrawn;
mod run;
mod settle;

use crate::frame::clock::Redraw;
use crate::state::NovaState;
use nova_ipc::{Message, Request};
use run::Run;
use settle::Settle;
use smithay::{
    backend::input::{AbsolutePositionEvent, ButtonState, InputBackend, InputEvent, KeyState, KeyboardKeyEvent, PointerButtonEvent, PointerMotionEvent},
    utils::{Logical, Point},
};
use smithay::reexports::wayland_server::protocol::wl_surface::WlSurface;
use std::time::Instant;

/// Whether rectangles `a` and `b` share some area.
fn overlaps(a: nova_core::Rect, b: nova_core::Rect) -> bool {
    a.x < b.x + b.w && b.x < a.x + a.w && a.y < b.y + b.h && b.y < a.y + a.h
}

pub const USER_TOOK_OVER: &str = "the user took over";
/// The start of why typing stopped when the keyboard went to another window.
pub const STRAYED: &str = "the keyboard focus moved to another window";

#[derive(Default)]
pub struct AgentInput {
    /// The gesture being played.
    run: Option<Run>,
    /// Clients waiting for the screen to settle.
    settles: Vec<Settle>,
    fronts: Vec<front::Wait>,
    halo: halo::Told,
    /// The pointer was hidden before the agent took it (nested, headless):
    /// hidden again once the halo is gone.
    hide_cursor_after: bool,
    /// Where the last absolute motion (a tablet, the nested window) put
    /// the pointer, to tell the user's movement from the agent's.
    last_absolute: Option<Point<f64, Logical>>,
}

impl AgentInput {
    /// The halo round the pointer while the agent's hands move it.
    pub fn halo(&self) -> &halo::Halo {
        self.halo.halo()
    }

    /// The halo with its events, as a client that draws it is told it.
    pub fn halo_told(&self) -> &halo::Told {
        &self.halo
    }

    /// The agent's hands are in the middle of a gesture.
    pub fn gesturing(&self) -> bool {
        self.run.is_some()
    }
}

impl NovaState {
    /// Answer a request about the agent's hands: `Some` reply now, or
    /// `None` when it comes later through [`NovaState::ipc_reply`].
    pub(crate) fn agent_request(&mut self, client: u64, req: Request) -> Option<Message> {
        let refused = |message: String| Some(Message::Error { message });
        match req {
            Request::PointerPosition => {
                let p = self.input.pointer_pos();
                let output = self.wm.desktop().output_at(p.x, p.y).and_then(|o| self.wm.desktop().output(o)).map(|o| o.name.clone()).unwrap_or_default();
                Some(Message::PointerPosition { x: p.x, y: p.y, output })
            }
            Request::WaitWindowReady { id, timeout_ms } => self.wait_for_front(client, nova_core::WindowId(id), timeout_ms),
            Request::WaitSettled { quiet_ms, timeout_ms, own, window, area, min_px } => {
                let window = window.map(nova_core::WindowId);
                if let Some(id) = window.filter(|&id| self.wm.desktop().window(id).is_none()) {
                    return refused(format!("there is no window {}: see windows", id.0));
                }
                let area = area.map(|a| nova_core::Rect::new(a.x, a.y, a.w, a.h));
                if area.is_some_and(|a| a.w <= 0.0 || a.h <= 0.0) {
                    return refused("the area is empty: give it a width and a height".into());
                }
                let min_px = min_px.unwrap_or(0) as f32;
                self.agent.settles.push(Settle { own, window, area, min_px, ..Settle::new(client, Instant::now(), quiet_ms, timeout_ms) });
                None
            }
            Request::Gesture { gesture, pace, profile, seed } => {
                if self.agent.run.is_some() {
                    return refused("another gesture is running: wait for it to finish".into());
                }
                if let Some(why) = self.agent_barred() {
                    return refused(why.into());
                }
                let profile = match profile.as_deref() {
                    None => pace.profile(),
                    Some(name) => match nova_motion::Profile::named(name) {
                        Some(p) => p,
                        None => return refused(format!("unknown profile «{name}»: normal, fast, careful, elderly or instant")),
                    },
                };
                let seed = seed.unwrap_or_else(|| self.start.elapsed().as_nanos() as u64);
                let p = self.input.pointer_pos();
                let steps = nova_motion::plan(&gesture, nova_motion::Point::new(p.x, p.y), &profile, seed);
                let mut run = match self.agent_checked(client, steps) {
                    Ok(run) => run,
                    Err(message) => return refused(message),
                };
                if matches!(gesture, nova_ipc::Gesture::Type { .. }) {
                    run.typing_into(self.wm.desktop().focused());
                }
                tracing::debug!(client, ?gesture, seed, "agent gesture");
                self.agent.run = Some(run);
                let mut redraw = self.agent.halo.start(Instant::now());
                if !self.input.show_cursor() {
                    self.input.set_show_cursor(true);
                    self.agent.hide_cursor_after = true;
                    redraw = true;
                }
                if redraw {
                    self.frame.move_cursor();
                }
                None
            }
            other => refused(format!("not a request about the agent's hands: {other:?}")),
        }
    }

    /// A run of `steps`, its keys checked against the keymap in effect.
    fn agent_checked(&mut self, client: u64, steps: Vec<nova_motion::Step>) -> Result<Run, String> {
        let Some(keyboard) = self.seat.get_keyboard() else { return Run::new(client, steps, Instant::now(), None) };
        let mut steps = Some(steps);
        keyboard.with_xkb_state(self, |ctx| {
            let steps = steps.take().unwrap_or_default();
            let xkb = ctx.xkb().lock().map_err(|_| "the keyboard state is poisoned".to_string())?;
            let layout = xkb.active_layout().0;
            // Safety: the keymap and state are only used within this call.
            let (keymap, state) = unsafe { (xkb.keymap(), xkb.state()) };
            let locked = state.serialize_mods(smithay::input::keyboard::xkb::STATE_MODS_LOCKED);
            Run::new(client, steps, Instant::now(), Some((keymap, layout, locked)))
        })
    }

    /// Why the agent may not act now, if it may not.
    fn agent_barred(&self) -> Option<&'static str> {
        if self.lock.hides_desktop() {
            Some("the screen is locked")
        } else if self.password_shown() {
            Some("the password dialog is open: the agent does not type into it")
        } else if self.polkit_has_input() {
            Some("the administrator password window has the keyboard or the pointer: the agent does not type or click into it")
        } else if self.agent_ask_has_input() {
            Some("the window asking the user about an agent's request has the keyboard or the pointer: only the user answers it")
        } else {
            None
        }
    }

    /// Play what is due, fade the halo, answer settled screens. Runs after
    /// every dispatch, before the frame; costs nothing while idle.
    ///
    /// `now` is the time the frame being made is shown, as for every
    /// ticker: the halo fades to it. The steps are input, not animation:
    /// each goes out when it is due by the clock, not up to a period early
    /// with the others of that frame — so the clients hear the hands at a
    /// person's pace, and what they answer is measured from that moment.
    pub fn agent_tick(&mut self, now: Instant) {
        let clock = Instant::now();
        while let Some(mut run) = self.agent.run.take() {
            if let Some(why) = self.agent_barred() {
                self.agent_end(run, Some(why.into()));
                break;
            }
            let due = run.next_at();
            let Some(action) = run.take_due(clock) else {
                if run.done() {
                    self.agent_end(run, None);
                } else {
                    self.agent.run = Some(run);
                }
                break;
            };
            if let Some(began) = run.strayed(&action, self.wm.desktop().focused()) {
                let why = self.agent_strayed_why(began, run.typed());
                self.agent_end(run, Some(why));
                break;
            }
            run.applied(&action);
            let motion = matches!(action, nova_motion::Action::Move(_));
            self.agent_apply(&mut run, action);
            // `NOVA_PROFILE`: the hands' event counts from when its step was
            // due, as a device's from the kernel's stamp
            // ([`crate::frame::profile::input`]): the checks measure with the hands.
            if let (Some(stats), Some(due)) = (self.frame.profile_mut(), due) {
                stats.input_mut().read(due, Instant::now());
                if motion && self.frame.cursor_moved() {
                    self.frame.pointer_input(due);
                }
            }
            // A step may have been the user's undoing (a lock, a dialog).
            self.agent.run = Some(run);
        }
        if self.agent.halo().fading(now) && self.input.show_cursor() && !self.client_draws_halo() {
            self.frame.move_cursor();
        }
        if self.agent.halo.faded(now) {
            if self.input.show_cursor() { self.frame.move_cursor(); }
            if std::mem::take(&mut self.agent.hide_cursor_after) {
                self.input.set_show_cursor(false);
                self.frame.redraw(Redraw::Pointer);
            }
        }
        self.agent_settle(now);
        self.agent_fronts();
    }

    fn wait_for_front(&mut self, client: u64, id: nova_core::WindowId, timeout_ms: u64) -> Option<Message> {
        if let Some(reply) = front::answer(id, self.focused_input_frame(id)) {
            return Some(reply);
        }
        let Some(wait) = front::Wait::new(client, id, timeout_ms, Instant::now()) else {
            return Some(Message::Error { message: "window readiness timeout is out of range".into() });
        };
        self.agent.fronts.push(wait);
        None
    }

    /// Called on layout and Wayland dispatch. A pending wait wakes the loop
    /// independently only at its deadline.
    pub(crate) fn agent_fronts(&mut self) {
        if self.agent.fronts.is_empty() {
            return;
        }
        let now = Instant::now();
        let mut i = 0;
        while let Some(wait) = self.agent.fronts.get(i) {
            if let Some(reply) = wait.poll(now, |id| self.focused_input_frame(id)) {
                let client = self.agent.fronts.swap_remove(i).client;
                self.ipc_reply(client, reply);
            } else {
                i += 1;
            }
        }
    }

    /// When the screen last changed, for the clients waiting for it to
    /// settle: its last scene change, or now while a window on screen has
    /// yet to draw for a configure (that window, [`crate::windows::wm::WindowManager::shown_awaiting_answer`]).
    fn settle_changed_at(&self, now: Instant) -> (Option<Instant>, Option<nova_core::WindowId>) {
        match self.wm.shown_awaiting_answer() {
            Some(id) => (Some(now), Some(id)),
            None => (self.frame.scene_changed_at(now), None),
        }
    }

    /// Why typing stopped: the keyboard left window `began` after `typed` characters.
    fn agent_strayed_why(&self, began: Option<nova_core::WindowId>, typed: usize) -> String {
        let d = self.wm.desktop();
        let name = |id: Option<nova_core::WindowId>| match id.and_then(|id| d.window(id).map(|w| (id, w))) {
            Some((id, w)) => format!("window {} «{}» ({})", id.0, w.title, self.wm.app_id(id)),
            None => "no window".to_string(),
        };
        format!(
            "{STRAYED}: it went from {} to {} after {typed} character(s); the rest was not typed",
            name(began),
            name(d.focused())
        )
    }

    /// Window `id` committed a frame of `surface` (its toplevel's when
    /// `root`): the waits it counts for hear it, by what it redrew.
    pub(crate) fn agent_window_drew(&mut self, id: nova_core::WindowId, surface: &WlSurface, root: bool) {
        let filtered = self.agent.settles.iter().any(Settle::filtered);
        if filtered || self.agent.settles.iter().any(|w| w.window == Some(id)) {
            let damage = if filtered { redrawn::redrawn(&self.wm, id, surface, root) } else { Vec::new() };
            let now = Instant::now();
            self.agent.settles.iter_mut().for_each(|w| w.drew(id, &damage, now));
        }
    }

    /// When what `w` waits for last changed: the screen, the compositor's
    /// own scene, or its window (now while it has yet to answer a configure).
    fn settle_changed_for(&self, w: &Settle, all: Option<Instant>, own: Option<Instant>, now: Instant) -> Option<Instant> {
        match w.window {
            Some(id) if self.wm.awaits_answer(id) => Some(now),
            Some(_) => w.window_drew,
            None if w.own => own,
            // A window in the area yet to answer a configure is changing;
            // else the latest of the compositor's own and a counted frame.
            None if w.filtered() => match self.wm.shown_awaiting_answer() {
                Some(id) if w.area.is_none_or(|a| self.wm.desktop().frame(id).is_some_and(|f| overlaps(f, a))) => Some(now),
                _ => own.max(w.window_drew),
            },
            None => all,
        }
    }

    /// Answer the clients whose screen settled or whose time ran out.
    fn agent_settle(&mut self, now: Instant) {
        if self.agent.settles.is_empty() {
            return;
        }
        let (all, awaited) = self.settle_changed_at(now);
        let own = self.frame.own_changed_at(now);
        let changed: Vec<Option<Instant>> = self.agent.settles.iter().map(|w| self.settle_changed_for(w, all, own, now)).collect();
        let mut changed = changed.into_iter();
        let mut answered = Vec::new();
        let (frame, wm) = (&self.frame, &self.wm);
        self.agent.settles.retain(|w| {
            let at = changed.next().flatten();
            match w.verdict(at, now) {
                Some(settled) => {
                    // Out of time: what kept changing, so the waiting check or
                    // agent can say it (`nova-ctl settle`: «unsettled 10000 (…)»).
                    // Only a change since the wait began: an older one did not keep it waiting.
                    let fresh = at.is_some_and(|c| c >= w.since);
                    let name = |id: nova_core::WindowId| match wm.app_id(id) {
                        "" => format!("window {}", id.0),
                        app => app.to_string(),
                    };
                    let changing = (!settled && fresh).then(|| match (w.window, awaited) {
                        (Some(id), _) if wm.awaits_answer(id) => format!("{} has not answered its configure", name(id)),
                        (Some(id), _) => format!("{} kept drawing", name(id)),
                        (None, Some(id)) => format!("{} has not answered its configure", name(id)),
                        (None, None) => frame.last_taken().describe(name),
                    });
                    let changing = changing.filter(|what| !what.is_empty());
                    if let Some(what) = &changing {
                        tracing::info!(client = w.client, waited_ms = w.waited_ms(now), %what, "the screen did not settle");
                    }
                    answered.push((w.client, Message::Settled { settled, waited_ms: w.waited_ms(now), changing }));
                    false
                }
                None => true,
            }
        });
        for (client, msg) in answered {
            self.ipc_reply(client, msg);
        }
    }

    /// Stop the gesture: let go of everything, then tell its client.
    fn agent_end(&mut self, mut run: Run, interrupted: Option<String>) {
        self.agent_release_all(&mut run);
        let now = Instant::now();
        // The halo holds as it is ([`halo::Halo::stop`]): nothing to draw here,
        // but a client that draws it learns of the end only with a frame.
        self.agent.halo.stop(now);
        self.halo_told_stop();
        match &interrupted {
            Some(why) => tracing::info!(client = run.client, %why, after_ms = run.elapsed(now).as_millis() as u64, "agent gesture stopped"),
            None => tracing::debug!(client = run.client, "agent gesture done"),
        }
        let p = self.input.pointer_pos();
        let msg = Message::Gesture { completed: interrupted.is_none(), interrupted, pointer: (p.x, p.y) };
        self.ipc_reply(run.client, msg);
    }

    /// The next moment the agent's hands have work: the next step, the
    /// halo's next change (`vblank` while it fades), a settle's deadline.
    pub fn agent_next(&self, now: Instant, vblank: Instant) -> Option<Instant> {
        let a = &self.agent;
        let (all, own) = if a.settles.is_empty() { (None, None) } else { (self.settle_changed_at(now).0, self.frame.own_changed_at(now)) };
        let halo = if a.halo().fading(now) && !self.client_draws_halo() { Some(vblank) } else { a.halo().next_change(now) };
        let settles = a.settles.iter().map(|w| w.due(self.settle_changed_for(w, all, own, now)));
        a.run.as_ref().and_then(Run::next_at).into_iter().chain(halo).chain(settles).chain(a.fronts.iter().map(|w| w.deadline)).min()
    }

    /// A real input event: while a gesture runs, a key or button pressed,
    /// a wheel turn, a touch, or a mouse moved beyond a jitter, is the user
    /// taking over. Releases are not: the Enter that sent the agent's
    /// command comes up just after its gesture started. Called before the event is handled, which then goes on as usual.
    pub fn agent_watch<I: InputBackend>(&mut self, event: &InputEvent<I>) {
        let absolute = match event {
            InputEvent::PointerMotionAbsolute { event } => {
                let screens: Vec<nova_core::Rect> = self.wm.desktop().outputs().iter().map(|o| o.screen()).collect();
                let b = nova_core::outputs::bounds(&screens);
                Some(event.position_transformed((b.w.round() as i32, b.h.round() as i32).into()))
            }
            _ => None,
        };
        let moved_from = match absolute {
            Some(pos) => self.agent.last_absolute.replace(pos).map(|last| (pos - last).x.hypot((pos - last).y)),
            None => None,
        };
        let Some(run) = self.agent.run.as_mut() else { return };
        let took_over = match event {
            InputEvent::DeviceAdded { .. } | InputEvent::DeviceRemoved { .. } => false,
            InputEvent::PointerMotion { event } => run.nudge(event.delta().x.hypot(event.delta().y)),
            InputEvent::PointerMotionAbsolute { .. } => moved_from.is_some_and(|d| run.nudge(d)),
            InputEvent::Keyboard { event } => event.state() == KeyState::Pressed,
            InputEvent::PointerButton { event } => event.state() == ButtonState::Pressed,
            InputEvent::PointerAxis { .. } | InputEvent::TouchDown { .. } | InputEvent::GestureSwipeBegin { .. } => true,
            _ => false,
        };
        if took_over {
            let run = self.agent.run.take().expect("checked above");
            self.agent_end(run, Some(USER_TOOK_OVER.into()));
        }
    }

    /// Whether `client` waits for a gesture, a quiet screen or a window ready for input.
    pub(crate) fn agent_waits_for(&self, client: u64) -> bool {
        self.agent.run.as_ref().is_some_and(|r| r.client == client)
            || self.agent.settles.iter().any(|w| w.client == client)
            || self.agent.fronts.iter().any(|w| w.client == client)
    }

    /// A client of the control socket is gone: its gesture stops (nobody
    /// waits for it), and its pending waits are dropped.
    pub(crate) fn agent_client_gone(&mut self, client: u64) {
        self.agent.settles.retain(|w| w.client != client);
        self.agent.fronts.retain(|w| w.client != client);
        if self.agent.run.as_ref().is_some_and(|r| r.client == client) {
            let mut run = self.agent.run.take().expect("checked above");
            self.agent_release_all(&mut run);
            self.agent.halo.stop(Instant::now());
            self.halo_told_stop();
        }
    }

    /// The gesture's end goes to a client that draws the halo in a frame of
    /// its own: the last step may have drawn nothing, and the server no
    /// longer wakes for the fade such a client runs (T51b).
    fn halo_told_stop(&mut self) {
        if self.client_draws_halo() && self.input.show_cursor() {
            self.frame.move_cursor();
        }
    }
}
