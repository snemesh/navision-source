// SPDX-License-Identifier: FSL-1.1-ALv2
// Copyright (c) 2026 Sergey Nemesh <snemesh@gmail.com>
//! One reader's latest full snapshot. An older token, a restart or a different scope requires a full replacement.

use super::ProjectSummary;
use std::collections::BTreeMap;

#[derive(Default)]
pub struct Baseline {
    last: Option<Box<Saved>>,
}

struct Saved {
    profile: Option<String>,
    view: ProjectSummary,
}

impl Baseline {
    pub fn snapshot(&self) -> Option<&ProjectSummary> {
        self.last.as_deref().map(|s| &s.view)
    }

    /// `now` contains the facts visible on this door at its as-of time. The version changes only with those facts.
    /// `token` supplies a fresh, service-wide token, so a token from a different reader cannot select this baseline.
    pub fn read(&mut self, profile: Option<&str>, since: Option<&str>, mut now: ProjectSummary, token: impl FnOnce() -> String) -> ProjectSummary {
        let old = self.last.as_deref().filter(|s| s.profile.as_deref() == profile && s.view.dispatcher == now.dispatcher && s.view.project == now.project)
            .map(|s| &s.view);
        let same = old.filter(|v| v.name == now.name && v.board == now.board && v.works == now.works && v.notes == now.notes && v.tasks == now.tasks);
        now.version = same.map_or_else(token, |v| v.version.clone());
        now.full = true;
        // A missing board in a delta means unchanged. Losing a board therefore replaces the view.
        let base = old.filter(|v| since == Some(v.version.as_str()) && !(v.board.is_some() && now.board.is_none()));
        let reply = match base {
            None => now.clone(),
            Some(before) => {
                let mut delta = ProjectSummary { dispatcher: now.dispatcher, project: now.project.clone(), name: now.name.clone(),
                    version: now.version.clone(), as_of: now.as_of, ..Default::default() };
                if same.is_none() {
                    if now.board != before.board { delta.board.clone_from(&now.board); }
                    (delta.works, delta.removed_works) = changed(&now.works, &before.works, |w| w.id.clone());
                    (delta.notes, delta.removed_notes) = changed(&now.notes, &before.notes, |n| n.id);
                    (delta.tasks, delta.removed_tasks) = changed(&now.tasks, &before.tasks, |t| t.id);
                }
                delta
            }
        };
        if same.is_none() { self.last = Some(Box::new(Saved { profile: profile.map(str::to_string), view: now })); }
        reply
    }
}

/// Keep source order for the changed rows and return the identifiers that disappeared.
fn changed<T: PartialEq + Clone, K: Ord>(now: &[T], old: &[T], key: impl Fn(&T) -> K) -> (Vec<T>, Vec<K>) {
    let mut previous: BTreeMap<_, _> = old.iter().map(|v| (key(v), v)).collect();
    let rows = now.iter().filter(|v| previous.remove(&key(v)) != Some(*v)).cloned().collect();
    (rows, previous.into_keys().collect())
}

#[cfg(test)]
mod tests {
    use super::*;
    use crate::project_summary::{Header, Task};

    #[test]
    fn reads_keep_the_version_across_clock_ticks_and_change_it_for_journal_updates_without_board_edits() {
        let mut base = Baseline::default();
        let view = ProjectSummary { dispatcher: 2, board: Some(Header::default()), as_of: 100,
            tasks: vec![Task { id: 3, journal_seq: 7, ..Default::default() }, Task { id: 4, ..Default::default() }], ..Default::default() };
        let snap = base.read(None, None, view.clone(), || "first".into());
        assert!(snap.full);
        let mut view = ProjectSummary { as_of: 110, ..view };
        let same = base.read(None, Some("first"), view.clone(), || panic!("the clock alone is no change"));
        assert!(!same.full && same.tasks.is_empty() && same.board.is_none());
        assert_eq!((same.version.as_str(), same.as_of), ("first", 110));
        view.tasks.pop();
        view.tasks[0].journal_seq += 1;
        let delta = base.read(None, Some("first"), view.clone(), || "next".into());
        assert!(!delta.full && delta.board.is_none());
        assert_eq!((delta.tasks[0].journal_seq, delta.removed_tasks.as_slice()), (8, &[4][..]));
        assert!(base.read(None, Some("first"), view.clone(), || panic!("stale token, same facts")).full);
        assert!(base.read(Some("other"), Some("next"), view, || "other reader".into()).full);
    }
}
