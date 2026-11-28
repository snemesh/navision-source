// SPDX-License-Identifier: FSL-1.1-ALv2
// Copyright (c) 2026 Sergey Nemesh <snemesh@gmail.com>
//! Where agents are caged on this desktop: the user's home and runtime
//! folders, the compositor's agent folder and its two sockets, the
//! temporary folders. Both who start agents' programs use it: nova-agentd
//! (the CLIs) and the compositor (programs an agent starts through its
//! socket), so the two cages are the same.

use crate::Cage;
use std::path::{Path, PathBuf};

#[derive(Debug, Clone, PartialEq, Eq)]
pub struct Place {
    pub home: PathBuf,
    pub runtime: PathBuf,
    /// The compositor's agent folder, and its control and Wayland sockets.
    pub agent_dir: PathBuf,
    pub control: PathBuf,
    pub wayland: PathBuf,
    /// Temporary folders: `/tmp`, `/var/tmp`, `TMPDIR`, Claude Code's.
    pub temp: Vec<PathBuf>,
    /// The user's own runtime folder when [`Self::runtime`] is another (a
    /// sandbox copy's): hidden in the cage as well ([`Cage::hidden`]).
    pub hidden: Vec<PathBuf>,
    /// The user's own home when [`Self::home`] is a sandbox copy's
    /// (`nova_paths::xdg::sandbox_home`): read-only in the cage, its secrets hidden
    /// ([`Cage::seen`]).
    pub seen: Vec<PathBuf>,
    /// What nova-agentd keeps of its chats (`$XDG_STATE_HOME/nova/agents`):
    /// never changed in the cage ([`Cage::frozen`]), wherever the state
    /// folder of this desktop lies.
    pub kept: Vec<PathBuf>,
}

impl Place {
    /// From this process's environment, around the compositor's agent
    /// folder; why not, when agents are not to be caged (no bubblewrap,
    /// `NOVA_AGENT_CAGE=0`, no home or runtime folder).
    pub fn here(agent_dir: PathBuf, control: PathBuf, wayland: PathBuf) -> Result<Place, String> {
        if std::env::var("NOVA_AGENT_CAGE").is_ok_and(|v| v == "0") {
            return Err("NOVA_AGENT_CAGE=0".into());
        }
        if !Path::new(crate::bwrap()).exists() {
            return Err(format!("{} is not installed", crate::BWRAP));
        }
        let var = |k: &str| std::env::var_os(k).filter(|v| !v.is_empty()).map(PathBuf::from);
        let user = var("HOME").ok_or("no HOME")?;
        let (home, seen) = homes(user, nova_paths::xdg::sandbox_home());
        let runtime = var("XDG_RUNTIME_DIR").ok_or("no XDG_RUNTIME_DIR")?;
        let temp = ["/tmp", "/var/tmp"].map(PathBuf::from).into_iter().chain(var("TMPDIR")).chain(var("CLAUDE_CODE_TMPDIR")).collect();
        let hidden = own_session(&runtime).into_iter().collect();
        let kept = vec![nova_paths::xdg::state_home().join("nova").join("agents")];
        Ok(Place { home, runtime, agent_dir, control, wayland, temp, hidden, seen, kept })
    }

    /// The cage of an agent's program working in `cwd`, reaching `also`
    /// besides what every agent reaches: the agent folder, `sudo`
    /// (`<runtime>/nova/sudo`), the accessibility bus and the cookie of
    /// NovaOS's X display (`<runtime>/nova/xauth`, for X11 apps an agent
    /// starts on this desktop and no other).
    pub fn cage(&self, cwd: &Path, also: &[PathBuf]) -> Cage {
        let mut writable = self.temp.clone();
        // Judged as resolved: `/tmp/../home/u` is in the home ([`crate::lexical`]).
        let cwd = crate::lexical(cwd);
        // A folder of the user's own home stays read-only for a sandbox copy's agent.
        if !cwd.starts_with(&self.home) && !self.seen.iter().any(|h| cwd.starts_with(h)) {
            writable.push(cwd);
        }
        let mut reach = vec![self.agent_dir.clone(), self.runtime.join("nova/sudo"), self.runtime.join("at-spi"), self.runtime.join("nova/xauth")];
        reach.extend_from_slice(also);
        let (home, runtime, hidden, seen) = (self.home.clone(), self.runtime.clone(), self.hidden.clone(), self.seen.clone());
        let mut unset = vec!["DBUS_SESSION_BUS_ADDRESS".to_string()];
        if self.x_display().is_none() {
            // Another desktop's: the user's own, when this is a sandbox copy
            // started from their systemd manager.
            unset.extend(["DISPLAY".to_string(), "XAUTHORITY".to_string()]);
        }
        Cage { home, runtime, hidden, seen, frozen: self.kept.clone(), writable, runtime_writable: vec![], reach, env: self.env(), unset }
    }

    /// Where a caged program finds NovaOS.
    pub fn env(&self) -> Vec<(String, String)> {
        let mut env = vec![
            ("NOVA_COMP_SOCKET".to_string(), self.control.display().to_string()),
            ("WAYLAND_DISPLAY".to_string(), self.wayland.display().to_string()),
            (crate::CAGED.to_string(), "1".to_string()),
        ];
        if !self.seen.is_empty() {
            // `~` is the sandbox copy's home, not the user's (#704).
            env.push(("HOME".to_string(), self.home.display().to_string()));
        }
        let a11y = self.runtime.join("at-spi/bus_0");
        if a11y.exists() {
            env.push(("AT_SPI_BUS_ADDRESS".to_string(), format!("unix:path={}", a11y.display())));
        }
        if let Some(number) = self.x_display() {
            env.push(("DISPLAY".to_string(), format!(":{number}")));
            env.push(("XAUTHORITY".to_string(), self.runtime.join(format!("nova/xauth/X{number}")).display().to_string()));
        }
        env
    }

    /// The X display of the NovaOS this runtime folder is: the one whose
    /// cookie it holds (nova-comp's `xwayland/auth.rs`). Not a `DISPLAY`
    /// this process was merely given: a sandbox copy's services, started
    /// by the user's systemd manager, inherit the user's own.
    fn x_display(&self) -> Option<u32> {
        let cookies: Vec<u32> = std::fs::read_dir(self.runtime.join("nova/xauth"))
            .map(|d| d.flatten().filter_map(|e| e.file_name().to_str()?.strip_prefix('X')?.parse().ok()).collect())
            .unwrap_or_default();
        x_display(std::env::var("DISPLAY").ok().as_deref(), &cookies)
    }
}

/// Of the X displays with a cookie in this runtime folder (`cookies`), the
/// one in `DISPLAY` (`:N` or `:N.S`), else the only one.
fn x_display(display: Option<&str>, cookies: &[u32]) -> Option<u32> {
    let given = display.and_then(|d| d.strip_prefix(':')?.split('.').next()?.parse::<u32>().ok());
    match (given, cookies) {
        (Some(n), _) if cookies.contains(&n) => Some(n),
        (_, [only]) => Some(*only),
        _ => None,
    }
}

/// The agents' home, and the homes they only see: a sandbox copy's own
/// (`sandbox`) over the `user`'s, else the user's.
fn homes(user: PathBuf, sandbox: Option<PathBuf>) -> (PathBuf, Vec<PathBuf>) {
    match sandbox {
        Some(own) if own != user => (own, vec![user]),
        _ => (user, Vec::new()),
    }
}

/// `/run/user/UID` of the user who owns `runtime`, when `runtime` is not
/// it: a sandbox copy's runtime folder (`/tmp/ns.NAME`) beside the user's
/// session on the monitor.
fn own_session(runtime: &Path) -> Option<PathBuf> {
    use std::os::unix::fs::MetadataExt;
    let uid = std::fs::metadata(runtime).ok()?.uid();
    session_of(runtime, uid)
}

fn session_of(runtime: &Path, uid: u32) -> Option<PathBuf> {
    let session = PathBuf::from(format!("/run/user/{uid}"));
    (session != runtime).then_some(session)
}

#[cfg(test)]
mod tests {
    use super::*;

    pub(crate) fn place() -> Place {
        Place {
            home: "/home/u".into(),
            runtime: "/run/user/1000".into(),
            agent_dir: "/run/user/1000/nova/agent".into(),
            control: "/run/user/1000/nova/agent/comp.sock".into(),
            wayland: "/run/user/1000/nova/agent/wayland".into(),
            temp: vec!["/tmp".into()],
            hidden: vec![],
            seen: vec![],
            kept: vec!["/home/u/.local/state/nova/agents".into()],
        }
    }

    #[test]
    fn what_the_agents_service_keeps_goes_into_every_cage_as_frozen() {
        let p = Place { kept: vec!["/tmp/check/state/nova/agents".into()], ..place() };
        assert_eq!(p.cage(Path::new("/home/u/p"), &[]).frozen, [PathBuf::from("/tmp/check/state/nova/agents")]);
    }

    #[test]
    fn a_sandbox_copys_agents_live_in_its_home_and_only_see_the_users() {
        // #704: a sandbox copy's agent listed the user's own ~.
        let own = PathBuf::from("/home/u/.local/state/nova-sandbox/t/home");
        assert_eq!(homes("/home/u".into(), Some(own.clone())), (own.clone(), vec![PathBuf::from("/home/u")]));
        assert_eq!(homes("/home/u".into(), None), ("/home/u".into(), vec![]), "the user's desktop");
        let p = Place { home: own.clone(), seen: vec!["/home/u".into()], ..place() };
        let c = p.cage(Path::new("/home/u/projects/x"), &[]);
        assert_eq!(c.writable, [PathBuf::from("/tmp")], "the user's project is not made writable");
        assert_eq!(c.seen, [PathBuf::from("/home/u")]);
        assert!(c.env.contains(&("HOME".into(), own.display().to_string())), "{:?}", c.env);
        assert!(!place().env().iter().any(|(k, _)| k == "HOME"), "on the user's desktop HOME is left as it is");
    }

    #[test]
    fn a_project_spelled_with_dots_is_judged_where_it_is() {
        let own = PathBuf::from("/home/u/.local/state/nova-sandbox/t/home");
        let p = Place { home: own, seen: vec!["/home/u".into()], ..place() };
        assert_eq!(p.cage(Path::new("/tmp/../home/u/projects/x"), &[]).writable, [PathBuf::from("/tmp")], "the user's project stays read-only");
        assert_eq!(place().cage(Path::new("/tmp/../home/u/p"), &[]).writable, [PathBuf::from("/tmp")], "in the home: no bind of its own");
        assert_eq!(place().cage(Path::new("/srv/a/../w"), &[]).writable, [PathBuf::from("/tmp"), PathBuf::from("/srv/w")]);
    }

    #[test]
    fn every_agent_reaches_its_folder_sudo_the_accessibility_bus_and_the_x_cookie() {
        let c = place().cage(Path::new("/home/u/projects/x"), &[]);
        let reach = ["/run/user/1000/nova/agent", "/run/user/1000/nova/sudo", "/run/user/1000/at-spi", "/run/user/1000/nova/xauth"];
        assert_eq!(c.reach, reach.map(PathBuf::from));
        assert_eq!(c.writable, [PathBuf::from("/tmp")], "a project in the home folder needs no bind of its own");
        assert!(c.env.contains(&("NOVA_COMP_SOCKET".into(), "/run/user/1000/nova/agent/comp.sock".into())));
        assert!(c.env.contains(&(crate::CAGED.into(), "1".into())), "a caged program knows it is (#808)");
    }

    #[test]
    fn a_sandbox_copys_agents_lose_the_users_session_too() {
        assert_eq!(session_of(Path::new("/tmp/ns.agentctl"), 1000), Some(PathBuf::from("/run/user/1000")));
        assert_eq!(session_of(Path::new("/run/user/1000"), 1000), None, "the user's own desktop hides it already");
        let c = Place { runtime: "/tmp/ns.x".into(), hidden: vec!["/run/user/1000".into()], ..place() }.cage(Path::new("/home/u/p"), &[]);
        assert_eq!(c.hidden, [PathBuf::from("/run/user/1000")]);
    }

    #[test]
    fn x11_apps_of_an_agent_go_to_this_novas_display_only() {
        assert_eq!(x_display(Some(":1"), &[1]), Some(1));
        assert_eq!(x_display(Some(":12.0"), &[3, 12]), Some(12));
        assert_eq!(x_display(Some(":0"), &[1]), Some(1), "a sandbox copy given the user's :0 takes its own");
        assert_eq!(x_display(None, &[1]), Some(1), "also when it was started before NovaOS exported it");
        assert_eq!(x_display(Some(":0"), &[]), None, "no NovaOS display: DISPLAY is unset");
        assert_eq!(x_display(Some("host:0"), &[1, 2]), None, "two and none named: neither is guessed");
    }

    #[test]
    fn without_a_display_of_its_own_the_cage_drops_the_one_it_was_given() {
        let c = Place { runtime: "/nonexistent/ns.x".into(), ..place() }.cage(Path::new("/home/u/p"), &[]);
        assert!(c.unset.contains(&"DISPLAY".into()) && c.unset.contains(&"XAUTHORITY".into()));
        assert!(!c.env.iter().any(|(k, _)| k == "DISPLAY"));
        let runtime = std::env::temp_dir().join(format!("nova-cage-x-{}", std::process::id()));
        std::fs::create_dir_all(runtime.join("nova/xauth")).unwrap();
        std::fs::write(runtime.join("nova/xauth/X4"), b"").unwrap();
        let c = Place { runtime: runtime.clone(), ..place() }.cage(Path::new("/home/u/p"), &[]);
        assert!(c.env.contains(&("DISPLAY".into(), ":4".into())));
        assert!(c.env.contains(&("XAUTHORITY".into(), runtime.join("nova/xauth/X4").display().to_string())));
        assert!(!c.unset.contains(&"DISPLAY".into()));
        std::fs::remove_dir_all(&runtime).unwrap();
    }

    #[test]
    fn a_project_elsewhere_is_writable_and_more_may_be_reached() {
        let c = place().cage(Path::new("/srv/work"), &["/run/user/1000/nova/agent.sock".into()]);
        assert!(c.writable.contains(&"/srv/work".into()));
        assert!(c.reach.contains(&"/run/user/1000/nova/agent.sock".into()));
    }
}
