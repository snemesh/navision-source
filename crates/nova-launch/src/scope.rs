// SPDX-License-Identifier: FSL-1.1-ALv2
// Copyright (c) 2026 Sergey Nemesh <snemesh@gmail.com>
//! Moving a process that already runs into a systemd scope of its own, as
//! GNOME Shell and KDE's KProcessRunner do for the apps they start: the app
//! is spawned at once and the scope is made for its pid beside it
//! (`StartTransientUnit` with `PIDs`), instead of waiting for `systemd-run
//! --scope` to make the scope first and only then exec the app — 3 to 12 ms
//! on this machine before the app's first instruction.
//!
//! The price: a process the app starts before the move stays where the
//! starter is. So this is only for apps that start nothing of their own
//! while they come up (NovaOS's own apps); a browser forks its helpers at
//! once and keeps `systemd-run` ([`crate::Scope`]).

use std::{
    process::{Command, Stdio},
    sync::OnceLock,
};

/// `busctl` is there to call systemd with.
fn have_busctl() -> bool {
    static FOUND: OnceLock<bool> = OnceLock::new();
    *FOUND.get_or_init(|| super::in_path("busctl"))
}

/// Whether a running process can be moved into a scope here.
pub(crate) fn available() -> bool {
    super::user_systemd() && have_busctl()
}

/// Ask the user's systemd for a scope holding `pid`, named after `prog`.
/// The call runs as a process of its own and nobody waits for it: a
/// failure is in its log line, and the app runs on in the starter's group.
pub(crate) fn adopt(pid: u32, prog: &str) {
    let mut command = Command::new("busctl");
    command.args(call(pid, prog)).stdin(Stdio::null()).stdout(Stdio::null());
    if let Err(err) = super::spawn_reaped(&mut command) {
        tracing::warn!(%err, pid, prog, "cannot move the app into a scope of its own");
    }
}

/// `busctl`'s arguments for the scope of `pid`: collected once it is
/// empty, as `systemd-run --collect` makes it.
fn call(pid: u32, prog: &str) -> Vec<String> {
    let name: String = prog.chars().map(|c| if c.is_ascii_alphanumeric() || c == '-' || c == '_' { c } else { '_' }).collect();
    [
        "--user", "call", "--quiet", "org.freedesktop.systemd1", "/org/freedesktop/systemd1", "org.freedesktop.systemd1.Manager", "StartTransientUnit", "ssa(sv)a(sa(sv))",
    ]
    .into_iter()
    .map(String::from)
    .chain([format!("app-nova-{name}-{pid}.scope"), "fail".into(), "3".into()])
    .chain(["PIDs", "au", "1"].map(String::from))
    .chain([pid.to_string()])
    .chain(["CollectMode", "s", "inactive-or-failed", "Description", "s"].map(String::from))
    .chain([format!("NovaOS app: {prog}"), "0".into()])
    .collect()
}

#[cfg(test)]
mod tests {
    use super::*;

    #[test]
    fn the_scope_is_named_after_the_program_and_pid() {
        let args = call(4242, "nova-files");
        assert_eq!(args[8], "app-nova-nova-files-4242.scope");
        assert_eq!(&args[9..15], ["fail", "3", "PIDs", "au", "1", "4242"]);
        assert_eq!(args.last().map(String::as_str), Some("0"), "no auxiliary units");
        assert_eq!(call(1, "my app.v2")[8], "app-nova-my_app_v2-1.scope", "a unit name has no spaces or dots");
    }

    /// Needs the user's systemd (not on CI): `cargo test -p nova-launch -- --ignored`.
    #[test]
    #[ignore = "needs the user's systemd instance"]
    fn a_started_app_lands_in_a_scope_of_its_own() {
        assert!(available(), "no user systemd or busctl here");
        let env = crate::Env::default();
        let (pid, exit) = crate::launch_watched(&["sleep", "30"], &env, crate::Scope::After).unwrap();
        assert!(exit.is_some(), "a pidfd to watch its exit by");
        let cgroup = || std::fs::read_to_string(format!("/proc/{pid}/cgroup")).unwrap_or_default();
        // The move is systemd's job, done after busctl's call returns.
        let deadline = std::time::Instant::now() + std::time::Duration::from_secs(5);
        while !cgroup().contains(&format!("app-nova-sleep-{pid}.scope")) && std::time::Instant::now() < deadline {
            std::thread::sleep(std::time::Duration::from_millis(20));
        }
        let moved = cgroup();
        // SAFETY: a plain signal to the child this test started.
        unsafe { libc::kill(pid as i32, libc::SIGTERM) };
        assert!(moved.contains(&format!("app-nova-sleep-{pid}.scope")), "{moved}");
    }
}
