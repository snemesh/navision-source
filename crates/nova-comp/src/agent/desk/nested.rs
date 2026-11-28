// SPDX-License-Identifier: FSL-1.1-ALv2
// Copyright (c) 2026 Sergey Nemesh <snemesh@gmail.com>
//! Running as «Стол агента» (`--agent-desk`): a NovaOS nested in a window
//! of the user's that keeps out of the user's way. A «Стенд» (`--stand
//! NAME`, a build under test) runs the same way under names of its own:
//! sockets `nova_ipc::stand_wayland`, terminals in `<keep>-stand-NAME`.
//!
//! - Its own sockets: the Wayland socket `<outer>-agent` and the control
//!   socket named after it (`nova_ipc::agent_desk_wayland`); a
//!   `NOVA_COMP_SOCKET` it inherited names the user's compositor and is
//!   dropped, so `nova-ctl` and agents started inside reach this one. Its
//!   agent folder is `desk` in the outer desktop's (`nova_ipc::agent_dir_in`),
//!   so agents sandboxed there reach the desk they open.
//! - The user's settings and state, copied: it and its apps read and write
//!   copies of `settings.json` and NovaOS's small state files ([`super::home`]),
//!   so changes made in it reach its windows and last until it closes, and
//!   the main session's files and the layout snapshot stay the user's.
//! - Apart from the user's apps: terminals are `nova-keeper` sessions in a
//!   folder of their own (`NOVA_KEEP_DIR=<the user's>-agent`), so the main
//!   session never reopens or ends them; a stand's end when it ends; `NOVA_AGENT_DESK=1` tells `scripts/nova-browser` and
//!   `scripts/nova-claude` to use profiles of their own — Chrome and Claude
//!   keep one running copy per profile, and a shared one would open the
//!   agent's window on the user's desktop.
//! - A still wallpaper ([`still_wallpaper`]): an idle desk sends the user's
//!   desktop no frames.
//! - No session services twice: it does not check the agent CLIs (Settings
//!   → Помощник), does not start `nova-voxd` to look for a dictation key,
//!   and reopens no Claude windows; `nova-sysd` and Xwayland start on
//!   demand as anywhere.

use std::{
    ffi::OsStr,
    path::{Path, PathBuf},
};

/// Where `nova-keeper` keeps the terminal sessions (`nova_keep::dir`).
pub const KEEP_DIR_ENV: &str = "NOVA_KEEP_DIR";

/// The environment a nested desk on Wayland socket `outer` (stand `stand`,
/// else the agent desk) sets up for itself and its apps, `keep` being the
/// user's terminal sessions folder: a value to set, or `None` to remove.
/// `named` is the real parent name when `outer` is the cage's connection alias.
pub fn environment(outer: Option<&OsStr>, keep: &Path, stand: Option<&str>, named: Option<&OsStr>) -> Vec<(&'static str, Option<String>)> {
    let outer = named.or(outer);
    let (wayland, keep) = match stand {
        Some(name) => (nova_ipc::stand_wayland(outer, name), format!("{}-stand-{name}", keep.display())),
        None => (nova_ipc::agent_desk_wayland(outer), format!("{}-agent", keep.display())),
    };
    vec![
        ("NOVA_WAYLAND_SOCKET", Some(wayland)),
        ("NOVA_COMP_SOCKET", None),
        ("NOVA_TEST_OUTER_WAYLAND", None),
        (KEEP_DIR_ENV, Some(keep)),
        ("NOVA_AGENT_DESK", Some("1".into())),
    ]
}

/// The wallpaper stands still on the agent desk: every frame of its
/// twinkling dust or drifting folds would be a frame of the window on the
/// user's desktop, and would keep the user's screen from ever settling.
/// Only in memory: the user's settings stay as they are.
pub fn still_wallpaper(settings: &mut crate::settings::Settings) {
    settings.set_dust(false);
    settings.set_motion(false);
}

/// What a nested desk leaves behind it when it ends ([`Nested::leave`]).
#[derive(Debug)]
pub struct Nested {
    /// Its copies of the user's files ([`super::home`]).
    home: Option<super::home::Home>,
    /// A stand's terminals' folder: its sessions end with it (#1341). The
    /// agent desk's terminals outlive it, as the user's outlive NovaOS.
    terminals: Option<PathBuf>,
}

impl Nested {
    /// The desk is done: a stand's terminals end and the copies go.
    pub fn leave(self) {
        if let Some(dir) = &self.terminals {
            end_terminals(dir);
        }
        if let Some(home) = self.home {
            home.remove();
        }
    }
}

/// End the sessions of a stand's terminals' folder and remove it.
fn end_terminals(dir: &Path) {
    let ended = nova_keep::end_all_in(dir);
    if ended > 0 {
        tracing::info!(ended, folder = %dir.display(), "stand: its terminal sessions ended");
    }
    // Their sockets go as they end; the logs and the counter stay behind.
    let _ = std::fs::remove_dir_all(dir);
}

/// Become the agent desk, or stand `stand`. Runs first in `main`, before
/// any thread exists (the environment is the process's own).
pub fn prepare(stand: Option<&str>) -> Nested {
    let outer = std::env::var_os("WAYLAND_DISPLAY");
    let named = std::env::var_os("NOVA_TEST_OUTER_WAYLAND");
    let keep = nova_keep::dir();
    let runtime = keep.parent().map_or_else(|| keep.clone(), Path::to_path_buf);
    let folder = super::home::Home::folder(&runtime, stand, std::process::id());
    let home = match super::home::Home::set_up(folder, &nova_paths::xdg::settings(), &nova_paths::xdg::state_home()) {
        Ok(home) => Some(home),
        Err(err) => {
            tracing::warn!(%err, "nested desk: no copies of the user's files; it writes none");
            None
        }
    };
    let mut terminals = None;
    for (key, value) in environment(outer.as_deref(), &keep, stand, named.as_deref()) {
        match value {
            Some(value) => {
                if key == KEEP_DIR_ENV && stand.is_some() {
                    terminals = Some(PathBuf::from(&value));
                }
                std::env::set_var(key, value)
            }
            None => std::env::remove_var(key),
        }
    }
    for (key, value) in home.iter().flat_map(super::home::Home::environment) {
        std::env::set_var(key, value);
    }
    // Sessions a killed stand of this name left: this one starts with none.
    if let Some(dir) = &terminals {
        end_terminals(dir);
    }
    crate::fs::disk::confine(home.as_ref().map(|h| h.root().to_owned()));
    tracing::info!(outer = ?outer, stand, home = ?home.as_ref().map(|h| h.root()), "running as the agent desk");
    Nested { home, terminals }
}

#[cfg(test)]
mod tests {
    use super::*;

    #[test]
    fn the_desk_has_sockets_and_terminals_of_its_own() {
        let env = environment(Some(OsStr::new("wayland-nova")), Path::new("/run/user/1000/nova/keep"), None, None);
        let get = |k: &str| env.iter().find(|(key, _)| *key == k).map(|(_, v)| v.clone());
        assert_eq!(get("NOVA_WAYLAND_SOCKET"), Some(Some("wayland-nova-agent".into())));
        assert_eq!(get("NOVA_COMP_SOCKET"), Some(None), "the user's control socket is not this one's");
        assert_eq!(get(KEEP_DIR_ENV), Some(Some("/run/user/1000/nova/keep-agent".into())), "terminal sessions of its own");
        assert_eq!(get("NOVA_AGENT_DESK"), Some(Some("1".into())));
        assert_eq!(environment(Some(OsStr::new("/tmp/r/wayland-t")), Path::new("/k"), None, None)[0].1.as_deref(), Some("wayland-t-agent"));
    }

    #[test]
    fn a_stand_has_sockets_and_terminals_of_its_own() {
        let env = environment(Some(OsStr::new("wayland-nova")), Path::new("/run/user/1000/nova/keep"), Some("fix"), None);
        let get = |k: &str| env.iter().find(|(key, _)| *key == k).map(|(_, v)| v.clone());
        assert_eq!(get("NOVA_WAYLAND_SOCKET"), Some(Some("wayland-nova-stand-fix".into())), "not the agent desk's");
        assert_eq!(get(KEEP_DIR_ENV), Some(Some("/run/user/1000/nova/keep-stand-fix".into())));
        assert_eq!(get("NOVA_COMP_SOCKET"), Some(None));
        assert_eq!(get("NOVA_AGENT_DESK"), Some(Some("1".into())), "the dock's apps keep off the user's profiles");
    }

    #[test]
    fn a_caged_stand_names_sockets_after_the_parent_not_its_connection_alias() {
        let env = environment(Some(OsStr::new("/r/nova/agent/wayland")), Path::new("/k"), Some("fix"), Some(OsStr::new("wayland-nova")));
        assert_eq!(env[0].1.as_deref(), Some("wayland-nova-stand-fix"));
        assert!(env.contains(&("NOVA_TEST_OUTER_WAYLAND", None)), "a descendant must use its own parent");
        assert!(!env.iter().any(|(key, _)| *key == "WAYLAND_DISPLAY"), "the connection still uses the cage's reachable socket");
    }

    #[test]
    fn the_desk_wallpaper_stands_still() {
        let mut settings = crate::settings::Settings::default();
        settings.set_dust(true);
        settings.set_motion(true);
        still_wallpaper(&mut settings);
        assert!(!settings.dust() && !settings.motion());
    }
}
