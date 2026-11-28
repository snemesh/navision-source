// SPDX-License-Identifier: FSL-1.1-ALv2
// Copyright (c) 2026 Sergey Nemesh <snemesh@gmail.com>
//! Brackets and quotes in pairs, as code editors type them: an opening
//! one brings its closing one when nothing stands right after the caret,
//! a closing one typed where it already stands steps over it, a
//! selection is wrapped, and ⌫ between an empty pair takes both.

use nova_text::Buffer;

/// Pairs typed: brackets and quotes.
const PAIRS: [(char, char); 6] = [('(', ')'), ('[', ']'), ('{', '}'), ('"', '"'), ('\'', '\''), ('`', '`')];

fn char_at(buf: &Buffer, at: usize) -> Option<char> {
    buf.rope().get_char(buf.rope().byte_to_char(at.min(buf.len())))
}

fn char_before(buf: &Buffer, at: usize) -> Option<char> {
    let c = buf.rope().byte_to_char(at.min(buf.len()));
    c.checked_sub(1).and_then(|p| buf.rope().get_char(p))
}

/// `c` typed; true when it was taken as a pair (or a step over one).
pub fn typed(buf: &mut Buffer, c: char) -> bool {
    let caret = buf.caret();
    // A closing one where it already stands: over it.
    if PAIRS.iter().any(|p| p.1 == c) && buf.selection().is_none() && char_at(buf, caret) == Some(c) {
        let quote = PAIRS.iter().any(|p| p.0 == c && p.1 == c);
        if !quote || char_before(buf, caret).is_some_and(|b| b != c && !b.is_whitespace()) || char_before(buf, caret) == Some(c) {
            buf.place(caret + c.len_utf8(), false);
            return true;
        }
    }
    let Some(&(open, close)) = PAIRS.iter().find(|p| p.0 == c) else { return false };
    if let Some(sel) = buf.selection() {
        let inner = buf.slice(sel.clone()).into_owned();
        let start = sel.start + open.len_utf8();
        buf.edit_many(vec![(sel, format!("{open}{inner}{close}"))], start..start + inner.len());
        return true;
    }
    let next_free = char_at(buf, caret).is_none_or(|n| n.is_whitespace() || ")]}>,;:".contains(n));
    let quote = open == close;
    // A quote after a letter is an apostrophe (it's), not a string.
    let after_word = char_before(buf, caret).is_some_and(|b| b.is_alphanumeric() || b == '_');
    if !next_free || (quote && after_word) {
        return false;
    }
    let mut s = String::new();
    s.push(open);
    s.push(close);
    let at = caret + open.len_utf8();
    buf.edit_many(vec![(caret..caret, s)], at..at);
    true
}

/// ⌫ with the caret between an empty pair: both go. True when it did.
pub fn backspace(buf: &mut Buffer) -> bool {
    let caret = buf.caret();
    if buf.selection().is_some() {
        return false;
    }
    let (Some(b), Some(a)) = (char_before(buf, caret), char_at(buf, caret)) else { return false };
    if !PAIRS.iter().any(|p| p.0 == b && p.1 == a) {
        return false;
    }
    let start = caret - b.len_utf8();
    buf.edit_many(vec![(start..caret + a.len_utf8(), String::new())], start..start);
    true
}

#[cfg(test)]
mod tests {
    use super::*;

    fn at(text: &str, caret: usize) -> Buffer {
        let mut b = Buffer::new(text);
        b.place(caret, false);
        b
    }

    fn typing(b: &mut Buffer, s: &str) {
        for c in s.chars() {
            if !typed(b, c) {
                b.type_text(&c.to_string());
            }
        }
    }

    #[test]
    fn brackets_close_themselves_and_are_stepped_over() {
        let mut b = at("", 0);
        typing(&mut b, "f(a[1]");
        assert_eq!((b.text(), b.caret()), ("f(a[1])".to_string(), 6), "( and [ closed, ] stepped over");
        typing(&mut b, ")");
        assert_eq!((b.text(), b.caret()), ("f(a[1])".to_string(), 7));
        let mut b = at("x", 0);
        typing(&mut b, "(");
        assert_eq!(b.text(), "(x", "a letter right after: no pair");
    }

    #[test]
    fn shift_up_after_typing_a_pair_extends_from_between_its_brackets() {
        use nova_edit::{Lines, Motion};

        let mut b = Buffer::new("abcdef\nx\n123456");
        b.place(b.len(), false);
        b.go(Motion::Up, false, &Lines::plain(&b.text()));
        assert!(typed(&mut b, '['));
        b.go(Motion::Up, true, &Lines::plain(&b.text()));
        assert_eq!(b.point(b.caret()), (0, 2));
        assert_eq!(b.point(b.anchor()), (1, 2));
        assert!(b.undo());
        assert_eq!(b.text(), "abcdef\nx\n123456");
    }

    #[test]
    fn quotes_pair_unless_they_are_apostrophes() {
        let mut b = at("", 0);
        typing(&mut b, "let s = \"hi\";");
        assert_eq!(b.text(), "let s = \"hi\";");
        let mut b = at("", 0);
        typing(&mut b, "it's");
        assert_eq!(b.text(), "it's");
    }

    #[test]
    fn a_selection_is_wrapped_and_an_empty_pair_goes_at_once() {
        let mut b = Buffer::new("name");
        b.select(0..4);
        typed(&mut b, '"');
        assert_eq!((b.text(), b.selected()), ("\"name\"".to_string(), Some("name".to_string())));
        b.undo();
        assert_eq!(b.text(), "name", "one step");
        let mut b = at("()", 1);
        assert!(backspace(&mut b));
        assert_eq!(b.text(), "");
        let mut b = at("(x)", 1);
        assert!(!backspace(&mut b), "not empty");
    }
}
