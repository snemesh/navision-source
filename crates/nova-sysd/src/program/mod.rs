// SPDX-License-Identifier: FSL-1.1-ALv2
// Copyright (c) 2026 Sergey Nemesh <snemesh@gmail.com>
//! Programs the sources run (`wpctl`, `ddcutil`, `pw-dump`): a command with
//! a deadline, a command whose lines stream out, and a monitor whose output
//! its source watches ([`monitor`]). All die with the service.

mod monitor;

pub use monitor::{Backoff, Monitor};

use std::{
    io::{self, Read},
    process::{Command, Stdio},
    sync::mpsc,
    thread::{self, JoinHandle},
    time::Duration,
};

/// A command that takes longer than this is given up (a hung PipeWire, a
/// monitor that does not answer DDC). One that may take longer while it
/// works says so with [`run_within`].
const DEADLINE: Duration = Duration::from_secs(4);

fn command(program: &str, args: &[&str]) -> Command {
    let mut command = Command::new(program);
    command.args(args).stdin(Stdio::null()).stdout(Stdio::piped()).stderr(Stdio::piped());
    // Gone with the thread that started it, which lives as long as the service.
    nova_child::bind_to_parent(&mut command, libc::SIGTERM);
    command
}

/// Runs a command to its end; its output, or why it failed.
pub fn run(program: &str, args: &[&str]) -> Result<String, String> {
    run_within(program, args, DEADLINE)
}

/// [`run`] with a deadline of its own; past it the command is killed.
pub fn run_within(program: &str, args: &[&str], deadline: Duration) -> Result<String, String> {
    let mut child = command(program, args).spawn().map_err(|e| format!("{program}: {e}"))?;
    let (stdout, stderr) = (child.stdout.take(), child.stderr.take());
    let (done, finished) = mpsc::channel();
    // Both pipes are read at once: a program that fills one while the other
    // is read would wait for the deadline.
    let reader = drain(format!("{program} stderr"), stderr).and_then(|err| {
        thread::Builder::new().name(program.into()).spawn(move || {
            let out = read_all(stdout);
            let err = err.join().unwrap_or_default();
            let _ = done.send((out, err));
        })
    });
    if let Err(e) = reader {
        let _ = child.kill();
        let _ = child.wait();
        return Err(format!("{program}: {e}"));
    }
    let Ok((out, err)) = finished.recv_timeout(deadline) else {
        let _ = child.kill();
        let _ = child.wait();
        return Err(format!("{program}: no answer in {} s, stopped", deadline.as_secs()));
    };
    let status = child.wait().map_err(|e| format!("{program}: {e}"))?;
    if status.success() {
        Ok(out)
    } else {
        let why = err.lines().chain(out.lines()).find(|l| !l.trim().is_empty()).unwrap_or("").trim().to_owned();
        Err(if why.is_empty() { format!("{program}: {status}") } else { format!("{program}: {why}") })
    }
}

/// Runs `argv` to its end however long it takes (a removal waits for the
/// user's password), handing each line it prints to `line`; why it failed,
/// from what it said on stderr.
pub fn stream(argv: &[String], mut line: impl FnMut(&str)) -> Result<(), String> {
    let (program, args) = argv.split_first().ok_or("nothing to run")?;
    let mut child = command(program, &[]).args(args).spawn().map_err(|e| format!("{program}: {e}"))?;
    let (stdout, stderr) = (child.stdout.take(), child.stderr.take());
    let reader = match drain(format!("{program} stderr"), stderr) {
        Ok(reader) => reader,
        Err(e) => {
            let _ = child.kill();
            let _ = child.wait();
            return Err(format!("{program}: {e}"));
        }
    };
    if let Some(out) = stdout {
        for l in io::BufRead::lines(io::BufReader::new(out)).map_while(Result::ok) {
            line(&l);
        }
    }
    let status = child.wait().map_err(|e| format!("{program}: {e}"))?;
    let err = reader.join().unwrap_or_default();
    if status.success() {
        return Ok(());
    }
    // apt's own reason (`E: …`) over its warnings, else the last word.
    let lines: Vec<&str> = err.lines().map(str::trim).filter(|l| !l.is_empty()).collect();
    let why = lines.iter().find(|l| l.starts_with("E: ")).or(lines.last()).copied().unwrap_or("");
    Err(if why.is_empty() { format!("{program}: {status}") } else { why.to_owned() })
}

/// All of `pipe`, read on a thread of its own to its end.
fn drain(name: String, pipe: Option<impl Read + Send + 'static>) -> io::Result<JoinHandle<String>> {
    thread::Builder::new().name(name).spawn(move || read_all(pipe))
}

/// All of `pipe` as text; bytes that are no UTF-8 do not stop the reading.
fn read_all(pipe: Option<impl Read>) -> String {
    let mut bytes = Vec::new();
    if let Some(mut pipe) = pipe {
        let _ = pipe.read_to_end(&mut bytes);
    }
    String::from_utf8_lossy(&bytes).into_owned()
}

#[cfg(test)]
mod tests {
    use super::*;

    #[test]
    fn output_or_the_reason_it_failed() {
        assert_eq!(run("sh", &["-c", "echo Volume: 0.40"]).unwrap(), "Volume: 0.40\n");
        assert_eq!(run("sh", &["-c", "echo 'Translate ID error' >&2; exit 1"]).unwrap_err(), "sh: Translate ID error");
        assert!(run("/nonexistent/wpctl", &[]).is_err());
    }

    #[test]
    fn a_program_that_says_much_on_stderr_is_not_held_up() {
        let start = std::time::Instant::now();
        let out = run("sh", &["-c", "head -c 200000 /dev/zero | tr '\\0' x >&2; echo done"]);
        assert_eq!(out.unwrap(), "done\n");
        assert!(start.elapsed() < DEADLINE / 2, "{:?}", start.elapsed());
        let failed = run("sh", &["-c", "head -c 200000 /dev/zero | tr '\\0' x; echo why >&2; exit 3"]).unwrap_err();
        assert_eq!(failed, "sh: why");
    }

    #[test]
    fn stderr_that_is_no_utf8_is_still_read() {
        assert_eq!(run("sh", &["-c", "printf '\\377\\376 bad\\n' >&2; exit 1"]).unwrap_err(), "sh: \u{fffd}\u{fffd} bad");
    }

    #[test]
    fn a_stream_hands_over_every_line_and_the_reason_it_failed() {
        let argv = |s: &str| vec!["sh".to_string(), "-c".into(), s.into()];
        let mut lines = Vec::new();
        assert_eq!(stream(&argv("echo a; echo b"), |l| lines.push(l.to_owned())), Ok(()));
        assert_eq!(lines, ["a", "b"]);
        let failed = stream(&argv("echo 'W: old' >&2; echo 'E: Unable to locate package x' >&2; echo 'W: more' >&2; exit 100"), |_| {});
        assert_eq!(failed, Err("E: Unable to locate package x".into()));
        assert_eq!(stream(&argv("echo 'nova-sudo: отказано' >&2; exit 1"), |_| {}), Err("nova-sudo: отказано".into()));
    }
}
