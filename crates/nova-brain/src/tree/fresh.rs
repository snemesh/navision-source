// SPDX-License-Identifier: FSL-1.1-ALv2
// Copyright (c) 2026 Sergey Nemesh <snemesh@gmail.com>
//! Sessions done since the user last looked, as Claude Code's green check:
//! one that was working or waiting and has stopped while another chat was
//! shown is «готово» until it is opened ([`Unseen`]) — or «не получилось»
//! when its latest turn went wrong (its brief says why, asked once when
//! it stops). A chat back from «Отложено» by itself is «вернулся» until it
//! is opened, as a snoozed letter comes back unread. Only the sessions of
//! the latest list are kept, so the sets are never larger than the list.

use nova_agent::wire::{SessionInfo, State};
use nova_agent::Brief;
use std::collections::HashSet;

#[derive(Debug, Default, Clone)]
pub struct Unseen {
    done: HashSet<u64>,
    /// Of those, the ones whose turn went wrong.
    failed: HashSet<u64>,
    /// Their briefs asked and not come yet.
    asking: HashSet<u64>,
    /// Back from «Отложено» while not shown (#881).
    back: HashSet<u64>,
}

fn busy(s: State) -> bool {
    matches!(s, State::Working | State::Waiting)
}

impl Unseen {
    /// Whether session `id` finished with no one looking.
    pub fn has(&self, id: u64) -> bool {
        self.done.contains(&id)
    }

    /// Whether it finished so with its latest turn gone wrong.
    pub fn failed(&self, id: u64) -> bool {
        self.failed.contains(&id)
    }

    /// Whether session `id` came back from «Отложено» with no one looking.
    pub fn back(&self, id: u64) -> bool {
        self.back.contains(&id)
    }

    /// Session `id` is shown: it is seen.
    pub fn seen(&mut self, id: u64) {
        self.done.remove(&id);
        self.failed.remove(&id);
        self.back.remove(&id);
    }

    /// A new list `new` came after `old`, with `current` shown: the
    /// sessions that stopped are done, those busy again or gone are not.
    /// The ones done just now, whose briefs to ask for.
    pub fn listed(&mut self, old: &[SessionInfo], new: &[SessionInfo], current: Option<u64>) -> Vec<u64> {
        let mut stopped = Vec::new();
        for s in new {
            let was = old.iter().find(|o| o.id == s.id);
            // Back by its time (or needing the user): «Вернуть сейчас» cleared it here before the list came.
            if was.is_some_and(|o| o.snoozed.is_some()) && s.snoozed.is_none() && current != Some(s.id) {
                self.back.insert(s.id);
            }
            let was_busy = was.is_some_and(|o| busy(o.state));
            if busy(s.state) {
                self.done.remove(&s.id);
                self.failed.remove(&s.id);
            } else if was_busy && current != Some(s.id) {
                self.done.insert(s.id);
                if self.asking.insert(s.id) {
                    stopped.push(s.id);
                }
            }
        }
        let kept = |id: &u64| new.iter().any(|s| s.id == *id) && current != Some(*id);
        self.done.retain(kept);
        self.back.retain(kept);
        self.failed.retain(|id| self.done.contains(id));
        stopped
    }

    /// The brief of a session done came (`None`: none given). False when
    /// it was not asked for here.
    pub fn briefed(&mut self, id: u64, brief: Option<&Brief>) -> bool {
        if !self.asking.remove(&id) {
            return false;
        }
        if self.done.contains(&id) && brief.is_some_and(|b| b.error.is_some()) {
            self.failed.insert(id);
        }
        true
    }
}

#[cfg(test)]
mod tests {
    use super::*;
    use nova_agent::wire::Role;
    use nova_agent::{Autonomy, Provider};

    fn s(id: u64, state: State) -> SessionInfo {
        SessionInfo { goal: None, talk: false, remote: None, account: None, id, provider: Provider::CLAUDE, cwd: "/".into(), model: None, autonomy: Autonomy::Ask, effort: None, profile: None, title: String::new(), state, agent_session: None, created: 0, updated: 0, plan: None, role: Role::Chat, parent: None, voice_of: None, project: None, rest: false, repeat: None, queued: Vec::new(), queue_held: false, judging: 0, snoozed: None, person_at: None, resume_at: None, legs: Vec::new(), handing: None, compaction: None, past_only: false, user_desk: None, asks: None, autopilot: false }
    }

    #[test]
    fn a_chat_that_stops_unwatched_is_done_until_opened() {
        let mut u = Unseen::default();
        let before = [s(1, State::Working), s(2, State::Waiting), s(3, State::Idle), s(4, State::Working)];
        u.listed(&[], &before, None);
        assert!(!(1..=4).any(|id| u.has(id)), "the first list: nothing stopped yet");
        let after = [s(1, State::Idle), s(2, State::Asleep), s(3, State::Idle), s(4, State::Idle)];
        u.listed(&before, &after, Some(4));
        assert!(u.has(1) && u.has(2), "stopped while another was shown");
        assert!(!u.has(3), "was idle already");
        assert!(!u.has(4), "the user watched it stop");
        u.seen(1);
        assert!(!u.has(1));
        let again = [s(2, State::Working)];
        u.listed(&after, &again, None);
        assert!(!u.has(2), "busy again");
        u.listed(&again, &[s(2, State::Idle)], None);
        assert!(u.has(2));
        u.listed(&[s(2, State::Idle)], &[], None);
        assert!(!u.has(2), "closed: forgotten");
    }

    #[test]
    fn a_chat_back_from_snooze_says_so_until_opened() {
        let mut u = Unseen::default();
        let away = |id| SessionInfo { snoozed: Some(5), ..s(id, State::Idle) };
        let before = [away(1), away(2), away(3)];
        u.listed(&[], &before, None);
        u.listed(&before, &[s(1, State::Idle), s(2, State::Idle), away(3)], Some(2));
        assert!(u.back(1), "back by its time while another chat was shown");
        assert!(!u.back(2), "the user is looking at it");
        assert!(!u.back(3), "still away");
        u.seen(1);
        assert!(!u.back(1), "opened");
    }

    #[test]
    fn a_chat_whose_turn_went_wrong_says_so_until_opened() {
        let mut u = Unseen::default();
        let (busy, stopped) = ([s(1, State::Working), s(2, State::Working)], [s(1, State::Idle), s(2, State::Asleep)]);
        assert_eq!(u.listed(&[], &busy, None), Vec::<u64>::new());
        assert_eq!(u.listed(&busy, &stopped, None), [1, 2], "their briefs asked");
        let brief = |id, error: Option<&str>| Brief { goal: None, shots: vec![], shot_count: 0, stalled: false,
            id,
            title: String::new(),
            state: State::Idle,
            plan: Vec::new(),
            text: String::new(),
            text_cut: false,
            earlier: String::new(),
            pending: Vec::new(),
            error: error.map(Into::into),
            stopped: false,
            last: String::new(),
            queued: false,
            resume_at: None,
            asks: None,
        };
        assert!(u.briefed(1, Some(&brief(1, None))));
        assert!(u.briefed(2, Some(&brief(2, Some("API Error: 529")))));
        assert!(!u.briefed(3, None), "not asked here: the tasks page's");
        assert!(u.has(1) && !u.failed(1), "done well");
        assert!(u.has(2) && u.failed(2), "went wrong");
        assert!(u.listed(&stopped, &stopped, None).is_empty(), "asked once");
        u.seen(2);
        assert!(!u.failed(2));
    }
}
