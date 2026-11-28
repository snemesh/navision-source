// SPDX-License-Identifier: FSL-1.1-ALv2
// Copyright (c) 2026 Sergey Nemesh <snemesh@gmail.com>
//! NovaOS's own lock screen: NovaOS locks the session itself (⌃⌘Q, the ⏻
//! menu, `nova-ctl lock`) and opens it with the user's password, checked
//! by PAM in the `nova-auth` process — the same screen that shows when a
//! locker died holding the lock, so that lock opens with the password too
//! (`docs/adr/0003-login-window.md`).
//!
//! The password never stays: the field's text is wiped as it goes to the
//! check, the check gets it on a pipe, and the log says only how it ended.

use super::entry::{Entry, Hold, Person};
use crate::{
    frame::clock::Redraw,
    input::Shortcut,
    keyboard::keymap::{Mods as KeyMods, Table},
    state::NovaState,
};
use nova_auth::{faillock::Policy, Authenticate, Outcome, Verdict};
use nova_shell_ui::{LockAction, LockButton};
use smithay::{
    input::keyboard::{Keysym, ModifiersState},
    reexports::calloop::channel,
};
use std::{
    path::{Path, PathBuf},
    sync::{Arc, Mutex},
    time::Instant,
};

/// The lock screen's PAM service (`scripts/install-lock`); `login`'s stack
/// where it is not installed, which checks the same password and, with
/// ADR-0002's lines, opens the keyring too.
fn lock_service(installed: bool) -> &'static str {
    if installed {
        nova_auth::LOCK_SERVICE
    } else {
        "login"
    }
}

/// The `nova-auth` program next to this compositor, if it is there: without
/// it nothing could open the lock, so NovaOS does not lock.
pub(crate) fn helper_program() -> Option<PathBuf> {
    let exe = std::env::current_exe().ok()?;
    let installed = |p: &Path| p.metadata().is_ok_and(|m| m.is_file());
    // A rebuilt compositor reads "nova-comp (deleted)": its folder is still the place.
    Some(exe.parent()?.join("nova-auth")).filter(|p| installed(p))
}

/// What the screen knows of the system, read off the main thread.
pub struct Setup {
    pub people: Vec<Person>,
    pub policy: Policy,
    /// The layout the password last went through ([`super::layout`]).
    pub layout: Option<String>,
}

impl Setup {
    /// The session's own user, from the password database.
    fn session() -> Self {
        let login = std::env::var("USER").unwrap_or_default();
        let passwd = std::fs::read_to_string("/etc/passwd").unwrap_or_default();
        let defs = std::fs::read_to_string("/etc/login.defs").unwrap_or_default();
        let name = nova_auth::users::people(&passwd, &defs).into_iter().find(|u| u.name == login).map_or(login.clone(), |u| u.full_name);
        Self { people: vec![Person::new(login, name)], policy: system_policy(), layout: super::layout::read() }
    }
}

/// The system's lockout policy (`nova_auth::faillock`).
fn system_policy() -> Policy {
    Policy::system(Path::new("/etc/pam.d"), Path::new("/etc/security/faillock.conf"))
}

/// Wrong passwords in a row before the hint: macOS shows its hint at the third.
const HINT_AFTER: u32 = 3;

/// The hint after [`HINT_AFTER`] wrong passwords.
fn wrong_hint(layout: &str, caps: bool) -> String {
    if caps {
        format!("Неверный пароль. Включён Caps Lock, раскладка {layout}")
    } else {
        format!("Неверный пароль. Проверьте раскладку: сейчас {layout}")
    }
}

/// The keys of the lock screen (Linux evdev codes).
mod key {
    pub const ESC: u32 = 1;
    pub const BACKSPACE: u32 = 14;
    pub const ENTER: u32 = 28;
    pub const KPENTER: u32 = 96;
    pub const LEFT: u32 = 105;
    pub const RIGHT: u32 = 106;
}

/// The password check: shared by the attempts, each on a thread of its
/// own, one at a time (the screen sends nothing while one is under way).
pub type Checker = Arc<Mutex<Box<dyn Authenticate>>>;

impl NovaState {
    /// NovaOS's own lock screen shows: locked by NovaOS, or the locker
    /// holding the lock is gone.
    pub fn own_lock_shown(&self) -> bool {
        self.lock.abandoned()
    }

    /// Lock the session with NovaOS's own screen. Nothing happens when it
    /// is locked already, or when nothing could open it again (no
    /// `nova-auth` next to the compositor): a lock no password opens would
    /// lock the user out of the session.
    pub fn lock_own(&mut self) {
        if self.lock.hides_desktop() {
            return;
        }
        if helper_program().is_none() {
            tracing::warn!("not locking: nova-auth is not next to the compositor, nothing could unlock");
            self.toast("Не заблокировано: нет программы проверки пароля nova-auth");
            return;
        }
        tracing::info!("session locked by NovaOS");
        self.lock.mark.set(&[]);
        self.lock.locked = true;
        self.lock.locker = super::Locker::default();
        self.lock.lock = None;
        self.lock.surfaces.clear();
        self.lock.shown.clear();
        self.lock.alive = false;
        self.hide_desktop();
        self.lock.entry = Entry::default();
        // At rest: the time, until a key or a click.
        self.lock.look = super::look::Look::default();
        self.ensure_own_screen();
        self.lock_changed();
    }

    /// The own screen can take a password: a check and its people are set
    /// up (once per lock; after a locker died or a restart, too).
    pub(super) fn ensure_own_screen(&mut self) {
        if self.lock.checker.is_none() {
            match helper_program() {
                Some(program) => {
                    let service = lock_service(Path::new("/etc/pam.d").join(nova_auth::LOCK_SERVICE).exists());
                    self.lock.checker = Some(Arc::new(Mutex::new(Box::new(nova_auth::Helper::new(program, service)))));
                }
                None => tracing::warn!("nova-auth is not next to the compositor: the password cannot open this lock, a new locker can"),
            }
        }
        if !self.lock.entry.prepared() {
            self.prepare_entry();
        }
    }

    /// The screen's people and policy: the session's user by `$USER` at
    /// once, the rest read on a thread (the password database and PAM's
    /// files are on disk).
    pub(super) fn prepare_entry(&mut self) {
        let greeter = self.greeter_shown();
        if !greeter {
            let login = std::env::var("USER").unwrap_or_default();
            self.lock.entry = Entry::new(vec![Person::new(login.clone(), login)], Policy::NONE);
        }
        let (tx, rx) = channel::channel::<Setup>();
        let inserted = self.loop_handle.insert_source(rx, |event, _, state| {
            if let channel::Event::Msg(setup) = event {
                state.lock.entry.set_up(setup.people, setup.policy);
                state.use_password_layout(setup.layout);
                state.frame.redraw(Redraw::Lock);
            }
        });
        if let Err(err) = inserted {
            tracing::warn!(error = %err.error, "cannot hear the lock screen's setup");
            return;
        }
        // The login screen's lockouts are pam_faillock's own, in greetd's PAM stack.
        let setup = move || if greeter { Setup { people: super::greeter::people(), policy: Policy::NONE, layout: super::layout::read() } } else { Setup::session() };
        if let Err(err) = nova_panic::spawn("lock-setup", move || drop(tx.send(setup()))) {
            tracing::warn!(%err, "no thread for the lock screen's setup: no lockout policy");
        }
    }

    /// The picture and the field are up: someone is at the screen (or it
    /// is the login screen, which is always ready).
    pub fn lock_awake(&self, now: Instant) -> bool {
        let e = &self.lock.entry;
        self.greeter_shown() || e.typed() > 0 || e.checking() || self.lock.look.awake(now)
    }

    /// A key on NovaOS's own lock screen. Any key wakes it; a character is
    /// typed at once, as on macOS. The keymap's layout switch works here
    /// (xkb's own switch keys switch by themselves), and the layout's badge
    /// follows.
    pub fn own_lock_key(&mut self, pressed: bool, mods: &ModifiersState, evdev: u32, sym: Keysym) {
        if !pressed {
            // xkb's own switch (Alt+Shift) turns the layout as a key goes up.
            self.refresh_layout_label();
            return;
        }
        self.ensure_own_screen();
        let now = Instant::now();
        let was_awake = self.lock_awake(now);
        self.lock.look.wake(now);
        let held = KeyMods::new(mods.ctrl, mods.alt, mods.shift, mods.logo);
        let switch = |table| self.input.keymap().lookup(table, evdev, held, false) == Some(Shortcut::NextLayout);
        if switch(Table::Pc) || (self.mac_layout() && switch(Table::Mac)) {
            self.next_layout();
        } else {
            let greeter = self.greeter_shown();
            let entry = &mut self.lock.entry;
            match evdev {
                // Esc on an empty field puts the screen back to rest.
                key::ESC if entry.typed() == 0 && !entry.checking() && !greeter => self.lock.look.rest(),
                key::ESC => entry.cancel(),
                key::ENTER | key::KPENTER if was_awake => return self.submit_lock_password(),
                key::ENTER | key::KPENTER => {}
                key::BACKSPACE => entry.erase(),
                key::LEFT => entry.step(false),
                key::RIGHT => entry.step(true),
                _ if mods.ctrl || mods.logo || mods.alt => {}
                _ => {
                    if let Some(c) = sym.key_char() {
                        entry.type_char(c);
                    }
                }
            }
        }
        // Caps Lock and a switch by xkb's own keys change what the field shows.
        self.refresh_layout_label();
        self.frame.redraw(Redraw::Lock);
    }

    /// A click on NovaOS's own lock screen.
    pub fn own_lock_click(&mut self, action: LockAction) {
        self.lock.look.wake(Instant::now());
        match action {
            LockAction::Wake => {}
            LockAction::User(i) => self.lock.entry.pick(i),
            LockAction::Submit => return self.submit_lock_password(),
            LockAction::Layout => self.next_layout(),
            LockAction::Button(LockButton::Sleep) => self.systemctl("suspend"),
            LockAction::Button(LockButton::Reboot) => self.systemctl("reboot"),
            LockAction::Button(LockButton::PowerOff) => self.systemctl("poweroff"),
            LockAction::Button(LockButton::SwitchUser) => self.lock.entry.say("Смена пользователя пока не сделана"),
        }
        self.frame.redraw(Redraw::Lock);
    }

    /// Enter: the typed password goes to the check on a thread; its
    /// outcome comes back to [`Self::lock_outcome`].
    fn submit_lock_password(&mut self) {
        let attempt = match self.lock.entry.submit(Instant::now()) {
            Ok(a) => a,
            Err(Hold::LockedOut) => return self.frame.redraw(Redraw::Lock),
            Err(Hold::Empty | Hold::Checking) => return,
        };
        self.frame.redraw(Redraw::Lock);
        let Some(checker) = self.lock.checker.clone() else {
            self.lock_outcome(attempt.id, Outcome::error("нет программы nova-auth"));
            return;
        };
        let (tx, rx) = channel::channel::<(u64, Outcome)>();
        let (asked, mut heard) = (attempt.id, false);
        let inserted = self.loop_handle.insert_source(rx, move |event, _, state| match event {
            channel::Event::Msg((id, out)) => {
                heard = true;
                state.lock_outcome(id, out);
            }
            // The check died without a word: the field must not wait for it for good.
            channel::Event::Closed if !heard => state.lock_outcome(asked, Outcome::error("проверка оборвалась")),
            channel::Event::Closed => {}
        });
        if let Err(err) = inserted {
            tracing::warn!(error = %err.error, "cannot hear the password check");
            self.lock_outcome(attempt.id, Outcome::error("the answer cannot reach the screen"));
            return;
        }
        let id = attempt.id;
        let spawned = nova_panic::spawn("lock-check", move || {
            // A poisoned lock means an earlier check panicked: the checker holds no state worth refusing over.
            let mut check = checker.lock().unwrap_or_else(|p| p.into_inner());
            let out = check.check(&attempt.user, attempt.password);
            let _ = tx.send((attempt.id, out));
        });
        if let Err(err) = spawned {
            self.lock_outcome(id, Outcome::error(format!("no thread for the check: {err}")));
        }
    }

    /// The check of attempt `id` ended.
    fn lock_outcome(&mut self, id: u64, out: Outcome) {
        let verdict = self.lock.entry.outcome(id, out, Instant::now());
        match verdict {
            None => return,
            Some(Verdict::Ok) if self.greeter_shown() => {
                tracing::info!("the password passed on the login screen");
                self.password_layout_passed();
                self.start_session();
            }
            Some(Verdict::Ok) => {
                tracing::info!("the password opened the lock screen");
                self.password_layout_passed();
                self.unlock_own();
                return;
            }
            Some(Verdict::Denied) => {
                tracing::info!("the lock screen's password was wrong");
                self.lock.look.shake(Instant::now());
                self.hint_after_fails();
            }
            Some(Verdict::Locked) => tracing::warn!("the account takes no password now"),
            Some(Verdict::Error(why)) => tracing::warn!(%why, "the lock screen could not check the password"),
        }
        self.frame.redraw(Redraw::Lock);
    }

    /// After a few wrong passwords in a row the line under the field says
    /// what usually goes wrong: the layout and Caps Lock (macOS shows the
    /// password hint at the third).
    fn hint_after_fails(&mut self) {
        if self.lock.entry.fails() < HINT_AFTER || self.lock.entry.message() != Some(super::entry::WRONG) {
            return;
        }
        let caps = self.seat.get_keyboard().is_some_and(|k| k.modifier_state().caps_lock);
        let hint = wrong_hint(self.shell.layout_label(), caps);
        self.lock.entry.say(hint);
    }

    /// A line under the field of the own screen (a power action refused).
    pub fn lock_says(&mut self, text: String) {
        self.lock.entry.say(text);
        self.frame.redraw(Redraw::Lock);
    }

    /// The right password: the session opens, whoever held the lock (a
    /// locker that died, or NovaOS).
    pub(super) fn unlock_own(&mut self) {
        if !self.own_lock_shown() || self.greeter_shown() {
            return;
        }
        tracing::info!("session unlocked by password");
        self.lock.unlocked();
        self.lock_changed();
    }
}

#[cfg(test)]
mod tests {
    use super::*;

    #[test]
    fn the_hint_names_the_layout_and_caps_lock() {
        assert_eq!(wrong_hint("RU", false), "Неверный пароль. Проверьте раскладку: сейчас RU");
        assert!(wrong_hint("EN", true).contains("Caps Lock"));
    }

    #[test]
    fn the_lock_service_falls_back_to_login() {
        assert_eq!(lock_service(true), "nova-lock");
        assert_eq!(lock_service(false), "login");
    }
}
