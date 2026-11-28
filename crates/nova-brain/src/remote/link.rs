// SPDX-License-Identifier: FSL-1.1-ALv2
// Copyright (c) 2026 Sergey Nemesh <snemesh@gmail.com>
//! One ssh connection to a host for the window's short reads of a folder
//! there (the git of «Изменения», the «Файлы» tree, `@`'s list): the
//! first read opens it in the background (`ssh -M -N -f`), the next ride
//! it, and it ends by itself [`LINGER_S`] after the last. A pane that
//! reads after each of the agent's turns pays for one handshake, not one
//! a command.
//!
//! The master is opened by its own `ssh`, never by a read's: a read that
//! became the master would leave its pipes held by the background
//! process, and the reader would wait for the master's end. Without a
//! runtime folder for the socket, each read connects on its own.

use nova_agent::remote::{cd, Remote};
use std::path::PathBuf;
use std::process::{Command, Stdio};
use std::sync::Mutex;

/// How long the connection outlives its last read: a pane open on the
/// folder reads again after each turn, a minute apart at most while the
/// agent works; one that nobody reads ends.
const LINGER_S: u32 = 60;
/// How long a read waits for the host to answer the connection: one that
/// is off or out of reach does not answer at all, and the pane says the
/// folder could not be read.
const CONNECT_S: u32 = 10;
/// How often the open connection asks the host whether it is still there,
/// and how many answers it may miss: one that died ends in about a
/// minute, and the reads riding it with it.
const ALIVE_EVERY_S: u32 = 15;
const ALIVE_MISSED: u32 = 4;

/// One opening at a time: two reads at once would open two masters, and
/// the one that cannot take the socket would linger unused.
static OPENING: Mutex<()> = Mutex::new(());

/// `$XDG_RUNTIME_DIR/nova-ssh`, the sockets' folder (the user's own,
/// gone at logout), made when first wanted.
fn sockets() -> Option<PathBuf> {
    let dir = PathBuf::from(std::env::var_os("XDG_RUNTIME_DIR")?).join("nova-ssh");
    if !dir.is_dir() {
        use std::os::unix::fs::DirBuilderExt;
        std::fs::DirBuilder::new().mode(0o700).create(&dir).ok()?;
    }
    Some(dir)
}

/// ssh's option naming the host's socket in `dir`.
fn control(dir: &std::path::Path) -> String {
    format!("ControlPath={}", dir.join("%C").display())
}

/// Open the connection to `host` unless it is open.
fn open(host: &str, dir: &std::path::Path) {
    let _one = OPENING.lock().unwrap_or_else(|e| e.into_inner());
    let quiet = |c: &mut Command| {
        c.stdin(Stdio::null()).stdout(Stdio::null()).stderr(Stdio::null());
    };
    let mut check = Command::new("ssh");
    check.args(["-o", &control(dir), "-O", "check", host]);
    quiet(&mut check);
    if check.status().is_ok_and(|s| s.success()) {
        return;
    }
    let mut master = Command::new("ssh");
    master.args(["-M", "-N", "-f", "-o", "BatchMode=yes"]);
    for o in [format!("ConnectTimeout={CONNECT_S}"), format!("ControlPersist={LINGER_S}"), format!("ServerAliveInterval={ALIVE_EVERY_S}")] {
        master.arg("-o").arg(o);
    }
    master.arg("-o").arg(format!("ServerAliveCountMax={ALIVE_MISSED}")).arg("-o").arg(control(dir)).arg(host);
    quiet(&mut master);
    // It returns once the connection is up (or could not be): `-f` goes on alone.
    if let Err(err) = master.status() {
        tracing::warn!(%err, host, "cannot open the ssh connection");
    }
}

/// `line`, a POSIX shell's, run in `r`'s folder on the host for a read:
/// no terminal, no password asked, its stdin empty.
pub(crate) fn command(r: Remote<'_>, line: &str) -> Command {
    let dir = sockets();
    if let Some(d) = &dir {
        open(r.host, d);
    }
    riding(dir.as_deref(), r, line)
}

/// The read's `ssh`, on the connection whose socket is in `dir` if any.
fn riding(dir: Option<&std::path::Path>, r: Remote<'_>, line: &str) -> Command {
    let mut ssh = Command::new("ssh");
    ssh.args(["-T", "-o", "BatchMode=yes", "-o"]).arg(format!("ConnectTimeout={CONNECT_S}"));
    if let Some(d) = dir {
        // Never the master itself: if the connection is gone, a read connects alone.
        ssh.args(["-o", "ControlMaster=no", "-o"]).arg(control(d));
    }
    ssh.arg(r.host).arg("--").arg(format!("cd {} && {line}", cd(r.path))).stdin(Stdio::null());
    ssh
}

#[cfg(test)]
mod tests {
    use super::*;

    fn args(c: &Command) -> Vec<String> {
        c.get_args().map(|a| a.to_string_lossy().into_owned()).collect()
    }

    #[test]
    fn a_read_runs_in_the_folder_and_never_becomes_the_master() {
        let r = nova_agent::remote::of("ssh://bs/~/my projects").unwrap();
        let alone = riding(None, r, "git status");
        assert_eq!(alone.get_program(), "ssh");
        let all = args(&alone);
        assert!(!all.iter().any(|a| a.starts_with("Control")), "no socket: connects alone {all:?}");
        assert_eq!(all[all.len() - 3..], ["bs", "--", "cd \"$HOME\"'/my projects' && git status"]);
        let all = args(&riding(Some(std::path::Path::new("/run/user/1/nova-ssh")), r, "ls"));
        assert!(all.windows(2).any(|w| w == ["-o", "ControlMaster=no"]), "{all:?}");
        assert!(all.windows(2).any(|w| w == ["-o", "ControlPath=/run/user/1/nova-ssh/%C"]), "{all:?}");
    }
}
