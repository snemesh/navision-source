// SPDX-License-Identifier: FSL-1.1-ALv2
// Copyright (c) 2026 Sergey Nemesh <snemesh@gmail.com>
//! What the phone hears when the turn its phrase started stops on a card the person must answer
//! (docs/phone/b2-voice-direct.md, «A card waits»): the Dispatcher stands still until answered, and the person, who talks
//! by voice, may not be looking at any screen. The computer says it, as the window's «Разговор» says «Нужно ваше
//! разрешение» — by the same rule of which cards are announced (`nova_agent::cards`: one line for the cards that come
//! together, none for an ask to archive, which the Dispatcher tells itself) — and names what is asked: a command as
//! typed, a file to change, a server's question. Its secrets are masked as the phone's activity masks them
//! (`phone::serve::redact`), and it is one line within [`LINE_CHARS`]. A question card is said to be a question: its
//! text and options are on the card.
//!
//! The line is a quick piece of the turn's stream (`direct::Direct::waited`): the phone speaks it with the turn's
//! speech key, as it speaks the quick voice's fillers. It is the computer's word, not the agent's: it is not of the
//! reply's text (so never told to the Hub as unheard) and the agent is not told it, as the window's is not.
use crate::phone::serve::redact::hidden;
use nova_agent::{elicit, question, step, words::cards as w, Tool, QUESTION_TOOL};

/// Letters of the line at most: one sentence heard in passing; the card has the whole of what is asked.
pub(crate) const LINE_CHARS: usize = 120;

/// What is said for a card that asks `tool`.
pub(crate) fn line(tool: &Tool) -> String {
    if matches!(tool, Tool::Other { name, .. } if name == QUESTION_TOOL) {
        let many = question::questions(tool).len() > 1;
        return if many { w::waits_questions() } else { w::waits_question() }.to_string();
    }
    let what = elicit::read(tool).map_or_else(|| step::label(tool), |asked| asked.message.to_string());
    // Said aloud, a command needs no prompt sign.
    let what = what.strip_prefix("$ ").unwrap_or(&what);
    // Masked whole, before the cut: a secret cut in two would no longer look like one.
    let what = hidden(&what.split_whitespace().collect::<Vec<_>>().join(" "));
    let what = what.trim_end_matches(|c: char| matches!(c, '.' | '?' | '!' | ':' | ';' | ',' | '…') || c.is_whitespace());
    if what.is_empty() {
        return w::waits_card().to_string();
    }
    // `cut` may add «…» past its bound.
    let room = LINE_CHARS.saturating_sub(w::waits("").chars().count() + 1);
    w::waits(&nova_agent::cut(what, room))
}

#[cfg(test)]
mod tests {
    use super::*;
    use nova_words::lang::{with, Lang, ALL};
    use serde_json::json;

    fn command(c: &str) -> Tool { Tool::Command { command: c.into(), cwd: None } }

    #[test]
    fn a_command_is_named_as_typed_and_a_question_as_a_question() {
        with(Lang::Ru, || {
            assert_eq!(line(&command("git push origin HEAD")), "Нужно ваше разрешение: git push origin HEAD. Карточка на экране.");
            assert_eq!(line(&command("cd /x &&\n  make install")), "Нужно ваше разрешение: cd /x &&. Карточка на экране.", "its first line");
            let edit = Tool::Edit { path: "/etc/hosts".into(), diff: None, files: vec![] };
            assert!(line(&edit).starts_with("Нужно ваше разрешение: ") && line(&edit).contains("/etc/hosts"), "{}", line(&edit));
            let one = json!({"questions": [{"question": "Какую ветку?", "options": [{"label": "main"}, {"label": "dev"}]}]});
            assert_eq!(line(&Tool::Other { name: QUESTION_TOOL.into(), input: one }), "У меня вопрос — он на экране.");
            let two = json!({"questions": [{"question": "Ветку?", "options": []}, {"question": "Метку?", "options": []}]});
            assert_eq!(line(&Tool::Other { name: QUESTION_TOOL.into(), input: two }), "У меня вопросы — они на экране.");
            let asked = Tool::Other { name: elicit::TOOL.into(), input: json!({"server": "tg", "message": "Отправить в «Семья» от вашего имени?"}) };
            assert_eq!(line(&asked), "Нужно ваше разрешение: Отправить в «Семья» от вашего имени. Карточка на экране.");
            assert_eq!(line(&command("  ")), "Нужно ваше разрешение: карточка на экране.");
        });
    }

    #[test]
    fn the_line_loses_its_secrets_and_stays_short_in_every_language() {
        let token = &format!("ghp_{}", "0123456789abcdefABCDEF0123456789abcd");
        let secret = with(Lang::Ru, || line(&command(&format!("GH_TOKEN={token} gh pr create --draft"))));
        assert!(!secret.contains(token) && secret.contains("GH_TOKEN=ghp_") && secret.contains("gh pr create"), "{secret}");
        let bearer = with(Lang::Ru, || line(&command(concat!("curl -H \"Authorization: Bearer abcDEF123", "4567890xyz\" https://api.x"))));
        assert!(!bearer.contains("abcDEF1234567890xyz"), "{bearer}");
        let long = command(&format!("git push origin HEAD && gh pr create --title \"{}\" --body x", "очень длинный заголовок ".repeat(10)));
        for l in ALL {
            let said = with(l, || line(&long));
            assert!(said.chars().count() <= LINE_CHARS && said.contains("git push origin HEAD"), "{}: {said}", l.code());
        }
    }
}
