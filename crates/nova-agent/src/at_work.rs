// SPDX-License-Identifier: FSL-1.1-ALv2
// Copyright (c) 2026 Sergey Nemesh <snemesh@gmail.com>
//! What keeps a tree of sessions from the user's archive unasked: a chat
//! or a dispatcher goes with everything under it, and work in that tree —
//! a turn, an approval waiting, a place in a queue, a schedule — is not
//! cut short without the user saying so (2026-11-11: «×» on a dispatcher
//! closed the tasks at work under it). [`crate::wire::Request::CloseTree`]
//! answers such a tree with [`crate::wire::Message::AtWork`]: who works and
//! why, for the window's card «Под ним работают 3 задачи. Убрать в архив
//! вместе с ними?»; only `with_work` archives it.

use serde::{Deserialize, Serialize};

/// A session of the tree that works.
#[derive(Debug, Clone, PartialEq, Eq, Serialize, Deserialize)]
pub struct Working {
    pub id: u64,
    #[serde(default)]
    pub title: String,
    #[serde(default)]
    pub why: Why,
}

/// Why a session of the tree is at work.
#[derive(Debug, Clone, Copy, Default, PartialEq, Eq, Serialize, Deserialize)]
#[serde(rename_all = "snake_case")]
pub enum Why {
    /// An approval or a question waits for the user.
    Waits,
    /// It repeats on a schedule or on events.
    Repeats,
    /// It goes on by itself after the subscription's limit.
    Resumes,
    /// A turn, a start being resolved, a place in a queue; and a reason
    /// of a newer service.
    #[default]
    #[serde(other)]
    Turn,
}

/// Whether the window's own view of `info` shows it at work: what it can
/// tell without the service (a turn, an approval waiting, a schedule, a
/// resume planned). The service has the last word ([`Why`]).
pub fn seen_at_work(info: &crate::wire::SessionInfo) -> Option<Why> {
    use crate::wire::State;
    match info.state {
        State::Waiting => Some(Why::Waits),
        State::Working => Some(Why::Turn),
        _ if info.repeat.is_some() => Some(Why::Repeats),
        _ if info.resume_at.is_some() => Some(Why::Resumes),
        _ => None,
    }
}

/// The sessions under `id` among `all`, at any depth (as the service
/// closes them with it).
pub fn under(all: &[crate::wire::SessionInfo], id: u64) -> Vec<u64> {
    let mut out: Vec<u64> = Vec::new();
    let mut level = vec![id];
    while !level.is_empty() {
        level = all.iter().filter(|s| s.parent.is_some_and(|p| level.contains(&p)) && s.id != id && !out.contains(&s.id)).map(|s| s.id).collect();
        out.extend(&level);
    }
    out
}

#[cfg(test)]
mod tests {
    use super::*;

    #[test]
    fn an_unknown_reason_reads_as_a_turn_and_reasons_read_back() {
        let w: Working = serde_json::from_str(r#"{"id":3,"why":"something_new"}"#).unwrap();
        assert_eq!((w.id, w.why), (3, Why::Turn));
        let back: Working = serde_json::from_str(&serde_json::to_string(&Working { id: 4, title: "t".into(), why: Why::Repeats }).unwrap()).unwrap();
        assert_eq!(back.why, Why::Repeats);
    }
}
