// SPDX-License-Identifier: FSL-1.1-ALv2
// Copyright (c) 2026 Sergey Nemesh <snemesh@gmail.com>
//! `nova-launch-tee`: what stands between an installed program and its
//! output while the compositor shows its launch card. It starts the program
//! with its output into a pipe, passes every byte on to its own stderr (the
//! compositor's log, as before) and to the launch's own log (the card's
//! «Подробнее»), reads the lines with [`stages::readers`] and tells the
//! compositor the start's [`Progress`] on its stdout, and the program's
//! exit code when it ends. It lives in the program's scope, so a restart of
//! the compositor takes neither it nor the program: then only the pipe to
//! the compositor is gone (writes to it fail and stop), and the output
//! still goes on to the log. It ends when the last process holding the
//! output pipe closes it.

use crate::stages::{self, Event, Progress, Reader};
use std::{
    ffi::OsString,
    fs::File,
    io::{self, Read, Write},
    os::fd::{AsRawFd, FromRawFd, OwnedFd},
    path::{Path, PathBuf},
    process::{Command, Stdio},
    sync::{Arc, Mutex},
    thread,
    time::{Duration, Instant},
};

/// The most of the program's output kept in the launch's log: the start
/// is what it is for, and a game that runs for hours and prints all the
/// while must not fill the disk. Past it the log ends; the compositor's
/// log still gets everything.
const LOG_CAP: u64 = 8 << 20;
/// How often a download's size is told at most: the card's bar moves
/// smoothly enough, and a fast download does not flood the pipe.
const BYTES_EVERY: Duration = Duration::from_millis(250);
/// How long the file a download announced may take to appear: umu names
/// it a moment before it opens it. Past this its size is not followed and
/// the card shows the step without a size.
const FILE_PATIENCE: Duration = Duration::from_secs(5);

/// What both the reading of the output and a download's follower write to.
struct Shared {
    progress: Progress,
    /// The pipe to the compositor, until a write to it fails.
    out: Option<File>,
    /// Which download is followed: a new one ends the follower of the last.
    download: u64,
}

impl Shared {
    fn send(&mut self, line: &str) {
        if let Some(out) = &mut self.out {
            if writeln!(out, "{line}").is_err() {
                // The compositor is gone (a restart): the program runs on.
                self.out = None;
            }
        }
    }
}

/// Run `argv` with its output passed through, logging it to `log`; the
/// program's exit code, as the shell would give it.
pub fn run(log: &Path, argv: &[OsString]) -> i32 {
    let Some((prog, args)) = argv.split_first() else {
        eprintln!("nova-launch-tee: nothing to start");
        return 2;
    };
    let (reader, writer) = match io::pipe() {
        Ok(pipe) => pipe,
        Err(err) => {
            eprintln!("nova-launch-tee: no pipe ({err}): starting {prog:?} as it is");
            return exec(prog, args);
        }
    };
    let mut command = Command::new(prog);
    command.args(args).stdin(Stdio::inherit());
    match writer.try_clone() {
        Ok(copy) => command.stdout(copy).stderr(writer),
        Err(_) => command.stdout(writer).stderr(Stdio::inherit()),
    };
    let mut child = match command.spawn() {
        Ok(child) => child,
        Err(err) => {
            eprintln!("nova-launch-tee: cannot start {prog:?}: {err}");
            return 127;
        }
    };
    // The write ends now live only in the program and what it starts.
    drop(command);
    // SAFETY: fd 1 is this process's stdout, owned by nobody else here.
    let out = File::from(unsafe { OwnedFd::from_raw_fd(libc::dup(io::stdout().as_raw_fd())) });
    let shared = Arc::new(Mutex::new(Shared { progress: Progress::default(), out: Some(out), download: 0 }));
    let waiter = {
        let shared = Arc::clone(&shared);
        thread::spawn(move || {
            let code = child.wait().map_or(1, |status| exit_code(&status));
            lock(&shared).send(&Event::exited(code));
            code
        })
    };
    pass_on(reader, log, &shared);
    waiter.join().unwrap_or(1)
}

/// The program could not be put behind a pipe: become it.
fn exec(prog: &OsString, args: &[OsString]) -> i32 {
    use std::os::unix::process::CommandExt;
    let err = Command::new(prog).args(args).exec();
    eprintln!("nova-launch-tee: cannot start {prog:?}: {err}");
    127
}

fn lock(shared: &Mutex<Shared>) -> std::sync::MutexGuard<'_, Shared> {
    shared.lock().unwrap_or_else(|poisoned| poisoned.into_inner())
}

/// A status as a shell gives it: the code, or 128 and the signal.
fn exit_code(status: &std::process::ExitStatus) -> i32 {
    use std::os::unix::process::ExitStatusExt;
    status.code().unwrap_or_else(|| 128 + status.signal().unwrap_or(0))
}

/// Read the program's output to its end: on to stderr and the log, and
/// line by line to the readers.
fn pass_on(mut from: impl Read, log: &Path, shared: &Arc<Mutex<Shared>>) {
    let mut log_file = open_log(log);
    let mut logged = 0u64;
    let mut readers = stages::readers();
    let mut partial = Vec::new();
    let mut followed: Option<PathBuf> = None;
    let mut buf = vec![0u8; 64 << 10];
    let stderr = io::stderr();
    loop {
        let n = match from.read(&mut buf) {
            Ok(0) => break,
            Ok(n) => n,
            Err(err) if err.kind() == io::ErrorKind::Interrupted => continue,
            Err(_) => break,
        };
        let chunk = &buf[..n];
        let _ = stderr.lock().write_all(chunk);
        if let Some(file) = &mut log_file {
            let take = (LOG_CAP.saturating_sub(logged) as usize).min(n);
            if take == 0 || file.write_all(&chunk[..take]).is_err() {
                log_file = None;
            }
            logged += take as u64;
        }
        partial.extend_from_slice(chunk);
        while let Some(end) = partial.iter().position(|&b| b == b'\n') {
            let line: Vec<u8> = partial.drain(..=end).collect();
            read_line(&String::from_utf8_lossy(&line), &mut readers, shared, &mut followed);
        }
        // A line with no end for a whole buffer (a progress bar of \r): no line.
        if partial.len() > buf.len() {
            partial.clear();
        }
    }
}

/// One line of output through the readers: a step that changed goes to
/// the compositor, a download that began gets its size followed.
fn read_line(line: &str, readers: &mut [Box<dyn Reader>], shared: &Arc<Mutex<Shared>>, followed: &mut Option<PathBuf>) {
    let line = line.trim_end();
    let mut s = lock(shared);
    let mut changed = false;
    for r in readers.iter_mut() {
        changed |= r.line(line, &mut s.progress);
    }
    let download = readers.iter().find_map(|r| r.download());
    if download != *followed {
        s.download += 1;
        *followed = download.clone();
        if let Some(path) = download {
            let (shared, generation) = (Arc::clone(shared), s.download);
            let _ = thread::Builder::new().name("download".into()).spawn(move || follow(&path, &shared, generation));
        }
    }
    if changed {
        let line = s.progress.encode();
        s.send(&line);
    }
}

/// The log of this launch, made anew.
fn open_log(log: &Path) -> Option<File> {
    if let Some(dir) = log.parent() {
        let _ = std::fs::create_dir_all(dir);
    }
    File::create(log).ok()
}

/// Tell the size of the file a download writes as it grows, woken by
/// inotify when it is written to, until it is renamed or removed (umu
/// renames it when done) or another download began.
fn follow(path: &Path, shared: &Mutex<Shared>, generation: u64) {
    let Some(watch) = Watch::new(path) else { return };
    let mut told = Instant::now() - BYTES_EVERY;
    loop {
        if lock(shared).download != generation {
            return;
        }
        let Ok(size) = std::fs::metadata(path).map(|m| m.len()) else { return };
        if told.elapsed() >= BYTES_EVERY {
            told = Instant::now();
            let mut s = lock(shared);
            if s.download != generation {
                return;
            }
            s.progress.bytes = Some(size);
            let line = s.progress.encode();
            s.send(&line);
        }
        if !watch.wait() {
            return;
        }
        // Writes come in bursts: take the next size a moment later.
        thread::sleep(BYTES_EVERY.saturating_sub(told.elapsed()));
    }
}

/// An inotify watch on one file: woken when it is written to.
struct Watch(OwnedFd);

impl Watch {
    /// Watch `path`, waiting up to [`FILE_PATIENCE`] for it to be there.
    fn new(path: &Path) -> Option<Watch> {
        let name = std::ffi::CString::new(path.as_os_str().as_encoded_bytes()).ok()?;
        // SAFETY: plain system calls on a descriptor this function owns.
        let fd = unsafe { libc::inotify_init1(libc::IN_CLOEXEC) };
        if fd < 0 {
            return None;
        }
        // SAFETY: `fd` was just made and is owned by nothing else.
        let fd = unsafe { OwnedFd::from_raw_fd(fd) };
        let mask = libc::IN_MODIFY | libc::IN_CLOSE_WRITE | libc::IN_MOVE_SELF | libc::IN_DELETE_SELF;
        let since = Instant::now();
        loop {
            // SAFETY: `name` is a C string alive for the call.
            if unsafe { libc::inotify_add_watch(fd.as_raw_fd(), name.as_ptr(), mask) } >= 0 {
                return Some(Watch(fd));
            }
            if since.elapsed() >= FILE_PATIENCE {
                return None;
            }
            thread::sleep(Duration::from_millis(100));
        }
    }

    /// Wait for the next writes; false once the file was moved or removed.
    fn wait(&self) -> bool {
        let mut buf = [0u8; 4096];
        // SAFETY: reads into a buffer of the length given.
        let n = unsafe { libc::read(self.0.as_raw_fd(), buf.as_mut_ptr().cast(), buf.len()) };
        if n <= 0 {
            return false;
        }
        let gone = libc::IN_MOVE_SELF | libc::IN_DELETE_SELF | libc::IN_IGNORED;
        let mut at = 0usize;
        while at + std::mem::size_of::<libc::inotify_event>() <= n as usize {
            // SAFETY: the kernel wrote whole events from the start of the buffer.
            let event: libc::inotify_event = unsafe { std::ptr::read_unaligned(buf[at..].as_ptr().cast()) };
            if event.mask & gone != 0 {
                return false;
            }
            at += std::mem::size_of::<libc::inotify_event>() + event.len as usize;
        }
        true
    }
}

#[cfg(test)]
mod tests {
    use super::*;

    #[test]
    fn output_goes_on_to_the_log_and_the_steps_to_the_pipe() {
        let dir = std::env::temp_dir().join(format!("nova-tee-{}", std::process::id()));
        let log = dir.join("launch.log");
        let out_path = dir.join("events");
        std::fs::create_dir_all(&dir).unwrap();
        let out = File::create(&out_path).unwrap();
        let shared = Arc::new(Mutex::new(Shared { progress: Progress::default(), out: Some(out), download: 0 }));
        let text = "hello\nProton: Upgrading prefix from A to B\nno end";
        pass_on(text.as_bytes(), &log, &shared);
        assert_eq!(std::fs::read_to_string(&log).unwrap(), text, "the log has every byte");
        let events: Vec<_> = std::fs::read_to_string(&out_path).unwrap().lines().filter_map(Event::decode).collect();
        assert_eq!(events, vec![Event::Progress(Progress { steps: vec!["Обновление префикса Wine".into()], bytes: None })]);
        let _ = std::fs::remove_dir_all(&dir);
    }

    #[test]
    fn a_growing_download_is_told_until_it_is_renamed() {
        let dir = std::env::temp_dir().join(format!("nova-tee-dl-{}", std::process::id()));
        std::fs::create_dir_all(&dir).unwrap();
        let (parts, out_path) = (dir.join("x.tar.gz.parts"), dir.join("events"));
        std::fs::write(&parts, [0u8; 10]).unwrap();
        let shared = Arc::new(Mutex::new(Shared { progress: Progress::default(), out: Some(File::create(&out_path).unwrap()), download: 1 }));
        let follower = {
            let (shared, parts) = (Arc::clone(&shared), parts.clone());
            thread::spawn(move || follow(&parts, &shared, 1))
        };
        thread::sleep(BYTES_EVERY);
        std::fs::OpenOptions::new().append(true).open(&parts).unwrap().write_all(&[0u8; 90]).unwrap();
        thread::sleep(BYTES_EVERY * 3);
        std::fs::rename(&parts, dir.join("x.tar.gz")).unwrap();
        follower.join().unwrap();
        let sizes: Vec<_> = std::fs::read_to_string(&out_path)
            .unwrap()
            .lines()
            .filter_map(|l| match Event::decode(l) {
                Some(Event::Progress(p)) => p.bytes,
                _ => None,
            })
            .collect();
        assert_eq!(sizes.first(), Some(&10), "{sizes:?}");
        assert_eq!(sizes.last(), Some(&100), "{sizes:?}");
        let _ = std::fs::remove_dir_all(&dir);
    }

    #[test]
    fn the_program_s_code_comes_back() {
        let dir = std::env::temp_dir().join(format!("nova-tee-run-{}", std::process::id()));
        let code = run(&dir.join("l.log"), &["sh".into(), "-c".into(), "echo hi; exit 3".into()]);
        assert_eq!(code, 3);
        assert_eq!(std::fs::read_to_string(dir.join("l.log")).unwrap(), "hi\n");
        let _ = std::fs::remove_dir_all(&dir);
    }
}
