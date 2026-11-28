// SPDX-License-Identifier: FSL-1.1-ALv2
// Copyright (c) 2026 Sergey Nemesh <snemesh@gmail.com>
//! Ids of the service's own approval cards (a dispatcher's ask to archive,
//! a command out of the cage), unique for the life of a chat's journal.
//!
//! A chat's journal outlives the service, and a window reads an answer by
//! its card's id. The ids were a counter that began at 1 with every start
//! of the service: after a restart the new `archive-1` met the `answered
//! archive-1` of an earlier card in the same chat, and the window showed
//! the new card as answered — the user never saw it (2026-11-14, tasks
//! 341 and 365 in the NovaOS dispatcher's chat). Now an id carries the
//! moment its service started, so no start repeats another's ids.

use std::time::{SystemTime, UNIX_EPOCH};

/// The ids this run of the service gives its cards.
pub(super) struct AskIds {
    /// When this run started, in milliseconds since the epoch, in hex.
    run: String,
    /// Cards asked in this run.
    asked: u64,
}

impl AskIds {
    pub(super) fn new() -> Self {
        let ms = SystemTime::now().duration_since(UNIX_EPOCH).map_or(0, |d| d.as_millis());
        Self::started(ms as u64)
    }

    /// The ids of a run started at `ms`.
    fn started(ms: u64) -> Self {
        Self { run: format!("{ms:x}"), asked: 0 }
    }

    /// A new card's id, as `prefix` names its kind («archive-», «host-»).
    pub(super) fn next(&mut self, prefix: &str) -> String {
        self.asked += 1;
        format!("{prefix}{}-{}", self.run, self.asked)
    }
}

#[cfg(test)]
mod tests {
    use super::*;

    #[test]
    fn ids_differ_within_a_run_and_between_runs() {
        let mut a = AskIds::started(1_794_613_770_560);
        let first = a.next("archive-");
        assert!(first.starts_with("archive-"), "{first}");
        assert_ne!(first, a.next("archive-"));
        let mut later = AskIds::started(1_794_619_099_513);
        assert_ne!(first, later.next("archive-"), "a restart never gives an earlier run's id again");
    }
}
