// SPDX-License-Identifier: FSL-1.1-ALv2
// Copyright (c) 2026 Sergey Nemesh <snemesh@gmail.com>
//! Whether a password is the user's: the one contract NovaOS's lock and
//! login screens ask through ([`Authenticate`]), whoever checks it.
//!
//! In the user's session the check is PAM, run in a process of its own for
//! each attempt ([`Helper`], the `nova-auth` program): PAM loads foreign
//! modules, sleeps after a wrong password and waits on `unix_chkpwd`, none
//! of which the compositor may do. On the login screen greetd runs PAM as
//! root and the screen talks to it ([`greetd::Greetd`]). Both answer with an
//! [`Outcome`]; neither writes the password anywhere but to PAM
//! (`docs/adr/0003-login-window.md`).

pub mod faillock;
pub mod greetd;
pub mod logind;
mod helper;
pub mod pam;
mod secret;
pub mod users;
mod verdict;

pub use helper::{Helper, LOCK_SERVICE};
pub use secret::{wipe, Secret};
pub use verdict::{Outcome, Verdict};

/// Checks passwords: blocking, run off the compositor's thread.
pub trait Authenticate: Send {
    /// Whether `password` is `user`'s; whatever PAM said on the way comes
    /// along in the outcome.
    fn check(&mut self, user: &str, password: Secret) -> Outcome;

    /// After a check that passed: start `user`'s session with `cmd` and
    /// `env` (the login screen only; the lock screen has its session).
    fn start(&mut self, cmd: Vec<String>, env: Vec<String>) -> Result<(), String> {
        let _ = (cmd, env);
        Err("this check starts no session".into())
    }
}
