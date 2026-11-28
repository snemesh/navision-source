// SPDX-License-Identifier: FSL-1.1-ALv2
// Copyright (c) 2026 Sergey Nemesh <snemesh@gmail.com>
//! `chat_status` and `close_chat`: the dispatcher's eyes and broom over
//! every chat it can see, not only the tasks it started. The user talks to
//! the voice instead of looking at the sidebar, so «what is that chat
//! doing?» and «sort out the old ones and close them» are its to answer:
//! any chat or task in its list — the user's own chats, other dispatchers'
//! tasks, their subtasks — read as its own (state, plan, what waits for the
//! user, latest answer, the subtasks under it), and archived only once its
//! work is done. A chat on another model server than the dispatcher's
//! keeps its words there: its state only. The service decides what is in
//! reach and what is done (`nova-agentd`'s `hub/door`, `hub/close_done`);
//! this asks and says.

use super::{project, runner, state, status, task_line, Dispatch};
use crate::tools::{text, Tool};
use nova_agent::{
    finished::DoneCheck,
    wire::{Message, Request, SessionInfo},
};
use serde_json::Value;

/// How deep subtasks are followed under a chat: deeper than they nest.
const DEPTH: usize = 8;

impl Dispatch {
    pub(super) fn chat_tools(&self, id: &str) -> Vec<Value> {
        vec![
            Tool::new(
                "chat_status",
                "Any chat or task in your tasks list in detail — yours, the user's own chats, another dispatcher's tasks: whose it is, \
                 its state, plan, the questions and permissions that wait for the user, its error and latest answer, and the subtasks \
                 under it with their states. A chat on another model server than yours shows its state only: its words stay there. For \
                 the user's questions about a chat you did not start, and before you archive one. Returns at once.",
            )
            .arg("id", "integer", id)
            .read_only()
            .json(),
            Tool::new(
                "close_chat",
                "Archive a chat or task — the user's own chat, another dispatcher's task, or yours — only once its work is done. The \
                 service checks that its turn is over, nothing waits for the user (no question, no permission, no queue or schedule), \
                 its subtasks are quiet, and in its folder no file is uncommitted, no commit unpushed, and its pull request is merged or \
                 there is none. If anything holds it, nothing is archived and the answer says what. Archived, its conversation is kept \
                 and reopen_task brings it back. Only when the user asks you to tidy up chats or to close one that is not your task; a \
                 task of yours the user names to archive goes by close_task, which asks on a card. check_only looks without \
                 archiving. Takes a few seconds: it asks git and GitHub.",
            )
            .arg("id", "integer", id)
            .optional("check_only", "boolean", "true: only say whether it may go and why; nothing is archived.")
            .json(),
        ]
    }

    /// `chat_status`: chat `id` whole, or by its state when its words stay on another server.
    pub(super) fn chat_status(&self, args: &Value) -> Result<Vec<Value>, String> {
        let id = self.task(args)?;
        let sessions = self.sessions()?;
        let Some(info) = sessions.iter().find(|s| s.id == id) else {
            return Err(format!("no open chat {id} that you can see: tasks lists them; archived_tasks finds an archived one"));
        };
        let me = self.me.and_then(|me| sessions.iter().find(|s| s.id == me));
        let mut out = vec![format!("Chat {id}: {}.", whose(&sessions, info, self.me))];
        match self.brief(id) {
            // A chat, not a task: told «Task 7», the voice called the user's chat its task.
            Ok(b) => out.push(status(&b, Some(info)).replacen("Task ", "Chat ", 1)),
            // Only a chat on another server is out of a brief's reach among those listed.
            Err(_) if me.is_some_and(|m| m.profile != info.profile) => out.push(format!(
                "{} — runs {}, in {}. Its words stay on that server: you see its state only, not its plan, questions or answers.",
                state(info.state),
                runner(info),
                info.cwd
            )),
            Err(err) => return Err(err),
        }
        // None under it: nothing said, or the voice tells «no subtasks» for nothing.
        let under = under(&sessions, id);
        if !under.is_empty() {
            out.push(format!("Subtasks open under it ({}):", under.len()));
            for s in under {
                out.push(match self.brief(s.id) {
                    Ok(b) => format!("  {}", task_line(&b, Some(s))),
                    Err(_) => format!("  {} — {}, {}", s.id, state(s.state), runner(s)),
                });
            }
        }
        Ok(vec![text(out.join("\n"))])
    }

    /// `close_chat`: chat `id` archived once the service finds its work done.
    pub(super) fn close_chat(&self, args: &Value) -> Result<Vec<Value>, String> {
        let id = self.task(args)?;
        let check_only = args["check_only"].as_bool().unwrap_or(false) || args["check_only"].as_str().is_some_and(|s| s.trim() == "true");
        let named = self.sessions()?.into_iter().find(|s| s.id == id).map_or_else(|| format!("Chat {id}"), |s| named(&s));
        let said = self.reply(Request::CloseDone { id, check_only }, |m| match m {
            Message::DoneCheck { check } => Ok(checked(&named, &check)),
            Message::Ok => Ok(format!("{named} is archived: its work was done. Its conversation is kept; reopen_task brings it back.")),
            Message::Kept { why, path, .. } => Ok(format!(
                "{named} is archived: its work was done. Its conversation is kept, reopen_task brings it back; its worktree {path} \
                 is kept: {why}."
            )),
            other => Err(Box::new(other)),
        })?;
        Ok(vec![text(said)])
    }
}

/// «Chat 12 «Экспорт в CSV»», or without a title when it has none (or its words stay on another server).
fn named(s: &SessionInfo) -> String {
    match s.title.trim() {
        "" => format!("Chat {}", s.id),
        t => format!("Chat {} «{t}»", s.id),
    }
}

/// What the check said, in words for the model.
fn checked(named: &str, c: &DoneCheck) -> String {
    let found = if c.facts.is_empty() { String::new() } else { format!(" Found: {}.", c.facts.join("; ")) };
    match c.done {
        true => format!("{named} may be archived: its work is done.{found} Nothing was archived (check_only)."),
        false => format!(
            "{named} is not archived — {}.{found} Say what holds it; a commit, push or merge is the chat's or the user's to do.",
            c.holds.join("; ")
        ),
    }
}

/// Whose chat `info` is, as dispatcher `me` sees its list.
fn whose(sessions: &[SessionInfo], info: &SessionInfo, me: Option<u64>) -> String {
    if project::own(sessions, info.id, me) {
        return "your task".into();
    }
    match info.parent {
        None => "the user's own chat".into(),
        // A parent the list shows is a chat; another dispatcher is never listed.
        Some(p) => match sessions.iter().find(|s| s.id == p) {
            Some(parent) => format!("a subtask of {}", named(parent).replacen("Chat", "chat", 1)),
            None => "a task of another dispatcher".into(),
        },
    }
}

/// The open sessions under `id` in `sessions`, at any depth, nearest first.
fn under(sessions: &[SessionInfo], id: u64) -> Vec<&SessionInfo> {
    let mut out: Vec<&SessionInfo> = Vec::new();
    let mut level = vec![id];
    for _ in 0..DEPTH {
        let fresh = |s: &&SessionInfo| s.id != id && !out.iter().any(|o| o.id == s.id);
        let next: Vec<&SessionInfo> = sessions.iter().filter(|s| s.parent.is_some_and(|p| level.contains(&p))).filter(fresh).collect();
        if next.is_empty() {
            break;
        }
        level = next.iter().map(|s| s.id).collect();
        out.extend(next);
    }
    out
}

#[cfg(test)]
mod tests {
    use super::super::tests::{brief, info, said, Fake};
    use super::*;
    use crate::tools::ToolSet;
    use nova_agent::{
        wire::{Role, State},
        Waiting,
    };
    use serde_json::json;
    use std::sync::{Arc, Mutex};

    /// The system's dispatcher 1; the user's chat 7 (waits for a permission)
    /// and its subtask 8; 9, a task of another dispatcher (20, unlisted);
    /// 10, the user's chat on «Local agent».
    fn chats(close: Message) -> (Dispatch, Arc<Mutex<Vec<Request>>>) {
        let seen = Arc::new(Mutex::new(Vec::new()));
        let reply = move |req: &Request| -> Result<Message, String> {
            Ok(match req {
                Request::List => {
                    let mut me = info(1, None);
                    me.role = Role::Dispatcher;
                    let mut local = info(10, None);
                    (local.profile, local.title, local.state) = (Some("Local agent".into()), String::new(), State::Idle);
                    Message::Sessions { sessions: vec![me, info(7, None), info(8, Some(7)), info(9, Some(20)), local], limits: vec![] }
                }
                Request::Brief { id: 10 } => return Err("not by the dispatcher's door: session 10 runs on another model server: its words stay there".into()),
                Request::Brief { id } => {
                    let mut b = brief(*id);
                    if *id == 7 {
                        b.pending = vec![Waiting { id: "a1".into(), what: "$ git push".into(), reason: None, asked: String::new(), tool: None }];
                        b.text = "Готово, осталось отправить.".into();
                    }
                    Message::Brief { brief: b }
                }
                Request::CloseDone { .. } => close.clone(),
                _ => Message::Ok,
            })
        };
        let d = Dispatch::new(Box::new(Fake { seen: seen.clone(), reply: Box::new(reply) }), Some(1));
        (d, seen)
    }

    #[test]
    fn any_chat_is_read_whole_with_its_subtasks_and_one_on_another_server_by_its_state_only() {
        let (d, _) = chats(Message::Ok);
        let out = said(d.call("chat_status", &json!({ "id": 7 })));
        assert!(out.starts_with("Chat 7: the user's own chat."), "{out}");
        assert!(out.contains("Waits for permission [approval a1]: $ git push") && out.contains("Latest answer: Готово, осталось отправить."), "{out}");
        assert!(out.contains("Subtasks open under it (1):\n  8 «задача 8» — waiting for permission"), "{out}");
        let task = said(d.call("chat_status", &json!({ "id": "9" })));
        assert!(task.starts_with("Chat 9: a task of another dispatcher.") && !task.contains("Subtasks"), "{task}");
        assert_eq!(said(d.call("task_status", &json!({ "id": 7 }))), out, "a chat asked as a task is said as a chat");
        let sub = said(d.call("chat_status", &json!({ "id": 8 })));
        assert!(sub.starts_with("Chat 8: a subtask of chat 7 «задача 7»."), "{sub}");
        let local = said(d.call("chat_status", &json!({ "id": 10 })));
        assert!(local.contains("idle (its turn is over) — runs on «Local agent»") && local.contains("you see its state only"), "{local}");
        assert!(said(d.call("chat_status", &json!({ "id": 55 }))).starts_with("error: no open chat 55"));
        assert!(said(d.call("chat_status", &json!({ "id": 1 }))).contains("that is you"));
    }

    #[test]
    fn a_chat_is_archived_only_as_the_service_finds_it_done_and_what_holds_it_is_said() {
        let held = DoneCheck { id: 7, done: false, holds: vec!["2 files not committed in /p".into(), "its PR #7 is open, not merged yet".into()], facts: vec!["branch nova/s7 in /p".into()] };
        let (d, seen) = chats(Message::DoneCheck { check: held });
        let out = said(d.call("close_chat", &json!({ "id": 7 })));
        assert_eq!(
            out,
            "Chat 7 «задача 7» is not archived — 2 files not committed in /p; its PR #7 is open, not merged yet. Found: branch nova/s7 in /p. \
             Say what holds it; a commit, push or merge is the chat's or the user's to do."
        );
        assert!(seen.lock().unwrap().contains(&Request::CloseDone { id: 7, check_only: false }));
        let (d, seen) = chats(Message::DoneCheck { check: DoneCheck { id: 9, done: true, holds: vec![], facts: vec!["its PR #3 is merged".into()] } });
        let out = said(d.call("close_chat", &json!({ "id": 9, "check_only": true })));
        assert!(out.contains("may be archived") && out.contains("its PR #3 is merged") && out.contains("Nothing was archived"), "{out}");
        assert!(seen.lock().unwrap().contains(&Request::CloseDone { id: 9, check_only: true }));
        let (d, _) = chats(Message::Ok);
        assert_eq!(said(d.call("close_chat", &json!({ "id": 10 }))), "Chat 10 is archived: its work was done. Its conversation is kept; reopen_task brings it back.");
        let (d, _) = chats(Message::Kept { path: "/p/.nova/worktrees/s9".into(), branch: "nova/s9".into(), why: "ветка не влита".into() });
        assert!(said(d.call("close_chat", &json!({ "id": 9 }))).contains("its worktree /p/.nova/worktrees/s9 is kept: ветка не влита."));
        assert!(d.tools().iter().any(|t| t["name"] == "close_chat") && d.tools().iter().any(|t| t["name"] == "chat_status"));
    }
}
