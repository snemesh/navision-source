// SPDX-License-Identifier: FSL-1.1-ALv2
// Copyright (c) 2026 Sergey Nemesh <snemesh@gmail.com>
//! What to do with a command line whose first word is no command the shell
//! knows (`session/bashrc` asks only about those). Two answers, both may
//! come: a fix — the line typed in the Russian layout by mistake («св
//! charatica» is `cd charatica`), which the shell runs when its first word
//! turns out to be a command; and a request for System Brain — everything
//! else that is not shell syntax: words in any language, a link with a
//! task, even a typo (the agent works out what was meant).

/// The answers for a line.
#[derive(Debug, Default, PartialEq)]
pub struct Route {
    /// The line as typed in the Latin layout, when its first word was typed
    /// in Cyrillic.
    pub fix: Option<String>,
    /// The request for the agent (empty after a lone `?`: a chat).
    pub ask: Option<String>,
}

/// Where `line` goes.
pub fn route(line: &str) -> Route {
    let line = line.trim();
    for prefix in ['?', ','] {
        if let Some(rest) = line.strip_prefix(prefix) {
            if rest.is_empty() || rest.starts_with(char::is_whitespace) {
                return Route { fix: None, ask: Some(rest.trim().to_string()) };
            }
        }
    }
    let Some(first) = line.split_whitespace().next() else { return Route::default() };
    let fix = first.chars().any(is_cyrillic).then(|| latin(line)).filter(|l| l.split_whitespace().next().is_some_and(|w| w.is_ascii()));
    let ask = (!shell_syntax(first)).then(|| line.to_string());
    Route { fix, ask }
}

/// A first word the shell must see itself: a variable, an assignment
/// (`FOO=1 cargo test`), a subshell, a group, a test, a negation, an option.
fn shell_syntax(first: &str) -> bool {
    if first.contains("://") {
        return false;
    }
    let assignment = first.split_once('=').is_some_and(|(name, _)| !name.is_empty() && name.chars().all(|c| c.is_ascii_alphanumeric() || c == '_'));
    assignment || first.starts_with(['$', '(', '{', '[', '!', '-', '"', '\'', '\\', '<', '>', '|', '&', ';'])
}

/// The keys of the Russian ЙЦУКЕН layout as the Latin QWERTY layout has them.
const KEYS: [(char, char); 34] = [
    ('й', 'q'), ('ц', 'w'), ('у', 'e'), ('к', 'r'), ('е', 't'), ('н', 'y'), ('г', 'u'), ('ш', 'i'), ('щ', 'o'), ('з', 'p'), ('х', '['), ('ъ', ']'),
    ('ф', 'a'), ('ы', 's'), ('в', 'd'), ('а', 'f'), ('п', 'g'), ('р', 'h'), ('о', 'j'), ('л', 'k'), ('д', 'l'), ('ж', ';'), ('э', '\''),
    ('я', 'z'), ('ч', 'x'), ('с', 'c'), ('м', 'v'), ('и', 'b'), ('т', 'n'), ('ь', 'm'), ('б', ','), ('ю', '.'), ('ё', '`'), ('.', '/'),
];

/// `line` with every word that has Cyrillic in it retyped in the Latin
/// layout; Latin words stay as they are.
fn latin(line: &str) -> String {
    let word = |w: &str| -> String {
        if !w.chars().any(is_cyrillic) {
            return w.to_string();
        }
        w.chars()
            .map(|c| {
                let lower = c.to_lowercase().next().unwrap_or(c);
                match KEYS.iter().find(|(ru, _)| *ru == lower) {
                    Some(&(_, en)) if c != lower => en.to_ascii_uppercase(),
                    Some(&(_, en)) => en,
                    None => c,
                }
            })
            .collect()
    };
    line.split(' ').map(word).collect::<Vec<_>>().join(" ")
}

fn is_cyrillic(c: char) -> bool {
    matches!(c, '\u{0400}'..='\u{04FF}')
}

#[cfg(test)]
mod tests {
    use super::*;

    fn ask(line: &str) -> Option<String> {
        route(line).ask
    }

    #[test]
    fn words_in_any_language_ask_the_agent() {
        assert_eq!(ask("сделай каталог dev").as_deref(), Some("сделай каталог dev"));
        assert_eq!(ask("  скажи, сколько свободного места на диске?  ").as_deref(), Some("скажи, сколько свободного места на диске?"));
        assert_eq!(ask("найди файлы > 1 ГБ в ~/Downloads").as_deref(), Some("найди файлы > 1 ГБ в ~/Downloads"));
        assert_eq!(ask("how much disk space is free").as_deref(), Some("how much disk space is free"));
    }

    #[test]
    fn a_link_with_a_task_asks_the_agent() {
        let line = "https://github.com/example-org/sample-project Склонируй, пожалуйста, сюда весь репозиторий, все ветки";
        assert_eq!(ask(line).as_deref(), Some(line));
        assert_eq!(route(line).fix, None, "the first word is Latin");
        assert_eq!(ask("https://example.com/a?b=1&c=2 what is this").as_deref(), Some("https://example.com/a?b=1&c=2 what is this"));
    }

    #[test]
    fn typos_ask_the_agent_too() {
        assert_eq!(ask("gti status").as_deref(), Some("gti status"));
        assert_eq!(ask("sl").as_deref(), Some("sl"));
    }

    #[test]
    fn shell_syntax_stays_with_the_shell() {
        for line in ["FOO=1 cargo test", "$EDITOR notes", "(cd x && make)", "{ echo; }", "[ -f x ]", "! true", "-x", "\"quoted\" word"] {
            assert_eq!(ask(line), None, "{line}");
        }
        assert_eq!(route(""), Route::default());
    }

    #[test]
    fn prefixes_always_ask() {
        assert_eq!(route("? gti status"), Route { fix: None, ask: Some("gti status".into()) });
        assert_eq!(ask("?").as_deref(), Some(""), "a chat");
        assert_eq!(ask(", why did make fail").as_deref(), Some("why did make fail"));
    }

    #[test]
    fn the_russian_layout_is_fixed() {
        assert_eq!(route("св charatica").fix.as_deref(), Some("cd charatica"));
        assert_eq!(route("ды -дф").fix.as_deref(), Some("ls -la"));
        assert_eq!(route("пше ыефегы").fix.as_deref(), Some("git status"));
        assert_eq!(route("св ююю").fix.as_deref(), Some("cd ..."));
        assert_eq!(route("Пше").fix.as_deref(), Some("Git"));
        assert!(route("св charatica").ask.is_some(), "the shell decides: a fix whose word is a command wins");
        assert_eq!(route("charatica св").fix, None, "the first word was Latin");
    }
}
