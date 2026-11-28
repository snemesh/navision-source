// SPDX-License-Identifier: FSL-1.1-ALv2
// Copyright (c) 2026 Sergey Nemesh <snemesh@gmail.com>
//! The agent CLIs' own sessions in the sidebar — started in a terminal,
//! Claude Desktop, an editor, Codex — and continuing one here; and the
//! worktree a new chat may run in.
//!
//! The service reads them and tells every change ([`nova_agent::watch::history`],
//! a watching connection on a thread of its own); [`Pasts::take`] takes the
//! newest list in on the window's thread without waiting. In the sidebar
//! each project group ends in a quiet «История · N» line that opens its
//! sessions ([`with_pasts`]); a search finds them like chats. Choosing one
//! makes a Помощник chat that continues it (`--resume`, Codex's thread) in
//! its folder — a worktree's too.

pub use nova_agent::history::{Origin, Past};
pub use nova_agent::worktree::Tree;

use crate::io::Req;
use crate::tree::{Clock, Fold, Side};
use crate::BrainApp;
use nova_agent::{
    wire::{Base, Role, SessionInfo, State},
    Waker,
};
use std::{
    path::{Path, PathBuf},
    sync::mpsc::{self, Receiver},
};

/// What the window knows of the CLIs' sessions, and the worktree choice of
/// a new chat.
pub struct Pasts {
    /// The latest list, the latest first; empty while the service is away.
    pub list: Vec<Past>,
    rx: Receiver<Option<Vec<Past>>>,
    /// The next new chat runs in a worktree of its own («Рабочее дерево»).
    pub isolate: bool,
    /// A project's new chat switched [`Pasts::isolate`] on by itself (its worktree is the default there):
    /// the next chat outside a project starts as it was.
    pub(crate) by_project: bool,
}

impl Pasts {
    /// Follow the service at `socket`; `wake` wakes the window on news.
    pub fn follow(socket: PathBuf, wake: Waker) -> Pasts {
        let (tx, rx) = mpsc::channel();
        // Its first word (the whole list, or that the service is away) is a
        // job of the window; what it hears after that is news.
        let on = nova_jobs::first_word(&wake.clone(), move |list| {
            if tx.send(list).is_ok() {
                wake();
            }
        });
        let followed = nova_agent::watch::history(socket, on);
        if let Err(err) = followed {
            tracing::warn!(%err, "cannot follow the CLIs' sessions");
        }
        Pasts { list: Vec::new(), rx, isolate: false, by_project: false }
    }

    /// Nothing followed (tests).
    pub fn none() -> Pasts {
        Pasts { list: Vec::new(), rx: mpsc::channel().1, isolate: false, by_project: false }
    }

    /// Take the newest list in; true when there was one.
    pub fn take(&mut self) -> bool {
        let Some(latest) = self.rx.try_iter().last() else { return false };
        self.list = latest.unwrap_or_default();
        true
    }
}

impl BrainApp {
    /// Continue the CLI's session `i` of the list in a new chat of the
    /// Помощник, shown at once; the next message goes on with it.
    pub fn continue_past(&mut self, i: usize) {
        let Some(past) = self.pasts.list.get(i).cloned() else { return };
        // The chat shown so far is not this one: its transcript goes, as on `select`.
        self.current = None;
        self.armed.clear();
        self.clear_transcript();
        self.starting = true;
        self.ask(Req::Resume { past, autonomy: self.new_chat.autonomy });
    }

    /// Drop the worktree a closed session left at `path`, with its work.
    pub fn remove_tree(&mut self, path: String) {
        self.ask(Req::RemoveWorktree { path });
    }

    /// «Рабочее дерево» pressed on a new chat: on or off for the next one.
    pub fn toggle_isolate(&mut self) {
        self.pasts.isolate = !self.pasts.isolate;
        self.pasts.by_project = false;
    }

    /// Where the next new chat's worktree starts, if it gets one.
    pub(crate) fn isolate(&self) -> Option<Base> {
        // A project's chat starts from where its repository's remote is, a plain one where the folder is.
        let base = if self.new_project.is_some() { Base::Remote } else { Base::Head };
        self.pasts.isolate.then_some(base)
    }

    /// The worktree the shown chat runs in.
    pub fn shown_tree(&self) -> Option<Tree> {
        self.current_info().and_then(|s| Tree::of(Path::new(&s.cwd)))
    }
}

/// `lines` with the CLIs' sessions put in their groups. The ones Claude
/// Desktop lists (filed there, not archived) stand among the group's chats
/// as Claude Code shows them: the latest first, a side session under the
/// session that started it ([`listed_under`]) — so a task reads alike in
/// both places. After the chats, «История · N» and, when it is open, the
/// rest: a terminal's, an editor's, Codex's, those archived in the app.
/// A group of none but such sessions comes after the others. With a query
/// the sessions whose title or folder has it stand among the chats, open.
/// A session put away ([`crate::shelf`]) is not among the chats but in its
/// group's «История», and found by a query.
pub fn with_pasts(mut lines: Vec<Side>, app: &BrainApp, clock: &Clock) -> Vec<Side> {
    let pasts = &app.pasts.list;
    if pasts.is_empty() {
        return lines;
    }
    let q = app.search_query().trim().to_lowercase();
    // One continued here a moment ago is a chat now, before the service's next list says so.
    let open: std::collections::HashSet<&str> = app.sessions.iter().filter_map(|s| s.agent_session.as_deref()).collect();
    let shown = |p: &Past| !open.contains(p.id.as_str()) && (q.is_empty() || p.title.to_lowercase().contains(&q) || p.cwd.to_lowercase().contains(&q));
    let shelf = app.shelf();
    let listed: Vec<bool> = pasts.iter().map(|p| q.is_empty() && shown(p) && is_listed(p) && !shelf.hides(p)).collect();
    // (group, listed at its top, the rest)
    let mut groups: Vec<(crate::tree::Group, Vec<usize>, Vec<usize>)> = Vec::new();
    for (i, p) in pasts.iter().enumerate() {
        if !shown(p) || (listed[i] && parent_of(pasts, &listed, i).is_some()) {
            continue;
        }
        let g = app.grouping.group(&as_info(p), clock);
        let at = match groups.iter().position(|(h, _, _)| *h == g) {
            Some(at) => at,
            None => {
                groups.push((g, Vec::new(), Vec::new()));
                groups.len() - 1
            }
        };
        if listed[i] { groups[at].1.push(i) } else { groups[at].2.push(i) }
    }
    // Groups of none but such sessions go after the others, the latest first, as Claude Desktop's.
    let newest = |rows: &[usize]| rows.iter().map(|&i| pasts[i].updated).max().unwrap_or(0);
    let (mut known, mut new): (Vec<_>, Vec<_>) = groups.into_iter().partition(|(h, _, _)| lines.iter().any(|l| matches!(l, Side::Head(x) if x == h)));
    new.sort_by_key(|(_, tops, rest)| std::cmp::Reverse(newest(tops).max(newest(rest))));
    known.extend(new);
    for (head, tops, rest) in known {
        let at = match lines.iter().position(|l| matches!(l, Side::Head(h) if *h == head)) {
            Some(at) => at,
            None => {
                lines.push(Side::Head(head.clone()));
                lines.len() - 1
            }
        };
        let end = lines[at + 1..].iter().position(|l| matches!(l, Side::Head(_))).map_or(lines.len(), |n| at + 1 + n);
        // The group's chats, each with its tasks, and the app's sessions, each with its side sessions: the latest first.
        let mut units: Vec<(i64, Vec<Side>)> = Vec::new();
        for line in lines.drain(at + 1..end) {
            match (&line, units.last_mut()) {
                (Side::Row(r), Some((_, unit))) if r.task => unit.push(line),
                // A project's dispatcher heads its group, whenever it last spoke.
                (Side::Row(r), _) => {
                    let at = app.sessions.get(r.index).map_or(0, |s| if s.role == Role::Dispatcher { i64::MAX } else { s.updated });
                    units.push((at, vec![line]))
                }
                (_, Some((_, unit))) => unit.push(line),
                _ => units.push((i64::MAX, vec![line])),
            }
        }
        let chats = !units.is_empty() || !tops.is_empty();
        for i in tops {
            let mut unit = vec![Side::Past(i)];
            listed_under(pasts, &listed, i, 1, &mut unit);
            // As Claude Desktop: a session stands by the latest of it and the side sessions under it.
            let latest = unit.iter().filter_map(|l| if let Side::Past(k) = l { Some(pasts[*k].updated) } else { None }).max().unwrap_or(0);
            units.push((latest, unit));
        }
        units.sort_by_key(|(at, _)| std::cmp::Reverse(*at));
        let mut add: Vec<Side> = units.into_iter().flat_map(|(_, unit)| unit).collect();
        if !rest.is_empty() {
            // A group of nothing but history shows it (a press shuts it): folded,
            // it read as a folder with nothing in it.
            // Sessions put away are no news: a group of none but those keeps its «История» shut.
            let news = rest.iter().any(|&i| !shelf.hides(&pasts[i]));
            let toggled = app.sidebar.folds.is_folded(&Fold::History(head.id()));
            let open = !q.is_empty() || toggled != (!chats && news) || shelf.shows(&head.id());
            if q.is_empty() {
                add.push(Side::Pasts { group: head.id(), count: rest.len(), open });
            }
            if open {
                add.extend(rest.into_iter().map(Side::Past));
            }
        }
        lines.splice(at + 1..at + 1, add);
    }
    lines
}

/// Claude Desktop lists `p` in its sidebar: filed there and not archived.
pub fn is_listed(p: &Past) -> bool {
    p.filed.as_ref().is_some_and(|f| !f.hidden)
}

/// How deep a side session goes under the sessions that started it: as
/// deep as subtasks go ([`crate::tree`]), and a bound whatever the files say.
const DEEPEST: usize = 4;

/// The listed session that started listed session `i`, when it is in the list.
fn parent_of(pasts: &[Past], listed: &[bool], i: usize) -> Option<usize> {
    let parent = pasts[i].filed.as_ref()?.parent.as_deref()?;
    pasts.iter().enumerate().position(|(k, p)| k != i && listed[k] && p.id == parent)
}

/// After session `i`: the listed sessions it started, the latest first,
/// each with its own under it.
fn listed_under(pasts: &[Past], listed: &[bool], i: usize, depth: usize, out: &mut Vec<Side>) {
    if depth > DEEPEST {
        return;
    }
    // The list is the latest first already.
    for k in (0..pasts.len()).filter(|&k| listed[k] && parent_of(pasts, listed, k) == Some(i)) {
        out.push(Side::Past(k));
        listed_under(pasts, listed, k, depth + 1, out);
    }
}

/// How many listed sessions stand over session `i` in the sidebar: none
/// for a session the app lists at its project's top.
pub fn depth(app: &BrainApp, i: usize) -> usize {
    let pasts = &app.pasts.list;
    if !app.search_query().trim().is_empty() || !pasts.get(i).is_some_and(|p| is_listed(p) && !app.shelf().hides(p)) {
        return 0;
    }
    let open: std::collections::HashSet<&str> = app.sessions.iter().filter_map(|s| s.agent_session.as_deref()).collect();
    let listed: Vec<bool> = pasts.iter().map(|p| is_listed(p) && !open.contains(p.id.as_str()) && !app.shelf().hides(p)).collect();
    let (mut depth, mut at) = (0, i);
    while let Some(up) = parent_of(pasts, &listed, at).filter(|_| depth < DEEPEST) {
        depth += 1;
        at = up;
    }
    depth
}

/// The group session `p` stands in.
pub(crate) fn group_of(app: &BrainApp, p: &Past, clock: &Clock) -> crate::tree::Group {
    app.grouping.group(&as_info(p), clock)
}

/// The nearest folder there is above `cwd` (a session's folder that is gone):
/// where a chat that only shows that session is made, since the service
/// makes none in a folder that is not there. Called on the worker's thread
/// (a `stat` each); `/` when nothing else is.
pub(crate) fn nearest_folder(cwd: &str) -> String {
    Path::new(cwd).ancestors().find(|p| p.is_dir()).map_or_else(|| "/".into(), |p| p.to_string_lossy().into_owned())
}

/// A session of the history as a chat, for the grouping.
fn as_info(p: &Past) -> SessionInfo {
    SessionInfo { goal: None, talk: false,
        remote: None,
        account: None,
        id: 0,
        provider: p.provider,
        // Grouped where the app files it: a worktree's session under its repository.
        cwd: p.filed.as_ref().map(|f| f.project.clone()).filter(|f| !f.is_empty()).unwrap_or_else(|| p.cwd.clone()),
        model: None,
        autonomy: Default::default(),
        effort: None,
        profile: None,
        title: p.title.clone(),
        state: State::Asleep,
        agent_session: Some(p.id.clone()),
        created: p.started,
        updated: p.updated,
        plan: None,
        role: Default::default(),
        parent: None, voice_of: None,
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

#[cfg(test)]
mod tests {
    use super::*;
    use crate::tree::{ByProject, Group, SideRow};
    use crate::io::Res;
    use nova_agent::{history::Origin, wire::{Entry, Item}, Provider};

    fn past(id: &str, cwd: &str) -> Past {
        Past { provider: Provider::CLAUDE, id: id.into(), cwd: cwd.into(), title: format!("про {id}"), started: 0, updated: 0, branch: None, origin: Origin::Terminal, named: false, filed: None, gone: false }
    }

    fn app(pasts: Vec<Past>) -> BrainApp {
        let mut app = crate::tests::app();
        app.grouping = Box::new(ByProject { home: "/home/u".into() });
        app.pasts.list = pasts;
        app
    }

    fn head(title: &str) -> Side {
        Side::Head(Group { title: title.into(), detail: format!("~/projects/{title}"), project: None, remote: false })
    }

    /// The id of [`head`]'s group.
    fn id(title: &str) -> crate::tree::GroupId {
        crate::tree::titled(&[head(title)], title)
    }

    #[test]
    fn a_groups_cli_sessions_follow_its_chats_shut_until_opened() {
        let clock = Clock { now_ms: 0, offset_s: 0 };
        let mut a = app(vec![past("t1", "/home/u/projects/web"), past("t2", "/home/u/projects/api"), past("t3", "/home/u/projects/web/.nova/worktrees/s4")]);
        let chats = vec![head("web"), Side::Row(SideRow { index: 0, task: false }), head("docs"), Side::Row(SideRow { index: 1, task: false })];
        let lines = with_pasts(chats.clone(), &a, &clock);
        assert_eq!(
            lines,
            [
                head("web"),
                Side::Row(SideRow { index: 0, task: false }),
                Side::Pasts { group: id("web"), count: 2, open: false },
                head("docs"),
                Side::Row(SideRow { index: 1, task: false }),
                head("api"),
                Side::Pasts { group: id("api"), count: 1, open: true },
                Side::Past(1),
            ],
            "a worktree's session is its project's; a group of history alone shows it"
        );
        a.sidebar.folds.toggle(Fold::History(id("api")));
        let lines = with_pasts(chats.clone(), &a, &clock);
        assert_eq!(lines.last(), Some(&Side::Pasts { group: id("api"), count: 1, open: false }), "a press shuts it");
        a.sidebar.folds.toggle(Fold::History(id("web")));
        let lines = with_pasts(chats.clone(), &a, &clock);
        assert_eq!(&lines[2..5], [Side::Pasts { group: id("web"), count: 2, open: true }, Side::Past(0), Side::Past(2)]);
        // A folded group hides them with its chats.
        a.sidebar.folds.toggle(Fold::Group(id("web")));
        let folded = a.sidebar.folds.apply(with_pasts(chats, &a, &clock), |_| 0);
        assert_eq!(folded[0..2], [head("web"), head("docs")]);
    }

    /// Session `id` as Claude Desktop lists it: under `project`, started by `parent`.
    fn filed(id: &str, cwd: &str, project: &str, parent: Option<&str>, updated: i64) -> Past {
        let filed = nova_agent::history::Filed { project: project.into(), parent: parent.map(String::from), hidden: false, away: false };
        Past { updated, origin: Origin::Desktop, filed: Some(filed), ..past(id, cwd) }
    }

    #[test]
    fn the_sessions_claude_desktop_lists_stand_among_the_chats_as_there() {
        let clock = Clock { now_ms: 0, offset_s: 0 };
        let archived = Past { filed: Some(nova_agent::history::Filed { project: "/home/u/projects/web".into(), parent: None, hidden: true, away: false }), ..past("old", "/home/u/projects/web") };
        // The service sends the latest first.
        let mut a = app(vec![
            filed("side", "/home/u/projects/web/.claude/worktrees/x", "/home/u/projects/web", Some("top"), 40),
            filed("top", "/home/u/projects/web-382a17e7dbb51f39/y", "/home/u/projects/web", None, 20),
            past("term", "/home/u/projects/web"),
            archived,
            filed("home", "/home/u/projects", "/home/u/projects", None, 5),
        ]);
        let mut chat = as_info(&past("c1", "/home/u/projects/web"));
        (chat.updated, chat.agent_session) = (35, None);
        a.sessions.push(chat);
        let chats = vec![head("web"), Side::Row(SideRow { index: 0, task: false })];
        let lines = with_pasts(chats, &a, &clock);
        assert_eq!(
            lines,
            [
                head("web"),
                Side::Past(1),
                Side::Past(0),
                Side::Row(SideRow { index: 0, task: false }),
                Side::Pasts { group: id("web"), count: 2, open: false },
                Side::Head(Group { title: "projects".into(), detail: "~/projects".into(), project: None, remote: false }),
                Side::Past(4),
            ],
            "the latest first, the side session under the one that started it, a worktree's in its repository; \
             the terminal's and the archived in «История»; a group of listed sessions alone has no «История»"
        );
        assert_eq!((depth(&a, 0), depth(&a, 1), depth(&a, 2)), (1, 0, 0));
        // The one that started it continued here: the side session stands at the top.
        a.sessions.push(SessionInfo { agent_session: Some("top".into()), ..as_info(&a.pasts.list[1]) });
        let lines = with_pasts(vec![head("web")], &a, &clock);
        assert_eq!(lines[1], Side::Past(0));
        assert_eq!(depth(&a, 0), 0);
    }

    #[test]
    fn a_group_of_history_alone_is_moved_as_any_other() {
        let clock = Clock { now_ms: 0, offset_s: 0 };
        let mut a = app(vec![past("t1", "/home/u/projects/api"), past("t2", "/home/u/projects/docs")]);
        a.sessions.push(as_info(&past("c1", "/home/u/projects/web")));
        let titles = |a: &BrainApp| a.side(&clock).into_iter().filter_map(|l| if let Side::Head(h) = l { Some(h.title) } else { None }).collect::<Vec<_>>();
        let key = |t: &str| id(t).key;
        assert_eq!(titles(&a), ["web", "api", "docs"]);
        assert!(a.sidebar.arrange.can_step(&key("web"), false, &a.all_groups(&clock)), "groups of history below it");
        a.move_group(&key("docs"), Some(&key("web")), &clock);
        assert_eq!(titles(&a), ["docs", "web", "api"], "only the one moved: the others keep their places");
        a.step_group(&key("web"), false, &clock);
        assert_eq!(titles(&a), ["docs", "api", "web"]);
    }

    #[test]
    fn a_search_finds_cli_sessions_open_among_the_chats() {
        let clock = Clock { now_ms: 0, offset_s: 0 };
        let mut a = app(vec![past("вход", "/home/u/projects/web"), past("сборка", "/home/u/projects/web")]);
        a.toggle_search();
        a.search.as_mut().unwrap().field.type_text("ВХОД");
        assert_eq!(with_pasts(Vec::new(), &a, &clock), [head("web"), Side::Past(0)]);
        assert_eq!(with_pasts(Vec::new(), &app(Vec::new()), &clock), [], "no history: the lines as they were");
        // Continued here: a chat, no longer history.
        a.sessions.push(SessionInfo { agent_session: Some("вход".into()), ..as_info(&a.pasts.list[0]) });
        assert_eq!(with_pasts(Vec::new(), &a, &clock), []);
    }

    #[test]
    fn the_nearest_folder_there_is_stands_for_one_that_is_gone() {
        let dir = std::env::temp_dir().join(format!("nova-brain-nearest-{}", std::process::id()));
        std::fs::create_dir_all(&dir).unwrap();
        let gone = dir.join("worktrees").join("resp-open-blink");
        assert_eq!(nearest_folder(&gone.to_string_lossy()), dir.to_string_lossy(), "the first one above");
        assert_eq!(nearest_folder(&dir.to_string_lossy()), dir.to_string_lossy(), "a folder that is there stays");
        assert_eq!(nearest_folder("/nonexistent-nova/x"), "/", "else the root");
        std::fs::remove_dir_all(&dir).unwrap();
    }

    #[test]
    fn a_continued_session_does_not_show_the_chat_shown_before() {
        let mut a = app(vec![past("t1", "/home/u/projects/web")]);
        a.on_entry(7, Entry { seq: 1, at: 0, item: Item::user("чат Диспетчера") });
        assert_eq!(a.transcript.len(), 1);
        a.continue_past(0);
        assert!(a.transcript.is_empty(), "the dispatcher's chat is not the continued one");
        assert!(a.starting && a.current.is_none());
        // Its own entries, even those before its id, are what it shows.
        a.on_entry(12, Entry { seq: 1, at: 0, item: Item::user("какое кодовое слово?") });
        a.on_res(Res::Created(12));
        assert_eq!((a.current, a.transcript.len()), (Some(12), 1));
    }
}
