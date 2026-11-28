// SPDX-License-Identifier: FSL-1.1-ALv2
// Copyright (c) 2026 Sergey Nemesh <snemesh@gmail.com>
//! The service's sockets, one per kind of client: the whole protocol for
//! the user's windows and tools, the dispatcher's own door with its
//! policy (`hub/door.rs`), a task's door to its subtasks with its own
//! (`hub/task_door.rs`), and the door agents' commands leave their cage
//! by ([`crate::host`]). Each agent door lies in a folder of its own, so a
//! cage binds that folder and nothing else of the service.

use std::{
    os::unix::net::UnixListener,
    path::{Path, PathBuf},
};

/// Which socket a client came by: what it may ask.
#[derive(Debug, Clone, Copy, PartialEq, Eq, Default)]
pub enum Door {
    /// The user's: everything.
    #[default]
    Full,
    /// The dispatcher's: its tasks only (`hub/door.rs`).
    Dispatcher,
    /// A task's: its own subtasks only (`hub/task_door.rs`).
    Task,
}

/// Where the service's sockets are.
#[derive(Debug, Clone, PartialEq, Eq)]
pub struct Doors {
    pub full: PathBuf,
    /// `<dir>/dispatch/agent.sock`, the dispatcher's tools' socket.
    pub dispatch: PathBuf,
    /// `<dir>/tasks/agent.sock`, the tasks' tools' socket (`nova-subtasks`).
    pub tasks: PathBuf,
    /// `<dir>/host/host.sock` ([`nova_host::socket_in`]).
    pub host: PathBuf,
}

impl Doors {
    /// The doors of a service listening on `full`.
    pub fn around(full: &Path) -> Doors {
        let dir = full.parent().unwrap_or(Path::new("/"));
        let tasks = dir.join("tasks").join("agent.sock");
        Doors { full: full.to_path_buf(), dispatch: dir.join("dispatch").join("agent.sock"), tasks, host: nova_host::socket_in(dir) }
    }

    /// The folder a cage binds to reach `socket`.
    pub fn folder(socket: &Path) -> PathBuf {
        socket.parent().map(Path::to_path_buf).unwrap_or_default()
    }

    /// Listen at `socket`, in a folder closed to everyone else.
    pub fn bind(socket: &Path) -> Result<UnixListener, String> {
        if let Some(dir) = socket.parent() {
            nova_agent::wire::private_dir(dir).map_err(|e| format!("{}: {e}", dir.display()))?;
        }
        let _ = std::fs::remove_file(socket);
        UnixListener::bind(socket).map_err(|e| format!("{}: {e}", socket.display()))
    }

    /// Take the sockets away when the service stops.
    pub fn remove(&self) {
        for socket in [&self.full, &self.dispatch, &self.tasks, &self.host] {
            let _ = std::fs::remove_file(socket);
        }
    }
}

#[cfg(test)]
mod tests {
    use super::*;

    #[test]
    fn each_agent_door_is_a_folder_of_its_own() {
        let d = Doors::around(Path::new("/run/user/1000/nova/agent.sock"));
        assert_eq!(d.dispatch, Path::new("/run/user/1000/nova/dispatch/agent.sock"));
        assert_eq!(d.host, Path::new("/run/user/1000/nova/host/host.sock"));
        assert_eq!(Doors::folder(&d.tasks), Path::new("/run/user/1000/nova/tasks"));
        assert_eq!(Doors::folder(&d.dispatch), Path::new("/run/user/1000/nova/dispatch"));
        assert_ne!(Doors::folder(&d.dispatch), Doors::folder(&d.full), "binding a door never binds the full socket");
    }
}
