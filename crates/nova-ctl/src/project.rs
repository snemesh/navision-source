// SPDX-License-Identifier: FSL-1.1-ALv2
// Copyright (c) 2026 Sergey Nemesh <snemesh@gmail.com>
//! `nova-ctl project …`: the Помощник's projects with the agents of their
//! roles, through `nova-agentd` (the one that keeps them,
//! `nova_agent::projects`), for trying them by hand before the window has
//! its own place for them. A role is written `CLI[:MODEL[:EFFORT]]`
//! (`codex:gpt-6:high`, `claude::max`); `-` clears it back to the system's.

use nova_agent::{
    projects::{self, AgentChoice, Project, Role},
    wire::{Message, Request},
};

pub const USAGE: &str = "       nova-ctl project list              projects and the agents of their roles
       nova-ctl project agents            agents a role may run (installed and signed in)
       nova-ctl project create NAME --folder DIR [--folder DIR]... [--instructions TEXT]
                         [--dispatcher CLI[:MODEL[:EFFORT]]] [--tasks …] [--subtasks …] [--guard …] [--profile ROLE=NAME]
                         [--on-archive COMMAND] [--remove-pushed yes|no]
                                          a new project; a role not given runs Settings' choice
                                          (--on-archive: run in an archived chat's worktree, `-` none;
                                           --remove-pushed: its worktree goes when all its commits are pushed)
                                          («Охрана»'s --guard: its reviewer; none — the rules only)
                                          (with one signed-in CLI, every role runs it)
       nova-ctl project set ID [the same options]   change a project (`-` clears a role)
       nova-ctl project delete ID         forget a project: its dispatcher goes to the archive, its chats and folders stay
       nova-ctl project dispatch ID [PROMPT...]     talk to the project's dispatcher
       nova-ctl project board ID [...]    the project's board: its plan and notes (nova-ctl project board ID help)";

pub fn run(args: &[&str]) -> Result<(), String> {
    match args {
        ["list"] => list(),
        ["agents"] => {
            agents();
            Ok(())
        }
        ["create", name, rest @ ..] => {
            let mut project = Project { name: name.to_string(), ..Project::default() };
            options(&mut project, rest, true)?;
            save(project)
        }
        ["set", id, rest @ ..] => {
            let mut project = find(id)?;
            options(&mut project, rest, false)?;
            save(project)
        }
        ["delete", id] => ask(Request::DeleteProject { id: id.to_string() }).map(drop),
        ["dispatch", id, rest @ ..] => {
            let mut with = vec!["--project", id];
            with.extend_from_slice(rest);
            crate::dispatch::run(&with)
        }
        ["board", id, rest @ ..] => crate::board::run(id, rest),
        _ => Err(USAGE.trim_start().to_string()),
    }
}

fn ask(req: Request) -> Result<Message, String> {
    let (mut client, _) = crate::connect()?;
    match crate::request(&mut client, req)? {
        Message::Error { message } => Err(message),
        reply => Ok(reply),
    }
}

fn all() -> Result<Vec<Project>, String> {
    match ask(Request::Projects)? {
        Message::Projects { projects } => Ok(projects),
        other => Err(format!("unexpected reply: {other:?} (an older nova-agentd? restart it: nova-ctl agent restart)")),
    }
}

fn find(id: &str) -> Result<Project, String> {
    all()?.into_iter().find(|p| p.id == id).ok_or_else(|| format!("no project {id}"))
}

fn save(project: Project) -> Result<(), String> {
    match ask(Request::SaveProject { project: Box::new(project) })? {
        Message::Project { project } => {
            print(&project);
            Ok(())
        }
        other => Err(format!("unexpected reply: {other:?}")),
    }
}

fn list() -> Result<(), String> {
    let projects = all()?;
    if projects.is_empty() {
        println!("no projects; make one: nova-ctl project create NAME --folder DIR");
    }
    projects.iter().for_each(print);
    Ok(())
}

fn print(p: &Project) {
    println!("{:<12} {}  \x1b[2m{}\x1b[0m", p.id, p.name, p.folders.join(", "));
    for (name, role) in [("dispatcher", Role::Dispatcher), ("tasks", Role::Tasks), ("subtasks", Role::Subtasks), ("guard", Role::Guard)] {
        let choice = p.roles.of(role);
        let shown = if role == Role::Guard && choice.is_none() { "\x1b[2mthe rules only\x1b[0m".into() } else { shown(choice) };
        println!("             {name:<10} {shown}");
    }
    if !p.instructions.is_empty() {
        println!("             \x1b[2m{}\x1b[0m", p.instructions.lines().next().unwrap_or_default());
    }
    if let Some(command) = p.archive.command() {
        println!("             {:<10} {command}", "on archive");
    }
    if p.archive.remove_pushed {
        println!("             {:<10} its worktree goes when all its commits are pushed", "on archive");
    }
}

/// A role as written: `codex · gpt-6 · high · on «Шлюз»`, or the system's.
fn shown(choice: Option<&AgentChoice>) -> String {
    let Some(c) = choice else { return "\x1b[2mas in Settings\x1b[0m".into() };
    let mut parts = vec![c.provider.label().to_string(), c.model().unwrap_or("its model in Settings").to_string()];
    parts.extend(c.effort().map(String::from));
    parts.extend(c.profile().map(|p| format!("on «{p}»")));
    parts.join(" · ")
}

fn agents() {
    let available = projects::agents::available();
    if available.is_empty() {
        println!("no agent CLI is signed in: nova-ctl agent status");
    }
    for a in available {
        println!("{:<10} {:<7} {}", a.provider.as_str(), a.label, a.account);
    }
}

/// Apply the options in `args`; `fresh`: the folders given are the
/// project's (else they replace its own only when given).
fn options(project: &mut Project, args: &[&str], fresh: bool) -> Result<(), String> {
    let mut folders = Vec::new();
    let mut args = args.iter();
    while let Some(&a) = args.next() {
        let mut value = || args.next().copied().ok_or_else(|| format!("{a} needs a value"));
        match a {
            "--folder" => folders.push(std::path::absolute(value()?).map_err(|e| e.to_string())?.to_string_lossy().into_owned()),
            "--name" => project.name = value()?.to_string(),
            "--instructions" => project.instructions = value()?.to_string(),
            "--on-archive" => project.archive.command = Some(value()?).filter(|c| *c != "-").unwrap_or_default().to_string(),
            "--remove-pushed" => {
                project.archive.remove_pushed = match value()? {
                    "yes" => true,
                    "no" => false,
                    other => return Err(format!("--remove-pushed takes yes or no, not {other}")),
                }
            }
            "--dispatcher" => *project.roles.of_mut(Role::Dispatcher) = role(value()?)?,
            "--tasks" => *project.roles.of_mut(Role::Tasks) = role(value()?)?,
            "--subtasks" => *project.roles.of_mut(Role::Subtasks) = role(value()?)?,
            "--guard" => *project.roles.of_mut(Role::Guard) = role(value()?)?,
            "--profile" => {
                let (which, name) = value()?.split_once('=').ok_or("--profile takes ROLE=NAME")?;
                let role = match which {
                    "dispatcher" => Role::Dispatcher,
                    "tasks" => Role::Tasks,
                    "subtasks" => Role::Subtasks,
                    "guard" => Role::Guard,
                    other => return Err(format!("no role {other}: dispatcher, tasks, subtasks or guard")),
                };
                if role == Role::Subtasks && !name.trim().is_empty() { return Err("subtasks inherit their task’s model server".into()) }
                let choice = project.roles.of_mut(role).as_mut().ok_or_else(|| format!("give --{which} CLI first"))?;
                choice.profile = Some(name.to_string()).filter(|n| !n.is_empty());
            }
            other => return Err(format!("unknown option {other}\n{}", USAGE.trim_start())),
        }
    }
    if fresh || !folders.is_empty() {
        project.folders = folders;
    }
    Ok(())
}

/// `CLI[:MODEL[:EFFORT]]`; `-`: none (the system's).
fn role(text: &str) -> Result<Option<AgentChoice>, String> {
    if text == "-" {
        return Ok(None);
    }
    let mut parts = text.splitn(3, ':');
    let provider = crate::cli(parts.next().unwrap_or_default())?;
    let word = |p: Option<&str>| p.map(str::trim).filter(|s| !s.is_empty()).map(String::from);
    Ok(Some(AgentChoice { model: word(parts.next()), effort: word(parts.next()), ..AgentChoice::new(provider) }))
}

#[cfg(test)]
mod tests {
    use super::*;
    use nova_agent::Provider;

    #[test]
    fn roles_are_written_cli_model_effort() {
        let c = role("codex:gpt-6:high").unwrap().unwrap();
        assert_eq!((c.provider, c.model.as_deref(), c.effort.as_deref()), (Provider::CODEX, Some("gpt-6"), Some("high")));
        let c = role("claude::max").unwrap().unwrap();
        assert_eq!((c.model, c.effort.as_deref()), (None, Some("max")));
        assert_eq!(role("-").unwrap(), None);
        assert!(role("nobody").is_err());
    }

    #[test]
    fn options_fill_a_project() {
        let mut p = Project::default();
        options(&mut p, &["--folder", "/srv/web", "--tasks", "codex", "--profile", "tasks=Шлюз", "--instructions", "Тесты."], true).unwrap();
        assert_eq!((p.folders.as_slice(), p.instructions.as_str()), (["/srv/web".to_string()].as_slice(), "Тесты."));
        assert_eq!(p.roles.tasks.as_ref().and_then(|c| c.profile.as_deref()), Some("Шлюз"));
        assert!(options(&mut p, &["--profile", "dispatcher=x"], false).is_err(), "no such role chosen yet");
        options(&mut p, &["--tasks", "-"], false).unwrap();
        assert_eq!((p.roles.tasks.as_ref(), p.folders.len()), (None, 1), "folders kept when none given");
        options(&mut p, &["--on-archive", "cargo clean", "--remove-pushed", "yes"], false).unwrap();
        assert_eq!((p.archive.command(), p.archive.remove_pushed), (Some("cargo clean"), true));
        options(&mut p, &["--on-archive", "-"], false).unwrap();
        assert_eq!(p.archive.command(), None);
        assert!(options(&mut p, &["--remove-pushed", "maybe"], false).is_err());
    }
}
