// SPDX-License-Identifier: FSL-1.1-ALv2
// Copyright (c) 2026 Sergey Nemesh <snemesh@gmail.com>
//! The «Задачи» page's rows as trees (`docs/system-brain/subtasks.md`): a
//! session's subtasks stand under it, depth first, the latest first, and
//! the whole tree is shown in the group of its most urgent row — a
//! subtask waiting for the user puts its tree among «Ждут вас». A task
//! whose own turn is over while its subtasks go on is at work: the
//! service wakes it with their news. Each row keeps its own group for the
//! counts; an archived row stands on its own.

use super::board::{Group, Row, Tone};
use crate::words::tasks as w;
use std::collections::HashMap;

/// How deep subtasks are followed: deeper than the service lets them go,
/// and a bound whatever the list says.
const DEEPEST: usize = 4;

/// `rows` (each on its own, `depth` 0) as trees, in the page's order.
pub fn trees(mut rows: Vec<Row<'_>>) -> Vec<Row<'_>> {
    // A row's parent among the open rows, by index.
    let at: HashMap<u64, usize> = rows.iter().enumerate().filter(|(_, r)| r.group != Group::Archived).map(|(i, r)| (r.info.id, i)).collect();
    let parent: Vec<Option<usize>> = rows
        .iter()
        .map(|r| r.info.parent.filter(|_| r.group != Group::Archived).filter(|p| *p != r.info.id).and_then(|p| at.get(&p).copied()))
        .collect();
    let mut kids: Vec<Vec<usize>> = vec![Vec::new(); rows.len()];
    for (i, p) in parent.iter().enumerate() {
        if let Some(p) = p {
            kids[*p].push(i);
        }
    }
    for k in &mut kids {
        k.sort_by_key(|&i| std::cmp::Reverse(rows[i].info.updated));
    }
    // A task done while its subtasks work or wait is at work itself.
    let counts: Vec<_> = (0..rows.len()).map(|i| below(&rows, &kids, i)).collect();
    for (row, (working, waiting)) in rows.iter_mut().zip(counts) {
        if matches!(row.group, Group::Done | Group::Failed) && working + waiting > 0 {
            row.group = Group::Working;
            row.line = match waiting {
                0 => (w::waits_subtasks_working(working), Tone::Plain),
                _ => (w::waits_subtasks(working, waiting), Tone::Warn),
            };
        }
    }
    let mut roots: Vec<usize> = (0..rows.len()).filter(|&i| parent[i].is_none()).collect();
    let place: Vec<Group> = (0..rows.len()).map(|i| urgent(&rows, &kids, i, 0)).collect();
    roots.sort_by(|&a, &b| place[a].cmp(&place[b]).then(rows[b].info.updated.cmp(&rows[a].info.updated)));
    let mut order: Vec<(usize, usize, Group)> = Vec::with_capacity(rows.len());
    for root in roots {
        walk(&kids, root, 0, place[root], &mut order);
    }
    // Rows in a loop of parents (no service makes one) stand on their own.
    let lost: Vec<usize> = (0..rows.len()).filter(|i| !order.iter().any(|(o, _, _)| o == i)).collect();
    order.extend(lost.into_iter().map(|i| (i, 0, rows[i].group)));
    let mut taken: Vec<Option<Row>> = rows.into_iter().map(Some).collect();
    order
        .into_iter()
        .filter_map(|(i, depth, place)| taken[i].take().map(|r| Row { depth, place, ..r }))
        .collect()
}

/// The most urgent group in the tree of row `i`.
fn urgent(rows: &[Row], kids: &[Vec<usize>], i: usize, depth: usize) -> Group {
    let own = rows[i].group;
    if depth >= DEEPEST {
        return own;
    }
    kids[i].iter().map(|&k| urgent(rows, kids, k, depth + 1)).fold(own, Group::min)
}

/// How many rows under row `i` work and wait for the user.
fn below(rows: &[Row], kids: &[Vec<usize>], i: usize) -> (usize, usize) {
    fn go(rows: &[Row], kids: &[Vec<usize>], i: usize, depth: usize, n: &mut (usize, usize)) {
        if depth >= DEEPEST {
            return;
        }
        for &k in &kids[i] {
            match rows[k].group {
                Group::Working => n.0 += 1,
                Group::Waiting => n.1 += 1,
                _ => {}
            }
            go(rows, kids, k, depth + 1, n);
        }
    }
    let mut n = (0, 0);
    go(rows, kids, i, 0, &mut n);
    n
}

fn walk(kids: &[Vec<usize>], i: usize, depth: usize, place: Group, out: &mut Vec<(usize, usize, Group)>) {
    out.push((i, depth, place));
    if depth < DEEPEST {
        for &k in &kids[i] {
            walk(kids, k, depth + 1, place, out);
        }
    }
}

#[cfg(test)]
mod tests {
    use super::super::board::{counts, rows};
    use super::*;
    use nova_agent::wire::{Role, SessionInfo, State};
    use nova_agent::Provider;

    fn info(id: u64, state: State, parent: Option<u64>, updated: i64) -> SessionInfo {
        SessionInfo { goal: None, talk: false,
            remote: None,
            account: None,
            id,
            provider: Provider::CLAUDE,
            cwd: "/home/u".into(),
            model: None,
            autonomy: Default::default(),
            effort: None,
            profile: None,
            title: format!("задача {id}"),
            state,
            agent_session: None,
            created: 0,
            updated,
            plan: None,
            role: if id == 1 { Role::Dispatcher } else { Role::Chat },
            parent, voice_of: None,
            project: None,
            rest: false,
            repeat: None,
            queued: Vec::new(),
            queue_held: false, judging: 0,
            snoozed: None, person_at: None,
            resume_at: None,
            legs: Vec::new(),
            handing: None, compaction: None, past_only: false, user_desk: None, asks: None, autopilot: false,
        }
    }

    #[test]
    fn subtasks_stand_under_their_task_in_the_group_of_the_most_urgent() {
        let list = [
            info(1, State::Idle, None, 0),
            // The user's chat, done, with a review waiting and a bug hunt at work.
            info(20, State::Idle, None, 50),
            info(21, State::Waiting, Some(20), 40),
            info(22, State::Working, Some(20), 45),
            info(23, State::Idle, Some(22), 44),
            // The dispatcher's task at work, apart.
            info(30, State::Working, Some(1), 60),
            info(40, State::Idle, None, 70),
        ];
        let archived = [info(24, State::Idle, Some(20), 10)];
        let rows = rows(&list, &archived, 0, |_| None);
        let shown: Vec<(u64, usize, Group, Group)> = rows.iter().map(|r| (r.info.id, r.depth, r.group, r.place)).collect();
        assert_eq!(
            shown,
            [
                (20, 0, Group::Working, Group::Waiting),
                (22, 1, Group::Working, Group::Waiting),
                (23, 2, Group::Done, Group::Waiting),
                (21, 1, Group::Waiting, Group::Waiting),
                (30, 0, Group::Working, Group::Working),
                (40, 0, Group::Done, Group::Done),
                (24, 0, Group::Archived, Group::Archived),
            ],
            "the latest subtask first; an archived one on its own"
        );
        assert_eq!(rows[0].line, ("Ждёт подзадачи: в работе 1, ждут вас 1".into(), Tone::Warn), "its turn is over, its subtasks go on");
        assert_eq!(counts(&rows), [1, 3, 0, 2, 0, 1], "each row counts in its own group");
        let sources: Vec<&str> = rows.iter().map(|r| r.source.label()).collect();
        assert_eq!(sources, ["ваш чат", "подзадача", "подзадача", "подзадача", "через Диспетчера", "ваш чат", "подзадача"]);
    }

    #[test]
    fn review_subtask_totals_count_only_descendants_actually_at_work() {
        // Service list order: latest update first. Only the leaf is actually working.
        let list = [
            info(21, State::Idle, Some(20), 50),
            info(20, State::Idle, None, 40),
            info(22, State::Working, Some(21), 30),
        ];
        let rows = rows(&list, &[], 50, |_| None);
        let top = rows.iter().find(|row| row.info.id == 20).unwrap();
        assert_eq!(top.line, (w::waits_subtasks_working(1), Tone::Plain));
    }

    #[test]
    fn a_loop_in_the_list_is_no_tree() {
        let list = [info(2, State::Idle, Some(2), 0), info(3, State::Idle, Some(4), 0), info(4, State::Idle, Some(3), 0)];
        let rows = rows(&list, &[], 0, |_| None);
        assert_eq!(rows.len(), 3, "none lost");
        assert!(rows.iter().all(|r| r.depth == 0), "a session is never its own parent, nor its child's");
    }
}
