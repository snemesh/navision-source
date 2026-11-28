// SPDX-License-Identifier: FSL-1.1-ALv2
// Copyright (c) 2026 Sergey Nemesh <snemesh@gmail.com>
//! Commands that leave an agent's cage (`docs/ROOT.md`, stage 2). The cage
//! has no systemd of the user and no session bus, so `systemctl --user`,
//! `systemd-run --user` and `busctl --user` cannot work inside it; agents
//! still restart their services and look at them. Their tools of these
//! names are [`CLIENT`] (links in the folder first in their `PATH`, one
//! per [`TOOLS`]): what does not leave (the system's scope) runs the real
//! one in the cage, and the rest goes to nova-agentd over its host socket
//! ([`SOCKET`] in [`DIR`], the only part of the service an agent reaches)
//! with the client's stdin, stdout and stderr ([`pass`]). The service
//! finds the session that asks by the caller's process, runs at once what
//! only looks ([`fn@kind`]) and asks the user in «Помощник» for anything
//! else; then it runs the command outside the cage, as the user, and the
//! client exits with its code. Killing the client stops the command.
//!
//! `journalctl --user` needs none of this: it reads the journal files,
//! which the cage sees. Nor does `loginctl`: logind is on the system bus,
//! which the cage reaches, and it judges the caller itself.

pub mod client;
pub mod kind;
pub mod pass;
pub mod wire;

use kind::Kind;
use std::path::{Path, PathBuf};

/// The client's name; called by a tool's name (a link) it is that tool.
pub const CLIENT: &str = "nova-host";

/// A tool the client stands in for, and its rule of the way out.
pub struct Tool {
    pub name: &'static str,
    /// The real program, run in the cage or outside it.
    pub real: &'static str,
    /// Whether a command line (without the program's name) leaves the cage.
    pub leaves: fn(&[String]) -> bool,
    /// What a command line that leaves does.
    pub kind: fn(&[String]) -> Kind,
}

/// The tools the client stands in for.
pub static TOOLS: [Tool; 3] = [
    Tool { name: "systemctl", real: "/usr/bin/systemctl", leaves: kind::systemctl::leaves, kind: kind::systemctl::of },
    Tool { name: "systemd-run", real: "/usr/bin/systemd-run", leaves: kind::systemd_run::leaves, kind: kind::systemd_run::of },
    Tool { name: "busctl", real: "/usr/bin/busctl", leaves: kind::busctl::leaves, kind: kind::busctl::of },
];

/// Where the host socket is, in a caged agent's environment.
pub const SOCKET_VAR: &str = "NOVA_HOST_SOCKET";

/// The host socket's folder, next to the service's own socket, and its name.
pub const DIR: &str = "host";
pub const SOCKET: &str = "host.sock";

/// The host socket of the service whose socket lies in `dir`.
pub fn socket_in(dir: &Path) -> PathBuf {
    dir.join(DIR).join(SOCKET)
}

/// The tool called `name`, if the client stands in for it.
pub fn tool(name: &str) -> Option<&'static Tool> {
    TOOLS.iter().find(|t| t.name == name)
}

/// The real program behind `tool`, if the client stands in for it.
pub fn real(tool: &str) -> Option<&'static str> {
    self::tool(tool).map(|t| t.real)
}

/// Whether `tool argv…` must leave the cage.
pub fn leaves(tool: &str, argv: &[String]) -> bool {
    self::tool(tool).is_some_and(|t| (t.leaves)(argv))
}

/// What `tool argv…` does outside the cage; `None` when it never leaves.
pub fn kind(tool: &str, argv: &[String]) -> Option<Kind> {
    self::tool(tool).filter(|t| (t.leaves)(argv)).map(|t| (t.kind)(argv))
}

/// The commands that go out, for messages: `systemctl --user, …`.
pub fn ways_out() -> String {
    TOOLS.iter().map(|t| format!("{} --user", t.name)).collect::<Vec<_>>().join(", ")
}

#[cfg(test)]
mod tests {
    use super::*;
    use kind::tests::args;

    #[test]
    fn only_the_users_scope_leaves_the_cage() {
        assert!(leaves("systemctl", &args("--user status x")));
        assert!(leaves("systemctl", &args("status x --user")), "an option after the verb counts too");
        assert!(!leaves("systemctl", &args("status ssh")), "system scope works in the cage");
        assert!(!leaves("systemctl", &args("status -- --user")), "a unit called so");
        assert!(leaves("systemd-run", &args("--user --wait true")));
        assert!(!leaves("systemd-run", &args("true --user")), "an argument of the command");
        assert!(leaves("busctl", &args("--user list")));
        assert!(!leaves("busctl", &args("list")));
        assert!(!leaves("journalctl", &args("--user -n 3")), "the journal files are seen in the cage");
        assert!(!leaves("loginctl", &args("list-sessions")), "logind is on the system bus");
        assert_eq!(real("systemctl"), Some("/usr/bin/systemctl"));
        assert_eq!(real("busctl"), Some("/usr/bin/busctl"));
        assert_eq!(real("sh"), None);
        assert_eq!(socket_in(Path::new("/run/user/1000/nova")), Path::new("/run/user/1000/nova/host/host.sock"));
    }

    #[test]
    fn each_tool_judges_by_its_own_table() {
        assert_eq!(kind("systemctl", &args("--user status x")), Some(Kind::Look));
        assert_eq!(kind("systemctl", &args("--user restart x")), Some(Kind::Change));
        assert_eq!(kind("busctl", &args("--user list")), Some(Kind::Look));
        assert_eq!(kind("busctl", &args("--user call a /b c D")), Some(Kind::Change));
        assert_eq!(kind("systemd-run", &args("--user --wait true")), Some(Kind::Change));
        assert_eq!(kind("systemctl", &args("status ssh")), None, "it never leaves");
        assert_eq!(kind("sh", &args("--user")), None);
        assert_eq!(ways_out(), "systemctl --user, systemd-run --user, busctl --user");
    }
}
