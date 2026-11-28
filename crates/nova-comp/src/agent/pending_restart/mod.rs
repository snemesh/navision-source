// SPDX-License-Identifier: FSL-1.1-ALv2
// Copyright (c) 2026 Sergey Nemesh <snemesh@gmail.com>
//! «Перезапустить, когда агенты закончат»: a restart of NovaOS that waits
//! for nova-agentd's agents and happens by itself the moment none works
//! ([`machine`]). Nothing polls: the agents' watcher pushes every change
//! of their count (`crate::agent::service`), the loop wakes for it, and the
//! "pending restart" ticker looks again on that wake — as on the wakes
//! that end a gesture, a dictation, a screenshot or a recording, which
//! hold a due restart back. Restarting at once stays the power menu's
//! first item; Claude Desktop's local sessions, which stop with NovaOS
//! and whose turns NovaOS cannot see, are only warned about ([`local`]).
//!
//! An installed update arms the same restart with
//! [`machine::Kind::Update`]: the user is told at once, and it waits also
//! for them to be away ([`away`]) and for a voice conversation to end, so
//! it never closes windows under someone's hands (#1431: on 2026-11-14 an
//! update restarted NovaOS in the middle of a conversation).
//!
//! nova-agentd's sessions themselves survive a restart (the service is a
//! systemd user unit of its own, and the agents' folder stays): what a
//! restart cuts off is a turn's work on the desktop — its gestures,
//! screenshots, windows it opened, a password dialog it waits on. That is
//! why the wait is for their turns.

mod away;
pub mod local;
pub use nova_agent_shell::pending as machine;

use crate::frame::clock::Redraw;
use crate::state::NovaState;
use machine::{Hold, Kind, Verdict};
use nova_ipc::{Message, RestartAct, RestartInfo};
use smithay::reexports::calloop::timer::{TimeoutAction, Timer};
use std::time::Instant;

impl NovaState {
    /// End the event loop for `nova-session` to start NovaOS again.
    pub fn restart_now(&mut self) {
        tracing::info!("restarting NovaOS");
        self.drop_away_wake();
        self.session.mark_restart();
        self.loop_signal.stop();
    }

    /// Restart once no agent works (an update's: and the user is away);
    /// it may be due at once.
    pub fn arm_restart(&mut self, kind: Kind) -> Result<(), String> {
        if !self.session.can_restart() {
            return Err("NovaOS runs without nova-session: nothing would start it again".into());
        }
        if self.session.pending().arm(kind) {
            tracing::info!(?kind, working = ?self.shell.agents().seen().working(), "restart pending");
            self.toast(match kind {
                Kind::AfterAgents => "Перезапуск начнётся, когда агенты закончат",
                Kind::Update => "Обновление NovaOS ждёт перезапуска: начнётся, когда вы отойдёте",
            });
            self.frame.redraw(Redraw::Power);
        }
        self.pending_restart_tick();
        Ok(())
    }

    /// Call a pending restart off: whether one was pending.
    pub fn cancel_restart(&mut self) -> bool {
        let was = self.session.pending().cancel();
        self.drop_away_wake();
        if was {
            tracing::info!("pending restart cancelled");
            self.toast("Перезапуск отменён");
        }
        was
    }

    /// On every wake of the loop: restart if it is pending and due.
    pub fn pending_restart_tick(&mut self) {
        if !self.session.pending_armed() {
            return;
        }
        let hold = self.restart_hold();
        let away = self.user_away();
        match self.session.pending().check(self.shell.agents().seen(), hold, away) {
            Some(Verdict::Fire) => self.restart_now(),
            Some(Verdict::Present) => self.wake_when_away(),
            _ => {}
        }
    }

    /// What the user, or the agent's hands, are in the middle of.
    fn restart_hold(&self) -> Option<Hold> {
        let grabbed = self.seat.get_pointer().is_some_and(|p| p.is_grabbed());
        [
            (grabbed, Hold::Gesture),
            (self.agent.gesturing(), Hold::Hands),
            (self.voice.active(), Hold::Dictation),
            (self.shot.busy(), Hold::Screenshot),
            (self.record.any(), Hold::Recording),
            (self.shell.agents().service().restarting(), Hold::AgentsRestarting),
            (self.voice.in_conversation(), Hold::Conversation),
        ]
        .into_iter()
        .find_map(|(on, hold)| on.then_some(hold))
    }

    /// Agents at work while a restart waits for them; `None` when none does.
    pub fn pending_restart_view(&self) -> Option<usize> {
        self.session.pending_armed().then(|| self.shell.agents().seen().working().unwrap_or(0))
    }

    /// The pending restart is an installed update's.
    pub fn pending_update(&self) -> bool {
        self.session.pending_now().kind() == Some(Kind::Update)
    }

    /// What the control socket is told of it.
    pub fn restart_info(&self) -> RestartInfo {
        let seen = self.shell.agents().seen();
        let verdict = self.session.pending_now().peek(seen, self.restart_hold(), self.user_away());
        let held = match verdict {
            Some(Verdict::Held(hold)) => Some(hold.why().to_owned()),
            Some(Verdict::Present) => Some("the user to be away".to_owned()),
            _ => None,
        };
        RestartInfo {
            can_restart: self.session.can_restart(),
            pending: self.session.pending_armed(),
            working: seen.summary.map_or(0, |s| s.working),
            waiting: seen.summary.map_or(0, |s| s.waiting),
            held,
            update: self.pending_update(),
        }
    }

    /// The control socket's `restart`.
    pub fn ipc_restart(&mut self, act: RestartAct) -> Message {
        let refused = |message: String| Message::Error { message };
        match act {
            RestartAct::Status => {}
            RestartAct::Now if !self.session.can_restart() => return refused("NovaOS runs without nova-session: nothing would start it again".into()),
            RestartAct::Now => {
                let info = RestartInfo { pending: false, ..self.restart_info() };
                self.restart_now();
                return Message::Restart(info);
            }
            RestartAct::WhenIdle | RestartAct::Update => {
                let kind = if act == RestartAct::Update { Kind::Update } else { Kind::AfterAgents };
                if let Err(message) = self.arm_restart(kind) {
                    return refused(message);
                }
                if self.session.restarting() {
                    // Due at once: it restarts as this reply goes.
                    return Message::Restart(RestartInfo { pending: false, ..self.restart_info() });
                }
            }
            RestartAct::Cancel => {
                self.cancel_restart();
            }
        }
        self.frame.redraw(Redraw::Power);
        Message::Restart(self.restart_info())
    }
}

/// The user being away, for an update's restart ([`away`]).
impl NovaState {
    fn away_signs(&self) -> away::Signs {
        away::Signs {
            last_input: self.input.last_input(),
            locked: self.lock.hides_desktop(),
            inhibited: self.idle_inhibited(),
            on_screen: self.session.active(),
        }
    }

    /// The user is not at the computer.
    fn user_away(&self) -> bool {
        away::away(Instant::now(), self.away_signs(), away::update_away())
    }

    /// An update's restart is due but for the user: look again when they
    /// would be away. One timer at a time; input since does not move it —
    /// when it fires, the next look sets a later one.
    fn wake_when_away(&mut self) {
        if self.session.away_wake().is_some() {
            return;
        }
        let Some(at) = away::away_at(self.away_signs(), away::update_away()) else { return };
        let armed = self.loop_handle.insert_source(Timer::from_deadline(at), |_, _, state| {
            // The source is dropped on return: its token must not be removed later.
            *state.session.away_wake() = None;
            state.pending_restart_tick();
            TimeoutAction::Drop
        });
        match armed {
            Ok(token) => *self.session.away_wake() = Some(token),
            Err(err) => tracing::warn!(error = %err.error, "pending restart: cannot set the wake for the user being away"),
        }
    }

    /// The restart is off or fired: no wake is wanted.
    fn drop_away_wake(&mut self) {
        if let Some(token) = self.session.away_wake().take() {
            self.loop_handle.remove(token);
        }
    }
}
