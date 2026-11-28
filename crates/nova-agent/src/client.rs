// SPDX-License-Identifier: FSL-1.1-ALv2
// Copyright (c) 2026 Sergey Nemesh <snemesh@gmail.com>
//! Talking to the `nova-agentd` service ([`crate::wire`]).

use crate::{
    session::Waker,
    wire::{Entry, Message, Request},
};
use std::{
    io::{self, BufReader, Write},
    net::Shutdown,
    os::unix::net::UnixStream,
    path::Path,
    sync::mpsc,
};

/// The entries of attached sessions, as `(session id, entry)`.
pub type Entries = mpsc::Receiver<(u64, Entry)>;

pub struct Client {
    stream: UnixStream,
    replies: mpsc::Receiver<Message>,
}

impl Client {
    /// Connect to the service at `socket` ([`crate::wire::socket_path`]).
    /// Entries of attached sessions arrive on the returned channel as
    /// `(session id, entry)`; `wake` is called after each and when the channel closes.
    pub fn connect(socket: &Path, wake: Option<Waker>) -> io::Result<(Client, Entries)> {
        Self::connect_with_pushes(socket, wake).map(|(client, entries, _)| (client, entries))
    }

    /// [`Client::connect`], and what the service sends this client by itself
    /// besides entries ([`Message::is_push`]: a talk's quick phrase) on the
    /// third channel; a push nobody takes is dropped, never taken for a reply.
    pub fn connect_with_pushes(socket: &Path, wake: Option<Waker>) -> io::Result<(Client, Entries, mpsc::Receiver<Message>)> {
        let stream = UnixStream::connect(socket)?;
        let (push_tx, pushes) = mpsc::channel();
        let reader = BufReader::new(stream.try_clone()?);
        let (reply_tx, replies) = mpsc::channel();
        let (entry_tx, entries) = mpsc::channel();
        std::thread::Builder::new().name("nova-agent-client".into()).spawn(move || {
            for line in nova_child::read::lines(reader, crate::wire::MAX_LINE) {
                let nova_child::read::Line::Text(line) = line else {
                    // Which reply it was cannot be told: the connection ends.
                    tracing::warn!("a line from nova-agentd past the limit; reconnecting");
                    break;
                };
                let sent = match read_line(&line) {
                    Some(Message::Entry { id, entry }) => entry_tx.send((id, entry)).is_ok(),
                    Some(push) if push.is_push() => {
                        let _ = push_tx.send(push);
                        true
                    }
                    Some(reply) => reply_tx.send(reply).is_ok(),
                    None => continue,
                };
                if !sent {
                    break;
                }
                if let Some(wake) = &wake {
                    wake();
                }
            }
            drop((entry_tx, push_tx, reply_tx));
            if let Some(wake) = &wake {
                wake();
            }
        })?;
        Ok((Client { stream, replies }, entries, pushes))
    }

    /// Send `req` and wait for its reply. A [`Message::Error`] reply comes
    /// back as an error.
    pub fn request(&mut self, req: &Request) -> io::Result<Message> {
        let mut line = serde_json::to_string(req).map_err(io::Error::other)?;
        line.push('\n');
        self.stream.write_all(line.as_bytes())?;
        match self.replies.recv() {
            Ok(Message::Error { message }) => Err(io::Error::other(message)),
            Ok(reply) => Ok(reply),
            Err(_) => Err(io::Error::new(io::ErrorKind::ConnectionAborted, "nova-agentd closed the connection")),
        }
    }
}

/// The reader thread holds a clone of the socket and would wait in `read`
/// forever, keeping the connection open on both sides: the service would
/// never see it end (#1111). Shutting the socket down ends the reader's
/// `read`, its clone goes with it, and the service sees the end.
impl Drop for Client {
    fn drop(&mut self) {
        let _ = self.stream.shutdown(Shutdown::Both);
    }
}

/// A line from the service. Entries come unasked, every other message
/// answers a request: an entry this build cannot read is skipped (`None`),
/// and any other line still answers its request, so that the next reply
/// is not taken for this one's.
fn read_line(line: &str) -> Option<Message> {
    match serde_json::from_str::<Message>(line) {
        Ok(msg) => Some(msg),
        Err(err) => {
            let kind = serde_json::from_str::<serde_json::Value>(line).ok().and_then(|v| v.get("kind").and_then(|k| k.as_str()).map(String::from));
            if kind.as_deref() == Some("entry") {
                tracing::warn!(%err, "an entry from nova-agentd this build cannot read");
                None
            } else {
                Some(Message::Error { message: format!("unreadable reply from nova-agentd: {err}") })
            }
        }
    }
}

#[cfg(test)]
mod tests {
    use super::*;
    use crate::wire::State;

    #[test]
    fn a_closed_stream_wakes_the_window_after_disconnect() {
        use std::{os::unix::net::UnixListener, sync::Arc, time::Duration};

        let dir = tempfile::tempdir().unwrap();
        let path = dir.path().join("agent.sock");
        let listener = UnixListener::bind(&path).unwrap();
        let (notified, wake) = mpsc::channel();
        let (_client, entries) = Client::connect(&path, Some(Arc::new(move || {
            let _ = notified.send(());
        }))).unwrap();
        let (peer, _) = listener.accept().unwrap();
        drop(peer);

        wake.recv_timeout(Duration::from_secs(5)).expect("the window wakes on EOF");
        assert!(matches!(entries.try_recv(), Err(mpsc::TryRecvError::Disconnected)));
    }

    #[test]
    fn an_unreadable_entry_is_skipped_and_never_taken_for_a_reply() {
        let entry = r#"{"kind":"entry","id":1,"entry":{"seq":3,"at":0,"item":{"type":"from_the_future"}}}"#;
        assert_eq!(read_line(entry), None);
        // An agent event a newer service knows (as a plan was once to older windows).
        let event = r#"{"kind":"entry","id":1,"entry":{"seq":4,"at":0,"item":{"type":"agent","event":{"type":"video","data":{"path":"/x"}}}}}"#;
        assert_eq!(read_line(event), None);
        let plan = r#"{"kind":"entry","id":1,"entry":{"seq":5,"at":0,"item":{"type":"agent","event":{"type":"plan","data":{"items":[{"text":"a","status":"done"}]}}}}}"#;
        assert!(matches!(read_line(plan), Some(Message::Entry { .. })), "and this build reads plans");
        // A reply of a kind unknown here still answers its request.
        assert_eq!(read_line(r#"{"kind":"progress","done":3}"#), Some(Message::Unknown));
        assert!(matches!(read_line("not json"), Some(Message::Error { .. })));
        assert_eq!(read_line(r#"{"kind":"ok"}"#), Some(Message::Ok));
    }

    /// Dropping a client closes its connection: the service sees the end and
    /// neither side keeps the descriptors. Without it every one-shot client
    /// (the dispatcher's tools, a connection per call) left one open (#1111).
    #[test]
    fn a_dropped_client_closes_its_connection() {
        use std::{io::Read, os::unix::net::UnixListener, time::Duration};
        let dir = std::env::temp_dir().join(format!("nova-agent-client-{}", std::process::id()));
        std::fs::create_dir_all(&dir).unwrap();
        let path = dir.join("agent.sock");
        let _ = std::fs::remove_file(&path);
        let listener = UnixListener::bind(&path).unwrap();
        const CLIENTS: usize = 20;
        let server = std::thread::spawn(move || {
            let mut ended = 0;
            for _ in 0..CLIENTS {
                let (mut conn, _) = listener.accept().unwrap();
                let mut line = String::new();
                let mut byte = [0u8; 1];
                while conn.read(&mut byte).unwrap() == 1 && byte[0] != b'\n' {
                    line.push(byte[0] as char);
                }
                conn.write_all(b"{\"kind\":\"ok\"}\n").unwrap();
                // A leaked connection never ends: the read would wait for
                // ever. Ten seconds is long past a drop on any machine.
                conn.set_read_timeout(Some(Duration::from_secs(10))).unwrap();
                if !matches!(conn.read(&mut byte), Ok(0)) {
                    break;
                }
                ended += 1;
            }
            ended
        });
        for _ in 0..CLIENTS {
            let Ok((mut client, _entries)) = Client::connect(&path, None) else { break };
            if client.request(&Request::List).is_err() {
                break;
            }
        }
        assert_eq!(server.join().unwrap(), CLIENTS, "every dropped client's connection ended");
        let _ = std::fs::remove_dir_all(&dir);
    }

    /// A quick phrase the service sends by itself comes on its own channel,
    /// before the reply it raced: the reply still answers the request.
    #[test]
    fn a_push_is_never_taken_for_a_reply() {
        use std::os::unix::net::UnixListener;
        let dir = std::env::temp_dir().join(format!("nova-agent-client-push-{}", std::process::id()));
        std::fs::create_dir_all(&dir).unwrap();
        let path = dir.join("agent.sock");
        let _ = std::fs::remove_file(&path);
        let listener = UnixListener::bind(&path).unwrap();
        let server = std::thread::spawn(move || {
            let (mut conn, _) = listener.accept().unwrap();
            let mut byte = [0u8; 1];
            while std::io::Read::read(&mut conn, &mut byte).unwrap() == 1 && byte[0] != b'\n' {}
            conn.write_all(b"{\"kind\":\"quick\",\"id\":3,\"turn\":1,\"text\":\"\xd0\x90\xd0\xb3\xd0\xb0\"}\n{\"kind\":\"ok\"}\n").unwrap();
        });
        let (mut client, _entries, pushes) = Client::connect_with_pushes(&path, None).unwrap();
        assert_eq!(client.request(&Request::List).unwrap(), Message::Ok, "the reply, not the push");
        assert_eq!(pushes.recv().unwrap(), Message::Quick { id: 3, turn: 1, text: "Ага".into(), about: 0 });
        server.join().unwrap();
        let _ = std::fs::remove_dir_all(&dir);
    }

    #[test]
    fn sessions_of_a_newer_or_older_service_are_read() {
        // A field the service added, a state it invented, fields it does not send.
        let line = r#"{"kind":"sessions","sessions":[{"id":7,"provider":"claude","cwd":"/home","state":"sleepwalking","pinned":true}]}"#;
        let Some(Message::Sessions { sessions, .. }) = read_line(line) else { panic!("{:?}", read_line(line)) };
        assert_eq!((sessions[0].id, sessions[0].state, sessions[0].title.as_str()), (7, State::Unknown, ""));
    }
}
