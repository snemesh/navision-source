// SPDX-License-Identifier: FSL-1.1-ALv2
// Copyright (c) 2026 Sergey Nemesh <snemesh@gmail.com>
//! What the sidebar has folded: a group of chats by its head's key, the
//! dispatcher's tasks by its id ([`Fold`]), and the sidebar's lines with
//! the folded rows left out ([`Folds::apply`]). A search shows all it finds,
//! folded or not: the caller applies the folds only without a query.

use super::{GroupId, Side, SideRow};
use std::collections::HashSet;

/// Something the sidebar can fold.
#[derive(Debug, Clone, PartialEq, Eq, Hash)]
pub enum Fold {
    /// A group's rows, by [`super::Group::key`]: a project keeps its fold
    /// while its chats come and go, and two groups of one title are two (#1133).
    Group(GroupId),
    /// A dispatcher's tasks, by its session id.
    Tasks(u64),
    /// A group's sessions of the CLIs' own (`crate::history`), by the
    /// group's key. Shut by default: here being in the set means open.
    History(GroupId),
    /// «Архив»: the archived groups' heads. Shut by default: here being in
    /// the set means open.
    Hidden,
}

/// The folded ones; everything is open by default.
#[derive(Debug, Default, Clone)]
pub struct Folds(HashSet<Fold>);

impl Folds {
    pub fn is_folded(&self, f: &Fold) -> bool {
        self.0.contains(f)
    }

    /// Fold it, or open it if it is folded.
    pub fn toggle(&mut self, f: Fold) {
        if !self.0.remove(&f) {
            self.0.insert(f);
        }
    }

    /// Open it if it is folded.
    pub fn open(&mut self, f: &Fold) {
        self.0.remove(f);
    }

    /// `lines` without the rows of folded groups and the tasks of folded
    /// dispatchers; the heads stay, to open them again. `id` names the
    /// session of a row.
    pub fn apply(&self, lines: Vec<Side>, id: impl Fn(SideRow) -> u64) -> Vec<Side> {
        if self.0.is_empty() {
            return lines;
        }
        let mut group_folded = false;
        let mut tasks_folded = false;
        lines
            .into_iter()
            .filter(|line| match line {
                Side::Head(g) => {
                    group_folded = self.is_folded(&Fold::Group(g.id()));
                    true
                }
                Side::Pasts { .. } | Side::Past(_) | Side::Cloud(_) => !group_folded,
                Side::Hidden { .. } | Side::HiddenHead(_) | Side::Archived(_) => true,
                Side::Row(r) if r.task => !tasks_folded && !group_folded,
                Side::Row(r) => {
                    tasks_folded = self.is_folded(&Fold::Tasks(id(*r)));
                    !group_folded
                }
            })
            .collect()
    }
}

#[cfg(test)]
mod tests {
    use super::*;
    use crate::tree::Group;

    fn row(index: usize, task: bool) -> Side {
        Side::Row(SideRow { index, task })
    }

    fn head(title: &str) -> Side {
        Side::Head(Group { title: title.into(), detail: String::new(), project: None, remote: false })
    }

    #[test]
    fn a_folded_group_keeps_its_head_and_hides_its_rows() {
        let lines = vec![row(0, false), row(1, true), row(2, true), head("NovaOS"), row(3, false), row(4, false), head("web"), row(5, false)];
        let nova = crate::tree::titled(&lines, "NovaOS");
        let mut f = Folds::default();
        assert_eq!(f.apply(lines.clone(), |r| r.index as u64), lines, "all open at first");
        f.toggle(Fold::Group(nova.clone()));
        assert_eq!(f.apply(lines.clone(), |r| r.index as u64), [row(0, false), row(1, true), row(2, true), head("NovaOS"), head("web"), row(5, false)]);
        f.toggle(Fold::Tasks(0));
        assert_eq!(f.apply(lines.clone(), |r| r.index as u64), [row(0, false), head("NovaOS"), head("web"), row(5, false)], "the dispatcher stays, its tasks go");
        f.toggle(Fold::Group(nova.clone()));
        assert!(!f.is_folded(&Fold::Group(nova.clone())), "a second press opens it");
        assert_eq!(f.apply(lines, |r| r.index as u64).len(), 6);
    }

    #[test]
    fn folding_one_dispatcher_leaves_another_s_tasks() {
        let lines = vec![row(0, false), row(1, true), row(2, false), row(3, true)];
        let mut f = Folds::default();
        f.toggle(Fold::Tasks(10));
        let ids = [10, 11, 20, 21];
        assert_eq!(f.apply(lines, |r| ids[r.index]), [row(0, false), row(2, false), row(3, true)], "only the tasks of session 10");
    }
}
