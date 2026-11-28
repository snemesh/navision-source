// SPDX-License-Identifier: FSL-1.1-ALv2
// Copyright (c) 2026 Sergey Nemesh <snemesh@gmail.com>
//! The protocol between the compositor and `nova-sysd`: one JSON object per
//! line on the service's stdin (requests) and stdout (messages). The service
//! reads the system as soon as it starts and tells every change; the
//! compositor only asks for changes. New fields come with `#[serde(default)]`,
//! unknown ones are ignored, so either side may be newer.

use crate::state::{Change, SystemState};
use serde::{Deserialize, Serialize};

/// Bumped when a change would break an older peer.
pub const PROTOCOL: u32 = 2;

/// Compositor → service.
#[derive(Debug, Clone, PartialEq, Serialize, Deserialize)]
#[serde(tag = "kind", rename_all = "snake_case")]
pub enum Request {
    /// Make a change; [`Message::Applied`] with the same `id` follows the
    /// state that shows it.
    Set { id: u64, change: Change },
}

/// Service → compositor.
#[derive(Debug, Clone, PartialEq, Serialize, Deserialize)]
#[serde(tag = "kind", rename_all = "snake_case")]
pub enum Message {
    /// The first line: the service is up and speaks `protocol`.
    Hello { protocol: u32 },
    /// The whole state, whenever a part of it changed.
    State { state: Box<SystemState> },
    /// Change `id` is made, or `error` says why not. A change replaced by a
    /// later one of the same slot before it was made counts as made.
    Applied {
        id: u64,
        #[serde(default, skip_serializing_if = "Option::is_none")]
        error: Option<String>,
    },
}

#[cfg(test)]
mod tests {
    use super::*;
    use crate::state::{Part, Sound};

    #[test]
    fn lines_have_a_stable_shape() {
        let set = Request::Set { id: 7, change: Change::Volume(40) };
        assert_eq!(serde_json::to_string(&set).unwrap(), r#"{"kind":"set","id":7,"change":{"volume":40}}"#);
        let applied = Message::Applied { id: 7, error: None };
        assert_eq!(serde_json::to_string(&applied).unwrap(), r#"{"kind":"applied","id":7}"#);
        let hello = Message::Hello { protocol: PROTOCOL };
        assert_eq!(serde_json::to_string(&hello).unwrap(), r#"{"kind":"hello","protocol":2}"#);
    }

    #[test]
    fn everything_round_trips() {
        let state = SystemState { sound: Part::Ready(Sound { volume: 62, muted: false, output: "HyperX".into(), ..Default::default() }), ..Default::default() };
        for message in [
            Message::Hello { protocol: PROTOCOL },
            Message::State { state: Box::new(state) },
            Message::Applied { id: 3, error: Some("DDC: no answer".into()) },
        ] {
            let line = nova_child::encode(&message);
            assert_eq!(line.last(), Some(&b'\n'));
            assert_eq!(serde_json::from_slice::<Message>(&line[..line.len() - 1]).unwrap(), message);
        }
    }

    #[test]
    fn unknown_lines_are_errors_not_panics() {
        assert!(serde_json::from_str::<Message>(r#"{"kind":"reboot"}"#).is_err());
        assert!(serde_json::from_str::<Request>("not json").is_err());
    }
}
