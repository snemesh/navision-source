// SPDX-License-Identifier: FSL-1.1-ALv2
// Copyright (c) 2026 Sergey Nemesh <snemesh@gmail.com>
//! «Скрыть неактивные сессии» of a group: every CLI session the group lists
//! among its chats (the rows with the CLI's mark — Claude Desktop's, a
//! terminal's) goes to the group's «История» at once. Its chats and tasks
//! of NovaOS stay: they are no such sessions. Nothing is erased: the note
//! over the composer says how many went, with «Вернуть», and a session put
//! away is in «История» with «Вернуть из архива» in its row's menu. A session
//! worked on again comes back by itself ([`super::Shelf::hides`]).
//!
//! No card and no checks before (until 2026-11-15 a card listed sessions
//! idle for a week, kept those with unsaved work in their folder or a
//! process of their own — an idle Claude Desktop keeps one for every
//! session it has open — and the user could not tell what its lines meant).
//! Hiding loses nothing, so it asks nothing: the menu item does it.

use crate::history::Past;
use crate::tree::{Clock, GroupId};
use crate::words::shelf as w;
use crate::BrainApp;

impl BrainApp {
    /// The CLI sessions of `group` as the sidebar has them now, not put away.
    pub fn pasts_in(&self, group: &GroupId, clock: &Clock) -> Vec<&Past> {
        let open: std::collections::HashSet<&str> = self.sessions.iter().filter_map(|s| s.agent_session.as_deref()).collect();
        self.pasts
            .list
            .iter()
            .filter(|p| !open.contains(p.id.as_str()) && !self.shelf.hides(p) && crate::history::group_of(self, p, clock).key() == group.key)
            .collect()
    }

    /// The CLI sessions `group` lists among its chats now: what «Скрыть
    /// неактивные сессии» puts away.
    pub fn listed_in(&self, group: &GroupId, clock: &Clock) -> Vec<&Past> {
        self.pasts_in(group, clock).into_iter().filter(|p| crate::history::is_listed(p)).collect()
    }

    /// How many sessions of `group` are put away.
    pub fn shelved_in(&self, group: &GroupId, clock: &Clock) -> usize {
        self.pasts.list.iter().filter(|p| self.shelf.hides(p) && crate::history::group_of(self, p, clock).key() == group.key).count()
    }

    /// «Скрыть неактивные сессии» of `group`: its listed sessions go to its
    /// «История» now; the note says how many, with «Вернуть».
    pub fn sweep(&mut self, group: &GroupId, clock: &Clock) {
        let pasts: Vec<Past> = self.listed_in(group, clock).into_iter().cloned().collect();
        if pasts.is_empty() {
            return;
        }
        self.put_away_all(&pasts);
        self.note = Some(w::put_away_done(&w::sessions(pasts.len())));
        self.shelf.undo = Some((self.note.clone().unwrap_or_default(), pasts.into_iter().map(|p| p.id).collect()));
    }
}
