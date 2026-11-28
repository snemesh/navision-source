// SPDX-License-Identifier: FSL-1.1-ALv2
// Copyright (c) 2026 Sergey Nemesh <snemesh@gmail.com>
//! A chat moved to another folder (#1010), on the hub with a fake agent and,
//! for a folder made again, a real git repository in a temporary folder.

use crate::hub::world::World;
use crate::hub::worktree::git::tests::repo_at;
use crate::journal::tests::scratch;
use nova_agent::{
    wire::{Base, Item, Message, Request, Role},
    Autonomy, Event, Provider, Tool,
};
use std::path::{Path, PathBuf};

fn folder(name: &str) -> PathBuf {
    let dir = std::env::temp_dir().join(format!("nova-agentd-move-{name}-{}", std::process::id()));
    let _ = std::fs::remove_dir_all(&dir);
    std::fs::create_dir_all(&dir).unwrap();
    dir
}

fn relocate(w: &mut World, id: u64, cwd: &Path, remake: bool) -> Message {
    w.ask(Request::Relocate { id, cwd: cwd.to_string_lossy().into(), remake })
}

/// A turn of the agent in session `session`.
fn turn(w: &mut World, id: u64, session: &str) {
    w.ask(Request::say(id, "привет"));
    w.agent(Event::Started { session: session.into(), model: "m".into(), cwd: "/".into() });
    w.agent(Event::TurnFinished { ok: true, error: None });
}

/// What the chat's card about the move says.
fn card(w: &World, id: u64) -> (String, String) {
    let entries = w.hub.sessions[&id].journal.entries();
    let command = entries.iter().rev().find_map(|e| match &e.item {
        Item::Agent { event: Event::ToolStarted { tool: Tool::Command { command, .. }, .. } } => Some(command.clone()),
        _ => None,
    });
    let output = entries.iter().rev().find_map(|e| match &e.item {
        Item::Agent { event: Event::ToolFinished { output, .. } } => Some(output.clone()),
        _ => None,
    });
    (command.unwrap_or_default(), output.unwrap_or_default())
}

#[test]
fn a_codex_chat_moves_and_its_thread_goes_on_there() {
    let mut w = World::new(scratch());
    let id = w.create_on(Provider::CODEX, None);
    turn(&mut w, id, "th-1");
    let to = folder("codex");
    assert_eq!(relocate(&mut w, id, &to, false), Message::Ok);
    let info = &w.hub.sessions[&id].info;
    assert_eq!((info.cwd.as_str(), info.agent_session.as_deref()), (to.to_str().unwrap(), Some("th-1")));
    assert!(card(&w, id).1.contains("продолжается"), "{:?}", card(&w, id));
    w.ask(Request::say(id, "дальше"));
    let config = w.fakes.lock().unwrap().configs.last().unwrap().clone();
    assert_eq!((config.cwd.as_path(), config.resume.as_deref()), (to.as_path(), Some("th-1")), "started there, the same thread");
}

#[test]
fn a_claude_chat_whose_session_cannot_be_carried_goes_on_in_a_new_one_with_the_chat() {
    let mut w = World::new(scratch());
    let id = w.create();
    // No such file under the user's ~/.claude/projects: nothing to carry.
    turn(&mut w, id, &format!("nova-test-no-such-session-{}", std::process::id()));
    let to = folder("claude");
    assert_eq!(relocate(&mut w, id, &to, false), Message::Ok);
    let info = &w.hub.sessions[&id].info;
    assert_eq!(info.agent_session, None);
    assert!(info.handing.as_ref().is_some_and(|h| h.lost && h.after == Some(0)), "lost there, as the contract says: {:?}", info.handing);
    let (command, said) = card(&w, id);
    assert!(command.starts_with("cd ") && said.contains("Claude не переносит") && said.contains("переписку"), "{command}: {said}");
    w.ask(Request::say(id, "дальше"));
    // The handoff is made on the writer thread, then the new agent starts.
    w.next();
    let fakes = w.fakes.lock().unwrap();
    let config = fakes.configs.last().unwrap().clone();
    assert_eq!((config.cwd.as_path(), config.resume), (to.as_path(), None), "a new session there");
    let told = fakes.said.last().unwrap().clone();
    assert!(told.contains("The user's message:\nдальше") && told.len() > "дальше".len() * 4, "it is given the chat first: {told}");
}

#[test]
fn a_move_is_refused_while_the_agent_works_or_to_no_folder() {
    let mut w = World::new(scratch());
    let id = w.create();
    let to = folder("refused");
    assert!(matches!(relocate(&mut w, id, &to.join("nope"), false), Message::Error { .. }), "no such folder");
    assert!(matches!(relocate(&mut w, id, &to, true), Message::Error { .. }), "remake is of its own folder only");
    let own = PathBuf::from(&w.hub.sessions[&id].info.cwd);
    assert_eq!(relocate(&mut w, id, &own, false), Message::Ok, "where it is: nothing to do");
    w.ask(Request::say(id, "работай"));
    let Message::Error { message } = relocate(&mut w, id, &to, false) else { panic!("refused while it works") };
    assert!(message.contains("агент работает"), "{message}");
    assert!(matches!(relocate(&mut w, 99, &to, false), Message::Error { .. }));
    assert!(matches!(w.ask(Request::Relocate { id, cwd: "ssh://bs/~/p".into(), remake: false }), Message::Error { .. }));
}

#[test]
fn a_worktree_that_went_is_made_again_where_it_was_and_the_chat_goes_on() {
    let repo = repo_at("relocate-remake");
    let mut w = World::new(scratch());
    let cwd = repo.to_string_lossy().into();
    let create = Request::Create { provider: Provider::CLAUDE, cwd, model: None, autonomy: Autonomy::Auto, profile: None, role: Role::Chat, parent: None };
    let Message::Created { id } = w.ask(create) else { panic!() };
    assert_eq!(w.ask(Request::Isolate { id, base: Base::Head }), Message::Ok);
    turn(&mut w, id, "conv-1");
    let cwd = PathBuf::from(&w.hub.sessions[&id].info.cwd);
    // Removed under the chat, as Claude Desktop removes its worktrees.
    std::fs::remove_dir_all(&cwd).unwrap();
    assert!(nova_agent::gone::missing(cwd.to_str().unwrap()));
    assert_eq!(relocate(&mut w, id, &cwd, true), Message::Ok);
    assert!(cwd.join("a.txt").is_file(), "checked out again");
    let info = &w.hub.sessions[&id].info;
    assert_eq!((PathBuf::from(&info.cwd), info.agent_session.as_deref()), (cwd.clone(), Some("conv-1")), "the same folder, the same conversation");
    let (command, said) = card(&w, id);
    assert!(command.starts_with("git worktree add") && said.contains("создана заново"), "{command}: {said}");
}
