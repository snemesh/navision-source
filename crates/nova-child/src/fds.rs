// SPDX-License-Identifier: FSL-1.1-ALv2
// Copyright (c) 2026 Sergey Nemesh <snemesh@gmail.com>
//! How many descriptors the process holds against its limit, said in the
//! log as it nears the limit: a service that leaks them (nova-agentd's
//! sockets, #1111) is seen long before `accept` and file writes fail with
//! «Too many open files». Counted when a client comes in
//! ([`crate::accept::serve_logged`]), never on a timer.

use std::io;

/// How near the limit the process is.
#[derive(Debug, Clone, Copy, PartialEq, Eq, PartialOrd, Ord, Default)]
pub enum Level {
    /// Under half of it.
    #[default]
    Fine,
    /// Half of it or more.
    Half,
    /// Three quarters or more.
    Most,
    /// Nine tenths or more: «Too many open files» is near.
    Nearly,
}

impl Level {
    /// `open` descriptors of `limit`.
    pub fn of(open: u64, limit: u64) -> Level {
        let share = |num: u64, den: u64| open.saturating_mul(den) >= limit.saturating_mul(num);
        if limit == 0 || share(9, 10) {
            Level::Nearly
        } else if share(3, 4) {
            Level::Most
        } else if share(1, 2) {
            Level::Half
        } else {
            Level::Fine
        }
    }
}

/// Descriptors open in this process now and its soft limit on them.
pub fn count() -> io::Result<(u64, u64)> {
    // The listing holds a descriptor of its own while it reads.
    let open = std::fs::read_dir("/proc/self/fd")?.count().saturating_sub(1) as u64;
    let mut lim = libc::rlimit { rlim_cur: 0, rlim_max: 0 };
    // SAFETY: getrlimit writes one rlimit, which `lim` is.
    if unsafe { libc::getrlimit(libc::RLIMIT_NOFILE, &mut lim) } != 0 {
        return Err(io::Error::last_os_error());
    }
    Ok((open, lim.rlim_cur))
}

/// What changed since last told.
#[derive(Debug, PartialEq, Eq)]
pub enum Turn {
    /// Past a higher level than told before.
    Rose(Level),
    /// Back under half after a warning.
    Back,
}

/// The level last told: each level is told once on the way up, and once
/// more after the count fell back under half.
#[derive(Debug, Default)]
pub struct Descriptors {
    told: Level,
}

impl Descriptors {
    /// What `open` of `limit` changes in what was told.
    pub fn step(&mut self, open: u64, limit: u64) -> Option<Turn> {
        let level = Level::of(open, limit);
        if level > self.told {
            self.told = level;
            Some(Turn::Rose(level))
        } else if level == Level::Fine && self.told != Level::Fine {
            self.told = Level::Fine;
            Some(Turn::Back)
        } else {
            None
        }
    }

    /// Count now and log a change as `what`'s (the service's clients).
    pub fn check(&mut self, what: &str) {
        let Ok((open, limit)) = count() else { return };
        match self.step(open, limit) {
            Some(Turn::Rose(Level::Nearly)) => {
                tracing::error!(open, limit, what, "descriptors nearly used up: a leak? new clients and file writes will fail soon")
            }
            Some(Turn::Rose(level)) => tracing::warn!(open, limit, ?level, what, "many descriptors open: a leak?"),
            Some(Turn::Back) => tracing::info!(open, limit, what, "descriptors back under half of the limit"),
            None => {}
        }
    }
}

#[cfg(test)]
mod tests {
    use super::*;

    #[test]
    fn levels_by_share_of_the_limit() {
        assert_eq!([0, 511, 512, 767, 768, 921, 922, 2000].map(|n| Level::of(n, 1024)), [
            Level::Fine,
            Level::Fine,
            Level::Half,
            Level::Half,
            Level::Most,
            Level::Most,
            Level::Nearly,
            Level::Nearly
        ]);
        assert_eq!(Level::of(1_000_000, u64::MAX), Level::Fine, "no limit");
    }

    #[test]
    fn each_level_is_told_once_on_the_way_up_and_the_way_back_once() {
        let mut d = Descriptors::default();
        let told: Vec<_> = [100, 600, 650, 800, 700, 950, 1000, 600, 400, 300, 600].into_iter().map(|n| d.step(n, 1024)).collect();
        assert_eq!(told, [
            None,
            Some(Turn::Rose(Level::Half)),
            None,
            Some(Turn::Rose(Level::Most)),
            None,
            Some(Turn::Rose(Level::Nearly)),
            None,
            None,
            Some(Turn::Back),
            None,
            Some(Turn::Rose(Level::Half))
        ]);
    }

    #[test]
    fn this_process_is_counted() {
        let (open, limit) = count().unwrap();
        assert!(open >= 3 && limit > 0, "stdin, stdout and stderr at least: {open} of {limit}");
    }
}
