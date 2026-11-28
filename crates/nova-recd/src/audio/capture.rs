// SPDX-License-Identifier: FSL-1.1-ALv2
// Copyright (c) 2026 Sergey Nemesh <snemesh@gmail.com>
//! One source of a video's sound: `pw-record`, the system's PipeWire
//! capture client, writing raw samples that a thread passes on.

use super::mix::{CHANNELS, RATE};
use std::{
    io::Read,
    process::{Child, Command, Stdio},
    sync::mpsc::{self, Receiver, TryRecvError},
};

/// Where a source listens.
#[derive(Debug, Clone, Copy, PartialEq, Eq)]
pub enum Source {
    Mic,
    /// The monitor of the default output.
    System,
}

pub struct Capture {
    pub source: Source,
    child: Child,
    samples: Receiver<Vec<i16>>,
    /// The program stopped writing.
    pub ended: bool,
}

/// pw-record's arguments for `source`: 48 kHz stereo s16, a short latency
/// so the sound is not far behind the picture.
pub fn args(source: Source) -> Vec<String> {
    let mut args: Vec<String> = ["--raw", "--format=s16", "--latency=20ms"].map(String::from).into();
    args.push(format!("--rate={RATE}"));
    args.push(format!("--channels={CHANNELS}"));
    if source == Source::System {
        args.extend(["-P".into(), "{ stream.capture.sink = true }".into()]);
    }
    args.push("-".into());
    args
}

impl Capture {
    pub fn start(source: Source) -> Result<Self, String> {
        let mut command = Command::new("pw-record");
        // Its complaints go where nova-recd's log goes.
        command.args(args(source)).stdin(Stdio::null()).stdout(Stdio::piped()).stderr(Stdio::inherit());
        nova_child::bind_to_parent(&mut command, libc::SIGKILL);
        let mut child = command.spawn().map_err(|e| format!("pw-record: {e}"))?;
        let mut out = child.stdout.take().ok_or("pw-record has no output")?;
        let (tx, samples) = mpsc::channel();
        std::thread::Builder::new()
            .name("recd-sound".into())
            .spawn(move || {
                let mut buf = [0u8; 8192];
                let mut carry = None;
                loop {
                    let n = match out.read(&mut buf) {
                        Ok(0) | Err(_) => return,
                        Ok(n) => n,
                    };
                    let (s, rest) = samples_of(carry.take(), &buf[..n]);
                    carry = rest;
                    if tx.send(s).is_err() {
                        return;
                    }
                }
            })
            .map_err(|e| format!("a thread for the sound: {e}"))?;
        Ok(Self { source, child, samples, ended: false })
    }

    /// The samples that came since the last look.
    pub fn take(&mut self, into: &mut Vec<i16>) {
        loop {
            match self.samples.try_recv() {
                Ok(s) => into.extend(s),
                Err(TryRecvError::Empty) => return,
                Err(TryRecvError::Disconnected) => {
                    self.ended = true;
                    return;
                }
            }
        }
    }
}

impl Drop for Capture {
    fn drop(&mut self) {
        let _ = self.child.kill();
        let _ = self.child.wait();
    }
}

/// Little-endian samples of `bytes` after a byte `carry` left from the
/// read before → the samples and a byte left over.
fn samples_of(carry: Option<u8>, bytes: &[u8]) -> (Vec<i16>, Option<u8>) {
    let mut all: Vec<u8> = carry.into_iter().collect();
    all.extend_from_slice(bytes);
    let rest = (all.len() % 2 == 1).then(|| all[all.len() - 1]);
    (all.as_chunks::<2>().0.iter().map(|b| i16::from_le_bytes(*b)).collect(), rest)
}

#[cfg(test)]
mod tests {
    use super::*;

    #[test]
    fn the_output_of_the_machine_is_its_monitor() {
        let system = args(Source::System);
        assert!(system.windows(2).any(|w| w[0] == "-P" && w[1].contains("stream.capture.sink = true")));
        assert!(!args(Source::Mic).iter().any(|a| a.contains("capture.sink")));
        assert_eq!(system.last().map(String::as_str), Some("-"), "to its output");
        assert!(system.contains(&"--rate=48000".to_string()) && system.contains(&"--channels=2".to_string()));
        // pw-record 1.6 knows no --media-name: an unknown option and it exits.
        assert!(system.iter().all(|a| !a.starts_with("--media")));
    }

    #[test]
    fn a_sample_split_between_reads_is_whole() {
        let (s, rest) = samples_of(None, &[0x01, 0x02, 0x03]);
        assert_eq!((s, rest), (vec![0x0201], Some(0x03)));
        let (s, rest) = samples_of(Some(0x03), &[0x04]);
        assert_eq!((s, rest), (vec![0x0403], None));
    }
}
