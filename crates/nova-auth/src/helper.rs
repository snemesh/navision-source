// SPDX-License-Identifier: FSL-1.1-ALv2
// Copyright (c) 2026 Sergey Nemesh <snemesh@gmail.com>
//! The lock screen's check: the `nova-auth` program, one process per
//! attempt. The password goes in on its standard input, never on its
//! command line or in its environment (both are readable in `/proc` by the
//! user's every program); the outcome comes back as lines
//! ([`crate::Outcome::from_lines`]).

use crate::{Authenticate, Outcome, Secret};
use std::{
    io::{Read, Write},
    path::PathBuf,
    process::{Command, Stdio},
};

/// PAM service of the lock screen: `/etc/pam.d/nova-lock`
/// (`scripts/install-lock`).
pub const LOCK_SERVICE: &str = "nova-lock";

/// Runs `program` (the `nova-auth` binary) for each check, as the user the
/// caller runs as: PAM's `pam_unix` checks one's own password through the
/// setgid `unix_chkpwd`, no root needed.
pub struct Helper {
    program: PathBuf,
    service: String,
}

impl Helper {
    pub fn new(program: PathBuf, service: impl Into<String>) -> Self {
        Self { program, service: service.into() }
    }
}

impl Authenticate for Helper {
    /// Blocks until PAM answers, however long: a fingerprint reader or a
    /// token may legitimately wait for the user, and `pam_faildelay` sleeps
    /// after a wrong password. The caller runs it off its main thread and
    /// may drop the answer (Esc on the screen).
    fn check(&mut self, user: &str, password: Secret) -> Outcome {
        let child = Command::new(&self.program)
            .arg("--service")
            .arg(&self.service)
            .arg("--user")
            .arg(user)
            .stdin(Stdio::piped())
            .stdout(Stdio::piped())
            .stderr(Stdio::inherit())
            .spawn();
        let mut child = match child {
            Ok(c) => c,
            Err(err) => return Outcome::error(format!("cannot start {}: {err}", self.program.display())),
        };
        if let Some(mut stdin) = child.stdin.take() {
            // A write error means the helper died; its (missing) verdict says so.
            let _ = stdin.write_all(password.expose());
            // Dropping stdin closes it: the helper reads to the end.
        }
        drop(password);
        let mut text = String::new();
        if let Some(mut stdout) = child.stdout.take() {
            let _ = stdout.read_to_string(&mut text);
        }
        let status = child.wait();
        let out = Outcome::from_lines(&text);
        match (&out.verdict, status) {
            (crate::Verdict::Error(_), Ok(st)) if !st.success() => Outcome::error(format!("the password check ended with {st}")),
            _ => out,
        }
    }
}

#[cfg(test)]
mod tests {
    use super::*;
    use std::os::unix::fs::PermissionsExt;

    fn script(name: &str, body: &str) -> PathBuf {
        let dir = std::env::temp_dir().join(format!("nova-auth-helper-{}-{name}", std::process::id()));
        std::fs::create_dir_all(&dir).unwrap();
        let path = dir.join("nova-auth");
        std::fs::write(&path, format!("#!/bin/sh\n{body}\n")).unwrap();
        std::fs::set_permissions(&path, std::fs::Permissions::from_mode(0o755)).unwrap();
        path
    }

    /// A check of a stand-in script just written. Another test forking at
    /// that moment (a dbus-daemon) holds the script's write descriptor in its
    /// child until that child execs: the kernel says ETXTBSY for that while.
    fn check(h: &mut Helper, user: &str, password: &str) -> Outcome {
        for _ in 0..100 {
            let out = h.check(user, Secret::from(password.to_owned()));
            if !matches!(&out.verdict, crate::Verdict::Error(e) if e.contains("Text file busy")) {
                return out;
            }
            std::thread::sleep(std::time::Duration::from_millis(10));
        }
        panic!("the stand-in stayed busy");
    }

    #[test]
    fn the_password_goes_in_on_stdin_and_the_verdict_comes_out() {
        // The stand-in passes only the right password and shows its arguments.
        let prog = script("stdin", r#"read -r p; [ "$p" = "hunter2" ] && { echo "say args: $*"; echo ok; } || echo denied"#);
        let mut h = Helper::new(prog.clone(), LOCK_SERVICE);
        let out = check(&mut h, "demo", "hunter2\n");
        assert_eq!(out.verdict, crate::Verdict::Ok);
        assert_eq!(out.said, vec!["args: --service nova-lock --user demo"], "no password among the arguments");
        assert_eq!(check(&mut h, "demo", "nope\n").verdict, crate::Verdict::Denied);
        std::fs::remove_dir_all(prog.parent().unwrap()).unwrap();
    }

    #[test]
    fn a_helper_that_dies_or_is_missing_is_an_error() {
        let prog = script("dies", "exit 3");
        assert!(matches!(check(&mut Helper::new(prog.clone(), LOCK_SERVICE), "u", "").verdict, crate::Verdict::Error(_)));
        std::fs::remove_dir_all(prog.parent().unwrap()).unwrap();
        assert!(matches!(Helper::new("/nonexistent/nova-auth".into(), LOCK_SERVICE).check("u", Secret::from(String::new())).verdict, crate::Verdict::Error(_)));
    }
}
