// SPDX-License-Identifier: FSL-1.1-ALv2
// Copyright (c) 2026 Sergey Nemesh <snemesh@gmail.com>
//! The message the terminal's agent receives: the user's words first (the
//! service names the chat after its first line), then what the terminal
//! knows — the folder, how the last command ended, the screen — and, in the
//! first message of a conversation, how to work inside a terminal.

/// How much of the screen goes with a message, at most (its end).
pub const SCREEN_CHARS: usize = 6000;

/// What the shell knows at the moment of the request.
#[derive(Debug, Default, Clone, PartialEq)]
pub struct Context {
    pub cwd: String,
    /// The exit status of the last command.
    pub status: Option<i32>,
    /// The last lines of the terminal, without colours.
    pub screen: String,
    /// The first message of the conversation.
    pub first: bool,
    /// A path written there becomes the shell's folder after the answer
    /// (`session/bashrc`).
    pub cd_file: Option<String>,
}

const RULES: &str = "\
Ты — агент NovaOS (System Brain), встроенный в терминал пользователя. Сюда приходит всё, \
что он набрал и что не оказалось командой: просьба обычными словами на любом языке, ссылка \
с заданием, команда с опечаткой или набранная не в той раскладке («св» — это `cd`). Пойми, \
чего он хочет, и сделай это сам: выбери и выполни нужные команды в папке из контекста, \
посмотри результат и коротко ответь по-русски, что сделано и что получилось. Не объясняй, \
как сделать, — делай; переспрашивай, только если просьба опасна или правда неоднозначна. \
Ответ печатается прямо в терминал: несколько строк простого текста, без таблиц и \
заголовков; команды и пути — в `обратных кавычках`. Команды с правами root запускай через \
обычный `sudo` (NovaOS сам спросит пароль в своём окне и покажет команду; пароль в чате не \
проси). Если sudo отказал, пользователь сказал «нет»: не повторяй.";

/// The message for `request`.
pub fn message(request: &str, ctx: &Context) -> String {
    // The windows show the words before the mark alone (`nova_agent::said`).
    let mut m = format!("{}\n\n{}\nПапка: {}\n", request.trim(), nova_agent::said::TERMINAL, ctx.cwd);
    if let Some(status) = ctx.status.filter(|s| *s != 0) {
        m.push_str(&format!("Последняя команда завершилась с кодом {status}.\n"));
    }
    if let Some(file) = &ctx.cd_file {
        m.push_str(&format!(
            "Чтобы перейти в другую папку в оболочке пользователя (просьба «перейди», «зайди», `cd`, или после клонирования и создания, если он туда собирается), запиши её абсолютный путь одной строкой в файл {file} — оболочка перейдёт туда после твоего ответа.\n"
        ));
    }
    let screen = tail(ctx.screen.trim_end(), SCREEN_CHARS);
    if !screen.is_empty() {
        m.push_str(&format!("Экран терминала (последние строки):\n```\n{screen}\n```\n"));
    }
    if ctx.first {
        m.push('\n');
        m.push_str(RULES);
        m.push('\n');
    }
    m
}

/// The end of `text`: at most `max` bytes, starting on a line.
fn tail(text: &str, max: usize) -> &str {
    if text.len() <= max {
        return text;
    }
    let mut start = text.len() - max;
    while !text.is_char_boundary(start) {
        start += 1;
    }
    match text[start..].find('\n') {
        Some(nl) => &text[start + nl + 1..],
        None => &text[start..],
    }
}

#[cfg(test)]
mod tests {
    use super::*;

    #[test]
    fn the_request_comes_first_for_the_chat_title() {
        let ctx = Context { cwd: "/home/u".into(), status: Some(0), screen: "$ ls\nnotes.txt\n\n\n".into(), first: true, cd_file: Some("/run/cd-1".into()) };
        let m = message("  сделай каталог dev ", &ctx);
        assert!(m.starts_with("сделай каталог dev\n\n[Терминал NovaOS]\nПапка: /home/u\n"));
        assert!(m.contains("```\n$ ls\nnotes.txt\n```"), "the screen without its empty end");
        assert!(!m.contains("кодом"), "a command that went well is not mentioned");
        assert!(m.contains("обычный `sudo`"), "the rules come with the first message");
        assert!(m.contains("в файл /run/cd-1"), "how to change the shell's folder");
        assert_eq!(nova_agent::said::words(&m), "сделай каталог dev", "a window shows the request alone");
    }

    #[test]
    fn later_messages_carry_the_failure_but_not_the_rules() {
        let ctx = Context { cwd: "/srv".into(), status: Some(127), screen: String::new(), first: false, cd_file: None };
        let m = message("почему?", &ctx);
        assert!(m.contains("с кодом 127"));
        assert!(!m.contains("Экран") && !m.contains("sudo"));
    }

    #[test]
    fn a_long_screen_keeps_its_end_from_a_line_start() {
        let screen: String = (0..2000).map(|i| format!("строка {i}\n")).collect();
        let t = tail(&screen, SCREEN_CHARS);
        assert!(t.len() <= SCREEN_CHARS && t.starts_with("строка ") && t.ends_with("строка 1999\n"));
    }
}
