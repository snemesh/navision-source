// SPDX-License-Identifier: FSL-1.1-ALv2
// Copyright (c) 2026 Sergey Nemesh <snemesh@gmail.com>
//! Asking a short-lived program something: `claude auth status`, Codex's
//! model list, `nova-mcp`'s tools. The program runs in a process group of
//! its own, its output is read on threads of its own, and the caller waits
//! no longer than the limit it gives: a program that hangs (a CLI waiting
//! on the network) is killed with all it started, reaped, and the caller
//! gets [`Error::TimedOut`] with how long it waited. Nothing polls.

use std::{
    fmt,
    io::{self, BufReader, Read, Write},
    os::unix::process::{CommandExt, ExitStatusExt},
    process::{Command, ExitStatus, Stdio},
    sync::mpsc,
    time::{Duration, Instant},
};

/// Output kept of each stream. Why: a probe asks for a status or a list
/// (`auth status` prints a few hundred bytes), and a program gone wrong
/// may print without end. What it cuts: what comes past it is read and
/// dropped, so the program never blocks on a full pipe; the caller parses
/// the start. Who sees it: nobody, unless a status ever grows a thousand
/// times, and then the caller's parse says so.
pub(crate) const OUTPUT_LIMIT: usize = 1024 * 1024;
/// The longest line taken from a program asked over JSON lines ([`ask`]).
/// Why and what it cuts: as [`OUTPUT_LIMIT`], for one line; a longer one is
/// skipped, and if it was the answer the caller hears the probe ended or
/// timed out, and says so in its log. Codex's model list is a few KB.
pub(crate) const LINE_LIMIT: usize = 16 * 1024 * 1024;

#[derive(Debug)]
pub enum Error {
    /// It could not be started.
    Start(io::Error),
    /// It did not answer within the limit: killed.
    TimedOut(Duration),
    /// It ended (or closed its output) without the answer.
    Ended,
}

impl fmt::Display for Error {
    fn fmt(&self, f: &mut fmt::Formatter<'_>) -> fmt::Result {
        match self {
            Error::Start(err) => write!(f, "cannot start: {err}"),
            Error::TimedOut(wait) => write!(f, "no answer in {:.1} s: killed", wait.as_secs_f32()),
            Error::Ended => f.write_str("ended without an answer"),
        }
    }
}

impl std::error::Error for Error {}

/// What a program that ran to its end said.
#[derive(Debug)]
pub struct Output {
    pub status: ExitStatus,
    pub stdout: Vec<u8>,
    pub stderr: Vec<u8>,
}

enum Heard {
    Stdout(Vec<u8>),
    Stderr(Vec<u8>),
    Line(String),
    /// The leader ended; it is reaped only when the run is dropped.
    Exit(io::Result<ExitStatus>),
    Reaped,
}

/// Run `command` with no input to its end, at most `wait`.
pub fn output(mut command: Command, wait: Duration) -> Result<Output, Error> {
    command.stdin(Stdio::null()).stdout(Stdio::piped()).stderr(Stdio::piped());
    let mut run = Run::start(command, None, false)?;
    let (mut stdout, mut stderr, mut status) = (None, None, None);
    loop {
        match run.next(wait)? {
            Heard::Stdout(b) => stdout = Some(b),
            Heard::Stderr(b) => stderr = Some(b),
            Heard::Exit(s) => status = Some(s.map_err(Error::Start)?),
            Heard::Line(_) | Heard::Reaped => {}
        }
        if let (Some(_), Some(_), Some(status)) = (&stdout, &stderr, status) {
            return Ok(Output { status, stdout: stdout.unwrap_or_default(), stderr: stderr.unwrap_or_default() });
        }
    }
}

/// Write `input` to `command` and wait at most `wait` for the first line
/// of its stdout `pick` takes; it is killed then. `close` closes its stdin
/// after `input` (a program that answers and then ends on EOF); otherwise
/// it stays open until the answer (one that would end before answering).
pub fn ask(mut command: Command, input: &[u8], close: bool, wait: Duration, mut pick: impl FnMut(&str) -> bool) -> Result<String, Error> {
    command.stdin(Stdio::piped()).stdout(Stdio::piped()).stderr(Stdio::null());
    let mut run = Run::start(command, Some(input), close)?;
    loop {
        match run.next(wait)? {
            Heard::Line(line) if pick(&line) => return Ok(line),
            Heard::Stdout(_) => return Err(Error::Ended),
            _ => {}
        }
    }
}

/// A probe under way: its group and what its threads heard.
struct Run {
    group: libc::pid_t,
    heard: mpsc::Receiver<Heard>,
    started: Instant,
    /// The leader ended. It stays unreaped until the run is dropped, so the
    /// group id is still its to signal.
    exited: bool,
    /// Output streams not yet at their end: after the leader ended, held by
    /// something it started.
    open: usize,
    /// Dropped with the run: the input thread lets go of its stdin.
    _done: mpsc::Sender<()>,
    /// Dropped with the run: the waiting thread reaps the leader.
    reap: Option<mpsc::Sender<()>>,
}

impl Run {
    fn start(mut command: Command, input: Option<&[u8]>, close: bool) -> Result<Run, Error> {
        // A group of its own: what it starts goes with it.
        let mut child = command.process_group(0).spawn().map_err(Error::Start)?;
        let group = child.id() as libc::pid_t;
        let (tx, heard) = mpsc::channel();
        let lines = input.is_some();
        let open = usize::from(child.stdout.is_some()) + usize::from(child.stderr.is_some());
        let mut threads = Vec::new();
        if let Some(out) = child.stdout.take() {
            let tx = tx.clone();
            threads.push(spawn("nova-probe-out", move || {
                if lines {
                    for line in crate::read::lines(BufReader::new(out), LINE_LIMIT) {
                        if let crate::read::Line::Text(line) = line {
                            if tx.send(Heard::Line(line)).is_err() {
                                return;
                            }
                        }
                    }
                    let _ = tx.send(Heard::Stdout(Vec::new()));
                } else {
                    let _ = tx.send(Heard::Stdout(read_some(out)));
                }
            }));
        }
        if let Some(err) = child.stderr.take() {
            let tx = tx.clone();
            threads.push(spawn("nova-probe-err", move || drop(tx.send(Heard::Stderr(read_some(err))))));
        }
        let (done, ended) = mpsc::channel::<()>();
        if let (Some(input), Some(mut stdin)) = (input.map(<[u8]>::to_vec), child.stdin.take()) {
            // Written here, so a program that does not read is not waited
            // for: the write fails once it is killed.
            threads.push(spawn("nova-probe-in", move || {
                if stdin.write_all(&input).is_err() {
                    return;
                }
                if !close {
                    // Open until the run ends.
                    let _ = ended.recv();
                }
            }));
        }
        let (reap, dropped) = mpsc::channel::<()>();
        threads.push(spawn("nova-probe-wait", move || {
            let _ = tx.send(Heard::Exit(exited(group)));
            // Until the run is dropped: reaped earlier, the group id could
            // become another program's while what it left is still to kill.
            let _ = dropped.recv();
            let _ = child.wait();
            let _ = tx.send(Heard::Reaped);
        }));
        let mut run = Run { group, heard, started: Instant::now(), exited: false, open, _done: done, reap: Some(reap) };
        if threads.iter().any(Result::is_err) {
            run.kill();
            return Err(Error::Start(io::Error::other("no thread to run it")));
        }
        Ok(run)
    }

    /// What its threads heard next, until `wait` from its start is over.
    fn next(&mut self, wait: Duration) -> Result<Heard, Error> {
        let left = wait.saturating_sub(self.started.elapsed());
        match self.heard.recv_timeout(left) {
            Ok(heard) => {
                match heard {
                    Heard::Exit(_) => self.exited = true,
                    Heard::Stdout(_) | Heard::Stderr(_) => self.open = self.open.saturating_sub(1),
                    Heard::Line(_) | Heard::Reaped => {}
                }
                Ok(heard)
            }
            Err(mpsc::RecvTimeoutError::Timeout) => Err(Error::TimedOut(wait)),
            Err(mpsc::RecvTimeoutError::Disconnected) => Err(Error::Ended),
        }
    }

    fn kill(&mut self) {
        // SAFETY: a signal to the group the probe leads; its leader is not
        // reaped before the run is dropped, so the group id is still its.
        unsafe { libc::kill(-self.group, libc::SIGKILL) };
    }
}

/// Waits for the leader of `group` to end without reaping it: its status.
fn exited(group: libc::pid_t) -> io::Result<ExitStatus> {
    // SAFETY: a zeroed siginfo_t is valid, and waitid fills it.
    let mut info: libc::siginfo_t = unsafe { std::mem::zeroed() };
    loop {
        // SAFETY: waitid on this process's own child, into `info`.
        if unsafe { libc::waitid(libc::P_PID, group as libc::id_t, &mut info, libc::WEXITED | libc::WNOWAIT) } == 0 {
            break;
        }
        let err = io::Error::last_os_error();
        if err.kind() != io::ErrorKind::Interrupted {
            return Err(err);
        }
    }
    // SAFETY: waitid filled `info` for a child that ended (SIGCHLD's fields).
    let status = unsafe { info.si_status() };
    // As wait(2) packs it: an exit code in the second byte, a signal in the first.
    Ok(ExitStatus::from_raw(match info.si_code {
        libc::CLD_EXITED => (status & 0xff) << 8,
        libc::CLD_DUMPED => (status & 0x7f) | 0x80,
        _ => status & 0x7f,
    }))
}

/// How long a killed probe is waited for to be reaped: SIGKILL ends it at
/// once unless the kernel holds it (a disk that does not answer); then the
/// waiting thread reaps it later and the caller does not wait for that.
/// Who sees it: nobody; the caller has its answer or its error already.
const REAP_WAIT: Duration = Duration::from_secs(1);

impl Drop for Run {
    /// Whatever it still runs is killed and, as a rule, reaped before the
    /// caller goes on. A leader that ended with its output at its end is
    /// only reaped: what it left running on purpose (a daemon) stays; one
    /// that ended while something it started still holds its output is
    /// given up on, and that goes too.
    fn drop(&mut self) {
        if !self.exited || self.open > 0 {
            self.kill();
        }
        self.reap = None;
        let deadline = Instant::now() + REAP_WAIT;
        // What is left of REAP_WAIT (its reason is at the constant).
        while let Ok(heard) = self.heard.recv_timeout(deadline.saturating_duration_since(Instant::now())) {
            if matches!(heard, Heard::Reaped) {
                return;
            }
        }
        tracing::debug!("a killed probe was not reaped in time; its thread reaps it later");
    }
}

fn spawn(name: &str, f: impl FnOnce() + Send + 'static) -> io::Result<std::thread::JoinHandle<()>> {
    std::thread::Builder::new().name(name.into()).spawn(f)
}

/// The stream to its end, keeping at most [`OUTPUT_LIMIT`] bytes.
fn read_some(stream: impl Read) -> Vec<u8> {
    let mut kept = Vec::new();
    let mut stream = stream;
    let _ = (&mut stream).take(OUTPUT_LIMIT as u64).read_to_end(&mut kept);
    // The rest is drained, so the program is not stuck writing it.
    let _ = io::copy(&mut stream, &mut io::sink());
    kept
}

#[cfg(test)]
mod tests {
    use super::*;
    use std::path::Path;

    fn sh(script: &str) -> Command {
        let mut c = Command::new("sh");
        c.args(["-c", script]);
        c
    }

    #[test]
    fn output_gives_both_streams_and_the_status() {
        let out = output(sh("echo out; echo err >&2; exit 3"), Duration::from_secs(30)).unwrap();
        assert_eq!((out.stdout.as_slice(), out.stderr.as_slice(), out.status.code()), (&b"out\n"[..], &b"err\n"[..], Some(3)));
        assert!(matches!(output(Command::new("/nonexistent/x"), Duration::from_secs(1)), Err(Error::Start(_))));
    }

    #[test]
    fn a_program_that_hangs_is_killed_with_what_it_started() {
        let dir = std::env::temp_dir().join(format!("nova-probe-{}", std::process::id()));
        std::fs::create_dir_all(&dir).unwrap();
        let pid = dir.join("pid");
        let started = Instant::now();
        let err = output(sh(&format!("sleep 60 & echo $! > {}; wait", pid.display())), Duration::from_millis(300)).unwrap_err();
        assert!(err.to_string().contains("no answer in 0.3 s"), "{err}");
        assert!(started.elapsed() < Duration::from_secs(5));
        std::thread::sleep(Duration::from_millis(100));
        let pid = std::fs::read_to_string(&pid).unwrap();
        assert!(!Path::new(&format!("/proc/{}", pid.trim())).exists(), "its child went with it");
        let _ = std::fs::remove_dir_all(dir);
    }

    /// Whether process `pid` ended within `wait`: told by the kernel (a
    /// pidfd turns readable), not looked for.
    fn ended(pid: libc::pid_t, wait: Duration) -> bool {
        // SAFETY: pidfd_open takes a pid and flags and gives a descriptor or -1.
        let fd = unsafe { libc::syscall(libc::SYS_pidfd_open, pid, 0) } as libc::c_int;
        if fd < 0 {
            return true; // no such process any more
        }
        let mut fds = libc::pollfd { fd, events: libc::POLLIN, revents: 0 };
        // SAFETY: one pollfd of this function's own; the descriptor is closed after.
        let ready = unsafe { libc::poll(&mut fds, 1, wait.as_millis() as libc::c_int) };
        // SAFETY: the descriptor opened above.
        unsafe { libc::close(fd) };
        ready > 0
    }

    /// #2529: the leader ends at once and leaves a child holding its stdout:
    /// the caller waited out the limit, was told «killed», and the child lived on.
    #[test]
    fn what_a_leader_left_holding_its_output_is_killed_too() {
        let dir = std::env::temp_dir().join(format!("nova-probe-left-{}", std::process::id()));
        std::fs::create_dir_all(&dir).unwrap();
        let pid = dir.join("pid");
        let err = output(sh(&format!("sleep 60 & echo $! > {}; exit 0", pid.display())), Duration::from_millis(300)).unwrap_err();
        assert!(matches!(err, Error::TimedOut(_)), "{err}");
        let pid = std::fs::read_to_string(&pid).unwrap();
        let left = !ended(pid.trim().parse().unwrap(), Duration::from_secs(5));
        if left {
            let _ = Command::new("kill").args(["-9", pid.trim()]).status();
        }
        let _ = std::fs::remove_dir_all(dir);
        assert!(!left, "«killed», but `sleep 60` (pid {}) it started still ran", pid.trim());
    }

    /// What a program leaves running with its output closed is its own business.
    #[test]
    fn a_program_that_ended_leaves_its_daemon_alone() {
        let dir = std::env::temp_dir().join(format!("nova-probe-daemon-{}", std::process::id()));
        std::fs::create_dir_all(&dir).unwrap();
        let pid = dir.join("pid");
        let out = output(sh(&format!("sleep 60 >/dev/null 2>&1 & echo $! > {}; exit 4", pid.display())), Duration::from_secs(30)).unwrap();
        assert_eq!(out.status.code(), Some(4));
        let pid = std::fs::read_to_string(&pid).unwrap();
        let stat = std::fs::read_to_string(format!("/proc/{}/stat", pid.trim())).unwrap_or_default();
        let _ = Command::new("kill").args(["-9", pid.trim()]).status();
        let _ = std::fs::remove_dir_all(dir);
        assert!(stat.contains(") S ") || stat.contains(") R "), "the daemon runs on: {stat:?}");
    }

    #[test]
    fn a_signal_is_told_as_the_status() {
        use std::os::unix::process::ExitStatusExt;
        let out = output(sh("kill -TERM $$"), Duration::from_secs(30)).unwrap();
        assert_eq!((out.status.code(), out.status.signal()), (None, Some(libc::SIGTERM)));
    }

    #[test]
    fn ask_takes_the_line_it_waits_for() {
        let script = "read a; echo noise; echo \"got $a\"; sleep 60";
        let started = Instant::now();
        assert_eq!(ask(sh(script), b"hi\n", false, Duration::from_secs(30), |l| l.starts_with("got")).unwrap(), "got hi");
        assert!(started.elapsed() < Duration::from_secs(5), "killed once it answered");
        assert!(matches!(ask(sh("cat >/dev/null; echo bye"), b"x\n", true, Duration::from_secs(30), |l| l == "never"), Err(Error::Ended)));
        assert!(matches!(ask(sh("sleep 60"), b"", false, Duration::from_millis(200), |_| true), Err(Error::TimedOut(_))));
    }
}
