// SPDX-License-Identifier: FSL-1.1-ALv2
// Copyright (c) 2026 Sergey Nemesh <snemesh@gmail.com>
//! A service process of the compositor, the way `nova-voxd` and `nova-sysd`
//! run: started as a child when something needs it, spoken to in JSON lines
//! over its stdin and stdout, killed with NovaOS. Nothing here blocks the
//! caller: requests go out through a writer thread over a bounded queue,
//! and the child's stdout is a non-blocking pipe for the caller's event
//! loop to watch. [`Link`] is the client's end built on it.
//!
//! Beside it, what every NovaOS service needs around a child or a socket:
//! [`probe`] asks a short-lived program with a time limit, [`read`] takes
//! lines with a limit on their length, [`accept`] serves a socket without
//! spinning on errors, [`fds`] tells the log when descriptors run short.

pub mod accept;
pub mod fds;
mod link;
pub mod probe;
pub mod read;
mod restarts;

pub use link::{Link, Lost, Protocol, Pump, StartError, Started, Watch};
pub use restarts::{Restarts, CRASH_WINDOW};

use serde::Serialize;
use std::{
    ffi::OsString,
    fs::File,
    io::{self, Write},
    os::{fd::{AsRawFd, BorrowedFd, FromRawFd, OwnedFd}, unix::process::CommandExt},
    path::PathBuf,
    process::{Child, Command, Stdio},
    sync::{
        atomic::{AtomicBool, Ordering},
        mpsc,
    },
};

/// Requests queued for a service before it counts as stuck: past this it
/// has not read for a long while, and more lines would only pile up in
/// memory. Its stdin pipe holds 64 KiB on top.
pub const QUEUE: usize = 1024;

/// How to run a service.
#[derive(Clone, Debug, PartialEq)]
pub struct Program {
    pub path: PathBuf,
    pub args: Vec<OsString>,
}

impl Program {
    /// `name` next to the running program (the build tree, or the installed
    /// release's `current`: [`nova_launch::beside`]), else whatever `PATH` has.
    pub fn find(name: &str) -> Self {
        Self { path: nova_launch::sibling(name), args: Vec::new() }
    }

    pub fn arg(mut self, arg: impl Into<OsString>) -> Self {
        self.args.push(arg.into());
        self
    }
}

/// A running service: its process, where requests go and where its lines come from.
pub struct Service {
    /// Its name in the log.
    name: &'static str,
    child: Option<Child>,
    requests: mpsc::SyncSender<Vec<u8>>,
    /// The queue was full at the last send: logged once per run.
    stuck: AtomicBool,
    /// Went away on its own or was given up: worth a warning when reaped.
    pub failed: bool,
}

impl Service {
    /// Starts `program`; returns the service and its stdout, non-blocking.
    pub fn spawn(name: &'static str, program: &Program) -> io::Result<(Self, File)> {
        Self::spawn_passing(name, program, &[])
    }

    /// [`Service::spawn`], the service getting `files` as its descriptors
    /// 3, 4, …: what a pipe cannot carry (the GPU buffers a recording's
    /// encoder reads).
    pub(crate) fn spawn_passing(name: &'static str, program: &Program, files: &[BorrowedFd<'_>]) -> io::Result<(Self, File)> {
        let mut command = Command::new(&program.path);
        command.args(&program.args).stdin(Stdio::piped()).stdout(Stdio::piped()).stderr(Stdio::inherit());
        // The service must not outlive NovaOS, even a killed one; stdin EOF
        // covers the rest.
        bind_to_parent(&mut command, libc::SIGKILL);
        // Copies above every number they go to, so that putting one in
        // place never closes another's source; closed here once it started.
        let high: Vec<OwnedFd> = files.iter().map(|f| f.try_clone_to_owned().and_then(|f| above(&f, PASSED_FROM))).collect::<io::Result<_>>()?;
        let raw: Vec<libc::c_int> = high.iter().map(AsRawFd::as_raw_fd).collect();
        if !raw.is_empty() {
            // SAFETY: only dup2, async-signal-safe, between fork and exec.
            unsafe {
                command.pre_exec(move || {
                    for (i, fd) in raw.iter().enumerate() {
                        if libc::dup2(*fd, 3 + i as libc::c_int) < 0 {
                            return Err(io::Error::last_os_error());
                        }
                    }
                    Ok(())
                });
            }
        }
        let spawned = command.spawn();
        drop(high);
        let mut child = spawned?;
        let (Some(stdin), Some(stdout)) = (child.stdin.take(), child.stdout.take()) else {
            reap(name, child, false);
            return Err(io::Error::other(format!("no pipes to {name}")));
        };
        let lines = File::from(OwnedFd::from(stdout));
        if let Err(err) = set_nonblocking(&lines) {
            reap(name, child, false);
            return Err(err);
        }
        let (requests, outbox) = mpsc::sync_channel::<Vec<u8>>(QUEUE);
        let writer = std::thread::Builder::new().name(format!("{name}-requests")).spawn(move || {
            let mut stdin = stdin;
            // Blocks only this thread when the service stops reading; ends when
            // the service lets go of the sender or the child is gone.
            for line in outbox {
                if stdin.write_all(&line).is_err() {
                    break;
                }
            }
        });
        if let Err(err) = writer {
            reap(name, child, false);
            return Err(err);
        }
        Ok((Self { name, child: Some(child), requests, stuck: AtomicBool::new(false), failed: false }, lines))
    }

    /// Queues one JSON line without waiting; false when the service no
    /// longer reads: it is gone, or [`QUEUE`] lines wait unread (this one
    /// is dropped then, and the caller treats the service as lost).
    pub fn send(&self, value: &impl Serialize) -> bool {
        match self.requests.try_send(encode(value)) {
            Ok(()) => {
                self.stuck.store(false, Ordering::Relaxed);
                true
            }
            Err(mpsc::TrySendError::Full(_)) => {
                if !self.stuck.swap(true, Ordering::Relaxed) {
                    tracing::warn!(queued = QUEUE, "{} reads no requests; dropping them", self.name);
                }
                false
            }
            Err(mpsc::TrySendError::Disconnected(_)) => false,
        }
    }

    pub fn pid(&self) -> Option<u32> {
        self.child.as_ref().map(Child::id)
    }
}

impl Drop for Service {
    fn drop(&mut self) {
        if let Some(child) = self.child.take() {
            reap(self.name, child, self.failed);
        }
    }
}

/// Ties the program `command` starts to this process: `signal` reaches it
/// when the thread that started it ends (with the process, or a worker
/// thread), and it never runs at all if that happened before it started.
/// Descriptors this process holds without close-on-exec (the GPU, input
/// devices) stay out of it; on older kernels, as far as they allow.
#[cfg(target_os = "linux")]
pub fn bind_to_parent(command: &mut Command, signal: libc::c_int) {
    let parent = std::process::id() as libc::pid_t;
    // SAFETY: only async-signal-safe system calls run between fork and exec.
    unsafe {
        command.pre_exec(move || {
            if libc::prctl(libc::PR_SET_PDEATHSIG, signal, 0, 0, 0) != 0 {
                return Err(io::Error::last_os_error());
            }
            if libc::getppid() != parent {
                libc::_exit(1);
            }
            libc::close_range(3, libc::c_uint::MAX, libc::CLOSE_RANGE_CLOEXEC as libc::c_int);
            Ok(())
        });
    }
}

/// Outside Linux nothing ties a child to its parent: the crate builds on
/// macOS only for the types the Remote Navision client shares, which start
/// no services there.
#[cfg(not(target_os = "linux"))]
pub fn bind_to_parent(_command: &mut Command, _signal: libc::c_int) {}

/// Kills the service (harmless if it already exited) and collects its exit
/// status off the caller's thread.
fn reap(name: &'static str, mut child: Child, failed: bool) {
    let _ = child.kill();
    let reaper = std::thread::Builder::new().name(format!("{name}-reap")).spawn(move || match child.wait() {
        Ok(status) if failed => tracing::warn!(%status, "{name} ended"),
        Ok(status) => tracing::debug!(%status, "{name} stopped"),
        Err(err) => tracing::warn!(%err, "cannot collect {name}"),
    });
    if let Err(err) = reaper {
        tracing::warn!(%err, "cannot collect {name}");
    }
}

/// Descriptors passed to a service are copied to numbers from this one
/// first: far above the few a service gets.
const PASSED_FROM: libc::c_int = 1000;

/// A close-on-exec copy of `fd` numbered `from` or more.
fn above(fd: &OwnedFd, from: libc::c_int) -> io::Result<OwnedFd> {
    // SAFETY: fcntl duplicates a descriptor this function borrows; the new
    // one is owned by the result.
    let raw = unsafe { libc::fcntl(fd.as_raw_fd(), libc::F_DUPFD_CLOEXEC, from) };
    if raw < 0 {
        return Err(io::Error::last_os_error());
    }
    // SAFETY: `raw` was just made and nothing else owns it.
    Ok(unsafe { OwnedFd::from_raw_fd(raw) })
}

fn set_nonblocking(file: &File) -> io::Result<()> {
    let fd = file.as_raw_fd();
    // SAFETY: plain fcntl on a descriptor this function borrows.
    let flags = unsafe { libc::fcntl(fd, libc::F_GETFL) };
    if flags < 0 || unsafe { libc::fcntl(fd, libc::F_SETFL, flags | libc::O_NONBLOCK) } < 0 {
        return Err(io::Error::last_os_error());
    }
    Ok(())
}

/// The service's side: the protocol gets private, close-on-exec copies of
/// stdin and stdout, and descriptors 0 and 1 then point at /dev/null and
/// stderr, so neither a stray print nor a child program that inherits them
/// can corrupt the protocol or keep its pipes open after the service is gone.
pub fn take_stdio() -> io::Result<(File, File)> {
    use std::os::fd::AsFd;
    let input = io::stdin().as_fd().try_clone_to_owned()?;
    let output = io::stdout().as_fd().try_clone_to_owned()?;
    let null = File::open("/dev/null")?;
    // SAFETY: dup2 onto the standard descriptors, which nothing else uses by now.
    if unsafe { libc::dup2(null.as_raw_fd(), 0) } < 0 || unsafe { libc::dup2(2, 1) } < 0 {
        return Err(io::Error::last_os_error());
    }
    Ok((File::from(input), File::from(output)))
}

/// The service's side: `messages` as JSON lines in one write, flushed.
/// False when the client is gone.
pub fn write_lines<T: Serialize>(output: &mut impl Write, messages: &[T]) -> bool {
    if messages.is_empty() {
        return true;
    }
    let bytes: Vec<u8> = messages.iter().flat_map(encode).collect();
    output.write_all(&bytes).and_then(|()| output.flush()).is_ok()
}

/// The service's side: the client's requests, one JSON line each, until
/// it closes the input or `each` says stop (false). A line not understood
/// is passed over: a newer client may ask for things this service does
/// not know.
pub fn read_requests<R: serde::de::DeserializeOwned>(input: impl io::BufRead, mut each: impl FnMut(R) -> bool) {
    for line in input.lines() {
        let Ok(line) = line else { break };
        if line.trim().is_empty() {
            continue;
        }
        match serde_json::from_str::<R>(&line) {
            Ok(request) => {
                if !each(request) {
                    return;
                }
            }
            Err(err) => tracing::debug!(%err, bytes = line.len(), "a request not understood"),
        }
    }
}

/// One JSON line, newline included.
pub fn encode<T: Serialize>(value: &T) -> Vec<u8> {
    // Protocol types have string keys and no maps that could fail to serialize.
    let mut line = serde_json::to_vec(value).expect("protocol types always serialize");
    line.push(b'\n');
    line
}

/// Splits a byte stream into lines, holding a partial line until its end arrives.
#[derive(Debug)]
pub struct Lines {
    partial: Vec<u8>,
    max: usize,
}

/// A line grew past the limit without ending: the other side is broken.
#[derive(Debug, PartialEq, Eq)]
pub struct TooLong;

impl Lines {
    /// `max`: the longest line accepted, in bytes.
    pub fn new(max: usize) -> Self {
        Self { partial: Vec::new(), max }
    }

    /// Feeds `bytes`; calls `line` for every complete line, without its newline.
    /// A line longer than `max` is never handed out, wherever the chunks
    /// happened to split it: [`TooLong`] is the answer, after the lines that
    /// fit were handed out.
    pub fn feed(&mut self, mut bytes: &[u8], mut line: impl FnMut(&[u8])) -> Result<(), TooLong> {
        let mut long = false;
        while let Some(end) = bytes.iter().position(|&b| b == b'\n') {
            if self.partial.len() + end > self.max {
                long = true;
                self.partial = Vec::new();
            } else if self.partial.is_empty() {
                line(&bytes[..end]);
            } else {
                self.partial.extend_from_slice(&bytes[..end]);
                line(&self.partial);
                self.partial.clear();
            }
            bytes = &bytes[end + 1..];
        }
        if self.partial.len() + bytes.len() > self.max {
            self.partial = Vec::new();
            return Err(TooLong);
        }
        self.partial.extend_from_slice(bytes);
        if long { Err(TooLong) } else { Ok(()) }
    }
}

#[cfg(test)]
mod tests {
    use super::*;
    use std::{io::Read, time::{Duration, Instant}};

    /// #2530: a line over the limit passed when its end came in the chunk it grew past the limit in.
    #[test]
    fn a_line_longer_than_max_is_refused_however_it_is_split() {
        for cut in 0..=22 {
            let text = b"0123456789abcdefghij\nok\n";
            let (mut lines, mut got) = (Lines::new(16), Vec::new());
            let first = lines.feed(&text[..cut], |l| got.push(l.to_vec()));
            let second = lines.feed(&text[cut..], |l| got.push(l.to_vec()));
            assert!(first.is_err() || second.is_err(), "cut at {cut}: a line of 20 bytes passed a limit of 16");
            assert!(got.iter().all(|l| l.len() <= 16), "cut at {cut}: {got:?}");
        }
        let (mut lines, mut got) = (Lines::new(16), Vec::new());
        assert_eq!(lines.feed(b"0123456789abcdefghij\nok\n", |l| got.push(l.to_vec())), Err(TooLong));
        assert_eq!(got, [b"ok".to_vec()], "the lines that fit are handed out");
    }

    #[test]
    fn lines_survive_any_split() {
        let text = b"{\"a\":1}\n{\"b\":2}\n{\"c\":3}\n";
        for cut in 0..text.len() {
            let mut lines = Lines::new(64);
            let mut got = Vec::new();
            lines.feed(&text[..cut], |l| got.push(l.to_vec())).unwrap();
            lines.feed(&text[cut..], |l| got.push(l.to_vec())).unwrap();
            assert_eq!(got, vec![b"{\"a\":1}".to_vec(), b"{\"b\":2}".to_vec(), b"{\"c\":3}".to_vec()], "cut at {cut}");
        }
    }

    #[test]
    fn lines_split_inside_characters_and_byte_by_byte() {
        let stream = "{\"a\":1}\n{\"b\":\"При\"}\n\n{\"c\":3}\n".as_bytes();
        let expected: [&[u8]; 4] = [b"{\"a\":1}", "{\"b\":\"При\"}".as_bytes(), b"", b"{\"c\":3}"];
        for split in 0..=stream.len() {
            let mut lines = Lines::new(1024);
            let mut got = Vec::new();
            lines.feed(&stream[..split], |l| got.push(l.to_vec())).unwrap();
            lines.feed(&stream[split..], |l| got.push(l.to_vec())).unwrap();
            assert_eq!(got, expected, "split at {split}");
        }
        let mut lines = Lines::new(1024);
        let mut count = 0;
        for b in stream {
            lines.feed(std::slice::from_ref(b), |_| count += 1).unwrap();
        }
        assert_eq!(count, 4);
    }

    #[test]
    fn a_line_of_exactly_the_limit_is_fine() {
        let mut lines = Lines::new(16);
        assert_eq!(lines.feed(&[b'x'; 10], |_| panic!("no line yet")), Ok(()));
        assert_eq!(lines.feed(&[b'x'; 7], |_| panic!("no line yet")), Err(TooLong));
        let mut lines = Lines::new(16);
        let mut got = 0;
        lines.feed(&[b'y'; 16], |_| got += 1).unwrap();
        lines.feed(b"\n", |l| { assert_eq!(l.len(), 16); got += 1 }).unwrap();
        assert_eq!(got, 1);
    }

    #[test]
    fn endless_line_is_refused() {
        let mut lines = Lines::new(8);
        assert_eq!(lines.feed(b"0123456789", |_| {}), Err(TooLong));
        let mut got = Vec::new();
        lines.feed(b"ok\n", |l| got.push(l.to_vec())).unwrap();
        assert_eq!(got, vec![b"ok".to_vec()], "a fresh start after the refusal");
    }

    #[test]
    fn a_service_gets_the_files_passed_to_it() {
        use std::os::fd::AsFd;
        let dir = std::env::temp_dir().join(format!("nova-child-pass-{}", std::process::id()));
        std::fs::create_dir_all(&dir).unwrap();
        let (a, b) = (File::create(dir.join("a")).unwrap(), File::create(dir.join("b")).unwrap());
        // Each writes to its descriptor, then echoes a line to say so.
        let program = Program { path: "sh".into(), args: vec!["-c".into(), "echo A >&3; echo B >&4; echo done".into()] };
        let (_service, mut out) = Service::spawn_passing("pass", &program, &[a.as_fd(), b.as_fd()]).unwrap();
        let deadline = Instant::now() + Duration::from_secs(5);
        let mut got = Vec::new();
        let mut buf = [0u8; 64];
        while !got.ends_with(b"\n") && Instant::now() < deadline {
            match out.read(&mut buf) {
                Ok(0) => break,
                Ok(n) => got.extend_from_slice(&buf[..n]),
                Err(e) if e.kind() == io::ErrorKind::WouldBlock => std::thread::sleep(Duration::from_millis(10)),
                Err(e) => panic!("{e}"),
            }
        }
        assert_eq!(got, b"done\n");
        assert_eq!(std::fs::read_to_string(dir.join("a")).unwrap(), "A\n");
        assert_eq!(std::fs::read_to_string(dir.join("b")).unwrap(), "B\n");
        std::fs::remove_dir_all(&dir).unwrap();
    }

    #[test]
    fn a_service_echoes_through_its_pipes_and_dies_when_dropped() {
        let program = Program { path: "sh".into(), args: vec!["-c".into(), "exec cat".into()] };
        let (service, mut out) = Service::spawn("echo", &program).unwrap();
        assert!(service.send(&serde_json::json!({ "hi": 1 })));
        let deadline = Instant::now() + Duration::from_secs(5);
        let mut got = Vec::new();
        let mut buf = [0u8; 64];
        while !got.ends_with(b"\n") && Instant::now() < deadline {
            match out.read(&mut buf) {
                Ok(n) => got.extend_from_slice(&buf[..n]),
                Err(err) if err.kind() == io::ErrorKind::WouldBlock => std::thread::sleep(Duration::from_millis(5)),
                Err(err) => panic!("{err}"),
            }
        }
        assert_eq!(got, b"{\"hi\":1}\n");
        drop(service);
        // The child is killed: its stdout ends.
        let deadline = Instant::now() + Duration::from_secs(5);
        loop {
            match out.read(&mut buf) {
                Ok(0) => break,
                Ok(_) => {}
                Err(err) if err.kind() == io::ErrorKind::WouldBlock => std::thread::sleep(Duration::from_millis(5)),
                Err(err) => panic!("{err}"),
            }
            assert!(Instant::now() < deadline, "the service outlived its drop");
        }
    }

    #[test]
    fn a_service_that_stops_reading_is_not_queued_for_without_end() {
        // Never reads its stdin.
        let program = Program { path: "sh".into(), args: vec!["-c".into(), "exec sleep 30".into()] };
        let (service, _out) = Service::spawn("deaf", &program).unwrap();
        let line = serde_json::json!({ "pad": "x".repeat(1000) });
        // The pipe takes about 64 lines and the writer one more; the rest wait.
        let sent = (0..QUEUE + 1000).take_while(|_| service.send(&line)).count();
        assert!((QUEUE..QUEUE + 200).contains(&sent), "{sent} lines went before the queue said no");
    }

    #[test]
    fn a_missing_program_is_an_error() {
        let program = Program { path: "/nonexistent/nova-sysd".into(), args: Vec::new() };
        assert!(Service::spawn("missing", &program).is_err());
    }
}
