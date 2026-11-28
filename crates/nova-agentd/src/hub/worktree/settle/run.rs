// SPDX-License-Identifier: FSL-1.1-ALv2
// Copyright (c) 2026 Sergey Nemesh <snemesh@gmail.com>
//! The project's command on archive ([`run()`]), in the user's login shell
//! in the worktree, and how «Вернуть» stops it ([`Stop`]): the chat is back
//! and works in that tree, so the archive's cleaning (`cargo clean`) must
//! not go on under it. The command runs in a process group of its own, and
//! the whole group is told `SIGTERM`.

use super::super::thread;
use nova_agent::worktree::Tree;
use std::{
    io::Read,
    process::{Command, Stdio},
    sync::{
        atomic::{AtomicBool, Ordering},
        Arc, Mutex,
    },
    time::Duration,
};

/// The end of a command's output kept for its card: what a cleaning
/// command says last (the error, «Removed 120000 files, 9.8GiB total») is
/// what matters; a command that prints megabytes would only fill memory.
/// The journal cuts long output for the window further ([`crate::journal`]).
const OUTPUT_KEPT: usize = 64 * 1024;

/// Once the shell has exited, how long the rest of its output is waited
/// for: what is already in the pipe comes at once; only a program it left
/// in the background (a server) can hold the pipe open longer, and its
/// output is not the command's.
const DRAIN: Duration = Duration::from_secs(1);

/// Stops a command on archive from the hub's thread ([`Stop::stop`]) while
/// [`run()`] waits for it on its own.
#[derive(Clone, Default)]
pub struct Stop(Arc<State>);

#[derive(Default)]
struct State {
    stopped: AtomicBool,
    /// The command's process group while its leader is not reaped
    /// ([`Leader`]): no other process can have that id meanwhile, so a stop
    /// never hits a stranger, and one after the shell exited still reaches
    /// what it left running in the background.
    group: Mutex<Option<i32>>,
}

impl Stop {
    /// The chat came back: the command, if it runs, is told to end, and
    /// nothing after it is done.
    pub fn stop(&self) {
        self.0.stopped.store(true, Ordering::SeqCst);
        let group = self.0.group.lock().unwrap_or_else(|p| p.into_inner());
        if let Some(g) = *group {
            tracing::info!(group = g, "worktree: the command on archive stopped, the chat is back");
            // SAFETY: kill(2) with a negative pid signals the group; it touches no memory.
            unsafe { libc::kill(-g, libc::SIGTERM) };
        }
    }

    pub fn stopped(&self) -> bool {
        self.0.stopped.load(Ordering::SeqCst)
    }

    /// The command started as group `g`: a stop that came first ends it.
    fn started(&self, g: i32) {
        *self.0.group.lock().unwrap_or_else(|p| p.into_inner()) = Some(g);
        if self.stopped() {
            self.stop();
        }
    }

    /// Its leader is about to be reaped: its id is free after.
    fn ended(&self) {
        *self.0.group.lock().unwrap_or_else(|p| p.into_inner()) = None;
    }
}

/// The command's shell, exited and not yet reaped: kept until the tidy is
/// over, so that «Вернуть» meanwhile still stops what it left behind.
/// Reaped when dropped.
pub struct Leader(Option<(std::process::Child, Stop)>);

impl Drop for Leader {
    fn drop(&mut self) {
        if let Some((mut child, stop)) = self.0.take() {
            stop.ended();
            let _ = child.wait();
        }
    }
}

/// How the command ended (`None`: well), the end of what it said, and its
/// unreaped shell.
pub type Ran = (Option<String>, String, Leader);

/// Run `command` in `tree` in the user's login shell (its `PATH` has
/// `cargo`), its output and errors as one: how it failed (`None`: it
/// succeeded) and the end of what it said ([`OUTPUT_KEPT`]). No timeout
/// (rule 2 of `CLAUDE.md`): it may clean 10 GB of `target`; only `stop`
/// ends it early.
pub fn run(command: &str, tree: &Tree, stop: &Stop) -> Ran {
    let none = || Leader(None);
    if stop.stopped() {
        return (Some(crate::words::tree::stopped_reopened().into()), String::new(), none());
    }
    let shell = std::env::var_os("SHELL").filter(|s| !s.is_empty()).unwrap_or_else(|| "/bin/sh".into());
    let (mut out, into) = match std::io::pipe() {
        Ok(pipe) => pipe,
        Err(err) => return (Some(crate::words::tree::command_did_not_start(&err)), String::new(), none()),
    };
    let both = match into.try_clone() {
        Ok(both) => both,
        Err(err) => return (Some(crate::words::tree::command_did_not_start(&err)), String::new(), none()),
    };
    let mut cmd = Command::new(&shell);
    // The login profile's own errors come before `exec 2>&1`: they go to the same pipe.
    cmd.arg("-lc").arg(format!("exec 2>&1\n{command}")).current_dir(&tree.path);
    cmd.env("NOVA_WORKTREE", &tree.path).env("NOVA_BRANCH", tree.branch()).env("NOVA_REPO", &tree.repo);
    cmd.stdin(Stdio::null()).stdout(into).stderr(both);
    std::os::unix::process::CommandExt::process_group(&mut cmd, 0);
    let spawned = cmd.spawn();
    // The pipe's writing ends are the child's alone now: its end is the
    // reader's end of file.
    drop(cmd);
    let child = match spawned {
        Ok(child) => child,
        Err(err) => return (Some(crate::words::tree::command_did_not_start(&err)), String::new(), none()),
    };
    let pid = i32::try_from(child.id()).unwrap_or(i32::MAX);
    stop.started(pid);
    let tail = Arc::new(Mutex::new(Vec::new()));
    let (done, read) = std::sync::mpsc::channel();
    let kept = tail.clone();
    let reader = thread("output", move || {
        let mut buf = [0u8; 8192];
        while let Ok(n) = out.read(&mut buf) {
            if n == 0 {
                break;
            }
            let mut t = kept.lock().unwrap_or_else(|p| p.into_inner());
            t.extend_from_slice(&buf[..n]);
            if t.len() > OUTPUT_KEPT {
                let cut = t.len() - OUTPUT_KEPT;
                t.drain(..cut);
            }
        }
        let _ = done.send(());
    });
    let status = exited(pid);
    if reader.is_ok() {
        let _ = read.recv_timeout(DRAIN);
    }
    let bytes = tail.lock().unwrap_or_else(|p| p.into_inner()).clone();
    let output = String::from_utf8_lossy(&bytes).into_owned();
    let how = match status {
        _ if stop.stopped() => Some(crate::words::tree::stopped_reopened().into()),
        Ok(Some(0)) => None,
        Ok(Some(code)) => Some(crate::words::tree::exit_code(code)),
        Ok(None) => Some(crate::words::tree::killed().to_string()),
        Err(err) => Some(err.to_string()),
    };
    (how, output, Leader(Some((child, stop.clone()))))
}

/// Wait until process `pid` has exited, leaving it to be reaped ([`Leader`]):
/// until then its id, and so its group's, is no other process's. Its exit
/// code, `None` when a signal ended it.
fn exited(pid: i32) -> std::io::Result<Option<i32>> {
    let id = libc::id_t::try_from(pid).map_err(std::io::Error::other)?;
    loop {
        // SAFETY: a zeroed siginfo_t is a valid out-parameter for waitid(2).
        let mut info: libc::siginfo_t = unsafe { std::mem::zeroed() };
        // SAFETY: waitid(2) writes only `info`; WNOWAIT leaves the child to `Child::wait`.
        let r = unsafe { libc::waitid(libc::P_PID, id, &mut info, libc::WEXITED | libc::WNOWAIT) };
        if r == 0 {
            // SAFETY: after a successful waitid(2) for WEXITED, si_status is set.
            let status = unsafe { info.si_status() };
            return Ok((info.si_code == libc::CLD_EXITED).then_some(status));
        }
        let err = std::io::Error::last_os_error();
        if err.kind() != std::io::ErrorKind::Interrupted {
            return Err(err);
        }
    }
}

#[cfg(test)]
mod tests {
    use super::*;

    #[test]
    fn a_stop_ends_the_command_and_everything_it_started() {
        let dir = std::env::temp_dir().join(format!("nova-stop-{}", std::process::id()));
        std::fs::create_dir_all(&dir).unwrap();
        let tree = Tree { repo: dir.clone(), name: "s1".into(), path: dir.clone() };
        let stop = Stop::default();
        let stopper = stop.clone();
        let pidfile = dir.join("pid");
        let command = format!("sleep 30 & echo $! > {}; wait", pidfile.display());
        let waits = std::thread::spawn(move || run(&command, &tree, &stopper));
        while !pidfile.exists() || std::fs::read_to_string(&pidfile).unwrap().trim().is_empty() {
            std::thread::yield_now();
        }
        stop.stop();
        let (how, _, leader) = waits.join().unwrap();
        assert!(how.is_some(), "said it was stopped");
        drop(leader);
        assert!(stop.0.group.lock().unwrap().is_none(), "reaped: nothing left to signal");
        let child: i32 = std::fs::read_to_string(&pidfile).unwrap().trim().parse().unwrap();
        // A short step, not a limit: the background child is reaped by init
        // a moment after the signal; the whole wait is bounded below.
        let until = std::time::Instant::now() + Duration::from_secs(10);
        while unsafe { libc::kill(child, 0) } == 0 {
            assert!(std::time::Instant::now() < until, "its background child went with it");
            std::thread::sleep(Duration::from_millis(20));
        }
        let tree = Tree { repo: dir.clone(), name: "s1".into(), path: dir.clone() };
        assert!(run("echo never", &tree, &stop).1.is_empty(), "stopped before it starts: it never does");
        // A stop after the shell exited reaches what it left in the background.
        let late = Stop::default();
        let (how, out, leader) = run(&format!("sleep 30 & echo $! > {}", pidfile.display()), &tree, &late);
        assert_eq!((how, out), (None, String::new()), "the shell itself ended well");
        late.stop();
        let child: i32 = std::fs::read_to_string(&pidfile).unwrap().trim().parse().unwrap();
        let until = std::time::Instant::now() + Duration::from_secs(10);
        while unsafe { libc::kill(child, 0) } == 0 {
            assert!(std::time::Instant::now() < until, "the background job went too");
            std::thread::sleep(Duration::from_millis(20));
        }
        drop(leader);
        let failing = run("exit 3", &tree, &Stop::default());
        assert_eq!(failing.0, Some(crate::words::tree::exit_code(3)));
        std::fs::remove_dir_all(&dir).unwrap();
    }
}
