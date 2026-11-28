// SPDX-License-Identifier: FSL-1.1-ALv2
// Copyright (c) 2026 Sergey Nemesh <snemesh@gmail.com>
//! Игровой режим: Steam's console interface in gamescope, a login session of
//! its own on console [`VT`] beside NovaOS (`session/nova-game@.service`).
//! The control centre turns it on and off; the top bar's gamepad and Super+G
//! switch to it like to one more desktop, and Super+G inside it comes back
//! (`scripts/nova-game` gives gamescope that key). Steam that was never set up
//! opens in a window here instead: its licence and login dialogs are not
//! shown by gamescope, which would leave a black screen. NovaOS switches to
//! the game's console only while its session runs, so it never shows an
//! empty one. Starting, stopping and looking at it go through a [`Service`]
//! on a thread. Off, it takes nothing; NovaOS looks at it again only when its
//! own console comes back, as the game session ends only while it is away.
//! On, it sleeps while NovaOS is on the screen ([`nova_game::sleep`]).

//! Without the compositor — the service, the steps, the sleep — it is
//! `nova-game`; here it is put on `NovaState`.

use crate::frame::clock::Redraw;
use crate::state::NovaState;
use nova_game::{enter, sleep::Sleep, step, Phase, Seen, Service, Step, Want, STEAM};
pub use nova_game::{Unit, VT};
use smithay::{backend::session::Session as _, reexports::calloop::channel};
use std::sync::Arc;

#[derive(Default)]
pub struct Game {
    installed: bool,
    phase: Phase,
    /// None until the TTY backend has a seat to switch (never headless).
    service: Option<Arc<dyn Service>>,
    tx: Option<channel::Sender<Seen>>,
    sleep: Sleep,
}

impl Game {
    /// Steam and gamescope are installed: the game mode can start.
    pub fn installed(&self) -> bool {
        self.installed
    }

    /// Running, or on its way: the button is lit.
    pub fn on(&self) -> bool {
        matches!(self.phase, Phase::Starting | Phase::On)
    }

    /// The top bar shows the gamepad: there is a game session to go to.
    pub fn shown(&self) -> bool {
        self.phase == Phase::On
    }

    fn seen(&mut self, seen: Seen) -> Option<String> {
        match seen {
            Seen::Looked { installed, running } => {
                self.installed = installed;
                if matches!(self.phase, Phase::Off | Phase::On) {
                    self.phase = if running { Phase::On } else { Phase::Off };
                }
                None
            }
            Seen::Running => {
                self.phase = Phase::On;
                None
            }
            Seen::NotReady => {
                self.phase = Phase::Off;
                None
            }
            Seen::Started(result) => {
                self.phase = if result.is_ok() { Phase::On } else { Phase::Off };
                result.err()
            }
            Seen::Stopped(result) => {
                // A refused stop leaves it running.
                self.phase = if result.is_ok() { Phase::Off } else { Phase::On };
                result.err()
            }
            Seen::Woken => None,
        }
    }
}

impl NovaState {
    /// The TTY backend has a seat: the game mode can be used from here on.
    pub fn game_init(&mut self, service: Arc<dyn Service>) {
        let (tx, rx) = channel::channel::<Seen>();
        let inserted = self.loop_handle.insert_source(rx, |event, _, state| {
            if let channel::Event::Msg(seen) = event {
                match seen {
                    Seen::Running => state.game_console(),
                    Seen::NotReady => state.game_set_up(),
                    _ => {}
                }
                if let Some(err) = state.game.seen(seen) {
                    tracing::warn!(%err, "game mode");
                    state.toast(format!("Игровой режим: {err}"));
                }
                state.frame.redraw(Redraw::Game);
            }
        });
        if let Err(err) = inserted {
            tracing::warn!(error = %err.error, "cannot watch the game mode");
            return;
        }
        self.game.service = Some(service);
        self.game.tx = Some(tx);
        self.game_look();
    }

    /// Whether it is installed and running: at start, and when our console
    /// is back (leaving Steam may have ended it meanwhile). One that runs
    /// goes to sleep behind NovaOS.
    pub fn game_look(&mut self) {
        let sleep = self.game.sleep.clone();
        self.game_run(move |s| {
            let seen = Seen::Looked { installed: s.installed(), running: s.running() };
            if let Err(err) = sleep.settle(s) {
                tracing::warn!(%err, "game mode: cannot put it to sleep");
            }
            seen
        });
    }

    /// NovaOS's console goes away (`false`, to the game's or any other) or
    /// comes back (`true`).
    pub fn game_novaos_shown(&mut self, shown: bool) {
        self.game.sleep.want_awake(!shown);
        if shown {
            self.game_look();
        } else {
            let sleep = self.game.sleep.clone();
            self.game_run(move |s| {
                if let Err(err) = sleep.settle(s) {
                    tracing::warn!(%err, "game mode: cannot wake it");
                }
                // Nothing new to see: the phase stays.
                Seen::Woken
            });
        }
    }

    /// The control centre's button: on, or off.
    pub fn game_toggle(&mut self) {
        self.game_want(Want::Toggle);
    }

    /// The top bar's gamepad and the shortcut: go to it, turning it on first.
    pub fn game_show(&mut self) {
        self.game_want(Want::Show);
    }

    fn game_want(&mut self, want: Want) {
        if self.game.service.is_none() {
            return;
        }
        match step(self.game.installed, self.game.phase, want) {
            Step::NotInstalled => self.toast("Игровой режим не установлен: sudo scripts/install-game-mode"),
            Step::Wait => {}
            Step::Enter => {
                self.close_control();
                self.game.phase = Phase::Starting;
                let sleep = self.game.sleep.clone();
                self.game_run(move |s| enter(s, &sleep));
            }
            Step::Stop => {
                self.game.phase = Phase::Stopping;
                let sleep = self.game.sleep.clone();
                self.game_run(move |s| Seen::Stopped(sleep.stop(s)));
            }
        }
        self.frame.redraw(Redraw::Game);
    }

    /// The game session runs: its console comes to the screen.
    fn game_console(&mut self) {
        if let Some(seat) = self.session.libseat() {
            if let Err(err) = seat.change_vt(VT) {
                tracing::warn!(?err, "cannot switch to the game session");
                // Still behind NovaOS: back to sleep.
                self.game_novaos_shown(true);
            }
        }
    }

    /// Steam's licence, update and login need windows: they get them here.
    fn game_set_up(&mut self) {
        self.spawn(STEAM);
        self.toast("Steam ещё не настроен: примите лицензию и войдите в окне Steam, потом снова нажмите геймпад");
    }

    /// `systemctl` waits on D-Bus (a stop, on Steam saving): off the loop.
    fn game_run(&mut self, job: impl FnOnce(&dyn Service) -> Seen + Send + 'static) {
        let (Some(service), Some(tx)) = (self.game.service.clone(), self.game.tx.clone()) else { return };
        let spawned = nova_panic::spawn("game-systemctl", move || {
            let _ = tx.send(job(service.as_ref()));
        });
        if let Err(err) = spawned {
            tracing::warn!(%err, "game mode: no thread to run systemctl");
        }
    }
}

#[cfg(test)]
mod tests {
    use super::*;

    #[test]
    fn what_threads_find_moves_the_phase() {
        let mut g = Game::default();
        assert_eq!(g.seen(Seen::Looked { installed: true, running: true }), None);
        assert!(g.installed && g.shown());
        g.phase = Phase::Stopping;
        g.seen(Seen::Looked { installed: true, running: true });
        assert_eq!(g.phase, Phase::Stopping, "a look does not cut a stop short");
        assert_eq!(g.seen(Seen::Stopped(Err("refused".into()))), Some("refused".into()));
        assert_eq!(g.phase, Phase::On, "a refused stop leaves it running");
        g.seen(Seen::Stopped(Ok(())));
        assert!(!g.on());
        g.phase = Phase::Starting;
        assert!(g.on() && !g.shown(), "lit while it starts, no gamepad yet");
        g.seen(Seen::Started(Err("no unit".into())));
        assert_eq!(g.phase, Phase::Off);
        g.seen(Seen::Looked { installed: true, running: true });
        g.seen(Seen::Looked { installed: true, running: false });
        assert_eq!(g.phase, Phase::Off, "Steam left while NovaOS was away");
        g.phase = Phase::Starting;
        g.seen(Seen::NotReady);
        assert_eq!(g.phase, Phase::Off, "set up first");
        g.phase = Phase::Starting;
        g.seen(Seen::Running);
        assert!(g.shown());
    }
}
