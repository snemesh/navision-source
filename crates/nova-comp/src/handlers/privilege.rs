// SPDX-License-Identifier: FSL-1.1-ALv2
// Copyright (c) 2026 Sergey Nemesh <snemesh@gmail.com>
//! Which clients see the globals that reach past their own windows: lock
//! the session, draw over everything and take the keyboard
//! (ext-session-lock, wlr-layer-shell), list and drive every window
//! (ext-foreign-toplevel-list, wlr-foreign-toplevel-management), copy the
//! screen (wlr-screencopy, ext-image-copy-capture with its source
//! managers), and open sandboxes of their own (wp-security-context-v1).
//!
//! A client a sandbox (Flatpak) let in through its security-context
//! listener does not see them, nor does one of the agents' Wayland socket
//! (`crate::agent::folder`); panels, lockers, screenshot tools and the
//! screen-sharing portal run outside sandboxes and see them all. Every such
//! global's filter asks [`privileged`], and nothing else decides it.

use crate::state::ClientState;
use smithay::{reexports::wayland_server::Client, wayland::security_context::SecurityContext};

/// The sandbox a client came from, as it named itself.
#[derive(Debug, Clone, PartialEq, Eq)]
pub struct Sandbox {
    /// `flatpak`, or [`AGENT_ENGINE`].
    pub engine: Option<String>,
    pub app_id: Option<String>,
    pub instance_id: Option<String>,
}

/// The sandbox engine of the agents' Wayland socket's clients.
pub const AGENT_ENGINE: &str = "org.novaos.agent";

impl Sandbox {
    /// A client of the agents' Wayland socket: some program of a sandboxed agent.
    pub fn agent() -> Sandbox {
        Sandbox { engine: Some(AGENT_ENGINE.into()), app_id: None, instance_id: None }
    }
}

impl From<SecurityContext> for Sandbox {
    fn from(c: SecurityContext) -> Sandbox {
        Sandbox { engine: c.sandbox_engine, app_id: c.app_id, instance_id: c.instance_id }
    }
}

/// Whether `client` sees the privileged globals: every client but one that
/// came from a sandbox (a sandbox's listener, the agents' socket).
/// Xwayland, which NovaOS starts itself, has other client data and counts
/// as privileged.
pub fn privileged(client: &Client) -> bool {
    client.get_data::<ClientState>().is_none_or(|c| c.sandbox.is_none())
}

#[cfg(test)]
mod tests {
    use super::*;
    use smithay::reexports::wayland_server::{backend::ClientData, Display};
    use std::{os::unix::net::UnixStream, sync::Arc};

    /// Client data of another kind, as Xwayland's.
    struct Other;
    impl ClientData for Other {}

    /// A client inserted with `data`, and the other end of its socket.
    fn connect(display: &Display<()>, data: Arc<dyn ClientData>) -> (Client, UnixStream) {
        let (ours, theirs) = UnixStream::pair().unwrap();
        (display.handle().insert_client(ours, data).unwrap(), theirs)
    }

    #[test]
    fn only_clients_of_a_sandbox_lose_the_privileged_globals() {
        let display = Display::<()>::new().unwrap();
        let (own, _a) = connect(&display, Arc::new(ClientState::default()));
        assert!(privileged(&own), "a client of NovaOS's own socket");
        let context = SecurityContext {
            sandbox_engine: Some("flatpak".into()),
            app_id: Some("org.example.App".into()),
            instance_id: None,
            creator_client_id: own.id(),
        };
        let data = ClientState { sandbox: Some(context.into()), ..ClientState::default() };
        let (sandboxed, _b) = connect(&display, Arc::new(data));
        assert!(!privileged(&sandboxed), "a client of a sandbox's listener");
        let (agent, _d) = connect(&display, Arc::new(ClientState { sandbox: Some(Sandbox::agent()), ..ClientState::default() }));
        assert!(!privileged(&agent), "a client of the agents' socket");
        let (xwayland, _c) = connect(&display, Arc::new(Other));
        assert!(privileged(&xwayland), "a client NovaOS inserted with other data");
    }
}
