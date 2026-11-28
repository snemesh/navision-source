// SPDX-License-Identifier: FSL-1.1-ALv2
// Copyright (c) 2026 Sergey Nemesh <snemesh@gmail.com>
//! Игровой режим without the compositor: Steam's console interface in
//! gamescope, a login session of its own on console [`VT`] beside NovaOS
//! (`session/nova-game@.service`). How it is started, stopped and looked at
//! ([`Service`], systemd's [`Unit`]), what a request does in each phase
//! ([`step`]), going to it on a thread ([`enter`]) and its sleep while
//! NovaOS is on the screen ([`sleep`]). `nova-comp/src/session/game/` puts it on
//! `NovaState`: the threads, the console switch, the toasts.

pub mod sleep;

use sleep::Sleep;
use std::{
    path::Path,
    process::{Command, Stdio},
};

/// The console the game session takes (`TTYPath` of its unit).
pub const VT: i32 = 7;
/// Steam, for its first setup in a window here.
pub const STEAM: &str = "/usr/games/steam";
/// The session's script; `ready` says whether Steam is set up.
pub const SCRIPT: &str = "/usr/local/lib/nova/nova-game";

/// Starts and stops the game session: systemd's [`Unit`] here, a fake in tests.
pub trait Service: Send + Sync {
    /// It is installed on this computer.
    fn installed(&self) -> bool;
    /// Steam has been set up (licence accepted, logged in) and can start
    /// straight into its console interface.
    fn ready(&self) -> bool;
    fn running(&self) -> bool;
    fn start(&self) -> Result<(), String>;
    fn stop(&self) -> Result<(), String>;
    /// Nothing in it runs until [`Service::thaw`]; either is a no-op when
    /// already so.
    fn freeze(&self) -> Result<(), String>;
    fn thaw(&self) -> Result<(), String>;
    /// It is frozen while NovaOS is on the screen (not `background=run`).
    fn sleeps_away(&self) -> bool;
}

/// `nova-game@<user>.service`, put in place by `scripts/install-game-mode`
/// with a polkit rule that lets its user start and stop it.
pub struct Unit {
    name: String,
}

impl Unit {
    const TEMPLATE: &'static str = "/etc/systemd/system/nova-game@.service";

    pub fn for_user(user: &str) -> Self {
        Self { name: format!("nova-game@{user}.service") }
    }

    fn systemctl(&self, verb: &str) -> Result<(), String> {
        // No password prompt: the compositor's stdin is the TTY under the desktop.
        let out = Command::new("systemctl").args(["--no-ask-password", verb, &self.name]).stdin(Stdio::null()).output();
        match out {
            Ok(o) if o.status.success() => Ok(()),
            Ok(o) => {
                let text = String::from_utf8_lossy(&o.stderr).trim().to_owned();
                Err(if text.is_empty() { format!("systemctl {verb}: {}", o.status) } else { text })
            }
            Err(err) => Err(format!("systemctl: {err}")),
        }
    }

    /// systemd's `FreezeUnit` or `ThawUnit`, answered once the cgroup is
    /// frozen or thawed. Not `systemctl freeze`: it takes a reference on the
    /// unit first, which the polkit rule does not allow; the methods
    /// themselves are checked as a stop and a start of the unit, which it does.
    fn freezer(&self, method: &str) -> Result<(), String> {
        let out = Command::new("busctl")
            .args(["call", "--system", "--allow-interactive-authorization=false", "--quiet"])
            .args(["org.freedesktop.systemd1", "/org/freedesktop/systemd1", "org.freedesktop.systemd1.Manager"])
            .args([method, "s", &self.name])
            .stdin(Stdio::null())
            .output();
        match out {
            Ok(o) if o.status.success() => Ok(()),
            Ok(o) => Err(format!("{method}: {}", String::from_utf8_lossy(&o.stderr).trim())),
            Err(err) => Err(format!("busctl: {err}")),
        }
    }
}

impl Service for Unit {
    fn installed(&self) -> bool {
        Path::new(Self::TEMPLATE).exists()
    }

    fn ready(&self) -> bool {
        let status = Command::new(SCRIPT).arg("ready").stdin(Stdio::null()).stdout(Stdio::null()).stderr(Stdio::null()).status();
        status.is_ok_and(|s| s.success())
    }

    fn running(&self) -> bool {
        let status = Command::new("systemctl").args(["is-active", "--quiet", &self.name]).stdin(Stdio::null()).status();
        status.is_ok_and(|s| s.success())
    }

    fn start(&self) -> Result<(), String> {
        self.systemctl("start")
    }

    fn stop(&self) -> Result<(), String> {
        self.systemctl("stop")
    }

    fn freeze(&self) -> Result<(), String> {
        self.freezer("FreezeUnit")
    }

    fn thaw(&self) -> Result<(), String> {
        self.freezer("ThawUnit")
    }

    fn sleeps_away(&self) -> bool {
        // Read on the service's thread, each time: a changed line counts at once.
        sleep::sleeps_away(&std::fs::read_to_string(nova_paths::xdg::nova_config("game-mode.conf")).unwrap_or_default())
    }
}

/// Where the game session is, as NovaOS last saw it.
#[derive(Debug, Clone, Copy, PartialEq, Eq, Default)]
pub enum Phase {
    #[default]
    Off,
    Starting,
    On,
    Stopping,
}

/// What the user asked for: the control centre's button turns it on or
/// off, the top bar's gamepad and the shortcut go to it.
#[derive(Debug, Clone, Copy, PartialEq, Eq)]
pub enum Want {
    Toggle,
    Show,
}

/// What to do about a request in a phase.
#[derive(Debug, Clone, Copy, PartialEq, Eq)]
pub enum Step {
    /// Go to the game session, starting it when it does not run ([`enter`]).
    Enter,
    Stop,
    /// A start or stop is under way: the request waits for nothing.
    Wait,
    NotInstalled,
}

pub fn step(installed: bool, phase: Phase, want: Want) -> Step {
    match (installed, phase, want) {
        (false, ..) => Step::NotInstalled,
        (_, Phase::Starting | Phase::Stopping, _) => Step::Wait,
        (_, Phase::Off, _) | (_, Phase::On, Want::Show) => Step::Enter,
        (_, Phase::On, Want::Toggle) => Step::Stop,
    }
}

/// What a thread found out.
#[derive(Debug, PartialEq, Eq)]
pub enum Seen {
    Looked { installed: bool, running: bool },
    /// It runs: show its console.
    Running,
    /// Steam was never set up: it opens in a window here instead.
    NotReady,
    Started(Result<(), String>),
    Stopped(Result<(), String>),
    /// It was woken as NovaOS's console went away.
    Woken,
}

/// Going to the game session, on a thread: its console only while it runs
/// (the gamepad may outlive it when Steam was closed from elsewhere), a
/// start only when Steam can come up without dialogs gamescope would hide.
/// One that sleeps is woken before its console is shown.
pub fn enter(s: &dyn Service, sleep: &Sleep) -> Seen {
    if s.running() {
        sleep.want_awake(true);
        if let Err(err) = sleep.settle(s) {
            tracing::warn!(%err, "game mode: cannot wake it");
        }
        Seen::Running
    } else if !s.ready() {
        Seen::NotReady
    } else {
        // Its unit switches to its console as it starts.
        Seen::Started(s.start())
    }
}

#[cfg(test)]
mod tests {
    use super::*;

    #[test]
    fn the_button_turns_it_on_and_off_the_gamepad_goes_to_it() {
        assert_eq!(step(true, Phase::Off, Want::Toggle), Step::Enter);
        assert_eq!(step(true, Phase::On, Want::Toggle), Step::Stop);
        assert_eq!(step(true, Phase::Off, Want::Show), Step::Enter, "going to it turns it on first");
        assert_eq!(step(true, Phase::On, Want::Show), Step::Enter);
    }

    /// A game session as a test sets it up; counts the starts.
    struct Fake {
        ready: bool,
        running: bool,
        starts: std::sync::atomic::AtomicUsize,
    }

    impl Service for Fake {
        fn installed(&self) -> bool {
            true
        }
        fn ready(&self) -> bool {
            self.ready
        }
        fn running(&self) -> bool {
            self.running
        }
        fn start(&self) -> Result<(), String> {
            self.starts.fetch_add(1, std::sync::atomic::Ordering::Relaxed);
            Ok(())
        }
        fn stop(&self) -> Result<(), String> {
            Ok(())
        }
        fn freeze(&self) -> Result<(), String> {
            Ok(())
        }
        fn thaw(&self) -> Result<(), String> {
            Ok(())
        }
        fn sleeps_away(&self) -> bool {
            true
        }
    }

    fn fake(ready: bool, running: bool) -> Fake {
        Fake { ready, running, starts: Default::default() }
    }

    #[test]
    fn its_console_is_shown_only_while_it_runs_and_steam_unset_gets_a_window() {
        let on = fake(true, true);
        assert_eq!(enter(&on, &Sleep::default()), Seen::Running, "running: switch to it, no second start");
        assert_eq!(on.starts.into_inner(), 0);
        let never = fake(false, false);
        assert_eq!(enter(&never, &Sleep::default()), Seen::NotReady, "Steam never set up: no session gamescope would leave black");
        assert_eq!(never.starts.into_inner(), 0);
        let off = fake(true, false);
        assert_eq!(enter(&off, &Sleep::default()), Seen::Started(Ok(())), "closed from elsewhere: started again, not an empty console");
        assert_eq!(off.starts.into_inner(), 1);
    }

    #[test]
    fn requests_wait_while_it_starts_or_stops() {
        for phase in [Phase::Starting, Phase::Stopping] {
            assert_eq!(step(true, phase, Want::Toggle), Step::Wait);
            assert_eq!(step(true, phase, Want::Show), Step::Wait);
        }
        assert_eq!(step(false, Phase::Off, Want::Show), Step::NotInstalled);
    }
}
