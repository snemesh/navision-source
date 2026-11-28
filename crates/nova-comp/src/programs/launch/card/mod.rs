// SPDX-License-Identifier: FSL-1.1-ALv2
// Copyright (c) 2026 Sergey Nemesh <snemesh@gmail.com>
//! Installed programs started from «Программы», the command bar or a pin,
//! until they show a window: the launch card over the dock. Such a start
//! can take a minute with nothing on screen (Lutris downloading a Proton
//! and upgrading a Wine prefix before a game), and a second click in that
//! time started a second copy that killed the first (2026-11-10). So:
//! - the program starts behind `nova-launch-tee` ([`nova_launch::launch_teed`]),
//!   which tells the steps its starter says ([`nova_launch::stages`]);
//! - the card shows after [`SHOW_AFTER`] with no window, with those steps;
//! - a second click on it while it starts starts nothing ([`Launches::again`]);
//! - it ends when a window of a process in the program's cgroup (its systemd
//!   scope: whatever it started) shows, when its output ends, or after
//!   [`QUIET`] with nothing said; an exit with an error before a window
//!   leaves the card saying so for [`FAILED_SHOWN`].
//!
//! This module is the model; `super::starting` ties it to the compositor.

use nova_launch::stages::{Event, Progress};
use nova_shell_ui::{LaunchState, LaunchView};
use smithay::reexports::calloop::RegistrationToken;
use std::{
    path::PathBuf,
    time::{Duration, Instant},
};

/// How long a program may take to show its window before the card says
/// what it is doing: most show one within a second, and a card that
/// flashes for every start would be noise.
pub const SHOW_AFTER: Duration = Duration::from_millis(1500);
/// How long a start may say nothing new (no line of output, no byte of a
/// download) with no window before the card gives up on it: a program
/// that lives in the tray and never opens a window must not hold the card
/// and the second click forever. A Proton download tells its size and an
/// unpack or a prefix upgrade takes well under this.
pub const QUIET: Duration = Duration::from_secs(120);
/// How long the card says a program closed with an error before its
/// window, unless closed sooner: time to read it and press «Подробнее».
pub const FAILED_SHOWN: Duration = Duration::from_secs(20);

/// A program started with no window yet.
#[derive(Debug)]
pub struct Pending {
    /// As «Программы» names it: a second click on the same name waits.
    pub(in crate::programs::launch) name: String,
    /// The tee's pid: the program is its child, in the same scope.
    pub(in crate::programs::launch) pid: u32,
    /// The program's cgroup, read once a window has to be judged.
    pub(in crate::programs::launch) cgroup: Option<String>,
    pub(in crate::programs::launch) since: Instant,
    /// When it last said something.
    pub(in crate::programs::launch) heard: Instant,
    pub(in crate::programs::launch) progress: Progress,
    pub(in crate::programs::launch) state: LaunchState,
    /// The user put the card away; the start goes on.
    pub(in crate::programs::launch) hidden: bool,
    /// When it failed.
    pub(in crate::programs::launch) failed_at: Option<Instant>,
    /// Its output, for «Подробнее».
    pub(in crate::programs::launch) log: PathBuf,
    /// The loop's source reading the tee's pipe.
    pub(in crate::programs::launch) events: Option<RegistrationToken>,
}

impl Pending {
    pub fn new(name: &str, pid: u32, log: PathBuf, now: Instant) -> Self {
        Pending {
            name: name.to_owned(),
            pid,
            cgroup: None,
            since: now,
            heard: now,
            progress: Progress::default(),
            state: LaunchState::Starting,
            hidden: false,
            failed_at: None,
            log,
            events: None,
        }
    }

    fn shows(&self, now: Instant) -> bool {
        !self.hidden && (self.state != LaunchState::Starting || now.duration_since(self.since) >= SHOW_AFTER)
    }

    pub(in crate::programs::launch) fn failed(&self) -> bool {
        matches!(self.state, LaunchState::Failed(_))
    }

    /// Seconds since the click, as the card counts them.
    fn secs(&self, now: Instant) -> u64 {
        now.duration_since(self.since).as_secs()
    }
}

/// The starts under way, the newest last.
#[derive(Debug, Default)]
pub struct Launches {
    pub(in crate::programs::launch) pending: Vec<Pending>,
    /// The seconds the card showed last: it is drawn again when they turn.
    pub(in crate::programs::launch) drawn: Option<u64>,
    /// Windows already asked whose they are: each is asked once, when it
    /// first shows, not on every turn of the loop.
    judged: std::collections::BTreeSet<nova_core::WindowId>,
}

impl Launches {
    pub fn is_empty(&self) -> bool {
        self.pending.is_empty()
    }

    /// `id` showed: true the first time, when it is to be asked whose it is.
    pub fn judge(&mut self, id: nova_core::WindowId) -> bool {
        self.judged.insert(id)
    }

    pub fn add(&mut self, p: Pending) {
        self.pending.retain(|q| q.name != p.name);
        self.pending.push(p);
    }

    /// `name` was clicked: true when it is starting already, and its card
    /// now says so. One that failed is forgotten and may start again.
    pub fn again(&mut self, name: &str) -> bool {
        self.pending.retain(|p| !(p.name == name && p.failed()));
        let Some(p) = self.pending.iter_mut().find(|p| p.name == name) else { return false };
        p.state = LaunchState::Again;
        p.hidden = false;
        // The card shows it on top.
        if let Some(i) = self.pending.iter().position(|p| p.name == name) {
            let p = self.pending.remove(i);
            self.pending.push(p);
        }
        true
    }

    /// What the tee of `pid` said. True when the card changes.
    pub fn heard(&mut self, pid: u32, event: Event, now: Instant) -> bool {
        let Some(p) = self.pending.iter_mut().find(|p| p.pid == pid) else { return false };
        p.heard = now;
        match event {
            Event::Progress(progress) => {
                p.progress = progress;
                true
            }
            Event::Exited(0) => false,
            Event::Exited(code) => {
                p.state = LaunchState::Failed(code);
                p.failed_at = Some(now);
                p.hidden = false;
                true
            }
        }
    }

    /// The tee of `pid` ended: the program and all it started are gone. A
    /// failed start keeps its card for its time.
    pub fn gone(&mut self, pid: u32) -> Vec<(Pending, &'static str)> {
        self.take(|p| p.pid == pid && !p.failed(), "gone")
    }

    /// A window showed of a process in `cgroup`, whose ancestors are
    /// `chain` (itself first): the start of the scope, or of the tee it
    /// descends from, is over.
    pub fn shown_by(&mut self, chain: &[u32], cgroup: Option<&str>) -> Vec<(Pending, &'static str)> {
        self.take(|p| chain.contains(&p.pid) || (p.cgroup.is_some() && p.cgroup.as_deref() == cgroup), "shown")
    }

    /// The starts whose cgroup is not known yet, by pid: read them now.
    pub fn unknown_cgroups(&self) -> Vec<u32> {
        self.pending.iter().filter(|p| p.cgroup.is_none()).map(|p| p.pid).collect()
    }

    /// `cgroup` is `pid`'s scope of its own.
    pub fn set_cgroup(&mut self, pid: u32, cgroup: String) {
        if let Some(p) = self.pending.iter_mut().find(|p| p.pid == pid) {
            p.cgroup = Some(cgroup);
        }
    }

    /// Starts that said nothing for [`QUIET`], failures shown their time.
    pub fn settle(&mut self, now: Instant) -> Vec<(Pending, &'static str)> {
        let mut ended = self.take(|p| p.failed_at.is_some_and(|at| now.duration_since(at) >= FAILED_SHOWN), "failed");
        ended.extend(self.take(|p| !p.failed() && now.duration_since(p.heard) >= QUIET, "quiet"));
        ended
    }

    pub(in crate::programs::launch) fn take(&mut self, done: impl Fn(&Pending) -> bool, why: &'static str) -> Vec<(Pending, &'static str)> {
        let (ended, going): (Vec<_>, Vec<_>) = std::mem::take(&mut self.pending).into_iter().partition(|p| done(p));
        self.pending = going;
        if self.pending.is_empty() {
            self.judged.clear();
        }
        ended.into_iter().map(|p| (p, why)).collect()
    }

    /// The start the card is about: the newest that shows.
    fn card(&self, now: Instant) -> Option<&Pending> {
        self.pending.iter().rev().find(|p| p.shows(now))
    }

    pub(in crate::programs::launch) fn card_mut(&mut self, now: Instant) -> Option<&mut Pending> {
        self.pending.iter_mut().rev().find(|p| p.shows(now))
    }

    pub fn view(&self, now: Instant) -> Option<LaunchView<'_>> {
        let p = self.card(now)?;
        let state = p.state;
        Some(LaunchView { name: &p.name, steps: &p.progress.steps, bytes: p.progress.bytes, secs: p.secs(now), state })
    }

    /// The card's seconds turned (or it came or went) since it was drawn.
    pub fn turned(&mut self, now: Instant) -> bool {
        let secs = self.card(now).map(|p| p.secs(now));
        let turned = secs != self.drawn;
        self.drawn = secs;
        turned
    }

    /// When something is due: a card to show, its seconds to turn, a
    /// start gone quiet, a failure shown its time.
    pub fn next(&self, now: Instant) -> Option<Instant> {
        let card = self.card(now).map(|p| p.since + Duration::from_secs(p.secs(now) + 1));
        let each = self.pending.iter().map(|p| match p.failed_at {
            Some(at) => at + FAILED_SHOWN,
            None if !p.hidden && now.duration_since(p.since) < SHOW_AFTER => (p.since + SHOW_AFTER).min(p.heard + QUIET),
            None => p.heard + QUIET,
        });
        card.into_iter().chain(each).min()
    }
}

#[cfg(test)]
mod tests {
    use super::*;

    fn launches(t0: Instant) -> Launches {
        let mut l = Launches::default();
        l.add(Pending::new("Battle.net", 7, PathBuf::from("/tmp/b.log"), t0));
        l
    }

    #[test]
    fn the_card_waits_a_moment_then_counts_and_tells_the_steps() {
        let t0 = Instant::now();
        let mut l = launches(t0);
        assert!(l.view(t0 + Duration::from_secs(1)).is_none(), "a quick start shows no card");
        assert_eq!(l.next(t0), Some(t0 + SHOW_AFTER));
        let progress = Progress { steps: vec!["Загрузка GE-Proton11-12".into()], bytes: Some(5) };
        assert!(l.heard(7, Event::Progress(progress.clone()), t0 + Duration::from_secs(2)));
        let v = l.view(t0 + Duration::from_secs(12)).expect("the card");
        assert_eq!((v.name, v.steps, v.bytes, v.secs, v.state), ("Battle.net", &progress.steps[..], Some(5), 12, LaunchState::Starting));
        assert!(l.turned(t0 + Duration::from_secs(12)) && !l.turned(t0 + Duration::from_millis(12_500)), "drawn when the seconds turn");
        assert_eq!(l.next(t0 + Duration::from_millis(12_500)), Some(t0 + Duration::from_secs(13)));
    }

    #[test]
    fn a_second_click_starts_nothing_and_says_so() {
        let t0 = Instant::now();
        let mut l = launches(t0);
        assert!(!l.again("Telegram"));
        assert!(l.again("Battle.net"));
        let v = l.view(t0).expect("shown at once");
        assert_eq!(v.state, LaunchState::Again);
    }

    #[test]
    fn a_window_in_its_cgroup_or_the_end_of_its_output_ends_it() {
        let t0 = Instant::now();
        let mut l = launches(t0);
        assert_eq!(l.unknown_cgroups(), vec![7]);
        assert!(l.shown_by(&[20, 9, 1], None).is_empty(), "no scope known: another tree is not it");
        l.set_cgroup(7, "/app.slice/run-p7.scope".into());
        assert!(l.shown_by(&[20], Some("/app.slice/other.scope")).is_empty());
        assert_eq!(l.shown_by(&[30], Some("/app.slice/run-p7.scope")).len(), 1, "wine's processes leave the tree, not the scope");
        assert!(l.is_empty());
        let mut l = launches(t0);
        assert_eq!(l.shown_by(&[31, 7, 1], None).len(), 1, "a descendant of the tee: no systemd needed");
        assert!(l.judge(nova_core::WindowId(4)) && l.judge(nova_core::WindowId(5)));
        let mut l = launches(t0);
        assert!(l.judge(nova_core::WindowId(4)) && !l.judge(nova_core::WindowId(4)), "asked once");
        let mut l = launches(t0);
        assert_eq!(l.gone(7).len(), 1);
        assert!(l.is_empty());
    }

    #[test]
    fn an_error_before_the_window_stays_to_be_read() {
        let t0 = Instant::now();
        let mut l = launches(t0);
        l.hidden_card_for_test();
        assert!(!l.heard(7, Event::Exited(0), t0), "a clean exit says nothing: its children may go on");
        assert!(l.heard(7, Event::Exited(3), t0));
        assert!(l.gone(7).is_empty(), "the failure outlives the output");
        assert_eq!(l.view(t0).map(|v| v.state), Some(LaunchState::Failed(3)), "shown, even after Скрыть");
        assert!(l.settle(t0 + FAILED_SHOWN - Duration::from_secs(1)).is_empty());
        assert_eq!(l.settle(t0 + FAILED_SHOWN).len(), 1);
        assert!(!l.again("Battle.net"), "failed: a click starts it anew");
    }

    #[test]
    fn a_start_that_says_nothing_gives_up() {
        let t0 = Instant::now();
        let mut l = launches(t0);
        l.heard(7, Event::Progress(Progress::default()), t0 + Duration::from_secs(60));
        assert!(l.settle(t0 + QUIET).is_empty(), "it spoke a minute in");
        assert_eq!(l.settle(t0 + Duration::from_secs(60) + QUIET).len(), 1);
    }

    impl Launches {
        fn hidden_card_for_test(&mut self) {
            self.pending.iter_mut().for_each(|p| p.hidden = true);
        }
    }
}
