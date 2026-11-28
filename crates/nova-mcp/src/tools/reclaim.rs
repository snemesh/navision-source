// SPDX-License-Identifier: FSL-1.1-ALv2
// Copyright (c) 2026 Sergey Nemesh <snemesh@gmail.com>
//! «Освободить место» for agents (`free_space`): what sessions and tasks
//! left on the disk, by nova-agentd's sweep ([`nova_agent::reclaim`]) —
//! listed with sizes and reasons, then only the chosen ids removed. The
//! service keeps whatever holds work or is in use; the tool only asks.
//! Beside it, «Удалить навсегда» (`delete_chat`): one chat or task of the
//! Помощник erased for good ([`nova_agent::erase`]), only when the user
//! asked for it; without an id it lists the chats to choose from.

use super::dispatch::{Ask, Service, Socket};
use super::{text, Args, Tool, ToolSet};
use nova_agent::{
    erase::Erased,
    reclaim::{Kind, Report},
    wire::{self, Message, Request, SessionInfo},
};
use serde_json::Value;

pub struct Reclaim {
    service: Box<dyn Service>,
}

impl Reclaim {
    /// The service of this session ([`wire::socket_path`]).
    pub fn nova() -> Self {
        Self { service: Box::new(Socket(wire::socket_path())) }
    }
}

impl ToolSet for Reclaim {
    fn tools(&self) -> Vec<Value> {
        vec![Tool::new(
            "free_space",
            "Free disk space: list what the assistant's sessions and tasks left behind — worktrees of closed tasks with no work in them, \
             branches whose commits are all pushed or merged, Cargo target/ folders of worktrees nobody works in, stopped NovaOS sandboxes — \
             each with its id, size and why it may go, and what stays and why (uncommitted changes, unpushed commits, an open chat, \
             a running program, the project's main folder and the installed NovaOS are never touched). Without `remove` it only looks. \
             Show the list to the user and remove only what they agreed to: pass those ids in `remove`; each is checked again before it goes. \
             It may take minutes on a big disk.",
        )
        .optional_strings("remove", "ids from a previous look to remove")
        .json(),
        Tool::new(
            "delete_chat",
            "Delete a chat or task of the NovaOS assistant (Помощник) for good — only when the user asked for exactly that chat to be deleted, \
             never to tidy up on your own: it cannot be undone. Without `id` it lists the open and archived chats with their ids. With `id` it closes \
             the chat if it is open (a dispatcher's tasks go to the archive), then erases its conversation, its files and the CLI session the \
             assistant started for it; its worktree and branch nova/sNNN go only when they hold no work found nowhere else — otherwise they \
             stay and the answer says why.",
        )
        .optional("id", "integer", "the chat to delete, from a listing")
        .json()]
    }

    fn call(&self, name: &str, args: &Value) -> Option<Result<Vec<Value>, String>> {
        if name == "delete_chat" {
            return Some(self.delete_chat(args));
        }
        if name != "free_space" {
            return None;
        }
        let ids: Vec<String> = args.get("remove").and_then(Value::as_array).into_iter().flatten().filter_map(|v| v.as_str().map(String::from)).collect();
        let req = Request::Reclaim { dry_run: ids.is_empty(), ids };
        Some(self.reclaim(req))
    }
}

impl Reclaim {
    /// `free_space`: what may go, or what went.
    fn reclaim(&self, req: Request) -> Result<Vec<Value>, String> {
        let report = self.service.reply(req, |m| match m {
            Message::Reclaimed { report } => Ok(report),
            other => Err(Box::new(other)),
        })?;
        Ok(vec![text(said(&report))])
    }
}

impl Reclaim {
    /// `delete_chat`: list, or erase chat `id`.
    fn delete_chat(&self, args: &Value) -> Result<Vec<Value>, String> {
        if args.get("id").is_none_or(Value::is_null) {
            let open = self.service.reply(Request::List, |m| match m {
                Message::Sessions { sessions, .. } => Ok(sessions),
                other => Err(Box::new(other)),
            })?;
            let archived = self.service.reply(Request::Archive, |m| match m {
                Message::Archive { sessions, .. } => Ok(sessions),
                other => Err(Box::new(other)),
            })?;
            return Ok(vec![text(listed(&open, &archived))]);
        }
        let id = Args(args).int("id")?;
        let report = self.service.reply(Request::Delete { id }, |m| match m {
            Message::Deleted { report } => Ok(report),
            other => Err(Box::new(other)),
        })?;
        Ok(vec![text(erased(&report))])
    }
}

/// The chats a deletion may name, as the model reads them.
fn listed(open: &[SessionInfo], archived: &[SessionInfo]) -> String {
    let line = |s: &SessionInfo| format!("- {} — «{}» — {}\n", s.id, s.title, s.cwd);
    let mut out = String::from("Open chats — id, name, folder:\n");
    out.extend(open.iter().map(line));
    out.push_str("\nArchived, the latest first:\n");
    out.extend(archived.iter().map(line));
    out.push_str("\nAsk the user which one, unless they named it; pass its id.\n");
    out
}

/// What became of a deleted chat, as the model reads it.
fn erased(e: &Erased) -> String {
    let mut out = format!("Deleted chat {} «{}» for good, freed {}.\n", e.id, e.title, nova_words::size(e.freed));
    for path in &e.removed {
        out.push_str(&format!("- removed {path}\n"));
    }
    for s in &e.kept {
        let branch = s.branch.as_deref().map(|b| format!(" ({b})")).unwrap_or_default();
        out.push_str(&format!("- kept {}{branch} — {}\n", s.path, s.why));
    }
    out
}

/// The report as the model reads it.
fn said(r: &Report) -> String {
    let mut out = String::new();
    if !r.removed.is_empty() || !r.failed.is_empty() {
        out.push_str(&format!("Removed {} item(s), freed {}.\n", r.removed.len(), nova_words::size(r.freed)));
        for (id, why) in &r.failed {
            out.push_str(&format!("Not removed {id}: {why}\n"));
        }
        out.push('\n');
    }
    if r.found.is_empty() {
        out.push_str("Nothing left to free.\n");
    } else {
        out.push_str(&format!("Can go ({} in all), the biggest first — id, size, what, why:\n", nova_words::size(r.bytes())));
        for i in &r.found {
            let size = if i.kind == Kind::Branch { "—".to_string() } else { nova_words::size(i.bytes) };
            let branch = i.branch.as_deref().map(|b| format!(" ({b})")).unwrap_or_default();
            out.push_str(&format!("- {} — {size} — {}{branch} — {}\n", i.id, i.path, i.why));
        }
    }
    if !r.spared.is_empty() {
        out.push_str("\nStays:\n");
        for s in &r.spared {
            let branch = s.branch.as_deref().map(|b| format!(" ({b})")).unwrap_or_default();
            out.push_str(&format!("- {}{branch} — {}\n", s.path, s.why));
        }
    }
    out
}

#[cfg(test)]
mod tests {
    use super::*;
    use nova_agent::reclaim::{Item, Spared};
    use serde_json::json;

    struct Answers;

    impl Service for Answers {
        fn request(&self, req: Request) -> Result<Message, crate::tools::dispatch::Failure> {
            self.answer(req).map_err(crate::tools::dispatch::Failure::Refused)
        }
    }

    impl Answers {
        fn answer(&self, req: Request) -> Result<Message, String> {
            let removing = matches!(&req, Request::Reclaim { dry_run: false, .. });
            let item = Item { id: "target:/r/t".into(), kind: Kind::Target, path: "/r/t".into(), branch: None, bytes: 2_000_000, why: "сборка Cargo".into() };
            let spared = vec![Spared { kind: Kind::Worktree, path: "/r/w".into(), branch: Some("nova/s2".into()), why: "1 файл с изменениями".into() }];
            let report = if removing {
                Report { removed: vec![item.id], freed: 2_000_000, spared, ..Default::default() }
            } else {
                Report { found: vec![item], spared, ..Default::default() }
            };
            match req {
                Request::List => return Ok(Message::Sessions { sessions: vec![chat(3, "Логи")], limits: Vec::new() }),
                Request::Archive => return Ok(Message::Archive { sessions: vec![chat(7, "Демо")], closed_at: Default::default() }),
                Request::Delete { id: 7 } => {
                    let kept = vec![Spared { kind: Kind::Branch, path: "/r".into(), branch: Some("nova/s7".into()), why: "1 коммит есть только здесь".into() }];
                    let e = Erased { id: 7, title: "Демо".into(), removed: vec!["/s/7.jsonl".into()], kept, freed: 2_000 };
                    return Ok(Message::Deleted { report: Box::new(e) });
                }
                // The service says no as the socket gives it: an error, never an `Ok(Message::Error)`.
                Request::Delete { id } => return Err(format!("no session {id}")),
                _ => {}
            }
            Ok(Message::Reclaimed { report: Box::new(report) })
        }
    }

    fn chat(id: u64, title: &str) -> SessionInfo {
        let mut s: SessionInfo = serde_json::from_value(json!({ "id": id, "provider": "claude", "cwd": "/p", "state": "idle" })).unwrap();
        s.title = title.into();
        s
    }

    #[test]
    fn a_chat_is_deleted_by_its_id_from_a_listing() {
        let tool = Reclaim { service: Box::new(Answers) };
        let list = tool.call("delete_chat", &json!({})).unwrap().unwrap();
        let said = list[0]["text"].as_str().unwrap();
        assert!(said.contains("- 3 — «Логи» — /p") && said.contains("Archived") && said.contains("- 7 — «Демо»"), "{said}");
        let done = tool.call("delete_chat", &json!({ "id": 7 })).unwrap().unwrap();
        let said = done[0]["text"].as_str().unwrap();
        assert!(said.starts_with("Deleted chat 7 «Демо» for good") && said.contains("- kept /r (nova/s7) — 1 коммит"), "{said}");
        assert_eq!(tool.call("delete_chat", &json!({ "id": 9 })).unwrap(), Err("no session 9".to_string()));
    }

    #[test]
    fn it_looks_unless_given_ids_and_says_what_stays() {
        let tool = Reclaim { service: Box::new(Answers) };
        let look = tool.call("free_space", &json!({})).unwrap().unwrap();
        let said = look[0]["text"].as_str().unwrap();
        assert!(said.contains("- target:/r/t — 2,00 МБ — /r/t — сборка Cargo"), "{said}");
        assert!(said.contains("/r/w (nova/s2) — 1 файл с изменениями"), "{said}");
        let done = tool.call("free_space", &json!({ "remove": ["target:/r/t"] })).unwrap().unwrap();
        assert!(done[0]["text"].as_str().unwrap().starts_with("Removed 1 item(s), freed 2,00 МБ."));
        assert!(tool.call("windows", &json!({})).is_none());
    }
}
