// SPDX-License-Identifier: FSL-1.1-ALv2
// Copyright (c) 2026 Sergey Nemesh <snemesh@gmail.com>
//! The programs a check runs (an outside scanner, the model's CLI): each in
//! a process group of its own, waited for as long as it lives — a model may
//! read a big package for minutes — and killed with its whole group when
//! the check is called off ([`Stop::stop`]) or the process that started it
//! dies.

use crate::words;
use std::io::{Read, Write};
use std::process::{Command, ExitStatus, Stdio};
use std::sync::{Arc, Mutex, MutexGuard};

/// Calls a check off: what it runs now is killed, and nothing starts after.
/// Clones share it.
#[derive(Clone, Default)]
pub struct Stop(Arc<Mutex<State>>);

#[derive(Default)]
struct State {
    stopped: bool,
    /// Process groups running now (each one's leader not yet reaped, so
    /// its id cannot name another group).
    groups: Vec<libc::pid_t>,
}

impl Stop {
    pub fn new() -> Stop {
        Stop::default()
    }

    /// Kill what runs and refuse what would start.
    pub fn stop(&self) {
        let mut s = self.lock();
        s.stopped = true;
        for g in s.groups.drain(..) {
            // SAFETY: plain system call; `g` is a live group: its leader is not reaped.
            unsafe { libc::kill(-g, libc::SIGKILL) };
        }
    }

    pub fn stopped(&self) -> bool {
        self.lock().stopped
    }

    fn lock(&self) -> MutexGuard<'_, State> {
        self.0.lock().unwrap_or_else(|e| e.into_inner())
    }
}

/// What a program said and how it ended.
#[derive(Debug)]
pub struct Output {
    pub status: ExitStatus,
    pub stdout: Vec<u8>,
    pub stderr: Vec<u8>,
}

/// Run `command` with `input` on its stdin until it ends, or until `stop`.
/// `Err`: it could not start, or it was stopped — said for the report.
pub fn run(mut command: Command, input: Vec<u8>, stop: &Stop) -> Result<Output, String> {
    command.stdin(Stdio::piped()).stdout(Stdio::piped()).stderr(Stdio::piped());
    std::os::unix::process::CommandExt::process_group(&mut command, 0);
    nova_child::bind_to_parent(&mut command, libc::SIGKILL);
    let mut child = {
        // Started and listed under one lock: a stop cannot fall between.
        let mut s = stop.lock();
        if s.stopped {
            return Err(words::stopped().into());
        }
        let child = command.spawn().map_err(|e| words::not_started(&e.to_string()))?;
        s.groups.push(child.id() as libc::pid_t);
        child
    };
    let pid = child.id() as libc::pid_t;
    let (mut stdin, mut out, mut err) = (child.stdin.take(), child.stdout.take(), child.stderr.take());
    let (stdout, stderr) = std::thread::scope(|scope| {
        // Each pipe on its own thread: a program that writes while it still
        // reads cannot block on a full pipe.
        scope.spawn(move || {
            if let Some(mut w) = stdin.take() {
                // A program that does not read its input closes the pipe: not an error.
                let _ = w.write_all(&input);
            }
        });
        let o = scope.spawn(move || drain(out.take()));
        let e = scope.spawn(move || drain(err.take()));
        wait_unreaped(pid);
        {
            // What the leader left running (holding the pipes open) goes
            // with it; then the group is no longer ours to kill.
            let mut s = stop.lock();
            // SAFETY: the leader is a zombie, so the group id is still its own.
            unsafe { libc::kill(-pid, libc::SIGKILL) };
            s.groups.retain(|g| *g != pid);
        }
        (o.join().unwrap_or_default(), e.join().unwrap_or_default())
    });
    let status = child.wait().map_err(|e| e.to_string())?;
    if stop.stopped() {
        return Err(words::stopped().into());
    }
    Ok(Output { status, stdout, stderr })
}

/// All a pipe gives until it closes.
fn drain(pipe: Option<impl Read>) -> Vec<u8> {
    let mut buf = Vec::new();
    if let Some(mut p) = pipe {
        // A read error ends the output where it broke: the exit status tells the rest.
        let _ = p.read_to_end(&mut buf);
    }
    buf
}

/// Wait until `pid` ends, leaving it a zombie (not reaped): its id stays
/// its own until [`std::process::Child::wait`].
fn wait_unreaped(pid: libc::pid_t) {
    loop {
        // SAFETY: `info` is plain data the kernel fills; `pid` is our child.
        let mut info: libc::siginfo_t = unsafe { std::mem::zeroed() };
        let r = unsafe { libc::waitid(libc::P_PID, pid as libc::id_t, &mut info, libc::WEXITED | libc::WNOWAIT) };
        if r == 0 || std::io::Error::last_os_error().raw_os_error() != Some(libc::EINTR) {
            return;
        }
    }
}

/// The last `chars` characters of a program's stderr, for a report.
pub fn tail(bytes: &[u8], chars: usize) -> String {
    let text = String::from_utf8_lossy(bytes);
    let text = text.trim();
    let n = text.chars().count();
    text.chars().skip(n.saturating_sub(chars)).collect()
}

#[cfg(test)]
mod tests {
    use super::*;
    use std::time::{Duration, Instant};

    #[test]
    fn a_program_runs_to_its_end_with_its_input() {
        let mut c = Command::new("sh");
        c.args(["-c", "cat; echo err >&2"]);
        let out = run(c, b"hello".to_vec(), &Stop::new()).unwrap();
        assert!(out.status.success());
        assert_eq!(out.stdout, b"hello");
        assert_eq!(tail(&out.stderr, 10), "err");
    }

    #[test]
    fn a_stop_kills_the_program_and_what_it_started() {
        let stop = Stop::new();
        let s = stop.clone();
        let started = Instant::now();
        let t = std::thread::spawn(move || {
            let mut c = Command::new("sh");
            // A grandchild holds stdout open: the stop must reach it too.
            c.args(["-c", "sleep 300 & sleep 300"]);
            run(c, Vec::new(), &s)
        });
        while stop.lock().groups.is_empty() {
            assert!(started.elapsed() < Duration::from_secs(30), "never started");
            std::thread::yield_now();
        }
        stop.stop();
        let r = t.join().unwrap();
        assert!(r.is_err(), "{r:?}");
        assert!(started.elapsed() < Duration::from_secs(60), "the group was killed, not waited out");
        let mut c = Command::new("true");
        c.arg("x");
        assert!(run(c, Vec::new(), &stop).is_err(), "nothing starts after a stop");
    }
}
