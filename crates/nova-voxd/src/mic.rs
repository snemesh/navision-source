// SPDX-License-Identifier: FSL-1.1-ALv2
// Copyright (c) 2026 Sergey Nemesh <snemesh@gmail.com>
//! The running microphone of a dictation: the transport's capture program
//! and its raw s16le output, stopped so that the last words are not lost.

use std::{process::Stdio, time::Duration};
use tokio::{
    io::AsyncReadExt,
    process::{Child, ChildStdout, Command},
    time::{timeout, timeout_at, Instant},
};

/// Speech recorded right before Stop is still on its way: PipeWire hands a
/// capture quantum (up to the 100 ms `--latency`) over only once it is full.
const STOP_TAIL: Duration = Duration::from_millis(150);
/// How long pw-record may take to write out the rest and exit after SIGTERM.
const STOP_GRACE: Duration = Duration::from_secs(1);
/// How long the rest is read after SIGTERM in all. Why: pw-record writes out
/// the quantum it holds (100 ms) and exits at once; a capture that ignores
/// the signal and goes on writing would keep Stop from ever ending, as
/// [`STOP_GRACE`] counts only a silent read. Two seconds is far past a
/// loaded machine's flush. What it cuts: audio written after the user
/// stopped, which is not the dictation's; the capture is killed, what it
/// wrote is still read, and the journal says so.
const REST_LIMIT: Duration = Duration::from_secs(2);

pub struct Mic {
    child: Child,
    pub audio: ChildStdout,
    pub stopped: bool,
    /// After `stop`: the rest is read until then ([`REST_LIMIT`]).
    rest_until: Option<Instant>,
    killed: bool,
}

impl Mic {
    pub fn start(mut capture: Command) -> Result<Self, String> {
        // pw-record is the system PipeWire capture client; all dictation logic is Rust.
        nova_child::bind_to_parent(capture.as_std_mut(), libc::SIGKILL);
        let mut child = capture
            .stdin(Stdio::null())
            .stdout(Stdio::piped())
            .stderr(Stdio::null())
            .kill_on_drop(true)
            .spawn()
            .map_err(|_| "Не удалось запустить pw-record: проверьте PipeWire".to_string())?;
        let audio = child.stdout.take().ok_or("Микрофон недоступен")?;
        Ok(Self { child, audio, stopped: false, rest_until: None, killed: false })
    }

    /// Lets the last quantum arrive, then asks capture to exit once. SIGTERM
    /// lets pw-record write out what it holds; SIGKILL would drop it. The
    /// rest is read with `read_rest`.
    pub async fn stop(&mut self) {
        if self.stopped {
            return;
        }
        self.stopped = true;
        tokio::time::sleep(STOP_TAIL).await;
        if let Some(pid) = self.child.id() {
            // The child is not reaped yet, so its pid cannot belong to anyone else.
            unsafe { libc::kill(pid as libc::pid_t, libc::SIGTERM) };
        }
        self.rest_until = Some(Instant::now() + REST_LIMIT);
    }

    /// After `stop`: the audio capture wrote before exiting, then 0 at its end.
    /// Capture that ignores SIGTERM — silent for [`STOP_GRACE`], or still
    /// writing after [`REST_LIMIT`] — is killed; what it already wrote stays readable.
    pub async fn read_rest(&mut self, buffer: &mut [u8]) -> Result<usize, String> {
        let until = *self.rest_until.get_or_insert_with(|| Instant::now() + REST_LIMIT);
        let read = if self.killed {
            Err(())
        } else {
            timeout_at(until.min(Instant::now() + STOP_GRACE), self.audio.read(buffer)).await.map_err(|_| ())
        };
        let n = match read {
            Ok(result) => result,
            Err(()) => {
                if !self.killed {
                    let writing = Instant::now() >= until;
                    tracing::warn!(writing, "vox: capture did not exit after SIGTERM, killing it");
                    let _ = self.child.start_kill();
                    self.killed = true;
                }
                timeout(STOP_GRACE, self.audio.read(buffer)).await.unwrap_or(Ok(0))
            }
        }
        .map_err(|_| "Ошибка микрофона".to_string())?;
        if n == 0 {
            // Capture closes its output when it exits: reap it.
            let _ = timeout(STOP_GRACE, self.child.wait()).await;
        }
        Ok(n)
    }
}

/// Moves an odd trailing byte of `buffer[..len]` to the front; returns how many bytes it holds.
pub fn carry(buffer: &mut [u8], len: usize) -> usize {
    if len % 2 == 1 {
        buffer[0] = buffer[len - 1];
        1
    } else {
        0
    }
}

#[cfg(test)]
mod tests {
    use super::*;

    /// A capture that ignores SIGTERM and goes on writing does not keep
    /// Stop from ending: it is killed after [`REST_LIMIT`].
    #[tokio::test(flavor = "current_thread")]
    async fn a_capture_that_writes_on_after_stop_is_killed() {
        let mut capture = Command::new("sh");
        capture.args(["-c", "trap '' TERM; while :; do printf '\\001\\000'; sleep 0.05; done"]);
        let mut mic = Mic::start(capture).unwrap();
        let mut buffer = [0u8; 3200];
        assert!(mic.audio.read(&mut buffer).await.unwrap() > 0);
        mic.stop().await;
        let rest = async {
            while mic.read_rest(&mut buffer).await.unwrap() > 0 {}
        };
        timeout(REST_LIMIT + Duration::from_secs(5), rest).await.expect("Stop never ended");
    }

    #[test]
    fn an_odd_byte_is_carried_to_the_front() {
        let mut b = [1, 2, 3, 0];
        assert_eq!(carry(&mut b, 3), 1);
        assert_eq!(b[0], 3);
        assert_eq!(carry(&mut b, 4), 0);
    }
}
