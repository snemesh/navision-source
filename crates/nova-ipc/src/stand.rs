// SPDX-License-Identifier: FSL-1.1-ALv2
// Copyright (c) 2026 Sergey Nemesh <snemesh@gmail.com>
//! «Стенд»: a build of NovaOS under test — a worktree's `target/release` —
//! nested in a window of the user's the way «Стол агента» is, but under a
//! name of its own, so several builds are checked side by side, one stand
//! each. Its Wayland socket is `<outer>-stand-<name>` ([`stand_wayland`]),
//! its agents' control socket sits in its own agent folder
//! ([`stand_socket`]), and its window is told apart by the app id
//! `nova-stand-<name>` ([`stand_app_id`]). Names are short and plain
//! ([`stand_name`]): they go into socket names, app ids and command lines.

use std::{
    ffi::OsStr,
    path::{Path, PathBuf},
};

/// The longest name a stand takes.
const NAME_MAX: usize = 32;

/// The name a stand is known by, from anything (a worktree's folder name):
/// lowercase ASCII letters, digits and single dashes, at most 32 of them;
/// `None` when nothing of it is left.
pub fn stand_name(raw: &str) -> Option<String> {
    let mut name = String::new();
    for c in raw.chars().flat_map(char::to_lowercase) {
        let c = if c.is_ascii_alphanumeric() { c } else { '-' };
        if c == '-' && (name.is_empty() || name.ends_with('-')) {
            continue;
        }
        if name.len() == NAME_MAX {
            break;
        }
        name.push(c);
    }
    let name = name.trim_end_matches('-').to_string();
    (!name.is_empty()).then_some(name)
}

/// The Wayland socket of stand `name` nested in the desktop on `outer` (a
/// name or path as in `WAYLAND_DISPLAY`; `None`: the NovaOS desktop).
pub fn stand_wayland(outer: Option<&OsStr>, name: &str) -> String {
    let outer = outer.and_then(|w| Path::new(w).file_name()).map(|n| n.to_string_lossy().into_owned()).unwrap_or_else(|| crate::DESKTOP_WAYLAND.into());
    format!("{outer}-stand-{name}")
}

/// The agents' control socket of stand `name` on `outer`.
pub fn stand_socket(outer: Option<&OsStr>, name: &str) -> PathBuf {
    crate::agent_dir_for(Some(OsStr::new(&stand_wayland(outer, name)))).join(crate::AGENT_CONTROL)
}

/// The app id of stand `name`'s window among the user's.
pub fn stand_app_id(name: &str) -> String {
    format!("nova-stand-{name}")
}

/// The title of stand `name`'s window.
pub fn stand_title(name: &str) -> String {
    format!("Стенд · {name}")
}

#[cfg(test)]
mod tests {
    use super::*;

    #[test]
    fn names_are_short_and_plain() {
        assert_eq!(stand_name("browser-front").as_deref(), Some("browser-front"));
        assert_eq!(stand_name("Interesting_Kowalevski d13f3d").as_deref(), Some("interesting-kowalevski-d13f3d"));
        assert_eq!(stand_name("--a//b--").as_deref(), Some("a-b"));
        assert_eq!(stand_name("Стенд").as_deref(), None, "nothing plain is left");
        assert_eq!(stand_name("").as_deref(), None);
        let long = stand_name(&"x".repeat(50)).unwrap();
        assert_eq!(long.len(), NAME_MAX);
        assert!(!stand_name(&format!("{}-y", "x".repeat(31))).unwrap().ends_with('-'), "cut at a dash: the dash goes too");
    }

    #[test]
    fn a_stand_has_sockets_of_its_own() {
        assert_eq!(stand_wayland(Some(OsStr::new("wayland-nova")), "fix"), "wayland-nova-stand-fix");
        assert_eq!(stand_wayland(None, "fix"), "wayland-nova-stand-fix");
        assert_eq!(stand_wayland(Some(OsStr::new("/run/user/1000/wayland-t")), "a"), "wayland-t-stand-a", "a path names its socket");
        let socket = stand_socket(Some(OsStr::new("wayland-t")), "a");
        assert!(socket.ends_with("nova/agent-wayland-t-stand-a/comp.sock"), "{}", socket.display());
        assert_ne!(socket, crate::agent_desk_socket(Some(OsStr::new("wayland-t"))), "never the agent desk's");
        assert_ne!(stand_socket(None, "a"), stand_socket(None, "b"));
        assert_eq!(stand_app_id("a"), "nova-stand-a");
        assert_eq!(stand_title("a"), "Стенд · a");
    }
}
