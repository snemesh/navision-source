// SPDX-License-Identifier: FSL-1.1-ALv2
// Copyright (c) 2026 Sergey Nemesh <snemesh@gmail.com>
//! Checks the forge has yet to post. GitHub moves a pull request to a
//! pushed commit and makes its check suites after the push, on its own
//! queue: read right after «Создать PR» it has no checks yet, read right
//! after «Отправить» it is still at the commit before, with that commit's
//! checks (both seen live 2026-10-27: «Проверок нет», then «1 прошла»,
//! while CI on the new commit had long passed, then failed). The wait for
//! their end (`gh pr checks --watch`, [`super::watch`]) has nothing to wait
//! for then. So after our own push, when the repository declares checks
//! ([`super::ForgeProvider::expects_checks`]), the pull request is read
//! again a few times, further apart each time, until it is at the pushed
//! commit with checks; then the usual wait takes over.
//!
//! Each try is one sleeping thread and one read; nothing runs in between,
//! and a closed pane reads nothing (a try only lets the next draw read).
//! No push of ours, no tries: an idle pane wakes for nothing.

use std::time::Duration;

/// How long after a push to read again, try by try. GitHub queues a push's
/// check suites within seconds as a rule; on a loaded Actions queue it can
/// take a minute. The tries cover about 75 s and end there: what ends is
/// only our reading on our own — the pane says the checks did not come
/// yet, and «Обновить» or the agent's next turn reads again; nothing on
/// GitHub is cut. Further apart each time, so a slow queue costs four
/// reads, not a read every few seconds.
pub(super) const TRIES: [Duration; 4] = [Duration::from_secs(5), Duration::from_secs(10), Duration::from_secs(20), Duration::from_secs(40)];

/// What the pane says while it looks for them.
pub(super) use crate::words::forge::waiting_checks as waiting;
/// What the pane says when the tries are over.
pub(super) use crate::words::forge::no_checks_yet as not_yet;

/// Waiting for the checks of `session`'s pull request to appear.
#[derive(Debug, Clone, PartialEq, Eq)]
pub(super) struct Appear {
    pub session: u64,
    /// Tries made so far.
    pub tries: usize,
    /// The commit pushed, from the read after the push.
    pub commit: Option<String>,
}

/// The pull request is at `ours` (when both are known) and has checks.
pub(super) fn came(pr: &super::PullRequest, ours: &str) -> bool {
    let at_ours = pr.commit.is_empty() || ours.is_empty() || pr.commit == ours;
    at_ours && !pr.checks.is_empty()
}

/// What to do with a read, when the pushed commit's checks `came` or not,
/// and the repository `expects` them.
#[derive(Debug, PartialEq, Eq)]
pub(super) enum Next {
    /// Read again after this long.
    After(Duration),
    /// They came, or none will: stop.
    Done,
    /// They did not come in time: stop and say so.
    GaveUp,
}

impl Appear {
    pub(super) fn after_push(session: u64) -> Appear {
        Appear { session, tries: 0, commit: None }
    }

    /// The next step after a read; counts the try it starts.
    pub(super) fn next(&mut self, came: bool, expects: bool) -> Next {
        if came || !expects {
            return Next::Done;
        }
        match TRIES.get(self.tries) {
            Some(&delay) => {
                self.tries += 1;
                Next::After(delay)
            }
            None => Next::GaveUp,
        }
    }
}

/// Call `done` on a thread of its own after `delay`.
pub(super) fn later(delay: Duration, done: impl FnOnce() + Send + 'static) -> std::io::Result<()> {
    std::thread::Builder::new().name("nova-brain-ci-appear".into()).spawn(move || {
        std::thread::sleep(delay);
        done();
    })?;
    Ok(())
}

#[cfg(test)]
mod tests {
    use super::*;

    #[test]
    fn tries_grow_apart_and_end() {
        let mut a = Appear::after_push(3);
        let steps: Vec<Next> = (0..5).map(|_| a.next(false, true)).collect();
        let after: Vec<Next> = TRIES.iter().map(|d| Next::After(*d)).chain([Next::GaveUp]).collect();
        assert_eq!(steps, after);
        assert!(TRIES.windows(2).all(|w| w[0] < w[1]), "further apart each time");
    }

    #[test]
    fn checks_that_came_or_none_declared_stop_it() {
        assert_eq!(Appear::after_push(3).next(true, true), Next::Done, "they came: the usual wait takes over");
        assert_eq!(Appear::after_push(3).next(false, false), Next::Done, "the repository runs no checks");
    }

    #[test]
    fn checks_count_only_on_the_pushed_commit() {
        use super::super::{Check, PullRequest};
        let pr = |commit: &str, checks: usize| PullRequest { commit: commit.into(), checks: vec![Check::default(); checks], ..PullRequest::default() };
        assert!(!came(&pr("old", 1), "new"), "still at the commit before: its checks are not ours");
        assert!(!came(&pr("new", 0), "new"), "at ours, none yet");
        assert!(came(&pr("new", 1), "new"));
        assert!(came(&pr("", 1), "new"), "a forge that does not say its commit: any checks");
    }

    #[test]
    fn later_calls_back_after_its_delay() {
        let (tx, rx) = std::sync::mpsc::channel();
        let start = std::time::Instant::now();
        later(Duration::from_millis(20), move || tx.send(()).unwrap()).unwrap();
        // How long the test waits for the thread: a loaded machine may be slow to run it.
        rx.recv_timeout(Duration::from_secs(30)).unwrap();
        assert!(start.elapsed() >= Duration::from_millis(20));
    }
}
