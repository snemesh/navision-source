// SPDX-License-Identifier: FSL-1.1-ALv2
// Copyright (c) 2026 Sergey Nemesh <snemesh@gmail.com>
//! Running a short external command with a deadline: its stdout, read on a
//! thread of its own, and its end; past the deadline the command and
//! everything it started (its own process group) are killed. Blocking, so
//! callers run it off threads that must answer.

use std::{
    io::{self, Read},
    os::unix::process::CommandExt,
    process::{Command, Stdio},
    sync::mpsc,
    time::Duration,
};

/// Why a command gave no output.
#[derive(Debug)]
pub enum Waited {
    /// It could not be started (or no thread could read it).
    Spawn(io::Error),
    /// It did not end within the deadline, and was killed.
    TooLong,
}

/// Run `command` (its stdout piped, in a process group of its own) and take
/// its stdout, killing the group if it has not ended in `wait`. Returns
/// whether it succeeded, and what it printed.
pub fn output_within(command: &mut Command, wait: Duration) -> Result<(bool, Vec<u8>), Waited> {
    let mut child = command.stdout(Stdio::piped()).process_group(0).spawn().map_err(Waited::Spawn)?;
    let pid = child.id();
    let stdout = child.stdout.take();
    let (tx, rx) = mpsc::channel();
    // Reads until the pipe closes, then waits for the end without reaping:
    // until the reap below the pid (and so its group) is still the
    // command's own, so a kill after the deadline never hits another.
    let reader = std::thread::Builder::new().name("output-within".into()).spawn(move || {
        let mut bytes = Vec::new();
        if let Some(mut out) = stdout {
            let _ = out.read_to_end(&mut bytes);
        }
        let _ = wait_unreaped(pid);
        let _ = tx.send(bytes);
    });
    if let Err(err) = reader {
        kill_group(pid);
        let _ = child.wait();
        return Err(Waited::Spawn(err));
    }
    match rx.recv_timeout(wait) {
        Ok(bytes) => {
            let status = child.wait().map_err(Waited::Spawn)?;
            Ok((status.success(), bytes))
        }
        Err(_) => {
            kill_group(pid);
            let _ = child.wait();
            Err(Waited::TooLong)
        }
    }
}

/// What `command` prints when it succeeds within `wait`, else nothing.
pub fn stdout_within(command: &mut Command, wait: Duration) -> Option<String> {
    match output_within(command, wait) {
        Ok((true, out)) => Some(String::from_utf8_lossy(&out).into_owned()),
        Ok((false, _)) => None,
        Err(Waited::Spawn(err)) => {
            tracing::debug!(%err, program = ?command.get_program(), "cannot run");
            None
        }
        Err(Waited::TooLong) => {
            tracing::warn!(program = ?command.get_program(), secs = wait.as_secs_f32(), "did not end in time: killed");
            None
        }
    }
}

/// `git` that never asks for a password and never pages: for reading a
/// repository's state.
pub fn git() -> Command {
    let mut git = Command::new("git");
    git.env("GIT_TERMINAL_PROMPT", "0").env("GIT_PAGER", "cat").env("PAGER", "cat").arg("--no-pager").stdin(Stdio::null()).stderr(Stdio::null());
    git
}

/// SIGKILL to process group `pid`, still unreaped.
fn kill_group(pid: u32) {
    // SAFETY: a signal to the command's own process group (its leader is
    // not reaped yet, so the group id is still its).
    unsafe { libc::kill(-(pid as libc::pid_t), libc::SIGKILL) };
}

/// Waits for process `pid` to end and leaves it to be reaped.
fn wait_unreaped(pid: u32) -> io::Result<()> {
    loop {
        // SAFETY: waitid fills `info`, a plain struct of this frame.
        let mut info: libc::siginfo_t = unsafe { std::mem::zeroed() };
        if unsafe { libc::waitid(libc::P_PID, pid as libc::id_t, &mut info, libc::WEXITED | libc::WNOWAIT) } == 0 {
            return Ok(());
        }
        let e = io::Error::last_os_error();
        if e.kind() != io::ErrorKind::Interrupted {
            return Err(e);
        }
    }
}

#[cfg(test)]
mod tests {
    use super::*;
    use std::time::Instant;

    #[test]
    fn a_command_that_takes_too_long_is_killed_with_what_it_started() {
        let started = Instant::now();
        // The child keeps stdout open in the background: only killing the
        // group ends it.
        let mut sh = Command::new("sh");
        sh.args(["-c", "sleep 30 & echo $!; wait"]);
        assert!(matches!(output_within(&mut sh, Duration::from_millis(200)), Err(Waited::TooLong)));
        assert!(started.elapsed() < Duration::from_secs(10), "killed, not waited for");
        let mut echo = Command::new("echo");
        echo.arg("sk-1");
        let Ok((true, out)) = output_within(&mut echo, Duration::from_secs(10)) else { panic!() };
        assert_eq!(out, b"sk-1\n");
        assert_eq!(stdout_within(Command::new("false").arg("x"), Duration::from_secs(10)), None, "a failure says nothing");
        assert!(matches!(output_within(&mut Command::new("/no/such/program"), Duration::from_secs(1)), Err(Waited::Spawn(_))));
    }

    #[test]
    fn a_background_child_of_a_killed_command_goes_too() {
        let file = std::env::temp_dir().join(format!("nova-run-{}", std::process::id()));
        let _ = std::fs::remove_file(&file);
        // The background sleep's pid goes to the file, then the command hangs.
        let mut sh = Command::new("sh");
        sh.args(["-c", "sleep 30 & echo $! > \"$1\"; wait", "sh"]).arg(&file);
        assert!(matches!(output_within(&mut sh, Duration::from_millis(300)), Err(Waited::TooLong)));
        let pid: i32 = std::fs::read_to_string(&file).unwrap().trim().parse().unwrap();
        let _ = std::fs::remove_file(&file);
        let deadline = Instant::now() + Duration::from_secs(10);
        // SAFETY: signal 0 only asks whether the process is there.
        while unsafe { libc::kill(pid, 0) } == 0 && !zombie(pid) {
            assert!(Instant::now() < deadline, "the background sleep {pid} outlived its group");
            std::thread::sleep(Duration::from_millis(5));
        }
    }

    fn zombie(pid: i32) -> bool {
        std::fs::read_to_string(format!("/proc/{pid}/stat")).map_or(true, |s| s.rsplit(')').next().is_some_and(|r| r.trim_start().starts_with('Z')))
    }

    #[test]
    fn git_reads_without_prompting() {
        let git = git();
        let envs: Vec<_> = git.get_envs().collect();
        assert!(envs.iter().any(|(k, v)| *k == "GIT_TERMINAL_PROMPT" && *v == Some("0".as_ref())));
        assert_eq!(git.get_args().next(), Some("--no-pager".as_ref()));
    }
}
