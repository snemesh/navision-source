// SPDX-License-Identifier: FSL-1.1-ALv2
// Copyright (c) 2026 Sergey Nemesh <snemesh@gmail.com>
//! The DevTools connection of one test browser: a thread of its own reads
//! the browser's websocket (blocking — it sleeps until the browser says
//! something), hands each frame to the [`Tracker`] and sends back what it
//! asks for; the journal is shared with the tools behind a mutex held only
//! while a frame is taken in. When the browser goes, the thread notes it
//! and clears the throwaway profile once the browser has let go of it.

use super::{cdp::Tracker, journal::Journal, launch::clear};
use std::{
    io,
    net::{Shutdown, TcpStream},
    path::PathBuf,
    sync::{Arc, Condvar, Mutex, MutexGuard},
    thread::{self, JoinHandle},
    time::{Duration, SystemTime, UNIX_EPOCH},
};
use nova_devtools::{connect, TALK};
use tungstenite::{Message, WebSocket};

/// How long a browser that is gone may take to let go of its profile.
pub const LET_GO: Duration = Duration::from_secs(10);

/// The journal and a signal for each change of it.
pub struct Shared {
    journal: Mutex<Journal>,
    changed: Condvar,
}

impl Shared {
    pub fn new(journal: Journal) -> Arc<Shared> {
        Arc::new(Shared { journal: Mutex::new(journal), changed: Condvar::new() })
    }

    pub fn journal(&self) -> MutexGuard<'_, Journal> {
        self.journal.lock().unwrap_or_else(|e| e.into_inner())
    }

    /// Wait until `ready` holds for the journal or `limit` passes.
    pub fn wait(&self, limit: Duration, ready: impl Fn(&Journal) -> bool) -> bool {
        let j = self.journal();
        let (j, _) = self.changed.wait_timeout_while(j, limit, |j| !ready(j)).unwrap_or_else(|e| e.into_inner());
        ready(&j)
    }

    fn changed(&self) {
        self.changed.notify_all();
    }
}

/// Milliseconds since the epoch, now.
pub fn now_ms() -> u64 {
    SystemTime::now().duration_since(UNIX_EPOCH).map_or(0, |d| d.as_millis() as u64)
}

/// The reading thread of a browser.
pub struct Client {
    /// The same socket the thread reads, to cut it if the browser hangs.
    socket: TcpStream,
    thread: Option<JoinHandle<()>>,
}

impl Client {
    /// Connect to the browser's DevTools at `port`/`path` and follow it
    /// into `shared`; `profile` is removed once the browser (process `pid`)
    /// is gone.
    pub fn follow(port: u16, path: &str, shared: Arc<Shared>, profile: PathBuf, pid: Option<u32>) -> Result<Client, String> {
        let mut tracker = Tracker::new();
        let mut ws = connect(port, path)?;
        for c in tracker.start() {
            ws.send(Message::text(c)).map_err(|e| format!("DevTools: {e}"))?;
        }
        let socket = ws.get_ref().try_clone().map_err(|e| format!("DevTools: {e}"))?;
        let thread = thread::Builder::new()
            .name("nova-mcp-cdp".into())
            .spawn(move || {
                let why = read(&mut ws, &mut tracker, &shared);
                shared.journal().ended.get_or_insert((now_ms(), why));
                shared.changed();
                drop(ws);
                clear(&profile, pid, LET_GO);
            })
            .map_err(|e| format!("cannot start the DevTools thread: {e}"))?;
        Ok(Client { socket, thread: Some(thread) })
    }

    /// Wait up to `limit` for the thread to see the browser go; past it,
    /// cut the connection. True when the browser went by itself.
    pub fn end(mut self, shared: &Shared, limit: Duration) -> bool {
        let went = shared.wait(limit, |j| j.ended.is_some());
        if !went {
            let _ = self.socket.shutdown(Shutdown::Both);
        }
        if let Some(t) = self.thread.take() {
            let _ = t.join();
        }
        went
    }
}

/// Frames until the browser goes → why it went.
fn read(ws: &mut WebSocket<TcpStream>, tracker: &mut Tracker, shared: &Shared) -> String {
    loop {
        let text = match ws.read() {
            Ok(Message::Text(t)) => t,
            Ok(Message::Close(_)) => return "the browser closed DevTools".into(),
            Ok(_) => continue,
            Err(tungstenite::Error::ConnectionClosed | tungstenite::Error::AlreadyClosed) => return "the browser closed".into(),
            Err(tungstenite::Error::Io(e)) if e.kind() == io::ErrorKind::UnexpectedEof || e.kind() == io::ErrorKind::ConnectionReset => return "the browser closed".into(),
            Err(e) => return format!("DevTools: {e}"),
        };
        let out = tracker.feed(text.as_str(), &mut shared.journal(), now_ms());
        shared.changed();
        for c in out {
            if let Err(e) = ws.send(Message::text(c)) {
                return format!("DevTools: {e}");
            }
        }
    }
}

/// Ask the browser to close (`Browser.close`) on a connection of its own,
/// so the reading thread need not be interrupted.
pub fn close_browser(port: u16, path: &str) -> Result<(), String> {
    let mut ws = connect(port, path)?;
    ws.get_ref().set_read_timeout(Some(TALK)).map_err(|e| e.to_string())?;
    ws.send(Message::text(r#"{"id":1,"method":"Browser.close","params":{}}"#)).map_err(|e| format!("DevTools: {e}"))?;
    // The answer, or the browser going first: either way it heard.
    loop {
        match ws.read() {
            Ok(Message::Text(t)) if serde_json::from_str::<serde_json::Value>(t.as_str()).is_ok_and(|v| v["id"] == 1) => return Ok(()),
            Ok(_) => {}
            Err(tungstenite::Error::Io(e)) if matches!(e.kind(), io::ErrorKind::WouldBlock | io::ErrorKind::TimedOut) => return Err("the browser did not answer Browser.close".into()),
            Err(_) => return Ok(()),
        }
    }
}
