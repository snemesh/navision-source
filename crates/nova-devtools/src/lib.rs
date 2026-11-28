// SPDX-License-Identifier: FSL-1.1-ALv2
// Copyright (c) 2026 Sergey Nemesh <snemesh@gmail.com>
//! A Chrome's DevTools, for the programs of NovaOS that start a browser of
//! their own and look into it: where its DevTools listen (the
//! `DevToolsActivePort` file `--remote-debugging-port=0` writes into its
//! profile), the websocket to them, and a [`Session`] that asks commands
//! and hands out the events between their answers.
//!
//! Its users: `nova-mcp`'s test browser (the agents' eyes) and the
//! Помощник's «Превью» browser (an element picked on the page goes to the
//! chat). Each reads on a thread of its own: a [`Session`] blocks.

use serde_json::{json, Value};
use std::{
    collections::VecDeque,
    fs, io,
    net::TcpStream,
    path::Path,
    time::{Duration, Instant},
};
use tungstenite::{Message, WebSocket};

/// The file a browser started with `--remote-debugging-port=0` writes
/// into its profile: the port it took, and its websocket's path.
pub const PORT_FILE: &str = "DevToolsActivePort";

/// How long connecting and a command's answer may take. Why: DevTools on
/// this machine answers a command at once (a screenshot of a page takes
/// well under a second); past this the browser is hung, and the caller
/// says so rather than wait with it.
pub const TALK: Duration = Duration::from_secs(5);

/// Where DevTools listen, from the text of [`PORT_FILE`]: the port on the
/// first line, the browser's websocket path on the second. `None` while
/// the file is not complete.
pub fn active_port(text: &str) -> Option<(u16, String)> {
    let mut lines = text.lines();
    let port = lines.next()?.trim().parse::<u16>().ok().filter(|&p| p > 0)?;
    let path = lines.next()?.trim();
    path.starts_with("/devtools/browser/").then(|| (port, path.to_string()))
}

/// Where the browser of `profile` listens, if it wrote it down. (A browser
/// that is gone leaves the file behind: connecting then fails.)
pub fn listening(profile: &Path) -> Option<(u16, String)> {
    active_port(&fs::read_to_string(profile.join(PORT_FILE)).ok()?)
}

/// Whether a browser runs with `profile`: its `SingletonSocket` (a link
/// into `/tmp`, where it listens for a second start with the same profile)
/// takes a connection. Unlike its pid, this holds from another pid
/// namespace: a browser an agent starts runs in a cage of its own, which a
/// caged agent's `/proc` does not show (#808). The browser only logs the
/// empty message ("Invalid socket message"), and a dead one's socket
/// refuses at once.
pub fn running(profile: &Path) -> bool {
    std::os::unix::net::UnixStream::connect(profile.join("SingletonSocket")).is_ok()
}

/// Give a profile NovaOS's own window frame (Chrome's «system title bar»,
/// as `scripts/nova-browser` does for the user's profile) unless it has
/// preferences already: a running browser rewrites them, and a profile
/// kept between starts keeps what was set in it.
pub fn own_frame(profile: &Path) -> io::Result<()> {
    let prefs = profile.join("Default/Preferences");
    if prefs.exists() {
        return Ok(());
    }
    fs::create_dir_all(profile.join("Default"))?;
    fs::write(prefs, r#"{"browser":{"custom_chrome_frame":false}}"#)
}

/// A websocket to DevTools at `port`/`path` on this machine. Connecting is
/// bounded by [`TALK`]; reading from it then waits until the browser speaks.
pub fn connect(port: u16, path: &str) -> Result<WebSocket<TcpStream>, String> {
    let fail = |e: &dyn std::fmt::Display| format!("DevTools on port {port}: {e}");
    let stream = TcpStream::connect(("127.0.0.1", port)).map_err(|e| fail(&e))?;
    stream.set_read_timeout(Some(TALK)).map_err(|e| fail(&e))?;
    let (ws, _) = tungstenite::client(format!("ws://127.0.0.1:{port}{path}"), stream).map_err(|e| fail(&e))?;
    ws.get_ref().set_read_timeout(None).map_err(|e| fail(&e))?;
    Ok(ws)
}

/// A command as DevTools reads it; `session` is a page attached with
/// `Target.attachToTarget` (`flatten`), none for the browser itself.
pub fn command(id: u64, session: Option<&str>, method: &str, params: Value) -> String {
    let mut c = json!({"id": id, "method": method, "params": params});
    if let Some(s) = session {
        c["sessionId"] = s.into();
    }
    c.to_string()
}

/// What a frame is: the answer to command `id` (its result, or the error
/// it says), an event, or neither (another command's answer).
#[derive(Debug, PartialEq)]
pub enum Frame {
    Answer(Result<Value, String>),
    Event(Value),
    Other,
}

/// Read `frame` while waiting for the answer to `id`.
pub fn frame(frame: &str, id: u64) -> Frame {
    let Ok(v) = serde_json::from_str::<Value>(frame) else { return Frame::Other };
    if v.get("method").is_some() {
        return Frame::Event(v);
    }
    if v["id"].as_u64() != Some(id) {
        return Frame::Other;
    }
    match v.get("error") {
        Some(e) => Frame::Answer(Err(e["message"].as_str().map_or_else(|| e.to_string(), String::from))),
        None => Frame::Answer(Ok(v.get("result").cloned().unwrap_or(Value::Null))),
    }
}

/// Commands and events on one DevTools connection.
pub struct Session {
    ws: WebSocket<TcpStream>,
    last: u64,
    /// Events that came while a command waited for its answer.
    events: VecDeque<Value>,
}

impl Session {
    pub fn open(port: u16, path: &str) -> Result<Session, String> {
        Ok(Session { ws: connect(port, path)?, last: 0, events: VecDeque::new() })
    }

    /// The connection's socket: shutting it down ends a wait in
    /// [`Session::event`] from another thread.
    pub fn socket(&self) -> io::Result<TcpStream> {
        self.ws.get_ref().try_clone()
    }

    /// Ask `method` of the browser or of the page of `session`; its result.
    /// The answer may take [`TALK`].
    pub fn call(&mut self, session: Option<&str>, method: &str, params: Value) -> Result<Value, String> {
        self.call_within(TALK, session, method, params)
    }

    /// [`Session::call`] with the answer due `limit` after the command went:
    /// events that keep coming meanwhile are kept and do not put it off.
    fn call_within(&mut self, limit: Duration, session: Option<&str>, method: &str, params: Value) -> Result<Value, String> {
        self.last += 1;
        let id = self.last;
        self.ws.send(Message::text(command(id, session, method, params))).map_err(|e| format!("DevTools: {e}"))?;
        let due = Instant::now() + limit;
        let silent = || format!("{method}: the browser did not answer in {} s", limit.as_secs_f32());
        let answer = loop {
            // What is left of the limit, for the next frame alone.
            let left = due.saturating_duration_since(Instant::now());
            if left.is_zero() {
                break Err(silent());
            }
            self.ws.get_ref().set_read_timeout(Some(left)).map_err(|e| format!("DevTools: {e}"))?;
            match self.read() {
                Ok(text) => match frame(&text, id) {
                    Frame::Answer(a) => break a.map_err(|e| format!("{method}: {e}")),
                    Frame::Event(e) => self.events.push_back(e),
                    Frame::Other => {}
                },
                Err(Gone::Silent) => break Err(silent()),
                Err(Gone::Closed(e)) => break Err(e),
            }
        };
        let _ = self.ws.get_ref().set_read_timeout(None);
        answer
    }

    /// The next event: one that came meanwhile, else the next the browser
    /// sends, however long that takes. An error when the connection ends.
    pub fn event(&mut self) -> Result<Value, String> {
        if let Some(e) = self.events.pop_front() {
            return Ok(e);
        }
        loop {
            match self.read() {
                Ok(text) => {
                    if let Frame::Event(e) = frame(&text, 0) {
                        return Ok(e);
                    }
                }
                Err(Gone::Closed(e)) => return Err(e),
                // No limit is set while waiting for an event.
                Err(Gone::Silent) => {}
            }
        }
    }

    /// The next text frame.
    fn read(&mut self) -> Result<String, Gone> {
        let closed = |why: &str| Gone::Closed(why.into());
        loop {
            match self.ws.read() {
                Ok(Message::Text(t)) => return Ok(t.as_str().to_string()),
                Ok(Message::Close(_)) => return Err(closed("the browser closed DevTools")),
                Ok(_) => {}
                Err(tungstenite::Error::ConnectionClosed | tungstenite::Error::AlreadyClosed) => return Err(closed("the browser closed")),
                Err(tungstenite::Error::Io(e)) => {
                    return Err(match e.kind() {
                        io::ErrorKind::WouldBlock | io::ErrorKind::TimedOut => Gone::Silent,
                        io::ErrorKind::UnexpectedEof | io::ErrorKind::ConnectionReset => closed("the browser closed"),
                        _ => Gone::Closed(format!("DevTools: {e}")),
                    });
                }
                Err(e) => return Err(Gone::Closed(format!("DevTools: {e}"))),
            }
        }
    }
}

/// Why no frame was read.
enum Gone {
    /// Nothing within the read limit.
    Silent,
    /// The connection ended, and why.
    Closed(String),
}

#[cfg(test)]
mod tests {
    use super::*;
    use std::net::TcpListener;

    #[test]
    fn the_port_file_is_read_only_when_complete() {
        assert_eq!(active_port("41231\n/devtools/browser/6a1f\n"), Some((41231, "/devtools/browser/6a1f".into())));
        assert_eq!(active_port("41231\n"), None, "half written");
        assert_eq!(active_port(""), None);
        assert_eq!(active_port("0\n/devtools/browser/x"), None);
        assert_eq!(active_port("x\n/devtools/browser/x"), None);
        assert_eq!(active_port("1\n/json"), None);
    }

    #[test]
    fn a_profile_gets_the_frame_once() {
        let dir = std::env::temp_dir().join(format!("nova-devtools-frame-{}", std::process::id()));
        let _ = fs::remove_dir_all(&dir);
        own_frame(&dir).unwrap();
        assert!(fs::read_to_string(dir.join("Default/Preferences")).unwrap().contains("custom_chrome_frame"));
        fs::write(dir.join("Default/Preferences"), "{\"kept\":1}").unwrap();
        own_frame(&dir).unwrap();
        assert_eq!(fs::read_to_string(dir.join("Default/Preferences")).unwrap(), "{\"kept\":1}", "what the browser wrote stays");
        assert_eq!(listening(&dir), None);
        fs::write(dir.join(PORT_FILE), "9222\n/devtools/browser/a\n").unwrap();
        assert_eq!(listening(&dir), Some((9222, "/devtools/browser/a".into())));
        fs::remove_dir_all(&dir).unwrap();
    }

    /// Its socket answers while it listens, from any pid namespace; a
    /// socket left by a browser that is gone refuses (#808).
    #[test]
    fn a_running_browser_is_told_by_its_singleton_socket() {
        let dir = std::env::temp_dir().join(format!("nova-devtools-running-{}", std::process::id()));
        let _ = fs::remove_dir_all(&dir);
        fs::create_dir_all(&dir).unwrap();
        assert!(!running(&dir), "no socket");
        let socket = dir.join("socket");
        let listener = std::os::unix::net::UnixListener::bind(&socket).unwrap();
        std::os::unix::fs::symlink(&socket, dir.join("SingletonSocket")).unwrap();
        assert!(running(&dir));
        // The browser is gone: its listener is shut, not only dropped. A
        // child that a test of this process forks holds a copy of every fd
        // until it execs, and a listener with a copy open still answers
        // (#1210, as #1152); one shut for reading refuses at once (Linux,
        // `ECONNREFUSED`). The copy kept here is that child's.
        let forked = listener.try_clone().unwrap();
        // shutdown(2) is the socket's, listening or not: std has it on a stream.
        let socket = std::os::unix::net::UnixStream::from(std::os::fd::OwnedFd::from(listener));
        socket.shutdown(std::net::Shutdown::Both).unwrap();
        drop(socket);
        assert!(!running(&dir), "the socket of a browser that is gone");
        drop(forked);
        fs::remove_dir_all(&dir).unwrap();
    }

    #[test]
    fn frames_are_told_apart() {
        assert_eq!(command(3, Some("S"), "DOM.enable", json!({})), r#"{"id":3,"method":"DOM.enable","params":{},"sessionId":"S"}"#);
        assert_eq!(frame(r#"{"id":3,"result":{"a":1}}"#, 3), Frame::Answer(Ok(json!({"a":1}))));
        assert_eq!(frame(r#"{"id":3,"error":{"code":-32000,"message":"No node"}}"#, 3), Frame::Answer(Err("No node".into())));
        assert_eq!(frame(r#"{"id":2,"result":{}}"#, 3), Frame::Other);
        assert!(matches!(frame(r#"{"method":"Overlay.inspectNodeRequested","params":{}}"#, 3), Frame::Event(_)));
        assert_eq!(frame("not json", 3), Frame::Other);
    }

    /// A stand-in DevTools: answers each command with its method, after an
    /// event, and then says one more event.
    #[test]
    fn a_session_asks_and_keeps_the_events_between() {
        let listener = TcpListener::bind("127.0.0.1:0").unwrap();
        let port = listener.local_addr().unwrap().port();
        let server = std::thread::spawn(move || {
            let (stream, _) = listener.accept().unwrap();
            let mut ws = tungstenite::accept(stream).unwrap();
            let Ok(Message::Text(c)) = ws.read() else { panic!("a command") };
            let c: Value = serde_json::from_str(c.as_str()).unwrap();
            ws.send(Message::text(r#"{"method":"Page.loadEventFired","params":{}}"#)).unwrap();
            ws.send(Message::text(json!({"id": c["id"], "result": {"said": c["method"]}}).to_string())).unwrap();
            ws.send(Message::text(r#"{"method":"Overlay.inspectNodeRequested","params":{"backendNodeId":7}}"#)).unwrap();
            let _ = ws.read();
        });
        let mut s = Session::open(port, "/devtools/browser/x").unwrap();
        assert_eq!(s.call(None, "Target.getTargets", json!({})).unwrap(), json!({"said": "Target.getTargets"}));
        assert_eq!(s.event().unwrap()["method"], "Page.loadEventFired", "the one that came meanwhile first");
        assert_eq!(s.event().unwrap()["params"]["backendNodeId"], 7);
        s.socket().unwrap().shutdown(std::net::Shutdown::Both).unwrap();
        assert!(s.event().is_err(), "cut: the wait ends");
        server.join().unwrap();
    }

    /// #2622: a browser that keeps sending events and never answers held
    /// `call` for as long as the events came: the limit was each frame's.
    #[test]
    fn a_command_never_answered_ends_at_its_limit_though_events_flow() {
        let listener = TcpListener::bind("127.0.0.1:0").unwrap();
        let port = listener.local_addr().unwrap().port();
        let server = std::thread::spawn(move || {
            let (stream, _) = listener.accept().unwrap();
            let mut ws = tungstenite::accept(stream).unwrap();
            let _ = ws.read();
            // An event every 100 ms for 4 s, each well within the limit, and no answer.
            for _ in 0..40 {
                if ws.send(Message::text(r#"{"method":"Network.dataReceived","params":{}}"#)).is_err() {
                    return;
                }
                std::thread::sleep(Duration::from_millis(100)); // not a wait: the pace of the stand-in's events
            }
        });
        let mut s = Session::open(port, "/devtools/browser/x").unwrap();
        let started = Instant::now();
        let got = s.call_within(Duration::from_millis(400), None, "Page.captureScreenshot", json!({}));
        let took = started.elapsed();
        s.socket().unwrap().shutdown(std::net::Shutdown::Both).unwrap();
        server.join().unwrap();
        assert!(got.as_ref().is_err_and(|e| e.contains("did not answer")), "{got:?}");
        assert!(took < Duration::from_secs(2), "the limit is 0.4 s, the call took {took:?}");
        assert!(s.events.len() >= 2, "the events that came meanwhile are kept");
    }
}
