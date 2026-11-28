// SPDX-License-Identifier: FSL-1.1-ALv2
// Copyright (c) 2026 Sergey Nemesh <snemesh@gmail.com>
//! The programs a skill's job runs (`git`, `curl`): each waits as long as
//! it lives — a clone of a big repository takes what it takes — and dies
//! when the job is cancelled («Отмена», the page closed) or the window
//! goes. Nothing here has a deadline of its own: what may hang for good
//! (a network gone quiet) is bounded by the program's own liveness option.

use std::io::Read;
use std::os::unix::process::CommandExt;
use std::process::{Command, Stdio};
use std::sync::atomic::{AtomicBool, Ordering};
use std::sync::{Arc, Mutex};

/// The most of a program's error output kept for the message; the rest is
/// read and dropped so the program never blocks on a full pipe.
const MOST_ERR: u64 = 16 << 10;

/// A job's «Отмена»: shared by the job's thread and the window.
#[derive(Clone, Default)]
pub struct Cancel(Arc<Inner>);

#[derive(Default)]
struct Inner {
    stop: AtomicBool,
    /// The process groups of the programs running now (a search runs
    /// several at once), each until it is reaped.
    groups: Mutex<Vec<i32>>,
}

impl Cancel {
    /// Stop the job: the programs running now are killed with their children.
    pub fn cancel(&self) {
        self.0.stop.store(true, Ordering::SeqCst);
        for group in self.0.groups.lock().unwrap_or_else(|e| e.into_inner()).iter() {
            // SAFETY: a plain system call; the group is not reaped yet (see `run`), so its id is still ours.
            unsafe { libc::kill(-group, libc::SIGKILL) };
        }
    }

    pub fn cancelled(&self) -> bool {
        self.0.stop.load(Ordering::SeqCst)
    }
}

/// What a program wrote and how it ended.
pub struct Ran {
    pub ok: bool,
    pub out: Vec<u8>,
    pub err: String,
}

/// Run `cmd` (its input `input`), in a process group of its own, until it
/// ends or `cancel` kills it; its output is read whole.
pub fn run(mut cmd: Command, input: &[u8], cancel: &Cancel) -> Result<Ran, String> {
    let name = cmd.get_program().to_string_lossy().into_owned();
    if cancel.cancelled() {
        return Err(super::words::cancelled().into());
    }
    cmd.stdin(Stdio::piped()).stdout(Stdio::piped()).stderr(Stdio::piped()).process_group(0);
    nova_child::bind_to_parent(&mut cmd, libc::SIGKILL);
    let mut child = cmd.spawn().map_err(|e| format!("{name}: {e}"))?;
    let pid = child.id() as i32;
    cancel.0.groups.lock().unwrap_or_else(|e| e.into_inner()).push(pid);
    // A cancel that came between the check above and now.
    if cancel.cancelled() {
        cancel.cancel();
    }
    let stdin = child.stdin.take();
    let input = input.to_vec();
    let feeder = std::thread::Builder::new().name("nova-brain-skill-in".into()).spawn(move || {
        if let Some(mut stdin) = stdin {
            let _ = std::io::Write::write_all(&mut stdin, &input);
        }
    });
    let stderr = child.stderr.take();
    let errs = std::thread::Builder::new().name("nova-brain-skill-err".into()).spawn(move || {
        let mut kept = Vec::new();
        if let Some(mut e) = stderr {
            let _ = (&mut e).take(MOST_ERR).read_to_end(&mut kept);
            let _ = std::io::copy(&mut e, &mut std::io::sink());
        }
        String::from_utf8_lossy(&kept).into_owned()
    });
    let mut out = Vec::new();
    if let Some(mut stdout) = child.stdout.take() {
        let _ = stdout.read_to_end(&mut out);
    }
    // Wait for it to end without reaping: until it is reaped its id is not
    // anybody else's, so a cancel meanwhile kills nothing but it.
    // SAFETY: `info` is plain data the call fills.
    let mut info: libc::siginfo_t = unsafe { std::mem::zeroed() };
    // SAFETY: waits on our own child; WNOWAIT leaves it to be reaped below.
    while unsafe { libc::waitid(libc::P_PID, pid as libc::id_t, &mut info, libc::WEXITED | libc::WNOWAIT) } != 0 {
        if std::io::Error::last_os_error().kind() != std::io::ErrorKind::Interrupted {
            break;
        }
    }
    cancel.0.groups.lock().unwrap_or_else(|e| e.into_inner()).retain(|g| *g != pid);
    let status = child.wait().map_err(|e| format!("{name}: {e}"))?;
    if let Ok(t) = feeder {
        let _ = t.join();
    }
    let err = errs.ok().and_then(|t| t.join().ok()).unwrap_or_default();
    if cancel.cancelled() {
        return Err(super::words::cancelled().into());
    }
    Ok(Ran { ok: status.success(), out, err })
}

/// The error a program said, on one line, without its name in front.
pub fn said(name: &str, ran: &Ran) -> String {
    let err = ran.err.trim();
    let last = err.lines().rev().find(|l| !l.trim().is_empty()).unwrap_or(err);
    let last = last.trim().trim_start_matches(&format!("{name}: ")).trim_start_matches("fatal: ");
    if last.is_empty() { format!("{name}: {}", super::words::failed()) } else { format!("{name}: {last}") }
}

#[cfg(test)]
mod tests {
    use super::*;

    #[test]
    fn a_program_runs_to_its_end_with_its_input() {
        let mut cmd = Command::new("sh");
        cmd.args(["-c", "cat; echo oops >&2; exit 3"]);
        let ran = run(cmd, b"hello", &Cancel::default()).unwrap();
        assert_eq!((ran.ok, ran.out.as_slice()), (false, &b"hello"[..]));
        assert_eq!(said("sh", &ran), "sh: oops");
    }

    #[test]
    fn a_cancel_kills_the_program_and_its_children() {
        // The program says it is up through a pipe of its own: the test waits for that word.
        let dir = std::env::temp_dir().join(format!("nova-brain-skill-run-{}", std::process::id()));
        let _ = std::fs::remove_dir_all(&dir);
        std::fs::create_dir_all(&dir).unwrap();
        let fifo = dir.join("up");
        let path = std::ffi::CString::new(fifo.to_string_lossy().as_bytes()).unwrap();
        // SAFETY: a NUL-terminated path that lives through the call.
        assert_eq!(unsafe { libc::mkfifo(path.as_ptr(), 0o600) }, 0);
        let (up_tx, up_rx) = std::sync::mpsc::channel();
        let reader = fifo.clone();
        std::thread::spawn(move || {
            let _ = up_tx.send(std::fs::read_to_string(reader).unwrap_or_default());
        });
        let cancel = Cancel::default();
        let c = cancel.clone();
        let t = std::thread::spawn(move || {
            let mut cmd = Command::new("sh");
            // A child of its own that would outlive a kill of `sh` alone.
            cmd.arg("-c").arg(format!("echo up > '{}'; sleep 600 & wait", fifo.display()));
            run(cmd, b"", &c)
        });
        // Far past a shell's start on a loaded machine: only a program that never ran reaches it.
        let up = up_rx.recv_timeout(std::time::Duration::from_secs(60)).expect("the program never started");
        assert_eq!(up.trim(), "up");
        cancel.cancel();
        assert!(t.join().unwrap().is_err(), "cancelled");
        let _ = std::fs::remove_dir_all(&dir);
    }
}
