// SPDX-License-Identifier: FSL-1.1-ALv2
// Copyright (c) 2026 Sergey Nemesh <snemesh@gmail.com>
//! The session list as a stream of changes ([`Request::FollowSessions`]):
//! what the service tells a follower changed since it told it last
//! ([`diff`]), and how a follower applies it to the list it holds
//! ([`apply`]).
//!
//! The way Kubernetes' informers follow a collection (list, then watch
//! from it; a watcher that fell behind lists again) and D-Bus'
//! `ObjectManager` (`GetManagedObjects`, then `InterfacesAdded` /
//! `InterfacesRemoved`): the whole list first, then whole changed entries
//! and removed ids. Here both go down one ordered connection, so no
//! resource version is needed: a change can never come before the list it
//! applies to. A follower that falls behind is cut off by the service's
//! bounded queue and starts over with the whole list, as a watch past its
//! history (410 Gone) relists.
//!
//! A session's `updated` moves with every piece an agent streams; a change
//! of it alone is not told, so a busy agent costs the followers nothing
//! until its state, title or plan changes ([`shown_same`]).
//!
//! [`Request::FollowSessions`]: crate::wire::Request::FollowSessions

use crate::wire::SessionInfo;
use std::collections::BTreeMap;

/// What changed since the follower was told last.
#[derive(Debug, Clone, Default, PartialEq)]
pub struct Change {
    /// Sessions new or changed, whole, the latest first.
    pub changed: Vec<SessionInfo>,
    /// Sessions gone.
    pub removed: Vec<u64>,
}

impl Change {
    pub fn is_empty(&self) -> bool {
        self.changed.is_empty() && self.removed.is_empty()
    }
}

/// What `now` changed against `told` (the list as last told), and `told`
/// made `now`. Only fields a list shows count: not `updated` alone.
pub fn diff<'a>(told: &mut BTreeMap<u64, SessionInfo>, now: impl IntoIterator<Item = &'a SessionInfo>) -> Change {
    let mut change = Change::default();
    let mut seen = Vec::new();
    for info in now {
        seen.push(info.id);
        match told.get_mut(&info.id) {
            Some(was) if shown_same(was, info) => {}
            Some(was) => {
                *was = info.clone();
                change.changed.push(info.clone());
            }
            None => {
                told.insert(info.id, info.clone());
                change.changed.push(info.clone());
            }
        }
    }
    seen.sort_unstable();
    told.retain(|id, _| {
        let open = seen.binary_search(id).is_ok();
        if !open {
            change.removed.push(*id);
        }
        open
    });
    change.changed.sort_by_key(|i| std::cmp::Reverse(i.updated));
    change
}

/// Apply a change to `list` (as the service keeps it: the latest first):
/// changed sessions replace theirs or come in, removed ones go.
pub fn apply(list: &mut Vec<SessionInfo>, changed: &[SessionInfo], removed: &[u64]) {
    list.retain(|s| !removed.contains(&s.id));
    for info in changed {
        match list.iter_mut().find(|s| s.id == info.id) {
            Some(s) => *s = info.clone(),
            None => list.push(info.clone()),
        }
    }
    // Stable: sessions told at the same moment keep the order they had.
    list.sort_by_key(|i| std::cmp::Reverse(i.updated));
}

/// `a` and `b` show the same in a list: equal but for `updated`. Every
/// field is named, so a new one counts unless it is added here as not.
fn shown_same(a: &SessionInfo, b: &SessionInfo) -> bool {
    let SessionInfo { account, id, provider, cwd, model, autonomy, effort, profile, title, state, agent_session, created, updated: _, plan, role, parent, voice_of, project, rest, repeat, queued, queue_held, judging, snoozed, person_at: _, resume_at, legs, handing, compaction: _, past_only, asks, autopilot, remote, goal, talk,
        user_desk } = a;
    *id == b.id
        && *provider == b.provider
        && *cwd == b.cwd
        && *model == b.model
        && *autonomy == b.autonomy
        && *effort == b.effort
        && *profile == b.profile
        && *account == b.account
        && *title == b.title
        && *state == b.state
        && *agent_session == b.agent_session
        && *created == b.created
        && *plan == b.plan
        && *role == b.role
        && *parent == b.parent
        && *voice_of == b.voice_of
        && *project == b.project
        && *rest == b.rest
        && *repeat == b.repeat
        && *resume_at == b.resume_at
        && *queued == b.queued
        && *queue_held == b.queue_held
        && *judging == b.judging
        && *snoozed == b.snoozed
        && *legs == b.legs
        && *handing == b.handing
        && *past_only == b.past_only
        && *asks == b.asks
        && *autopilot == b.autopilot
        && *remote == b.remote
        && *goal == b.goal
        && *talk == b.talk
        && *user_desk == b.user_desk
}

#[cfg(test)]
mod tests {
    use super::*;
    use crate::wire::State;

    fn info(id: u64, title: &str, updated: i64) -> SessionInfo {
        let mut i: SessionInfo = serde_json::from_str(&format!(r#"{{"id":{id},"provider":"claude","cwd":"/p","state":"idle"}}"#)).unwrap();
        i.title = title.into();
        i.updated = updated;
        i
    }

    #[test]
    fn opened_changed_and_closed_sessions_are_told_once() {
        let mut told = BTreeMap::new();
        let first = diff(&mut told, &[info(1, "a", 10), info(2, "b", 20)]);
        assert_eq!(first.changed.iter().map(|i| i.id).collect::<Vec<_>>(), [2, 1], "the latest first");
        assert!(diff(&mut told, &[info(1, "a", 10), info(2, "b", 20)]).is_empty(), "nothing new");
        let renamed = diff(&mut told, &[info(1, "a2", 10), info(2, "b", 20)]);
        assert_eq!(renamed, Change { changed: vec![info(1, "a2", 10)], removed: vec![] });
        let closed = diff(&mut told, &[info(2, "b", 20)]);
        assert_eq!(closed, Change { changed: vec![], removed: vec![1] });
        assert_eq!(told.keys().copied().collect::<Vec<_>>(), [2]);
    }

    #[test]
    fn a_streaming_agent_moves_updated_and_is_not_told_until_its_state_changes() {
        let mut told = BTreeMap::new();
        diff(&mut told, &[info(1, "a", 10)]);
        for t in 11..1000 {
            assert!(diff(&mut told, &[info(1, "a", t)]).is_empty(), "a piece streamed");
        }
        let mut done = info(1, "a", 1000);
        done.state = State::Working;
        assert_eq!(diff(&mut told, std::slice::from_ref(&done)).changed, vec![done.clone()], "told with its latest time");
    }

    type Step = dyn Fn(&mut Vec<SessionInfo>);

    #[test]
    fn a_follower_applying_every_change_holds_the_services_list() {
        let mut told = BTreeMap::new();
        let mut service = vec![info(1, "a", 10)];
        let mut window = Vec::new();
        let steps: [Box<Step>; 5] = [
            Box::new(|l| l.insert(0, info(2, "b", 20))),
            Box::new(|l| l[1].title = "a2".into()),
            Box::new(|l| l.retain(|i| i.id != 2)),
            Box::new(|l| l.insert(0, info(3, "c", 30))),
            Box::new(|l| l.iter_mut().for_each(|i| i.state = State::Working)),
        ];
        let c = diff(&mut told, &service);
        apply(&mut window, &c.changed, &c.removed);
        for step in steps {
            step(&mut service);
            let c = diff(&mut told, &service);
            apply(&mut window, &c.changed, &c.removed);
            assert_eq!(window, service);
        }
    }

    #[test]
    fn a_change_round_trips_and_an_older_reader_ignores_what_it_lacks() {
        use crate::wire::{Message, Request};
        let m = Message::Listed { changed: vec![info(4, "x", 1)], removed: vec![2], limits: None };
        let line = serde_json::to_string(&m).unwrap();
        assert_eq!(serde_json::from_str::<Message>(&line).unwrap(), m);
        assert_eq!(serde_json::from_str::<Message>(r#"{"kind":"listed"}"#).unwrap(), Message::Listed { changed: vec![], removed: vec![], limits: None });
        assert_eq!(serde_json::from_str::<Request>(r#"{"op":"follow_sessions"}"#).unwrap(), Request::FollowSessions);
    }
}
