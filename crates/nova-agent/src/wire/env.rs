// SPDX-License-Identifier: FSL-1.1-ALv2
// Copyright (c) 2026 Sergey Nemesh <snemesh@gmail.com>
//! Where the service listens and what its agents' environment says of them: the socket, the variables a
//! dispatcher, a task or a voice finds its role and its door by.

use std::path::PathBuf;

/// Overrides where the service listens ([`socket_path`]): a service of
/// its own for a test; the dispatcher's tools find the service that
/// started them by it.
pub const SOCKET_VAR: &str = "NOVA_AGENT_SOCKET";

/// The dispatcher's session id, in its agent's environment: its tools
/// (`nova-dispatch`) know by it whose tasks they handle.
pub const DISPATCHER_VAR: &str = "NOVA_DISPATCHER_ID";

/// A project's dispatcher: its project's id, in its agent's environment.
/// Its tools (`nova-dispatch`) give it what only a project's dispatcher
/// does (`tidy_project`); the system's dispatcher has none.
pub const PROJECT_VAR: &str = "NOVA_DISPATCHER_PROJECT";

/// A session that may start subtasks: its id, in its agent's environment
/// (`nova-subtasks` starts them under it).
pub const TASK_VAR: &str = "NOVA_TASK_ID";

/// A chat's voice companion: the chat it talks about, in its agent's
/// environment; its tools (`nova-subtasks`) pause the talk's microphone.
pub const COMPANION_VAR: &str = "NOVA_COMPANION_CHAT";

/// A dispatcher's secretary (`docs/system-brain/secretary.md`): `1` in its agent's environment, whose
/// [`COMPANION_VAR`] is then the dispatcher; its tools (`nova-subtasks`) are a secretary's.
pub const SECRETARY_VAR: &str = "NOVA_SECRETARY";

/// The door a task's tools (`nova-subtasks`) reach the service by: a
/// variable of its own, so the task's other tools keep [`SOCKET_VAR`].
pub const TASK_SOCKET_VAR: &str = "NOVA_TASK_SOCKET";

/// Where the service listens: [`SOCKET_VAR`], else
/// `$XDG_RUNTIME_DIR/nova/agent.sock`.
pub fn socket_path() -> PathBuf {
    match std::env::var_os(SOCKET_VAR) {
        Some(path) if !path.is_empty() => PathBuf::from(path),
        _ => runtime_dir().join("nova").join("agent.sock"),
    }
}

/// Make the service's folder, or take the one there when it is the user's
/// own and closed to everyone else. Without `XDG_RUNTIME_DIR` it lies in
/// the shared temporary folder, where another user could have made it
/// first to catch the socket.
pub fn private_dir(dir: &std::path::Path) -> std::io::Result<()> {
    use std::os::unix::fs::{DirBuilderExt, MetadataExt, PermissionsExt};
    std::fs::DirBuilder::new().recursive(true).mode(0o700).create(dir)?;
    let meta = std::fs::symlink_metadata(dir)?;
    // SAFETY: getuid(2) cannot fail.
    let me = unsafe { libc::getuid() };
    if !meta.is_dir() || meta.uid() != me || meta.permissions().mode() & 0o077 != 0 {
        return Err(std::io::Error::new(std::io::ErrorKind::PermissionDenied, format!("{} is not a private folder of this user", dir.display())));
    }
    Ok(())
}

fn runtime_dir() -> PathBuf {
    std::env::var_os("XDG_RUNTIME_DIR")
        .map(PathBuf::from)
        .unwrap_or_else(|| std::env::temp_dir().join(format!("nova-{}", uid())))
}

/// The user's id from `/proc/self`, for a runtime folder of our own when
/// `XDG_RUNTIME_DIR` is not set.
fn uid() -> String {
    std::fs::read_to_string("/proc/self/status")
        .ok()
        .and_then(|s| s.lines().find(|l| l.starts_with("Uid:")).and_then(|l| l.split_whitespace().nth(1)).map(String::from))
        .unwrap_or_else(|| "user".into())
}
