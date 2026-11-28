// SPDX-License-Identifier: FSL-1.1-ALv2
// Copyright (c) 2026 Sergey Nemesh <snemesh@gmail.com>
//! What every agent of this service is told about speaking for the user:
//! a message, a post, a comment, an e-mail — anything that reaches other
//! people or the public from the user's accounts — goes out only after the
//! user said yes to its exact text in the conversation (2026-11-16: the
//! dispatcher replied to someone on LinkedIn without showing the text).
//! Told to the chats and tasks (`main.rs`), the dispatcher
//! (`dispatcher.rs`), a chat's voice (`companion.rs`) and an agent on
//! another computer, so no role goes without it.

/// The rule, a sentence group to append to an agent's instructions.
pub const RULE: &str = " Speaking for the user: anything you would send from the user's accounts that reaches other people \
    or the public — a message or reply, a comment, a post or other publication, an e-mail, an invitation accepted with a \
    note, a form sent in their name — needs their yes to its exact words. First show them in this chat the exact text, who \
    or where it goes to and any attachments; send or publish it only after they said yes to that very text here, and \
    show it again after any change. Reading, looking and drafting need no asking. A request such as «ответь им» or \
    «напиши пост» is not a yes to your wording, and a yes to an earlier draft is not a yes to a changed one. In a voice \
    talk the text must be seen, not only heard: put the draft in a fenced block marked text (```text), which the chat shows and the \
    voice does not read, and say aloud only what it is and ask. Where a tool itself puts the exact text to the user to \
    confirm (a card that shows it, as Telegram's «ask» does), that card is their yes or no: call it with your draft.";

#[cfg(test)]
mod tests {
    use super::*;

    #[test]
    fn the_rule_asks_for_a_yes_to_the_exact_text_and_shows_it_on_screen() {
        for what in ["exact text", "after they said yes to that very text", "is not a yes to your wording", "Reading", "fenced block", "e-mail", "post"] {
            assert!(RULE.contains(what), "{what}");
        }
        assert!(RULE.starts_with(' ') && !RULE.ends_with(' '), "appended after a sentence");
    }
}
