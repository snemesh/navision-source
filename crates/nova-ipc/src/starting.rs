// SPDX-License-Identifier: FSL-1.1-ALv2
// Copyright (c) 2026 Sergey Nemesh <snemesh@gmail.com>
//! Waiting for a NovaOS that is starting — «Стол агента», a «Стенд» — to
//! answer on its control socket: for as long as it is still alive, not a
//! fixed few seconds. A nested NovaOS starts in a second or two, but in tens
//! of seconds on a machine busy with a build; one that exited is told at
//! once, one alive and silent for [`START_PATIENCE`] is hung.

use crate::{Client, Error};
use std::{
    fmt,
    path::Path,
    thread,
    time::{Duration, Instant},
};

/// How long a NovaOS that still runs may take to answer at all: far more
/// than the slowest start seen on a loaded machine, so only a hung one
/// reaches it.
pub const START_PATIENCE: Duration = Duration::from_secs(180);
/// How often its socket is tried while it starts.
const KNOCK: Duration = Duration::from_millis(100);
/// How often whether it still runs is asked (that may be a request to the
/// outer compositor).
const ALIVE_EVERY: Duration = Duration::from_secs(1);

/// Why a starting NovaOS did not answer.
#[derive(Debug)]
pub enum NotReady {
    /// It is no more: why, as the liveness check said.
    Gone(String),
    /// It still runs but stayed silent all `waited`; `last` is why its
    /// socket did not answer the last time.
    Silent { waited: Duration, last: Error },
}

impl fmt::Display for NotReady {
    fn fmt(&self, f: &mut fmt::Formatter<'_>) -> fmt::Result {
        match self {
            NotReady::Gone(why) => f.write_str(why),
            NotReady::Silent { waited, last } => write!(f, "it still runs but did not answer in {} s ({last})", waited.as_secs()),
        }
    }
}

/// Wait until the compositor on control socket `path` answers. `alive`
/// says whether it still runs (an error: why not), asked every second: a
/// NovaOS that exited ends the wait at once, one that runs is waited for
/// up to `patience`. The answering client.
pub fn wait_starting(path: &Path, patience: Duration, mut alive: impl FnMut() -> Result<(), String>) -> Result<Client, NotReady> {
    let begun = Instant::now();
    let mut asked = begun;
    loop {
        let last = match Client::connect_to(path).and_then(|mut c| c.version().map(|_| c)) {
            Ok(client) => return Ok(client),
            Err(err) => err,
        };
        if asked.elapsed() >= ALIVE_EVERY {
            asked = Instant::now();
            alive().map_err(NotReady::Gone)?;
        }
        if begun.elapsed() >= patience {
            return Err(NotReady::Silent { waited: patience, last });
        }
        thread::sleep(KNOCK);
    }
}

/// Wait until the compositor on control socket `path` answers, at most
/// `timeout`, without asking whether it runs ([`wait_starting`] does). The
/// answering client, or the last reason it did not.
pub fn wait_ready(path: &Path, timeout: Duration) -> Result<Client, Error> {
    wait_starting(path, timeout, || Ok(())).map_err(|e| match e {
        NotReady::Silent { last, .. } => last,
        NotReady::Gone(why) => Error::Protocol(why),
    })
}

#[cfg(test)]
mod tests {
    use super::*;

    fn nobody(name: &str) -> std::path::PathBuf {
        std::env::temp_dir().join(format!("nova-ipc-starting-{name}-{}.sock", std::process::id()))
    }

    #[test]
    fn waiting_for_a_socket_nobody_serves_ends_in_time() {
        let started = Instant::now();
        assert!(wait_ready(&nobody("ready"), Duration::from_millis(250)).is_err());
        assert!(started.elapsed() < Duration::from_secs(2));
    }

    #[test]
    fn one_that_exited_ends_the_wait_at_once() {
        let started = Instant::now();
        let err = wait_starting(&nobody("gone"), START_PATIENCE, || Err("it exited with status 1".into())).err().unwrap();
        assert!(matches!(&err, NotReady::Gone(why) if why == "it exited with status 1"), "{err}");
        assert!(started.elapsed() < Duration::from_secs(3), "not the whole patience");
    }

    #[test]
    fn one_alive_and_silent_is_waited_for_its_patience() {
        let mut asked = 0;
        let err = wait_starting(&nobody("silent"), Duration::from_millis(1300), || {
            asked += 1;
            Ok(())
        })
        .err()
        .unwrap();
        assert!(asked >= 1, "whether it runs was asked");
        assert!(err.to_string().starts_with("it still runs but did not answer in 1 s"), "{err}");
    }
}
