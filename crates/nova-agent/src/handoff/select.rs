// SPDX-License-Identifier: FSL-1.1-ALv2
// Copyright (c) 2026 Sergey Nemesh <snemesh@gmail.com>
//! What of the conversation goes to the new agent within a budget of
//! bytes, the same every time for the same conversation (T3 Code's
//! «budgeted selection, not an agent-written summary»).
//!
//! All of it when it fits. Else the user's words first, since they hold
//! what was asked and what not to do: the first and the last message, and
//! the other short ones; then the agent's last answer and its last failed
//! command; then the rest from the newest back. A part goes whole or not
//! at all; only a pinned part too long for the budget is cut to its start.

use super::parts::Part;

/// What [`select`] spends at most on the user's words other than the
/// first and the last message: half the budget.
const USERS_SHARE: usize = 2;
/// A user's message up to this long goes whole among the others; a longer
/// one goes as its start ([`USER_START`]).
const SHORT_USER: usize = 1_000;
const USER_START: usize = 300;

/// A part as it goes: whole, or its start only.
#[derive(Debug, Clone, PartialEq)]
pub struct Shown {
    /// Its place among the parts.
    pub index: usize,
    pub text: String,
    pub whole: bool,
}

/// The parts that go, in the chat's order.
#[derive(Debug, Clone, PartialEq)]
pub struct Selection {
    pub shown: Vec<Shown>,
    /// All the parts there were.
    pub total: usize,
}

impl Selection {
    /// How many parts go whole.
    pub fn kept(&self) -> usize {
        self.shown.iter().filter(|s| s.whole).count()
    }

    /// Every part goes whole.
    pub fn is_all(&self) -> bool {
        self.kept() == self.total
    }
}

/// The parts of `parts` that go within `budget` bytes.
pub fn select(parts: &[Part], budget: usize) -> Selection {
    let texts: Vec<String> = parts.iter().map(|p| p.render(false)).collect();
    let total = parts.len();
    if texts.iter().map(String::len).sum::<usize>() <= budget {
        let shown = texts.into_iter().enumerate().map(|(index, text)| Shown { index, text, whole: true }).collect();
        return Selection { shown, total };
    }
    let mut picked = Picked { shown: Vec::new(), spent: 0, budget };
    // Pinned: the first and the last of the user's words, the last answer,
    // the last command that failed.
    let first_user = parts.iter().position(Part::is_user);
    let last_user = parts.iter().rposition(Part::is_user);
    let last_answer = parts.iter().rposition(Part::is_answer);
    let last_failed = parts.iter().rposition(Part::is_failed_command);
    for at in [last_user, first_user, last_answer, last_failed].into_iter().flatten() {
        picked.pin(at, &texts[at]);
    }
    // The user's other messages, newest first, up to their share.
    let users_budget = picked.spent + budget / USERS_SHARE;
    for at in (0..total).rev().filter(|&i| parts[i].is_user()) {
        if picked.has(at) {
            continue;
        }
        let text = &texts[at];
        let (text, whole) = if text.len() <= SHORT_USER { (text.clone(), true) } else { (start(text, USER_START), false) };
        if picked.spent + text.len() <= users_budget.min(budget) {
            picked.take(at, text, whole);
        }
    }
    // The user's words given as their start go whole where the budget has
    // room, newest first: what they asked comes before the rest.
    picked.widen(&texts);
    // The rest, newest first, whole or not at all.
    for at in (0..total).rev() {
        if !picked.has(at) && picked.spent + texts[at].len() <= budget {
            picked.take(at, texts[at].clone(), true);
        }
    }
    let mut shown = picked.shown;
    shown.sort_by_key(|s| s.index);
    Selection { shown, total }
}

struct Picked {
    shown: Vec<Shown>,
    spent: usize,
    budget: usize,
}

impl Picked {
    fn has(&self, index: usize) -> bool {
        self.shown.iter().any(|s| s.index == index)
    }

    fn take(&mut self, index: usize, text: String, whole: bool) {
        self.spent += text.len();
        self.shown.push(Shown { index, text, whole });
    }

    /// Parts given as their start go whole, newest first, while the budget
    /// has room for them.
    fn widen(&mut self, texts: &[String]) {
        let mut cut: Vec<usize> = self.shown.iter().filter(|s| !s.whole).map(|s| s.index).collect();
        cut.sort_unstable_by(|a, b| b.cmp(a));
        for index in cut {
            let Some(at) = self.shown.iter().position(|s| s.index == index) else { continue };
            let whole = &texts[index];
            let spent = self.spent - self.shown[at].text.len() + whole.len();
            if spent <= self.budget {
                self.spent = spent;
                self.shown[at] = Shown { index, text: whole.clone(), whole: true };
            }
        }
    }

    /// A pinned part: whole if it takes up to half the budget, else its
    /// start, a quarter of it.
    fn pin(&mut self, index: usize, text: &str) {
        if self.has(index) {
            return;
        }
        let (text, whole) = if text.len() <= self.budget / 2 { (text.to_string(), true) } else { (start(text, self.budget / 4), false) };
        if self.spent + text.len() <= self.budget {
            self.take(index, text, whole);
        }
    }
}

/// The first `max` bytes of `text` (to a char's end), marked as cut.
fn start(text: &str, max: usize) -> String {
    let mut end = max.min(text.len());
    while !text.is_char_boundary(end) {
        end -= 1;
    }
    format!("{}\n[… cut here; the whole of it is in the file]", &text[..end])
}

#[cfg(test)]
mod tests {
    use super::*;

    fn user(t: &str) -> Part {
        Part::User { text: t.into(), attachments: vec![], aloud: false }
    }

    fn answer(t: &str) -> Part {
        Part::Answer { text: t.into() }
    }

    #[test]
    fn a_chat_that_fits_goes_whole() {
        let parts = [user("a"), answer("b"), user("c")];
        let s = select(&parts, 16_000);
        assert!(s.is_all());
        assert_eq!((s.kept(), s.total), (3, 3));
    }

    #[test]
    fn past_the_budget_the_users_words_the_last_answer_and_the_failed_command_stay() {
        let long = "x".repeat(3_000);
        let mut parts = vec![user("не трогай nova-comp")];
        for i in 0..20 {
            parts.push(answer(&format!("{i}: {long}")));
            parts.push(user(&format!("дальше {i}")));
        }
        parts.push(Part::Command { line: "cargo test".into(), ok: Some(false), output: "FAILED".into() });
        parts.push(answer("последний ответ"));
        let s = select(&parts, 16_000);
        let texts: Vec<&str> = s.shown.iter().map(|x| x.text.as_str()).collect();
        let all = texts.join("\n");
        assert!(all.contains("не трогай nova-comp"), "the first message");
        assert!((0..20).all(|i| all.contains(&format!("дальше {i}"))), "every short message of the user's");
        assert!(all.contains("последний ответ") && all.contains("FAILED"));
        assert!(s.shown.iter().map(|x| x.text.len()).sum::<usize>() <= 16_000);
        assert!(s.kept() < s.total);
        assert!(s.shown.windows(2).all(|w| w[0].index < w[1].index), "in the chat's order");
        assert_eq!(select(&parts, 16_000), s, "the same every time");
    }

    #[test]
    fn long_messages_of_the_users_go_whole_when_the_budget_has_room() {
        // As QA saw it: a chat of 111 KB went as 5.9 KB of a 50 KB budget,
        // eleven long messages of the user's by their first 300 bytes.
        let mut parts = Vec::new();
        for i in 0..11 {
            parts.push(user(&format!("{i}: {}", "з".repeat(1_500))));
            parts.push(answer(&"x".repeat(8_000)));
        }
        let s = select(&parts, 50_000);
        let users: Vec<&Shown> = s.shown.iter().filter(|x| x.index % 2 == 0).collect();
        assert_eq!(users.len(), 11);
        assert!(users.iter().all(|u| u.whole), "every message of the user's whole: {:?}", users.iter().map(|u| u.text.len()).collect::<Vec<_>>());
        let spent: usize = s.shown.iter().map(|x| x.text.len()).sum();
        assert!(spent > 40_000 && spent <= 50_000, "the budget is used: {spent}");
    }

    #[test]
    fn a_pinned_message_too_long_for_the_budget_goes_as_its_start() {
        let parts = [user(&"ж".repeat(20_000)), answer("ok")];
        let s = select(&parts, 16_000);
        assert!(!s.shown[0].whole && s.shown[0].text.ends_with("the whole of it is in the file]"));
        assert!(s.shown[0].text.len() < 4_100);
        assert!(s.shown[1].whole);
    }
}
