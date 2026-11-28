// SPDX-License-Identifier: FSL-1.1-ALv2
// Copyright (c) 2026 Sergey Nemesh <snemesh@gmail.com>
//! Which key a Cyrillic letter sits on: the Russian ЙЦУКЕН layout, and the
//! Ukrainian letters on keys of their own, as the US QWERTY layout has them.

/// Russian letters, lower case, and the US keys they sit on.
pub const RUSSIAN: [(char, char); 33] = [
    ('й', 'q'), ('ц', 'w'), ('у', 'e'), ('к', 'r'), ('е', 't'), ('н', 'y'), ('г', 'u'), ('ш', 'i'), ('щ', 'o'), ('з', 'p'), ('х', '['), ('ъ', ']'),
    ('ф', 'a'), ('ы', 's'), ('в', 'd'), ('а', 'f'), ('п', 'g'), ('р', 'h'), ('о', 'j'), ('л', 'k'), ('д', 'l'), ('ж', ';'), ('э', '\''),
    ('я', 'z'), ('ч', 'x'), ('с', 'c'), ('м', 'v'), ('и', 'b'), ('т', 'n'), ('ь', 'm'), ('б', ','), ('ю', '.'), ('ё', '`'),
];

/// Ukrainian letters on keys of their own and the US keys they sit on.
pub const UKRAINIAN: [(char, char); 3] = [('і', 's'), ('ї', ']'), ('є', '\'')];

/// The US key of a lower-case Russian or Ukrainian letter.
pub fn us_key(letter: char) -> Option<char> {
    RUSSIAN.iter().chain(&UKRAINIAN).find(|(c, _)| *c == letter).map(|&(_, us)| us)
}

/// The Russian letter on a US key, lower case.
pub fn russian(key: char) -> Option<char> {
    RUSSIAN.iter().find(|(_, us)| *us == key).map(|&(ru, _)| ru)
}

#[cfg(test)]
mod tests {
    use super::*;

    /// Every Russian letter goes to its key and back; a Ukrainian letter shares a Russian one's key.
    #[test]
    fn every_letter_has_one_key_and_back() {
        for (ru, us) in RUSSIAN {
            assert_eq!((us_key(ru), russian(us)), (Some(us), Some(ru)));
        }
        assert_eq!(us_key('і'), Some('s'));
        assert_eq!(russian('s'), Some('ы'), "the key of і types ы in the Russian layout");
        assert_eq!((us_key('q'), russian('й'), russian('/')), (None, None, None));
    }
}
