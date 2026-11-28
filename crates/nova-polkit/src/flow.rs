// SPDX-License-Identifier: FSL-1.1-ALv2
// Copyright (c) 2026 Sergey Nemesh <snemesh@gmail.com>
//! One request from first prompt to last word, as a pure state machine:
//! the helper's lines and the user's answers go in, and what to do comes
//! out (start a helper, hand it the password, ask again, finish). A wrong
//! password starts a new helper with the same cookie, as polkit-gnome
//! does, a few times; the user may type before PAM asks, and the password
//! then waits for the question.

use crate::{helper::Line, Secret};

/// Tries before the agent gives up and polkit refuses.
pub(crate) const ATTEMPTS: u32 = 5;

/// How a request ended.
#[derive(Debug, Clone, PartialEq, Eq)]
pub enum Outcome {
    /// The helper proved the password and told polkitd.
    Allowed,
    /// The user, or polkit, cancelled.
    Cancelled,
    /// Wrong password too often, or the helper could not do its work.
    Failed(String),
}

/// What the flow wants done.
#[derive(Debug, PartialEq, Eq)]
pub enum Step {
    /// Start helper run number `run` (its events carry the number).
    Start(u64),
    /// Hand the password to the running helper.
    Send(Secret),
    /// The dialog says `message` and takes another answer: the password was
    /// wrong, or PAM asks one more thing after it (a one-time code).
    Retry(String),
    /// PAM said something the user should read.
    Say(String),
    /// Over: stop the helper, close the dialog, answer polkit.
    Finish(Outcome),
}

#[derive(Debug, Clone, Copy, PartialEq, Eq)]
enum Phase {
    /// The helper runs; PAM has not asked yet.
    Starting,
    /// PAM asked; no answer yet.
    Asking,
    /// The answer went to the helper; its verdict is awaited.
    Checking,
    Done,
}

/// One request's state.
#[derive(Debug)]
pub struct Flow {
    run: u64,
    phase: Phase,
    attempts: u32,
    /// Typed before PAM asked.
    early: Option<Secret>,
}

impl Flow {
    /// A new request: start the first helper.
    pub fn begin() -> (Self, Step) {
        (Self { run: 1, phase: Phase::Starting, attempts: 0, early: None }, Step::Start(1))
    }

    /// The helper run whose events count; older ones are ignored.
    pub fn run(&self) -> u64 {
        self.run
    }

    pub fn done(&self) -> bool {
        self.phase == Phase::Done
    }

    /// The password went to the helper and its verdict is awaited.
    pub fn checking(&self) -> bool {
        self.phase == Phase::Checking
    }

    /// A line from helper run `run`.
    pub fn line(&mut self, run: u64, line: Line) -> Vec<Step> {
        if run != self.run || self.done() {
            return Vec::new();
        }
        match line {
            // One more question after an answer (a one-time code after the
            // password): the dialog, locked while it checks, is told the
            // question and takes the next answer.
            Line::Secret(m) | Line::Visible(m) if self.phase == Phase::Checking => {
                self.phase = Phase::Asking;
                let asked = m.trim().trim_end_matches(':').trim_end();
                vec![Step::Retry(if asked.is_empty() { "Нужен ещё один ответ".into() } else { asked.to_owned() })]
            }
            Line::Secret(_) | Line::Visible(_) => match self.early.take() {
                Some(secret) => {
                    self.phase = Phase::Checking;
                    vec![Step::Send(secret)]
                }
                None => {
                    self.phase = Phase::Asking;
                    Vec::new()
                }
            },
            Line::Error(m) | Line::Info(m) if !m.trim().is_empty() => vec![Step::Say(m.trim().to_owned())],
            Line::Error(_) | Line::Info(_) | Line::Unknown(_) => Vec::new(),
            Line::Success => self.finish(Outcome::Allowed),
            Line::Failure => self.failed(),
        }
    }

    /// Helper run `run` went away without a word.
    pub fn gone(&mut self, run: u64) -> Vec<Step> {
        if run != self.run || self.done() {
            return Vec::new();
        }
        self.failed()
    }

    /// The helper could not be started.
    pub fn start_failed(&mut self, err: &str) -> Vec<Step> {
        self.finish(Outcome::Failed(format!("polkit-agent-helper-1: {err}")))
    }

    /// The user answered.
    pub fn answer(&mut self, secret: Secret) -> Vec<Step> {
        match self.phase {
            Phase::Asking => {
                self.phase = Phase::Checking;
                vec![Step::Send(secret)]
            }
            // Kept for PAM's question; a second Enter replaces it.
            Phase::Starting => {
                self.early = Some(secret);
                Vec::new()
            }
            Phase::Checking | Phase::Done => Vec::new(),
        }
    }

    /// The user or polkit cancelled.
    pub fn cancel(&mut self) -> Vec<Step> {
        if self.done() {
            return Vec::new();
        }
        self.finish(Outcome::Cancelled)
    }

    fn failed(&mut self) -> Vec<Step> {
        if self.phase != Phase::Checking {
            // No password was tried: the helper itself failed (PAM broken,
            // polkitd refused the cookie).
            return self.finish(Outcome::Failed("polkit-agent-helper-1 failed before asking for the password".into()));
        }
        self.attempts += 1;
        if self.attempts >= ATTEMPTS {
            return self.finish(Outcome::Failed(format!("wrong password {ATTEMPTS} times")));
        }
        self.run += 1;
        self.phase = Phase::Starting;
        vec![Step::Retry("Неверный пароль".into()), Step::Start(self.run)]
    }

    fn finish(&mut self, outcome: Outcome) -> Vec<Step> {
        self.phase = Phase::Done;
        self.early = None;
        vec![Step::Finish(outcome)]
    }
}

#[cfg(test)]
mod tests {
    use super::*;

    fn pw(s: &str) -> Secret {
        let mut p = Secret::new();
        for c in s.chars() {
            p.insert(p.len(), c);
        }
        p
    }

    fn prompt() -> Line {
        Line::Secret("Password: ".into())
    }

    #[test]
    fn a_right_password_allows() {
        let (mut f, first) = Flow::begin();
        assert_eq!(first, Step::Start(1));
        assert!(f.line(1, prompt()).is_empty(), "PAM asks; the dialog waits for the user");
        assert_eq!(f.answer(pw("right")), [Step::Send(pw("right"))]);
        assert!(f.checking());
        assert_eq!(f.line(1, Line::Success), [Step::Finish(Outcome::Allowed)]);
        assert!(f.done());
    }

    #[test]
    fn a_wrong_password_asks_again_with_a_new_helper() {
        let (mut f, _) = Flow::begin();
        f.line(1, prompt());
        f.answer(pw("wrong"));
        assert_eq!(f.line(1, Line::Failure), [Step::Retry("Неверный пароль".into()), Step::Start(2)]);
        assert!(f.line(1, Line::Success).is_empty(), "the old helper no longer counts");
        f.line(2, prompt());
        assert_eq!(f.answer(pw("right")), [Step::Send(pw("right"))]);
        assert_eq!(f.line(2, Line::Success), [Step::Finish(Outcome::Allowed)]);
    }

    #[test]
    fn too_many_wrong_passwords_fail() {
        let (mut f, _) = Flow::begin();
        for run in 1..ATTEMPTS as u64 {
            f.line(run, prompt());
            f.answer(pw("wrong"));
            assert_eq!(f.line(run, Line::Failure)[1], Step::Start(run + 1));
        }
        let last = ATTEMPTS as u64;
        f.line(last, prompt());
        f.answer(pw("wrong"));
        assert!(matches!(&f.line(last, Line::Failure)[..], [Step::Finish(Outcome::Failed(_))]));
    }

    #[test]
    fn typed_before_pam_asks_the_password_waits() {
        let (mut f, _) = Flow::begin();
        assert!(f.answer(pw("early")).is_empty());
        assert_eq!(f.line(1, prompt()), [Step::Send(pw("early"))]);
    }

    #[test]
    fn a_helper_failing_before_any_password_is_a_failure_not_a_retry() {
        let (mut f, _) = Flow::begin();
        assert!(matches!(&f.line(1, Line::Failure)[..], [Step::Finish(Outcome::Failed(_))]));
        let (mut f, _) = Flow::begin();
        assert!(matches!(&f.gone(1)[..], [Step::Finish(Outcome::Failed(_))]));
    }

    #[test]
    fn a_helper_dying_while_checking_counts_as_a_wrong_try() {
        let (mut f, _) = Flow::begin();
        f.line(1, prompt());
        f.answer(pw("x"));
        assert_eq!(f.gone(1)[1], Step::Start(2));
    }

    /// #2542: PAM's second question (a one-time code) left the dialog on
    /// «Проверяю…» with the field locked, for ever.
    #[test]
    fn a_second_question_after_the_password_reaches_the_dialog() {
        let (mut f, _) = Flow::begin();
        f.line(1, prompt());
        assert_eq!(f.answer(pw("right")), [Step::Send(pw("right"))]);
        assert_eq!(f.line(1, Line::Secret("Verification code: ".into())), [Step::Retry("Verification code".into())]);
        assert!(!f.checking(), "the dialog takes an answer again");
        assert_eq!(f.answer(pw("123456")), [Step::Send(pw("123456"))]);
        assert_eq!(f.line(1, Line::Success), [Step::Finish(Outcome::Allowed)]);
        // A wrong code is a wrong try, as a wrong password is.
        let (mut f, _) = Flow::begin();
        f.line(1, prompt());
        f.answer(pw("right"));
        f.line(1, Line::Visible(" ".into()));
        f.answer(pw("000000"));
        assert_eq!(f.line(1, Line::Failure), [Step::Retry("Неверный пароль".into()), Step::Start(2)]);
    }

    #[test]
    fn cancel_ends_it_once() {
        let (mut f, _) = Flow::begin();
        assert_eq!(f.cancel(), [Step::Finish(Outcome::Cancelled)]);
        assert!(f.cancel().is_empty());
        assert!(f.line(1, Line::Success).is_empty(), "nothing after the end");
        assert!(f.answer(pw("late")).is_empty());
    }

    #[test]
    fn pam_messages_are_shown_and_blank_ones_dropped() {
        let (mut f, _) = Flow::begin();
        assert_eq!(f.line(1, Line::Info(" Place your finger ".into())), [Step::Say("Place your finger".into())]);
        assert!(f.line(1, Line::Error("  ".into())).is_empty());
        assert!(f.line(1, Line::Unknown("?".into())).is_empty());
    }
}
