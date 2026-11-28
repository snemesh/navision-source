// SPDX-License-Identifier: FSL-1.1-ALv2
// Copyright (c) 2026 Sergey Nemesh <snemesh@gmail.com>
//! The client's half: hands a command, its stdin, stdout and stderr to
//! `nova-rootd` and waits for its exit code. A pipe the broker watches
//! stays open while the client lives: if the client is killed (the agent
//! gave up), the broker stops the command, or the question if the dialog
//! is still open.

use crate::{BUS_NAME, INTERFACE, PATH};
use std::{
    os::fd::{AsFd, OwnedFd},
    path::Path,
    time::Duration,
};
use zbus::{blocking::Connection, zvariant::Fd};

/// What a run asks for.
pub struct Request<'a> {
    pub argv: &'a [String],
    /// `NAME=value` set for the command, shown in the dialog.
    pub env: &'a [String],
    /// Inherited `NAME=value` the broker may keep ([`crate::kept`]).
    pub keep: &'a [String],
    pub cwd: &'a Path,
}

/// Why a command did not run.
#[derive(Debug, Clone, PartialEq, Eq)]
pub enum Refused {
    /// The user did not allow it (closed the dialog, or the password was wrong every time).
    NotAllowed,
    /// The broker is not installed.
    NoBroker,
    /// Anything else, in the broker's words.
    Other(String),
}

impl std::fmt::Display for Refused {
    fn fmt(&self, f: &mut std::fmt::Formatter<'_>) -> std::fmt::Result {
        match self {
            Refused::NotAllowed => f.write_str("отказано"),
            Refused::NoBroker => f.write_str("nova-rootd не установлен — выполните sudo scripts/install-root"),
            Refused::Other(why) => f.write_str(why),
        }
    }
}

/// The system bus, or the bus `NOVA_ROOT_BUS` names (checks and tests),
/// with no limit on how long a call may take: a command may run for hours.
pub fn connect() -> zbus::Result<Connection> {
    let builder = match std::env::var("NOVA_ROOT_BUS").ok().filter(|a| !a.is_empty()) {
        Some(address) => zbus::blocking::connection::Builder::address(address.as_str())?,
        None => zbus::blocking::connection::Builder::system()?,
    };
    builder.method_timeout(Duration::from_secs(u64::from(u32::MAX))).build()
}

/// Runs `req` as root with `stdio` as its stdin, stdout and stderr; its exit
/// code (128 + the signal that ended it).
pub fn run(conn: &Connection, req: &Request, stdio: [OwnedFd; 3]) -> Result<i32, Refused> {
    let cwd = req.cwd.to_str().ok_or_else(|| Refused::Other("папка с именем не в UTF-8".into()))?;
    let (lifeline, keep_alive) = std::io::pipe().map_err(|e| Refused::Other(e.to_string()))?;
    let fds = (Fd::from(stdio[0].as_fd()), Fd::from(stdio[1].as_fd()), Fd::from(stdio[2].as_fd()), Fd::from(lifeline.as_fd()));
    let reply = conn.call_method(Some(BUS_NAME), PATH, Some(INTERFACE), "Run", &(req.argv, req.env, req.keep, cwd, fds.0, fds.1, fds.2, fds.3));
    drop(keep_alive);
    match reply {
        Ok(msg) => msg.body().deserialize::<i32>().map_err(|e| Refused::Other(e.to_string())),
        Err(zbus::Error::MethodError(name, msg, _)) => Err(refusal(name.as_str(), msg.unwrap_or_default())),
        Err(zbus::Error::FDO(e)) if matches!(*e, zbus::fdo::Error::ServiceUnknown(_)) => Err(Refused::NoBroker),
        Err(e) => Err(Refused::Other(e.to_string())),
    }
}

/// A D-Bus error by its name.
fn refusal(name: &str, msg: String) -> Refused {
    match name.strip_prefix(crate::ERROR_PREFIX) {
        Some("NotAllowed") => Refused::NotAllowed,
        _ if name == "org.freedesktop.DBus.Error.ServiceUnknown" => Refused::NoBroker,
        _ => Refused::Other(msg),
    }
}

#[cfg(test)]
mod tests {
    use super::*;

    #[test]
    fn errors_by_name() {
        assert_eq!(refusal("org.novaos.Root1.Error.NotAllowed", "no".into()), Refused::NotAllowed);
        assert_eq!(refusal("org.freedesktop.DBus.Error.ServiceUnknown", String::new()), Refused::NoBroker);
        assert_eq!(refusal("org.novaos.Root1.Error.NotFound", "команда не найдена: x".into()), Refused::Other("команда не найдена: x".into()));
        assert_eq!(Refused::NotAllowed.to_string(), "отказано");
    }
}
