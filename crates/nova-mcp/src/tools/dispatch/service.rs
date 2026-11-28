// SPDX-License-Identifier: FSL-1.1-ALv2
// Copyright (c) 2026 Sergey Nemesh <snemesh@gmail.com>
//! How the tools reach nova-agentd: one request, one reply of the kind
//! asked for. The tools depend on [`Service`]; [`Socket`] is the real
//! service, a stand-in answers in tests.
//!
//! #1594: `ask_later` and `task_mode` dropped the reply and told the model
//! «put off», «acts in mode…» whatever the service answered, and
//! `archive_asked` took a lost socket for «the user turned the autopilot
//! off». Every tool now asks through [`Ask::reply`] (a reply of the kind
//! it names) or [`Ask::done`] (a plain `Ok`): any other reply is an
//! honest error, and a refusal is told apart from a service that did not
//! answer ([`Failure`]). Nothing outside this file sends a request.

use nova_agent::{
    client::Client,
    wire::{Message, Request},
};
use std::{fmt, io, path::PathBuf};

/// Why a request got no reply of use.
#[derive(Debug, Clone, PartialEq, Eq)]
pub enum Failure {
    /// The service answered with an error ([`Message::Error`]): it read
    /// the request and said no.
    Refused(String),
    /// The service was not reached, or the connection broke before its
    /// reply: what it did is not known.
    Unreachable(String),
}

impl fmt::Display for Failure {
    fn fmt(&self, f: &mut fmt::Formatter<'_>) -> fmt::Result {
        match self {
            Failure::Refused(why) | Failure::Unreachable(why) => f.write_str(why),
        }
    }
}

impl From<Failure> for String {
    fn from(failure: Failure) -> String {
        failure.to_string()
    }
}

/// nova-agentd as the tools need it.
pub trait Service: Send + Sync {
    /// Send `req` and wait for its reply; a [`Message::Error`] comes back
    /// as [`Failure::Refused`]. Tools call [`Ask`], not this.
    fn request(&self, req: Request) -> Result<Message, Failure>;
}

/// Asking for a reply of one kind: the only way the tools talk to the service.
pub trait Ask {
    /// Send `req`; `pick` takes the reply it expects and gives any other
    /// back, which becomes an «unexpected reply» error.
    fn reply<T>(&self, req: Request, pick: impl FnOnce(Message) -> Result<T, Box<Message>>) -> Result<T, Failure>;

    /// Send `req`, which the service answers with a plain [`Message::Ok`].
    fn done(&self, req: Request) -> Result<(), Failure> {
        self.reply(req, |m| match m {
            Message::Ok => Ok(()),
            other => Err(Box::new(other)),
        })
    }
}

impl<S: Service + ?Sized> Ask for S {
    fn reply<T>(&self, req: Request, pick: impl FnOnce(Message) -> Result<T, Box<Message>>) -> Result<T, Failure> {
        pick(self.request(req)?).map_err(|other| Failure::Refused(unexpected(&other)))
    }
}

/// A reply the tool did not ask for (an older or newer service).
fn unexpected(m: &Message) -> String {
    format!("unexpected reply from nova-agentd: {m:?}")
}

/// The service on its socket: a connection per request, so calls on
/// different threads never wait on each other's replies.
pub struct Socket(pub PathBuf);

impl Service for Socket {
    fn request(&self, req: Request) -> Result<Message, Failure> {
        let unreachable = |e: io::Error| Failure::Unreachable(format!("nova-agentd does not answer at {} ({e})", self.0.display()));
        let (mut client, _entries) = Client::connect(&self.0, None).map_err(unreachable)?;
        // `Client::request` gives the service's own error as `ErrorKind::Other`; a broken
        // or closed connection has kinds of its own (`BrokenPipe`, `ConnectionAborted`…).
        client.request(&req).map_err(|e| match e.kind() {
            io::ErrorKind::Other => Failure::Refused(e.to_string()),
            _ => unreachable(e),
        })
    }
}

#[cfg(test)]
mod tests {
    use super::*;
    use std::io::{BufRead, BufReader, Write};
    use std::os::unix::net::UnixListener;

    /// A folder of its own, gone with the test.
    struct Dir(PathBuf);

    impl Drop for Dir {
        fn drop(&mut self) {
            let _ = std::fs::remove_dir_all(&self.0);
        }
    }

    /// A one-shot service at a socket of its own that answers the first
    /// request with `reply` (`None`: closes without a word).
    fn one_shot(reply: Option<Message>) -> (Socket, std::thread::JoinHandle<()>, Dir) {
        static N: std::sync::atomic::AtomicU32 = std::sync::atomic::AtomicU32::new(0);
        let n = N.fetch_add(1, std::sync::atomic::Ordering::Relaxed);
        let dir = Dir(std::env::temp_dir().join(format!("nova-mcp-agentd-{}-{n}", std::process::id())));
        std::fs::create_dir_all(&dir.0).unwrap();
        let path = dir.0.join("agentd.sock");
        let listener = UnixListener::bind(&path).unwrap();
        let serve = std::thread::spawn(move || {
            let (stream, _) = listener.accept().unwrap();
            let mut line = String::new();
            BufReader::new(stream.try_clone().unwrap()).read_line(&mut line).unwrap();
            if let Some(reply) = reply {
                let mut out = serde_json::to_string(&reply).unwrap();
                out.push('\n');
                (&stream).write_all(out.as_bytes()).unwrap();
            }
        });
        (Socket(path), serve, dir)
    }

    #[test]
    fn a_refusal_is_told_apart_from_a_service_that_did_not_answer() {
        let (socket, serve, _dir) = one_shot(Some(Message::Error { message: "no session 9".into() }));
        assert_eq!(socket.done(Request::Interrupt { id: 9 }), Err(Failure::Refused("no session 9".into())));
        serve.join().unwrap();
        let (socket, serve, _dir) = one_shot(None);
        assert!(matches!(socket.done(Request::Interrupt { id: 9 }), Err(Failure::Unreachable(_))), "closed before its reply");
        serve.join().unwrap();
        let gone = Socket("/nonexistent/nova-agentd.sock".into());
        assert!(matches!(gone.done(Request::List), Err(Failure::Unreachable(why)) if why.contains("does not answer")));
    }

    #[test]
    fn only_the_reply_asked_for_is_taken() {
        let (socket, serve, _dir) = one_shot(Some(Message::Created { id: 3 }));
        let Err(Failure::Refused(why)) = socket.done(Request::Interrupt { id: 3 }) else { panic!("Created is no Ok") };
        assert!(why.starts_with("unexpected reply from nova-agentd: Created"), "{why}");
        serve.join().unwrap();
    }

    /// The guard of #1594: no tool sends a request but through [`Ask`], so
    /// none can drop the reply it got.
    #[test]
    fn nothing_but_this_file_sends_a_request() {
        let tools = std::path::Path::new(env!("CARGO_MANIFEST_DIR")).join("src/tools");
        let mut files = vec![];
        for dir in [tools.clone(), tools.join("dispatch")] {
            files.extend(std::fs::read_dir(dir).unwrap().map(|e| e.unwrap().path()).filter(|p| p.extension().is_some_and(|x| x == "rs")));
        }
        for file in files.iter().filter(|f| !f.ends_with("dispatch/service.rs")) {
            let code = std::fs::read_to_string(file).unwrap();
            // Its tests' stand-ins implement `request`; the code above them may not call it.
            let code = code.split("#[cfg(test)]").next().unwrap();
            assert!(!code.contains("service.request("), "{} asks the service bypassing Ask::reply/done", file.display());
        }
    }
}
