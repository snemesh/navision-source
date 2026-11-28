// SPDX-License-Identifier: FSL-1.1-ALv2
// Copyright (c) 2026 Sergey Nemesh <snemesh@gmail.com>
//! Finding elements by what they say: a forgiving, case-insensitive match
//! of a query against an element's name, description and value, and of a
//! role against its role.

use super::element::{Element, States};

/// What `ui_find` looks for; at least one of the two.
#[derive(Debug, Clone, Default)]
pub struct Query {
    text: Vec<String>,
    whole: String,
    role: String,
}

impl Query {
    pub fn new(text: Option<&str>, role: Option<&str>) -> Result<Self, String> {
        let whole = normal(text.unwrap_or(""));
        let role = normal(role.unwrap_or(""));
        if whole.is_empty() && role.is_empty() {
            return Err("give text, role or both".into());
        }
        Ok(Self { text: whole.split(' ').filter(|w| !w.is_empty()).map(str::to_string).collect(), whole, role })
    }

    /// How well `el` matches, higher is better; `None`: it does not.
    pub fn score<N>(&self, el: &Element<N>) -> Option<u32> {
        if !self.role.is_empty() && !role_matches(&self.role, el) {
            return None;
        }
        if self.whole.is_empty() {
            return Some(1);
        }
        let fields = [(normal(&el.name), 3), (normal(el.value.as_deref().unwrap_or("")), 2), (normal(&el.description), 1)];
        fields.iter().filter_map(|(field, weight)| self.text_score(field).map(|s| s * weight)).max()
    }

    fn text_score(&self, field: &str) -> Option<u32> {
        if field.is_empty() {
            return None;
        }
        if field == self.whole {
            return Some(10);
        }
        if field.starts_with(&self.whole) {
            return Some(8);
        }
        if field.contains(&self.whole) {
            return Some(6);
        }
        let words: Vec<&str> = field.split(' ').collect();
        if self.text.iter().all(|q| words.iter().any(|w| w.contains(q.as_str()))) {
            return Some(4);
        }
        // A typo: every word of the query is one edit from a word there.
        if self.text.iter().all(|q| q.chars().count() >= 4 && words.iter().any(|w| near(q, w))) {
            return Some(2);
        }
        None
    }
}

/// Words for a text field, and the roles toolkits give one (GTK 3 says
/// `text` for an entry: only an editable one is a field).
const FIELD_WORDS: [&str; 7] = ["entry", "field", "text field", "input", "text box", "textbox", "edit"];
const FIELD_ROLES: [&str; 5] = ["entry", "password text", "spin button", "text box", "search box"];

/// A role asked for, or a part of one: `button` finds toggle buttons too,
/// `entry` (or `field`, `input`) every kind of text field.
fn role_matches<N>(asked: &str, el: &Element<N>) -> bool {
    let role = normal(&el.role);
    if role.contains(asked) {
        return true;
    }
    FIELD_WORDS.contains(&asked) && (FIELD_ROLES.contains(&role.as_str()) || (role == "text" && el.states.has(States::EDITABLE)))
}

/// Lowercase, words split by single spaces.
fn normal(s: &str) -> String {
    s.to_lowercase().split_whitespace().collect::<Vec<_>>().join(" ")
}

/// At most one letter added, dropped or changed.
fn near(a: &str, b: &str) -> bool {
    let a: Vec<char> = a.chars().collect();
    let b: Vec<char> = b.chars().collect();
    if a.len().abs_diff(b.len()) > 1 {
        return false;
    }
    let (mut i, mut j, mut edits) = (0, 0, 0);
    while i < a.len() && j < b.len() {
        if a[i] == b[j] {
            i += 1;
            j += 1;
            continue;
        }
        edits += 1;
        if edits > 1 {
            return false;
        }
        match a.len().cmp(&b.len()) {
            std::cmp::Ordering::Greater => i += 1,
            std::cmp::Ordering::Less => j += 1,
            std::cmp::Ordering::Equal => {
                i += 1;
                j += 1;
            }
        }
    }
    edits + (a.len() - i) + (b.len() - j) <= 1
}

#[cfg(test)]
mod tests {
    use super::*;

    fn el(role: &str, name: &str, value: Option<&str>, description: &str) -> Element<()> {
        Element { role: role.into(), name: name.into(), description: description.into(), states: States::default(), value: value.map(String::from), bounds: None, children: Vec::new() }
    }

    #[test]
    fn exact_beats_prefix_beats_substring_beats_words() {
        let q = Query::new(Some("Save"), None).unwrap();
        let exact = q.score(&el("push button", "save", None, "")).unwrap();
        let prefix = q.score(&el("push button", "Save as…", None, "")).unwrap();
        let inside = q.score(&el("menu item", "Autosave", None, "")).unwrap();
        assert!(exact > prefix && prefix > inside, "{exact} {prefix} {inside}");
        let q = Query::new(Some("new  TAB"), None).unwrap();
        assert!(q.score(&el("push button", "Open a tab, new", None, "")).is_some(), "words in any order");
        assert_eq!(q.score(&el("push button", "Close", None, "")), None);
    }

    #[test]
    fn value_and_description_count_less_than_the_name() {
        let q = Query::new(Some("hello"), None).unwrap();
        let name = q.score(&el("label", "hello", None, "")).unwrap();
        let value = q.score(&el("entry", "Message", Some("hello"), "")).unwrap();
        let description = q.score(&el("push button", "Go", None, "hello")).unwrap();
        assert!(name > value && value > description);
    }

    #[test]
    fn typos_are_forgiven_in_longer_words() {
        let q = Query::new(Some("Settngs"), None).unwrap();
        assert!(q.score(&el("push button", "Open settings", None, "")).is_some());
        let q = Query::new(Some("cat"), None).unwrap();
        assert_eq!(q.score(&el("label", "car", None, "")), None, "short words must match");
    }

    #[test]
    fn role_filters_and_alone_finds_every_one_of_it() {
        let q = Query::new(Some("ok"), Some("Button")).unwrap();
        assert!(q.score(&el("push button", "OK", None, "")).is_some());
        assert!(q.score(&el("toggle button", "OK", None, "")).is_some());
        assert_eq!(q.score(&el("label", "OK", None, "")), None);
        let q = Query::new(None, Some("entry")).unwrap();
        assert_eq!(q.score(&el("entry", "", None, "")), Some(1));
        let mut gtk3 = el("text", "", Some("hello"), "");
        assert_eq!(q.score(&gtk3), None, "a text that is not editable is a label");
        gtk3.states = States::of(&[States::EDITABLE]);
        assert_eq!(q.score(&gtk3), Some(1), "GTK 3's entry");
        assert!(Query::new(None, Some("field")).unwrap().score(&el("password text", "", None, "")).is_some());
        assert!(Query::new(Some("  "), None).is_err());
    }

    #[test]
    fn near_is_one_edit() {
        assert!(near("settngs", "settings") && near("settings", "settigs") && near("abcd", "abce") && near("abc", "abc"));
        assert!(!near("abcd", "badc") && !near("abc", "abcde"));
    }
}
