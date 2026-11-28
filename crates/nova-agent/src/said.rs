// SPDX-License-Identifier: FSL-1.1-ALv2
// Copyright (c) 2026 Sergey Nemesh <snemesh@gmail.com>
//! The user's own words in a message the agent got: a tool that sends a
//! request together with what it knows (the terminal: its folder, screen
//! and rules) writes the words first and its part after a mark, so a
//! window shows the words alone (#726: a chat from the terminal showed the
//! whole screen and the agent's instructions in the user's bubble).

/// Where a request from the terminal (`nova-ctl term`) ends and what the
/// terminal adds begins: a line of its own after a blank one.
pub const TERMINAL: &str = "[Терминал NovaOS]";

/// Where what the user mentioned with `@` in Помощник (another chat, a
/// project) is told to the agent: a line of its own after a blank one.
pub const MENTIONED: &str = "[Упомянуто в NovaOS]";

/// What the user said in `text`: everything before the terminal's part or
/// the mentions' (whichever comes first), or the whole of it when it has none.
pub fn words(text: &str) -> &str {
    let mut words = text;
    for part in [TERMINAL, MENTIONED] {
        let mark = format!("\n\n{part}\n");
        words = match words.find(&mark) {
            Some(at) => words[..at].trim_end(),
            None if words.starts_with(&mark[2..]) => "",
            None => words,
        };
    }
    words
}

#[cfg(test)]
mod tests {
    use super::*;

    #[test]
    fn the_terminal_part_is_cut_off() {
        let sent = "сделай каталог dev\nи зайди в него\n\n[Терминал NovaOS]\nПапка: /home/u\nЭкран терминала (последние строки):\n```\n$ ls\n```\n\nТы — агент NovaOS…";
        assert_eq!(words(sent), "сделай каталог dev\nи зайди в него");
    }

    #[test]
    fn other_messages_stay_whole() {
        assert_eq!(words("почини [Терминал NovaOS] в тексте"), "почини [Терминал NovaOS] в тексте");
        assert_eq!(words("строка\n\n[Терминал NovaOS] — что это?"), "строка\n\n[Терминал NovaOS] — что это?", "the mark is a line of its own");
        assert_eq!(words(""), "");
        assert_eq!(words("[Терминал NovaOS]\nПапка: /"), "", "a request of no words");
    }

    #[test]
    fn the_mentions_part_is_cut_off() {
        assert_eq!(words("глянь @чат «Сборка»\n\n[Упомянуто в NovaOS]\n- Chat «Сборка»: …"), "глянь @чат «Сборка»");
        assert_eq!(words("[Упомянуто в NovaOS]\n- Project «NovaOS»"), "", "a mention alone");
        assert_eq!(words("а\n\n[Терминал NovaOS]\nэкран\n\n[Упомянуто в NovaOS]\nx"), "а");
    }
}
