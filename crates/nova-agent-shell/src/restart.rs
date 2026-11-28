// SPDX-License-Identifier: FSL-1.1-ALv2
// Copyright (c) 2026 Sergey Nemesh <snemesh@gmail.com>
//! Running a restart of the System Brain service off the main thread:
//! `scripts/nova-agentd restart` of the checkout this compositor was built
//! in (as `nova-session` starts the service), `NOVA_AGENTD_SCRIPT` in its
//! place (tests: never the user's own service), else systemd's restart of
//! the unit the script makes. A thread waits for it and hands on how it
//! ended; the compositor takes that in over a calloop channel.

use std::{
    ffi::OsString,
    io,
    path::{Path, PathBuf},
    process::{Command, ExitStatus, Stdio},
    sync::mpsc,
};

/// A restart command of its own: `$NOVA_AGENTD_SCRIPT restart` runs.
pub const SCRIPT_VAR: &str = "NOVA_AGENTD_SCRIPT";
/// The systemd user unit `scripts/nova-agentd` runs the service as.
const UNIT: &str = "nova-agentd";

/// The restart's command line: the script named by `var`, the checkout's
/// script for a compositor at `exe`, or systemd's restart of the unit.
pub fn command_line(var: Option<OsString>, exe: Option<&Path>) -> Vec<OsString> {
    let script = var.filter(|v| !v.is_empty()).map(PathBuf::from).or_else(|| exe.and_then(checkout_script));
    match script {
        Some(script) => vec![script.into(), "restart".into()],
        None => ["systemctl", "--user", "restart", UNIT].map(OsString::from).to_vec(),
    }
}

/// `<checkout>/scripts/nova-agentd` for a compositor at
/// `<checkout>/target/<profile>/nova-comp`, if there is one. A compositor
/// of an installed release (`<base>/releases/<sha>`) restarts the service
/// of the release installed now, `<base>/current`, as the session starts it:
/// its own path is the release it was started from, and on 14.11 a restart
/// asked after the next install brought back that older service (#1440).
fn checkout_script(exe: &Path) -> Option<PathBuf> {
    let root = exe.parent()?.parent()?.parent()?;
    let installed = root.parent().filter(|r| r.file_name() == Some("releases".as_ref())).and_then(Path::parent);
    let current = installed.map(|base| base.join("current").join("scripts").join("nova-agentd")).filter(|p| p.is_file());
    current.or_else(|| Some(root.join("scripts").join("nova-agentd")).filter(|p| p.is_file()))
}

/// The command line for this compositor.
pub fn ours() -> Vec<OsString> {
    command_line(std::env::var_os(SCRIPT_VAR), std::env::current_exe().ok().as_deref())
}

/// Run `argv` on a thread of its own; `done` gets `Ok` once it succeeded,
/// or what went wrong. The main thread never waits for it.
pub fn run(argv: Vec<OsString>, done: impl FnOnce(Result<(), String>) + Send + 'static) {
    start(argv, done, |work| nova_panic::spawn("nova-agentd-restart", work).map(drop));
}

/// [`run`] with the thread started by `spawn`. `done` reaches the thread
/// only once it runs, so a thread that cannot start still tells it: the
/// restart lasts until `done` says how it ended.
fn start<D: FnOnce(Result<(), String>) + Send + 'static>(argv: Vec<OsString>, done: D, spawn: impl FnOnce(Box<dyn FnOnce() + Send>) -> io::Result<()>) {
    let name = argv.first().map(|a| a.to_string_lossy().into_owned()).unwrap_or_default();
    tracing::info!(command = ?argv, "restarting the System Brain service");
    let (give, take) = mpsc::channel::<D>();
    let thread_name = name.clone();
    let spawned = spawn(Box::new(move || {
        let Ok(done) = take.recv() else { return };
        let name = thread_name;
        let Some((prog, args)) = argv.split_first() else { return done(Err("нет команды перезапуска".into())) };
        // The compositor's stdin is the TTY under the desktop: nothing may ask there.
        let out = Command::new(prog).args(args).stdin(Stdio::null()).stdout(Stdio::null()).stderr(Stdio::piped()).output();
        done(match out {
            Ok(out) => ended(out.status, &out.stderr, &name),
            Err(err) => Err(format!("Не удалось запустить {name}: {err}")),
        })
    }));
    match spawned {
        Ok(()) => {
            // The thread waits for it: it is there to take it.
            let _ = give.send(done);
        }
        Err(err) => {
            tracing::warn!(%err, "cannot start the restart's thread");
            done(Err(format!("Не удалось запустить {name}: {err}")));
        }
    }
}

/// How a restart command ended: its last line of errors says why it failed.
fn ended(status: ExitStatus, stderr: &[u8], name: &str) -> Result<(), String> {
    if status.success() {
        return Ok(());
    }
    let text = String::from_utf8_lossy(stderr);
    match text.lines().map(str::trim).rfind(|l| !l.is_empty()) {
        Some(line) => Err(line.to_string()),
        None => Err(format!("{name} завершился с ошибкой ({status})")),
    }
}

#[cfg(test)]
mod tests {
    use super::*;
    use std::os::unix::process::ExitStatusExt;

    #[test]
    fn the_checkouts_script_else_systemd() {
        let dir = std::env::temp_dir().join(format!("nova-agentd-restart-{}", std::process::id()));
        let _ = std::fs::remove_dir_all(&dir);
        std::fs::create_dir_all(dir.join("scripts")).unwrap();
        std::fs::create_dir_all(dir.join("target/release")).unwrap();
        let exe = dir.join("target/release/nova-comp");
        let systemd: Vec<OsString> = ["systemctl", "--user", "restart", "nova-agentd"].map(OsString::from).to_vec();
        assert_eq!(command_line(None, Some(&exe)), systemd, "no script in the checkout: systemd restarts the unit");
        std::fs::write(dir.join("scripts/nova-agentd"), "#!/bin/sh\n").unwrap();
        assert_eq!(command_line(None, Some(&exe)), vec![OsString::from(dir.join("scripts/nova-agentd")), "restart".into()]);
        assert_eq!(command_line(Some("/tmp/stub".into()), Some(&exe)), vec![OsString::from("/tmp/stub"), "restart".into()], "the override wins");
        assert_eq!(command_line(Some("".into()), None), systemd, "an empty override is none");
        // An installed release restarts the service installed now, not its own (#1440).
        let base = dir.join("novaos");
        for release in ["releases/old", "releases/new"] {
            std::fs::create_dir_all(base.join(release).join("scripts")).unwrap();
            std::fs::create_dir_all(base.join(release).join("target/release")).unwrap();
            std::fs::write(base.join(release).join("scripts/nova-agentd"), "#!/bin/sh\n").unwrap();
        }
        std::os::unix::fs::symlink("releases/new", base.join("current")).unwrap();
        let old = base.join("releases/old/target/release/nova-comp");
        assert_eq!(command_line(None, Some(&old)), vec![OsString::from(base.join("current/scripts/nova-agentd")), "restart".into()]);
        let spare = Path::new("/home/u/.local/lib/nova/safe/nova-comp");
        assert_eq!(command_line(None, Some(spare)), systemd, "the spare build has no checkout");
        let _ = std::fs::remove_dir_all(&dir);
    }

    #[test]
    fn a_failure_says_why_in_its_last_line() {
        let fail = ExitStatus::from_raw(1 << 8);
        assert_eq!(ended(ExitStatus::from_raw(0), b"noise\n", "x"), Ok(()));
        assert_eq!(ended(fail, b"Job failed.\nnova-agentd is not built: run cargo build\n\n", "x"), Err("nova-agentd is not built: run cargo build".into()));
        assert!(ended(fail, b"", "nova-agentd").unwrap_err().starts_with("nova-agentd завершился с ошибкой"));
    }

    #[test]
    fn the_command_runs_off_the_calling_thread() {
        let (tx, rx) = std::sync::mpsc::channel();
        let me = std::thread::current().id();
        let send = tx.clone();
        run(vec!["sh".into(), "-c".into(), "echo boom >&2; exit 3".into()], move |r| {
            let _ = send.send((r, std::thread::current().id()));
        });
        let (result, on) = rx.recv_timeout(std::time::Duration::from_secs(10)).unwrap();
        assert_eq!(result, Err("boom".into()));
        assert_ne!(on, me);
        run(vec!["/nonexistent/nova-agentd".into(), "restart".into()], move |r| {
            let _ = tx.send((r, std::thread::current().id()));
        });
        assert!(rx.recv_timeout(std::time::Duration::from_secs(10)).unwrap().0.unwrap_err().starts_with("Не удалось запустить"));
    }

    #[test]
    fn a_restart_without_a_thread_still_ends() {
        // No thread for the command: before, `done` was dropped untold and
        // the restart went on for ever.
        let (tx, rx) = std::sync::mpsc::channel();
        start(vec!["true".into()], move |r| tx.send(r).unwrap(), |_| Err(io::Error::other("no threads left")));
        let told = rx.try_recv().expect("told at once");
        assert!(told.as_ref().is_err_and(|e| e.starts_with("Не удалось запустить true") && e.contains("no threads left")), "{told:?}");
    }
}
