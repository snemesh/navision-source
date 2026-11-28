// SPDX-License-Identifier: FSL-1.1-ALv2
// Copyright (c) 2026 Sergey Nemesh <snemesh@gmail.com>
//! What the agent registers for: the login session it runs in (the
//! normal case, as every desktop's agent does), or one process (tests, the
//! way `pkttyagent --process` does). The session comes from
//! `XDG_SESSION_ID`, else from logind by the agent's own pid.

use std::collections::HashMap;
use zbus::{blocking::Connection, zvariant::Value};

/// A polkit subject as the agent registers for it.
#[derive(Debug, Clone, PartialEq, Eq)]
pub enum Subject {
    Session(String),
    Process { pid: u32, start_time: u64, uid: u32 },
}

/// A subject on the wire: `(sa{sv})`.
pub type Wire = (String, HashMap<String, Value<'static>>);

impl Subject {
    pub fn wire(&self) -> Wire {
        match self {
            Subject::Session(id) => ("unix-session".into(), HashMap::from([("session-id".into(), Value::from(id.clone()))])),
            Subject::Process { pid, start_time, uid } => (
                "unix-process".into(),
                HashMap::from([("pid".into(), Value::U32(*pid)), ("start-time".into(), Value::U64(*start_time)), ("uid".into(), Value::I32(*uid as i32))]),
            ),
        }
    }

    /// Process `pid` as polkit names it (its start time tells it apart from
    /// a later process with the same pid).
    pub fn process(pid: u32) -> Result<Self, String> {
        let stat = std::fs::read_to_string(format!("/proc/{pid}/stat")).map_err(|e| format!("process {pid}: {e}"))?;
        let start_time = start_time(&stat).ok_or_else(|| format!("process {pid}: unreadable /proc stat"))?;
        let uid = std::fs::metadata(format!("/proc/{pid}")).map(|m| std::os::unix::fs::MetadataExt::uid(&m)).map_err(|e| format!("process {pid}: {e}"))?;
        Ok(Subject::Process { pid, start_time, uid })
    }
}

/// Field 22 of `/proc/PID/stat` (start time in clock ticks); the command
/// name in parentheses may hold spaces and parentheses itself.
fn start_time(stat: &str) -> Option<u64> {
    let after = &stat[stat.rfind(')')? + 1..];
    after.split_whitespace().nth(19)?.parse().ok()
}

/// The login session this process belongs to.
pub fn own_session(system: &Connection) -> Result<String, String> {
    if let Some(id) = std::env::var("XDG_SESSION_ID").ok().filter(|s| !s.trim().is_empty()) {
        return Ok(id);
    }
    let reply = system
        .call_method(Some("org.freedesktop.login1"), "/org/freedesktop/login1", Some("org.freedesktop.login1.Manager"), "GetSessionByPID", &(std::process::id(),))
        .map_err(|e| format!("logind does not know this process's session: {e}"))?;
    let path: zbus::zvariant::OwnedObjectPath = reply.body().deserialize().map_err(|e| e.to_string())?;
    let reply = system
        .call_method(Some("org.freedesktop.login1"), path.as_str(), Some("org.freedesktop.DBus.Properties"), "Get", &("org.freedesktop.login1.Session", "Id"))
        .map_err(|e| e.to_string())?;
    let id: zbus::zvariant::OwnedValue = reply.body().deserialize().map_err(|e| e.to_string())?;
    String::try_from(id).map_err(|e| e.to_string())
}

/// The locale polkitd translates its messages into: the first of
/// `LC_ALL`, `LC_MESSAGES` and `LANG` that is set.
pub fn locale(var: impl Fn(&str) -> Option<String>) -> String {
    ["LC_ALL", "LC_MESSAGES", "LANG"].iter().find_map(|k| var(k).filter(|v| !v.is_empty())).unwrap_or_else(|| "C".into())
}

#[cfg(test)]
mod tests {
    use super::*;

    #[test]
    fn start_time_survives_odd_command_names() {
        let stat = "4242 (a (b) c) S 1 4242 4242 0 -1 4194560 100 0 0 0 1 2 0 0 20 0 1 0 987654 1000 10";
        assert_eq!(start_time(stat), Some(987654));
        assert_eq!(start_time("garbage"), None);
    }

    #[test]
    fn this_process_is_a_subject() {
        let Subject::Process { pid, start_time, uid } = Subject::process(std::process::id()).unwrap() else { panic!() };
        assert_eq!(pid, std::process::id());
        assert!(start_time > 0);
        assert_eq!(uid, crate::request::my_uid());
    }

    #[test]
    fn sessions_and_processes_on_the_wire() {
        let (kind, d) = Subject::Session("2".into()).wire();
        assert_eq!((kind.as_str(), d.get("session-id")), ("unix-session", Some(&Value::from("2"))));
        let (kind, d) = Subject::Process { pid: 7, start_time: 9, uid: 1000 }.wire();
        assert_eq!((kind.as_str(), d.get("pid"), d.get("start-time")), ("unix-process", Some(&Value::U32(7)), Some(&Value::U64(9))));
    }

    #[test]
    fn locale_takes_the_first_set_variable() {
        let env = |pairs: &'static [(&'static str, &'static str)]| move |k: &str| pairs.iter().find(|(n, _)| *n == k).map(|(_, v)| v.to_string());
        assert_eq!(locale(env(&[("LANG", "ru_RU.UTF-8")])), "ru_RU.UTF-8");
        assert_eq!(locale(env(&[("LC_ALL", ""), ("LC_MESSAGES", "en_US.UTF-8"), ("LANG", "ru_RU.UTF-8")])), "en_US.UTF-8");
        assert_eq!(locale(env(&[])), "C");
    }
}
