// SPDX-License-Identifier: FSL-1.1-ALv2
// Copyright (c) 2026 Sergey Nemesh <snemesh@gmail.com>
//! The server's sound on the client (T4): what takes a chunk ([`Hear`],
//! [`FileHear`]) and the buffer between the network and the device
//! ([`jitter`]).

pub mod jitter;
#[cfg(target_os = "macos")]
pub mod play;

use std::fs::File;
use std::io::{self, Write};
use std::path::{Path, PathBuf};

/// Takes the server's chunks as they come, on the network's thread: `seq`
/// counts chunks from the start of the capture, `pcm` is s16 little-endian
/// stereo at the rate the sink plays (named in Hello with it).
pub trait Hear {
    fn take(&mut self, seq: u64, pcm: &[u8]);
}

/// Writes the chunks to a file one after the other, for checks with no
/// device, and counts what came.
pub struct FileHear {
    path: PathBuf,
    file: File,
    bytes: u64,
    chunks: u64,
    gaps: u64,
    last: Option<u64>,
    failed: bool,
}

impl FileHear {
    /// A fresh file at `path`: what was there before is gone.
    pub fn create(path: &Path) -> io::Result<FileHear> {
        let file = File::create(path)?;
        Ok(FileHear { path: path.to_path_buf(), file, bytes: 0, chunks: 0, gaps: 0, last: None, failed: false })
    }

    /// Bytes written.
    pub fn bytes(&self) -> u64 {
        self.bytes
    }

    /// Chunks taken.
    pub fn chunks(&self) -> u64 {
        self.chunks
    }

    /// Breaks in `seq`: how many times chunks went missing, not how many.
    pub fn gaps(&self) -> u64 {
        self.gaps
    }
}

impl Hear for FileHear {
    fn take(&mut self, seq: u64, pcm: &[u8]) {
        if let Some(last) = self.last {
            if seq != last.wrapping_add(1) {
                self.gaps += 1;
            }
        }
        self.last = Some(seq);
        self.chunks += 1;
        match self.file.write_all(pcm) {
            Ok(()) => self.bytes += pcm.len() as u64,
            Err(err) => {
                // Once: the next chunks would fail the same way, 50 times a second.
                if !self.failed {
                    self.failed = true;
                    tracing::warn!(%err, path = %self.path.display(), "remote: sound file not written");
                }
            }
        }
    }
}

#[cfg(test)]
mod tests;
