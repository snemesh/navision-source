// SPDX-License-Identifier: FSL-1.1-ALv2
// Copyright (c) 2026 Sergey Nemesh <snemesh@gmail.com>
//! The System Brain service in the top bar: how many sessions `nova-agentd`
//! has and whether an agent works, as the service tells a watcher of its
//! own ([`nova_agent::watch`]: a thread, pushes, no polling; it sleeps on
//! inotify while the service is away and follows it again when it comes
//! back), whether the service answers at all ([`service`]), and the ring
//! that runs around an icon while an agent works or the service restarts.
//! The popover's buttons and the restart are [`actions`]; the banner of a
//! session that finished, failed or asks is [`notices`].

mod actions;
pub mod notices;
pub use nova_agent_shell::{restart, service};

use crate::frame::clock::Redraw;
use crate::state::NovaState;
use nova_agent::{
    watch::Heard,
    wire::{Notice, Summary},
};
use nova_shell_live::spin::Spin;
#[cfg(test)]
use nova_shell_live::spin::SPIN;
use nova_shell_ui::{AgentsPop, AgentsView};
#[cfg(test)]
use nova_shell_ui::AgentsService;
use service::{Outcome, Service};
use smithay::reexports::calloop::channel;
use std::{
    sync::{
        mpsc::{self, Receiver},
        Arc,
    },
    time::Instant,
};

/// How the ring shows on a Remote Navision client ([`crate::backend::remote::registry`]):
/// the bar's ring and the popover's turn on the client by the shared step
/// (`nova_shell_live::spin`), the popover's from how long ours has turned ([`Agents::spinning`]).
pub(crate) const ON_CLIENT: crate::backend::remote::registry::OnClient = crate::backend::remote::registry::OnClient::Shared { flag: "spin" };

#[derive(Default)]
pub struct Agents {
    /// What the service said last; `None` while it is not running.
    summary: Option<Summary>,
    /// The watcher has said something: until then the service is not known
    /// to be away.
    heard: bool,
    /// The watcher's news, once it runs.
    news: Option<Receiver<Heard>>,
    /// The ring: since when it runs, and the step drawn last.
    spin: Spin,
    /// Its runs so far: the number of the one under way, or of the last.
    run: u32,
    /// The service's state, a restart under way, the popover's question.
    service: Service,
    /// How restarts end, from their threads (made with the first one).
    ended: Option<channel::Sender<Result<(), String>>>,
    /// The banner of sessions' news ([`notices`]).
    notices: notices::Notices,
}

impl Agents {
    /// The service's own state: running, restarting, a question asked.
    pub fn service(&self) -> &Service {
        &self.service
    }

    pub fn service_mut(&mut self) -> &mut Service {
        &mut self.service
    }

    fn started(&self) -> bool {
        self.news.is_some()
    }

    /// Follow the service; `wake` wakes the event loop with news.
    fn start(&mut self, wake: Arc<dyn Fn() + Send + Sync>) {
        let (tx, rx) = mpsc::channel();
        let watched = nova_agent::watch::notices(nova_agent::wire::socket_path(), move |heard| {
            if tx.send(heard).is_ok() {
                wake();
            }
        });
        if let Err(err) = watched {
            tracing::warn!(%err, "cannot follow the agent sessions");
        }
        self.news = Some(rx);
    }

    /// Take in the watcher's news: whether the indicator changed, how a
    /// restart under way ended, if it did, and the sessions' notices.
    fn take(&mut self, now: Instant) -> (bool, Option<Outcome>, Vec<Notice>) {
        let Some(news) = &self.news else { return (false, None, Vec::new()) };
        let mut changed = false;
        let mut outcome = None;
        let mut notices = Vec::new();
        for heard in news.try_iter() {
            let summary = match heard {
                Heard::Summary(summary) => summary,
                Heard::Notice(notice) => {
                    notices.push(notice);
                    continue;
                }
            };
            changed |= summary != self.summary || !self.heard;
            // Back by itself: a failed restart's reason is old news.
            if summary.is_some() && self.summary.is_none() && !self.service.restarting() {
                self.service.error.clear();
            }
            self.summary = summary;
            self.heard = true;
            outcome = self.service.seen(summary.is_some()).or(outcome);
        }
        self.ring(now);
        (changed, outcome, notices)
    }

    /// Whether the service answers; `None` before the watcher said.
    fn up(&self) -> Option<bool> {
        self.heard.then_some(self.summary.is_some())
    }

    /// What the watcher said, for a restart that waits for the agents.
    pub fn seen(&self) -> crate::agent::pending_restart::machine::Seen {
        crate::agent::pending_restart::machine::Seen { heard: self.heard, summary: self.summary }
    }

    /// An agent works now (not one waiting for an answer).
    pub fn working(&self) -> bool {
        self.summary.is_some_and(|s| s.working > 0)
    }

    fn busy(&self) -> bool {
        self.summary.is_some_and(|s| s.busy())
    }

    /// The ring runs while an agent works or the service restarts.
    fn turning(&self) -> bool {
        self.busy() || self.service.restarting()
    }

    /// Start or stop the ring as [`Self::turning`] says.
    fn ring(&mut self, now: Instant) {
        let on = self.turning();
        if on && !self.spin.turning() {
            self.run += 1;
        }
        self.spin.run(on, now);
    }

    /// Move the ring on to the step due at `now`, while it runs and shows:
    /// whether it moved.
    fn spin(&mut self, now: Instant) -> bool {
        self.spin.step(now)
    }

    /// When the ring's next step is due, while it runs.
    fn next_spin(&self) -> Option<Instant> {
        self.spin.next()
    }

    /// How long the ring has turned by `now`, while it runs: what a Remote
    /// Navision client that turns it itself (`Draws::spin`) is told.
    pub fn spinning(&self, now: Instant) -> Option<std::time::Duration> {
        self.spin.turned(now)
    }

    /// Which run of the ring this is: a new number each time it starts
    /// (from 1); 0 before it ever ran. A client told of one run turns it on
    /// as it goes, however often the popover is sent.
    pub fn spin_event(&self) -> u32 {
        self.run
    }

    /// The ring as the shared [`Spin`] the client turns too.
    #[cfg(test)]
    fn ring_spin(&self) -> Spin {
        self.spin
    }

    /// What the top bar shows: the busy sessions while there are any, else
    /// all of them (prototype `updAgents`), and how the service is.
    pub fn view(&self) -> AgentsView {
        let s = self.summary.unwrap_or_default();
        let busy = s.busy();
        AgentsView {
            count: if busy { s.working + s.waiting } else { s.sessions },
            busy,
            spin: self.spin.angle(),
            service: self.service.state(self.up()),
            sessions: s.sessions,
            working: s.working,
            waiting: s.waiting,
            lent: s.user_desk,
        }
    }

    /// What the service's popover shows.
    pub fn pop(&self) -> AgentsPop<'_> {
        AgentsPop { view: self.view(), confirm: self.service.confirm, error: &self.service.error }
    }
}

impl NovaState {
    /// After dispatch: follow the service from the first frame on, take in
    /// its news, end a restart that ran out of time, and turn the ring
    /// while an agent works or the service restarts where a top bar shows.
    pub fn agents_tick(&mut self, now: Instant) {
        if !self.shell.agents().started() {
            let (wake, _) = self.loop_waker("agent sessions");
            self.shell.agents_mut().start(wake);
        }
        let (changed, outcome, notices) = self.shell.agents_mut().take(now);
        if changed {
            self.frame.redraw(Redraw::Agents);
        }
        self.notices_heard(notices, now);
        if let Some(outcome) = outcome.or_else(|| self.shell.agents_mut().service.overdue(now)) {
            self.agents_restarted(outcome, now);
        }
        // A step of the ring changes the top bars alone: the outputs a
        // fullscreen window covers build nothing for it. It is no change for
        // an agent waiting for the screen to settle: that agent turns it.
        if self.agents_spinning() && self.shell.agents_mut().spin(now) {
            if let crate::frame::clock::Where::On(outputs) = self.bar_where() {
                outputs.into_iter().for_each(|o| self.frame.indicator_changed_on(o));
            }
        }
    }

    /// When the ring moves next, if it runs, or a restart times out.
    pub fn agents_next(&self) -> Option<Instant> {
        let spin = self.agents_spinning().then(|| self.shell.agents().next_spin()).flatten();
        [spin, self.shell.agents().service.deadline()].into_iter().flatten().min()
    }

    /// The ring turns only where it is seen, and not with reduced motion.
    fn agents_spinning(&self) -> bool {
        // A Remote Navision client that draws the bar turns the ring itself.
        self.settings.motion() && self.shell.agents().turning() && self.bars_shown() && !self.client_draws(nova_remote_protocol::scene::local::Part::Bar)
    }

    /// Whether a top bar shows anywhere: not while locked, and not on an
    /// output a focused fullscreen window covers.
    fn bars_shown(&self) -> bool {
        !self.lock.hides_desktop()
            && self.wm.desktop().outputs().iter().any(|o| {
                let focus = o.focus();
                !self.wm.desktop().output_placements(o.id).iter().any(|p| p.fullscreen && Some(p.id) == focus)
            })
    }
}

#[cfg(test)]
mod tests {
    use super::*;

    /// The watcher's side: summaries go as it sends them.
    struct Sender(mpsc::Sender<Heard>);

    impl Sender {
        fn send(&self, summary: Option<Summary>) -> Result<(), mpsc::SendError<Heard>> {
            self.0.send(Heard::Summary(summary))
        }
    }

    fn agents() -> (Agents, Sender) {
        let (tx, rx) = mpsc::channel();
        (Agents { news: Some(rx), ..Default::default() }, Sender(tx))
    }

    #[test]
    fn the_indicator_counts_busy_sessions_else_all() {
        let (mut a, tx) = agents();
        let t0 = Instant::now();
        assert_eq!(a.view(), AgentsView::default(), "no service: nothing to count");
        tx.send(Some(Summary { sessions: 3, working: 0, waiting: 0, user_desk: 0 })).unwrap();
        assert!(a.take(t0).0);
        assert_eq!(a.view(), AgentsView { count: 3, sessions: 3, ..Default::default() });
        assert!(!a.take(t0).0, "nothing new");
        tx.send(Some(Summary { sessions: 3, working: 1, waiting: 1, user_desk: 0 })).unwrap();
        a.take(t0);
        assert_eq!(a.view(), AgentsView { count: 2, busy: true, sessions: 3, working: 1, waiting: 1, ..Default::default() });
        tx.send(None).unwrap();
        assert!(a.take(t0).0);
        assert_eq!(a.view().count, 0, "the service stopped");
    }

    #[test]
    fn notices_come_out_beside_the_summaries() {
        let (mut a, tx) = agents();
        let notice = Notice { id: 5, kind: nova_agent::wire::NoticeKind::Finished, title: "тесты".into(), text: String::new(), role: Default::default(), task: false, spoken: false, seen_by: vec![] };
        tx.0.send(Heard::Notice(notice.clone())).unwrap();
        tx.send(Some(Summary { sessions: 1, working: 0, waiting: 0, user_desk: 0 })).unwrap();
        assert_eq!(a.take(Instant::now()), (true, None, vec![notice]));
    }

    #[test]
    fn the_service_is_down_only_once_the_watcher_said_so() {
        let (mut a, tx) = agents();
        let t0 = Instant::now();
        assert_eq!(a.view().service, AgentsService::Running, "not heard yet: no alarm");
        tx.send(None).unwrap();
        assert!(a.take(t0).0, "the first word is news even when it is «not there»");
        assert_eq!(a.view().service, AgentsService::Down);
        a.service.error = "nova-agentd is not built".into();
        tx.send(Some(Summary::default())).unwrap();
        a.take(t0);
        assert_eq!(a.view().service, AgentsService::Running);
        assert!(a.service.error.is_empty(), "back by itself: the old reason goes");
    }

    #[test]
    fn a_restart_turns_the_ring_until_the_service_is_back() {
        let (mut a, tx) = agents();
        let t0 = Instant::now();
        tx.send(Some(Summary { sessions: 2, working: 0, waiting: 0, user_desk: 0 })).unwrap();
        a.take(t0);
        assert_eq!(a.next_spin(), None);
        assert!(a.service.begin(t0, true));
        a.ring(t0);
        assert_eq!((a.view().service, a.next_spin()), (AgentsService::Restarting, Some(t0 + SPIN.1)), "the ring runs while it restarts");
        tx.send(None).unwrap();
        assert_eq!(a.take(t0 + SPIN.1), (true, None, vec![]));
        assert_eq!(a.view().service, AgentsService::Restarting, "gone on the way: still restarting, not red");
        assert_eq!(a.service.script_ended(Ok(()), t0 + SPIN.1), None);
        tx.send(Some(Summary { sessions: 2, working: 0, waiting: 0, user_desk: 0 })).unwrap();
        assert_eq!(a.take(t0 + SPIN.1 * 2), (true, Some(Outcome::Back), vec![]));
        assert_eq!((a.view().service, a.next_spin()), (AgentsService::Running, None), "back, and nothing wakes any more");
    }

    #[test]
    fn the_ring_steps_while_an_agent_works_and_stops_with_it() {
        let (mut a, tx) = agents();
        let t0 = Instant::now();
        assert_eq!(a.next_spin(), None);
        tx.send(Some(Summary { sessions: 1, working: 1, waiting: 0, user_desk: 0 })).unwrap();
        a.take(t0);
        assert_eq!(a.next_spin(), Some(t0 + SPIN.1));
        assert!(!a.spin(t0 + SPIN.1 / 2), "not yet");
        assert!(a.spin(t0 + SPIN.1));
        assert_eq!(a.view().spin, SPIN.0 as u16);
        assert_eq!(a.next_spin(), Some(t0 + SPIN.1 * 2));
        a.spin(t0 + SPIN.1 * 15);
        assert_eq!(a.view().spin, 0, "a whole turn");
        tx.send(Some(Summary { sessions: 1, working: 0, waiting: 0, user_desk: 0 })).unwrap();
        a.take(t0 + SPIN.1 * 16);
        assert_eq!(a.next_spin(), None, "no wake-ups once it rests");
        assert!(!a.spin(t0 + SPIN.1 * 20));
    }

    // T28 (inventory 7): with a client that turns the rings itself the
    // compositor does not step its own (`agents_spinning`), and tells the
    // client how long they have turned, from when they started.

    #[test]
    fn the_rings_turn_on_the_client_by_spin() {
        use crate::backend::remote::registry::{Mark, OnClient, TICKER_MARKS};
        assert_eq!(ON_CLIENT, OnClient::Shared { flag: "spin" });
        let agents = TICKER_MARKS.iter().find(|(name, _)| *name == "agents").map(|(_, mark)| *mark);
        assert_eq!(agents, Some(Mark::Own(ON_CLIENT)), "the ticker \"agents\" takes this module's ON_CLIENT");
    }

    #[test]
    fn the_ring_says_how_long_it_turned_without_being_stepped() {
        use std::time::Duration;
        let (mut a, tx) = agents();
        let t0 = Instant::now();
        assert_eq!(a.spinning(t0), None, "no agents: no ring");
        tx.send(Some(Summary { sessions: 1, working: 1, waiting: 0, user_desk: 0 })).unwrap();
        a.take(t0);
        // Not stepped: a client turns it, the compositor does not.
        assert_eq!(a.spinning(t0 + Duration::from_millis(1_250)), Some(Duration::from_millis(1_250)), "from when it started");
        assert_eq!(a.view().spin, 0, "our own ring stands");
        tx.send(Some(Summary { sessions: 1, working: 0, waiting: 0, user_desk: 0 })).unwrap();
        a.take(t0 + Duration::from_secs(2));
        assert_eq!(a.spinning(t0 + Duration::from_secs(3)), None, "it rests");
        assert!(a.service.begin(t0 + Duration::from_secs(4), true));
        a.ring(t0 + Duration::from_secs(4));
        assert_eq!(a.spinning(t0 + Duration::from_secs(5)), Some(Duration::from_secs(1)), "a restart turns it anew");
    }

    // T28b (obs-w4-c): the ring's runs go by number, a new one each time
    // it starts, so a client told of one does not hear it anew with every
    // frame; and the compositor turns it with the shared `Spin`, the one
    // the client turns, so a change of how it steps reaches both.

    #[test]
    fn t28b_each_start_of_the_ring_is_a_new_run() {
        use std::time::Duration;
        let (mut a, tx) = agents();
        let t0 = Instant::now();
        let s = Duration::from_secs;
        let working = |n| Some(Summary { sessions: 1, working: n, waiting: 0, user_desk: 0 });
        assert_eq!(a.spin_event(), 0, "it never ran: no run");
        tx.send(working(1)).unwrap();
        a.take(t0);
        assert_eq!(a.spin_event(), 1, "an agent works: the first run");
        tx.send(working(1)).unwrap();
        a.take(t0 + Duration::from_millis(300));
        a.spin(t0 + SPIN.1 * 7);
        assert_eq!(a.spin_event(), 1, "it goes on: the same run");
        // A restart begun while an agent works: the ring keeps its start.
        assert!(a.service.begin(t0 + s(1), true));
        a.ring(t0 + s(1));
        tx.send(None).unwrap();
        a.take(t0 + s(2));
        assert_eq!((a.spin_event(), a.spinning(t0 + s(2))), (1, Some(s(2))), "the same run, from its first start");
        assert_eq!(a.service.script_ended(Ok(()), t0 + s(2)), None);
        tx.send(working(0)).unwrap();
        a.take(t0 + s(3));
        assert_eq!(a.spinning(t0 + s(3)), None, "back and idle: it rests");
        assert!(a.service.begin(t0 + s(4), true));
        a.ring(t0 + s(4));
        assert_eq!((a.spin_event(), a.spinning(t0 + s(5))), (2, Some(s(1))), "a restart from rest: the next run");
        tx.send(None).unwrap();
        a.take(t0 + s(5));
        assert_eq!(a.service.script_ended(Ok(()), t0 + s(5)), None);
        tx.send(working(1)).unwrap();
        a.take(t0 + s(6));
        assert_eq!((a.spin_event(), a.spinning(t0 + s(6))), (2, Some(s(2))), "back with an agent at work: it never stopped");
        tx.send(working(0)).unwrap();
        a.take(t0 + s(7));
        tx.send(working(2)).unwrap();
        a.take(t0 + s(8));
        assert_eq!((a.spin_event(), a.spinning(t0 + s(8))), (3, Some(Duration::ZERO)), "stopped and started again: a run more");
    }

    #[test]
    fn t28b_the_compositors_ring_is_the_shared_spin() {
        use std::time::Duration;
        let (mut a, tx) = agents();
        let t0 = Instant::now();
        // The client's ring, started where the compositor's is.
        let mut spin = Spin::default();
        assert_eq!(a.ring_spin(), spin, "at rest");
        tx.send(Some(Summary { sessions: 1, working: 1, waiting: 0, user_desk: 0 })).unwrap();
        a.take(t0);
        spin.run(true, t0);
        assert_eq!(a.ring_spin(), spin, "started at the same instant: the same Spin");
        for k in [1u32, 2, 7, 15, 16, 40] {
            let now = t0 + SPIN.1 * k + Duration::from_millis(5);
            assert_eq!(a.spin(now), spin.step(now), "step {k}: they move together");
            assert_eq!(a.ring_spin(), spin, "step {k}");
            assert_eq!((a.view().spin, a.next_spin(), a.spinning(now)), (spin.angle(), spin.next(), spin.turned(now)), "step {k}");
        }
        let t1 = t0 + SPIN.1 * 41;
        tx.send(Some(Summary { sessions: 1, working: 0, waiting: 0, user_desk: 0 })).unwrap();
        a.take(t1);
        spin.run(false, t1);
        assert_eq!(a.ring_spin(), spin, "it rests as the shared one rests");
        assert_eq!(a.next_spin(), None);
    }
}
