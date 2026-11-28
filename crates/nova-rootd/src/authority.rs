// SPDX-License-Identifier: FSL-1.1-ALv2
// Copyright (c) 2026 Sergey Nemesh <snemesh@gmail.com>
//! Whether the user allows a command: polkit is asked about
//! [`nova_root::ACTION`] for the caller, by its name on the bus (polkit
//! finds the process behind it from the bus, not from the caller's word),
//! with the command in the details. Agents live in a systemd service
//! outside any session; polkit takes such a process for its user's display
//! session, where NovaOS's polkit agent is. The subject must be a process
//! or a bus name: polkit 127's rules engine aborts polkitd on a session
//! subject. The action is `auth_admin` and never kept: every command asks.
//! A question may be taken back while the dialog is open
//! ([`Authority::cancel`]).

use serde::{Deserialize, Serialize};
use std::collections::HashMap;
use zbus::{
    blocking::Connection,
    zvariant::{Type, Value},
};

/// Decides whether the user allows a caller's command.
pub trait Authority: Send + Sync + 'static {
    /// `sender`: the caller's unique name on the bus. `Ok(false)` when the
    /// user said no; `Err` when nobody could be asked. `cancel_id` names the
    /// question for [`Authority::cancel`].
    fn allowed(&self, sender: &str, details: &HashMap<&'static str, String>, cancel_id: &str) -> Result<bool, String>;

    /// Take question `cancel_id` back: its dialog closes, `allowed` says no.
    fn cancel(&self, cancel_id: &str);
}

/// polkit's subject.
#[derive(Serialize, Type)]
struct Subject<'a> {
    kind: &'a str,
    details: HashMap<&'a str, Value<'a>>,
}

#[derive(Deserialize, Type)]
struct Answer {
    is_authorized: bool,
    _is_challenge: bool,
    _details: HashMap<String, String>,
}

/// `CheckAuthorizationFlags.AllowUserInteraction`.
const ALLOW_USER_INTERACTION: u32 = 1;
const POLKIT: (&str, &str, &str) = ("org.freedesktop.PolicyKit1", "/org/freedesktop/PolicyKit1/Authority", "org.freedesktop.PolicyKit1.Authority");

pub struct Polkit {
    /// The system bus, with no limit on a call: the user takes their time.
    conn: Connection,
}

impl Polkit {
    pub fn new(conn: Connection) -> Self {
        Self { conn }
    }
}

/// The caller as polkit's subject: its name on the bus.
fn subject(sender: &str) -> Subject<'_> {
    Subject { kind: "system-bus-name", details: HashMap::from([("name", Value::from(sender))]) }
}

impl Authority for Polkit {
    fn allowed(&self, sender: &str, details: &HashMap<&'static str, String>, cancel_id: &str) -> Result<bool, String> {
        let details: HashMap<&str, &str> = details.iter().map(|(k, v)| (*k, v.as_str())).collect();
        let reply = self
            .conn
            .call_method(Some(POLKIT.0), POLKIT.1, Some(POLKIT.2), "CheckAuthorization", &(subject(sender), nova_root::ACTION, details, ALLOW_USER_INTERACTION, cancel_id))
            .map_err(|e| format!("polkit не ответил: {e}"))?;
        let answer: Answer = reply.body().deserialize().map_err(|e| e.to_string())?;
        Ok(answer.is_authorized)
    }

    fn cancel(&self, cancel_id: &str) {
        if let Err(err) = self.conn.call_method(Some(POLKIT.0), POLKIT.1, Some(POLKIT.2), "CancelCheckAuthorization", &(cancel_id,)) {
            tracing::debug!(%err, cancel_id, "the question was over already");
        }
    }
}

/// Says yes or no to everything: `--fake-allow` and `--fake-deny`, for
/// trying the broker and its clients on a bus of their own.
pub struct Fixed(pub bool);

impl Authority for Fixed {
    fn allowed(&self, _sender: &str, _details: &HashMap<&'static str, String>, _cancel_id: &str) -> Result<bool, String> {
        Ok(self.0)
    }

    fn cancel(&self, _cancel_id: &str) {}
}

#[cfg(test)]
mod tests {
    use super::*;

    #[test]
    fn the_subject_is_the_callers_bus_name() {
        // A `unix-session` subject aborts polkitd 127 (its rules engine
        // knows only processes and bus names): never send one.
        let s = subject(":1.42");
        assert_eq!(s.kind, "system-bus-name");
        assert_eq!(s.details["name"], Value::from(":1.42"));
    }

    #[test]
    fn polkit_types_on_the_wire() {
        assert_eq!(Subject::SIGNATURE.to_string(), "(sa{sv})");
        assert_eq!(Answer::SIGNATURE.to_string(), "(bba{ss})");
    }
}
