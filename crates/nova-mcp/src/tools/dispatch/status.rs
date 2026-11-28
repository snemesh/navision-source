// SPDX-License-Identifier: FSL-1.1-ALv2
// Copyright (c) 2026 Sergey Nemesh <snemesh@gmail.com>
//! `project_status`: where every task and chat of the dispatcher's project
//! stands, for a brief the user asks for («Статус проекта» in the
//! Помощник's sidebar). First the project's plan, when its board holds one
//! ([`super::plan`]): every work with where it stands — the works not
//! started yet show in no session. Then each session in a line: whose it is, its state as
//! its brief tells (working, waiting for the user, failed, done) and its
//! work as nova-agentd reads it in git and on GitHub
//! ([`nova_agent::work`]): branch, files not committed, commits the main
//! branch has not, its pull request and the merge train, and whether
//! closing it loses nothing.

use super::{local_clock, state, Dispatch};
use crate::tools::{text, Tool};
use nova_agent::{
    wire::{Message, Request, SessionInfo},
    work::{Git, PullState, Work},
    Brief,
};
use serde_json::Value;

impl Dispatch {
    pub(super) fn project_status(&self) -> Result<Vec<Value>, String> {
        let sessions = self.sessions()?;
        let project = sessions.iter().find(|s| Some(s.id) == self.me).and_then(|me| me.project.clone());
        let works = self.reply(Request::Work { project }, |m| match m {
            Message::Work { sessions } => Ok(sessions),
            other => Err(Box::new(other)),
        })?;
        // The plan first: a work no task does yet is told by nothing below.
        let (plan, lines) = self.plan_status().unzip();
        let mut lines: Vec<String> = lines.unwrap_or_default();
        if works.is_empty() {
            lines.push("No tasks or chats are open in this project.".to_string());
            return Ok(vec![text(lines.join("\n"))]);
        }
        lines.push(format!(
            "{} open in this project. Git is as the repository last fetched; pull requests as GitHub says now.",
            works.len()
        ));
        for work in &works {
            let info = sessions.iter().find(|s| s.id == work.id);
            // Every session of the project has its brief, but one on another model server: its words stay there.
            let brief = self.brief(work.id).ok();
            let own = super::project::own(&sessions, work.id, self.me);
            // The work it does now: one taken off it (ended) keeps its session ([`nova_agent::board::Board::item_of`]).
            let does = plan.as_ref().and_then(|view: &nova_agent::board::view::View| {
                view.works.iter().find(|w| w.item.session == Some(work.id) && w.item.end.is_none())
            });
            let does = does.map(|w| format!("; does work {} of the plan", w.item.id)).unwrap_or_default();
            lines.push(format!("{}{does}", line(work, info, brief.as_ref(), own)));
        }
        Ok(vec![text(lines.join("\n"))])
    }

    pub(super) fn status_tools(&self) -> Vec<Value> {
        vec![Tool::new(
            "project_status",
            "Where your project stands: its plan, when the board holds one — every work with where it stands, those not started \
             yet too — and every open task and chat: whose it is, its state (working, waiting for the user, failed, \
             done) and its work in git and on GitHub — branch, uncommitted files, commits not in the main branch, unpushed commits, \
             its pull request (open, merged, closed, labelled for the merge train) — and whether archiving it loses nothing. \
             For a detailed Git/GitHub or archive check. For a quick update use project_summary. \
             Takes a few seconds: it asks git and GitHub.",
        )
        .read_only()
        .json()]
    }
}

/// One session's line.
fn line(work: &Work, info: Option<&SessionInfo>, brief: Option<&Brief>, own: bool) -> String {
    let title = info.map(|s| s.title.trim()).filter(|t| !t.is_empty()).map_or_else(|| "(untitled)".to_string(), |t| format!("«{t}»"));
    let whose = match (own, brief) {
        (true, _) => "your task",
        (false, Some(_)) => "the user's work in the project",
        (false, None) => "the user's work in the project, on another model server (you see its state only)",
    };
    let mut parts = vec![now(info, brief)];
    match &work.git {
        Some(git) => parts.extend(in_git(git)),
        None if work.why.is_empty() => {}
        None => parts.push(work.why.clone()),
    }
    if work.finished {
        parts.push("can be archived: closing it loses nothing".into());
    }
    format!("{} {title} — {whose}: {}", work.id, parts.join("; "))
}

/// The question a task's turn ended with, asked in words (#1280), while
/// it rests from that turn.
pub(super) fn asked(b: &Brief) -> Option<&str> {
    b.asks.as_deref().filter(|_| b.state != nova_agent::wire::State::Working)
}

/// What it does now: its brief's word, else its listed state.
fn now(info: Option<&SessionInfo>, brief: Option<&Brief>) -> String {
    let Some(b) = brief else { return info.map_or("unknown", |s| state(s.state)).to_string() };
    if let Some(w) = b.pending.first() {
        return format!("waits for the user: {}", w.what);
    }
    if let Some(question) = asked(b) {
        return format!("waits for the user's answer: {question}");
    }
    if let Some(at) = b.resume_at {
        return format!("stopped by the subscription's limit, goes on by itself at {} (not failed)", local_clock(at));
    }
    if let Some(error) = &b.error {
        return format!("failed: {error}");
    }
    if b.stopped {
        return "stopped by the user before it finished".into();
    }
    match b.state {
        nova_agent::wire::State::Working => match b.step() {
            Some(step) => format!("working, now: {step}"),
            None => "working".into(),
        },
        s => match b.progress() {
            Some(p) if p.done < p.total => format!("{}, plan {}/{} (steps left)", state(s), p.done, p.total),
            _ => format!("{} — done", state(s)),
        },
    }
}

/// Its work in git, in parts.
fn in_git(g: &Git) -> Vec<String> {
    let mut parts = Vec::new();
    let tree = if g.own_tree { " (its own worktree)" } else { "" };
    parts.push(match g.branch.as_str() {
        "" => format!("detached HEAD{tree}"),
        b => format!("branch {b}{tree}"),
    });
    if g.changed > 0 {
        parts.push(format!("{} uncommitted files", g.changed));
    }
    let main = if g.main.is_empty() { "the main branch" } else { g.main.as_str() };
    match (g.made, g.ahead) {
        (Some(0), 0) => parts.push("no commits yet".into()),
        (_, 0) if !g.main.is_empty() => parts.push(format!("all its commits are in {main}")),
        (_, 0) => {}
        (_, n) => parts.push(format!("{n} commits not in {main}")),
    }
    if g.unpushed > 0 {
        parts.push(format!("{} commits not pushed", g.unpushed));
    }
    match (&g.pull, g.pulls_unknown.is_empty()) {
        (Some(p), _) => {
            let state = match (p.state, p.draft) {
                (PullState::Merged, _) => "merged",
                (PullState::Closed, _) => "closed without merging",
                (PullState::Open, true) => "open, a draft",
                (PullState::Open, false) => "open",
            };
            let mut said = format!("PR #{} {state}", p.number);
            // The train's labels speak of a pull request still to go: a
            // merged or closed one keeps its label, and «waits for the merge
            // train» was said of one merged already.
            let open = p.state == PullState::Open;
            if open && p.labels.iter().any(|l| l == "train-red") {
                said.push_str(", labelled train-red (its merge-train batch failed twice: fix it and label train again)");
            } else if open && p.labels.iter().any(|l| l == "train") {
                said.push_str(", labelled train (waits for the merge train)");
            }
            parts.push(said);
        }
        (None, false) => parts.push(format!("pull requests unknown: {}", g.pulls_unknown)),
        (None, true) if g.ahead > 0 || g.made.is_some_and(|m| m > 0) => parts.push("no pull request".into()),
        (None, true) => {}
    }
    parts
}

#[cfg(test)]
mod tests {
    use super::super::tests::{brief, info, Fake};
    use super::*;
    use crate::tools::ToolSet;
    use nova_agent::{wire::State, work::Pull, Waiting};
    use std::sync::{Arc, Mutex};

    fn git(branch: &str, made: Option<usize>, ahead: usize, pull: Option<(u32, PullState, &str)>) -> Git {
        let pull = pull.map(|(number, state, label)| Pull { number, title: String::new(), branch: branch.into(), state, draft: false, labels: vec![label.into()], merged_as: None });
        Git { branch: branch.into(), own_tree: made.is_some(), main: "origin/main".into(), made, ahead, pull, ..Git::default() }
    }

    /// Dispatcher 1 of project «p1»; its tasks 5 (waits), 6 (failed), 8
    /// (done and merged); the user's chat 7.
    fn status() -> (String, Arc<Mutex<Vec<Request>>>) {
        let seen = Arc::new(Mutex::new(Vec::new()));
        let reply = move |req: &Request| -> Result<Message, String> {
            Ok(match req {
                Request::List => {
                    let mut me = info(1, None);
                    (me.role, me.project) = (nova_agent::wire::Role::Dispatcher, Some("p1".into()));
                    Message::Sessions { sessions: vec![me, info(5, Some(1)), info(6, Some(1)), info(7, None), info(8, Some(1))], limits: vec![] }
                }
                Request::Brief { id } => {
                    let mut b = brief(*id);
                    match id {
                        5 => b.pending = vec![Waiting { id: "a1".into(), what: "Вопрос: какой порт?".into(), reason: None, asked: String::new(), tool: None }],
                        6 => (b.state, b.error) = (State::Idle, Some("cargo test failed".into())),
                        _ => b.state = State::Idle,
                    }
                    Message::Brief { brief: b }
                }
                Request::Work { project } => {
                    assert_eq!(project.as_deref(), Some("p1"), "its own project");
                    let mut merged = Work { id: 8, git: Some(git("nova/s8", Some(2), 0, Some((990, PullState::Merged, "")))), ..Work::default() };
                    merged.finished = true;
                    let open = Work { id: 6, git: Some(git("nova/s6", Some(1), 1, Some((991, PullState::Open, "train")))), ..Work::default() };
                    let chat = Work { id: 7, why: "not in git".into(), ..Work::default() };
                    let mut waits = Work { id: 5, git: Some(git("nova/s5", Some(0), 0, None)), ..Work::default() };
                    waits.git.as_mut().unwrap().changed = 3;
                    Message::Work { sessions: vec![waits, open, chat, merged] }
                }
                _ => Message::Ok,
            })
        };
        let d = Dispatch::new(Box::new(Fake { seen: seen.clone(), reply: Box::new(reply) }), Some(1));
        (super::super::tests::said(d.call("project_status", &serde_json::json!({}))), seen)
    }

    #[test]
    fn each_session_of_the_project_says_its_state_its_work_and_whether_it_may_go() {
        let (said, seen) = status();
        let line = |id: &str| said.lines().find(|l| l.starts_with(id)).unwrap_or_else(|| panic!("{id}: {said}")).to_string();
        let waits = line("5 ");
        assert!(waits.contains("your task: waits for the user: Вопрос: какой порт?") && waits.contains("3 uncommitted files") && waits.contains("no commits yet"), "{waits}");
        let failed = line("6 ");
        assert!(failed.contains("failed: cargo test failed") && failed.contains("1 commits not in origin/main"), "{failed}");
        assert!(failed.contains("PR #991 open, labelled train (waits for the merge train)"), "{failed}");
        let chat = line("7 ");
        assert!(chat.contains("the user's work in the project:") && chat.contains("not in git"), "{chat}");
        let merged = line("8 ");
        assert!(merged.contains("— done") && merged.contains("all its commits are in origin/main") && merged.contains("PR #990 merged"), "{merged}");
        assert!(merged.contains("can be archived"), "{merged}");
        let seen = seen.lock().unwrap();
        assert!(seen.iter().any(|r| matches!(r, Request::Brief { id: 7 })), "the user's work in the project is read too: {seen:?}");
    }

    #[test]
    fn the_projects_plan_goes_first_and_a_session_names_the_work_it_does() {
        let project = |open: bool| {
            let reply = move |req: &Request| -> Result<Message, String> {
                Ok(match req {
                    Request::List => Message::Sessions { sessions: vec![info(1, None), info(5, Some(1))], limits: vec![] },
                    Request::Brief { id } => Message::Brief { brief: brief(*id) },
                    Request::Work { .. } if open => Message::Work { sessions: vec![Work { id: 5, why: "not in git".into(), ..Work::default() }] },
                    Request::Work { .. } => Message::Work { sessions: vec![] },
                    Request::Board { .. } => Message::Board { board: Box::new(crate::tools::board::said::tests::view(Some(1))), wrote: String::new() },
                    _ => Message::Ok,
                })
            };
            let d = Dispatch::new(Box::new(Fake { seen: Default::default(), reply: Box::new(reply) }), Some(1)).with_project(Some("p1".into()));
            super::super::tests::said(d.call("project_status", &serde_json::json!({})))
        };
        let said = project(true);
        let lines: Vec<&str> = said.lines().collect();
        assert_eq!(lines[0], "The project's plan. Goal: Сайт открывается за секунду", "{said}");
        assert!(lines[1].starts_with("- w1 «контракт» — task 5, at work") && lines[2].starts_with("- w2 «клиент» — planned"), "{said}");
        assert_eq!(lines[3], "1 note stands on the board: plan reads it.", "{said}");
        assert!(lines[4].starts_with("1 open in this project."), "{said}");
        assert!(lines[5].starts_with("5 «задача 5» — your task:") && lines[5].ends_with("; does work w1 of the plan"), "{said}");
        let none_open = project(false);
        assert!(none_open.starts_with("The project's plan.") && none_open.ends_with("No tasks or chats are open in this project."), "{none_open}");
    }

    #[test]
    fn a_merged_pull_request_does_not_wait_for_the_train_whatever_its_label() {
        let said = |state, label| in_git(&git("nova/s2", Some(1), 0, Some((995, state, label)))).join("; ");
        let merged = said(PullState::Merged, "train");
        assert!(merged.contains("PR #995 merged") && !merged.contains("train"), "{merged}");
        assert!(!said(PullState::Closed, "train-red").contains("train"));
        assert!(said(PullState::Open, "train").contains("labelled train (waits for the merge train)"));
    }

    #[test]
    fn without_github_the_pull_requests_are_said_unknown_and_why() {
        let mut g = git("nova/s2", Some(1), 1, None);
        g.pulls_unknown = "GitHub for agents is off".into();
        let parts = in_git(&g);
        assert!(parts.iter().any(|p| p == "pull requests unknown: GitHub for agents is off"), "{parts:?}");
        let tool = Dispatch::new(Box::new(Fake { seen: Default::default(), reply: Box::new(|_| Ok(Message::Ok)) }), Some(1)).status_tools();
        assert_eq!(tool[0]["name"], "project_status");
    }

    /// Ревью-2: Диспетчер снял у задачи 5 работу w1 и дал ей w2 — `project_status`
    /// называет работой задачи ту, что идёт (без `end`, как `Board::item_of`), а не снятую.
    #[test]
    fn review2_a_session_names_the_work_it_does_now_not_one_taken_off_it() {
        use nova_agent::{board::End, ledger::Status};
        let reply = move |req: &Request| -> Result<Message, String> {
            Ok(match req {
                Request::List => Message::Sessions { sessions: vec![info(1, None), info(5, Some(1))], limits: vec![] },
                Request::Brief { id } => Message::Brief { brief: brief(*id) },
                Request::Work { .. } => Message::Work { sessions: vec![Work { id: 5, why: "not in git".into(), ..Work::default() }] },
                Request::Board { .. } => {
                    let mut view = crate::tools::board::said::tests::view(Some(1));
                    let (w1, w2) = (view.works.iter().position(|w| w.item.id == "w1").unwrap(), view.works.iter().position(|w| w.item.id == "w2").unwrap());
                    assert_eq!(view.works[w1].item.session, Some(5), "w1 was task 5's");
                    view.works[w1].item.end = Some(End { status: Status::Dropped, why: "снята".into(), at: 1 });
                    view.works[w2].item.session = Some(5);
                    Message::Board { board: Box::new(view), wrote: String::new() }
                }
                _ => Message::Ok,
            })
        };
        let d = Dispatch::new(Box::new(Fake { seen: Default::default(), reply: Box::new(reply) }), Some(1)).with_project(Some("p1".into()));
        let said = super::super::tests::said(d.call("project_status", &serde_json::json!({})));
        let line = said.lines().find(|l| l.starts_with("5 ")).unwrap_or_else(|| panic!("{said}"));
        assert!(line.ends_with("; does work w2 of the plan"), "task 5 is said to do the work taken off it: {line}");
    }
}
