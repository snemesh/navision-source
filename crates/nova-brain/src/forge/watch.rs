// SPDX-License-Identifier: FSL-1.1-ALv2
// Copyright (c) 2026 Sergey Nemesh <snemesh@gmail.com>
//! Waiting for a pull request's checks to end without asking anything on a
//! clock of our own: the forge's own waiting process
//! ([`super::ForgeProvider::watch`], `gh pr checks N --watch`) runs while
//! checks are pending, and its end is the news — then the pull request is
//! read again. A thread sits in a blocking read of the process's stderr,
//! which ends only when the process does, so nothing here wakes meanwhile.
//! The process is tied to the window (it dies with it) and killed when the
//! window shows another session.

use std::io::Read;
use std::process::{Child, Command, Stdio};
use std::sync::{Arc, Mutex};

/// A running wait; dropping it kills the process.
pub(super) struct Watch {
    /// Whose checks: the session and the pull request.
    pub of: (u64, u64),
    child: Arc<Mutex<Option<Child>>>,
}

impl Watch {
    /// Start `command`; `done` is called on a thread of its own when the
    /// process ends, by itself or killed, with what it said if it failed.
    pub(super) fn start(of: (u64, u64), mut command: Command, done: impl FnOnce(Option<String>) + Send + 'static) -> std::io::Result<Watch> {
        command.stdin(Stdio::null()).stdout(Stdio::null()).stderr(Stdio::piped());
        nova_child::bind_to_parent(&mut command, libc::SIGTERM);
        let mut child = command.spawn()?;
        let stderr = child.stderr.take();
        let child = Arc::new(Mutex::new(Some(child)));
        let held = child.clone();
        std::thread::Builder::new().name("nova-brain-ci-watch".into()).spawn(move || {
            let mut said = String::new();
            if let Some(mut e) = stderr {
                // Ends at the process's end: its stderr closes with it.
                let _ = e.read_to_string(&mut said);
            }
            let status = held.lock().ok().and_then(|mut c| c.take()).map(|mut c| c.wait());
            let failed = match status {
                Some(Ok(s)) if s.success() => None,
                // Exit 1 is gh's «a check failed», which is news, not a fault.
                Some(Ok(s)) if s.code() == Some(1) && said.trim().is_empty() => None,
                Some(Ok(_)) => Some(said.trim().to_string()),
                Some(Err(e)) => Some(e.to_string()),
                // Taken by `Drop`: killed on purpose.
                None => None,
            };
            done(failed);
        })?;
        Ok(Watch { of, child })
    }
}

impl Drop for Watch {
    fn drop(&mut self) {
        if let Some(mut c) = self.child.lock().ok().and_then(|mut c| c.take()) {
            let _ = c.kill();
            // Reaped here: it was killed, the wait is short.
            let _ = c.wait();
        }
    }
}

#[cfg(test)]
mod tests {
    use super::*;
    use std::sync::mpsc::channel;
    use std::time::Duration;

    /// How long a test waits for a process that ends at once: a loaded
    /// machine may take seconds to start `sh`.
    const ENDS: Duration = Duration::from_secs(30);

    #[test]
    fn its_end_is_the_news_and_dropping_it_kills_it() {
        let (tx, rx) = channel();
        let w = Watch::start((1, 7), Command::new("true"), move |f| tx.send(f).unwrap()).unwrap();
        assert_eq!(rx.recv_timeout(ENDS).unwrap(), None);
        drop(w);
        let (tx, rx) = channel();
        let mut sh = Command::new("sh");
        sh.args(["-c", "echo 'HTTP 502' >&2; exit 2"]);
        let _w = Watch::start((1, 7), sh, move |f| tx.send(f).unwrap()).unwrap();
        assert_eq!(rx.recv_timeout(ENDS).unwrap().as_deref(), Some("HTTP 502"), "a failure says what it said");
        let (tx, rx) = channel();
        let mut long = Command::new("sleep");
        long.arg("600");
        let w = Watch::start((1, 7), long, move |f| tx.send(f).unwrap()).unwrap();
        drop(w);
        assert_eq!(rx.recv_timeout(ENDS).unwrap(), None, "killed: the thread ends too, quietly");
    }
}
