// SPDX-License-Identifier: FSL-1.1-ALv2
// Copyright (c) 2026 Sergey Nemesh <snemesh@gmail.com>
//! The client's side of the host socket: send the ask with this process's
//! stdin, stdout and stderr, tell what the service says, return the
//! command's exit code. The connection stays open until then: it is the
//! command's lifeline.

use crate::{
    pass,
    wire::{Ask, Reply, LIMIT},
};
use std::{
    io::{self, BufRead, BufReader, Read},
    os::{fd::BorrowedFd, unix::net::UnixStream},
    path::Path,
};

/// How a command sent to the host ended.
#[derive(Debug, Clone, PartialEq, Eq)]
pub enum Outcome {
    /// It ran; its exit code.
    Ran(i32),
    /// The service did not run it; why.
    Refused(String),
}

/// Send `ask` with `stdio` to the service at `socket` and wait for the
/// end; `asking` hears the command line while the user is asked.
pub fn run(socket: &Path, ask: &Ask, stdio: [BorrowedFd; 3], mut asking: impl FnMut(&str)) -> io::Result<Outcome> {
    let stream = UnixStream::connect(socket)?;
    let mut line = serde_json::to_vec(ask).map_err(io::Error::other)?;
    line.push(b'\n');
    pass::send(&stream, &line, &stdio)?;
    let mut reader = BufReader::new(stream);
    let mut text = String::new();
    loop {
        text.clear();
        if reader.by_ref().take(LIMIT as u64).read_line(&mut text)? == 0 {
            return Err(io::Error::new(io::ErrorKind::ConnectionAborted, "nova-agentd closed the connection"));
        }
        match serde_json::from_str::<Reply>(&text) {
            Ok(Reply::Asking { line }) => asking(&line),
            Ok(Reply::Done { code }) => return Ok(Outcome::Ran(code)),
            Ok(Reply::Refused { message }) => return Ok(Outcome::Refused(message)),
            Ok(Reply::Unknown) => {}
            Err(err) => return Err(io::Error::new(io::ErrorKind::InvalidData, err)),
        }
    }
}
