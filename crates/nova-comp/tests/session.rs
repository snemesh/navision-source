// SPDX-License-Identifier: FSL-1.1-ALv2
// Copyright (c) 2026 Sergey Nemesh <snemesh@gmail.com>
//! `scripts/nova-session`, what `novaos` runs on the console, around a
//! fake nova-hold: which build it starts when the new one keeps
//! crashing, and that a session left locked never ends on a shell.

use std::{
    path::{Path, PathBuf},
    process::{Command, Output},
    sync::atomic::{AtomicU32, Ordering},
};

/// The fake nova-hold: records which compositor it was to run
/// (its third argument) and whether it was told it is a dev build, and
/// ends as `FAKE_STATUS` says.
const SUPERVISE: &str = r#"#!/bin/sh
echo "$3" >>"$(dirname "$0")/ran"
echo "${NOVA_DEV_BUILD:-}" >"$(dirname "$0")/dev"
exit "${FAKE_STATUS:-134}"
"#;

struct Session {
    dir: PathBuf,
}

impl Session {
    fn new() -> Self {
        static N: AtomicU32 = AtomicU32::new(0);
        let dir = std::env::temp_dir().join(format!("nova-session-{}-{}", std::process::id(), N.fetch_add(1, Ordering::Relaxed)));
        let _ = std::fs::remove_dir_all(&dir);
        for sub in ["runtime/nova", "state", "new", "safe"] {
            std::fs::create_dir_all(dir.join(sub)).unwrap();
        }
        for (path, body) in [("supervise", SUPERVISE), ("new/nova-comp", "#!/bin/sh\n"), ("safe/nova-comp", "#!/bin/sh\n")] {
            std::fs::write(dir.join(path), body).unwrap();
            Command::new("chmod").arg("+x").arg(dir.join(path)).status().unwrap();
        }
        Self { dir }
    }

    fn lock_mark(&self) -> PathBuf {
        self.dir.join("runtime/nova/comp.locked")
    }

    fn run(&self, status: &str) -> Output {
        let script = Path::new(env!("CARGO_MANIFEST_DIR")).join("../../scripts/nova-session");
        Command::new("sh")
            .arg(script)
            .arg("start")
            .env("NOVA_SESSION_TEST", "1")
            .env("NOVA_SUPERVISE", self.dir.join("supervise"))
            .env("NOVA_COMP", self.dir.join("new/nova-comp"))
            .env("NOVA_SAFE_DIR", self.dir.join("safe"))
            .env("XDG_RUNTIME_DIR", self.dir.join("runtime"))
            .env("XDG_STATE_HOME", self.dir.join("state"))
            .env("FAKE_STATUS", status)
            .output()
            .unwrap()
    }

    /// The compositors nova-hold was given, in order.
    fn ran(&self) -> Vec<PathBuf> {
        std::fs::read_to_string(self.dir.join("ran")).unwrap_or_default().lines().map(PathBuf::from).collect()
    }
}

impl Drop for Session {
    fn drop(&mut self) {
        let _ = std::fs::remove_dir_all(&self.dir);
    }
}

#[test]
fn a_crashing_new_build_falls_back_to_the_spare_one() {
    let s = Session::new();
    let out = s.run("134");
    assert_eq!(s.ran(), [s.dir.join("new/nova-comp"), s.dir.join("safe/nova-comp")]);
    assert_eq!(out.status.code(), Some(134));
}

#[test]
fn a_session_left_locked_ends_instead_of_opening_a_shell() {
    let s = Session::new();
    std::fs::write(s.lock_mark(), "swaylock\0").unwrap();
    let out = s.run("134");
    // The spare build may not know the lock mark: it is not started.
    assert_eq!(s.ran(), [s.dir.join("new/nova-comp")]);
    assert!(String::from_utf8_lossy(&out.stderr).contains("заблокированном экране"), "{out:?}");
    assert_eq!(out.status.code(), Some(1));
    // Logging in again (with the password) starts NovaOS unlocked.
    assert!(!s.lock_mark().exists());
}

#[test]
fn a_locked_session_killed_from_another_console_ends_too() {
    let s = Session::new();
    std::fs::write(s.lock_mark(), "").unwrap();
    let out = s.run("143");
    assert_eq!(s.ran().len(), 1);
    assert_eq!(out.status.code(), Some(1));
}

#[test]
fn a_session_from_the_checkout_says_it_is_a_build_from_the_working_folder() {
    let s = Session::new();
    s.run("0");
    // The top bar's «dev» badge; the installed release's session is
    // checked against a real copy by scripts/check-base.
    assert_eq!(std::fs::read_to_string(s.dir.join("dev")).unwrap().trim(), "1");
}
