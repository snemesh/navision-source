// SPDX-License-Identifier: FSL-1.1-ALv2
// Copyright (c) 2026 Sergey Nemesh <snemesh@gmail.com>
//! Programs an agent starts through its socket (`nova-mcp`'s `run`, the
//! browser of its web tools) run in the agent's cage, as its CLI does
//! (`nova_cage`, `docs/ROOT.md` stage 2): started by the compositor, but
//! never outside the sandbox the agent lives in. Their windows come through
//! the agent folder's Wayland socket, as sandboxed clients. They find what
//! the agent's own shell finds: `sudo` and `systemctl` first in `PATH`
//! (the shims nova-agentd links in `<runtime>/nova/sudo`) and nova-agentd's
//! host door (`NOVA_HOST_SOCKET`), reached in the cage.
//!
//! With full access on (`nova_root::full`, Settings → Помощник) the agent
//! runs uncaged, and so do they: the user's Wayland socket, the shims still
//! first in `PATH`.
//!
//! The cage looks at the home folder to be built (its folders, the rules'
//! paths), so it is built and the program started off the main thread
//! ([`crate::fs::offload`]): a home on a mount that hangs never stalls the
//! compositor.

use crate::state::NovaState;
use nova_cage::{Cage, Place};
use std::{
    ffi::OsString,
    path::{Path, PathBuf},
};

impl NovaState {
    /// Start `cmd` for an agent, in its cage; `answer` hears, from another
    /// thread, whether it started. An error here is a refusal now.
    pub fn spawn_for_agent(&mut self, cmd: &str, answer: impl FnOnce(Result<(), String>) + Send + 'static) -> Result<(), String> {
        // Owner-account builds keep the normal agent cage. Switching Linux
        // account is a separate, explicit root-broker command.
        let test_user = &self.settings.testing().user;
        if !test_user.is_empty() && std::env::var("USER").as_ref() != Ok(test_user) {
            if let Some(result) = self.spawn_testing(cmd) { answer(result); return Ok(()); }
        }
        let dir = self.agent_folder.dir().ok_or("NovaOS has no agent folder")?;
        let mut cmd = self.launch.resolve(cmd).to_owned();
        let testing = self.testing_command(&cmd);
        let is_testing = testing.is_some();
        let mut testing_dir = None;
        if let Some(plan) = testing {
            let (argv, proxy) = plan?;
            testing_dir = proxy.parent().map(Path::to_path_buf);
            cmd = argv.iter().map(|arg| nova_agent::shell_quote(arg)).collect::<Vec<_>>().join(" ");
        }
        // A stand is a background container, including when started in a cage.
        let workspace = if is_testing { self.testing_workspace() + 1 } else { self.wm.desktop().active_workspace() + 1 };
        let token = if is_testing { None } else { Some(self.protocols.launch_token()) };
        let socket = self.socket_name.clone();
        crate::fs::offload::run("nova-agent-spawn", move || {
            if nova_root::full::on() {
                let runtime = PathBuf::from(std::env::var_os("XDG_RUNTIME_DIR").unwrap_or_default());
                crate::programs::launch::spawn_argv(&uncaged(&runtime, std::env::var_os("PATH"), &cmd), &socket, workspace, token.as_deref());
                return answer(Ok(()));
            }
            let place = match Place::here(dir.clone(), dir.join(nova_ipc::AGENT_CONTROL), dir.join(nova_ipc::AGENT_WAYLAND)) {
                Ok(place) => place,
                Err(why) => return answer(Err(format!("no cage for the program ({why})"))),
            };
            let host = nova_host::socket_in(nova_agent::wire::socket_path().parent().unwrap_or(Path::new("/")));
            let mut cage = agent_cage(&place, std::env::var_os("PATH"), &host);
            if let Some(dir) = testing_dir {
                if let Err(error) = nova_ipc::private_dirs(&dir) {
                    return answer(Err(format!("cannot share the stand's control folder: {error}")));
                }
                // Only this test's control sockets are shared. The rest of the
                // user's runtime stays hidden behind the cage's private tmpfs.
                cage.runtime_writable.push(dir);
            }
            if is_testing {
                // Connect through the cage's alias, but name the nested sockets
                // after the real parent, exactly as AgentDesk/stand status does.
                cage.env.push(("NOVA_TEST_OUTER_WAYLAND".into(), socket.to_string_lossy().into_owned()));
            }
            let mut argv = cage.prefix();
            argv.extend(["/bin/sh".into(), "-c".into(), cmd.into()]);
            crate::programs::launch::spawn_argv(&argv, &socket, workspace, token.as_deref());
            answer(Ok(()));
        })
    }
}

/// The cage of a program an agent starts, working in the home folder:
/// the agent's own, with the shim folder first in `path` and the host
/// socket `host` reached and named.
fn agent_cage(place: &Place, path: Option<OsString>, host: &Path) -> Cage {
    let host_dir = host.parent().map(Path::to_path_buf).unwrap_or_default();
    let mut also = vec![host_dir];
    if let Some(build) = std::env::var_os("NOVA_TEST_BUILD") { also.push(build.into()); }
    let bus_runtime = std::env::var_os("NOVA_DBUS_RUNTIME").map(PathBuf::from);
    if let Some(runtime) = &bus_runtime { also.push(runtime.join("at-spi")); }
    let mut cage = place.cage(&place.home, &also);
    if let Some(runtime) = bus_runtime {
        // A test desk's accessible windows belong to its private bus.
        cage.env.retain(|(key, _)| key != "AT_SPI_BUS_ADDRESS");
        let path = runtime.join("at-spi/bus_0");
        if path.exists() { cage.env.push(("AT_SPI_BUS_ADDRESS".into(), format!("unix:path={}", path.display()))); }
    }
    let shims = place.runtime.join("nova").join("sudo");
    cage.env.push(("PATH".into(), first_in_path(&shims, path).to_string_lossy().into_owned()));
    cage.env.push((nova_host::SOCKET_VAR.into(), host.display().to_string()));
    cage
}

/// A program an agent with full access starts: no cage, but `sudo` and
/// `systemctl` as its agent has them (the shim folder in the runtime folder
/// `runtime`, first in `path`, as `nova_root::shim_dir` makes it).
fn uncaged(runtime: &Path, path: Option<OsString>, cmd: &str) -> Vec<String> {
    let shims = runtime.join("nova").join("sudo");
    let path = first_in_path(&shims, path).to_string_lossy().into_owned();
    ["/usr/bin/env".into(), format!("PATH={path}"), "/bin/sh".into(), "-c".into(), cmd.into()].into()
}

/// `PATH` with `dir` first, the rest as it was.
fn first_in_path(dir: &Path, path: Option<OsString>) -> OsString {
    let rest: Vec<PathBuf> = path.as_deref().map(|p| std::env::split_paths(p).filter(|d| d != dir).collect()).unwrap_or_default();
    std::env::join_paths(std::iter::once(dir.to_path_buf()).chain(rest)).unwrap_or_else(|_| dir.as_os_str().to_owned())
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
    fn a_program_an_agent_starts_finds_sudo_systemctl_and_the_host_door() {
        let host = Path::new("/run/user/1000/nova/host/host.sock");
        let cage = agent_cage(&place(), Some("/usr/bin:/run/user/1000/nova/sudo:/bin".into()), host);
        let get = |k: &str| cage.env.iter().filter(|(key, _)| key == k).map(|(_, v)| v.as_str()).collect::<Vec<_>>();
        assert_eq!(get("PATH"), ["/run/user/1000/nova/sudo:/usr/bin:/bin"], "the shims first, once");
        assert_eq!(get(nova_host::SOCKET_VAR), ["/run/user/1000/nova/host/host.sock"]);
        assert_eq!(get("NOVA_COMP_SOCKET"), ["/run/user/1000/nova/agent/comp.sock"], "the agents' socket, as before");
        assert!(cage.reach.contains(&"/run/user/1000/nova/sudo".into()), "the shims are reached");
        assert!(cage.reach.contains(&"/run/user/1000/nova/host".into()), "and the host door's folder, never nova-agentd's own socket");
        assert!(!cage.reach.iter().any(|p| p.ends_with("agent.sock")));
        // bubblewrap sets both inside, over what the program inherits.
        let args: Vec<String> = cage.args(|_| nova_cage::Kind::Dir, |_| Vec::new()).iter().map(|a| a.to_string_lossy().into_owned()).collect();
        let set = args.windows(3).any(|w| w[0] == "--setenv" && w[1] == "PATH" && w[2].starts_with("/run/user/1000/nova/sudo:"));
        assert!(set, "{args:?}");
    }

    #[test]
    fn with_full_access_a_program_runs_uncaged_with_the_shims() {
        let argv = uncaged(Path::new("/run/user/1000"), Some("/usr/bin:/bin".into()), "code .");
        assert_eq!(argv, ["/usr/bin/env", "PATH=/run/user/1000/nova/sudo:/usr/bin:/bin", "/bin/sh", "-c", "code ."]);
    }

    #[test]
    fn without_a_path_the_shims_are_all_there_is() {
        assert_eq!(first_in_path(Path::new("/s"), None), OsString::from("/s"));
    }
}
