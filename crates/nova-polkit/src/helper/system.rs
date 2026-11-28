// SPDX-License-Identifier: FSL-1.1-ALv2
// Copyright (c) 2026 Sergey Nemesh <snemesh@gmail.com>
//! The helper as the system has it: polkit 127's socket-activated one on
//! `/run/polkit/agent-helper.socket` (user name and cookie as the first two
//! lines, the conversation on the same socket), else the setuid program
//! `polkit-agent-helper-1 USER` with the cookie on stdin. Each
//! conversation reads on a thread of its own and ends with it.

use super::{protocol, Conversation, Event, Sink, Transport};
use crate::Secret;
use std::{
    io::{self, BufRead, BufReader, Read, Write},
    os::unix::net::UnixStream,
    path::PathBuf,
    process::{Child, ChildStdin, Command, Stdio},
};

/// Where polkit 127 listens for agents (`polkit-agent-helper.socket`).
pub const SOCKET: &str = "/run/polkit/agent-helper.socket";
/// The setuid helper of older polkits, by distribution layout.
pub const PROGRAMS: [&str; 2] = ["/usr/lib/polkit-1/polkit-agent-helper-1", "/usr/libexec/polkit-agent-helper-1"];

/// Longest line read from the helper; PAM messages are short.
const MAX_LINE: u64 = 16 * 1024;

/// The helper of this system.
#[derive(Debug, Clone)]
pub struct SystemHelper {
    pub socket: PathBuf,
    pub programs: Vec<PathBuf>,
}

impl Default for SystemHelper {
    fn default() -> Self {
        Self { socket: SOCKET.into(), programs: PROGRAMS.iter().map(PathBuf::from).collect() }
    }
}

impl Transport for SystemHelper {
    fn start(&mut self, user: &str, cookie: &str, sink: Sink) -> io::Result<Box<dyn Conversation>> {
        if user.contains('\n') || cookie.contains('\n') {
            return Err(io::Error::new(io::ErrorKind::InvalidInput, "a newline in the user name or cookie"));
        }
        if self.socket.exists() {
            match UnixStream::connect(&self.socket) {
                Ok(stream) => return start_socket(stream, user, cookie, sink),
                // As polkit's own agent library does: fall back to the program.
                Err(err) => tracing::warn!(%err, socket = %self.socket.display(), "cannot reach the polkit helper socket, trying the setuid helper"),
            }
        }
        let program = self.programs.iter().find(|p| p.is_file()).ok_or_else(|| io::Error::new(io::ErrorKind::NotFound, "no polkit-agent-helper-1"))?;
        start_program(program, user, cookie, sink)
    }
}

fn start_socket(stream: UnixStream, user: &str, cookie: &str, sink: Sink) -> io::Result<Box<dyn Conversation>> {
    let mut writer = stream.try_clone()?;
    writer.write_all(format!("{user}\n{cookie}\n").as_bytes())?;
    std::thread::Builder::new().name("polkit-helper".into()).spawn(move || read_lines(stream, &sink))?;
    tracing::debug!("polkit helper: socket");
    Ok(Box::new(SocketConversation { stream: writer, stopped: false }))
}

fn start_program(program: &std::path::Path, user: &str, cookie: &str, sink: Sink) -> io::Result<Box<dyn Conversation>> {
    let mut child = Command::new(program).arg(user).stdin(Stdio::piped()).stdout(Stdio::piped()).stderr(Stdio::inherit()).spawn()?;
    let (Some(mut stdin), Some(stdout)) = (child.stdin.take(), child.stdout.take()) else {
        let _ = child.kill();
        let _ = child.wait();
        return Err(io::Error::other("no pipes to the polkit helper"));
    };
    if let Err(err) = stdin.write_all(format!("{cookie}\n").as_bytes()) {
        let _ = child.kill();
        let _ = child.wait();
        return Err(err);
    }
    std::thread::Builder::new().name("polkit-helper".into()).spawn(move || read_lines(stdout, &sink))?;
    tracing::debug!(pid = child.id(), "polkit helper: setuid program");
    Ok(Box::new(ProgramConversation { child, stdin: Some(stdin) }))
}

/// Reads the helper's lines until it ends; a helper that ends without
/// `SUCCESS` or `FAILURE` is [`Event::Gone`].
fn read_lines(from: impl Read, sink: &Sink) {
    let mut reader = BufReader::new(from);
    let mut buf = Vec::new();
    loop {
        buf.clear();
        match (&mut reader).take(MAX_LINE).read_until(b'\n', &mut buf) {
            Ok(0) | Err(_) => break,
            Ok(_) => {
                while buf.last().is_some_and(|b| *b == b'\n' || *b == b'\r') {
                    buf.pop();
                }
                let line = protocol::parse(&String::from_utf8_lossy(&buf));
                tracing::debug!(?line, "polkit helper says");
                let last = matches!(line, protocol::Line::Success | protocol::Line::Failure);
                sink(Event::Line(line));
                if last {
                    return;
                }
            }
        }
    }
    sink(Event::Gone);
}

struct SocketConversation {
    stream: UnixStream,
    stopped: bool,
}

impl Conversation for SocketConversation {
    fn answer(&mut self, secret: &Secret) -> io::Result<()> {
        self.stream.write_all(&secret.line())
    }

    fn stop(&mut self) {
        if !std::mem::replace(&mut self.stopped, true) {
            // The helper reads end of file, fails PAM's conversation and exits.
            let _ = self.stream.shutdown(std::net::Shutdown::Both);
        }
    }
}

impl Drop for SocketConversation {
    fn drop(&mut self) {
        self.stop();
    }
}

struct ProgramConversation {
    child: Child,
    stdin: Option<ChildStdin>,
}

impl Conversation for ProgramConversation {
    fn answer(&mut self, secret: &Secret) -> io::Result<()> {
        match &mut self.stdin {
            Some(stdin) => stdin.write_all(&secret.line()),
            None => Err(io::Error::new(io::ErrorKind::BrokenPipe, "the helper was stopped")),
        }
    }

    fn stop(&mut self) {
        self.stdin = None;
        // Already gone by itself: kill fails harmlessly; wait reaps it either way.
        let _ = self.child.kill();
        let _ = self.child.wait();
    }
}

impl Drop for ProgramConversation {
    fn drop(&mut self) {
        self.stop();
    }
}

#[cfg(test)]
mod tests {
    use super::*;
    use crate::helper::Line;
    use std::sync::mpsc;

    fn sink() -> (Sink, mpsc::Receiver<Event>) {
        let (tx, rx) = mpsc::channel();
        (Box::new(move |e| drop(tx.send(e))), rx)
    }

    #[test]
    fn the_socket_helper_hears_user_and_cookie_then_the_password() {
        let (ours, mut theirs) = UnixStream::pair().unwrap();
        let (sink, events) = sink();
        let mut conv = start_socket(ours, "demo", "cookie-1", sink).unwrap();
        const EXPECTED: &[u8] = b"demo\ncookie-1\n";
        let mut head = [0u8; EXPECTED.len()];
        theirs.read_exact(&mut head).unwrap();
        assert_eq!(head.as_slice(), EXPECTED);
        theirs.write_all(b"PAM_PROMPT_ECHO_OFF Password: \n").unwrap();
        assert_eq!(events.recv().unwrap(), Event::Line(Line::Secret("Password: ".into())));
        let mut pw = Secret::new();
        pw.insert(0, 'x');
        conv.answer(&pw).unwrap();
        let mut answer = [0u8; 2];
        theirs.read_exact(&mut answer).unwrap();
        assert_eq!(&answer, b"x\n");
        theirs.write_all(b"SUCCESS\n").unwrap();
        assert_eq!(events.recv().unwrap(), Event::Line(Line::Success));
        assert!(events.recv().is_err(), "nothing after the last word: the reader is done");
    }

    #[test]
    fn a_stopped_conversation_cuts_the_helper_off() {
        let (ours, mut theirs) = UnixStream::pair().unwrap();
        let (sink, events) = sink();
        let mut conv = start_socket(ours, "u", "c", sink).unwrap();
        conv.stop();
        let mut rest = Vec::new();
        theirs.read_to_end(&mut rest).unwrap();
        assert_eq!(rest, b"u\nc\n", "the helper sees the end of its input");
        assert_eq!(events.recv().unwrap(), Event::Gone);
    }

    #[test]
    fn the_setuid_helper_gets_the_cookie_on_stdin() {
        // A stand-in for the setuid helper: echoes its first input line
        // back as a PAM message, then fails.
        let dir = std::env::temp_dir().join(format!("nova-polkit-test-{}", std::process::id()));
        std::fs::create_dir_all(&dir).unwrap();
        let fake = dir.join("helper");
        std::fs::write(&fake, "#!/bin/sh\nread c\necho \"PAM_TEXT_INFO $1:$c\"\necho FAILURE\n").unwrap();
        std::fs::set_permissions(&fake, std::os::unix::fs::PermissionsExt::from_mode(0o755)).unwrap();
        let mut helper = SystemHelper { socket: dir.join("no-socket"), programs: vec![dir.join("missing"), fake] };
        let (sink, events) = sink();
        let _conv = helper.start("demo", "k-42", sink).unwrap();
        assert_eq!(events.recv().unwrap(), Event::Line(Line::Info("demo:k-42".into())));
        assert_eq!(events.recv().unwrap(), Event::Line(Line::Failure));
        let _ = std::fs::remove_dir_all(&dir);
    }

    #[test]
    fn newlines_cannot_smuggle_lines_in() {
        let mut helper = SystemHelper { socket: "/nonexistent".into(), programs: vec![] };
        assert!(helper.start("a\nb", "c", Box::new(|_| {})).is_err());
    }
}
