// SPDX-License-Identifier: FSL-1.1-ALv2
// Copyright (c) 2026 Sergey Nemesh <snemesh@gmail.com>
//! Too many wrong passwords in a row: the system's own policy,
//! `pam_faillock`'s, applied where the module itself cannot run.
//!
//! `pam_faillock` keeps its tally in `/run/faillock`, which only root may
//! write, so in the user's lock screen it cannot count. The login screen
//! runs it for real (greetd is root, `/etc/pam.d/novaos`); the lock screen
//! counts the same way in memory with the same settings
//! (`/etc/security/faillock.conf`, faillock.conf(5)): `deny` failures within
//! `fail_interval` lock it for `unlock_time`. A system that runs
//! `pam_faillock` in no stack has no such policy, and neither has the
//! lock screen ([`Policy::system`]).

use std::{
    path::Path,
    time::{Duration, Instant},
};

/// faillock.conf's settings that decide a lockout.
#[derive(Debug, Clone, Copy, PartialEq, Eq)]
pub struct Policy {
    /// Failures that lock; 0: never.
    pub deny: u32,
    /// Failures further apart than this do not add up.
    pub fail_interval: Duration,
    /// How long a lockout lasts; `None`: until reset (`unlock_time=0`;
    /// for the lock screen, until NovaOS restarts, the in-memory tally with it).
    pub unlock_time: Option<Duration>,
}

impl Policy {
    /// No lockout: wrong passwords only cost PAM's delay.
    pub const NONE: Policy = Policy { deny: 0, fail_interval: Duration::from_secs(900), unlock_time: Some(Duration::from_secs(600)) };

    /// pam_faillock's defaults (faillock.conf(5)).
    pub const DEFAULT: Policy = Policy { deny: 3, ..Policy::NONE };

    /// The settings of `faillock.conf` text; what it leaves out is the default.
    pub fn parse(conf: &str) -> Policy {
        let mut p = Policy::DEFAULT;
        for line in conf.lines() {
            let line = line.split('#').next().unwrap_or("").trim();
            let Some((key, value)) = line.split_once('=') else { continue };
            let Ok(n) = value.trim().parse::<u64>() else { continue };
            match key.trim() {
                "deny" => p.deny = n.min(u32::MAX as u64) as u32,
                "fail_interval" => p.fail_interval = Duration::from_secs(n),
                "unlock_time" => p.unlock_time = (n > 0).then(|| Duration::from_secs(n)),
                _ => {}
            }
        }
        p
    }

    /// The system's policy: faillock.conf's settings if some PAM stack in
    /// `pam_dir` runs `pam_faillock`, else none.
    pub fn system(pam_dir: &Path, conf: &Path) -> Policy {
        if !runs_faillock(pam_dir) {
            return Policy::NONE;
        }
        Policy::parse(&std::fs::read_to_string(conf).unwrap_or_default())
    }
}

/// Some stack in `pam_dir` has a line (not a comment) with `pam_faillock`.
fn runs_faillock(pam_dir: &Path) -> bool {
    let Ok(dir) = std::fs::read_dir(pam_dir) else { return false };
    dir.flatten().any(|e| {
        std::fs::read_to_string(e.path()).is_ok_and(|text| text.lines().any(|l| !l.trim_start().starts_with('#') && l.contains("pam_faillock")))
    })
}

/// Failures in a row, as pam_faillock counts them.
#[derive(Debug, Default, Clone)]
pub struct Tally {
    fails: Vec<Instant>,
}

impl Tally {
    /// A wrong password at `now`.
    pub fn fail(&mut self, policy: &Policy, now: Instant) {
        self.fails.retain(|&t| now.saturating_duration_since(t) <= policy.fail_interval);
        self.fails.push(now);
        // Only the last `deny` matter.
        let keep = policy.deny.max(1) as usize;
        if self.fails.len() > keep {
            self.fails.drain(..self.fails.len() - keep);
        }
    }

    /// The right password: the count starts over.
    pub fn reset(&mut self) {
        self.fails.clear();
    }

    /// Locked out at `now`: until when (`Some(None)`: until reset).
    pub fn locked(&self, policy: &Policy, now: Instant) -> Option<Option<Instant>> {
        if policy.deny == 0 {
            return None;
        }
        let deny = policy.deny as usize;
        if self.fails.len() < deny {
            return None;
        }
        let recent = &self.fails[self.fails.len() - deny..];
        let (first, last) = (recent[0], recent[deny - 1]);
        if last.saturating_duration_since(first) > policy.fail_interval {
            return None;
        }
        match policy.unlock_time {
            None => Some(None),
            Some(t) => {
                let until = last + t;
                (now < until).then_some(Some(until))
            }
        }
    }
}

#[cfg(test)]
mod tests {
    use super::*;

    #[test]
    fn the_conf_file_sets_what_it_names() {
        let p = Policy::parse("# deny = 3\ndeny = 5\nunlock_time=120 # two minutes\nsilent\n");
        assert_eq!(p, Policy { deny: 5, fail_interval: Duration::from_secs(900), unlock_time: Some(Duration::from_secs(120)) });
        assert_eq!(Policy::parse(""), Policy::DEFAULT);
        assert_eq!(Policy::parse("unlock_time = 0").unlock_time, None, "0 is never");
    }

    #[test]
    fn deny_failures_lock_for_unlock_time() {
        let p = Policy { deny: 3, fail_interval: Duration::from_secs(900), unlock_time: Some(Duration::from_secs(600)) };
        let t0 = Instant::now();
        let mut t = Tally::default();
        t.fail(&p, t0);
        t.fail(&p, t0 + Duration::from_secs(1));
        assert_eq!(t.locked(&p, t0 + Duration::from_secs(2)), None, "two are not three");
        t.fail(&p, t0 + Duration::from_secs(2));
        let until = t0 + Duration::from_secs(602);
        assert_eq!(t.locked(&p, t0 + Duration::from_secs(3)), Some(Some(until)));
        assert_eq!(t.locked(&p, until), None, "over once unlock_time passed");
        t.reset();
        assert_eq!(t.locked(&p, t0 + Duration::from_secs(3)), None);
    }

    #[test]
    fn failures_far_apart_do_not_add_up() {
        let p = Policy { deny: 2, fail_interval: Duration::from_secs(60), unlock_time: Some(Duration::from_secs(60)) };
        let t0 = Instant::now();
        let mut t = Tally::default();
        t.fail(&p, t0);
        t.fail(&p, t0 + Duration::from_secs(61));
        assert_eq!(t.locked(&p, t0 + Duration::from_secs(62)), None);
    }

    #[test]
    fn no_policy_never_locks() {
        let t0 = Instant::now();
        let mut t = Tally::default();
        for i in 0..50 {
            t.fail(&Policy::NONE, t0 + Duration::from_secs(i));
        }
        assert_eq!(t.locked(&Policy::NONE, t0 + Duration::from_secs(50)), None);
        let never = Policy { unlock_time: None, ..Policy::DEFAULT };
        for i in 0..3 {
            t.fail(&never, t0 + Duration::from_secs(60 + i));
        }
        assert_eq!(t.locked(&never, t0 + Duration::from_secs(100_000)), Some(None));
    }

    #[test]
    fn a_system_without_faillock_has_no_policy() {
        let dir = std::env::temp_dir().join(format!("nova-faillock-{}", std::process::id()));
        std::fs::create_dir_all(dir.join("pam.d")).unwrap();
        std::fs::write(dir.join("pam.d/login"), "# auth required pam_faillock.so preauth\n@include common-auth\n").unwrap();
        std::fs::write(dir.join("faillock.conf"), "deny = 4\n").unwrap();
        assert_eq!(Policy::system(&dir.join("pam.d"), &dir.join("faillock.conf")), Policy::NONE, "a comment runs nothing");
        std::fs::write(dir.join("pam.d/novaos"), "auth required pam_faillock.so preauth\n").unwrap();
        assert_eq!(Policy::system(&dir.join("pam.d"), &dir.join("faillock.conf")).deny, 4);
        std::fs::remove_dir_all(&dir).unwrap();
    }
}
