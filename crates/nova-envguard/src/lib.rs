// SPDX-License-Identifier: FSL-1.1-ALv2
// Copyright (c) 2026 Sergey Nemesh <snemesh@gmail.com>
//! The dynamic loader's injection variables out of NovaOS's trusted
//! processes: the compositor, the root broker and the polkit agent
//! (`docs/ROOT.md`, stage 3). `LD_PRELOAD` and `LD_AUDIT` load anyone's
//! library into a program before its `main`; [`guard`], called first thing
//! in `main`, finds them, says so and runs the same program again without
//! them, so the process that stays and everything it starts is free of them.
//!
//! What it cannot undo: a library preloaded into the first process already
//! ran there, before `main`. This is a tripwire and a clean slate for the
//! long-lived process, not a wall; the wall is that the session's
//! environment comes from files caged agents cannot change (the shells'
//! startup files and `environment.d` are frozen in the cage).

use std::ffi::{OsStr, OsString};

/// The variables that make the loader take a library of someone else's.
pub const LOADER_VARS: &[&str] = &["LD_PRELOAD", "LD_AUDIT"];

/// Whether `name` is one of [`LOADER_VARS`] (an empty value counts too).
pub(crate) fn is_loader_var(name: &OsStr) -> bool {
    LOADER_VARS.iter().any(|v| OsStr::new(v) == name)
}

/// What an environment needs: `None` when it is clean, else the loader
/// variables it has (in its order) and the environment without them.
pub fn scrub(env: impl IntoIterator<Item = (OsString, OsString)>) -> Option<Scrubbed> {
    let (found, kept): (Vec<_>, Vec<_>) = env.into_iter().partition(|(name, _)| is_loader_var(name));
    (!found.is_empty()).then(|| Scrubbed { found: found.into_iter().map(|(name, _)| name).collect(), env: kept })
}

/// An environment with loader variables, taken apart.
#[derive(Debug, Clone, PartialEq, Eq)]
pub struct Scrubbed {
    /// The names that were there.
    pub found: Vec<OsString>,
    /// Everything else, in its order.
    pub env: Vec<(OsString, OsString)>,
}

impl Scrubbed {
    /// The names, for a line in the log: `LD_PRELOAD, LD_AUDIT`.
    pub fn names(&self) -> String {
        self.found.iter().map(|n| n.to_string_lossy().into_owned()).collect::<Vec<_>>().join(", ")
    }
}

/// First thing in `main`: with a loader variable in the environment, say
/// so on stderr (the program's log) and run `/proc/self/exe` again with
/// the same arguments and the environment without them. Returns only when
/// the environment is clean; a program that cannot start again ends with
/// code 1 rather than run with them.
pub fn guard(program: &str) {
    let Some(plan) = scrub(std::env::vars_os()) else { return };
    let names = plan.names();
    eprintln!("{program}: {names} in the environment; starting again without it");
    let err = reexec(plan.env);
    eprintln!("{program}: cannot start again without {names} ({err}); not running with it");
    std::process::exit(1);
}

/// Replace this process with `/proc/self/exe` (the very file running,
/// whatever its path now holds), same `argv`, environment `env`.
fn reexec(env: Vec<(OsString, OsString)>) -> std::io::Error {
    use std::os::unix::process::CommandExt;
    let mut args = std::env::args_os();
    let mut cmd = std::process::Command::new("/proc/self/exe");
    if let Some(arg0) = args.next() {
        cmd.arg0(arg0);
    }
    cmd.args(args).env_clear().envs(env).exec()
}

#[cfg(test)]
mod tests {
    use super::*;
    use std::os::unix::ffi::OsStringExt;

    fn env(pairs: &[(&str, &str)]) -> Vec<(OsString, OsString)> {
        pairs.iter().map(|(k, v)| (OsString::from(k), OsString::from(v))).collect()
    }

    #[test]
    fn a_clean_environment_needs_nothing() {
        assert_eq!(scrub(env(&[("PATH", "/usr/bin"), ("LD_LIBRARY_PATH", "/opt/lib"), ("LD_PRELOADED", "1")])), None);
        assert_eq!(scrub(Vec::new()), None);
    }

    #[test]
    fn the_loader_variables_go_and_the_rest_stays_in_order() {
        let got = scrub(env(&[("HOME", "/home/u"), ("LD_PRELOAD", "/tmp/x.so"), ("PATH", "/usr/bin"), ("LD_AUDIT", "a.so"), ("LANG", "ru_RU.UTF-8")])).unwrap();
        assert_eq!(got.found, [OsString::from("LD_PRELOAD"), OsString::from("LD_AUDIT")]);
        assert_eq!(got.env, env(&[("HOME", "/home/u"), ("PATH", "/usr/bin"), ("LANG", "ru_RU.UTF-8")]));
        assert_eq!(got.names(), "LD_PRELOAD, LD_AUDIT");
    }

    #[test]
    fn an_empty_value_counts_and_bytes_survive() {
        let odd = OsString::from_vec(vec![0xff, b'x']);
        let got = scrub(vec![(OsString::from("LD_AUDIT"), OsString::new()), (OsString::from("NAME"), odd.clone())]).unwrap();
        assert_eq!(got.found, [OsString::from("LD_AUDIT")]);
        assert_eq!(got.env, [(OsString::from("NAME"), odd)], "a value that is not UTF-8 goes on as it is");
    }

    #[test]
    fn names_are_exact() {
        for name in ["LD_PRELOAD", "LD_AUDIT"] {
            assert!(is_loader_var(OsStr::new(name)));
        }
        for name in ["ld_preload", "LD_PRELOAD ", "LD_LIBRARY_PATH", "XLD_AUDIT"] {
            assert!(!is_loader_var(OsStr::new(name)), "{name}");
        }
    }
}
