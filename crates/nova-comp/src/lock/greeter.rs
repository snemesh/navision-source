// SPDX-License-Identifier: FSL-1.1-ALv2
// Copyright (c) 2026 Sergey Nemesh <snemesh@gmail.com>
//! NovaOS's login screen: `nova-comp --greeter`, started by greetd as its
//! greeter (`scripts/nova-greeter`, `docs/adr/0003-login-window.md`). It is
//! the lock screen from the first frame, with every person of the machine
//! to pick from; the password goes to greetd ([`nova_auth::greetd`]), which
//! runs PAM as root, opens the keyring and, once this compositor has
//! exited, starts the session on the same console.

use super::entry::{Entry, Person};
use crate::{frame::clock::Redraw, state::NovaState};
use nova_auth::faillock::Policy;
use smithay::reexports::calloop::channel;
use std::sync::{Arc, Mutex};

/// What the session starts with. greetd sources `~/.profile` before the
/// command, and NovaOS's autostart there (`scripts/install-novaos`) starts
/// NovaOS on tty1 unless `XDG_CURRENT_DESKTOP` is set: set, it steps aside,
/// and [`command`] unsets it again for `nova-session`, which refuses to
/// start inside a NovaOS. No user's file needs changing.
pub const SESSION_ENV: [&str; 2] = ["NOVA_LOGIN=greeter", "XDG_CURRENT_DESKTOP=NovaOS"];

/// The command line greetd starts for `session` (`/usr/local/bin/novaos`).
pub fn command(session: &str) -> Vec<String> {
    ["env", "-u", "XDG_CURRENT_DESKTOP", session].map(String::from).to_vec()
}

/// The login screen: the session's command line once a password passed.
pub struct Greeter {
    pub session: Vec<String>,
}

/// The people of the machine, read off the main thread.
pub(super) fn people() -> Vec<Person> {
    nova_auth::users::system_people().into_iter().map(|u| Person::new(u.name, u.full_name)).collect()
}

impl NovaState {
    /// Become the login screen: locked from the start, no mark on disk
    /// (nothing of a session is behind it), greetd checks the passwords.
    pub fn greet(&mut self, session: Vec<String>) {
        tracing::info!(?session, "NovaOS login screen");
        self.lock.greeter = Some(Greeter { session });
        self.lock.locked = true;
        self.lock.checker = Some(Arc::new(Mutex::new(Box::<nova_auth::greetd::Greetd>::default())));
        // Who is on the machine is read on a thread; until then the screen shows no one.
        self.lock.entry = Entry::new(Vec::new(), Policy::NONE);
        self.prepare_entry();
        self.lock_changed();
    }

    pub fn greeter_shown(&self) -> bool {
        self.lock.greeter.is_some()
    }

    /// The password passed: greetd starts the session once this
    /// compositor exits, which it does as soon as greetd took the command.
    pub(super) fn start_session(&mut self) {
        let (Some(greeter), Some(checker)) = (&self.lock.greeter, self.lock.checker.clone()) else { return };
        let cmd = greeter.session.clone();
        let (tx, rx) = channel::channel::<Result<(), String>>();
        let inserted = self.loop_handle.insert_source(rx, |event, _, state| {
            if let channel::Event::Msg(started) = event {
                match started {
                    Ok(()) => {
                        tracing::info!("greetd starts the session; the login screen leaves");
                        state.loop_signal.stop();
                    }
                    Err(why) => {
                        tracing::warn!(%why, "greetd did not start the session");
                        state.lock.entry.say(format!("Сеанс не запустился: {why}"));
                        state.frame.redraw(Redraw::Lock);
                    }
                }
            }
        });
        if let Err(err) = inserted {
            tracing::warn!(error = %err.error, "cannot hear greetd");
            return;
        }
        let spawned = nova_panic::spawn("greetd-start", move || {
            let mut check = checker.lock().unwrap_or_else(|p| p.into_inner());
            let _ = tx.send(check.start(cmd, SESSION_ENV.map(String::from).to_vec()));
        });
        if let Err(err) = spawned {
            self.lock.entry.say(format!("Сеанс не запустился: {err}"));
        }
    }
}

#[cfg(test)]
mod tests {
    use super::*;

    #[test]
    fn the_session_unsets_what_kept_the_profile_from_starting_it() {
        assert_eq!(command("/usr/local/bin/novaos"), ["env", "-u", "XDG_CURRENT_DESKTOP", "/usr/local/bin/novaos"]);
        assert!(SESSION_ENV.contains(&"XDG_CURRENT_DESKTOP=NovaOS"));
    }
}
