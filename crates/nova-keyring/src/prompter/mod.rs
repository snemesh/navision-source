// SPDX-License-Identifier: FSL-1.1-ALv2
// Copyright (c) 2026 Sergey Nemesh <snemesh@gmail.com>
//! The system prompter gnome-keyring asks for passwords, as gcr's
//! `GcrSystemPrompter` behaves (`gcr/gcr-system-prompter.c`), without the
//! bus: what each call of `org.gnome.keyring.internal.Prompter` does to
//! the prompts, and what goes back to the caller ([`Out`]). [`bus`] is the
//! D-Bus adapter around it; the dialog is whatever [`Out::Show`] reaches.
//!
//! One prompt at a time, the rest wait their turn (gcr's single mode):
//!
//! 1. `BeginPrompting(callback)`: the caller queues; when its turn comes the
//!    prompter answers `PromptReady("", {}, our public key)`.
//! 2. `PerformPrompt(callback, "password", properties, its public key)`:
//!    the dialog shows (or, for a retry, says the daemon's warning); the
//!    user's password goes back as `PromptReady("yes", {password-strength},
//!    sealed)`, a cancel as `PromptReady("no", …)`. A new password (`password-new`)
//!    is asked twice and must match.
//! 3. `StopPrompting(callback)`: the dialog goes, `PromptDone()` is sent.
//!
//! A caller that leaves the bus loses its prompts. `confirm` prompts
//! (gnome-keyring asks one only before keeping passwords unencrypted) are
//! answered «no» without a dialog: NovaOS never stores secrets in the clear.

pub mod bus;
mod props;
pub mod words;

pub use props::{Changes, Props};

use crate::exchange::Exchange;
use std::collections::VecDeque;
use zeroize::Zeroizing;

/// Who asks: the caller's unique bus name and its callback object.
#[derive(Debug, Clone, PartialEq, Eq, Hash)]
pub struct Callback {
    pub name: String,
    pub path: String,
}

/// The answer in `PromptReady`.
#[derive(Debug, Clone, Copy, PartialEq, Eq)]
pub enum Reply {
    /// Ready for `PerformPrompt` (the first answer).
    None,
    /// The password came, with its `password-strength`: gcr's prompters
    /// send 0 for an empty password and more otherwise, and gnome-keyring
    /// takes a new keyring's password of strength 0 for none at all — it
    /// asks to store the secrets unencrypted, which we refuse, and the
    /// password is asked again.
    Yes { strength: i32 },
    No,
}

impl Reply {
    pub fn word(self) -> &'static str {
        match self {
            Reply::None => "",
            Reply::Yes { .. } => "yes",
            Reply::No => "no",
        }
    }
}

/// What the prompter does in turn.
#[derive(Debug, PartialEq, Eq)]
pub enum Out {
    /// `PromptReady(reply, properties, exchange)` to the caller.
    Ready { to: Callback, reply: Reply, exchange: String },
    /// `PromptDone()` to the caller.
    Done { to: Callback },
    /// The dialog for prompt `id`.
    Show { id: u64, props: Props },
    /// The dialog of `id` says `message` and takes the password again.
    Retry { id: u64, message: String },
    /// The dialog of `id` goes.
    Close { id: u64 },
}

/// Why a call was refused (an error reply on the bus).
#[derive(Debug, Clone, PartialEq, Eq)]
pub enum Refused {
    /// `PerformPrompt` without `BeginPrompting`, or before our ready.
    NotBegun,
    Busy,
    BadExchange,
    BadType,
}

impl Refused {
    pub fn text(&self) -> &'static str {
        match self {
            Refused::NotBegun => "Not begun prompting for this prompt callback",
            Refused::Busy => "Already performing a prompt for this prompt callback",
            Refused::BadExchange => "Invalid secret exchange received",
            Refused::BadType => "Invalid type argument",
        }
    }
}

/// The prompt being shown.
struct Active {
    to: Callback,
    id: u64,
    exchange: Exchange,
    props: Props,
    /// The dialog is up (it stays between a wrong password and the retry).
    shown: bool,
    /// A `PerformPrompt` waits for the user's answer.
    asking: bool,
    /// The first of a new password's two entries.
    first: Option<Zeroizing<String>>,
}

#[derive(Default)]
pub(crate) struct Prompter {
    waiting: VecDeque<Callback>,
    active: Option<Active>,
    next_id: u64,
}

impl Prompter {
    /// Nothing asked, nothing waits: the process may go.
    pub fn idle(&self) -> bool {
        self.active.is_none() && self.waiting.is_empty()
    }

    pub fn begin(&mut self, to: Callback) -> std::io::Result<Vec<Out>> {
        if self.active.as_ref().is_some_and(|a| a.to == to) || self.waiting.contains(&to) {
            return Ok(Vec::new());
        }
        self.waiting.push_back(to);
        self.next()
    }

    pub fn perform(&mut self, from: &Callback, kind: &str, changes: Changes, exchange: &str) -> Result<Vec<Out>, Refused> {
        let a = self.active.as_mut().filter(|a| &a.to == from).ok_or(Refused::NotBegun)?;
        if a.asking {
            return Err(Refused::Busy);
        }
        if kind != "password" && kind != "confirm" {
            return Err(Refused::BadType);
        }
        a.exchange.receive(exchange).map_err(|_| Refused::BadExchange)?;
        a.props.apply(changes);
        if kind == "confirm" {
            tracing::info!(message = %a.props.message, "keyring: a confirm prompt is answered no (secrets are never stored unencrypted)");
            let exchange = a.exchange.send(None).map_err(|_| Refused::BadExchange)?;
            return Ok(vec![Out::Ready { to: a.to.clone(), reply: Reply::No, exchange }]);
        }
        a.asking = true;
        a.first = None;
        if !a.shown {
            a.shown = true;
            return Ok(vec![Out::Show { id: a.id, props: a.props.clone() }]);
        }
        // The same prompt again: the daemon's warning says why.
        let message = if a.props.warning.is_empty() { "Неверный пароль".to_string() } else { a.props.warning.clone() };
        Ok(vec![Out::Retry { id: a.id, message }])
    }

    /// The user typed `secret` in dialog `id`.
    pub fn answer(&mut self, id: u64, secret: Zeroizing<String>) -> Vec<Out> {
        let Some(a) = self.active.as_mut().filter(|a| a.id == id && a.asking) else { return Vec::new() };
        if a.props.password_new {
            match a.first.take() {
                None => {
                    a.first = Some(secret);
                    return vec![Out::Retry { id, message: "Повторите пароль".into() }];
                }
                Some(first) if *first != *secret => return vec![Out::Retry { id, message: "Пароли не совпадают".into() }],
                Some(_) => {}
            }
        }
        a.asking = false;
        let strength = i32::from(!secret.is_empty());
        match a.exchange.send(Some(secret.as_bytes())) {
            Ok(exchange) => vec![Out::Ready { to: a.to.clone(), reply: Reply::Yes { strength }, exchange }],
            Err(e) => {
                tracing::warn!(%e, "keyring: no randomness for the exchange; the prompt is cancelled");
                self.dismiss(id)
            }
        }
    }

    /// The user cancelled dialog `id`, or it could not be shown: the
    /// caller hears «no» and the dialog is gone.
    pub fn dismiss(&mut self, id: u64) -> Vec<Out> {
        let Some(a) = self.active.as_mut().filter(|a| a.id == id) else { return Vec::new() };
        let mut out = Vec::new();
        if std::mem::take(&mut a.shown) {
            out.push(Out::Close { id });
        }
        if std::mem::take(&mut a.asking) {
            a.first = None;
            // Without randomness the begin message (no secret) still says no.
            let exchange = a.exchange.send(None).unwrap_or_else(|_| a.exchange.begin());
            out.push(Out::Ready { to: a.to.clone(), reply: Reply::No, exchange });
        }
        out
    }

    pub fn stop(&mut self, from: &Callback) -> std::io::Result<Vec<Out>> {
        let mut out = Vec::new();
        self.waiting.retain(|c| c != from);
        if let Some(a) = self.active.take_if(|a| &a.to == from) {
            if a.shown {
                out.push(Out::Close { id: a.id });
            }
        }
        out.push(Out::Done { to: from.clone() });
        out.extend(self.next()?);
        Ok(out)
    }

    /// Caller `name` left the bus: its prompts end without a word to it.
    pub fn vanished(&mut self, name: &str) -> std::io::Result<Vec<Out>> {
        let mut out = Vec::new();
        self.waiting.retain(|c| c.name != name);
        if let Some(a) = self.active.take_if(|a| a.to.name == name) {
            if a.shown {
                out.push(Out::Close { id: a.id });
            }
        }
        out.extend(self.next()?);
        Ok(out)
    }

    /// The next caller's turn, when no prompt is shown.
    fn next(&mut self) -> std::io::Result<Vec<Out>> {
        if self.active.is_some() {
            return Ok(Vec::new());
        }
        let Some(to) = self.waiting.pop_front() else { return Ok(Vec::new()) };
        self.next_id += 1;
        let exchange = Exchange::new()?;
        let ready = Out::Ready { to: to.clone(), reply: Reply::None, exchange: exchange.begin() };
        self.active = Some(Active { to, id: self.next_id, exchange, props: Props::default(), shown: false, asking: false, first: None });
        Ok(vec![ready])
    }
}

#[cfg(test)]
mod tests;
