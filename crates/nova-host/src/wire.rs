// SPDX-License-Identifier: FSL-1.1-ALv2
// Copyright (c) 2026 Sergey Nemesh <snemesh@gmail.com>
//! The host socket's protocol: one [`Ask`] as a JSON line, sent with the
//! client's stdin, stdout and stderr ([`crate::pass`]); then [`Reply`]
//! lines, the last a [`Reply::Done`] or a [`Reply::Refused`]. The client
//! sends nothing more and keeps the connection open while it waits: its
//! end closing is the lifeline, and stops the command. New fields have
//! defaults; a reply of a kind this build does not know reads as
//! [`Reply::Unknown`].

use serde::{Deserialize, Serialize};

/// A command to run outside the cage.
#[derive(Debug, Clone, PartialEq, Eq, Serialize, Deserialize)]
pub struct Ask {
    /// Which tool (`systemctl`): never a path, the service picks the program.
    pub tool: String,
    /// Its arguments, without the program's name.
    pub argv: Vec<String>,
    /// The folder it was called in.
    #[serde(default)]
    pub cwd: String,
}

#[derive(Debug, Clone, PartialEq, Eq, Serialize, Deserialize)]
#[serde(tag = "kind", rename_all = "snake_case")]
pub enum Reply {
    /// The user is asked in «Помощник»; the command, as shown there.
    Asking { line: String },
    /// The command ran: its exit code (128 + the signal that ended it).
    Done { code: i32 },
    /// Not run, and why.
    Refused { message: String },
    /// A reply of a kind this build does not know.
    #[serde(other)]
    Unknown,
}

/// Lines longer than this are not read: an ask is a command line.
pub const LIMIT: usize = 256 * 1024;

#[cfg(test)]
mod tests {
    use super::*;

    #[test]
    fn lines_read_in_old_and_new_builds() {
        let ask: Ask = serde_json::from_str(r#"{"tool":"systemctl","argv":["--user","status"]}"#).unwrap();
        assert_eq!(ask.cwd, "", "a folder is not required");
        for reply in [Reply::Asking { line: "systemctl --user restart x".into() }, Reply::Done { code: 3 }, Reply::Refused { message: "no".into() }] {
            let line = serde_json::to_string(&reply).unwrap();
            assert_eq!(serde_json::from_str::<Reply>(&line).unwrap(), reply);
        }
        assert_eq!(serde_json::from_str::<Reply>(r#"{"kind":"progress","x":1}"#).unwrap(), Reply::Unknown);
    }
}
