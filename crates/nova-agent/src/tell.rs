// SPDX-License-Identifier: FSL-1.1-ALv2
// Copyright (c) 2026 Sergey Nemesh <snemesh@gmail.com>
//! What a dispatcher tells the person from its own work (`dispatch · tell_user`,
//! `docs/system-brain/secretary.md`). The person talks by voice with the dispatcher's secretary, never with the
//! dispatcher itself: what the dispatcher finds the person must hear goes to the secretary as a line of its news, and
//! the secretary says it in its own words when it fits the talk.

use serde::{Deserialize, Serialize};

/// The dispatcher's tool (`dispatch · tell_user`).
pub const TOOL: &str = "tell_user";

/// Letters of what is told at most: a sentence or two for the secretary to say, not a report.
pub const CHARS: usize = 400;

/// What a tell is, for the secretary to know how soon and how to say it.
// serde: closed — a request's own field: a kind an older service does not know refuses that one call, which the
// dispatcher sees in its tool's answer.
#[derive(Debug, Clone, Copy, Default, PartialEq, Eq, Serialize, Deserialize)]
#[serde(rename_all = "snake_case")]
pub enum Kind {
    /// Something the person waits for is done, or plainly failed.
    #[default]
    Result,
    /// The person's decision is needed.
    Question,
    /// Broken for them now.
    Urgent,
}

impl Kind {
    /// By the tool's word; `None` for another.
    pub fn parse(word: &str) -> Option<Kind> {
        match word.trim() {
            "result" => Some(Kind::Result),
            "question" => Some(Kind::Question),
            "urgent" => Some(Kind::Urgent),
            _ => None,
        }
    }
}

#[cfg(test)]
mod tests {
    use super::*;

    #[test]
    fn kinds_are_read_by_the_tools_word() {
        assert_eq!(Kind::parse(" question "), Some(Kind::Question));
        assert_eq!(Kind::parse("result"), Some(Kind::Result));
        assert_eq!(Kind::parse("urgent"), Some(Kind::Urgent));
        assert_eq!(Kind::parse("news"), None);
    }
}
