// SPDX-License-Identifier: FSL-1.1-ALv2
// Copyright (c) 2026 Sergey Nemesh <snemesh@gmail.com>
//! What a command that leaves the cage does, as data: each tool reads its
//! command line by a table of the options it knows ([`Options`]) and says
//! whether the command must leave and whether it only looks ([`Kind`]).
//! What only looks runs at once; anything else asks the user first.
//!
//! The arguments are read the way the systemd tools read them (options
//! anywhere or up to the first word, clusters of short ones, values joined
//! or apart), but only options a table knows count: an option it does not
//! know makes the command ask, so a misread one can never pass for looking.
//! `-H` (over ssh, with the user's keys), `-M`, `--root` and the like are
//! unknown on purpose.

pub mod busctl;
pub mod systemctl;
pub(crate) mod systemd_run;

/// What a command does, for the service.
#[derive(Debug, Clone, Copy, PartialEq, Eq)]
pub enum Kind {
    /// It only looks: it runs without asking.
    Look,
    /// It changes something: the user is asked.
    Change,
    /// Never run; why.
    Refused(&'static str),
}

/// The options a tool knows, each with whether it takes a value.
pub struct Options {
    pub long: &'static [(&'static str, bool)],
    pub short: &'static [(char, bool)],
    /// Options end at the first word (getopt's `+`, as in `systemd-run`:
    /// the rest is the command); else they go anywhere before `--`.
    pub first_word_ends: bool,
}

/// A command line read by a tool's [`Options`].
pub struct Read {
    /// Its words apart from the options and their values.
    pub words: Vec<String>,
    /// The known long options given (`--user`), short ones not.
    pub seen: Vec<&'static str>,
    /// An option not in the table: what it does is not known here.
    pub unknown: bool,
}

impl Read {
    /// The first word, else the tool's verb when none is given.
    pub fn verb<'a>(&'a self, default: &'a str) -> &'a str {
        self.words.first().map_or(default, String::as_str)
    }
}

/// Read `argv` as a tool with `options` does.
pub fn read(argv: &[String], options: &Options) -> Read {
    let mut read = Read { words: Vec::new(), seen: Vec::new(), unknown: false };
    let mut args = argv.iter();
    while let Some(a) = args.next() {
        if a == "--" {
            read.words.extend(args.by_ref().cloned());
            break;
        }
        if let Some(long) = a.strip_prefix("--") {
            let (name, joined) = match long.split_once('=') {
                Some((name, _)) => (name, true),
                None => (long, false),
            };
            match options.long.iter().find(|(n, _)| n.strip_prefix("--") == Some(name)) {
                Some((n, value)) => {
                    read.seen.push(n);
                    match (value, joined) {
                        (true, false) => read.unknown |= args.next().is_none(),
                        (false, true) => read.unknown = true,
                        _ => {}
                    }
                }
                None => read.unknown = true,
            }
        } else if let Some(cluster) = a.strip_prefix('-').filter(|c| !c.is_empty()) {
            for (i, c) in cluster.char_indices() {
                match options.short.iter().find(|(s, _)| *s == c) {
                    // The rest of the cluster is the value, else the next word.
                    Some((_, true)) => {
                        if i + c.len_utf8() == cluster.len() {
                            read.unknown |= args.next().is_none();
                        }
                        break;
                    }
                    Some((_, false)) => {}
                    None => {
                        read.unknown = true;
                        break;
                    }
                }
            }
        } else {
            read.words.push(a.clone());
            if options.first_word_ends {
                read.words.extend(args.by_ref().cloned());
                break;
            }
        }
    }
    read
}

/// `--user` anywhere before `--`, as a tool that takes options anywhere
/// reads it (systemctl, busctl): the user's manager or bus, not the
/// system's, which the cage reaches by itself.
pub(crate) fn user_scope(argv: &[String]) -> bool {
    argv.iter().take_while(|a| *a != "--").any(|a| a == "--user")
}

#[cfg(test)]
pub(crate) mod tests {
    use super::*;

    pub fn args(line: &str) -> Vec<String> {
        line.split_whitespace().map(String::from).collect()
    }

    const OPTS: Options = Options { long: &[("--user", false), ("--unit", true)], short: &[('q', false), ('u', true)], first_word_ends: true };

    #[test]
    fn options_end_at_the_first_word_when_the_tool_says_so() {
        let r = read(&args("--user -u x --unit=y -qu z cmd --user -q"), &OPTS);
        assert_eq!((r.words.join(" "), r.seen, r.unknown), ("cmd --user -q".to_string(), vec!["--user", "--unit"], false), "short ones are not noted");
        let r = read(&args("-u --user cmd"), &OPTS);
        assert!(!r.seen.contains(&"--user"), "a value, not an option");
        assert!(read(&args("--unit"), &OPTS).unknown, "a value missing");
        assert!(read(&args("--user=yes cmd"), &OPTS).unknown, "a value where none goes");
        assert!(read(&args("-X cmd"), &OPTS).unknown);
        assert_eq!(read(&args("-- --user"), &OPTS).words, ["--user"]);
    }

    #[test]
    fn the_scope_of_the_user_is_an_option_before_the_end_of_options() {
        assert!(user_scope(&args("--user status x")));
        assert!(user_scope(&args("status x --user")));
        assert!(!user_scope(&args("status -- --user")));
        assert!(!user_scope(&args("status ssh")));
    }
}
