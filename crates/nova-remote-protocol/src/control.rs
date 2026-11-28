// SPDX-License-Identifier: FSL-1.1-ALv2
// Copyright (c) 2026 Sergey Nemesh <snemesh@gmail.com>
//! The control channel after the handshake ([`crate::hello`]): screens
//! that change, a ticket that is renewed, and goodbye.

use crate::hello::Screen;
use serde::{Deserialize, Serialize};

/// Client → server.
#[derive(Clone, Debug, PartialEq, Serialize, Deserialize)]
pub enum ClientControl {
    /// The client's screens changed (one plugged in, a scale changed): the
    /// whole list as it is now.
    Screens(Vec<Screen>),
    /// The client is leaving on purpose: the session stays, locked.
    Bye,
}

/// Server → client.
#[derive(Clone, Debug, PartialEq, Eq, Serialize, Deserialize)]
pub enum ServerControl {
    /// Use this ticket for the next connection instead of the last one.
    Ticket(String),
    /// The server ends the connection, and why.
    Bye(Leave),
}

#[derive(Clone, Debug, PartialEq, Eq, Serialize, Deserialize)]
pub enum Leave {
    /// Another client attached to this session and took it over.
    TakenOver { by: String },
    /// The session ended (the person logged out on the server).
    SessionEnded,
    /// The server is stopping (an update, a reboot): reconnect later.
    Stopping,
}

#[cfg(test)]
mod tests {
    use super::*;
    use crate::wire;

    #[test]
    fn control_crosses_the_wire() {
        let msg = ServerControl::Bye(Leave::TakenOver { by: "mac".into() });
        assert_eq!(wire::decode::<ServerControl>(&wire::encode(&msg).unwrap()).unwrap(), msg);
        let msg = ClientControl::Screens(vec![]);
        assert_eq!(wire::decode::<ClientControl>(&wire::encode(&msg).unwrap()).unwrap(), msg);
    }
}
