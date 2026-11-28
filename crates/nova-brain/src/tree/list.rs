// SPDX-License-Identifier: FSL-1.1-ALv2
// Copyright (c) 2026 Sergey Nemesh <snemesh@gmail.com>
//! The sidebar's lines in the order they are shown ([`side_found`]): the
//! system's dispatcher first with the tasks it started under it, then the
//! chats in groups, the latest first within a group, each with its
//! subtasks under it, depth first. A project's dispatcher is the first row
//! of its project's group, with the tasks it started under it on its thread
//! (#2242; in a search they are chats) ([`at_home`], `docs/brain-ui/projects.md`); one whose group the grouping
//! does not know (by day, or its project not read yet) stands at the top
//! with its tasks under it, as the system's does.

use super::{Clock, Group, Grouping, Side, SideRow};
use nova_agent::wire::{Role, SessionInfo};

/// How deep subtasks are followed under a session: deeper than the
/// service lets them go (`MAX_DEPTH`), so none is lost, and a bound
/// whatever the list says.
const DEEPEST: usize = 4;

/// Whether `s` is a project's dispatcher that stands in its project's
/// group: the grouping puts it in a group of that project.
pub fn at_home(s: &SessionInfo, clock: &Clock, grouping: &dyn Grouping) -> bool {
    s.role == Role::Dispatcher && s.project.is_some() && grouping.group(s, clock).project == s.project
}

/// The rows for `sessions`, in order: each dispatcher not `home` with its
/// tasks (and theirs) under it, then the chats that are nobody's subtask
/// in the list; a task of a `home` dispatcher is a chat here, and
/// [`side_found`] hangs it under its dispatcher.
pub fn side_rows(sessions: &[SessionInfo], home: &dyn Fn(&SessionInfo) -> bool) -> Vec<SideRow> {
    let mut rows = Vec::with_capacity(sessions.len());
    for (i, d) in sessions.iter().enumerate().filter(|(_, s)| s.role == Role::Dispatcher && !home(s)) {
        rows.push(SideRow { index: i, task: false });
        under(sessions, d.id, &mut rows);
    }
    let chats = sessions.iter().enumerate().filter(|(_, s)| s.role != Role::Dispatcher && !nested(sessions, s, home));
    rows.extend(chats.map(|(index, _)| SideRow { index, task: false }));
    rows
}

/// Whether `s` stands under another session of the list: not under a
/// `home` dispatcher, whose tasks are its group's chats.
pub fn nested(sessions: &[SessionInfo], s: &SessionInfo, home: &dyn Fn(&SessionInfo) -> bool) -> bool {
    s.parent.is_some_and(|p| p != s.id && sessions.iter().any(|o| o.id == p && !home(o)))
}

/// The rows of the sessions under `id`, depth first, the latest first.
pub fn under(sessions: &[SessionInfo], id: u64, rows: &mut Vec<SideRow>) {
    fn go(sessions: &[SessionInfo], id: u64, depth: usize, rows: &mut Vec<SideRow>) {
        if depth >= DEEPEST {
            return;
        }
        let kid = |s: &SessionInfo| s.parent == Some(id) && s.id != id && s.role != Role::Dispatcher;
        let mut kids: Vec<usize> = sessions.iter().enumerate().filter(|(_, s)| kid(s)).map(|(i, _)| i).collect();
        kids.sort_by_key(|&i| std::cmp::Reverse(sessions[i].updated));
        for i in kids {
            rows.push(SideRow { index: i, task: true });
            go(sessions, sessions[i].id, depth + 1, rows);
        }
    }
    go(sessions, id, 0, rows)
}

/// The group of chat `s`: a task of a project's dispatcher that does not
/// name the project itself is the project's too.
fn group_of(sessions: &[SessionInfo], s: &SessionInfo, clock: &Clock, grouping: &dyn Grouping) -> Group {
    let by_parent = || sessions.iter().find(|d| Some(d.id) == s.parent && d.role == Role::Dispatcher).and_then(|d| d.project.clone());
    match s.project.is_none().then(by_parent).flatten() {
        Some(project) => grouping.group(&SessionInfo { project: Some(project), ..s.clone() }, clock),
        None => grouping.group(s, clock),
    }
}

/// The sidebar's lines for `sessions` as of `clock`, the chats grouped by
/// `grouping`; `query` (any case) keeps the sessions whose shown title or
/// folder has it — a dispatcher's matching tasks then stand among the chats.
pub fn side_list(sessions: &[SessionInfo], clock: &Clock, query: &str, grouping: &dyn Grouping) -> Vec<Side> {
    side_found(sessions, clock, query, &[], grouping)
}

/// [`side_list`], the sessions `said` (whose conversation has the query,
/// as the service found) kept too.
pub fn side_found(sessions: &[SessionInfo], clock: &Clock, query: &str, said: &[u64], grouping: &dyn Grouping) -> Vec<Side> {
    let q = query.trim().to_lowercase();
    let hit = |s: &SessionInfo| {
        let title = if s.role == Role::Dispatcher { crate::words::chat::dispatcher().to_string() } else { crate::title::shown(&s.title) };
        q.is_empty() || title.to_lowercase().contains(&q) || s.cwd.to_lowercase().contains(&q) || said.contains(&s.id)
    };
    let home = |s: &SessionInfo| at_home(s, clock, grouping);
    let mut out = Vec::new();
    let mut chats: Vec<usize> = Vec::new();
    let rows = side_rows(sessions, &home);
    // A search finds a chat's subtasks too, among the chats.
    if !q.is_empty() {
        let at_top: Vec<usize> = rows.iter().map(|r| r.index).collect();
        chats.extend((0..sessions.len()).filter(|i| !at_top.contains(i) && sessions[*i].role != Role::Dispatcher && hit(&sessions[*i])));
    }
    for row in rows {
        let s = &sessions[row.index];
        // A snoozed chat is out of the list until it is back; a search finds it.
        if s.snoozed.is_some() && q.is_empty() {
            continue;
        }
        match (s.role == Role::Dispatcher, row.task, q.is_empty()) {
            (true, _, _) | (_, true, true) => {
                if hit(s) {
                    out.push(Side::Row(row));
                }
            }
            _ if hit(s) => chats.push(row.index),
            _ => {}
        }
    }
    chats.sort_by_key(|&i| std::cmp::Reverse(sessions[i].updated));
    // The groups in the order of their latest chat, then by rank.
    let mut groups: Vec<(Group, Vec<usize>)> = Vec::new();
    for i in chats {
        let g = group_of(sessions, &sessions[i], clock, grouping);
        match groups.iter_mut().find(|(h, _)| *h == g) {
            Some((_, rows)) => rows.push(i),
            None => groups.push((g, vec![i])),
        }
    }
    if q.is_empty() {
        // A group stands where its newest chat was started, the snoozed too:
        // a chat at work, put away or back moves no group (#881).
        let mut newest: Vec<(Group, i64)> = Vec::new();
        for s in sessions.iter().filter(|s| s.role != Role::Dispatcher && !nested(sessions, s, &home)) {
            let g = group_of(sessions, s, clock, grouping);
            match newest.iter_mut().find(|(h, _)| *h == g) {
                Some((_, at)) => *at = (*at).max(s.created),
                None => newest.push((g, s.created)),
            }
        }
        let started = |g: &Group| newest.iter().find(|(h, _)| h == g).map_or(0, |(_, at)| *at);
        groups.sort_by_key(|(g, _)| std::cmp::Reverse(started(g)));
        for head in grouping.heads() {
            if !groups.iter().any(|(g, _)| *g == head) {
                groups.push((head, Vec::new()));
            }
        }
    }
    // A project's dispatcher heads its group's rows: found, or no search.
    let leads: Vec<(Group, usize)> =
        (0..sessions.len()).filter(|&i| home(&sessions[i]) && hit(&sessions[i])).map(|i| (grouping.group(&sessions[i], clock), i)).collect();
    for (g, _) in &leads {
        if !groups.iter().any(|(h, _)| h == g) {
            groups.push((g.clone(), Vec::new()));
        }
    }
    groups.sort_by_key(|(g, _)| grouping.rank(g));
    for (head, rows) in groups {
        out.push(Side::Head(head.clone()));
        // The dispatcher with its tasks hanging under it; they leave the group's chats.
        let mut owned: Vec<usize> = Vec::new();
        for &(_, lead) in leads.iter().filter(|(g, _)| *g == head) {
            out.push(Side::Row(SideRow { index: lead, task: false }));
            if q.is_empty() {
                let (own, rest) = home_tasks(sessions, lead, &|i| group_of(sessions, &sessions[i], clock, grouping) == head);
                owned.extend(own);
                out.extend(rest.into_iter().map(Side::Row));
            }
        }
        for index in rows.into_iter().filter(|i| !owned.contains(i)) {
            out.push(Side::Row(SideRow { index, task: false }));
            if q.is_empty() {
                let mut kids = Vec::new();
                under(sessions, sessions[index].id, &mut kids);
                out.extend(kids.into_iter().map(Side::Row));
            }
        }
    }
    out
}

/// The tasks of the `home` dispatcher at `lead`, not put away, whose group
/// `same` agrees with the dispatcher's: their indexes, and their rows —
/// each with its own subtasks — to hang under it (a task is not a chat).
fn home_tasks(sessions: &[SessionInfo], lead: usize, same: &dyn Fn(usize) -> bool) -> (Vec<usize>, Vec<SideRow>) {
    let id = sessions[lead].id;
    let mut own: Vec<usize> = (0..sessions.len())
        .filter(|&i| {
            let s = &sessions[i];
            s.parent == Some(id) && s.id != id && s.role != Role::Dispatcher && s.snoozed.is_none() && same(i)
        })
        .collect();
    own.sort_by_key(|&i| std::cmp::Reverse(sessions[i].updated));
    let mut rows = Vec::new();
    for &i in &own {
        rows.push(SideRow { index: i, task: true });
        under(sessions, sessions[i].id, &mut rows);
    }
    (own, rows)
}

#[cfg(test)]
mod tests {
    use super::super::{tests::s, ByDay, ByProject, ByProjects, Known};
    use super::*;
    use nova_agent::projects::Project;
    use nova_agent::wire::State;

    /// The lines as words: a head's title, a row's id, a task's with «↳».
    fn shown(lines: &[Side], sessions: &[SessionInfo]) -> Vec<String> {
        lines
            .iter()
            .map(|l| match l {
                Side::Head(h) => h.title.clone(),
                Side::Row(r) => format!("{}{}", if r.task { "↳" } else { "" }, sessions[r.index].id),
                other => panic!("{other:?}"),
            })
            .collect()
    }

    #[test]
    fn a_task_of_an_unknown_dispatcher_is_a_chat() {
        let sessions = [
            s(1, Role::Chat, None, State::Idle),
            s(5, Role::Chat, Some(3), State::Working),
            s(3, Role::Dispatcher, None, State::Idle),
            s(6, Role::Chat, Some(3), State::Waiting),
            s(8, Role::Chat, Some(99), State::Idle),
        ];
        let rows: Vec<(u64, bool)> = side_rows(&sessions, &|_| false).iter().map(|r| (sessions[r.index].id, r.task)).collect();
        assert_eq!(rows, [(3, false), (5, true), (6, true), (1, false), (8, false)]);
        assert_eq!(side_rows(&sessions[..1], &|_| false), [SideRow { index: 0, task: false }]);
    }

    #[test]
    fn a_chats_subtasks_stand_under_it_in_its_group() {
        let day = 86_400_000;
        let clock = Clock { now_ms: 20 * day, offset_s: 0 };
        let at = |id, parent, updated| SessionInfo { updated, ..s(id, Role::Chat, parent, State::Idle) };
        let sessions = [
            at(1, None, 20 * day - 10),
            at(2, Some(1), 20 * day - 5),
            at(3, Some(2), 20 * day - 4),
            at(4, Some(1), 20 * day - 1),
            at(5, None, 20 * day - 20),
            s(7, Role::Dispatcher, None, State::Idle),
            at(8, Some(7), 20 * day),
            at(9, Some(8), 20 * day),
        ];
        let lines = side_list(&sessions, &clock, "", &ByDay);
        assert_eq!(shown(&lines, &sessions), ["7", "↳8", "↳9", "Вчера", "1", "↳4", "↳2", "↳3", "5"], "the latest subtask first, each with its own under it");
        assert_eq!(shown(&side_list(&sessions, &clock, "3", &ByDay), &sessions), ["Вчера", "3"], "a search finds a subtask among the chats");
        let looped = [at(1, Some(1), 0)];
        assert_eq!(side_rows(&looped, &|_| false), [SideRow { index: 0, task: false }], "a session is never its own parent");
    }

    /// Grouping by the projects «NovaOS» (p1, ~/projects/NovaOS) and «Сайт» (p2).
    fn by_projects() -> ByProjects {
        let known = Known::default();
        known.set(vec![
            Project { id: "p1".into(), name: "NovaOS".into(), folders: vec!["/home/u/projects/NovaOS".into()], ..Project::default() },
            Project { id: "p2".into(), name: "Сайт".into(), folders: vec!["/home/u/projects/site".into()], ..Project::default() },
        ]);
        ByProjects::new("/home/u", known)
    }

    /// The system's dispatcher 1 with task 2; NovaOS's dispatcher 10 with
    /// tasks 11 (its subtask 12) and 13; NovaOS's own chat 20, between them
    /// in time; a chat about the machine, 30.
    fn with_project_dispatcher() -> Vec<SessionInfo> {
        let day = 86_400_000;
        let in_dir = |s: SessionInfo, dir: &str, updated: i64| SessionInfo { cwd: format!("/home/u/projects/{dir}"), created: updated, updated, ..s };
        let project = |s: SessionInfo| SessionInfo { project: Some("p1".into()), ..s };
        vec![
            s(1, Role::Dispatcher, None, State::Idle),
            SessionInfo { cwd: "/home/u".into(), ..s(2, Role::Chat, Some(1), State::Working) },
            project(SessionInfo { cwd: "/home/u".into(), ..s(10, Role::Dispatcher, None, State::Idle) }),
            project(in_dir(s(11, Role::Chat, Some(10), State::Working), "NovaOS", 20 * day)),
            in_dir(s(12, Role::Chat, Some(11), State::Idle), "NovaOS", 20 * day),
            // A task of an older service, whose project is only its parent's.
            SessionInfo { cwd: "/srv/wt".into(), created: 18 * day, updated: 18 * day, ..s(13, Role::Chat, Some(10), State::Waiting) },
            in_dir(s(20, Role::Chat, None, State::Idle), "NovaOS", 19 * day),
            SessionInfo { cwd: "/home/u".into(), updated: 17 * day, created: 17 * day, ..s(30, Role::Chat, None, State::Idle) },
        ]
    }

    #[test]
    fn a_projects_dispatcher_heads_its_group_and_its_tasks_hang_under_it() {
        let clock = Clock { now_ms: 21 * 86_400_000, offset_s: 0 };
        let sessions = with_project_dispatcher();
        let lines = side_list(&sessions, &clock, "", &by_projects());
        assert_eq!(
            shown(&lines, &sessions),
            ["1", "↳2", "NovaOS", "10", "↳11", "↳12", "↳13", "20", "Сайт", "Система", "30"],
            "the system's dispatcher on top with its task; the project's first in its group, its tasks (#2242) under it, then the group's chats",
        );
        // A search finds its tasks among the chats, as any chat.
        let found = shown(&side_list(&sessions, &clock, "13", &by_projects()), &sessions);
        assert!(found.contains(&"13".to_string()) && !found.contains(&"↳13".to_string()), "{found:?}");
        let project = lines.iter().find_map(|l| if let Side::Head(h) = l { Some(h.project.clone()) } else { None });
        assert_eq!(project, Some(Some("p1".into())));
    }

    #[test]
    fn a_projects_dispatcher_with_no_group_stays_on_top() {
        let clock = Clock { now_ms: 21 * 86_400_000, offset_s: 0 };
        let sessions = with_project_dispatcher();
        let by_day = shown(&side_list(&sessions, &clock, "", &ByDay), &sessions);
        assert_eq!(by_day[..6], ["1", "↳2", "10", "↳11", "↳12", "↳13"], "by day there is no project's group: on top, as before");
        let unread = ByProjects::new("/home/u", Known::default());
        let lines = shown(&side_list(&sessions, &clock, "", &unread), &sessions);
        assert_eq!(lines[..6], ["1", "↳2", "10", "↳11", "↳12", "↳13"], "the projects not read yet: on top");
        let folders = shown(&side_list(&sessions, &clock, "", &ByProject { home: "/home/u".into() }), &sessions);
        assert_eq!(folders[2], "10", "folder groups know no project");
    }

    #[test]
    fn a_folded_or_archived_group_takes_its_dispatcher_along() {
        let clock = Clock { now_ms: 21 * 86_400_000, offset_s: 0 };
        let sessions = with_project_dispatcher();
        let lines = side_list(&sessions, &clock, "", &by_projects());
        let mut folds = super::super::Folds::default();
        folds.toggle(super::super::Fold::Group(crate::tree::titled(&lines, "NovaOS")));
        let folded = folds.apply(lines.clone(), |r| sessions[r.index].id);
        assert_eq!(shown(&folded, &sessions), ["1", "↳2", "NovaOS", "Сайт", "Система", "30"]);
        let mut arrange = super::super::Arrange::default();
        arrange.hide(&crate::tree::titled(&lines, "NovaOS").key, true, &super::super::arrange::shown_groups(&lines));
        let hidden: Vec<String> = arrange
            .apply(lines, false, |_| false)
            .iter()
            .map(|l| match l {
                Side::Row(r) => sessions[r.index].id.to_string(),
                Side::Head(h) => h.title.clone(),
                other => format!("{other:?}"),
            })
            .collect();
        assert!(!hidden.contains(&"10".to_string()) && hidden[..2] == ["1", "2"], "in «Архив» with its group: {hidden:?}");
    }

    #[test]
    fn a_search_finds_a_projects_dispatcher_in_its_group_and_its_tasks() {
        let clock = Clock { now_ms: 21 * 86_400_000, offset_s: 0 };
        let sessions = with_project_dispatcher();
        let g = by_projects();
        assert_eq!(shown(&side_list(&sessions, &clock, "диспетч", &g), &sessions), ["1", "NovaOS", "10"], "both dispatchers, the project's in its group");
        assert_eq!(shown(&side_list(&sessions, &clock, "13", &g), &sessions), ["NovaOS", "13"], "its task, as a chat of the group");
        assert_eq!(shown(&side_list(&sessions, &clock, "12", &g), &sessions), ["NovaOS", "12"], "a task's subtask");
    }
}
