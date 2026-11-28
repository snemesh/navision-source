// SPDX-License-Identifier: FSL-1.1-ALv2
// Copyright (c) 2026 Sergey Nemesh <snemesh@gmail.com>
//! The password while the agent holds it: wiped from memory when dropped,
//! never printed (its `Debug` says how long it is, not what it is).

use zeroize::Zeroize;

/// Longest password the helper takes in one line: PAM answers are read
/// into a buffer of `PAM_MAX_RESP_SIZE` (512) bytes, newline included.
pub const MAX_BYTES: usize = 500;

/// A password. Its bytes are zeroed when it goes away.
#[derive(Default, PartialEq, Eq)]
pub struct Secret(String);

impl Secret {
    pub fn new() -> Self {
        Self(String::new())
    }

    /// Takes `text` over and wipes the caller's copy.
    pub fn take(text: &mut String) -> Self {
        let s = Self(text.clone());
        text.zeroize();
        s
    }

    pub fn as_str(&self) -> &str {
        &self.0
    }

    pub fn len(&self) -> usize {
        self.0.len()
    }

    pub fn is_empty(&self) -> bool {
        self.0.is_empty()
    }

    /// `c` goes in at byte `at`, unless it would break the helper's line
    /// protocol (a control character) or make the password too long.
    /// Returns whether it went in. The string never reallocates in place
    /// of a wiped copy: it grows into a fresh buffer and the old one is zeroed.
    pub fn insert(&mut self, at: usize, c: char) -> bool {
        if c.is_control() || self.0.len() + c.len_utf8() > MAX_BYTES || !self.0.is_char_boundary(at) {
            return false;
        }
        if self.0.len() + c.len_utf8() > self.0.capacity() {
            let mut grown = String::with_capacity((self.0.capacity() * 2).max(64));
            grown.push_str(&self.0);
            self.0.zeroize();
            self.0 = grown;
        }
        self.0.insert(at, c);
        true
    }

    /// Removes bytes `range` (on character boundaries).
    pub fn remove(&mut self, range: std::ops::Range<usize>) {
        if range.start < range.end && range.end <= self.0.len() {
            // `replace_range` moves the tail down; the bytes left past the
            // new end are wiped by hand.
            let old_len = self.0.len();
            self.0.replace_range(range, "");
            let mut bytes = std::mem::take(&mut self.0).into_bytes();
            let new_len = bytes.len();
            bytes.resize(old_len, 0);
            bytes[new_len..].zeroize();
            bytes.truncate(new_len);
            // Only removed whole characters: still UTF-8.
            self.0 = String::from_utf8(bytes).unwrap_or_default();
        }
    }

    pub fn clear(&mut self) {
        self.0.zeroize();
    }

    /// The password and a newline, as one line for the helper, in a buffer
    /// that is wiped when dropped.
    pub fn line(&self) -> zeroize::Zeroizing<Vec<u8>> {
        let mut v = zeroize::Zeroizing::new(Vec::with_capacity(self.0.len() + 1));
        v.extend_from_slice(self.0.as_bytes());
        v.push(b'\n');
        v
    }
}

impl Clone for Secret {
    fn clone(&self) -> Self {
        Self(self.0.clone())
    }
}

impl Drop for Secret {
    fn drop(&mut self) {
        self.0.zeroize();
    }
}

impl std::fmt::Debug for Secret {
    fn fmt(&self, f: &mut std::fmt::Formatter<'_>) -> std::fmt::Result {
        write!(f, "Secret({} chars)", self.0.chars().count())
    }
}

#[cfg(test)]
mod tests {
    use super::*;

    #[test]
    fn debug_never_shows_the_password() {
        let mut s = Secret::new();
        for (i, c) in "пароль".chars().enumerate() {
            let at = s.as_str().char_indices().nth(i).map_or(s.len(), |(b, _)| b);
            assert!(s.insert(at, c));
        }
        assert_eq!(format!("{s:?}"), "Secret(6 chars)");
        assert!(!format!("{s:?}").contains("пароль"));
    }

    #[test]
    fn control_characters_and_overlong_input_stay_out() {
        let mut s = Secret::new();
        assert!(!s.insert(0, '\n'), "a newline would end the helper's line");
        assert!(!s.insert(0, '\0'));
        for _ in 0..MAX_BYTES {
            assert!(s.insert(s.len(), 'a'));
        }
        assert!(!s.insert(s.len(), 'a'));
        assert_eq!(s.len(), MAX_BYTES);
    }

    #[test]
    fn remove_takes_whole_letters() {
        let mut s = Secret::new();
        for c in "абв".chars() {
            s.insert(s.len(), c);
        }
        s.remove(2..4);
        assert_eq!(s.as_str(), "ав");
        s.remove(0..100);
        assert_eq!(s.as_str(), "ав", "out of range: nothing");
    }

    #[test]
    fn take_wipes_the_source_and_line_ends_in_a_newline() {
        let mut typed = String::from("pw");
        let s = Secret::take(&mut typed);
        assert!(typed.is_empty());
        assert_eq!(&s.line()[..], b"pw\n");
    }
}
