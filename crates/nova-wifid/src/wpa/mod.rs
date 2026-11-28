// SPDX-License-Identifier: FSL-1.1-ALv2
// Copyright (c) 2026 Sergey Nemesh <snemesh@gmail.com>
//! wpa_supplicant's control interface, spoken directly: a datagram socket
//! per request channel, bound in the service's runtime directory, to the
//! interface's socket under `/run/wpa_supplicant` (netplan's wpa_supplicant
//! puts it there). A second, attached socket gets the events ([`Events`]),
//! so waits sleep on the socket until an event or the deadline.

pub mod event;
pub mod parse;

use std::{
    io,
    os::unix::net::UnixDatagram,
    path::{Path, PathBuf},
    sync::atomic::{AtomicU32, Ordering},
    time::{Duration, Instant},
};

/// Where netplan's wpa_supplicant puts its sockets.
pub const CTRL_DIR: &str = "/run/wpa_supplicant";
/// A reply takes at most this long.
const REPLY: Duration = Duration::from_secs(3);
/// `SCAN_RESULTS` of a busy street is a few kilobytes; this is plenty.
const BUF: usize = 64 * 1024;

/// The first wireless network interface, by name.
pub fn wireless_iface() -> Option<String> {
    let mut names: Vec<String> = std::fs::read_dir("/sys/class/net")
        .ok()?
        .flatten()
        .filter(|e| e.path().join("wireless").is_dir())
        .filter_map(|e| e.file_name().into_string().ok())
        .collect();
    names.sort();
    names.into_iter().next()
}

/// One socket talking to wpa_supplicant; its file goes when it does.
pub struct Ctrl {
    sock: UnixDatagram,
    local: PathBuf,
}

static NEXT: AtomicU32 = AtomicU32::new(0);

impl Ctrl {
    /// Connects to `server` from a socket bound in `run_dir`.
    pub fn open(server: &Path, run_dir: &Path) -> io::Result<Ctrl> {
        let local = run_dir.join(format!("ctrl-{}-{}", std::process::id(), NEXT.fetch_add(1, Ordering::Relaxed)));
        let _ = std::fs::remove_file(&local);
        let sock = UnixDatagram::bind(&local)?;
        let ctrl = Ctrl { sock, local };
        ctrl.sock.connect(server)?;
        Ok(ctrl)
    }

    /// Sends `cmd` and reads its reply, skipping events (`<N>…`) that come
    /// in between on an attached socket.
    pub fn request(&self, cmd: &str) -> io::Result<String> {
        self.sock.send(cmd.as_bytes())?;
        let deadline = Instant::now() + REPLY;
        loop {
            let line = self.recv(deadline)?.ok_or_else(|| io::Error::new(io::ErrorKind::TimedOut, format!("no reply to {}", verb(cmd))))?;
            if !line.starts_with('<') {
                return Ok(line);
            }
        }
    }

    /// Sends `cmd`, which answers `OK`.
    pub fn ok(&self, cmd: &str) -> Result<(), String> {
        match self.request(cmd) {
            Ok(r) if r.trim_end() == "OK" => Ok(()),
            Ok(r) => Err(format!("{}: {}", verb(cmd), r.trim_end())),
            Err(e) => Err(format!("{}: {e}", verb(cmd))),
        }
    }

    /// The next datagram before `deadline`; `None` once it passed.
    fn recv(&self, deadline: Instant) -> io::Result<Option<String>> {
        let Some(left) = deadline.checked_duration_since(Instant::now()).filter(|d| !d.is_zero()) else { return Ok(None) };
        self.sock.set_read_timeout(Some(left))?;
        let mut buf = vec![0u8; BUF];
        match self.sock.recv(&mut buf) {
            Ok(n) => Ok(Some(String::from_utf8_lossy(&buf[..n]).into_owned())),
            Err(e) if matches!(e.kind(), io::ErrorKind::WouldBlock | io::ErrorKind::TimedOut) => Ok(None),
            Err(e) => Err(e),
        }
    }
}

impl Drop for Ctrl {
    fn drop(&mut self) {
        let _ = std::fs::remove_file(&self.local);
    }
}

/// The command's first word, for messages: never what follows it (a password).
fn verb(cmd: &str) -> &str {
    cmd.split_whitespace().next().unwrap_or("")
}

/// An attached socket: wpa_supplicant's events, as they come.
pub struct Events {
    ctrl: Ctrl,
}

impl Events {
    pub fn attach(server: &Path, run_dir: &Path) -> io::Result<Events> {
        let ctrl = Ctrl::open(server, run_dir)?;
        ctrl.ok("ATTACH").map_err(io::Error::other)?;
        Ok(Events { ctrl })
    }

    /// The next event line before `deadline`; `None` once it passed.
    pub fn next(&self, deadline: Instant) -> Option<String> {
        loop {
            match self.ctrl.recv(deadline) {
                Ok(Some(line)) if line.starts_with('<') => return Some(line),
                // A late reply to ATTACH or DETACH.
                Ok(Some(_)) => continue,
                Ok(None) => return None,
                Err(err) => {
                    tracing::warn!(%err, "wpa_supplicant's events stopped");
                    return None;
                }
            }
        }
    }

    /// Events already queued are of an earlier moment: let them go.
    pub fn drain(&self) {
        while self.next(Instant::now() + Duration::from_millis(1)).is_some() {}
    }
}

impl Drop for Events {
    fn drop(&mut self) {
        let _ = self.ctrl.sock.send(b"DETACH");
    }
}

#[cfg(test)]
pub mod tests {
    use super::*;
    use std::{sync::mpsc, thread};

    /// A wpa_supplicant that answers from a script: each request gets the
    /// reply the closure gives, and `events` go to the client that attached.
    pub struct FakeSupplicant {
        pub path: PathBuf,
        pub run: PathBuf,
        pub seen: mpsc::Receiver<String>,
        _dir: TempDir,
    }

    pub struct TempDir(pub PathBuf);
    impl Drop for TempDir {
        fn drop(&mut self) {
            let _ = std::fs::remove_dir_all(&self.0);
        }
    }

    pub fn temp_dir(tag: &str) -> TempDir {
        let dir = std::env::temp_dir().join(format!("nova-wifid-{tag}-{}-{}", std::process::id(), NEXT.fetch_add(1, Ordering::Relaxed)));
        std::fs::create_dir_all(&dir).unwrap();
        TempDir(dir)
    }

    impl FakeSupplicant {
        /// `answer(cmd)` gives the reply and the events to send to the attached client after it.
        pub fn start(answer: impl Fn(&str) -> (String, Vec<String>) + Send + 'static) -> FakeSupplicant {
            let dir = temp_dir("wpa");
            let path = dir.0.join("wlan0");
            let run = dir.0.join("run");
            std::fs::create_dir_all(&run).unwrap();
            let sock = UnixDatagram::bind(&path).unwrap();
            let (tx, seen) = mpsc::channel();
            thread::spawn(move || {
                let mut attached: Option<std::os::unix::net::SocketAddr> = None;
                let mut buf = vec![0u8; 4096];
                while let Ok((n, from)) = sock.recv_from(&mut buf) {
                    let cmd = String::from_utf8_lossy(&buf[..n]).into_owned();
                    let _ = tx.send(cmd.clone());
                    let (reply, events) = if cmd == "ATTACH" {
                        attached = Some(from.clone());
                        ("OK\n".to_string(), vec![])
                    } else {
                        answer(&cmd)
                    };
                    if let Some(p) = from.as_pathname() {
                        let _ = sock.send_to(reply.as_bytes(), p);
                    }
                    if let Some(p) = attached.as_ref().and_then(|a| a.as_pathname()) {
                        for e in events {
                            let _ = sock.send_to(e.as_bytes(), p);
                        }
                    }
                }
            });
            FakeSupplicant { path, run, seen, _dir: dir }
        }

        pub fn commands(&self) -> Vec<String> {
            self.seen.try_iter().collect()
        }
    }

    #[test]
    fn requests_get_their_replies_and_events_their_socket() {
        let wpa = FakeSupplicant::start(|cmd| match cmd {
            "PING" => ("PONG\n".into(), vec![]),
            "SCAN" => ("OK\n".into(), vec!["<3>CTRL-EVENT-SCAN-STARTED ".into(), "<3>CTRL-EVENT-SCAN-RESULTS ".into()]),
            _ => ("UNKNOWN COMMAND\n".into(), vec![]),
        });
        let ctrl = Ctrl::open(&wpa.path, &wpa.run).unwrap();
        assert_eq!(ctrl.request("PING").unwrap(), "PONG\n");
        let events = Events::attach(&wpa.path, &wpa.run).unwrap();
        ctrl.ok("SCAN").unwrap();
        let deadline = Instant::now() + Duration::from_secs(2);
        assert_eq!(events.next(deadline).as_deref(), Some("<3>CTRL-EVENT-SCAN-STARTED "));
        assert_eq!(events.next(deadline).as_deref(), Some("<3>CTRL-EVENT-SCAN-RESULTS "));
        assert_eq!(events.next(Instant::now() + Duration::from_millis(50)), None, "nothing more: the deadline ends the wait");
        let err = ctrl.ok("SET_NETWORK 0 psk \"hunter22\"").unwrap_err();
        assert!(err.starts_with("SET_NETWORK") && !err.contains("hunter22"), "a failing command never shows its password: {err}");
        let local = ctrl.local.clone();
        drop(ctrl);
        assert!(!local.exists(), "the socket file goes with the socket");
    }
}
