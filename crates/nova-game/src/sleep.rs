// SPDX-License-Identifier: FSL-1.1-ALv2
// Copyright (c) 2026 Sergey Nemesh <snemesh@gmail.com>
//! The game session sleeps while NovaOS is on the screen: gamescope on a
//! console in the background keeps drawing Steam's interface at full rate,
//! and on the integrated GPU here that left NovaOS's own frames late (the
//! iGPU 100 % busy for a day, FRAME-HANDOFF §3). Its unit's cgroup is frozen
//! (systemd's `FreezeUnit`, the cgroup v2 freezer) when NovaOS's console
//! comes back and thawed before the game's console is shown, or whenever
//! NovaOS's console goes away (Ctrl+Alt+F7 or `chvt` do not ask NovaOS
//! first). The freezer, not SIGSTOP: the processes see no signal and their
//! parents no stopped children, so Steam, gamescope and the game simply do
//! not run until thawed, as systemd itself freezes user sessions over a
//! suspend. `background=run` in `~/.config/nova/game-mode.conf` keeps it
//! running (a download) at the GPU's cost.

use crate::Service;
use std::sync::{
    atomic::{AtomicBool, Ordering},
    Arc, Mutex, PoisonError,
};

/// What NovaOS wants of the game session, and the one lock its freezes and
/// thaws go through.
#[derive(Clone, Default)]
pub struct Sleep(Arc<Inner>);

#[derive(Default)]
struct Inner {
    /// Its console is, or is about to be, on the screen.
    awake: AtomicBool,
    settling: Mutex<()>,
}

impl Sleep {
    /// On the loop: the wish the next [`Sleep::settle`] carries out.
    pub fn want_awake(&self, awake: bool) {
        self.0.awake.store(awake, Ordering::SeqCst);
    }

    /// On a thread: freezes or thaws the session as wanted now. Settles from
    /// threads that run in any order end in the latest wish: each reads it
    /// under the lock, and every wish is set before its settle starts.
    pub fn settle(&self, s: &dyn Service) -> Result<(), String> {
        let _held = self.0.settling.lock().unwrap_or_else(PoisonError::into_inner);
        if !s.running() {
            return Ok(());
        }
        if self.0.awake.load(Ordering::SeqCst) || !s.sleeps_away() {
            s.thaw()
        } else {
            s.freeze()
        }
    }

    /// On a thread: a stop wakes it first, so that Steam can save and quit
    /// (a frozen one would only be killed once the stop timed out).
    pub fn stop(&self, s: &dyn Service) -> Result<(), String> {
        let _held = self.0.settling.lock().unwrap_or_else(PoisonError::into_inner);
        if let Err(err) = s.thaw() {
            tracing::warn!(%err, "game mode: cannot wake it before the stop");
        }
        s.stop()
    }
}

/// `background=run` in `game-mode.conf`: the session runs behind NovaOS.
pub fn sleeps_away(conf: &str) -> bool {
    conf.lines().rev().find_map(|l| l.trim().strip_prefix("background=")).map(str::trim) != Some("run")
}

#[cfg(test)]
mod tests {
    use super::*;
    use std::sync::Mutex;

    /// Records what was done to it.
    #[derive(Default)]
    struct Fake {
        running: bool,
        keep: bool,
        done: Mutex<Vec<&'static str>>,
    }

    impl Service for Fake {
        fn installed(&self) -> bool {
            true
        }
        fn ready(&self) -> bool {
            true
        }
        fn running(&self) -> bool {
            self.running
        }
        fn start(&self) -> Result<(), String> {
            Ok(())
        }
        fn stop(&self) -> Result<(), String> {
            self.done.lock().unwrap().push("stop");
            Ok(())
        }
        fn freeze(&self) -> Result<(), String> {
            self.done.lock().unwrap().push("freeze");
            Ok(())
        }
        fn thaw(&self) -> Result<(), String> {
            self.done.lock().unwrap().push("thaw");
            Ok(())
        }
        fn sleeps_away(&self) -> bool {
            !self.keep
        }
    }

    fn done(f: &Fake) -> Vec<&'static str> {
        std::mem::take(&mut f.done.lock().unwrap())
    }

    #[test]
    fn it_sleeps_behind_novaos_and_wakes_to_be_shown() {
        let game = Fake { running: true, ..Default::default() };
        let sleep = Sleep::default();
        sleep.settle(&game).unwrap();
        assert_eq!(done(&game), ["freeze"], "NovaOS on the screen: frozen");
        sleep.want_awake(true);
        sleep.settle(&game).unwrap();
        assert_eq!(done(&game), ["thaw"]);
    }

    #[test]
    fn a_settle_carries_out_the_latest_wish_not_its_own() {
        let game = Fake { running: true, ..Default::default() };
        let sleep = Sleep::default();
        // Away, then back again, before either thread ran: both freeze.
        sleep.want_awake(true);
        sleep.want_awake(false);
        sleep.settle(&game).unwrap();
        sleep.settle(&game).unwrap();
        assert_eq!(done(&game), ["freeze", "freeze"], "never left thawed behind NovaOS");
    }

    #[test]
    fn nothing_is_done_to_a_session_that_does_not_run() {
        let game = Fake::default();
        Sleep::default().settle(&game).unwrap();
        assert!(done(&game).is_empty());
    }

    #[test]
    fn background_run_keeps_it_going_and_a_stop_wakes_it_first() {
        let game = Fake { running: true, keep: true, ..Default::default() };
        let sleep = Sleep::default();
        sleep.settle(&game).unwrap();
        assert_eq!(done(&game), ["thaw"], "kept running: thawed, even if frozen before");
        sleep.stop(&game).unwrap();
        assert_eq!(done(&game), ["thaw", "stop"], "Steam saves and quits awake");
    }

    #[test]
    fn the_conf_line_decides() {
        assert!(sleeps_away(""));
        assert!(sleeps_away("render=native\n"));
        assert!(!sleeps_away("render=native\nbackground=run\n"));
        assert!(sleeps_away("background=run\nbackground=sleep\n"), "the last line wins, as for render=");
    }
}
