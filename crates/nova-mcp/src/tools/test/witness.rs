// SPDX-License-Identifier: FSL-1.1-ALv2
// Copyright (c) 2026 Sergey Nemesh <snemesh@gmail.com>
//! Others who saw the session: a [`Witness`] adds its own section to the
//! report (the web eyes add the browser's console and network errors).
//! The recorder knows only this trait, not who the witnesses are.

/// The session as a witness needs it to place what it saw.
#[derive(Debug, Clone, PartialEq)]
pub struct Span {
    /// The start, ms since the Unix epoch.
    pub begun_ms: u64,
    /// How long it lasted, ms.
    pub end_ms: u64,
    /// Each step's start (ms from the start) and name; the first is the
    /// opening step, named "".
    pub steps: Vec<(u64, String)>,
}

impl Span {
    /// Ms from the start of `at_ms` (since the epoch).
    pub fn offset(&self, at_ms: u64) -> u64 {
        at_ms.saturating_sub(self.begun_ms)
    }

    /// Number and name of the step under way at `offset` ms from the start.
    pub fn step_at(&self, offset: u64) -> (usize, &str) {
        let i = self.steps.iter().rposition(|(at, _)| *at <= offset).unwrap_or(0);
        (i, self.steps.get(i).map_or("", |(_, name)| name.as_str()))
    }
}

/// A section for `report.md` and a few words for the agent's answer.
#[derive(Debug, Clone, PartialEq)]
pub struct Section {
    /// Markdown from its own `## ` heading.
    pub markdown: String,
    pub brief: String,
}

/// Sees something during test sessions and reports it at the end.
pub trait Witness: Send + Sync {
    /// What it saw during `span`; `None`: it took no part.
    fn section(&self, span: &Span) -> Option<Section>;
}

#[cfg(test)]
mod tests {
    use super::*;

    #[test]
    fn moments_are_placed_in_steps() {
        let span = Span { begun_ms: 1_000_000, end_ms: 60_000, steps: vec![(0, String::new()), (5_000, "Войти".into()), (20_000, "Оплатить".into())] };
        assert_eq!(span.offset(1_021_000), 21_000);
        assert_eq!(span.step_at(1_000), (0, ""));
        assert_eq!(span.step_at(5_000), (1, "Войти"));
        assert_eq!(span.step_at(59_000), (2, "Оплатить"));
    }
}
