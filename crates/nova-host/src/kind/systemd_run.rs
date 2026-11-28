// SPDX-License-Identifier: FSL-1.1-ALv2
// Copyright (c) 2026 Sergey Nemesh <snemesh@gmail.com>
//! `systemd-run --user`: a command run by the user's manager, outside the
//! cage. It runs anything, so it always asks (where the session asks at
//! all). systemd-run's options end at the command (getopt's `+`), so only a
//! `--user` before it counts: `systemd-run cmd --user` is the system's.

use super::{read, Kind, Options};

/// Every option systemd-run knows, and whether it takes a value: options
/// end at the first word that is not one or a value of one.
const LONG: [(&str, bool); 51] = [
    ("--help", false),
    ("--version", false),
    ("--user", false),
    ("--system", false),
    ("--scope", false),
    ("--no-ask-password", false),
    ("--slice-inherit", false),
    ("--no-block", false),
    ("--remain-after-exit", false),
    ("--wait", false),
    ("--send-sighup", false),
    ("--same-dir", false),
    ("--same-root-dir", false),
    ("--pty", false),
    ("--pty-late", false),
    ("--pipe", false),
    ("--quiet", false),
    ("--verbose", false),
    ("--collect", false),
    ("--shell", false),
    ("--ignore-failure", false),
    ("--no-pager", false),
    ("--on-timezone-change", false),
    ("--on-clock-change", false),
    ("--host", true),
    ("--machine", true),
    ("--capsule", true),
    ("--unit", true),
    ("--property", true),
    ("--description", true),
    ("--slice", true),
    ("--expand-environment", true),
    ("--service-type", true),
    ("--uid", true),
    ("--gid", true),
    ("--nice", true),
    ("--working-directory", true),
    ("--root-directory", true),
    ("--setenv", true),
    ("--json", true),
    ("--job-mode", true),
    ("--background", true),
    ("--path-property", true),
    ("--socket-property", true),
    ("--timer-property", true),
    ("--on-active", true),
    ("--on-boot", true),
    ("--on-startup", true),
    ("--on-unit-active", true),
    ("--on-unit-inactive", true),
    ("--on-calendar", true),
];

/// The same for short options.
const SHORT: [(char, bool); 17] = [
    ('h', false),
    ('r', false),
    ('d', false),
    ('R', false),
    ('t', false),
    ('T', false),
    ('P', false),
    ('q', false),
    ('v', false),
    ('G', false),
    ('S', false),
    ('H', true),
    ('M', true),
    ('C', true),
    ('u', true),
    ('p', true),
    ('E', true),
];

const OPTIONS: Options = Options { long: &LONG, short: &SHORT, first_word_ends: true };

/// It leaves the cage with `--user` among its options.
pub fn leaves(argv: &[String]) -> bool {
    read(argv, &OPTIONS).seen.contains(&"--user")
}

/// What `systemd-run --user argv…` does: it starts a command outside the
/// cage, which is a change whatever the command.
pub fn of(_argv: &[String]) -> Kind {
    Kind::Change
}

#[cfg(test)]
mod tests {
    use super::*;
    use crate::kind::tests::args;

    #[test]
    fn only_a_user_before_the_command_leaves() {
        for line in ["--user --wait true", "-q --user -p MemoryMax=1G -E A=b true", "--unit=x --user sh -c 'true'", "-u x --user true", "--user", "-dt --user bash"] {
            assert!(leaves(&args(line)), "{line}");
        }
        for line in ["true --user", "--wait true", "-u --user true", "-- --user", "-p --user true"] {
            assert!(!leaves(&args(line)), "{line}");
        }
    }

    #[test]
    fn it_always_asks() {
        assert_eq!(of(&args("--user --wait true")), Kind::Change);
        assert_eq!(of(&args("--user --help")), Kind::Change);
    }
}
