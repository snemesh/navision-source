// SPDX-License-Identifier: FSL-1.1-ALv2
// Copyright (c) 2026 Sergey Nemesh <snemesh@gmail.com>
//! What a check tells a test client on its stdin (`--stdin`): the step
//! it waits for has come, so act now — not at a time guessed in advance.

use super::say;

/// What a check asks of a client on its stdin (`--stdin`).
pub(crate) enum Command {
    Act(String, String),
    Unlock,
    Exit,
}

impl Command {
    pub(crate) fn parse(line: &str) -> Option<Self> {
        let words: Vec<&str> = line.split_whitespace().collect();
        match words.as_slice() {
            ["act", action, app_id] => Some(Command::Act(action.to_string(), app_id.to_string())),
            ["unlock"] => Some(Command::Unlock),
            ["exit"] => Some(Command::Exit),
            _ => None,
        }
    }
}

/// The commands of stdin, read as they come: the client's loop sleeps on
/// stdin beside the Wayland socket ([`Stdin::open`]) and takes them then.
pub(crate) struct Stdin {
    buf: Vec<u8>,
    eof: bool,
}

impl Stdin {
    pub(crate) fn new() -> Self {
        Self { buf: Vec::new(), eof: false }
    }

    /// Whether more may come: not once stdin is closed.
    pub(crate) fn open(&self) -> bool {
        !self.eof
    }

    /// Read what stdin has (it said it has something: one read does not block).
    pub(crate) fn fill(&mut self) {
        let mut chunk = [0u8; 4096];
        // Safety: `chunk` is ours and its length is given.
        let n = unsafe { libc::read(libc::STDIN_FILENO, chunk.as_mut_ptr().cast(), chunk.len()) };
        match n {
            0 => self.eof = true,
            n if n > 0 => self.buf.extend_from_slice(&chunk[..n as usize]),
            _ => {}
        }
    }

    /// The whole lines read so far, as commands.
    pub(crate) fn take(&mut self) -> Vec<Command> {
        let mut out = Vec::new();
        while let Some(end) = self.buf.iter().position(|&b| b == b'\n') {
            let line: Vec<u8> = self.buf.drain(..=end).collect();
            let line = String::from_utf8_lossy(&line);
            match Command::parse(&line) {
                Some(cmd) => out.push(cmd),
                None => say(&format!("unknown command {:?}", line.trim())),
            }
        }
        out
    }
}

#[cfg(test)]
mod tests {
    use super::Command;

    #[test]
    fn a_line_is_a_command_or_nothing() {
        assert!(matches!(Command::parse("act close two"), Some(Command::Act(a, w)) if a == "close" && w == "two"));
        assert!(matches!(Command::parse("unlock"), Some(Command::Unlock)));
        assert!(matches!(Command::parse(" exit "), Some(Command::Exit)));
        assert!(Command::parse("act close").is_none());
        assert!(Command::parse("dance").is_none());
    }

    #[test]
    fn whole_lines_become_commands() {
        let mut s = super::Stdin::new();
        s.buf.extend_from_slice(b"unlock\nact close t");
        assert_eq!(s.take().len(), 1, "the half line waits");
        s.buf.extend_from_slice(b"wo\n");
        assert!(matches!(s.take().as_slice(), [Command::Act(_, w)] if w == "two"));
    }
}
