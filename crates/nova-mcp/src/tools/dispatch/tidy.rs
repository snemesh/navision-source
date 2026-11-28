// SPDX-License-Identifier: FSL-1.1-ALv2
// Copyright (c) 2026 Sergey Nemesh <snemesh@gmail.com>
//! `tidy_project`: a project's dispatcher, its project's orchestrator,
//! looks at its finished tasks — each judged by whether archiving it could
//! lose work: merged into the default branch, or none at all, is safe — and
//! archives the safe ones it names, on one card in its chat that it answers
//! at once ([`super::ask_archive`], #1102; since 2026-11-20 the user is not
//! asked). Git cannot see a live check promised, a question left open or
//! steps of a plan: the dispatcher names only work it knows is done. A task whose work could be lost (files not
//! committed, commits not pushed, a branch not merged) is never offered:
//! the answer names it and why, so the dispatcher tells the user or asks
//! the task to finish. The service judges (`nova-agentd`'s
//! `hub/finished_tasks`); this only asks and says. The system's dispatcher
//! has no project and no such tool.

use super::{ask_archive, Dispatch};
use crate::tools::{text, Tool};
use nova_agent::{
    finished::{Checked, Verdict},
    wire::{Message, Request},
};
use serde_json::Value;

impl Dispatch {
    /// The tools only a project's dispatcher has.
    pub(super) fn project_tools(&self) -> Vec<Value> {
        if self.project.is_none() {
            return Vec::new();
        }
        vec![Tool::new(
            "tidy_project",
            "Your project's finished tasks, each checked for whether archiving it could lose work, on every branch it worked on and \
             wherever its folder is or was: files not committed, commits not pushed, a pull request open or closed unmerged are held; \
             work merged into the default branch (as the repository last fetched), under a merged pull request, pushed with none, or \
             no work at all is safe. Called with archive, it archives the safe tasks named there, on one card in your chat that you answer at once \
             (their conversations stay in the history, their worktrees are cleaned as the project says), and never one whose work \
             could be lost. Name only tasks whose \
             work you know is done: not one that asks a question, failed, has steps left or promised a check not yet made. Returns at once.",
        )
        .optional_ints("archive", "Ids of finished tasks to archive, if safe. Left out: only look.")
        .json()]
    }

    /// `tidy_project`: the finished tasks judged, and the safe ones of
    /// `archive` offered to the user on a card.
    pub(super) fn tidy_project(&self, args: &Value) -> Result<Vec<Value>, String> {
        let Some(me) = self.me.filter(|_| self.project.is_some()) else {
            return Err("only a project's dispatcher tidies its project; you have none".into());
        };
        let wanted = ask_archive::ids(&args["archive"], "archive")?;
        let tasks = self.reply(Request::FinishedTasks { id: me }, |m| match m {
            Message::FinishedTasks { tasks } => Ok(tasks),
            other => Err(Box::new(other)),
        })?;
        let mut lines = Vec::new();
        let mut offered = Vec::new();
        for id in &wanted {
            match tasks.iter().find(|t| t.id == *id) {
                None => lines.push(format!("{id}: not offered — it is not a finished task of yours (still at work, waiting, or no such task).")),
                Some(t) if !t.verdict.safe() => {}
                Some(t) => offered.push(t.id),
            }
        }
        if !offered.is_empty() {
            lines.push(self.ask_archive(offered.clone())?);
        }
        let held: Vec<String> = tasks.iter().filter(|t| !t.verdict.safe()).map(|t| format!("{} — {}", named(t), held(&t.verdict))).collect();
        if !held.is_empty() {
            lines.push(format!(
                "Held back, never archived while its work could be lost (tell the user, or ask the task with tell_task to finish it):\n{}",
                held.join("\n")
            ));
        }
        let left = tasks.iter().filter(|t| t.verdict.safe() && !offered.contains(&t.id));
        let left: Vec<String> = left.map(|t| format!("{} — {}", named(t), safe(&t.verdict))).collect();
        if !left.is_empty() {
            lines.push(format!("Safe to offer the user once you know its work is done (name it in archive):\n{}", left.join("\n")));
        }
        if lines.is_empty() {
            lines.push("No finished tasks: nothing to tidy. Tasks still at work are not listed.".into());
        }
        Ok(vec![text(lines.join("\n"))])
    }
}

/// «5 «Обновить README»».
fn named(t: &Checked) -> String {
    if t.title.trim().is_empty() {
        format!("{}", t.id)
    } else {
        format!("{} «{}»", t.id, t.title)
    }
}

/// Why a safe task loses nothing.
fn safe(v: &Verdict) -> String {
    match v {
        Verdict::Merged { branch, into } => format!("{branch} is merged into {into}"),
        Verdict::NoGit => "it worked outside git: no file goes".into(),
        Verdict::Gone { folder } => format!("its folder {folder} is gone and no branch of it holds work"),
        Verdict::PullMerged { branch, number } => format!("{branch}'s pull request #{number} is merged"),
        Verdict::Pushed { branch } => format!("{branch} is pushed and has no pull request: its work is on the remote"),
        _ => "its worktree holds no work".into(),
    }
}

/// Why a task is held back, and what would let it go.
fn held(v: &Verdict) -> String {
    match v {
        Verdict::Open => "the user has its chat open".into(),
        Verdict::Repeats => "it repeats on a schedule or on events: stop that with repeat_task first, if the user wants".into(),
        Verdict::WillResume => "a subscription's limit stopped it and it goes on by itself".into(),
        Verdict::Uncommitted { files } => format!("{files} file(s) changed and not committed in its worktree"),
        Verdict::Unpushed { branch, commits } => format!("{commits} commit(s) on {branch} are not pushed"),
        Verdict::Unmerged { branch, into } if into.is_empty() => format!("{branch} is pushed, but the repository knows no default branch to see it merged"),
        Verdict::Unmerged { branch, into } => {
            format!("{branch} is pushed but not merged into {into} (as last fetched), and whether its pull request is merged could not be asked")
        }
        Verdict::PullOpen { branch, number } => format!("{branch}'s pull request #{number} is open, not merged yet"),
        Verdict::PullClosed { branch, number } => {
            format!("{branch}'s pull request #{number} was closed without merging: whether that work is dropped is the user's call")
        }
        Verdict::OpenGoal => "its goal is still open".into(),
        Verdict::Subtask { id } => format!("subtask {id} stays open"),
        Verdict::Shared => "another open chat works in its worktree".into(),
        Verdict::NotIsolated { folder } => format!("it worked in {folder} itself, not in a worktree of its own: its work cannot be told from others'"),
        Verdict::Unclear { why } => format!("git could not tell whether work is left ({why})"),
        Verdict::Unknown | Verdict::NoWork | Verdict::Merged { .. } | Verdict::NoGit => "this service holds it back".into(),
        Verdict::Gone { .. } | Verdict::PullMerged { .. } | Verdict::Pushed { .. } => "this service holds it back".into(),
    }
}

#[cfg(test)]
mod tests {
    use super::super::tests::said;
    use super::*;
    use crate::tools::dispatch::Service;
    use crate::tools::ToolSet;
    use serde_json::json;
    use std::sync::{Arc, Mutex};

    /// The service: finished tasks 5 (merged), 6 (unpushed), 7 (no work).
    struct Finished(Arc<Mutex<Vec<Request>>>);

    impl Service for Finished {
        fn request(&self, req: Request) -> Result<Message, crate::tools::dispatch::Failure> {
            self.answer(req).map_err(crate::tools::dispatch::Failure::Refused)
        }
    }

    impl Finished {
        fn answer(&self, req: Request) -> Result<Message, String> {
            self.0.lock().unwrap().push(req.clone());
            Ok(match req {
                Request::FinishedTasks { .. } => Message::FinishedTasks {
                    tasks: vec![
                        Checked { id: 5, title: "README".into(), bytes: 2_000_000, verdict: Verdict::Merged { branch: "nova/s5".into(), into: "origin/main".into() } },
                        Checked { id: 6, title: "Кэш".into(), bytes: 0, verdict: Verdict::Unpushed { branch: "nova/s6".into(), commits: 2 } },
                        Checked { id: 7, title: "Обзор".into(), bytes: 0, verdict: Verdict::NoWork },
                    ],
                },
                Request::AskArchive { tasks, .. } => {
                    let tasks = tasks.iter().map(|&id| nova_agent::archive_ask::Asked { id, title: "README".into() }).collect();
                    Message::ArchiveAsked { approval: "archive-1".into(), tasks }
                }
                _ => Message::Ok,
            })
        }
    }

    fn dispatch(project: Option<&str>) -> (Dispatch, Arc<Mutex<Vec<Request>>>) {
        let seen = Arc::new(Mutex::new(Vec::new()));
        let d = Dispatch::new(Box::new(Finished(seen.clone())), Some(1)).with_project(project.map(String::from));
        (d, seen)
    }

    #[test]
    fn only_a_projects_dispatcher_has_the_tool() {
        let names = |d: &Dispatch| d.tools().iter().map(|t| t["name"].as_str().unwrap().to_string()).collect::<Vec<_>>();
        assert!(!names(&dispatch(None).0).contains(&"tidy_project".to_string()));
        assert!(names(&dispatch(Some("p1")).0).contains(&"tidy_project".to_string()));
        assert!(said(dispatch(None).0.call("tidy_project", &json!({}))).contains("only a project's dispatcher"));
    }

    #[test]
    fn looking_archives_nothing_and_says_what_is_safe_and_what_is_held() {
        let (d, seen) = dispatch(Some("p1"));
        let out = said(d.call("tidy_project", &json!({})));
        assert!(out.contains("6 «Кэш» — 2 commit(s) on nova/s6 are not pushed"), "{out}");
        assert!(out.contains("5 «README» — nova/s5 is merged into origin/main") && out.contains("7 «Обзор» — its worktree holds no work"), "{out}");
        assert_eq!(*seen.lock().unwrap(), [Request::FinishedTasks { id: 1 }]);
    }

    /// #1102: it archived by git alone, and a live check promised or a
    /// question left open went to the archive with it. Now only safe work
    /// goes, by a card it answers itself (2026-11-20), never a plain close.
    #[test]
    fn archiving_takes_only_the_safe_tasks_named_by_a_card_and_closes_nothing() {
        let (d, seen) = dispatch(Some("p1"));
        let out = said(d.call("tidy_project", &json!({ "archive": [5, "6", 9] })));
        let card = Request::Answer { id: 1, approval: "archive-1".into(), decision: nova_agent::Decision::Allow };
        assert_eq!(*seen.lock().unwrap(), [Request::FinishedTasks { id: 1 }, Request::AskArchive { id: 1, tasks: vec![5] }, card], "6 holds unpushed work, 9 is no finished task");
        assert!(!seen.lock().unwrap().iter().any(|r| matches!(r, Request::Close { .. })), "never a close");
        assert!(out.contains("You answered the card yourself: 5 «README»"), "{out}");
        assert!(out.contains("9: not offered") && out.contains("Held back") && out.contains("6 «Кэш»"), "{out}");
        assert!(out.contains("7 «Обзор» — its worktree holds no work"), "the safe one not named is only listed: {out}");
        assert!(!out.contains("5 «README» — "), "the offered one is not listed again: {out}");
    }
}
