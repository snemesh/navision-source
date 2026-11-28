// SPDX-License-Identifier: FSL-1.1-ALv2
// Copyright (c) 2026 Sergey Nemesh <snemesh@gmail.com>
//! `nova-ctl agent history …`: the agent CLIs' own sessions (started in a
//! terminal, Claude Desktop, Codex) as `nova-agentd` reads them, continuing
//! one, and the worktrees of closed sessions — what the Помощник's sidebar
//! and «Рабочее дерево» chip do, for agents and by hand.

use nova_agent::{
    history::Past,
    wire::{Base, Message, Request},
    Autonomy,
};

pub const USAGE: &str = "       nova-ctl agent history             the CLIs' own sessions not open here, the latest first
       nova-ctl agent continue ID [--auto] [PROMPT...]
                                          a new session that continues the CLI's session ID (in its folder)
       nova-ctl agent worktree ID         put session ID, before its first message, in a git worktree of its own
       nova-ctl agent worktree rm PATH    remove a worktree a closed session left, with its work and branch";

pub fn run(args: &[&str]) -> Result<(), String> {
    match args {
        ["history"] => {
            for p in pasts()? {
                let branch = p.branch.as_deref().map(|b| format!(" [{b}]")).unwrap_or_default();
                println!("{:<38} {:<7} {:<14} {}{branch}  \x1b[2m{}\x1b[0m", p.id, p.provider.label(), p.origin.label(), if p.title.is_empty() { "—" } else { &p.title }, p.cwd);
            }
            Ok(())
        }
        ["continue", id, rest @ ..] => {
            let auto = rest.first() == Some(&"--auto");
            let prompt = rest[usize::from(auto)..].join(" ");
            let past = pasts()?.into_iter().find(|p| p.id == *id).ok_or_else(|| format!("no CLI session {id} (nova-ctl agent history)"))?;
            let (mut client, _) = crate::connect()?;
            let create = Request::Create { provider: past.provider, cwd: past.cwd.clone(), model: None, autonomy: if auto { Autonomy::Auto } else { Autonomy::Ask }, profile: None, role: Default::default(), parent: None };
            let Message::Created { id: session } = crate::request(&mut client, create)? else { return Err("unexpected reply".into()) };
            crate::request(&mut client, Request::Resume {
                id: session, session: past.id, title: past.title, read_only: false,
            })?;
            if !prompt.trim().is_empty() {
                crate::request(&mut client, Request::say(session, prompt))?;
            }
            println!("{session}");
            Ok(())
        }
        ["worktree", "rm", path] => one(Request::RemoveWorktree { path: path.to_string() }),
        ["worktree", id] => one(Request::Isolate { id: id.parse().map_err(|_| USAGE.trim_start().to_string())?, base: Base::Head }),
        _ => Err(USAGE.trim_start().to_string()),
    }
}

/// The list as the service reads it now: the first answer of a watching
/// connection, which then closes (and the service stops reading).
fn pasts() -> Result<Vec<Past>, String> {
    let (mut client, _) = crate::connect()?;
    match crate::request(&mut client, Request::History)? {
        Message::History { sessions } => Ok(sessions),
        other => Err(format!("unexpected reply: {other:?} (an older nova-agentd? restart it: nova-ctl agent restart)")),
    }
}

fn one(req: Request) -> Result<(), String> {
    let (mut client, _) = crate::connect()?;
    match crate::request(&mut client, req)? {
        Message::Ok => Ok(()),
        other => Err(format!("unexpected reply: {other:?}")),
    }
}
