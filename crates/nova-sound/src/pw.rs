// SPDX-License-Identifier: FSL-1.1-ALv2
// Copyright (c) 2026 Sergey Nemesh <snemesh@gmail.com>
//! The [`Device`]s: PipeWire's `pw-play` reading raw samples from a pipe,
//! and a file the samples are appended to (`NOVA_SOUNDS_TAP`), so headless
//! checks hear what NovaOS played without a sound server.

use crate::speaker::{Device, Output};
use crate::RATE;
use std::{
    fs::File,
    io::{self, Write},
    os::fd::AsRawFd,
    path::PathBuf,
    process::{Child, ChildStdin, Command, Stdio},
    time::Instant,
};

/// `pw-play`: one stream from the first sound until the speaker closes it.
pub struct PwPlay;

impl Device for PwPlay {
    fn open(&self) -> io::Result<Box<dyn Output>> {
        let mut command = Command::new("pw-play");
        command
            .args(["--raw", &format!("--rate={RATE}"), "--channels=1", "--format=s16", "--media-role=Event", "--latency=10ms"])
            .arg(r#"--properties={ "node.name": "nova-sounds", "media.name": "NovaOS: звуки интерфейса" }"#)
            .arg("-")
            .stdin(Stdio::piped())
            .stdout(Stdio::null())
            .stderr(Stdio::null());
        // Gone with the worker thread that started it.
        nova_child::bind_to_parent(&mut command, libc::SIGKILL);
        let mut child = command.spawn()?;
        let stdin = child.stdin.take().ok_or_else(|| io::Error::other("pw-play has no stdin"))?;
        tracing::debug!(pid = child.id(), "interface sounds: pw-play started");
        Ok(Box::new(Pipe { child, stdin }))
    }
}

struct Pipe {
    child: Child,
    stdin: ChildStdin,
}

impl Output for Pipe {
    fn queued(&mut self) -> io::Result<usize> {
        if let Some(status) = self.child.try_wait()? {
            return Err(io::Error::other(format!("pw-play ended: {status}")));
        }
        let mut n: libc::c_int = 0;
        // SAFETY: FIONREAD writes one int, the bytes waiting in the pipe.
        if unsafe { libc::ioctl(self.stdin.as_raw_fd(), libc::FIONREAD, &mut n) } != 0 {
            return Err(io::Error::last_os_error());
        }
        Ok(n.max(0) as usize)
    }

    fn write(&mut self, bytes: &[u8]) -> io::Result<()> {
        self.stdin.write_all(bytes)
    }
}

impl Drop for Pipe {
    /// Closed after silence: nothing is left to hear, so it is killed
    /// rather than drained, and collected at once.
    fn drop(&mut self) {
        let _ = self.child.kill();
        let _ = self.child.wait();
        tracing::debug!("interface sounds: pw-play stopped");
    }
}

/// Samples appended to a file instead of played.
pub struct Tap(pub PathBuf);

impl Device for Tap {
    fn open(&self) -> io::Result<Box<dyn Output>> {
        let file = File::options().create(true).append(true).open(&self.0)?;
        Ok(Box::new(TapFile { file, opened: Instant::now(), written: 0 }))
    }
}

/// Takes samples at the pace a player would, so the file is a timeline:
/// the silence between two sounds is as long as it was.
struct TapFile {
    file: File,
    opened: Instant,
    written: usize,
}

impl Output for TapFile {
    fn queued(&mut self) -> io::Result<usize> {
        let taken = (self.opened.elapsed().as_secs_f64() * RATE as f64) as usize * 2;
        Ok(self.written.saturating_sub(taken))
    }
    fn write(&mut self, bytes: &[u8]) -> io::Result<()> {
        self.written += bytes.len();
        self.file.write_all(bytes)
    }
}

/// The device of this session: the tap when `NOVA_SOUNDS_TAP` names a
/// file, else `pw-play`.
pub fn device() -> std::sync::Arc<dyn Device> {
    match std::env::var_os("NOVA_SOUNDS_TAP") {
        Some(path) if !path.is_empty() => std::sync::Arc::new(Tap(path.into())),
        _ => std::sync::Arc::new(PwPlay),
    }
}

#[cfg(test)]
mod tests {
    use super::*;

    #[test]
    fn the_tap_appends_and_a_pipe_tells_what_waits_in_it() {
        let path = std::env::temp_dir().join(format!("nova-sound-tap-{}", std::process::id()));
        let _ = std::fs::remove_file(&path);
        Tap(path.clone()).open().unwrap().write(&[1, 2]).unwrap();
        let mut tap = Tap(path.clone()).open().unwrap();
        tap.write(&[3]).unwrap();
        assert_eq!(std::fs::read(&path).unwrap(), [1, 2, 3]);
        // A second of samples is taken in a second, not at once.
        tap.write(&vec![0; RATE as usize * 2]).unwrap();
        assert!(tap.queued().unwrap() > RATE as usize);
        let _ = std::fs::remove_file(&path);

        // A reader that never reads: what was written waits in the pipe.
        let mut child = Command::new("sleep").arg("5").stdin(Stdio::piped()).spawn().unwrap();
        let stdin = child.stdin.take().unwrap();
        let mut pipe = Pipe { child, stdin };
        pipe.write(&[0; 100]).unwrap();
        assert_eq!(pipe.queued().unwrap(), 100);

        // A player that ended is an error, not a pipe that waits forever.
        let mut child = Command::new("true").stdin(Stdio::piped()).spawn().unwrap();
        let stdin = child.stdin.take().unwrap();
        child.wait().unwrap();
        let mut gone = Pipe { child, stdin };
        assert!(gone.queued().is_err());
    }
}
