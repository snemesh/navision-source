// SPDX-License-Identifier: FSL-1.1-ALv2
// Copyright (c) 2026 Sergey Nemesh <snemesh@gmail.com>
//! «Стол агента»: a NovaOS of the agent's own, nested in a window of the
//! user's ([`crate::Request::AgentDesk`]). It has its own Wayland socket,
//! control socket, seat and pointer, so the agent's hands and the apps it
//! starts stay there while the user works on their own desktop and watches
//! the window.
//!
//! Its sockets are named after the desktop it lives on: the Wayland socket
//! `<outer>-agent` ([`agent_desk_wayland`]), the control socket next to
//! every other (`comp-<outer>-agent.sock`) and, for agents, the folder
//! `desk` in the outer desktop's agent folder ([`crate::agent_dir_in`]):
//! [`agent_desk_socket`] is the agents' control socket there, so an agent
//! sandboxed on the outer desktop reaches the desk it opened. The user's
//! `NOVA_COMP_SOCKET` never applies to it: that one names the user's
//! compositor.

use serde::{Deserialize, Serialize};
use std::{
    ffi::OsStr,
    path::{Path, PathBuf},
};

/// What [`crate::Request::AgentDesk`] does.
#[derive(Debug, Clone, Copy, Default, PartialEq, Eq, Serialize, Deserialize)]
#[serde(rename_all = "snake_case")]
pub enum DeskAction {
    /// Start it on the configured testing workspace, unless it runs.
    Open,
    /// Close its window: the nested NovaOS ends, and the apps in it lose
    /// their desktop.
    Close,
    /// Only tell how it is.
    #[default]
    Status,
}

/// The agent desk as the user's compositor sees it ([`crate::Message::AgentDesk`]).
#[derive(Debug, Clone, Default, PartialEq, Serialize, Deserialize)]
pub struct DeskInfo {
    /// Its window is open, or it is starting.
    pub running: bool,
    /// Its window among the user's (an id of [`crate::Request::Windows`]),
    /// once shown.
    #[serde(default, skip_serializing_if = "Option::is_none")]
    pub window: Option<u64>,
    /// Its process, while the user's compositor knows it (it started it).
    #[serde(default, skip_serializing_if = "Option::is_none")]
    pub pid: Option<u32>,
    /// Its Wayland socket (a name in `XDG_RUNTIME_DIR`): apps it shows run with
    /// this `WAYLAND_DISPLAY`.
    pub wayland: String,
    /// Its control socket for agents ([`agent_desk_socket`]): requests
    /// sent here act on the agent desk, with what agents may not do refused.
    pub socket: String,
}

/// The Wayland socket of the agent desk nested in the desktop on `outer`
/// (a name or path as in `WAYLAND_DISPLAY`; `None`: the NovaOS desktop).
pub fn agent_desk_wayland(outer: Option<&OsStr>) -> String {
    let outer = outer.and_then(|w| Path::new(w).file_name()).map(|n| n.to_string_lossy().into_owned()).unwrap_or_else(|| crate::DESKTOP_WAYLAND.into());
    format!("{outer}{DESK_SUFFIX}")
}

/// What an agent desk's Wayland socket adds to its desktop's.
pub(crate) const DESK_SUFFIX: &str = "-agent";

/// The agents' control socket of the agent desk nested in the desktop on
/// `outer`: in the desk's folder inside the outer desktop's agent folder.
pub fn agent_desk_socket(outer: Option<&OsStr>) -> PathBuf {
    crate::agent_dir_for(Some(OsStr::new(&agent_desk_wayland(outer)))).join(crate::AGENT_CONTROL)
}

#[cfg(test)]
mod tests {
    use super::*;
    use crate::{to_line, Message, Request};

    #[test]
    fn agent_desk_sockets_are_named_after_the_outer_desktop() {
        assert_eq!(agent_desk_wayland(None), "wayland-nova-agent");
        assert_eq!(agent_desk_wayland(Some(OsStr::new("wayland-nova"))), "wayland-nova-agent");
        assert_eq!(agent_desk_wayland(Some(OsStr::new("/run/user/1000/wayland-test"))), "wayland-test-agent", "a path names its socket");
        let socket = agent_desk_socket(Some(OsStr::new("wayland-test")));
        assert!(socket.ends_with("nova/agent-wayland-test/desk/comp.sock"), "{}", socket.display());
        assert!(socket.starts_with(crate::agent_dir_for(Some(OsStr::new("wayland-test")))), "inside the outer desktop's agent folder");
        assert!(agent_desk_socket(None).ends_with("nova/agent/desk/comp.sock"));
        assert_ne!(agent_desk_socket(None), crate::socket_in(&crate::path::runtime_dir(), None), "never the desktop's own");
    }

    #[test]
    fn agent_desk_wire_spelling() {
        let req: Request = serde_json::from_str(r#"{"op":"agent_desk","action":"open","width":1600,"height":1000}"#).unwrap();
        assert_eq!(req, Request::AgentDesk { action: DeskAction::Open, width: Some(1600), height: Some(1000) });
        let req: Request = serde_json::from_str(r#"{"op":"agent_desk"}"#).unwrap();
        assert_eq!(req, Request::AgentDesk { action: DeskAction::Status, width: None, height: None }, "status by default");
        let info = DeskInfo { running: true, window: Some(4), pid: None, wayland: "wayland-nova-agent".into(), socket: "/run/user/1000/nova/comp-wayland-nova-agent.sock".into() };
        let line = to_line(&Message::AgentDesk(info.clone()));
        assert!(std::str::from_utf8(&line).unwrap().starts_with(r#"{"kind":"agent_desk","running":true,"window":4,"#));
        assert_eq!(serde_json::from_slice::<Message>(&line).unwrap(), Message::AgentDesk(info));
    }
}
