// SPDX-License-Identifier: FSL-1.1-ALv2
// Copyright (c) 2026 Sergey Nemesh <snemesh@gmail.com>
//! YouTube Music's 👍 and 👎 through Pear Desktop's «API Server» plugin: a
//! local HTTP server (port 26538) with `like-state`, `like` and `dislike`.
//! It answers only to a client it has allowed: the first press asks for a
//! token (`/auth/nova-os`, and Pear asks the user in its own window), kept
//! in NovaOS's state folder for the next time. The plugin is off until the
//! user turns it on in Pear; until then the player takes no ratings and the
//! capsule shows no buttons. Plain HTTP/1.1 on the loopback, one request
//! per connection, with time limits.

use super::{Rater, Who};
use nova_media::Rating;
use std::{
    io::{Read, Write},
    net::{SocketAddr, TcpStream, ToSocketAddrs},
    path::PathBuf,
    time::Duration,
};

/// Where the plugin listens unless `NOVA_PEAR_API` says otherwise.
const ADDR: &str = "127.0.0.1:26538";
/// The name NovaOS asks Pear's permission under.
const CLIENT: &str = "nova-os";
/// How long a request may take; asking for a token waits for the user.
const QUICK: Duration = Duration::from_secs(2);
const ASK: Duration = Duration::from_secs(120);
/// Pear sets the rating on its page: it is read again after this.
const SETTLE: Duration = Duration::from_millis(300);
/// The longest answer read.
const MAX_ANSWER: u64 = 64 << 10;

pub struct Pear {
    addr: String,
    token_path: PathBuf,
    token: Option<String>,
}

impl Pear {
    pub fn new() -> Self {
        let addr = std::env::var("NOVA_PEAR_API").unwrap_or_else(|_| ADDR.into());
        let token_path = token_path();
        let token = std::fs::read_to_string(&token_path).ok().map(|t| t.trim().to_owned()).filter(|t| !t.is_empty());
        Self { addr, token_path, token }
    }

    fn request(&self, method: &str, path: &str, wait: Duration) -> Result<(u16, Vec<u8>), String> {
        let addr: SocketAddr = self.addr.to_socket_addrs().map_err(|e| e.to_string())?.next().ok_or("no address")?;
        let mut stream = TcpStream::connect_timeout(&addr, QUICK).map_err(|e| e.to_string())?;
        stream.set_read_timeout(Some(wait)).and_then(|()| stream.set_write_timeout(Some(QUICK))).map_err(|e| e.to_string())?;
        let auth = self.token.as_ref().map(|t| format!("Authorization: Bearer {t}\r\n")).unwrap_or_default();
        let head = format!("{method} {path} HTTP/1.1\r\nHost: {}\r\n{auth}Content-Length: 0\r\nConnection: close\r\n\r\n", self.addr);
        stream.write_all(head.as_bytes()).map_err(|e| e.to_string())?;
        let mut answer = Vec::new();
        stream.take(MAX_ANSWER).read_to_end(&mut answer).map_err(|e| e.to_string())?;
        parse(&answer)
    }

    /// Asks Pear for a token; true once there is one.
    fn ask(&mut self) -> bool {
        self.token = None;
        let token = match self.request("POST", &format!("/auth/{CLIENT}"), ASK) {
            Ok((200, body)) => serde_json::from_slice::<serde_json::Value>(&body).ok().and_then(|v| v["accessToken"].as_str().map(str::to_owned)),
            Ok((status, _)) => {
                tracing::info!(status, "Pear Desktop did not allow NovaOS to rate tracks");
                None
            }
            Err(err) => {
                tracing::debug!(%err, "cannot ask Pear Desktop for a token");
                None
            }
        };
        let Some(token) = token else { return false };
        if let Some(dir) = self.token_path.parent() {
            let _ = std::fs::create_dir_all(dir);
        }
        if let Err(err) = nova_paths::file::write_private(&self.token_path, token.as_bytes()) {
            tracing::warn!(%err, "cannot keep Pear Desktop's token");
        }
        self.token = Some(token);
        true
    }
}

impl Rater for Pear {
    fn takes(&self, who: &Who) -> bool {
        // Pear names itself «YouTube Music» on MPRIS; older builds `youtube-music`.
        [&who.name, &who.desktop, &who.bus].iter().any(|s| {
            let s = s.to_lowercase();
            s.contains("youtube") || s.contains("pear")
        })
    }

    fn read(&mut self) -> Option<Rating> {
        match self.request("GET", "/api/v1/like-state", QUICK) {
            Ok((200, body)) => Some(like_state(&body)),
            // The plugin is on but has not allowed NovaOS yet: the first press asks.
            Ok((401 | 403, _)) => Some(Rating::Indifferent),
            Ok((status, _)) => {
                tracing::debug!(status, "Pear Desktop's like-state");
                None
            }
            Err(_) => None,
        }
    }

    fn press(&mut self, rating: Rating) -> Option<Rating> {
        let path = match rating {
            Rating::Like => "/api/v1/like",
            Rating::Dislike => "/api/v1/dislike",
            Rating::Indifferent => return self.read(),
        };
        if self.token.is_none() && !self.ask() {
            return self.read();
        }
        let mut pressed = self.request("POST", path, QUICK);
        if matches!(pressed, Ok((401 | 403, _))) && self.ask() {
            pressed = self.request("POST", path, QUICK);
        }
        match &pressed {
            Ok((status, _)) => tracing::debug!(status, path, "pressed in Pear Desktop"),
            Err(err) => tracing::debug!(%err, path, "cannot press in Pear Desktop"),
        }
        std::thread::sleep(SETTLE);
        self.read()
    }
}

/// `$XDG_STATE_HOME/nova/pear-api-token`.
fn token_path() -> PathBuf {
    nova_paths::xdg::state_home().join("nova").join("pear-api-token")
}

/// `{"state": "LIKE" | "DISLIKE" | "INDIFFERENT" | null}`.
fn like_state(body: &[u8]) -> Rating {
    let state = serde_json::from_slice::<serde_json::Value>(body).ok().and_then(|v| v["state"].as_str().map(str::to_owned));
    match state.as_deref() {
        Some("LIKE") => Rating::Like,
        Some("DISLIKE") => Rating::Dislike,
        _ => Rating::Indifferent,
    }
}

/// An HTTP/1.1 answer: its status and body (chunks joined).
fn parse(answer: &[u8]) -> Result<(u16, Vec<u8>), String> {
    let split = answer.windows(4).position(|w| w == b"\r\n\r\n").ok_or("no end of the head")?;
    let head = String::from_utf8_lossy(&answer[..split]);
    let status = head.split(' ').nth(1).and_then(|s| s.parse::<u16>().ok()).ok_or("no status")?;
    let mut body = answer[split + 4..].to_vec();
    if head.lines().any(|l| l.to_ascii_lowercase().replace(' ', "") == "transfer-encoding:chunked") {
        body = unchunk(&body);
    }
    Ok((status, body))
}

fn unchunk(mut rest: &[u8]) -> Vec<u8> {
    let mut out = Vec::new();
    while let Some(eol) = rest.windows(2).position(|w| w == b"\r\n") {
        let size = usize::from_str_radix(String::from_utf8_lossy(&rest[..eol]).split(';').next().unwrap_or("").trim(), 16).unwrap_or(0);
        rest = &rest[eol + 2..];
        if size == 0 || size > rest.len() {
            break;
        }
        out.extend_from_slice(&rest[..size]);
        rest = rest.get(size + 2..).unwrap_or_default();
    }
    out
}

#[cfg(test)]
mod tests {
    use super::*;
    use std::{
        net::TcpListener,
        sync::{Arc, Mutex},
    };

    /// A Pear of its own: allows `nova-os`, toggles the rating on presses,
    /// refuses requests without the token; logs what it was asked.
    fn serve(allow: bool) -> (String, Arc<Mutex<Vec<String>>>) {
        let listener = TcpListener::bind("127.0.0.1:0").unwrap();
        let addr = listener.local_addr().unwrap().to_string();
        let log = Arc::new(Mutex::new(Vec::new()));
        let seen = log.clone();
        std::thread::spawn(move || {
            let mut state = "INDIFFERENT";
            for stream in listener.incoming() {
                let mut stream = stream.unwrap();
                let mut buf = [0u8; 2048];
                let n = stream.read(&mut buf).unwrap();
                let req = String::from_utf8_lossy(&buf[..n]).into_owned();
                let line = req.lines().next().unwrap_or("").to_owned();
                let authed = req.contains("Authorization: Bearer tok");
                seen.lock().unwrap().push(line.clone());
                let (status, body) = match (line.split(' ').nth(1).unwrap_or(""), authed) {
                    ("/auth/nova-os", _) if allow => ("200 OK", r#"{"accessToken":"tok"}"#.to_string()),
                    ("/auth/nova-os", _) => ("403 Forbidden", String::new()),
                    (_, false) => ("401 Unauthorized", String::new()),
                    ("/api/v1/like-state", true) => ("200 OK", format!(r#"{{"state":"{state}"}}"#)),
                    ("/api/v1/like", true) => {
                        state = if state == "LIKE" { "INDIFFERENT" } else { "LIKE" };
                        ("204 No Content", String::new())
                    }
                    ("/api/v1/dislike", true) => {
                        state = if state == "DISLIKE" { "INDIFFERENT" } else { "DISLIKE" };
                        ("204 No Content", String::new())
                    }
                    _ => ("404 Not Found", String::new()),
                };
                let _ = write!(stream, "HTTP/1.1 {status}\r\nContent-Length: {}\r\nConnection: close\r\n\r\n{body}", body.len());
            }
        });
        (addr, log)
    }

    fn pear(addr: &str, dir: &std::path::Path) -> Pear {
        Pear { addr: addr.into(), token_path: dir.join("pear-api-token"), token: None }
    }

    fn dir(name: &str) -> PathBuf {
        let d = std::env::temp_dir().join(format!("nova-mediad-pear-{name}-{}", std::process::id()));
        let _ = std::fs::remove_dir_all(&d);
        d
    }

    #[test]
    fn the_first_press_asks_for_a_token_and_keeps_it() {
        let (addr, log) = serve(true);
        let d = dir("allow");
        let mut p = pear(&addr, &d);
        assert_eq!(p.read(), Some(Rating::Indifferent), "not allowed yet: it takes ratings, the first press asks");
        assert_eq!(p.press(Rating::Like), Some(Rating::Like));
        assert_eq!(std::fs::read_to_string(d.join("pear-api-token")).unwrap(), "tok", "kept for the next time");
        let mode = std::os::unix::fs::PermissionsExt::mode(&std::fs::metadata(d.join("pear-api-token")).unwrap().permissions());
        assert_eq!(mode & 0o777, 0o600);
        assert_eq!(p.press(Rating::Like), Some(Rating::Indifferent), "👍 on 👍 takes it back");
        assert_eq!(p.press(Rating::Dislike), Some(Rating::Dislike));
        assert_eq!(log.lock().unwrap().iter().filter(|l| l.contains("/auth/")).count(), 1, "asked once");
        let _ = std::fs::remove_dir_all(d);
    }

    #[test]
    fn refused_or_absent_pear_takes_no_ratings() {
        let (addr, _) = serve(false);
        let d = dir("deny");
        let mut p = pear(&addr, &d);
        assert_eq!(p.press(Rating::Like), Some(Rating::Indifferent), "refused: nothing pressed, the buttons stay");
        assert!(!d.join("pear-api-token").exists());
        let closed = TcpListener::bind("127.0.0.1:0").unwrap().local_addr().unwrap().to_string();
        let mut gone = pear(&closed, &d);
        assert_eq!(gone.read(), None, "the plugin off: no ratings, no buttons");
        let who = |name: &str, desktop: &str| Who { name: name.into(), desktop: desktop.into(), bus: "org.mpris.MediaPlayer2.x".into() };
        assert!(gone.takes(&who("YouTube Music", "")) && gone.takes(&who("", "pear-desktop")));
        assert!(!gone.takes(&who("Firefox", "firefox")));
    }

    #[test]
    fn answers_are_read_with_chunks_too() {
        assert_eq!(parse(b"HTTP/1.1 204 No Content\r\n\r\n").unwrap(), (204, Vec::new()));
        let chunked = b"HTTP/1.1 200 OK\r\nTransfer-Encoding: chunked\r\n\r\n6\r\n{\"stat\r\n0a\r\ne\":\"LIKE\"}\r\n0\r\n\r\n";
        let (status, body) = parse(chunked).unwrap();
        assert_eq!((status, like_state(&body)), (200, Rating::Like));
        assert_eq!(like_state(br#"{"state":null}"#), Rating::Indifferent);
        assert!(parse(b"garbage").is_err());
    }
}
