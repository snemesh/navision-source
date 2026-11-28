// SPDX-License-Identifier: FSL-1.1-ALv2
// Copyright (c) 2026 Sergey Nemesh <snemesh@gmail.com>
//! The CLI's input: a thread of its own writes to its stdin, and senders
//! queue what is to be written without waiting. A CLI that stops reading
//! (hung, or a picture of megabytes it does not take) blocks only this
//! thread; the service's hub and the CLI's reader go on. This is the
//! deadlock `subprocess.communicate` exists to avoid (one side blocked on
//! a full stdin pipe while the other's stdout fills:
//! <https://docs.python.org/3/library/subprocess.html#subprocess.Popen.communicate>),
//! solved the way Go's `os/exec` does, with a goroutine per pipe.
//!
//! Work that goes before a message (a checkpoint of the files, which is
//! git reading the whole repository) is done on a second thread, the
//! messages' own: the messages keep their order and reach the CLI only
//! after their work, while an answer to the agent's question or a «Стоп»
//! sent meanwhile is written at once and does not wait for git.
//!
//! The queue is bounded by what it costs, bytes ([`QUEUE_BYTES`]): past
//! that the CLI counts as not reading, and the caller gets [`stuck`].

use crate::words::agents as w;
use std::{
    io::{self, Write},
    process::ChildStdin,
    sync::{
        atomic::{AtomicBool, AtomicUsize, Ordering},
        mpsc, Arc,
    },
};

/// Bytes queued for a CLI that has not taken them yet, at most.
///
/// - Why: both CLIs read their input all the time, also mid-turn (Claude
///   Code's stream-json queues a message for after the turn, Codex's
///   app-server is a JSON-RPC server), so bytes pile up only when a CLI
///   does not read at all — hung, or stopped (SIGSTOP). Without a bound each
///   message to it would stay in the service's memory for good.
/// - What it cuts: the next message to such a CLI, and only while what
///   waits is over this much; one write bigger than this (a message with
///   many screenshots in base64) still goes when nothing else waits, so no
///   message is too big by itself.
/// - Under load: a CLI that is merely slow takes its input in turn; a long
///   turn of hours keeps reading, and the bound is never met.
/// - Who sees it: the user, in the chat, as [`stuck`]'s text, which says to
///   stop the agent («Стоп») or close the chat; nothing is journaled.
pub const QUEUE_BYTES: usize = 64 * 1024 * 1024;

enum Job {
    /// Lines, each written with its newline.
    Write(Vec<String>),
    /// Close the CLI's input once what came before is written.
    Close,
}

/// Where writes to the CLI go; clones share the queue.
#[derive(Clone)]
pub struct Input {
    tx: mpsc::Sender<Job>,
    /// The messages with work before them, done in order on their thread.
    after: mpsc::Sender<After>,
    shared: Arc<Shared>,
}

/// Work, the lines written once it is done, and their bytes (counted as
/// queued from the moment they were sent).
type After = (Box<dyn FnOnce() + Send>, Vec<String>, usize);

#[derive(Default)]
struct Shared {
    /// Bytes queued and not yet written.
    queued: AtomicUsize,
    /// The input is closed or the CLI took a write no more.
    closed: AtomicBool,
}

/// Why a write was refused: the CLI does not read what it was sent.
pub fn stuck() -> io::Error {
    io::Error::new(io::ErrorKind::WouldBlock, w::not_reading())
}

fn closed() -> io::Error {
    io::Error::new(io::ErrorKind::BrokenPipe, "the session is closed")
}

impl Input {
    /// Write to `stdin` from a thread of its own, until the input is
    /// closed, a write fails (the CLI is gone) or every sender is dropped.
    pub fn start(stdin: ChildStdin) -> io::Result<Input> {
        let (tx, rx) = mpsc::channel::<Job>();
        let shared = Arc::new(Shared::default());
        let writer = shared.clone();
        std::thread::Builder::new().name("nova-agent-input".into()).spawn(move || {
            // Lines and their newlines go out together; a line bigger than
            // the buffer is written straight from where it is.
            let mut stdin = io::BufWriter::new(stdin);
            for job in rx {
                let lines = match job {
                    Job::Write(lines) => lines,
                    Job::Close => break,
                };
                let len = size(&lines);
                let ok = lines.iter().try_for_each(|l| stdin.write_all(l.as_bytes()).and_then(|()| stdin.write_all(b"\n"))).and_then(|()| stdin.flush()).is_ok();
                writer.queued.fetch_sub(len, Ordering::AcqRel);
                if !ok {
                    break;
                }
            }
            writer.closed.store(true, Ordering::Release);
        })?;
        let (after, messages) = mpsc::channel::<After>();
        let (to_writer, waiting) = (tx.clone(), shared.clone());
        std::thread::Builder::new().name("nova-agent-messages".into()).spawn(move || {
            for (work, lines, len) in messages {
                work();
                if lines.is_empty() {
                    continue;
                }
                if waiting.closed.load(Ordering::Acquire) || to_writer.send(Job::Write(lines)).is_err() {
                    waiting.queued.fetch_sub(len, Ordering::AcqRel);
                }
            }
        })?;
        Ok(Input { tx, after, shared })
    }

    /// Whether a write may go now: the input is open and the CLI is not
    /// over [`QUEUE_BYTES`] behind. Asked before the protocol is told
    /// anything, so a refused answer or message leaves its state as it was.
    pub fn ready(&self) -> io::Result<()> {
        if self.is_closed() {
            return Err(closed());
        }
        if self.shared.queued.load(Ordering::Acquire) >= QUEUE_BYTES {
            return Err(stuck());
        }
        Ok(())
    }

    /// Queue `lines`, each with its newline, as one write. Never waits.
    pub fn send(&self, lines: Vec<String>) -> io::Result<()> {
        if lines.is_empty() {
            return Ok(());
        }
        let len = self.count(&lines)?;
        if self.tx.send(Job::Write(lines)).is_err() {
            self.shared.queued.fetch_sub(len, Ordering::AcqRel);
            return Err(closed());
        }
        Ok(())
    }

    /// Count `lines` as queued, unless the input is closed or the CLI is
    /// too far behind. Returns their bytes.
    fn count(&self, lines: &[String]) -> io::Result<usize> {
        if self.is_closed() {
            return Err(closed());
        }
        let len = size(lines);
        let before = self.shared.queued.fetch_add(len, Ordering::AcqRel);
        if before > 0 && before + len > QUEUE_BYTES {
            self.shared.queued.fetch_sub(len, Ordering::AcqRel);
            return Err(stuck());
        }
        Ok(len)
    }

    /// Do `work`, then write `lines`: the CLI gets them only after it, and
    /// no caller waits for it. Messages sent this way keep their order (one
    /// thread does their work in turn); what is sent with [`Input::send`]
    /// meanwhile, an answer or a stop, is written without waiting for the
    /// work. Refused as [`Input::send`] refuses, at once.
    pub fn send_after(&self, work: Box<dyn FnOnce() + Send>, lines: Vec<String>) -> io::Result<()> {
        let len = self.count(&lines)?;
        if self.after.send((work, lines, len)).is_err() {
            self.shared.queued.fetch_sub(len, Ordering::AcqRel);
            return Err(closed());
        }
        Ok(())
    }

    /// Close the CLI's input after what is queued: it finishes and exits.
    /// A CLI that does not read gets it only after what waits; the session
    /// stops its group meanwhile ([`fn@super::stop`]).
    pub fn close(&self) {
        self.shared.closed.store(true, Ordering::Release);
        let _ = self.tx.send(Job::Close);
    }

    pub fn is_closed(&self) -> bool {
        self.shared.closed.load(Ordering::Acquire)
    }
}

/// Bytes `lines` take with their newlines.
fn size(lines: &[String]) -> usize {
    lines.iter().map(|l| l.len() + 1).sum()
}

#[cfg(test)]
mod tests {
    use super::*;
    use std::{
        io::Read,
        os::unix::process::CommandExt,
        process::{Command, Stdio},
        time::{Duration, Instant},
    };

    fn spawn(script: &str) -> std::process::Child {
        Command::new("sh").args(["-c", script]).stdin(Stdio::piped()).stdout(Stdio::piped()).process_group(0).spawn().unwrap()
    }

    #[test]
    fn lines_reach_the_cli_in_order_and_close_ends_its_input() {
        let mut child = spawn("cat");
        let input = Input::start(child.stdin.take().unwrap()).unwrap();
        input.send(vec!["a".into(), "b".into()]).unwrap();
        input.send(vec!["c".into()]).unwrap();
        input.close();
        assert_eq!(input.send(vec!["late".into()]).unwrap_err().kind(), io::ErrorKind::BrokenPipe);
        let mut out = String::new();
        child.stdout.take().unwrap().read_to_string(&mut out).unwrap();
        assert_eq!(out, "a\nb\nc\n", "cat ended: its input was closed");
        child.wait().unwrap();
    }

    #[test]
    fn an_answer_does_not_wait_for_the_work_before_a_message() {
        let mut child = spawn("cat");
        let input = Input::start(child.stdin.take().unwrap()).unwrap();
        // The first message's checkpoint takes as long as the test lets it.
        let (done, wait) = mpsc::channel::<()>();
        let slow = Box::new(move || {
            let _ = wait.recv_timeout(Duration::from_secs(10));
        });
        input.send_after(slow, vec!["first".into()]).unwrap();
        input.send_after(Box::new(|| {}), vec!["second".into()]).unwrap();
        input.send(vec!["answer".into()]).unwrap();
        let mut out = child.stdout.take().unwrap();
        let mut got = [0u8; 7];
        out.read_exact(&mut got).unwrap();
        assert_eq!(&got, b"answer\n", "written while the work still goes");
        done.send(()).unwrap();
        let mut rest = [0u8; 13];
        out.read_exact(&mut rest).unwrap();
        assert_eq!(&rest, b"first\nsecond\n", "the messages after their work, in the order sent");
        input.close();
        child.wait().unwrap();
    }

    #[test]
    fn a_cli_that_does_not_read_never_holds_the_sender_up() {
        // A CLI that never reads its input.
        let mut child = spawn("exec sleep 30");
        let input = Input::start(child.stdin.take().unwrap()).unwrap();
        let picture = "x".repeat(8 * 1024 * 1024);
        let started = Instant::now();
        let mut refused = None;
        for n in 0..64 {
            if let Err(err) = input.send(vec![picture.clone()]) {
                refused = Some((n, err));
                break;
            }
        }
        assert!(started.elapsed() < Duration::from_secs(2), "no send waited: {:?}", started.elapsed());
        let (n, err) = refused.expect("the queue said no");
        assert!((7..=10).contains(&n), "about {QUEUE_BYTES} bytes queued before it said no: {n} writes");
        assert_eq!(err.kind(), io::ErrorKind::WouldBlock);
        assert!(err.to_string().contains("не читает"), "{err}");
        let _ = child.kill();
        let _ = child.wait();
        // Its writer sees the broken pipe and lets go.
        let deadline = Instant::now() + Duration::from_secs(5);
        while !input.is_closed() && Instant::now() < deadline {
            std::thread::sleep(Duration::from_millis(10));
        }
        assert_eq!(input.send(vec!["x".into()]).unwrap_err().kind(), io::ErrorKind::BrokenPipe, "a gone CLI is told apart from a stuck one");
    }

    #[test]
    fn many_small_writes_are_bounded_by_their_bytes() {
        let mut child = spawn("exec sleep 30");
        let input = Input::start(child.stdin.take().unwrap()).unwrap();
        let line = "y".repeat(64 * 1024 - 1);
        // The pipe takes 64 KiB and the writer holds one more write.
        let sent = (0..2 * QUEUE_BYTES / line.len()).take_while(|_| input.send(vec![line.clone()]).is_ok()).count();
        let expected = QUEUE_BYTES / (line.len() + 1);
        assert!((expected..expected + 4).contains(&sent), "{sent} writes before it said no, {expected} expected");
        let _ = child.kill();
        let _ = child.wait();
    }
}
