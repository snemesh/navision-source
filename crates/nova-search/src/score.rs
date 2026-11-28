// SPDX-License-Identifier: FSL-1.1-ALv2
// Copyright (c) 2026 Sergey Nemesh <snemesh@gmail.com>
//! How well one entry answers a query: the whole name, its start, the start
//! of one of its words, its initials, its other words, anywhere inside, all
//! of the query's words somewhere, and last its letters in order from the
//! start of a word. Names are compared folded: lower case, «ё» as «е»,
//! dashes and dots as spaces.

/// Text folded for matching.
pub(crate) fn fold(text: &str) -> String {
    let mut out = String::with_capacity(text.len());
    let mut space = true;
    for c in text.chars().flat_map(char::to_lowercase) {
        let c = if c == 'ё' { 'е' } else { c };
        if c.is_alphanumeric() {
            out.push(c);
            space = false;
        } else if !space {
            out.push(' ');
            space = true;
        }
    }
    if out.ends_with(' ') {
        out.pop();
    }
    out
}

/// An entry's names, folded once when the entries arrive.
#[derive(Debug, Clone)]
pub(crate) struct Names {
    title: String,
    /// The title without spaces: «wifi» finds «Wi‑Fi».
    squashed: String,
    /// The first letter of each word of the title: «vsc» finds «Visual Studio Code».
    initials: String,
    words: Vec<String>,
}

impl Names {
    pub(crate) fn new(title: &str, words: &[String]) -> Self {
        let title = fold(title);
        let squashed = title.replace(' ', "");
        let initials = title.split(' ').filter_map(|w| w.chars().next()).collect();
        let words = words.iter().map(|w| fold(w)).filter(|w| !w.is_empty()).collect();
        Self { title, squashed, initials, words }
    }

    pub(crate) fn title_len(&self) -> usize {
        self.title.chars().count()
    }
}

/// How well `names` answer the folded query `q` (not empty), or `None`.
pub(crate) fn score(names: &Names, q: &str) -> Option<u32> {
    let t = &names.title;
    let len = q.chars().count();
    let short = len < 2;
    let squashed_q = q.replace(' ', "");
    let s = if t == q {
        1000
    } else if t.starts_with(q) {
        900
    } else if names.squashed.starts_with(&squashed_q) {
        880
    } else if word_starts(t, q) {
        800
    } else if names.words.iter().any(|w| w == q) {
        760
    } else if !short && names.initials.starts_with(&squashed_q) {
        700
    } else if names.words.iter().any(|w| w.starts_with(q) || word_starts(w, q)) {
        600
    } else if !short && t.contains(q) {
        500
    } else if q.contains(' ') && q.split(' ').all(|part| word_starts(t, part) || names.words.iter().any(|w| word_starts(w, part))) {
        450
    } else if len >= 4 && names.words.iter().any(|w| w.contains(q)) {
        300
    } else if len >= 3 {
        100 + in_order(t, q)?
    } else {
        return None;
    };
    Some(s)
}

/// A word of `text` (or `text` itself) starts with `q`.
fn word_starts(text: &str, q: &str) -> bool {
    text.starts_with(q) || text.match_indices(' ').any(|(i, _)| text[i + 1..].starts_with(q))
}

/// The letters of `q` in `text` in their order, the first at the start of
/// a word: a bonus for each letter right after the one before, or `None`
/// when they are not all there.
fn in_order(text: &str, q: &str) -> Option<u32> {
    let first = q.chars().next()?;
    let start = std::iter::once(0).chain(text.match_indices(' ').map(|(i, _)| i + 1)).find(|&i| text[i..].starts_with(first))?;
    let mut rest = text[start..].chars();
    let mut bonus = 0;
    let mut next_follows = false;
    for want in q.chars().filter(|c| *c != ' ') {
        let mut skipped = false;
        loop {
            let c = rest.next()?;
            if c == want {
                break;
            }
            skipped = true;
        }
        if next_follows && !skipped {
            bonus += 10;
        }
        next_follows = true;
    }
    Some(bonus.min(90))
}

#[cfg(test)]
mod tests {
    use super::*;

    fn names(title: &str, words: &[&str]) -> Names {
        Names::new(title, &words.iter().map(|w| w.to_string()).collect::<Vec<_>>())
    }

    #[test]
    fn folding_ignores_case_yo_and_punctuation() {
        assert_eq!(fold("  Wi‑Fi — Сети, ЁЛКА.  "), "wi fi сети елка");
        assert_eq!(fold("org.telegram.desktop"), "org telegram desktop");
    }

    #[test]
    fn a_closer_match_scores_higher() {
        let term = names("Терминал", &["terminal", "консоль"]);
        let s = |q: &str| score(&term, q);
        assert_eq!(s("терминал"), Some(1000));
        assert!(s("тер") > s("минал"), "the start beats the middle");
        assert!(s("term") > s("минал"), "another name's start beats the middle");
        assert_eq!(s("консоль"), Some(760));
        assert!(s("трм").is_some(), "letters in order still count");
        assert_eq!(s("рмл"), None, "from the start of a word only");
        assert_eq!(s("мт"), None);
        assert_eq!(s("м"), None, "a single letter only finds starts");
    }

    #[test]
    fn words_initials_and_squashed_names() {
        let code = names("Visual Studio Code", &[]);
        assert_eq!(score(&code, "studio"), Some(800));
        assert_eq!(score(&code, "vsc"), Some(700));
        assert_eq!(score(&names("Wi‑Fi", &[]), "wifi"), Some(880));
        let theme = names("Сменить тему", &["тема", "тёмная"]);
        assert_eq!(score(&theme, "тем"), Some(800));
        assert_eq!(score(&theme, "темная"), Some(760), "«ё» typed as «е»");
        assert_eq!(score(&names("Разложить окна колонками", &[]), "колон окна"), Some(450), "every word of the query somewhere");
    }
}
