// SPDX-License-Identifier: FSL-1.1-ALv2
// Copyright (c) 2026 Sergey Nemesh <snemesh@gmail.com>
//! A line to the compositor's control socket for an app that talks to it
//! as it runs (Settings, «Программы»): requests go out from the app's own
//! thread, and every line that comes back — replies and pushed events —
//! is read on a thread of its own and handed over through the app's
//! [`Waker`](crate::Waker). That thread sleeps in `read` and lives exactly
//! as long as the connection; dropping the line ends it.

use nova_ipc::{Message, Request};
use std::{
    io::{BufRead, BufReader, Write},
    os::unix::net::UnixStream,
    sync::mpsc::{self, Receiver},
};

/// What came over the line.
#[derive(Debug, Clone, PartialEq)]
pub enum Line {
    Message(Message),
    /// The connection ended: the compositor went away.
    Gone,
}

/// The control socket of the compositor this app runs on.
pub struct CompLine {
    writer: UnixStream,
    lines: Receiver<Line>,
}

impl CompLine {
    /// Connect, with `wake` called from the reader thread whenever
    /// something comes back; `name` names that thread.
    pub fn connect(name: &str, wake: crate::Waker) -> std::io::Result<Self> {
        let writer = UnixStream::connect(nova_ipc::socket_path())?;
        let reader = BufReader::new(writer.try_clone()?);
        let (tx, lines) = mpsc::channel();
        std::thread::Builder::new().name(name.into()).spawn(move || {
            for line in reader.lines() {
                let Ok(line) = line else { break };
                match serde_json::from_str::<Message>(&line) {
                    Ok(message) => {
                        if tx.send(Line::Message(message)).is_err() {
                            return;
                        }
                        wake();
                    }
                    Err(err) => tracing::warn!(%err, "a line from the compositor is not the protocol"),
                }
            }
            let _ = tx.send(Line::Gone);
            wake();
        })?;
        Ok(CompLine { writer, lines })
    }

    /// Send `req`; false when the line is down. A request line is a few
    /// hundred bytes: the socket's buffer takes it at once unless the
    /// compositor stopped reading, and then the desktop itself is stuck.
    /// No timeout of its own.
    pub fn send(&mut self, req: &Request) -> bool {
        self.writer.write_all(&nova_ipc::to_line(req)).is_ok()
    }

    /// What came back since the last look.
    pub fn lines(&mut self) -> Vec<Line> {
        self.lines.try_iter().collect()
    }
}

impl Drop for CompLine {
    /// The reader thread sees the end of the line and ends.
    fn drop(&mut self) {
        let _ = self.writer.shutdown(std::net::Shutdown::Both);
    }
}
