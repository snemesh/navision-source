// SPDX-License-Identifier: FSL-1.1-ALv2
// Copyright (c) 2026 Sergey Nemesh <snemesh@gmail.com>
//! `archived_tasks` and `reopen_task`: the dispatcher's way back from the
//! archive. `close_task` and `tidy_project` archive; a task archived by
//! mistake, or one the user wants again, comes back here with its whole
//! conversation, as the window's «Вернуть» brings it. The service decides
//! what is the dispatcher's to see and bring back — its tasks, and for a
//! project's dispatcher its project's sessions (`nova-agentd`'s
//! `hub/archive`) — and makes a worktree the archive removed again; this
//! lists, asks and says what became of it.

use super::{local_clock, Dispatch};
use crate::tools::{text, Tool};
use nova_agent::{
    wire::{ClosedAt, Message, Request, SessionInfo},
    worktree::{Back, TreeBack},
};
use serde_json::Value;

/// The most archived tasks listed: a list read in one breath; `find`
/// narrows it, and the rest are named by count.
const MOST: usize = 30;

impl Dispatch {
    /// The archive's tools.
    pub(super) fn archive_tools(&self, id: &str) -> Vec<Value> {
        vec![
            Tool::new(
                "archived_tasks",
                "Your archived tasks (for a project's dispatcher: the project's), the latest first: id, title, when each was \
                 archived and where it worked. For a task the user wants back from the archive, or one archived by mistake; \
                 reopen_task brings it back. Returns at once.",
            )
            .optional("find", "string", "Words of the title to look for; left out: the latest.")
            .read_only()
            .json(),
            Tool::new(
                "reopen_task",
                "Bring an archived task back to your tasks, as the user's «Вернуть» does: asleep, with its whole conversation; \
                 its worktree is made again from its branch if the archive removed it, and the answer says what became of it. \
                 Then tell_task wakes it with what is left to do. When the user asks to bring a task back, or you archived one \
                 by mistake (its work was not done). Returns at once.",
            )
            .arg("id", "integer", id)
            .json(),
        ]
    }

    /// `archived_tasks`: the archive as the service cuts it for this dispatcher.
    pub(super) fn archived_tasks(&self, args: &Value) -> Result<Vec<Value>, String> {
        let (sessions, closed_at) = self.archived()?;
        let find = args["find"].as_str().map(str::trim).filter(|f| !f.is_empty()).map(str::to_lowercase);
        let found: Vec<&SessionInfo> = sessions.iter().filter(|s| find.as_ref().is_none_or(|f| s.title.to_lowercase().contains(f.as_str()))).collect();
        if found.is_empty() {
            return Ok(vec![text(match find {
                Some(f) => format!("No archived task of yours has «{f}» in its title."),
                None => "No archived tasks of yours.".to_string(),
            })]);
        }
        let when = |id: u64| closed_at.iter().find(|c| c.id == id).map(|c| c.at);
        let mut lines: Vec<String> = found.iter().take(MOST).map(|s| line(s, when(s.id))).collect();
        if found.len() > MOST {
            lines.push(format!("…and {} older; name words of the title in find to look among them.", found.len() - MOST));
        }
        lines.push("reopen_task brings one back.".into());
        Ok(vec![text(lines.join("\n"))])
    }

    /// `reopen_task`: task `id` back from the archive, and what became of its worktree.
    pub(super) fn reopen_task(&self, args: &Value) -> Result<Vec<Value>, String> {
        let id = self.task(args)?;
        if self.sessions()?.iter().any(|s| s.id == id) {
            return Ok(vec![text(format!("Task {id} is not archived: it is in your tasks; tell_task reaches it."))]);
        }
        let tree = self.reply(Request::Reopen { id, report: true }, |m| match m {
            Message::Reopened { tree, .. } => Ok(tree),
            // An older service: back, nothing said of its worktree.
            Message::Ok => Ok(None),
            other => Err(Box::new(other)),
        })?;
        let back = self.sessions()?.into_iter().find(|s| s.id == id);
        let named = back.as_ref().map(|s| format!("{id} «{}»", s.title)).unwrap_or_else(|| id.to_string());
        let mut said = format!("Task {named} is back from the archive, asleep, with its whole conversation; tell_task wakes it.");
        match (&tree, &back) {
            (Some(tree), _) => said.push_str(&format!(" {}", worktree(tree))),
            (None, Some(s)) => said.push_str(&format!(" It works in {}.", s.cwd)),
            (None, None) => {}
        }
        Ok(vec![text(said)])
    }

    /// The archive: its sessions and when each was archived.
    fn archived(&self) -> Result<(Vec<SessionInfo>, Vec<ClosedAt>), String> {
        self.reply(Request::Archive, |m| match m {
            Message::Archive { sessions, closed_at } => Ok((sessions, closed_at)),
            other => Err(Box::new(other)),
        })
    }
}

/// «157 «Разбор очереди CI/CD» — archived 11.11 13:18; worked in /home/u/p».
fn line(s: &SessionInfo, at: Option<i64>) -> String {
    let title = if s.title.trim().is_empty() { "(untitled)" } else { s.title.as_str() };
    let when = at.map(|at| format!("archived {}; ", local_clock(at))).unwrap_or_default();
    format!("{} «{title}» — {when}worked in {}", s.id, s.cwd)
}

/// What became of a reopened task's worktree, honestly.
fn worktree(t: &TreeBack) -> String {
    let (path, branch) = (&t.path, &t.branch);
    match &t.how {
        Back::There => format!("Its worktree {path} (branch {branch}) is where it was."),
        Back::FromBranch => format!("The archive had removed its worktree: it is made again at {path} from branch {branch}, with its commits."),
        Back::Fresh => format!(
            "The archive had removed its worktree and branch {branch} (nothing unmerged was in them): a new worktree is made at {path} \
             from the repository's HEAD, so its earlier changes are only what was merged."
        ),
        Back::Lost { why, cwd } => format!(
            "Its worktree {path} could not be made again ({why}): it now works in {cwd}, the repository's folder, in a new \
             conversation of its agent; its messages so far stay in the chat."
        ),
        Back::Unknown => format!("Whether its worktree {path} is there could not be told: look with task_status before telling it."),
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

    /// The service: archived 157 and 160, open 5; 157 comes back with its
    /// worktree made again from its branch.
    struct Archived {
        seen: Arc<Mutex<Vec<Request>>>,
        back: Mutex<bool>,
        answer: Message,
    }

    fn task(id: u64, title: &str, cwd: &str) -> SessionInfo {
        serde_json::from_value(json!({ "id": id, "provider": "claude", "cwd": cwd, "state": "asleep", "title": title, "parent": 1 })).unwrap()
    }

    impl Service for Archived {
        fn request(&self, req: Request) -> Result<Message, crate::tools::dispatch::Failure> {
            self.answer(req).map_err(crate::tools::dispatch::Failure::Refused)
        }
    }

    impl Archived {
        fn answer(&self, req: Request) -> Result<Message, String> {
            self.seen.lock().unwrap().push(req.clone());
            Ok(match req {
                Request::List => {
                    let mut open = vec![task(5, "Открытая", "/p")];
                    if *self.back.lock().unwrap() {
                        open.push(task(157, "Разбор очереди CI/CD", "/p/.nova/worktrees/s157"));
                    }
                    Message::Sessions { sessions: open, limits: vec![] }
                }
                Request::Archive => Message::Archive {
                    sessions: vec![task(157, "Разбор очереди CI/CD", "/p/.nova/worktrees/s157"), task(160, "Сайдбар", "/p")],
                    closed_at: vec![ClosedAt { id: 157, at: 1_794_399_500_000 }, ClosedAt { id: 160, at: 1_794_399_501_000 }],
                },
                Request::Reopen { id: 157, report: true } => {
                    *self.back.lock().unwrap() = true;
                    self.answer.clone()
                }
                Request::Reopen { id, .. } => return Err(format!("not by the dispatcher's door: session {id} is not the dispatcher's task")),
                _ => Message::Ok,
            })
        }
    }

    fn dispatch(answer: Message) -> (Dispatch, Arc<Mutex<Vec<Request>>>) {
        let seen = Arc::new(Mutex::new(Vec::new()));
        (Dispatch::new(Box::new(Archived { seen: seen.clone(), back: Mutex::new(false), answer }), Some(1)), seen)
    }

    fn from_branch() -> Message {
        let tree = TreeBack { path: "/p/.nova/worktrees/s157".into(), branch: "nova/s157".into(), how: Back::FromBranch };
        Message::Reopened { id: 157, tree: Some(tree) }
    }

    #[test]
    fn the_archive_lists_each_task_with_when_it_went_there() {
        let (d, _) = dispatch(Message::Ok);
        let out = said(d.call("archived_tasks", &json!({})));
        assert!(out.contains("157 «Разбор очереди CI/CD» — archived ") && out.contains("; worked in /p/.nova/worktrees/s157"), "{out}");
        assert!(out.contains("160 «Сайдбар»") && out.ends_with("reopen_task brings one back."), "{out}");
        let found = said(d.call("archived_tasks", &json!({ "find": "ci/cd" })));
        assert!(found.contains("157") && !found.contains("160"), "{found}");
        assert!(said(d.call("archived_tasks", &json!({ "find": "почта" }))).contains("No archived task of yours has «почта»"));
    }

    #[test]
    fn a_task_comes_back_and_its_worktree_is_said() {
        let (d, seen) = dispatch(from_branch());
        let out = said(d.call("reopen_task", &json!({ "id": "157" })));
        assert!(out.starts_with("Task 157 «Разбор очереди CI/CD» is back from the archive") && out.contains("tell_task wakes it"), "{out}");
        assert!(out.contains("made again at /p/.nova/worktrees/s157 from branch nova/s157, with its commits"), "{out}");
        assert!(seen.lock().unwrap().contains(&Request::Reopen { id: 157, report: true }), "the answer waits for the worktree");
        let open = said(d.call("reopen_task", &json!({ "id": 5 })));
        assert!(open.contains("not archived"), "{open}");
        assert!(said(d.call("reopen_task", &json!({ "id": 1 }))).contains("that is you"));
        let refused = said(d.call("reopen_task", &json!({ "id": 160 })));
        assert!(refused.starts_with("error: not by the dispatcher's door"), "the service's word: {refused}");
    }

    #[test]
    fn a_worktree_that_could_not_come_back_is_said_plainly() {
        let lost = TreeBack { path: "/p/.nova/worktrees/s157".into(), branch: "nova/s157".into(), how: Back::Lost { why: "git failed".into(), cwd: "/p".into() } };
        let (d, _) = dispatch(Message::Reopened { id: 157, tree: Some(lost) });
        let out = said(d.call("reopen_task", &json!({ "id": 157 })));
        assert!(out.contains("could not be made again (git failed): it now works in /p"), "{out}");
        let fresh = TreeBack { how: Back::Fresh, ..from_branch_tree() };
        assert!(worktree(&fresh).contains("only what was merged"));
        let (d, _) = dispatch(Message::Ok);
        let older = said(d.call("reopen_task", &json!({ "id": 157 })));
        assert!(older.ends_with("It works in /p/.nova/worktrees/s157."), "an older service says nothing of it: {older}");
    }

    fn from_branch_tree() -> TreeBack {
        match from_branch() {
            Message::Reopened { tree: Some(t), .. } => t,
            _ => unreachable!(),
        }
    }
}
