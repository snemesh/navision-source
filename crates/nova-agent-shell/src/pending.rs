// SPDX-License-Identifier: FSL-1.1-ALv2
// Copyright (c) 2026 Sergey Nemesh <snemesh@gmail.com>
//! A pending restart as pure logic: armed or not, and on each look at
//! the agents and the user whether it is due. It fires once, the first
//! time no agent works and nothing the user does holds it back, and is
//! disarmed by that.
//!
//! Two kinds arm it ([`Kind`]). The user's own «Перезапустить, когда агенты
//! закончат» fires as soon as the agents are done: the user chose it and
//! is there. An installed update ([`Kind::Update`]) nobody at the desk
//! asked for, so it also waits for the user to be away (the screen locked,
//! or no keyboard or pointer for a while): a restart closes the windows of
//! apps, and must not land under the user's hands or in a conversation.
//!
//! "Working" is nova-agentd's own count of turns that run
//! ([`Summary::working`]). An agent waiting for the user's answer (an
//! approval, a question) is not working: its turn waits on the user, who
//! is the one restarting, and its session survives the restart in
//! nova-agentd anyway — its question is still there afterwards. A service
//! that does not answer has no agents to wait for. Until the watcher has
//! said anything, nothing is known, and the restart waits.

use nova_agent::wire::Summary;

/// What holds a due restart back for a moment: the user, or the agent's
/// hands, in the middle of something a restart would cut off.
#[derive(Debug, Clone, Copy, PartialEq, Eq)]
pub enum Hold {
    /// A pointer button is down or a window is being moved or resized.
    Gesture,
    /// The agent's hands play a gesture.
    Hands,
    Dictation,
    Screenshot,
    Recording,
    /// nova-agentd itself restarts: its sessions are about to be counted again.
    AgentsRestarting,
    /// A voice conversation is on: its microphone listens, or NovaOS speaks.
    Conversation,
}

impl Hold {
    /// For the control socket: `held` of `nova_ipc::RestartInfo`.
    pub fn why(self) -> &'static str {
        match self {
            Hold::Gesture => "a gesture of the user",
            Hold::Hands => "a gesture of the agent's hands",
            Hold::Dictation => "a dictation",
            Hold::Screenshot => "a screenshot",
            Hold::Recording => "a recording of the screen",
            Hold::AgentsRestarting => "a restart of nova-agentd",
            Hold::Conversation => "a voice conversation",
        }
    }
}

/// What the compositor knows of nova-agentd's sessions.
#[derive(Debug, Clone, Copy, Default, PartialEq, Eq)]
pub struct Seen {
    /// The watcher has said something, `summary` or that the service is away.
    pub heard: bool,
    /// The service's last word; `None` while it does not answer.
    pub summary: Option<Summary>,
}

impl Seen {
    /// Agents at work, once known.
    pub fn working(&self) -> Option<usize> {
        self.heard.then(|| self.summary.map_or(0, |s| s.working))
    }
}

/// Who armed the restart, and so what it waits for.
#[derive(Debug, Clone, Copy, PartialEq, Eq)]
pub enum Kind {
    /// The user: once no agent works.
    AfterAgents,
    /// An installed update: once no agent works and the user is away.
    Update,
}

/// How a look at an armed restart came out.
#[derive(Debug, Clone, Copy, PartialEq, Eq)]
pub enum Verdict {
    /// Agents work (`None`: not known yet).
    Wait(Option<usize>),
    /// No agent works, but the user is in the middle of something.
    Held(Hold),
    /// An update is due but for the user, who is at the computer.
    Present,
    /// Restart now.
    Fire,
}

#[derive(Debug, Default)]
pub struct Pending {
    armed: Option<Kind>,
}

impl Pending {
    /// Arm it: whether that changed what it waits for. The user's own ask
    /// wins over an update's (it waits for less, and the user is there);
    /// an update does not make the user's ask wait for them to leave.
    pub fn arm(&mut self, kind: Kind) -> bool {
        let next = match (self.armed, kind) {
            (Some(Kind::AfterAgents), _) => Kind::AfterAgents,
            (_, kind) => kind,
        };
        self.armed.replace(next) != Some(next)
    }

    /// Call it off: whether it was armed.
    pub fn cancel(&mut self) -> bool {
        self.armed.take().is_some()
    }

    pub fn armed(&self) -> bool {
        self.armed.is_some()
    }

    /// What armed it, if anything.
    pub fn kind(&self) -> Option<Kind> {
        self.armed
    }

    /// What a look would say now, changing nothing: `None` while not
    /// armed. `away`: the user is not at the computer.
    pub fn peek(&self, seen: Seen, hold: Option<Hold>, away: bool) -> Option<Verdict> {
        let kind = self.armed?;
        Some(match (seen.working(), hold) {
            (Some(0), Some(hold)) => Verdict::Held(hold),
            (Some(0), None) if kind == Kind::Update && !away => Verdict::Present,
            (Some(0), None) => Verdict::Fire,
            (working, _) => Verdict::Wait(working),
        })
    }

    /// Look at the agents, at what holds the restart back and whether the
    /// user is away: `None` while not armed. [`Verdict::Fire`] comes once
    /// and disarms it.
    pub fn check(&mut self, seen: Seen, hold: Option<Hold>, away: bool) -> Option<Verdict> {
        let verdict = self.peek(seen, hold, away)?;
        if verdict == Verdict::Fire {
            self.armed = None;
        }
        Some(verdict)
    }
}

#[cfg(test)]
mod tests {
    use super::*;

    fn seen(working: usize, waiting: usize) -> Seen {
        Seen { heard: true, summary: Some(Summary { sessions: working + waiting + 1, working, waiting, user_desk: 0 }) }
    }

    #[test]
    fn unarmed_it_never_fires() {
        let mut p = Pending::default();
        assert_eq!(p.check(seen(0, 0), None, false), None);
        assert!(!p.armed());
        assert!(!p.cancel(), "nothing to call off");
    }

    #[test]
    fn it_waits_while_agents_work_and_fires_once_on_zero() {
        let mut p = Pending::default();
        assert!(p.arm(Kind::AfterAgents));
        assert!(!p.arm(Kind::AfterAgents), "armed twice is armed once");
        assert_eq!(p.check(seen(3, 0), None, false), Some(Verdict::Wait(Some(3))));
        assert_eq!(p.check(seen(1, 0), None, false), Some(Verdict::Wait(Some(1))), "the count follows the events");
        assert_eq!(p.check(seen(2, 0), None, false), Some(Verdict::Wait(Some(2))), "a new turn starts: it waits for it too");
        assert_eq!(p.check(seen(0, 0), None, false), Some(Verdict::Fire));
        assert!(!p.armed(), "fired: disarmed");
        assert_eq!(p.check(seen(0, 0), None, false), None, "only once");
    }

    #[test]
    fn an_agent_waiting_for_the_user_is_not_waited_for() {
        let mut p = Pending::default();
        p.arm(Kind::AfterAgents);
        assert_eq!(p.check(seen(1, 2), None, false), Some(Verdict::Wait(Some(1))));
        assert_eq!(p.check(seen(0, 2), None, false), Some(Verdict::Fire), "two ask the user, none works");
    }

    #[test]
    fn cancelled_it_does_not_fire() {
        let mut p = Pending::default();
        p.arm(Kind::AfterAgents);
        assert_eq!(p.check(seen(1, 0), None, false), Some(Verdict::Wait(Some(1))));
        assert!(p.cancel());
        assert_eq!(p.check(seen(0, 0), None, false), None);
        assert!(p.arm(Kind::AfterAgents), "and may be armed again");
    }

    #[test]
    fn unknown_agents_hold_it_and_a_service_away_does_not() {
        let mut p = Pending::default();
        p.arm(Kind::AfterAgents);
        assert_eq!(p.check(Seen::default(), None, false), Some(Verdict::Wait(None)), "the watcher has not said yet");
        assert_eq!(p.check(Seen { heard: true, summary: None }, None, false), Some(Verdict::Fire), "no service, no agents to wait for");
    }

    #[test]
    fn what_the_user_is_doing_holds_it_until_done() {
        let mut p = Pending::default();
        p.arm(Kind::AfterAgents);
        assert_eq!(p.check(seen(1, 0), Some(Hold::Dictation), false), Some(Verdict::Wait(Some(1))), "agents first");
        assert_eq!(p.check(seen(0, 0), Some(Hold::Dictation), false), Some(Verdict::Held(Hold::Dictation)));
        assert_eq!(p.check(seen(0, 0), Some(Hold::Gesture), false), Some(Verdict::Held(Hold::Gesture)));
        assert!(p.armed(), "held, still armed");
        assert_eq!(p.check(seen(0, 0), None, false), Some(Verdict::Fire));
    }

    #[test]
    fn an_update_also_waits_for_the_user_to_leave() {
        let mut p = Pending::default();
        assert!(p.arm(Kind::Update));
        assert_eq!(p.check(seen(1, 0), None, true), Some(Verdict::Wait(Some(1))), "agents first, away or not");
        assert_eq!(p.check(seen(0, 0), None, false), Some(Verdict::Present), "the user is at the computer");
        assert_eq!(p.check(seen(0, 0), Some(Hold::Conversation), true), Some(Verdict::Held(Hold::Conversation)), "a talk holds it even away");
        assert!(p.armed());
        assert_eq!(p.peek(seen(0, 0), None, true), Some(Verdict::Fire), "a peek changes nothing");
        assert!(p.armed());
        assert_eq!(p.check(seen(0, 0), None, true), Some(Verdict::Fire));
        assert!(!p.armed());
    }

    #[test]
    fn the_users_own_ask_wins_over_an_update() {
        let mut p = Pending::default();
        assert!(p.arm(Kind::Update));
        assert!(!p.arm(Kind::Update), "the same twice is one");
        assert!(p.arm(Kind::AfterAgents), "the user asks: it no longer waits for them to leave");
        assert!(!p.arm(Kind::Update), "an update after it changes nothing");
        assert_eq!(p.kind(), Some(Kind::AfterAgents));
        assert_eq!(p.check(seen(0, 0), None, false), Some(Verdict::Fire));
    }

    #[test]
    fn a_conversation_holds_the_users_ask_too() {
        let mut p = Pending::default();
        p.arm(Kind::AfterAgents);
        assert_eq!(p.check(seen(0, 0), Some(Hold::Conversation), false), Some(Verdict::Held(Hold::Conversation)));
        assert_eq!(p.check(seen(0, 0), None, false), Some(Verdict::Fire));
    }
}
