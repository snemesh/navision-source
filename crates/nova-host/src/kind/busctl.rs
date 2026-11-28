// SPDX-License-Identifier: FSL-1.1-ALv2
// Copyright (c) 2026 Sergey Nemesh <snemesh@gmail.com>
//! `busctl --user`: the user's session bus, which the cage keeps out (the
//! keyring speaks on it). Looking at names, objects and properties runs at
//! once; calling methods, setting properties and emitting signals ask, and
//! so do `monitor` and `capture`, which would hear all of the bus's
//! traffic, the keyring's secrets with it.

use super::{read, Kind, Options};

/// It leaves the cage with `--user` (anywhere before `--`, as busctl
/// reads it); the system bus is reached in the cage.
pub fn leaves(argv: &[String]) -> bool {
    super::user_scope(argv)
}

/// Verbs that only look. `wait` hears one signal of one object.
pub const LOOK: [&str; 7] = ["list", "status", "tree", "introspect", "get-property", "wait", "help"];

/// Long options that change nothing about a looking verb, and whether
/// each takes a value. Not here: `--address` (another bus), `--system`,
/// `--host`, `--machine`, `--match` and `--size` (for monitoring), and
/// `--allow-interactive-authorization`.
const LONG: [(&str, bool); 17] = [
    ("--user", false),
    ("--no-pager", false),
    ("--no-legend", false),
    ("--full", false),
    ("--show-machine", false),
    ("--unique", false),
    ("--acquired", false),
    ("--activatable", false),
    ("--list", false),
    ("--quiet", false),
    ("--verbose", false),
    ("--xml-interface", false),
    ("--json", true),
    ("--timeout", true),
    ("--augment-creds", true),
    ("--auto-start", true),
    ("--limit-messages", true),
];

/// The same for short options.
const SHORT: [(char, bool); 4] = [('l', false), ('q', false), ('j', false), ('N', true)];

const OPTIONS: Options = Options { long: &LONG, short: &SHORT, first_word_ends: false };

/// What `busctl argv…` (with `--user` among `argv`) does.
pub fn of(argv: &[String]) -> Kind {
    let read = read(argv, &OPTIONS);
    // busctl's verb when none is given.
    if LOOK.contains(&read.verb("list")) && !read.unknown {
        Kind::Look
    } else {
        Kind::Change
    }
}

#[cfg(test)]
mod tests {
    use super::*;
    use crate::kind::tests::args;

    fn kind(line: &str) -> Kind {
        of(&args(line))
    }

    #[test]
    fn looking_at_the_bus_runs_at_once() {
        for line in [
            "--user",
            "--user list",
            "--user list --no-pager --activatable",
            "--user status org.freedesktop.Notifications",
            "--user tree org.freedesktop.portal.Desktop --list",
            "--user introspect org.freedesktop.portal.Desktop /org/freedesktop/portal/desktop",
            "--user get-property org.freedesktop.systemd1 /org/freedesktop/systemd1 org.freedesktop.systemd1.Manager Version",
            "--user -j get-property a /b c D",
            "--user --json=short list",
            "--user -N1 wait /org/x org.X Changed",
        ] {
            assert_eq!(kind(line), Kind::Look, "{line}");
        }
    }

    #[test]
    fn calls_and_listening_to_the_whole_bus_ask() {
        for line in [
            "--user call org.freedesktop.Notifications /org/freedesktop/Notifications org.freedesktop.Notifications GetServerInformation",
            "--user set-property a /b c D s x",
            "--user emit /a b.C D",
            "--user monitor",
            "--user capture",
            "--user --address=unix:path=/x list",
            "--user -H host list",
            "--user --user --system list",
            "--user frobnicate",
        ] {
            assert_eq!(kind(line), Kind::Change, "{line}");
        }
    }

    #[test]
    fn only_the_users_bus_leaves() {
        assert!(leaves(&args("--user list")));
        assert!(leaves(&args("list --user")));
        assert!(!leaves(&args("list")), "the system bus is seen in the cage");
        assert!(!leaves(&args("call a /b c D -- --user")));
    }
}
