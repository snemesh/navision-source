// SPDX-License-Identifier: FSL-1.1-ALv2
// Copyright (c) 2026 Sergey Nemesh <snemesh@gmail.com>
//! Restarting NovaOS through the control socket ([`crate::Request::Restart`]):
//! at once, as «Перезапустить NovaOS» does, or once no agent works, as
//! «Перезапустить, когда агенты закончат» does, and what such a pending
//! restart waits for.

use serde::{Deserialize, Serialize};

/// What [`crate::Request::Restart`] does.
#[derive(Debug, Clone, Copy, Default, PartialEq, Eq, Serialize, Deserialize)]
#[serde(rename_all = "snake_case")]
pub enum RestartAct {
    /// Only tell what a pending restart waits for.
    #[default]
    Status,
    /// Restart now: windows of apps close, terminals and nova-agentd's
    /// sessions go on. The reply may not reach the client.
    Now,
    /// Restart by itself the moment no agent of nova-agentd works (one
    /// waiting for the user's answer does not count), and the user is not
    /// in the middle of a gesture, a dictation, a screenshot or a recording.
    WhenIdle,
    /// An installed update asks for it (`scripts/auto-install`): as
    /// `WhenIdle`, and also only once the user is away (the screen locked,
    /// or no keyboard or pointer for a while) and no voice conversation is
    /// on. The user is told at once and may restart now or call it off.
    /// A compositor older than this refuses it: then nothing restarts.
    Update,
    /// Call off a pending restart.
    Cancel,
}

/// Whether a restart is pending and what it waits for (the reply to
/// [`crate::Request::Restart`]).
#[derive(Debug, Clone, Default, PartialEq, Eq, Serialize, Deserialize)]
pub struct RestartInfo {
    /// This NovaOS can restart (it runs under `nova-session`); else every
    /// act but `status` is refused.
    #[serde(default)]
    pub can_restart: bool,
    /// A restart waits for the agents.
    #[serde(default)]
    pub pending: bool,
    /// Agents of nova-agentd at work now (a turn running).
    #[serde(default)]
    pub working: usize,
    /// Agents waiting for the user's answer: not waited for.
    #[serde(default)]
    pub waiting: usize,
    /// What else holds a due restart back for a moment (`a dictation`…).
    #[serde(default, skip_serializing_if = "Option::is_none")]
    pub held: Option<String>,
    /// The pending restart is an update's: it also waits for the user to be away.
    #[serde(default, skip_serializing_if = "std::ops::Not::not")]
    pub update: bool,
}

impl RestartInfo {
    /// One line for people and agents; `local`: Claude Desktop's local
    /// sessions, which a restart stops (`nova_agent::local::count`).
    pub fn describe(&self, local: usize) -> String {
        let mut out = if !self.can_restart {
            "NovaOS cannot restart: it runs without nova-session.".to_string()
        } else if self.pending && self.update {
            match &self.held {
                Some(why) if self.working == 0 => format!("An update's restart waits for {why}."),
                _ => format!("An update's restart waits for {} working agent(s) of nova-agentd, then for the user to be away.", self.working),
            }
        } else if self.pending {
            match &self.held {
                Some(why) if self.working == 0 => format!("A restart is due and waits for {why} to end."),
                _ => format!("A restart waits for {} working agent(s) of nova-agentd.", self.working),
            }
        } else {
            "No restart is pending.".to_string()
        };
        out.push_str(&format!(" Agents working: {}, waiting for an answer: {} (not waited for).", self.working, self.waiting));
        if local > 0 {
            out.push_str(&format!(" {local} local Claude Desktop session(s) will stop with NovaOS; nova-agentd's and SSH sessions go on."));
        }
        out
    }
}

#[cfg(test)]
mod tests {
    use super::*;
    use crate::{line::tests::round_trip, Message, Request};

    #[test]
    fn restarts_round_trip_and_default_to_a_question() {
        for act in [RestartAct::Status, RestartAct::Now, RestartAct::WhenIdle, RestartAct::Update, RestartAct::Cancel] {
            round_trip(Request::Restart { act });
        }
        round_trip(Message::Restart(RestartInfo { can_restart: true, pending: true, working: 2, waiting: 1, held: Some("a dictation".into()), update: true }));
        let req: Request = serde_json::from_str(r#"{"op":"restart"}"#).unwrap();
        assert_eq!(req, Request::Restart { act: RestartAct::Status }, "nothing restarts unless asked");
        let req: Request = serde_json::from_str(r#"{"op":"restart","act":"when_idle"}"#).unwrap();
        assert_eq!(req, Request::Restart { act: RestartAct::WhenIdle });
        let msg: Message = serde_json::from_str(r#"{"kind":"restart","pending":true,"later":1}"#).unwrap();
        assert_eq!(msg, Message::Restart(RestartInfo { pending: true, ..Default::default() }), "fields left out or unknown are fine");
    }

    #[test]
    fn the_line_says_what_it_waits_for() {
        let info = RestartInfo { can_restart: true, pending: true, working: 2, waiting: 1, held: None, update: false };
        assert!(info.describe(0).starts_with("A restart waits for 2 working agent(s)"), "{}", info.describe(0));
        assert!(!info.describe(0).contains("local"));
        let held = RestartInfo { working: 0, held: Some("a dictation".into()), ..info.clone() };
        assert!(held.describe(3).starts_with("A restart is due and waits for a dictation to end.") && held.describe(3).contains("3 local Claude Desktop"));
        assert!(RestartInfo::default().describe(0).starts_with("NovaOS cannot restart"));
        let update = RestartInfo { update: true, ..info.clone() };
        assert!(update.describe(0).starts_with("An update's restart waits for 2 working agent(s) of nova-agentd, then for the user to be away."));
        let away = RestartInfo { working: 0, held: Some("the user to be away".into()), ..update };
        assert!(away.describe(0).starts_with("An update's restart waits for the user to be away."), "{}", away.describe(0));
    }
}
