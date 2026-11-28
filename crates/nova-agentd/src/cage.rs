// SPDX-License-Identifier: FSL-1.1-ALv2
// Copyright (c) 2026 Sergey Nemesh <snemesh@gmail.com>
//! Each agent's cage (`nova_cage`, `docs/ROOT.md` stage 2): what its CLI
//! reaches of NovaOS and of the user's home. Every agent reaches the
//! compositor's agent folder (its control socket with the agent policy and
//! a Wayland socket for sandboxed clients), `sudo` (nova-sudo) and the
//! accessibility bus; a task agent also this service's host door, its
//! commands' way out (`systemctl --user` and the like), and the tasks' door when it may start
//! subtasks; the dispatcher instead its own door, which its tools speak to ([`Doors`]). Writable: the home folder (but for the cage's rules),
//! the temporary folders and the agent's own folder when it lies elsewhere.
//!
//! The cage itself and where it is are `nova_cage`'s (the compositor
//! cages what agents start through it the same way). Without bubblewrap,
//! or with `NOVA_AGENT_CAGE=0` in this service's environment, agents run
//! uncaged, and the log says so.

use crate::doors::Doors;
use nova_agent::wire::Role;
use nova_cage::Place;
use std::path::PathBuf;

/// Where agents are caged here; why not, when they are not.
pub fn place() -> Result<Place, String> {
    let dir = nova_ipc::agent_dir();
    Place::here(dir.clone(), dir.join(nova_ipc::AGENT_CONTROL), dir.join(nova_ipc::AGENT_WAYLAND))
}

/// What of this service an agent of `role` reaches: the dispatcher its
/// own door, others the host door, and a task that `delegates` (starts
/// subtasks) the tasks' door too. Never the full socket.
fn also(role: Role, delegates: bool, doors: &Doors) -> Vec<PathBuf> {
    match role {
        Role::Dispatcher => vec![Doors::folder(&doors.dispatch)],
        // A chat's companion: its tools by the tasks' door, nothing else.
        Role::Companion => vec![Doors::folder(&doors.tasks)],
        Role::Chat if delegates => vec![Doors::folder(&doors.host), Doors::folder(&doors.tasks)],
        Role::Chat => vec![Doors::folder(&doors.host)],
    }
}

/// `nova-agentd cage [COMMAND…]`: `command` (else the user's shell) in a
/// task agent's cage, in this folder, with `sudo` as agents have it — to
/// see what an agent sees.
pub fn try_it(command: Vec<String>) -> std::process::ExitCode {
    let place = match place() {
        Ok(place) => place,
        Err(why) => {
            eprintln!("nova-agentd: no cage here: {why}");
            return std::process::ExitCode::FAILURE;
        }
    };
    let cwd = std::env::current_dir().unwrap_or_else(|_| place.home.clone());
    let next_to_me = |name: &str| std::env::current_exe().ok().map(|e| e.with_file_name(name)).filter(|p| p.is_file());
    let shim = next_to_me(nova_root::SUDO).and_then(|s| nova_root::shim_dir(&s).ok());
    if let (Some(shim), Some(host)) = (&shim, next_to_me(nova_host::CLIENT)) {
        shims(shim, &host);
    }
    let doors = Doors::around(&nova_agent::wire::socket_path());
    let prefix = place.cage(&cwd, &also(Role::Chat, false, &doors)).prefix();
    let command = if command.is_empty() { vec![std::env::var("SHELL").unwrap_or_else(|_| "/bin/sh".into())] } else { command };
    let mut c = std::process::Command::new(&prefix[0]);
    c.args(&prefix[1..]).args(&command).envs(place.env()).env(nova_host::SOCKET_VAR, &doors.host);
    if let Some(shim) = &shim {
        let path = std::env::var_os("PATH").unwrap_or_default();
        let joined = std::env::join_paths(std::iter::once(shim.clone()).chain(std::env::split_paths(&path))).unwrap_or(path);
        c.env("PATH", joined);
    }
    match c.status() {
        Ok(s) => std::process::ExitCode::from(s.code().unwrap_or(1).clamp(0, 255) as u8),
        Err(err) => {
            eprintln!("nova-agentd: {err}");
            std::process::ExitCode::FAILURE
        }
    }
}

/// Link the tools `nova-host` stands in for into the shim folder `shim`.
pub fn shims(shim: &std::path::Path, host: &std::path::Path) {
    for tool in &nova_host::TOOLS {
        if let Err(err) = nova_root::shim_link(shim, tool.name, host) {
            tracing::warn!(%err, tool = tool.name, "no way out of the cage for it");
        }
    }
}

/// What a caged agent is told about its home folder.
pub const HOME_READ_ONLY: &str = "In your sandbox the home folder itself is read-only: a new file or folder right in ~ \
    (like ~/report.md) cannot be made there. Save files in a folder of it instead (~/Documents, ~/Downloads, ~/projects \
    or the project you work in): what you write there is the user's.";

/// Cages `config`'s CLI, when `place` allows; `doors`: this service's
/// sockets.
pub fn put(config: &mut nova_agent::Config, role: Role, place: Option<&Place>, doors: &Doors) {
    let Some(place) = place else { return };
    // The home folder's own files are read-only in the cage (#845): a
    // chat's agent hears where its files are kept before it tries
    // `~/report.md`. The dispatcher hands work on and is refused as loudly
    // (its instructions change only with `scripts/eval-dispatcher`).
    if role == Role::Chat {
        config.instructions = Some(match config.instructions.take().filter(|t| !t.trim().is_empty()) {
            Some(text) => format!("{text}\n\n{HOME_READ_ONLY}"),
            None => HOME_READ_ONLY.to_string(),
        });
    }
    // In the CLI's own environment too: Codex hands it to its MCP servers.
    for (k, v) in place.env() {
        config.env.retain(|(key, _)| *key != k);
        config.env.push((k, v));
    }
    // The CLI's state in a folder of the agents' own: what of it is the
    // user's own is frozen in the cage ([`crate::cli_dir`]).
    if let Some(dir) = crate::cli_dir::CliDir::of(config.provider) {
        match dir.here() {
            Ok(path) => {
                config.env.retain(|(k, _)| k != dir.var());
                config.env.push((dir.var().into(), path.display().to_string()));
            }
            Err(why) => tracing::warn!(%why, var = dir.var(), "no settings folder of the agents' own: the CLI keeps the user's"),
        }
    }
    // A session's worktree writes to its repository's shared git folder
    // (commits, its branch): the cage is the repository's.
    let root = nova_agent::worktree::Tree::of(&config.cwd).map_or_else(|| config.cwd.clone(), |t| t.repo);
    let delegates = crate::subtasks::Subtasks::delegates(config);
    config.wrap = place.cage(&root, &also(role, delegates, doors)).prefix();
}

#[cfg(test)]
mod tests {
    use super::*;

    fn place() -> Place {
        Place {
            home: "/home/u".into(),
            runtime: "/run/user/1000".into(),
            agent_dir: "/run/user/1000/nova/agent".into(),
            control: "/run/user/1000/nova/agent/comp.sock".into(),
            wayland: "/run/user/1000/nova/agent/wayland".into(),
            temp: vec!["/tmp".into()],
            hidden: vec![],
            seen: vec![],
            kept: vec![],
        }
    }

    #[test]
    fn agents_reach_their_doors_never_the_full_socket() {
        let doors = Doors::around(std::path::Path::new("/run/user/1000/nova/agent.sock"));
        assert_eq!(also(Role::Chat, false, &doors), [PathBuf::from("/run/user/1000/nova/host")], "commands out, never its own approvals");
        let delegates = [PathBuf::from("/run/user/1000/nova/host"), PathBuf::from("/run/user/1000/nova/tasks")];
        assert_eq!(also(Role::Chat, true, &doors), delegates, "and its subtasks' door when it may start them");
        assert_eq!(also(Role::Dispatcher, true, &doors), [PathBuf::from("/run/user/1000/nova/dispatch")]);
    }

    #[test]
    fn the_tools_find_the_agent_sockets() {
        let mut config = nova_agent::Config::new(nova_agent::Provider::CLAUDE, "/home/u");
        config.env.push(("NOVA_COMP_SOCKET".into(), "/run/user/1000/nova/comp.sock".into()));
        put(&mut config, Role::Chat, Some(&place()), &Doors::around(std::path::Path::new("/s/agent.sock")));
        let get = |k: &str| config.env.iter().filter(|(key, _)| key == k).map(|(_, v)| v.clone()).collect::<Vec<_>>();
        assert_eq!(get("NOVA_COMP_SOCKET"), ["/run/user/1000/nova/agent/comp.sock"], "the agent socket, not the user's");
        assert_eq!(get("WAYLAND_DISPLAY"), ["/run/user/1000/nova/agent/wayland"]);
        assert_eq!(config.wrap.first().unwrap(), nova_cage::bwrap());
    }

    #[test]
    fn a_caged_agent_knows_its_home_folder_is_read_only() {
        // #845: it wrote `~/report.md`, and the file was gone with the cage.
        let doors = Doors::around(std::path::Path::new("/s/agent.sock"));
        let mut config = nova_agent::Config::new(nova_agent::Provider::CLAUDE, "/home/u");
        config.instructions = Some("You are System Brain.".into());
        put(&mut config, Role::Chat, Some(&place()), &doors);
        let told = config.instructions.unwrap();
        assert!(told.starts_with("You are System Brain.") && told.ends_with(HOME_READ_ONLY), "{told}");
        let mut config = nova_agent::Config::new(nova_agent::Provider::CLAUDE, "/home/u");
        put(&mut config, Role::Chat, Some(&place()), &doors);
        assert_eq!(config.instructions.as_deref(), Some(HOME_READ_ONLY), "also with no instructions of its own");
        let mut config = nova_agent::Config::new(nova_agent::Provider::CLAUDE, "/home/u");
        put(&mut config, Role::Dispatcher, Some(&place()), &doors);
        assert_eq!(config.instructions, None, "the dispatcher's words change only with its evals");
        let mut config = nova_agent::Config::new(nova_agent::Provider::CLAUDE, "/home/u");
        put(&mut config, Role::Chat, None, &doors);
        assert_eq!(config.instructions, None, "uncaged, the home is the user's as ever");
    }
}
