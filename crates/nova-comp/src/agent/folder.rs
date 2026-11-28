// SPDX-License-Identifier: FSL-1.1-ALv2
// Copyright (c) 2026 Sergey Nemesh <snemesh@gmail.com>
//! The agent folder (`nova_ipc::agent_dir_in`): all of this compositor
//! that agents in their sandbox reach, the only NovaOS folder bound into
//! it (`docs/ROOT.md`, stage 2). Two sockets in it:
//!
//! - `wayland` ([`nova_ipc::AGENT_WAYLAND`]): its clients are sandboxed
//!   like a Flatpak's (`handlers::privilege`, engine `org.novaos.agent`):
//!   no screen capture, no lock, no layer shell, no other windows' handles.
//! - `comp.sock` ([`nova_ipc::AGENT_CONTROL`]): the control socket again,
//!   every client an agent's, with what agents may not do refused
//!   (`ipc::agent`).
//!
//! The folder is private (0700, ours) and made at start. The desktop's
//! stays when NovaOS ends, so a sandbox that outlives a restart keeps it
//! bound and finds the new sockets in it; any other compositor's (a
//! headless check, an agent desk) goes with it. Both listeners sit in the
//! event loop and wake it only when a client connects.

use crate::{handlers::Sandbox, ipc::Door, state::{ClientState, NovaState}};
use smithay::reexports::{
    calloop::{
        generic::Generic,
        timer::{TimeoutAction, Timer},
        Interest, Mode, PostAction, RegistrationToken,
    },
    wayland_server::ListeningSocket,
};
use std::{ffi::OsStr, os::unix::fs::PermissionsExt, path::PathBuf, time::Duration};

#[derive(Debug, Default)]
pub struct AgentFolder {
    /// Where it is, once made.
    dir: Option<PathBuf>,
    /// The agents' Wayland listener, to resume it after a pause.
    wayland: Option<RegistrationToken>,
}

/// Whether the folder of the compositor on Wayland socket `socket` stays
/// when it ends: only the desktop's, which sandboxes keep bound.
fn kept(socket: &OsStr) -> bool {
    socket == nova_ipc::DESKTOP_WAYLAND
}

impl AgentFolder {
    /// The folder, once made.
    pub fn dir(&self) -> Option<PathBuf> {
        self.dir.clone()
    }
}

impl NovaState {
    /// Make the agent folder and serve both sockets in it. Without it
    /// NovaOS works on; sandboxed agents just cannot reach it.
    pub fn start_agent_folder(&mut self) {
        let dir = nova_ipc::agent_dir_for(Some(&self.socket_name));
        if let Err(err) = nova_ipc::private_dirs(&dir) {
            tracing::warn!(%err, dir = %dir.display(), "no agent folder");
            return;
        }
        self.agent_folder.dir = Some(dir.clone());
        self.listen_agent_wayland(dir.join(nova_ipc::AGENT_WAYLAND));
        self.listen_ipc(&dir.join(nova_ipc::AGENT_CONTROL), Door::Agent);
        sweep_later(dir);
    }

    fn listen_agent_wayland(&mut self, path: PathBuf) {
        let socket = match ListeningSocket::bind_absolute(path.clone()) {
            Ok(socket) => socket,
            Err(err) => {
                tracing::warn!(?err, path = %path.display(), "no Wayland socket for agents");
                return;
            }
        };
        // Its folder is private already; the socket too, as the control socket is.
        let _ = std::fs::set_permissions(&path, std::fs::Permissions::from_mode(0o600));
        let source = Generic::new(socket, Interest::READ, Mode::Level);
        match self.loop_handle.insert_source(source, |_, socket, state| Ok(state.accept_agent_client(socket))) {
            Ok(token) => {
                self.agent_folder.wayland = Some(token);
                tracing::info!(path = %path.display(), "Wayland socket for agents ready");
            }
            Err(err) => tracing::warn!(error = %err.error, "no Wayland socket for agents"),
        }
    }

    /// Let in every agent's program that knocks, sandboxed.
    fn accept_agent_client(&mut self, socket: &ListeningSocket) -> PostAction {
        loop {
            match socket.accept() {
                Ok(Some(stream)) => {
                    let data = ClientState { sandbox: Some(Sandbox::agent()), ..ClientState::default() };
                    match crate::programs::wire::insert(&mut self.dh, stream, data) {
                        Ok(client) => tracing::debug!(client = ?client.id(), "an agent's Wayland client"),
                        Err(err) => tracing::warn!(?err, "rejecting an agent's client"),
                    }
                }
                Ok(None) => return PostAction::Continue,
                Err(err) if err.kind() == std::io::ErrorKind::Interrupted => {}
                Err(err) => {
                    // Out of descriptors: the socket stays readable, so
                    // pause it rather than spin.
                    tracing::warn!(%err, "agents' Wayland socket: cannot accept, pausing for a second");
                    let resume = self.loop_handle.insert_source(Timer::from_duration(Duration::from_secs(1)), |_, _, state| {
                        if let Some(token) = state.agent_folder.wayland {
                            let _ = state.loop_handle.enable(&token);
                        }
                        TimeoutAction::Drop
                    });
                    return if resume.is_ok() { PostAction::Disable } else { PostAction::Continue };
                }
            }
        }
    }

    /// The folder to remove once its sockets are gone (with the event
    /// loop), if it goes with this compositor.
    pub fn agent_folder_to_remove(&self) -> Option<PathBuf> {
        self.agent_folder.dir.clone().filter(|_| !kept(&self.socket_name))
    }
}

/// How old a folder must be before it is taken for left behind: a
/// compositor starting just now may not answer yet.
const SETTLED: Duration = Duration::from_secs(60);

/// Whether folder `name` beside ours (`own`) was left by a compositor that
/// is gone: another one's (`agent-…`, never the desktop's `agent`), older
/// than [`SETTLED`], whose control socket does not answer.
fn left_behind(name: &str, own: &str, answers: bool, age: Duration) -> bool {
    name.starts_with("agent-") && name != own && !answers && age >= SETTLED
}

/// Folders of compositors that were killed (checks stopped with `kill`
/// never remove theirs) go, on a thread of their own: the disk is not the
/// main thread's.
fn sweep_later(own: PathBuf) {
    let spawned = nova_panic::spawn("nova-agent-sweep", move || {
        let (Some(parent), Some(own_name)) = (own.parent(), own.file_name().and_then(|n| n.to_str())) else { return };
        let Ok(entries) = std::fs::read_dir(parent) else { return };
        for entry in entries.flatten() {
            let name = entry.file_name().to_string_lossy().into_owned();
            let path = entry.path();
            let age = entry.metadata().ok().and_then(|m| m.modified().ok()).and_then(|t| t.elapsed().ok()).unwrap_or_default();
            let answers = std::os::unix::net::UnixStream::connect(path.join(nova_ipc::AGENT_CONTROL)).is_ok();
            if entry.file_type().is_ok_and(|t| t.is_dir()) && left_behind(&name, own_name, answers, age) {
                match std::fs::remove_dir_all(&path) {
                    Ok(()) => tracing::debug!(dir = %path.display(), "removed an agent folder left behind"),
                    Err(err) => tracing::debug!(%err, dir = %path.display(), "cannot remove an agent folder left behind"),
                }
            }
        }
    });
    if let Err(err) = spawned {
        tracing::debug!(%err, "no sweep of agent folders left behind");
    }
}

/// Remove the folder of a compositor that ended, if nothing else is in it
/// (an agent desk's folder inside it, a socket of another compositor).
pub fn remove(dir: PathBuf) {
    if let Err(err) = std::fs::remove_dir(&dir) {
        tracing::debug!(%err, dir = %dir.display(), "agent folder stays");
    }
}

#[cfg(test)]
mod tests {
    use super::*;

    #[test]
    fn only_folders_of_compositors_gone_are_swept() {
        let old = Duration::from_secs(600);
        assert!(left_behind("agent-wayland-check-1", "agent", false, old));
        assert!(!left_behind("agent", "agent-wayland-check-1", false, old), "never the desktop's");
        assert!(!left_behind("agent-wayland-check-1", "agent-wayland-check-1", false, old), "never our own");
        assert!(!left_behind("agent-wayland-check-1", "agent", true, old), "one that answers is alive");
        assert!(!left_behind("agent-wayland-check-1", "agent", false, Duration::from_secs(5)), "a new one may not answer yet");
        assert!(!left_behind("comp.sock", "agent", false, old));
    }

    #[test]
    fn only_the_desktops_folder_outlives_its_compositor() {
        assert!(kept(OsStr::new("wayland-nova")));
        assert!(!kept(OsStr::new("wayland-nova-agent")), "an agent desk's goes with it");
        assert!(!kept(OsStr::new("wayland-shellcheck-1-plain")));
    }

    #[test]
    fn a_folder_with_something_in_it_stays() {
        let dir = std::env::temp_dir().join(format!("nova-agent-folder-{}", std::process::id()));
        std::fs::create_dir_all(dir.join("desk")).unwrap();
        remove(dir.clone());
        assert!(dir.exists(), "the desk's folder is still in it");
        remove(dir.join("desk"));
        remove(dir.clone());
        assert!(!dir.exists());
    }
}
