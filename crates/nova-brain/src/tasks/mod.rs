// SPDX-License-Identifier: FSL-1.1-ALv2
// Copyright (c) 2026 Sergey Nemesh <snemesh@gmail.com>
//! «Задачи»: the page in place of the chat that shows all the agents'
//! work at once, as Claude Code's agent view — the dispatchers' tasks and
//! the user's own chats, on any model: what waits for the user, what
//! works, what is done, what was archived — and answers, stops, archives
//! or brings back a task without opening it. What it lists is [`board`].
//!
//! The line under a task's name comes from its brief (`Request::Brief`,
//! the one the dispatcher reads). Briefs are asked only while the page is
//! open, one at a time per task, and again only when the list says the
//! task changed: nothing is read on a timer, and closing the page lets
//! them go. The archive (`Request::Archive`) is read when the page opens
//! and again only when a session left or came back to the list.

pub mod board;
mod nest;

use crate::io::Req;
use crate::BrainApp;
use nova_agent::wire::{Request, Role, SessionInfo};
use nova_agent::{Brief, Decision};
use std::collections::HashMap;

/// The page's state in the app.
#[derive(Debug, Default)]
pub struct TasksPage {
    pub open: bool,
    pub filter: board::Filter,
    /// How far the page is scrolled down, px: a list taller than the window
    /// scrolls (#2152). Back to the top each time the page or a group is shown.
    pub scroll: f32,
    /// Each task's brief (`None`: the service did not give it), with the
    /// `updated` of the list it was asked at.
    briefs: HashMap<u64, (i64, Option<Brief>)>,
    /// Asked and not answered yet, with the `updated` asked at.
    asked: HashMap<u64, i64>,
    /// Approvals answered here (and their task's id), before the task's
    /// next brief says so.
    answered: HashMap<String, u64>,
    /// The closed sessions as last read.
    pub archive: Vec<SessionInfo>,
    /// The open sessions' ids when the archive was asked for (sorted):
    /// asked again only when they change.
    archive_of: Option<Vec<u64>>,
}

impl TasksPage {
    /// Session `id`'s brief, once read.
    pub fn brief(&self, id: u64) -> Option<&Brief> {
        self.briefs.get(&id).and_then(|(_, b)| b.as_ref())
    }

    /// Approval `id` was answered here.
    pub fn answered(&self, approval: &str) -> bool {
        self.answered.contains_key(approval)
    }

    /// The briefs to ask for now, for `sessions` as listed as of `now`
    /// (Unix ms): the dispatchers' and the work's on the page that changed
    /// since theirs was read,
    /// none twice at a time. What left the list is let go.
    fn wanted(&mut self, sessions: &[SessionInfo], now: i64) -> Vec<(u64, i64)> {
        let shown: Vec<&SessionInfo> = sessions.iter().filter(|s| s.role == Role::Dispatcher || board::listed(s, now)).collect();
        self.briefs.retain(|id, _| shown.iter().any(|s| s.id == *id));
        let mut want = Vec::new();
        for s in shown {
            let read = self.briefs.get(&s.id).map(|(at, _)| *at);
            if read != Some(s.updated) && !self.asked.contains_key(&s.id) {
                want.push((s.id, s.updated));
            }
        }
        for (id, at) in &want {
            self.asked.insert(*id, *at);
        }
        want
    }

    /// The brief of `id` came (`None`: the service did not give it).
    fn briefed(&mut self, id: u64, brief: Option<Brief>) {
        let Some(at) = self.asked.remove(&id) else { return };
        if let Some(brief) = &brief {
            // What no longer waits needs no hiding: the service took the answer.
            self.answered.retain(|a, task| *task != id || brief.pending.iter().any(|w| w.id == *a));
        }
        // Without one, not asked again until the task changes once more.
        self.briefs.insert(id, (at, brief));
    }

    /// Whether to ask for the archive with `sessions` open: when they are
    /// not those it was last asked with.
    fn archive_wanted(&mut self, sessions: &[SessionInfo]) -> bool {
        let mut ids: Vec<u64> = sessions.iter().map(|s| s.id).collect();
        ids.sort_unstable();
        if self.archive_of.as_ref() == Some(&ids) {
            return false;
        }
        self.archive_of = Some(ids);
        true
    }
}

/// Now, in Unix ms.
fn now_ms() -> i64 {
    std::time::SystemTime::now().duration_since(std::time::UNIX_EPOCH).map_or(0, |d| d.as_millis() as i64)
}

impl BrainApp {
    /// «Задачи»: show the page in place of the chat.
    pub fn open_tasks_page(&mut self) {
        self.profiles.hide();
        self.projects.close();
        self.close_kit();
        self.tasks.open = true;
        self.ask_briefs();
    }

    /// Back to the chat; the briefs are let go.
    pub fn close_tasks_page(&mut self) {
        self.tasks = TasksPage { filter: self.tasks.filter, ..TasksPage::default() };
    }

    /// The page is shown (the sidebar marks its entry).
    pub fn tasks_page_open(&self) -> bool {
        self.tasks.open
    }

    /// The page's rows as the list, the archive and the briefs say as of
    /// `now` (Unix ms).
    pub fn task_rows(&self, now: i64) -> Vec<board::Row<'_>> {
        board::rows(&self.sessions, &self.tasks.archive, now, |id| self.tasks.brief(id))
    }

    /// Open task `id`'s conversation.
    pub fn open_task(&mut self, id: u64) {
        self.close_tasks_page();
        self.select(id);
    }

    /// Answer task `id`'s approval from the page.
    pub fn answer_task(&mut self, id: u64, approval: &str, decision: Decision) {
        self.tasks.answered.insert(approval.to_string(), id);
        self.ask(Req::Answer { id, approval: approval.to_string(), decision });
    }

    /// Stop task `id`'s turn.
    pub fn stop_task(&mut self, id: u64) {
        self.ask(Req::Interrupt { id });
    }

    /// Archive task `id`: its agent stops, its journal stays; work in its
    /// tree is asked about first ([`crate::archive_work`]).
    pub fn archive_task(&mut self, id: u64) {
        self.close(id);
    }

    /// Bring archived session `id` back to the list.
    pub fn reopen_task(&mut self, id: u64) {
        // Out of the archive at once: the list brings it back as it comes.
        self.tasks.archive.retain(|s| s.id != id);
        self.ask(Req::Plain(Request::reopen(id)));
    }

    /// The archive came (`None`: the service did not give it).
    pub(crate) fn archive_read(&mut self, archive: Option<Vec<SessionInfo>>) {
        let archive = archive.unwrap_or_default();
        self.search_archive_read(&archive);
        if self.tasks.open {
            self.tasks.archive = archive;
        }
    }

    /// Dispatcher `id` follows its tasks (`rest` false) or rests.
    pub fn rest_of(&mut self, id: u64, rest: bool) {
        if let Some(s) = self.sessions.iter_mut().find(|s| s.id == id) {
            s.rest = rest;
        }
        self.ask(Req::Plain(Request::Rest { id, rest }));
    }

    /// Ask for the briefs the page lacks, and the archive when sessions
    /// came or went; nothing while it is closed.
    pub(crate) fn ask_briefs(&mut self) {
        if !self.tasks.open {
            return;
        }
        for (id, _) in self.tasks.wanted(&self.sessions, now_ms()) {
            self.ask(Req::Brief { id });
        }
        if self.tasks.archive_wanted(&self.sessions) {
            self.ask(Req::Archive);
        }
    }

    /// Session `id`'s brief came: keep it, and ask again if the task
    /// changed meanwhile.
    pub(crate) fn task_briefed(&mut self, id: u64, brief: Option<Brief>) {
        // The sidebar's ask, of a chat done unwatched ([`crate::tree::Unseen`]).
        self.sidebar.unseen.briefed(id, brief.as_ref());
        // A waiting task's card in its parent's chat ([`crate::task_cards`]).
        self.task_card_briefed(id, brief.as_ref());
        if !self.tasks.open {
            return;
        }
        self.tasks.briefed(id, brief);
        self.ask_briefs();
    }
}

#[cfg(test)]
mod tests {
    use super::*;
    use nova_agent::wire::State;
    use nova_agent::{Provider, Waiting};

    fn info(id: u64, parent: Option<u64>, updated: i64) -> SessionInfo {
        SessionInfo { goal: None, talk: false,
            remote: None,
            account: None,
            id,
            provider: Provider::CLAUDE,
            cwd: "/".into(),
            model: None,
            autonomy: Default::default(),
            effort: None,
            profile: None,
            title: String::new(),
            state: State::Idle,
            agent_session: None,
            created: 0,
            updated,
            plan: None,
            role: if id == 1 { Role::Dispatcher } else { Role::Chat },
            parent, voice_of: None,
            project: None,
            rest: false,
            repeat: None,
            resume_at: None,
            queued: Vec::new(),
            queue_held: false, judging: 0,
            snoozed: None, person_at: None,
            legs: Vec::new(),
            handing: None, compaction: None, past_only: false, user_desk: None, asks: None, autopilot: false,
        }
    }

    fn brief(id: u64, pending: &[&str]) -> Brief {
        let pending = pending.iter().map(|p| Waiting { id: p.to_string(), what: "$ x".into(), reason: None, asked: String::new(), tool: None }).collect();
        let (title, text, last) = (String::new(), String::new(), String::new());
        let (error, resume_at, asks) = (None, None, None);
        let (earlier, text_cut) = (String::new(), false);
        let (stopped, queued) = (false, false);
        Brief { goal: None, id, title, state: State::Waiting, plan: Vec::new(), text, text_cut, earlier, pending, error, stopped, stalled: false, last, queued, resume_at, asks, shots: vec![], shot_count: 0 }
    }

    #[test]
    fn briefs_are_asked_once_and_again_only_when_the_task_changed() {
        let mut page = TasksPage::default();
        let now = 10 * board::RECENT_MS;
        let mut list = vec![info(1, None, 5), info(2, Some(1), now - 7), info(3, None, now - 9), info(4, None, 9)];
        assert_eq!(page.wanted(&list, now), [(1, 5), (2, now - 7), (3, now - 9)], "the dispatcher, its task and a chat of today, not an old chat");
        assert_eq!(page.wanted(&list, now), [], "asked already");
        page.briefed(2, Some(brief(2, &[])));
        page.briefed(1, None);
        page.briefed(3, None);
        assert_eq!(page.wanted(&list, now), [], "nothing changed");
        list[1].updated = now - 6;
        assert_eq!(page.wanted(&list, now), [(2, now - 6)]);
        list.remove(1);
        page.briefed(2, Some(brief(2, &[])));
        page.wanted(&list, now);
        assert!(page.brief(2).is_none(), "a task gone from the list is let go");
    }

    #[test]
    fn an_answer_given_here_holds_until_a_newer_brief() {
        let mut page = TasksPage::default();
        let list = vec![info(1, None, 0), info(2, Some(1), 1)];
        page.wanted(&list, 0);
        page.briefed(2, Some(brief(2, &["a1"])));
        page.answered.insert("a1".into(), 2);
        page.answered.insert("b1".into(), 9);
        let mut list = list;
        list[1].updated = 2;
        page.wanted(&list, 0);
        // The service had not taken the answer yet when it briefed.
        page.briefed(2, Some(brief(2, &["a1"])));
        assert!(page.answered("a1"), "still waits in a brief that had it before");
        list[1].updated = 3;
        page.wanted(&list, 0);
        page.briefed(2, Some(brief(2, &[])));
        assert!(!page.answered("a1"), "gone from the brief: nothing to hide");
        assert!(page.answered("b1"), "another task's answer is its own brief's to clear");
    }

    #[test]
    fn the_archive_is_asked_again_only_when_sessions_come_or_go() {
        let mut page = TasksPage::default();
        let mut list = vec![info(1, None, 0), info(2, Some(1), 1)];
        assert!(page.archive_wanted(&list));
        list[1].updated = 9;
        assert!(!page.archive_wanted(&list), "a task that changed is no news to the archive");
        list.remove(1);
        assert!(page.archive_wanted(&list), "one closed");
        list.push(info(2, Some(1), 1));
        assert!(page.archive_wanted(&list), "one back");
    }
}
