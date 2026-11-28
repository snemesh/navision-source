// SPDX-License-Identifier: FSL-1.1-ALv2
// Copyright (c) 2026 Sergey Nemesh <snemesh@gmail.com>
//! Brackets and their pairs: the bracket that matches the one at the
//! caret (for the editor to show both), found by counting the brackets
//! of its kind on the way and stopping after a bounded walk.

use ropey::Rope;

/// Brackets, opening and closing.
pub const BRACKETS: [(char, char); 3] = [('(', ')'), ('[', ']'), ('{', '}')];
/// Letters a walk for a match looks at, at most.
const WALK: usize = 200_000;

/// The bracket next to `at` (the one after it, else the one before) and
/// its match, as byte places of the two; None when there is none or it
/// is too far.
pub fn matching(rope: &Rope, at: usize) -> Option<(usize, usize)> {
    let at = at.min(rope.len_bytes());
    let c = rope.byte_to_char(at);
    let after = rope.get_char(c).map(|ch| (c, ch));
    let before = c.checked_sub(1).and_then(|p| rope.get_char(p).map(|ch| (p, ch)));
    for (pos, ch) in after.into_iter().chain(before) {
        if let Some(other) = walk(rope, pos, ch) {
            return Some((rope.char_to_byte(pos), rope.char_to_byte(other)));
        }
    }
    None
}

/// The match of bracket `ch` at char `pos`.
fn walk(rope: &Rope, pos: usize, ch: char) -> Option<usize> {
    if let Some(&(open, close)) = BRACKETS.iter().find(|b| b.0 == ch) {
        let mut depth = 0usize;
        for (i, c) in rope.chars_at(pos + 1).take(WALK).enumerate() {
            if c == open {
                depth += 1;
            } else if c == close {
                if depth == 0 {
                    return Some(pos + 1 + i);
                }
                depth -= 1;
            }
        }
        return None;
    }
    let &(open, close) = BRACKETS.iter().find(|b| b.1 == ch)?;
    let mut depth = 0usize;
    let mut it = rope.chars_at(pos);
    let mut i = pos;
    while let Some(c) = it.prev() {
        if pos - i >= WALK {
            return None;
        }
        i -= 1;
        if c == close {
            depth += 1;
        } else if c == open {
            if depth == 0 {
                return Some(i);
            }
            depth -= 1;
        }
    }
    None
}

#[cfg(test)]
mod tests {
    use super::*;

    #[test]
    fn brackets_find_their_pairs_both_ways() {
        let r = Rope::from_str("fn f(a: [u8; 2]) { g(1) }");
        assert_eq!(matching(&r, 4), Some((4, 15)), "after the caret: ( → )");
        assert_eq!(matching(&r, 16), Some((15, 4)), "before the caret: ) → (");
        assert_eq!(matching(&r, 8), Some((8, 14)));
        assert_eq!(matching(&r, 17), Some((17, 24)), "{{ → }} over the inner ()");
        assert_eq!(matching(&r, 1), None, "no bracket there");
        assert_eq!(matching(&Rope::from_str("(("), 0), None, "never closed");
        let r = Rope::from_str("«(»)");
        assert_eq!(matching(&r, 2), Some((2, 5)), "letters of any width");
    }
}
