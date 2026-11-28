// SPDX-License-Identifier: FSL-1.1-ALv2
// Copyright (c) 2026 Sergey Nemesh <snemesh@gmail.com>
//! What became of bringing phone access up ([`crate::wire::Request::PhoneAccess`]): Настройки → Телефон asks the
//! service when the person switches access on or presses «Подключить телефон», so the first pairing needs no restart
//! of the service (2026-11-23: a new computer answered «typed semantics» — the root authority had no declaration of
//! the owner's keys, which the service asked for only at its own start). The answer is typed, the window words it;
//! [`ask`] is the one way to ask, for the window and for `nova-agentd phone-pair` alike.

use crate::{client::Client, wire::{Message, Request}};
use serde::{Deserialize, Serialize};
use std::path::Path;

/// Phone access as the service left it.
#[derive(Debug, Clone, PartialEq, Eq, Serialize, Deserialize)]
#[serde(tag = "state", rename_all = "snake_case")]
pub enum Access {
    /// The owner serves these addresses, under a declaration of its keys the root authority has in force.
    Listening { addresses: Vec<String> },
    /// The user's file names no address: access is switched off.
    Off,
    /// The person did not allow the declaration of the owner's keys in the protected window (closed it, said no, or
    /// no window could be shown).
    Declined,
    /// It did not start, and why (the service's own words, for the log and a line under the button).
    Failed { why: String },
    /// A state of a newer service.
    #[serde(other)]
    Unknown,
}

/// What asking the service came to.
#[derive(Debug, Clone, PartialEq, Eq)]
pub enum Asked {
    /// The service answered: phone access as it left it.
    Said(Access),
    /// A service older than the request (a release is installed, the service waits for its agents before it
    /// restarts): it brings access up only at its own start, so what it did then still stands.
    Older,
    /// No service at the socket, and why.
    NotRunning(String),
    /// The service refused (another door than the user's) or answered something else: its words.
    Refused(String),
}

/// Asks the service at `socket` to bring phone access up now. Blocks while the person answers the question about
/// this computer's keys: for a thread that may wait.
pub fn ask(socket: &Path) -> Asked {
    let mut client = match Client::connect(socket, None) {
        Ok((client, _)) => client,
        Err(e) => return Asked::NotRunning(e.to_string()),
    };
    match client.request(&Request::PhoneAccess) {
        Ok(Message::PhoneAccess { access }) => Asked::Said(access),
        Ok(other) => Asked::Refused(format!("unexpected reply: {other:?}")),
        Err(e) => {
            let e = e.to_string();
            if crate::drain::older(&e, "phone_access") { Asked::Older } else { Asked::Refused(e) }
        }
    }
}

#[cfg(test)]
mod tests {
    use super::*;
    use crate::drain::tests::{service, socket};

    #[test]
    fn the_services_answer_an_older_service_and_no_service_are_told_apart() {
        let (path, listener) = socket("phone-said");
        let said = service(listener, &[r#"{"kind":"phone_access","access":{"state":"declined"}}"#]);
        assert_eq!(ask(&path), Asked::Said(Access::Declined));
        assert_eq!(said.join().unwrap().trim(), r#"{"op":"phone_access"}"#);
        // As the service of 2026-11-23 answered while a release with the request was installed beside it.
        let (path, listener) = socket("phone-older");
        let older = service(listener, &[r#"{"kind":"error","message":"bad request: unknown variant `phone_access`, expected one of `list`, `create`"}"#]);
        assert_eq!(ask(&path), Asked::Older);
        older.join().unwrap();
        let (path, listener) = socket("phone-door");
        let door = service(listener, &[r#"{"kind":"error","message":"refused: phone access is the user's own"}"#]);
        assert_eq!(ask(&path), Asked::Refused("refused: phone access is the user's own".into()));
        door.join().unwrap();
        let (path, listener) = socket("phone-other");
        let other = service(listener, &[r#"{"kind":"ok"}"#]);
        assert!(matches!(ask(&path), Asked::Refused(why) if why.contains("unexpected reply")));
        other.join().unwrap();
        let (path, listener) = socket("phone-none");
        drop(listener);
        std::fs::remove_file(&path).unwrap();
        assert!(matches!(ask(&path), Asked::NotRunning(_)));
    }

    #[test]
    fn the_states_keep_their_names_and_a_newer_one_reads_as_unknown() {
        let listening = Access::Listening { addresses: vec!["192.0.2.36:47811".into()] };
        assert_eq!(serde_json::to_string(&listening).unwrap(), r#"{"state":"listening","addresses":["192.0.2.36:47811"]}"#);
        for state in [listening, Access::Off, Access::Declined, Access::Failed { why: "keys".into() }] {
            assert_eq!(serde_json::from_str::<Access>(&serde_json::to_string(&state).unwrap()).unwrap(), state);
        }
        assert_eq!(serde_json::from_str::<Access>(r#"{"state":"paused","until":3}"#).unwrap(), Access::Unknown);
    }
}
