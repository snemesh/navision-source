// SPDX-License-Identifier: FSL-1.1-ALv2
// Copyright (c) 2026 Sergey Nemesh <snemesh@gmail.com>
//! What the user does on NovaOS's own lock screen, without the compositor:
//! the user picked, the password typed, the check under way, what the last
//! one said, and the wrong passwords counted the system's way
//! (`nova_auth::faillock`). [`super::own`] feeds it keys and outcomes.

use nova_auth::{
    faillock::{Policy, Tally},
    Outcome, Secret, Verdict,
};
use std::time::Instant;

/// What a wrong password says under the field.
pub const WRONG: &str = "Неверный пароль";

/// Characters a password may have (as the Wi‑Fi dialog's).
const MAX_LEN: usize = 1024;

/// A user on the screen.
#[derive(Debug, Clone, PartialEq, Eq)]
pub struct Person {
    /// The login name, which PAM takes.
    pub login: String,
    /// The name shown.
    pub name: String,
    pub initial: String,
}

impl Person {
    pub fn new(login: impl Into<String>, name: impl Into<String>) -> Self {
        let name = name.into();
        Self { initial: nova_auth::users::initial(&name), login: login.into(), name }
    }
}

/// A password handed out for checking: whose, the password, and the
/// attempt it belongs to (an outcome of an older one is dropped).
pub struct Attempt {
    pub user: String,
    pub password: Secret,
    pub id: u64,
}

/// Why Enter sends nothing.
#[derive(Debug, PartialEq, Eq)]
pub enum Hold {
    /// Nothing typed.
    Empty,
    /// A check is under way.
    Checking,
    /// Too many wrong passwords; the line under the field says until when.
    LockedOut,
}

#[derive(Default)]
pub struct Entry {
    people: Vec<Person>,
    selected: usize,
    typed: String,
    /// The attempt being checked.
    checking: Option<u64>,
    /// An attempt Esc gave up on while its check still runs: its answer
    /// opens nothing, but a wrong password still counts as one.
    given_up: Option<u64>,
    attempts: u64,
    message: Option<String>,
    /// Wrong passwords in a row, for the hint after a few.
    fails: u32,
    policy: Option<Policy>,
    tally: Tally,
}

impl Entry {
    /// The screen of `people` (the session's user alone, or the login
    /// screen's), wrong passwords counted by `policy`.
    pub fn new(people: Vec<Person>, policy: Policy) -> Self {
        Self { people, policy: Some(policy), ..Self::default() }
    }

    /// What was read off the main thread: the names and the policy. The
    /// field and the pick stay.
    pub fn set_up(&mut self, people: Vec<Person>, policy: Policy) {
        if !people.is_empty() {
            self.selected = self.selected.min(people.len() - 1);
            self.people = people;
        }
        self.policy = Some(policy);
    }

    /// Set up for this lock (people asked for, policy known or pending).
    pub fn prepared(&self) -> bool {
        self.policy.is_some()
    }

    pub fn people(&self) -> &[Person] {
        &self.people
    }

    pub fn selected(&self) -> usize {
        self.selected
    }

    pub fn typed(&self) -> usize {
        self.typed.chars().count()
    }

    pub fn checking(&self) -> bool {
        self.checking.is_some()
    }

    pub fn message(&self) -> Option<&str> {
        self.message.as_deref()
    }

    fn policy(&self) -> Policy {
        self.policy.unwrap_or(Policy::NONE)
    }

    /// Another user types now; what was typed is not theirs.
    pub fn pick(&mut self, i: usize) {
        if i < self.people.len() && i != self.selected && self.checking.is_none() {
            self.selected = i;
            self.clear();
            self.message = None;
        }
    }

    /// ← and → on the login screen.
    pub fn step(&mut self, forward: bool) {
        let n = self.people.len();
        if n > 1 {
            self.pick(if forward { (self.selected + 1) % n } else { (self.selected + n - 1) % n });
        }
    }

    pub fn type_char(&mut self, c: char) {
        if self.checking.is_none() && !c.is_control() && self.typed.chars().count() < MAX_LEN {
            // Room for the longest password at once: a growing String leaves
            // copies of what was typed in the memory it gave up.
            if self.typed.capacity() == 0 {
                self.typed.reserve(MAX_LEN * 4);
            }
            self.typed.push(c);
        }
    }

    pub fn erase(&mut self) {
        if self.checking.is_none() {
            self.typed.pop();
        }
    }

    /// Esc: the field empties, and a check under way opens nothing any
    /// more. It is still a try: Enter then Esc must not be a way to guess
    /// passwords past the count of wrong ones, nor to line up one check
    /// after another, each holding a password.
    pub fn cancel(&mut self) {
        if let Some(id) = self.checking.take() {
            self.given_up = Some(id);
        }
        self.clear();
    }

    fn clear(&mut self) {
        // Over-written, not just dropped: a String's bytes stay in freed memory.
        let mut bytes = std::mem::take(&mut self.typed).into_bytes();
        nova_auth::wipe(&mut bytes);
    }

    /// Enter: the password goes to be checked, or why it does not.
    pub fn submit(&mut self, now: Instant) -> Result<Attempt, Hold> {
        if self.checking.is_some() || self.given_up.is_some() {
            return Err(Hold::Checking);
        }
        if let Some(until) = self.tally.locked(&self.policy(), now) {
            self.message = Some(locked_out(until, now));
            self.clear();
            return Err(Hold::LockedOut);
        }
        if self.typed.is_empty() {
            return Err(Hold::Empty);
        }
        let Some(person) = self.people.get(self.selected) else { return Err(Hold::Empty) };
        self.attempts += 1;
        self.checking = Some(self.attempts);
        self.message = None;
        let password = Secret::from(std::mem::take(&mut self.typed));
        Ok(Attempt { user: person.login.clone(), password, id: self.attempts })
    }

    /// The outcome of attempt `id`: its verdict if it still counts (Esc
    /// and a newer attempt make it not).
    pub fn outcome(&mut self, id: u64, out: Outcome, now: Instant) -> Option<Verdict> {
        if self.given_up == Some(id) {
            self.given_up = None;
            if out.verdict == Verdict::Denied {
                self.fails += 1;
                let policy = self.policy();
                self.tally.fail(&policy, now);
                if let Some(until) = self.tally.locked(&policy, now) {
                    self.message = Some(locked_out(until, now));
                }
            }
            return None;
        }
        if self.checking != Some(id) {
            return None;
        }
        self.checking = None;
        let said = out.said.join(" ");
        let said = (!said.trim().is_empty()).then_some(said);
        match &out.verdict {
            Verdict::Ok => {
                self.fails = 0;
                self.tally.reset();
                self.message = None;
            }
            Verdict::Denied => {
                self.fails += 1;
                let policy = self.policy();
                self.tally.fail(&policy, now);
                self.message = Some(match self.tally.locked(&policy, now) {
                    Some(until) => locked_out(until, now),
                    None => said.unwrap_or_else(|| WRONG.into()),
                });
            }
            Verdict::Locked => self.message = Some(said.unwrap_or_else(|| "Вход сейчас запрещён для этой учётной записи".into())),
            Verdict::Error(why) => self.message = Some(format!("Не удалось проверить пароль: {why}")),
        }
        Some(out.verdict)
    }

    /// Wrong passwords in a row.
    pub fn fails(&self) -> u32 {
        self.fails
    }

    /// A line for the screen from elsewhere (a power action refused).
    pub fn say(&mut self, text: impl Into<String>) {
        self.message = Some(text.into());
    }
}

/// The line of a lockout: until when, by the wall clock.
fn locked_out(until: Option<Instant>, now: Instant) -> String {
    match until {
        None => "Слишком много неверных паролей: вход закрыт до сброса (faillock --reset)".into(),
        Some(until) => {
            let secs = until.saturating_duration_since(now).as_secs();
            let mins = secs.div_ceil(60).max(1);
            format!("Слишком много неверных паролей. Попробуйте через {}", nova_words::count(mins as usize, ["минуту", "минуты", "минут"]))
        }
    }
}

#[cfg(test)]
mod tests {
    use super::*;
    use std::time::Duration;

    fn entry(policy: Policy) -> Entry {
        Entry::new(vec![Person::new("demo", "demo"), Person::new("guest", "Гость")], policy)
    }

    fn typed(e: &mut Entry, s: &str) {
        s.chars().for_each(|c| e.type_char(c));
    }

    #[test]
    fn enter_sends_what_was_typed_once() {
        let mut e = entry(Policy::NONE);
        let now = Instant::now();
        assert_eq!(e.submit(now).err(), Some(Hold::Empty));
        typed(&mut e, "hunter22");
        e.erase();
        let a = e.submit(now).ok().unwrap();
        assert_eq!((a.user.as_str(), a.password.expose()), ("demo", &b"hunter2"[..]));
        assert_eq!(e.typed(), 0, "the field empties as it goes");
        typed(&mut e, "more");
        assert_eq!(e.typed(), 0, "nothing is typed while checking");
        assert_eq!(e.submit(now).err(), Some(Hold::Checking));
        assert_eq!(e.outcome(a.id, Outcome::of(Verdict::Ok), now), Some(Verdict::Ok));
        assert!(!e.checking());
    }

    #[test]
    fn a_wrong_password_says_so_and_esc_drops_an_old_answer() {
        let mut e = entry(Policy::NONE);
        let now = Instant::now();
        typed(&mut e, "nope");
        let a = e.submit(now).ok().unwrap();
        assert_eq!(e.outcome(a.id, Outcome::of(Verdict::Denied), now), Some(Verdict::Denied));
        assert_eq!(e.message(), Some("Неверный пароль"));
        typed(&mut e, "again");
        let b = e.submit(now).ok().unwrap();
        e.cancel();
        assert_eq!(e.outcome(b.id, Outcome::of(Verdict::Ok), now), None, "Esc came first: the answer does not open the screen");
        let said = Outcome { verdict: Verdict::Locked, said: vec!["The account is locked due to 3 failed logins.".into()] };
        typed(&mut e, "x");
        let c = e.submit(now).ok().unwrap();
        e.outcome(c.id, said, now);
        assert_eq!(e.message(), Some("The account is locked due to 3 failed logins."), "PAM's own words win");
    }

    #[test]
    fn the_systems_policy_locks_after_deny_wrong_passwords() {
        let p = Policy { deny: 2, fail_interval: Duration::from_secs(900), unlock_time: Some(Duration::from_secs(120)) };
        let mut e = entry(p);
        let t0 = Instant::now();
        for i in 0..2 {
            typed(&mut e, "nope");
            let a = e.submit(t0 + Duration::from_secs(i)).ok().unwrap();
            e.outcome(a.id, Outcome::of(Verdict::Denied), t0 + Duration::from_secs(i));
        }
        assert_eq!(e.message(), Some("Слишком много неверных паролей. Попробуйте через 2 минуты"));
        typed(&mut e, "right");
        assert_eq!(e.submit(t0 + Duration::from_secs(10)).err(), Some(Hold::LockedOut));
        assert_eq!(e.typed(), 0);
        typed(&mut e, "right");
        assert!(e.submit(t0 + Duration::from_secs(122)).is_ok(), "open again after unlock_time");
    }

    #[test]
    fn a_try_given_up_with_esc_is_still_a_try() {
        // #942: Esc dropped the answer of the check under way, so Enter
        // then Esc guessed passwords past the count, each one leaving a
        // thread with a password waiting its turn.
        let p = Policy { deny: 2, fail_interval: Duration::from_secs(900), unlock_time: Some(Duration::from_secs(120)) };
        let mut e = entry(p);
        let t0 = Instant::now();
        for _ in 0..2 {
            typed(&mut e, "guess");
            let a = e.submit(t0).ok().unwrap();
            e.cancel();
            typed(&mut e, "next");
            assert_eq!(e.submit(t0).err(), Some(Hold::Checking), "one check at a time, given up or not");
            assert_eq!(e.outcome(a.id, Outcome::of(Verdict::Denied), t0), None, "nothing is shown of it");
            e.cancel();
        }
        assert_eq!(e.fails(), 2);
        typed(&mut e, "right");
        assert_eq!(e.submit(t0 + Duration::from_secs(1)).err(), Some(Hold::LockedOut), "the wrong ones counted");
        // A right password given up on opens nothing.
        let mut e = entry(Policy::NONE);
        typed(&mut e, "right");
        let a = e.submit(t0).ok().unwrap();
        e.cancel();
        assert_eq!(e.outcome(a.id, Outcome::of(Verdict::Ok), t0), None);
        typed(&mut e, "right");
        assert!(e.submit(t0).is_ok(), "and the next try goes");
    }

    #[test]
    fn picking_another_user_clears_the_field() {
        let mut e = entry(Policy::NONE);
        typed(&mut e, "abc");
        e.step(true);
        assert_eq!((e.selected(), e.typed()), (1, 0));
        e.step(true);
        assert_eq!(e.selected(), 0, "round the row");
        e.step(false);
        assert_eq!(e.selected(), 1);
        e.pick(7);
        assert_eq!(e.selected(), 1, "no such user");
    }
}
