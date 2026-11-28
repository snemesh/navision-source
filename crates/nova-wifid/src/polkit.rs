// SPDX-License-Identifier: FSL-1.1-ALv2
// Copyright (c) 2026 Sergey Nemesh <snemesh@gmail.com>
//! Who may do what: before every call the service asks polkit about the
//! caller, by its name on the bus, and lets polkit ask the user for a
//! password when the policy says so (`session/org.novaos.wifi.policy`:
//! searching is free, joining and forgetting are free for the user at the
//! seat and cost an administrator's password for anyone else).

use serde::{Deserialize, Serialize};
use std::collections::HashMap;
use zbus::{
    blocking::Connection,
    zvariant::{Type, Value},
};

/// Decides whether a caller may do an action.
pub trait Authority: Send + 'static {
    /// `Ok(false)` when polkit says no; `Err` when it cannot be asked.
    fn allowed(&self, sender: &str, action: &str) -> Result<bool, String>;
}

/// polkit's subject: `("system-bus-name", {"name": <sender>})`.
#[derive(Serialize, Type)]
struct Subject<'a> {
    kind: &'a str,
    details: HashMap<&'a str, Value<'a>>,
}

/// What `CheckAuthorization` answers.
#[derive(Deserialize, Type)]
struct Result_ {
    is_authorized: bool,
    _is_challenge: bool,
    _details: HashMap<String, String>,
}

/// `CheckAuthorizationFlags.AllowUserInteraction`.
const ALLOW_USER_INTERACTION: u32 = 1;

pub struct Polkit {
    conn: Connection,
}

impl Polkit {
    pub fn new(conn: Connection) -> Self {
        Self { conn }
    }
}

impl Authority for Polkit {
    fn allowed(&self, sender: &str, action: &str) -> Result<bool, String> {
        let subject = Subject { kind: "system-bus-name", details: HashMap::from([("name", Value::from(sender))]) };
        let details: HashMap<&str, &str> = HashMap::new();
        let reply = self
            .conn
            .call_method(
                Some("org.freedesktop.PolicyKit1"),
                "/org/freedesktop/PolicyKit1/Authority",
                Some("org.freedesktop.PolicyKit1.Authority"),
                "CheckAuthorization",
                &(subject, action, details, ALLOW_USER_INTERACTION, ""),
            )
            .map_err(|e| e.to_string())?;
        let result: Result_ = reply.body().deserialize().map_err(|e| e.to_string())?;
        Ok(result.is_authorized)
    }
}

/// Everyone may: only for `--fake`, where nothing real is touched.
pub struct AllowAll;

impl Authority for AllowAll {
    fn allowed(&self, _sender: &str, _action: &str) -> Result<bool, String> {
        Ok(true)
    }
}

#[cfg(test)]
mod tests {
    use super::*;

    #[test]
    fn the_call_has_polkits_signature() {
        assert_eq!(Subject::SIGNATURE.to_string(), "(sa{sv})");
        assert_eq!(Result_::SIGNATURE.to_string(), "(bba{ss})");
    }

    /// Asks the real polkitd about this very process, for an action anyone
    /// may do (so no password window comes up): `cargo test -- --ignored`.
    #[test]
    #[ignore = "needs the system bus and polkitd"]
    fn polkitd_understands_the_question() {
        let conn = Connection::system().unwrap();
        let me = conn.unique_name().unwrap().to_string();
        let answer = Polkit::new(conn).allowed(&me, "org.freedesktop.login1.inhibit-block-idle");
        assert_eq!(answer, Ok(true));
    }
}
