// SPDX-License-Identifier: FSL-1.1-ALv2
// Copyright (c) 2026 Sergey Nemesh <snemesh@gmail.com>
//! How a chat's title reads in the sidebar and the header. Chats named
//! before the service asked a model for names (and chats it does not
//! name) are titled by their first line as spoken: «Э-э, скажи,
//! пожалуйста, сколько…». The words of speech that open it go, and the
//! rest starts with a capital letter. A title that is markup — a model
//! asked for a name answered with a tool call (`<invoke:Read>`) before
//! the service learned to refuse such names — reads «Без названия».

/// Words that open speech without meaning anything, lower case.
/// In every language Помощник speaks: a voice note in any of them.
const FILLERS: &[&str] = &[
    "э", "ээ", "э-э", "э-э-э", "эм", "ну", "так", "вот", "слушай", "слушайте", "скажи", "скажите", "пожалуйста", "а", "короче", "кстати", "привет",
    "здравствуй", "здравствуйте", "окей", "ок", // ru
    "hey", "please", "ok", "okay", "um", "uh", "hi", "hello", // en
    "е", "слухай", "слухайте", "скажіть", "будь", "ласка", "привіт", "вітаю", "отже", // uk
    "počuj", "povedz", "prosím", "ahoj", "takže", // sk
];

/// What a title of markup alone reads.
pub use crate::words::chat::untitled;

/// `title` as shown: its opening fillers left out, a capital first letter.
/// A title of fillers alone stays as it is; one of markup alone is
/// [`untitled`].
pub fn shown(title: &str) -> String {
    if markup(title) {
        return untitled().to_string();
    }
    let mut rest = title.trim();
    loop {
        let end = rest.find(|c: char| c.is_whitespace() || ",.!?…;:".contains(c)).unwrap_or(rest.len());
        let word = rest[..end].to_lowercase();
        if end == 0 || !FILLERS.contains(&word.as_str()) {
            break;
        }
        let after = rest[end..].trim_start_matches(|c: char| c.is_whitespace() || ",.!?…;:".contains(c));
        if after.is_empty() {
            break;
        }
        rest = after;
    }
    let mut chars = rest.chars();
    match chars.next() {
        Some(first) => first.to_uppercase().chain(chars).collect(),
        None => title.to_string(),
    }
}

/// Whether `title` is markup and no words: tags alone (`<invoke:Read>`,
/// `</parameter>`), or a JSON object. «\<div> не по центру» has words.
fn markup(title: &str) -> bool {
    let t = title.trim();
    if t.starts_with('{') && t.ends_with('}') {
        return true;
    }
    if !t.starts_with('<') {
        return false;
    }
    let mut words = String::new();
    let mut rest = t;
    while let Some(open) = rest.find('<') {
        words.push_str(&rest[..open]);
        match rest[open..].find('>') {
            Some(close) => rest = &rest[open + close + 1..],
            None => return false,
        }
    }
    words.push_str(rest);
    !words.chars().any(char::is_alphanumeric)
}

#[cfg(test)]
mod tests {
    use super::*;

    #[test]
    fn spoken_openings_go() {
        assert_eq!(shown("Э-э, скажи, пожалуйста, сколько у нас диска занято"), "Сколько у нас диска занято");
        assert_eq!(shown("Скажи, пожалуйста, что такое copy-kingston"), "Что такое copy-kingston");
        assert_eq!(shown("создай папку charatica"), "Создай папку charatica");
        assert_eq!(shown("Ну"), "Ну", "fillers alone stay");
        assert_eq!(shown("Аналитика логов"), "Аналитика логов", "«а» only as a word of its own");
        assert_eq!(shown(""), "");
    }

    #[test]
    fn markup_is_no_title() {
        assert_eq!(shown("<invoke:Read>"), untitled());
        assert_eq!(shown(" <invoke name=\"Read\"></invoke> "), untitled());
        assert_eq!(shown("{\"name\": \"Read\"}"), untitled());
        assert_eq!(shown("<div> не по центру"), "<div> не по центру", "a tag with words is a title");
        assert_eq!(shown("<b"), "<b", "no tag closed: words");
    }
}
