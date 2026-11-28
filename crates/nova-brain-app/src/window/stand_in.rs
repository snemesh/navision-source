// SPDX-License-Identifier: FSL-1.1-ALv2
// Copyright (c) 2026 Sergey Nemesh <snemesh@gmail.com>
//! A stand-in for nova-agentd in a window's test that answers the requests
//! the test holds only when the test says so: what the window shows while
//! its request is under way is then looked at with the answer still to
//! come, whatever the threads' order (#1348, #1362, #1366).
//!
//! A window on no service at all (`tests::window`) hears the refusal of a
//! request at any moment after the press that sent it, even inside the
//! press (`BrainWindow::event` takes in what was already answered): a test
//! that looks at the state between the press and the answer holds the
//! answer here.

use nova_agent::wire::{Message, Request};
use std::io::{BufRead, Write};
use std::path::PathBuf;
use std::sync::mpsc::{channel, Receiver, Sender};
use std::sync::{Arc, Mutex};

/// The service at [`Service::socket`]; its folder goes with it.
pub(super) struct Service {
    dir: PathBuf,
    go: Sender<()>,
}

impl Service {
    /// A service for the test `name`: a request `holds` says yes to waits
    /// for [`Service::answer`]; each is answered what `says` gives (`None`:
    /// refused, as every request the test does not care about). Followers
    /// are hung up on: they hear the service is away.
    pub(super) fn holding(name: &str, holds: fn(&Request) -> bool, says: fn(&Request) -> Option<Message>) -> Service {
        use std::os::unix::fs::DirBuilderExt;
        let dir = std::env::temp_dir().join(format!("nova-brain-stand-in-{name}-{}", std::process::id()));
        let _ = std::fs::remove_dir_all(&dir);
        std::fs::DirBuilder::new().recursive(true).mode(0o700).create(&dir).unwrap();
        let listener = std::os::unix::net::UnixListener::bind(dir.join("agent.sock")).unwrap();
        let (go, gone) = channel::<()>();
        let gone = Arc::new(Mutex::new(gone));
        // Ends with the test's process; a connection's thread with its window.
        std::thread::spawn(move || {
            for stream in listener.incoming() {
                let Ok(stream) = stream else { return };
                let gone = gone.clone();
                std::thread::spawn(move || serve(stream, &gone, holds, says));
            }
        });
        Service { dir, go }
    }

    pub(super) fn socket(&self) -> PathBuf {
        self.dir.join("agent.sock")
    }

    /// One held request is answered now (or, not asked yet, as soon as it is).
    pub(super) fn answer(&self) {
        self.go.send(()).expect("the stand-in service listens");
    }
}

impl Drop for Service {
    fn drop(&mut self) {
        let _ = std::fs::remove_dir_all(&self.dir);
    }
}

fn serve(stream: std::os::unix::net::UnixStream, gone: &Mutex<Receiver<()>>, holds: fn(&Request) -> bool, says: fn(&Request) -> Option<Message>) {
    let Ok(mut out) = stream.try_clone() else { return };
    for line in std::io::BufReader::new(stream).lines().map_while(Result::ok) {
        let request = serde_json::from_str::<Request>(&line).ok();
        if matches!(request, Some(Request::Watch | Request::FollowSessions | Request::History)) {
            return;
        }
        // The test's word, or its end (the sender dropped): answered either way.
        if request.as_ref().is_some_and(holds) {
            let _ = gone.lock().unwrap().recv();
        }
        let said = request.as_ref().and_then(says).unwrap_or_else(|| Message::Error { message: "не сейчас".into() });
        let _ = writeln!(out, "{}", serde_json::to_string(&said).unwrap());
    }
}

#[cfg(test)]
mod tests {
    use super::*;
    use std::os::unix::net::UnixStream;

    fn ask(to: &mut UnixStream, request: &Request) {
        writeln!(to, "{}", serde_json::to_string(request).unwrap()).unwrap();
    }

    #[test]
    fn a_held_request_is_answered_on_the_tests_word_and_the_rest_at_once() {
        let service = Service::holding("self", |r| matches!(r, Request::Projects), |r| matches!(r, Request::Projects).then_some(Message::Ok));
        let mut to = UnixStream::connect(service.socket()).unwrap();
        let mut lines = std::io::BufReader::new(to.try_clone().unwrap()).lines();
        ask(&mut to, &Request::List);
        assert!(lines.next().unwrap().unwrap().contains("не сейчас"), "not held, not the test's: refused at once");
        // The word before the request: the request it is for is answered when it comes.
        service.answer();
        ask(&mut to, &Request::Projects);
        assert_eq!(serde_json::from_str::<Message>(&lines.next().unwrap().unwrap()).ok(), Some(Message::Ok));
        // Held: nothing comes until the word; the request after it waits its turn behind.
        ask(&mut to, &Request::Projects);
        ask(&mut to, &Request::List);
        to.set_nonblocking(true).unwrap();
        let mut early = [0u8; 1];
        assert_eq!(std::io::Read::read(&mut to, &mut early).map_err(|e| e.kind()), Err(std::io::ErrorKind::WouldBlock), "held");
        to.set_nonblocking(false).unwrap();
        service.answer();
        assert_eq!(serde_json::from_str::<Message>(&lines.next().unwrap().unwrap()).ok(), Some(Message::Ok));
        assert!(lines.next().unwrap().unwrap().contains("не сейчас"));
        let dir = service.dir.clone();
        drop(service);
        assert!(!dir.exists(), "its folder goes with it");
    }
}
