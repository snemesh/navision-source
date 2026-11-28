// SPDX-License-Identifier: FSL-1.1-ALv2
// Copyright (c) 2026 Sergey Nemesh <snemesh@gmail.com>
//! The agent's plan as the window shows it: the latest [`Event::Plan`] of
//! each turn (a checklist at the turn's top) and how far a session's plan
//! has got (the sidebar's «3/7»).

use crate::{BrainApp, Entry, Event, Item, PlanItem, Progress, SessionInfo};

/// The latest plan of each turn of `transcript`: the index of the user
/// message that starts the turn, and the plan. Plans before the first
/// message start no turn and are left out.
pub fn turn_plans(transcript: &[Entry]) -> Vec<(usize, &[PlanItem])> {
    let mut out: Vec<(usize, &[PlanItem])> = Vec::new();
    let mut turn = None;
    for (i, e) in transcript.iter().enumerate() {
        match &e.item {
            Item::User { .. } => turn = Some(i),
            Item::Agent { event: Event::Plan { items } } => {
                let Some(t) = turn else { continue };
                match out.last_mut() {
                    Some(last) if last.0 == t => last.1 = items,
                    _ => out.push((t, items)),
                }
            }
            _ => {}
        }
    }
    out
}

impl BrainApp {
    /// The latest plan of the shown session.
    pub fn plan(&self) -> Option<&[PlanItem]> {
        self.transcript.iter().rev().find_map(|e| match &e.item {
            Item::Agent { event: Event::Plan { items } } => Some(items.as_slice()),
            _ => None,
        })
    }

    /// How far `session`'s plan has got: the shown one's from its
    /// transcript (live), others' as the service lists them.
    pub fn progress(&self, session: &SessionInfo) -> Option<Progress> {
        if self.current == Some(session.id) {
            if let Some(items) = self.plan() {
                return Some(Progress::of(items));
            }
        }
        session.plan.filter(|p| p.total > 0)
    }
}

#[cfg(test)]
mod tests {
    use super::*;
    use crate::{PlanStatus, Provider};

    fn plan(seq: u64, done: usize, total: usize) -> Entry {
        let items = (0..total).map(|i| PlanItem { text: format!("шаг {i}"), status: if i < done { PlanStatus::Done } else { PlanStatus::Pending } }).collect();
        Entry { seq, at: 0, item: Item::Agent { event: Event::Plan { items } } }
    }

    #[test]
    fn each_turn_shows_its_latest_plan() {
        let user = |seq| Entry { seq, at: 0, item: Item::user("go") };
        let t = vec![plan(1, 0, 1), user(2), plan(3, 0, 2), plan(4, 1, 2), user(5), user(6), plan(7, 3, 3)];
        let plans: Vec<(usize, usize)> = turn_plans(&t).iter().map(|(i, items)| (*i, items.len())).collect();
        assert_eq!(plans, [(1, 2), (5, 3)], "the second plan of a turn replaces its first; the turn at 4 has none");
        assert_eq!(Progress::of(turn_plans(&t)[0].1), Progress { done: 1, total: 2 });
    }

    #[test]
    fn the_shown_session_counts_its_transcript_and_others_the_list() {
        let chat = crate::NewChat { provider: Provider::CLAUDE, model: None, autonomy: crate::Autonomy::Ask, cwd: "/".into(), profile: None };
        let mut a = BrainApp::new("/nonexistent/nova-brain-plan.sock".into(), chat, std::sync::Arc::new(|| {}));
        let info = |id, plan| SessionInfo { goal: None, talk: false, remote: None, account: None, id, provider: Provider::CLAUDE, cwd: "/".into(), model: None, autonomy: crate::Autonomy::Ask, effort: None, profile: None, title: String::new(), state: crate::State::Idle, agent_session: None, created: 0, updated: 0, plan, role: Default::default(), parent: None, voice_of: None, project: None, rest: false, repeat: None, queued: Vec::new(), queue_held: false, judging: 0, snoozed: None, person_at: None, resume_at: None, legs: Vec::new(), handing: None, compaction: None, past_only: false, user_desk: None, asks: None, autopilot: false };
        a.current = Some(1);
        a.transcript.push(plan(1, 2, 5));
        assert_eq!(a.progress(&info(1, Some(Progress { done: 0, total: 5 }))), Some(Progress { done: 2, total: 5 }), "live");
        assert_eq!(a.progress(&info(2, Some(Progress { done: 3, total: 7 }))), Some(Progress { done: 3, total: 7 }));
        assert_eq!(a.progress(&info(3, Some(Progress { done: 0, total: 0 }))), None, "an empty plan shows nothing");
    }
}
