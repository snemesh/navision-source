// SPDX-License-Identifier: FSL-1.1-ALv2
// Copyright (c) 2026 Sergey Nemesh <snemesh@gmail.com>
//! The logs of the runs before this one: `nova-comp.prev.log` is the last
//! run's (what the report and `measure-restart-blank` read), older ones move
//! on to `nova-comp.prev.2.log` … up to [`KEPT`], the oldest dropped.

use std::path::{Path, PathBuf};

/// How many runs before this one keep their logs. A log out, a new login
/// and a reboot within a minute are three runs (24.11, #2143): with one kept,
/// the session where the trouble was had gone before anyone looked. Five
/// cover such a morning; each is one session's log, so the folder stays
/// bounded at six logs plus the crash log.
pub const KEPT: usize = 5;

/// The log of the `n`-th run back (1 = the last one): `nova-comp.prev.log`,
/// then `nova-comp.prev.2.log` and on.
pub fn previous(log: &Path, n: usize) -> PathBuf {
    let s = log.to_string_lossy();
    let stem = s.strip_suffix(".log").unwrap_or(&s);
    match n {
        1 => PathBuf::from(format!("{stem}.prev.log")),
        n => PathBuf::from(format!("{stem}.prev.{n}.log")),
    }
}

/// Before a run: each kept log moves one step back, the oldest goes, and
/// `log` becomes the last run's. Missing ones are skipped; nothing here
/// fails the start.
pub fn shift(log: &Path) {
    let _ = std::fs::remove_file(previous(log, KEPT));
    for n in (1..KEPT).rev() {
        let _ = std::fs::rename(previous(log, n), previous(log, n + 1));
    }
    let _ = std::fs::rename(log, previous(log, 1));
}

#[cfg(test)]
mod tests {
    use super::*;

    #[test]
    fn names_of_the_runs_before() {
        let log = Path::new("/s/nova/nova-comp.log");
        assert_eq!(previous(log, 1), PathBuf::from("/s/nova/nova-comp.prev.log"));
        assert_eq!(previous(log, 3), PathBuf::from("/s/nova/nova-comp.prev.3.log"));
    }

    #[test]
    fn the_oldest_goes_past_the_kept_ones() {
        let dir = std::env::temp_dir().join(format!("nova-hold-rotate-{}", std::process::id()));
        let _ = std::fs::remove_dir_all(&dir);
        std::fs::create_dir_all(&dir).unwrap();
        let log = dir.join("nova-comp.log");
        for run in 0..KEPT + 3 {
            shift(&log);
            std::fs::write(&log, format!("run {run}")).unwrap();
        }
        let last = KEPT + 2;
        for n in 1..=KEPT {
            assert_eq!(std::fs::read_to_string(previous(&log, n)).unwrap(), format!("run {}", last - n));
        }
        assert!(!previous(&log, KEPT + 1).exists(), "no more than KEPT");
        assert_eq!(std::fs::read_dir(&dir).unwrap().count(), KEPT + 1);
        let _ = std::fs::remove_dir_all(&dir);
    }
}
