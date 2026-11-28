// SPDX-License-Identifier: FSL-1.1-ALv2
// Copyright (c) 2026 Sergey Nemesh <snemesh@gmail.com>
//! `systemctl --user`: which commands only look, as data. `edit` with an
//! editor is refused: the editor would run outside the cage on the agent's
//! input.

use super::{read, Kind, Options};

/// It leaves the cage with `--user` (anywhere before `--`, as systemctl
/// reads it); the system's scope runs in the cage.
pub fn leaves(argv: &[String]) -> bool {
    super::user_scope(argv)
}

/// Verbs that only look at the user's manager. Not here: `help` (starts
/// `man`), `show-environment` (the manager's environment may hold what the
/// cage keeps from agents).
pub const LOOK: [&str; 16] = [
    "status",
    "show",
    "cat",
    "list-units",
    "list-unit-files",
    "list-timers",
    "list-sockets",
    "list-jobs",
    "list-dependencies",
    "list-paths",
    "list-automounts",
    "is-active",
    "is-enabled",
    "is-failed",
    "is-system-running",
    "get-default",
];

/// Long options that change nothing about a looking verb, and whether
/// each takes a value.
const LONG: [(&str, bool); 23] = [
    ("--user", false),
    ("--all", false),
    ("--full", false),
    ("--no-pager", false),
    ("--no-legend", false),
    ("--plain", false),
    ("--quiet", false),
    ("--recursive", false),
    ("--reverse", false),
    ("--after", false),
    ("--before", false),
    ("--failed", false),
    ("--show-types", false),
    ("--value", false),
    ("--with-dependencies", false),
    ("--no-ask-password", false),
    ("--type", true),
    ("--property", true),
    ("--state", true),
    ("--lines", true),
    ("--output", true),
    ("--timestamp", true),
    ("--legend", true),
];

/// The same for short options.
const SHORT: [(char, bool); 9] = [('a', false), ('l', false), ('q', false), ('r', false), ('t', true), ('p', true), ('P', true), ('n', true), ('o', true)];

const OPTIONS: Options = Options { long: &LONG, short: &SHORT, first_word_ends: false };

/// What `systemctl argv…` (with `--user` among `argv`) does.
pub fn of(argv: &[String]) -> Kind {
    let read = read(argv, &OPTIONS);
    // systemctl's verb when none is given.
    let verb = read.verb("list-units");
    if LOOK.contains(&verb) && !read.unknown {
        Kind::Look
    } else if verb == "edit" && !argv.iter().any(|a| a == "--stdin") {
        Kind::Refused("systemctl edit opens an editor outside the cage: give the unit's text with `systemctl --user edit --stdin UNIT`")
    } else {
        Kind::Change
    }
}

#[cfg(test)]
mod tests {
    use super::*;

    fn kind(line: &str) -> Kind {
        of(&super::super::tests::args(line))
    }

    #[test]
    fn looking_runs_at_once() {
        for line in [
            "--user status nova-agentd",
            "--user status",
            "--user",
            "--user list-units --type=service --all",
            "--user -t timer list-units",
            "--user show -p ActiveState -p SubState nova-agentd",
            "--user -n5 status x",
            "--user -alt service list-units",
            "--user is-active --quiet x",
            "--user cat x.service",
            "status x --user --no-pager",
            "--user -- status x",
            "--user list-timers --legend=no",
        ] {
            assert_eq!(kind(line), Kind::Look, "{line}");
        }
    }

    #[test]
    fn changes_ask() {
        for line in [
            "--user restart nonexistent-xyz.service",
            "--user start x",
            "--user stop x",
            "--user enable --now x",
            "--user daemon-reload",
            "--user kill x",
            "--user mask x",
            "--user set-environment A=b",
            "--user link /home/u/x.service",
            "--user show-environment",
            "--user help x",
            "--user edit --stdin x",
            "--user frobnicate",
        ] {
            assert_eq!(kind(line), Kind::Change, "{line}");
        }
    }

    #[test]
    fn options_not_known_here_ask_even_for_a_look() {
        for line in [
            "--user -H host status x",
            "--user --host=h status",
            "--user -M u@ status",
            "--user -aH h status",
            "--user --root=/x cat x",
            "--user --us status",
            "--user --all=yes status",
            "--user status -t",
        ] {
            assert_eq!(kind(line), Kind::Change, "{line}");
        }
        // A value option's word is no verb: «-t status restart» restarts.
        assert_eq!(kind("--user -t status restart x"), Kind::Change);
        assert_eq!(kind("--user --type status restart x"), Kind::Change);
        assert_eq!(kind("--user -tstatus status"), Kind::Look, "a joined value");
    }

    #[test]
    fn an_editor_outside_the_cage_is_refused() {
        assert!(matches!(kind("--user edit x.service"), Kind::Refused(why) if why.contains("--stdin")));
        assert!(matches!(kind("--user edit --full x.service"), Kind::Refused(_)));
    }
}
