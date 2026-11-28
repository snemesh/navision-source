// SPDX-License-Identifier: FSL-1.1-ALv2
// Copyright (c) 2026 Sergey Nemesh <snemesh@gmail.com>
//! The CLIs' own sessions and worktrees in the canned world: a few sessions
//! started in a terminal, Claude Desktop and Codex in the user's projects
//! (one of them left in a worktree of the Помощник), and the requests that
//! continue them and put chats in worktrees — without git: a worktree here
//! is only a folder name, as the window reads it.

use super::*;
use nova_agent::history::{Origin, Past};

/// The sessions the history tells, the latest first, as of `now` (Unix ms).
pub(crate) fn pasts(now: i64) -> Vec<Past> {
    let home = std::env::var("HOME").unwrap_or_else(|_| "/home/user".into());
    let nova = format!("{home}/projects/NovaOS");
    let min = 60_000;
    let past = |id: &str, provider, cwd: &str, title: &str, ago: i64, origin| Past { provider, id: id.into(), cwd: cwd.into(), title: title.into(), started: now - ago - 30 * min, updated: now - ago, branch: Some("main".into()), origin, named: false, filed: None, gone: false };
    vec![
        past("c-term-1", Provider::CLAUDE, &nova, "Почини сборку nova-comp после обновления smithay", 5 * min, Origin::Terminal),
        past("c-desk-1", Provider::CLAUDE, &nova, "Ревью архитектуры Помощника", 3 * 60 * min, Origin::Desktop),
        past("x-tui-1", Provider::CODEX, &nova, "Подключи микрофон в NovaOS", 26 * 60 * min, Origin::Terminal),
        past("c-tree-1", Provider::CLAUDE, &format!("{nova}/.nova/worktrees/s41"), "Тесты рабочего дерева", 2 * 24 * 60 * min, Origin::Sdk),
        past("c-term-2", Provider::CLAUDE, &format!("{home}/projects/site"), "Перенеси блог на Astro", 9 * 24 * 60 * min, Origin::Terminal),
    ]
}

/// A request of the history and worktrees.
pub(crate) fn handle(w: &mut World, req: Request) -> Message {
    match req {
        Request::History => Message::History { sessions: w.pasts.iter().filter(|p| !w.sessions.iter().any(|s| s.agent_session.as_deref() == Some(p.id.as_str()))).cloned().collect() },
        Request::Isolate { id, .. } => match w.sessions.iter_mut().find(|s| s.id == id) {
            Some(s) => {
                s.cwd = format!("{}/.nova/worktrees/s{id}", s.cwd.trim_end_matches('/'));
                Message::Ok
            }
            None => Message::Error { message: format!("no session {id}") },
        },
        // A chat's folder that went, made again (without git: a folder), or another.
        Request::Relocate { id, cwd, remake } => match w.sessions.iter_mut().find(|s| s.id == id) {
            Some(_) if remake && std::fs::create_dir_all(&cwd).is_err() => Message::Error { message: format!("cannot make {cwd}") },
            Some(_) if !std::path::Path::new(&cwd).is_dir() => Message::Error { message: format!("{cwd} is not a folder") },
            Some(s) => {
                s.cwd = cwd;
                Message::Ok
            }
            None => Message::Error { message: format!("no session {id}") },
        },
        Request::Resume { id, session, title, read_only } => match w.sessions.iter_mut().find(|s| s.id == id) {
            Some(s) => {
                s.agent_session = Some(session);
                s.title = title;
                s.past_only = read_only;
                Message::Ok
            }
            None => Message::Error { message: format!("no session {id}") },
        },
        Request::RemoveWorktree { path } => {
            w.pasts.retain(|p| !p.cwd.starts_with(&path));
            Message::Ok
        }
        other => Message::Error { message: format!("not a history request: {other:?}") },
    }
}
