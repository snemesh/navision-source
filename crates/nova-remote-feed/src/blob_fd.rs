// SPDX-License-Identifier: FSL-1.1-ALv2
// Copyright (c) 2026 Sergey Nemesh <snemesh@gmail.com>
//! A bitmap too big for a feed message ([`crate::ToDaemon::BlobFd`]): the
//! compositor writes its bytes into a memfd that goes with the message,
//! the daemon reads them back from the start.

use rustix::fs::{memfd_create, MemfdFlags};
use std::{
    fs::File,
    io::{self, Write},
    os::{fd::OwnedFd, unix::fs::FileExt},
};

/// A new memfd holding `bytes`.
pub fn write(bytes: &[u8]) -> io::Result<OwnedFd> {
    let mut file = File::from(memfd_create("nova-remote-blob", MemfdFlags::CLOEXEC)?);
    file.write_all(bytes)?;
    Ok(file.into())
}

/// The first `len` bytes of `fd`, whatever its offset (the compositor's
/// `write` left it at the end). A file shorter than `len` is refused
/// before anything is allocated: `len` is what the message says.
pub fn read(fd: OwnedFd, len: u64) -> io::Result<Vec<u8>> {
    let file = File::from(fd);
    let size = file.metadata()?.len();
    if size < len {
        return Err(io::Error::new(io::ErrorKind::InvalidData, format!("a memfd of {size} bytes said to hold {len}")));
    }
    let mut bytes = vec![0; usize::try_from(len).map_err(|_| io::Error::new(io::ErrorKind::InvalidData, format!("{len} bytes do not fit in memory")))?];
    file.read_exact_at(&mut bytes, 0)?;
    Ok(bytes)
}
