// SPDX-License-Identifier: FSL-1.1-ALv2
// Copyright (c) 2026 Sergey Nemesh <snemesh@gmail.com>
//! Running an agent's command outside its cage: the real program (never
//! a path the agent named), as the user, with a clean environment and the
//! caller's own stdin, stdout and stderr, in a process group of its own so
//! it can be stopped whole. Behind [`Runner`], so tests run stand-ins.

use std::{
    io,
    os::{fd::OwnedFd, unix::process::CommandExt},
    path::{Path, PathBuf},
    process::{Child, Command, Stdio},
};

/// Starts commands outside the cage.
pub trait Runner: Send + Sync {
    /// `tool argv…` in `cwd` with `stdio` (stdin, stdout, stderr).
    fn start(&self, tool: &str, argv: &[String], cwd: &Path, stdio: [OwnedFd; 3]) -> io::Result<Child>;
}

/// The real tools ([`nova_host::TOOLS`]) on this machine.
pub struct Host {
    env: Vec<(String, String)>,
    home: PathBuf,
}

impl Host {
    /// From this service's environment.
    pub fn new() -> Host {
        let env = env(std::env::vars());
        let home = env.iter().find(|(k, _)| k == "HOME").map_or_else(|| PathBuf::from("/"), |(_, v)| PathBuf::from(v));
        Host { env, home }
    }
}

impl Runner for Host {
    fn start(&self, tool: &str, argv: &[String], cwd: &Path, [stdin, stdout, stderr]: [OwnedFd; 3]) -> io::Result<Child> {
        let program = nova_host::real(tool).ok_or_else(|| io::Error::new(io::ErrorKind::NotFound, format!("{tool} is not a tool agents run outside")))?;
        // The caller's folder as the cage saw it; the home folder if it is not one here.
        let cwd = if cwd.is_absolute() && cwd.is_dir() { cwd } else { &self.home };
        Command::new(program)
            .args(argv)
            .env_clear()
            .envs(self.env.iter().map(|(k, v)| (k, v)))
            .current_dir(cwd)
            .stdin(Stdio::from(stdin))
            .stdout(Stdio::from(stdout))
            .stderr(Stdio::from(stderr))
            .process_group(0)
            .spawn()
    }
}

/// The environment of a command outside the cage, from this service's
/// `vars`: who and where the user is, the session bus and systemd of the
/// user, the language; no pager or editor, which would read the agent's
/// input outside the cage.
pub fn env(vars: impl IntoIterator<Item = (String, String)>) -> Vec<(String, String)> {
    let vars: Vec<(String, String)> = vars.into_iter().collect();
    let get = |k: &str| vars.iter().find(|(n, _)| n == k).map(|(_, v)| v.clone());
    let mut env = vec![("PATH".to_string(), "/usr/local/sbin:/usr/local/bin:/usr/sbin:/usr/bin:/sbin:/bin".to_string())];
    for k in ["HOME", "USER", "LOGNAME", "XDG_RUNTIME_DIR"] {
        if let Some(v) = get(k) {
            env.push((k.into(), v));
        }
    }
    let bus = get("DBUS_SESSION_BUS_ADDRESS").or_else(|| get("XDG_RUNTIME_DIR").map(|r| format!("unix:path={r}/bus")));
    if let Some(bus) = bus {
        env.push(("DBUS_SESSION_BUS_ADDRESS".into(), bus));
    }
    env.extend(vars.iter().filter(|(k, _)| nova_root::kept(k)).cloned());
    for (k, v) in [("SYSTEMD_PAGER", "cat"), ("PAGER", "cat"), ("SYSTEMD_EDITOR", "/bin/false"), ("EDITOR", "/bin/false"), ("VISUAL", "/bin/false")] {
        env.push((k.into(), v.into()));
    }
    env
}

/// The exit code a shell would give: the command's, else 128 + its signal.
pub fn code(status: std::process::ExitStatus) -> i32 {
    use std::os::unix::process::ExitStatusExt;
    status.code().or_else(|| status.signal().map(|s| 128 + s)).unwrap_or(1)
}

#[cfg(test)]
mod tests {
    use super::*;

    #[test]
    fn a_clean_environment_with_the_users_manager_and_no_pager() {
        let vars = [("HOME", "/home/u"), ("USER", "u"), ("XDG_RUNTIME_DIR", "/run/user/1000"), ("LANG", "ru_RU.UTF-8"), ("LD_PRELOAD", "/x.so"), ("GH_TOKEN", "t"), ("PATH", "/home/u/.local/bin:/usr/bin"), ("TERM", "xterm")];
        let env = env(vars.iter().map(|(k, v)| (k.to_string(), v.to_string())));
        let get = |k: &str| env.iter().find(|(n, _)| n == k).map(|(_, v)| v.as_str());
        assert_eq!(get("DBUS_SESSION_BUS_ADDRESS"), Some("unix:path=/run/user/1000/bus"));
        assert_eq!((get("HOME"), get("LANG"), get("SYSTEMD_PAGER")), (Some("/home/u"), Some("ru_RU.UTF-8"), Some("cat")));
        assert!(get("PATH").is_some_and(|p| !p.contains(".local")), "the user's own programs do not stand in");
        assert_eq!((get("LD_PRELOAD"), get("GH_TOKEN")), (None, None));
        assert_eq!(get("SYSTEMD_EDITOR"), Some("/bin/false"));
    }

    #[test]
    fn exit_codes_as_a_shell_gives_them() {
        let status = |s: &str| Command::new("sh").args(["-c", s]).status().unwrap();
        assert_eq!(code(status("exit 3")), 3);
        assert_eq!(code(status("kill -TERM $$")), 128 + libc::SIGTERM);
    }
}
