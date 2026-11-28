// SPDX-License-Identifier: FSL-1.1-ALv2
// Copyright (c) 2026 Sergey Nemesh <snemesh@gmail.com>
//! The archive in the search: the closed chats whose title, folder or
//! conversation has the query stand after the open ones; ⏎ or a press
//! brings one back from the archive and shows it once the list has it
//! (2026-11-01: a closed chat could be found only by eye, in «Задачи» →
//! «Архив»). The archive is asked for when the search opens.

use super::Search;
use crate::tree::{Clock, Grouping, Side};
use crate::{BrainApp, SessionInfo};

impl Search {
    /// `lines` with the closed chats that have `q` (lower case, trimmed),
    /// each after the chats of its own group (#835: they all came at the
    /// end, under whichever group was last), or a group of its own at the
    /// end; none for an empty query, the archive is not the list.
    pub(super) fn with_archived(&self, mut lines: Vec<Side>, q: &str, grouping: &dyn Grouping, clock: &Clock) -> Vec<Side> {
        if q.is_empty() {
            return lines;
        }
        let said = self.said();
        let hit = |s: &SessionInfo| crate::title::shown(&s.title).to_lowercase().contains(q) || s.cwd.to_lowercase().contains(q) || said.contains(&s.id);
        for (i, s) in self.archive.iter().enumerate().filter(|(_, s)| hit(s)) {
            let head = grouping.group(s, clock);
            match lines.iter().position(|l| matches!(l, Side::Head(h) if *h == head)) {
                Some(at) => {
                    let end = lines[at + 1..].iter().position(|l| matches!(l, Side::Head(_))).map_or(lines.len(), |n| at + 1 + n);
                    lines.insert(end, Side::Archived(i));
                }
                None => {
                    lines.push(Side::Head(head));
                    lines.push(Side::Archived(i));
                }
            }
        }
        lines
    }
}

impl BrainApp {
    /// The closed chat of the search's line [`Side::Archived`] `i`.
    pub fn search_archived(&self, i: usize) -> Option<&SessionInfo> {
        self.search.as_ref()?.archive.get(i)
    }

    /// Closed session `id`, found by the search: back from the archive,
    /// and shown as soon as the list has it again.
    pub fn show_archived(&mut self, id: u64) {
        // It is live again, × and all: the note says it came back.
        let title = self.search.as_ref().and_then(|s| s.archive.iter().find(|a| a.id == id)).map(|a| a.title.clone());
        if let Some(title) = title {
            self.note_unarchived(&title);
        }
        self.search = None;
        self.close_tasks_page();
        self.reopen_task(id);
        self.sidebar.want_shown = Some(id);
    }

    /// Closed session `id` as the search's archive has it.
    pub(crate) fn search_archived_info(&self, id: u64) -> Option<&SessionInfo> {
        self.search.as_ref()?.archive.iter().find(|s| s.id == id)
    }

    /// Closed session `id` is gone for good: out of the search's archive.
    pub(crate) fn search_forget(&mut self, id: u64) {
        if let Some(s) = self.search.as_mut() {
            s.archive.retain(|a| a.id != id);
        }
    }

    /// The archive came: an open search keeps it.
    pub(crate) fn search_archive_read(&mut self, archive: &[SessionInfo]) {
        if let Some(s) = self.search.as_mut() {
            s.archive = archive.to_vec();
        }
    }

    /// The list came: the chat [`BrainApp::show_archived`] brought back is
    /// shown once it is in it.
    pub(crate) fn show_brought_back(&mut self) {
        let Some(id) = self.sidebar.want_shown else { return };
        if self.sessions.iter().any(|s| s.id == id) {
            self.sidebar.want_shown = None;
            self.select(id);
        }
    }
}

#[cfg(test)]
mod tests {
    use crate::tree::{Clock, Side};
    use crate::{Autonomy, BrainApp, Key, Mods, NewChat, Provider, Role, SessionInfo, State};

    fn info(id: u64, title: &str) -> SessionInfo {
        SessionInfo { goal: None, talk: false, remote: None, account: None, id, provider: Provider::CLAUDE, cwd: "/home/u".into(), model: None, autonomy: Autonomy::Ask, effort: None, profile: None, title: title.into(), state: State::Idle, agent_session: None, created: 0, updated: id as i64, plan: None, role: Role::Chat, parent: None, voice_of: None, project: None, rest: false, repeat: None, queued: Vec::new(), queue_held: false, judging: 0, snoozed: None, person_at: None, resume_at: None, legs: Vec::new(), handing: None, compaction: None, past_only: false, user_desk: None, asks: None, autopilot: false }
    }

    #[test]
    fn a_closed_chat_is_found_and_enter_brings_it_back() {
        let chat = NewChat { provider: Provider::CLAUDE, model: None, autonomy: Autonomy::Ask, cwd: "/".into(), profile: None };
        let mut a = BrainApp::new("/nonexistent/nova-brain-archived-test.sock".into(), chat, std::sync::Arc::new(|| {}));
        a.sessions = vec![info(1, "Логи nginx")];
        let clock = Clock { now_ms: 10, offset_s: 0 };
        let none = Mods::default();
        a.toggle_search();
        a.search_archive_read(&[info(7, "Программа на Rust"), info(8, "Docker")]);
        assert!(a.side(&clock).iter().all(|l| !matches!(l, Side::Archived(_))), "nothing typed: the archive is not listed");
        for c in "кальк".chars() {
            a.search_key(Key::Char(c), none, &clock);
        }
        assert_eq!(a.search_chosen(&clock), None);
        a.found("кальк".into(), vec![7]);
        assert_eq!(a.side(&clock).last(), Some(&Side::Archived(0)), "its conversation has it");
        assert_eq!(a.search_archived(0).map(|s| s.id), Some(7));
        assert_eq!(a.search_chosen(&clock), Some(7));
        a.search_key(Key::Enter, none, &clock);
        assert!(a.search.is_none());
        assert_eq!(a.current, None, "not shown until it is open again");
        a.sessions.push(info(7, "Программа на Rust"));
        a.show_brought_back();
        assert_eq!(a.current, Some(7), "shown once the list has it");
    }

    #[test]
    fn a_closed_chat_stands_in_its_own_group_not_under_the_last_one() {
        let chat = NewChat { provider: Provider::CLAUDE, model: None, autonomy: Autonomy::Ask, cwd: "/".into(), profile: None };
        let mut a = BrainApp::new("/nonexistent/nova-brain-archived-groups.sock".into(), chat, std::sync::Arc::new(|| {}));
        a.grouping = Box::new(crate::tree::ByProject { home: "/home/u".into() });
        let at = |id, title: &str, cwd: &str| SessionInfo { cwd: cwd.into(), ..info(id, title) };
        // QA is the newer: «home» is the last group, where the archive used to land.
        a.sessions = vec![at(3, "qa: архив открыт", "/home/u/projects/QA"), at(2, "home: архив открыт", "/home/u/projects/home")];
        let clock = Clock { now_ms: 10, offset_s: 0 };
        a.toggle_search();
        a.search_archive_read(&[at(7, "qa: в архиве", "/home/u/projects/QA/.nova/worktrees/s12"), at(8, "elsewhere: в архиве", "/srv/x")]);
        a.set_search("архив");
        let lines = a.side(&clock);
        let head = |l: &Side| if let Side::Head(h) = l { Some(h.title.clone()) } else { None };
        let group_of = |i: usize| lines[..i].iter().rev().find_map(head);
        let at7 = lines.iter().position(|l| *l == Side::Archived(0)).expect("found");
        let at8 = lines.iter().position(|l| *l == Side::Archived(1)).expect("found");
        assert_eq!(group_of(at7).as_deref(), Some("QA"), "{lines:?}");
        assert!(lines.iter().rev().find_map(head).as_deref() != Some("QA"), "QA is not simply last: {lines:?}");
        assert_eq!(group_of(at8).as_deref(), Some("x"), "a group of its own: {lines:?}");
    }
}
