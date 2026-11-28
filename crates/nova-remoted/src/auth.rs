// SPDX-License-Identifier: FSL-1.1-ALv2
// Copyright (c) 2026 Sergey Nemesh <snemesh@gmail.com>
//! Who may attach: one-time tokens that `nova-remote attach` hands out over
//! SSH, and the ticket a welcomed client comes back with after a dropped
//! connection. Pure: the caller passes the time, the tests pass their own.
//!
//! A token is used once and expires ([`TOKEN_LIFE`]). A ticket is replaced
//! on every welcome, so a ticket that leaked (a log, a copied file) stops
//! working the next time its owner connects; a ticket is not stored on
//! disk, so a daemon that restarted knows none and the client goes
//! through SSH again, as on its first connection.

use std::time::{Duration, Instant};

/// How long a token from `nova-remote attach` stays good. Why: the client
/// reads it from the SSH command it ran itself and connects at once (a
/// second on a slow link); a token nobody used is only a risk (terminal
/// scrollback, a log). What it cuts: a client that took longer than this
/// between SSH and QUIC; it runs `attach` again (the client does it
/// itself), nothing else is lost. On a loaded server this is still minutes
/// against a second of work. The person sees "the token expired" only if
/// they typed the command by hand and waited.
pub const TOKEN_LIFE: Duration = Duration::from_secs(120);

/// Random bytes in a token or ticket: 256 bits, as an SSH session key.
const SECRET: usize = 32;

/// A new random secret, hex.
pub fn secret() -> std::io::Result<String> {
    let mut bytes = [0u8; SECRET];
    getrandom::fill(&mut bytes).map_err(|e| std::io::Error::other(format!("no randomness: {e}")))?;
    Ok(bytes.iter().map(|b| format!("{b:02x}")).collect())
}

/// What a hello's proof was.
#[derive(Debug, PartialEq, Eq)]
pub enum Proof {
    Token,
    Ticket,
}

#[derive(Default, Debug)]
pub struct Keys {
    /// Tokens not used yet, and when each was made.
    tokens: Vec<(String, Instant)>,
    /// The current ticket of the session.
    ticket: Option<String>,
}

impl Keys {
    /// Remember a token made at `now`.
    pub fn add_token(&mut self, token: String, now: Instant) {
        self.drop_expired(now);
        self.tokens.push((token, now));
    }

    /// Whether `auth` lets a client in at `now`; a token is spent by it.
    pub fn check(&mut self, auth: &nova_remote_protocol::Auth, now: Instant) -> Option<Proof> {
        use nova_remote_protocol::Auth;
        self.drop_expired(now);
        match auth {
            Auth::Token(token) => {
                let i = self.tokens.iter().position(|(t, _)| same(t, token))?;
                self.tokens.swap_remove(i);
                Some(Proof::Token)
            }
            Auth::Ticket(ticket) => self.ticket.as_deref().is_some_and(|t| same(t, ticket)).then_some(Proof::Ticket),
        }
    }

    /// A new ticket for the session, replacing the one before.
    pub fn renew_ticket(&mut self, ticket: String) {
        self.ticket = Some(ticket);
    }

    /// Whether a token is still waiting for its client: the daemon stays.
    pub fn waiting(&mut self, now: Instant) -> bool {
        self.drop_expired(now);
        !self.tokens.is_empty()
    }

    /// When the soonest token expires, if any.
    pub fn next_expiry(&self) -> Option<Instant> {
        self.tokens.iter().map(|(_, at)| *at + TOKEN_LIFE).min()
    }

    fn drop_expired(&mut self, now: Instant) {
        self.tokens.retain(|(_, at)| now.duration_since(*at) < TOKEN_LIFE);
    }
}

/// Compared in constant time: how long a wrong guess takes says nothing
/// about how much of it was right.
fn same(a: &str, b: &str) -> bool {
    a.len() == b.len() && a.bytes().zip(b.bytes()).fold(0u8, |acc, (x, y)| acc | (x ^ y)) == 0
}

#[cfg(test)]
mod tests {
    use super::*;
    use nova_remote_protocol::Auth;

    #[test]
    fn a_token_works_once_and_expires() {
        let mut keys = Keys::default();
        let t0 = Instant::now();
        keys.add_token("aa".into(), t0);
        keys.add_token("bb".into(), t0);
        assert_eq!(keys.check(&Auth::Token("aa".into()), t0), Some(Proof::Token));
        assert_eq!(keys.check(&Auth::Token("aa".into()), t0), None, "spent");
        assert!(keys.waiting(t0));
        assert_eq!(keys.next_expiry(), Some(t0 + TOKEN_LIFE));
        assert_eq!(keys.check(&Auth::Token("bb".into()), t0 + TOKEN_LIFE), None, "expired");
        assert!(!keys.waiting(t0 + TOKEN_LIFE));
    }

    #[test]
    fn only_the_latest_ticket_works() {
        let mut keys = Keys::default();
        let now = Instant::now();
        assert_eq!(keys.check(&Auth::Ticket("x".into()), now), None, "no session yet");
        keys.renew_ticket("one".into());
        assert_eq!(keys.check(&Auth::Ticket("one".into()), now), Some(Proof::Ticket));
        keys.renew_ticket("two".into());
        assert_eq!(keys.check(&Auth::Ticket("one".into()), now), None);
        assert_eq!(keys.check(&Auth::Ticket("on".into()), now), None);
        assert_eq!(keys.check(&Auth::Ticket("two".into()), now), Some(Proof::Ticket));
    }

    #[test]
    fn secrets_are_long_and_new() {
        let (a, b) = (secret().unwrap(), secret().unwrap());
        assert_eq!(a.len(), 64);
        assert_ne!(a, b);
    }
}
