// SPDX-License-Identifier: FSL-1.1-ALv2
// Copyright (c) 2026 Sergey Nemesh <snemesh@gmail.com>
//! Taking clients off a socket without spinning: `accept` that keeps
//! failing (no descriptors left, say) would otherwise loop at full speed
//! and fill the log. After a failure the loop waits, longer each time up
//! to [`MOST`], and says so once per run of failures; a client that gets
//! in starts it over. Nothing waits while `accept` works. One loop for
//! every service that serves a socket (`nova-agentd`, `nova-keeper`).

use std::{io, time::Duration};

/// The first pause after a failed `accept`.
pub const FIRST: Duration = Duration::from_millis(10);
/// The longest pause: a client still gets in within a second of the cause
/// going away.
pub const MOST: Duration = Duration::from_secs(1);

/// What the loop has to say, once per run of failures.
#[derive(Debug)]
pub enum Turn<'a> {
    /// `accept` began to fail; pauses follow.
    Failing(&'a io::Error),
    /// A client got in after failures.
    Again,
}

/// How long to wait after the next failure.
#[derive(Debug)]
pub struct Backoff {
    next: Duration,
    failing: bool,
}

impl Default for Backoff {
    fn default() -> Self {
        Self { next: FIRST, failing: false }
    }
}

impl Backoff {
    /// A client came in: the next failure starts from the first pause.
    /// True when failures came before it.
    pub fn ok(&mut self) -> bool {
        let was = self.failing;
        *self = Self::default();
        was
    }

    /// `accept` failed: the pause to take before trying again, and whether
    /// it is the first of a run.
    pub fn failed(&mut self) -> (Duration, bool) {
        let first = !std::mem::replace(&mut self.failing, true);
        let pause = self.next;
        self.next = (self.next * 2).min(MOST);
        (pause, first)
    }
}

/// Hand each client of `incoming` to `handle`; after a failure `pause` is
/// called with the time to wait, and `report` hears of a run of failures
/// starting and ending. Ends when `incoming` does.
pub fn serve<T>(incoming: impl IntoIterator<Item = io::Result<T>>, mut pause: impl FnMut(Duration), mut report: impl FnMut(Turn), mut handle: impl FnMut(T)) {
    let mut backoff = Backoff::default();
    for conn in incoming {
        match conn {
            Ok(conn) => {
                if backoff.ok() {
                    report(Turn::Again);
                }
                handle(conn);
            }
            // A signal is not a failure of the socket.
            Err(e) if e.kind() == io::ErrorKind::Interrupted => {}
            Err(e) => {
                let (wait, first) = backoff.failed();
                if first {
                    report(Turn::Failing(&e));
                }
                pause(wait);
            }
        }
    }
}

/// [`serve`] with the pauses slept and the turns logged as `what`'s. Each
/// client that comes in counts the process's descriptors, and the log hears
/// when they near the limit ([`crate::fds`]): a leak shows before `accept`
/// fails.
pub fn serve_logged<T>(what: &str, incoming: impl IntoIterator<Item = io::Result<T>>, mut handle: impl FnMut(T)) {
    let report = |turn: Turn| match turn {
        Turn::Failing(err) => {
            let (open, limit) = crate::fds::count().unwrap_or_default();
            tracing::warn!(%err, what, open, limit, "cannot accept; trying again after a pause")
        }
        Turn::Again => tracing::info!(what, "accepting again"),
    };
    let mut fds = crate::fds::Descriptors::default();
    serve(incoming, std::thread::sleep, report, |conn| {
        fds.check(what);
        handle(conn)
    });
}

#[cfg(test)]
mod tests {
    use super::*;

    fn emfile() -> io::Error {
        io::Error::from_raw_os_error(libc::EMFILE)
    }

    #[test]
    fn failures_pause_longer_each_time_up_to_a_second_and_are_told_once() {
        let incoming = (0..12).map(|_| Err::<(), _>(emfile()));
        let (mut pauses, mut told) = (Vec::new(), 0);
        serve(incoming, |d| pauses.push(d), |_| told += 1, |_| panic!("no client came"));
        assert_eq!((pauses.len(), told), (12, 1));
        assert_eq!(pauses[0], FIRST);
        assert!(pauses.windows(2).all(|w| w[1] >= w[0]));
        assert_eq!(*pauses.last().unwrap(), MOST);
    }

    #[test]
    fn a_client_resets_the_pause_and_is_served() {
        let incoming = vec![Err(emfile()), Err(emfile()), Ok(1), Err(emfile()), Ok(2)];
        let (mut pauses, mut served, mut turns) = (Vec::new(), Vec::new(), Vec::new());
        serve(incoming, |d| pauses.push(d), |t| turns.push(matches!(t, Turn::Again)), |c| served.push(c));
        assert_eq!(served, [1, 2]);
        assert_eq!(pauses, [FIRST, FIRST * 2, FIRST]);
        assert_eq!(turns, [false, true, false, true], "failing, again, failing, again");
    }

    #[test]
    fn an_interrupted_accept_is_retried_at_once() {
        let incoming = vec![Err(io::Error::from(io::ErrorKind::Interrupted)), Ok(())];
        let (mut pauses, mut served) = (0, 0);
        serve(incoming, |_| pauses += 1, |_| {}, |_| served += 1);
        assert_eq!((pauses, served), (0, 1));
    }
}
