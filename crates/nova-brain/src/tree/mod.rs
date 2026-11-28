// SPDX-License-Identifier: FSL-1.1-ALv2
// Copyright (c) 2026 Sergey Nemesh <snemesh@gmail.com>
//! The sidebar's sessions in the order they are shown ([`list`]): the
//! system's dispatcher first with the tasks it started under it, then the
//! chats in groups — by project as Claude Code's, or by day: a [`Grouping`]
//! ([`group`]) — the latest first within a group; a project's dispatcher
//! heads its project's group. A session's subtasks stand under it, depth
//! first (`docs/system-brain/subtasks.md`); one whose parent is not in the
//! list is shown as a chat. The groups go by their newest chat's start, so
//! they keep their places while the chats in them work. A search query keeps the sessions whose title or
//! folder has it ([`side_list`]). What is folded is [`fold`]'s, which
//! sessions finished unwatched [`fresh`]'s, the user's order and hidden
//! groups [`arrange`]'s: the sidebar's own state.

pub mod arrange;
mod fold;
mod fresh;
mod group;
mod list;
mod projects;

pub use arrange::Arrange;
pub use fold::{Fold, Folds};
pub use fresh::Unseen;
pub use group::{system, ByDay, ByProject, Group, GroupId, Grouping};
pub use list::{at_home, nested, side_found, side_list, side_rows, under};
pub use projects::{ByProjects, Known};

use nova_agent::wire::{SessionInfo, State};

/// One row of the sidebar: `index` into the sessions, and whether it is a
/// task shown under its dispatcher.
#[derive(Debug, Clone, Copy, PartialEq, Eq)]
pub struct SideRow {
    pub index: usize,
    pub task: bool,
}

/// A line of the sidebar: a group's head or a session's row; in a group,
/// after its chats, the line that opens the CLIs' own sessions of that
/// project and their rows (`crate::history`).
#[derive(Debug, Clone, PartialEq, Eq)]
pub enum Side {
    Head(Group),
    Row(SideRow),
    /// «История · N» of this group: N sessions, `open`.
    Pasts { group: GroupId, count: usize, open: bool },
    /// A CLI's own session, by index into the history's list.
    Past(usize),
    /// A cloud session started here, by its key (`crate::cloud`).
    Cloud(u64),
    /// «Архив · N» at the end: `count` groups the user archived, `open`
    /// (their heads shown), `waiting`: a session in one waits for the user.
    Hidden { count: usize, open: bool, waiting: bool },
    /// An archived group's head, under an open «Архив».
    HiddenHead(Group),
    /// A closed chat the search found, by index into its archive
    /// (`crate::search`): a press brings it back and shows it.
    Archived(usize),
}

/// The id of the group of `title` among `lines`' heads (the first such):
/// tests name groups as the user sees them.
#[cfg(test)]
pub(crate) fn titled(lines: &[Side], title: &str) -> GroupId {
    lines.iter().find_map(|l| match l {
        Side::Head(h) | Side::HiddenHead(h) if h.title == title => Some(h.id()),
        _ => None,
    }).unwrap_or_else(|| panic!("no head {title} in {lines:?}"))
}

/// When it is: now (Unix ms) and the local time's offset from UTC (s).
#[derive(Debug, Clone, Copy, PartialEq, Eq)]
pub struct Clock {
    pub now_ms: i64,
    pub offset_s: i64,
}

impl Clock {
    /// The local day (days since 1970) of `ms`.
    pub fn day(&self, ms: i64) -> i64 {
        (ms.div_euclid(1000) + self.offset_s).div_euclid(86_400)
    }

    /// How many local days ago `ms` was.
    pub fn days_ago(&self, ms: i64) -> i64 {
        self.day(self.now_ms) - self.day(ms)
    }
}

/// What the sidebar keeps of its own between lists.
#[derive(Debug, Default)]
pub struct Sidebar {
    pub folds: Folds,
    pub unseen: Unseen,
    /// «Задачи» was pressed with no dispatcher yet: show it
    /// once the service has started it.
    pub want_dispatcher: bool,
    /// A chat brought back from the archive by the search: show it once
    /// the list has it.
    pub want_shown: Option<u64>,
    /// The user's order of the groups and the hidden ones ([`arrange`]).
    pub arrange: Arrange,
    /// The group whose head is being dragged to another place.
    pub dragging: Option<GroupId>,
    /// Where `arrange` is kept.
    pub keeper: arrange::store::Keeper,
    /// The chat whose name is being typed («Переименовать», [`crate::rename`]).
    pub renaming: Option<crate::rename::Renaming>,
    /// «Отложить → Своё время…» being typed ([`crate::snooze`]).
    pub snoozing: Option<crate::snooze::Custom>,
    /// The place a press on a head chose for new chats ([`crate::aim`]).
    pub aim: Option<crate::aim::Place>,
}

/// How the dispatcher's tasks go, for its row: how many, working, waiting.
#[derive(Debug, Clone, Copy, PartialEq, Eq, Default)]
pub struct Tasks {
    pub total: usize,
    pub working: usize,
    pub waiting: usize,
}

pub fn tasks_of(sessions: &[SessionInfo], dispatcher: u64) -> Tasks {
    sessions.iter().filter(|s| s.parent == Some(dispatcher)).fold(Tasks::default(), |mut t, s| {
        t.total += 1;
        match s.state {
            _ if s.waits_for_user() => t.waiting += 1,
            State::Working => t.working += 1,
            _ => {}
        }
        t
    })
}

impl Tasks {
    /// «3 задачи · 1 ждёт», «2 задачи · 2 в работе»: what needs the user
    /// first; empty without tasks.
    pub fn label(&self) -> String {
        if self.total == 0 {
            return String::new();
        }
        let tasks = crate::words::tasks::tasks(self.total);
        match (self.waiting, self.working) {
            (0, 0) => tasks,
            (0, working) => crate::words::tasks::tasks_working(&tasks, working),
            (waiting, _) => crate::words::tasks::tasks_waiting(&tasks, waiting),
        }
    }

    /// The label for a narrow row, from the fullest to the barest: «3 · 1»
    /// (tasks · what needs the user or is at work), then that one number;
    /// empty without tasks.
    pub fn shorter(&self) -> Vec<String> {
        if self.total == 0 {
            return Vec::new();
        }
        let hot = if self.waiting > 0 { self.waiting } else { self.working };
        match hot {
            0 => vec![self.total.to_string()],
            n => vec![format!("{} · {n}", self.total), n.to_string()],
        }
    }
}

#[cfg(test)]
mod tests {
    use super::*;
    use nova_agent::wire::Role;
    use nova_agent::{Autonomy, Provider};

    pub(super) fn s(id: u64, role: Role, parent: Option<u64>, state: State) -> SessionInfo {
        SessionInfo { goal: None, talk: false, remote: None, account: None, id, provider: Provider::CLAUDE, cwd: "/".into(), model: None, autonomy: Autonomy::Ask, effort: None, profile: None, title: format!("{id}"), state, agent_session: None, created: 0, updated: 0, plan: None, role, parent, voice_of: None, project: None, rest: false, repeat: None, queued: Vec::new(), queue_held: false, judging: 0, snoozed: None, person_at: None, resume_at: None, legs: Vec::new(), handing: None, compaction: None, past_only: false, user_desk: None, asks: None, autopilot: false }
    }

    #[test]
    fn a_dispatcher_counts_its_tasks() {
        let sessions = [
            s(1, Role::Chat, None, State::Idle),
            s(5, Role::Chat, Some(3), State::Working),
            s(3, Role::Dispatcher, None, State::Idle),
            s(6, Role::Chat, Some(3), State::Waiting),
        ];
        let t = tasks_of(&sessions, 3);
        assert_eq!(t, Tasks { total: 2, working: 1, waiting: 1 });
        assert_eq!(t.label(), "2 задачи · 1 ждёт", "what needs the user first");
        assert_eq!(Tasks { total: 5, working: 2, waiting: 0 }.label(), "5 задач · 2 в работе");
        assert_eq!(Tasks { total: 1, working: 0, waiting: 0 }.label(), "1 задача");
        assert_eq!(tasks_of(&sessions, 1).label(), "");
        // A question its turn ended with in words waits as a card does (#1280).
        let asked = [s(3, Role::Dispatcher, None, State::Idle), SessionInfo { asks: Some("Чинить здесь?".into()), ..s(8, Role::Chat, Some(3), State::Asleep) }];
        assert_eq!(tasks_of(&asked, 3), Tasks { total: 1, working: 0, waiting: 1 });
    }

    #[test]
    fn chats_go_into_groups_by_day_and_the_busy_ones_first() {
        let day = 86_400_000;
        let clock = Clock { now_ms: 20 * day + 10 * 3_600_000, offset_s: 0 };
        let at = |id, state, updated| SessionInfo { updated, ..s(id, Role::Chat, None, state) };
        let sessions = [
            at(1, State::Idle, 20 * day + 3_600_000),
            at(2, State::Asleep, 19 * day),
            at(3, State::Waiting, 10 * day),
            at(4, State::Asleep, 16 * day),
            at(5, State::Asleep, 2 * day),
            at(6, State::Idle, 20 * day + 7_200_000),
            s(7, Role::Dispatcher, None, State::Idle),
        ];
        let shown: Vec<String> = side_list(&sessions, &clock, "", &ByDay)
            .iter()
            .map(|l| match l {
                Side::Head(h) => h.title.clone(),
                Side::Row(r) => sessions[r.index].id.to_string(),
                other => panic!("no history here: {other:?}"),
            })
            .collect();
        assert_eq!(shown, ["7", "Сейчас", "3", "Сегодня", "6", "1", "Вчера", "2", "На этой неделе", "4", "Раньше", "5"]);
        let found: Vec<u64> = side_list(&sessions, &clock, "6", &ByDay).iter().filter_map(|l| if let Side::Row(r) = l { Some(sessions[r.index].id) } else { None }).collect();
        assert_eq!(found, [6], "the title has it");
        let by_project: Vec<String> = side_list(&[SessionInfo { cwd: "/home/u/projects/web".into(), ..at(9, State::Idle, 20 * day) }, at(10, State::Idle, 20 * day + 1)], &clock, "", &ByProject { home: "/home/u".into() })
            .iter()
            .map(|l| match l {
                Side::Head(h) => h.title.clone(),
                Side::Row(r) => r.index.to_string(),
                other => panic!("no history here: {other:?}"),
            })
            .collect();
        assert_eq!(by_project, ["web", "0", system(), "1"], "the system after the projects, though its chat is newer");
        let east = Clock { now_ms: 20 * day - 3_600_000, offset_s: 3 * 3600 };
        let in_dir = |id, dir: &str, created, updated| SessionInfo { cwd: format!("/home/u/projects/{dir}"), created, ..at(id, State::Idle, updated) };
        let heads = |sessions: &[SessionInfo]| -> Vec<String> {
            side_list(sessions, &clock, "", &ByProject { home: "/home/u".into() }).iter().filter_map(|l| if let Side::Head(h) = l { Some(h.title.clone()) } else { None }).collect()
        };
        let mut chats = vec![in_dir(1, "old", 1, 5), in_dir(2, "new", 2, 3)];
        assert_eq!(heads(&chats), ["new", "old"], "the newest chat started first");
        chats[0].updated = 9;
        assert_eq!(heads(&chats), ["new", "old"], "an older chat at work moves no group");
        chats[1].snoozed = Some(1);
        assert_eq!(heads(&chats), ["old"]);
        chats[1].snoozed = None;
        assert_eq!(heads(&chats), ["new", "old"], "back from «Отложено», where it was");
        assert_eq!(east.days_ago(20 * day - 7_200_000), 0, "the local day, not UTC's");
    }
}
