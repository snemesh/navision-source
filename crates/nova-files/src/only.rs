// SPDX-License-Identifier: FSL-1.1-ALv2
// Copyright (c) 2026 Sergey Nemesh <snemesh@gmail.com>
//! Which items a pane shows besides the search and hidden files: while
//! Files picks for another app, only folders and the files its filter lets
//! through (`*.png`), or only folders.

use crate::entry::Entry;

/// What a pane lets through. The default lets everything through.
#[derive(Debug, Clone, Default, PartialEq, Eq)]
pub struct Only {
    /// Files are not shown at all (picking folders).
    pub folders: bool,
    /// Files must match one of these; empty: any file.
    pub globs: Vec<String>,
}

impl Only {
    /// Folders are always shown: the way to the files.
    pub fn shows(&self, e: &Entry) -> bool {
        if e.is_dir() {
            return true;
        }
        !self.folders && (self.globs.is_empty() || self.globs.iter().any(|g| glob(g, &e.name)))
    }
}

/// `name` matches `pattern`, case-insensitively: `*` is any run of
/// letters, `?` one letter, `[abc]`, `[a-z]` and `[!abc]` one of (or none
/// of) a set; anything else stands for itself.
pub fn glob(pattern: &str, name: &str) -> bool {
    matches(&compile(pattern), &crate::name::fold(name))
}

/// A pattern folded as names are ([`crate::name::fold`]), letter by
/// letter: made once per filter, not once per name.
pub(crate) fn compile(pattern: &str) -> Vec<char> {
    crate::name::fold(pattern).chars().collect()
}

/// A folded `name` against a [`compile`]d pattern, with no allocation.
/// Backtracking over the last `*` only: linear for ordinary patterns.
pub(crate) fn matches(p: &[char], n: &str) -> bool {
    // `ni`: a byte offset into `n`.
    let (mut pi, mut ni) = (0, 0);
    let mut star: Option<(usize, usize)> = None;
    while let Some(c) = n[ni..].chars().next() {
        let next = ni + c.len_utf8();
        if pi < p.len() {
            match p[pi] {
                '*' => {
                    star = Some((pi, ni));
                    pi += 1;
                    continue;
                }
                '?' => {
                    pi += 1;
                    ni = next;
                    continue;
                }
                '[' => {
                    if let Some((hit, end)) = class(&p[pi..], c) {
                        if hit {
                            pi += end;
                            ni = next;
                            continue;
                        }
                    } else if c == '[' {
                        // An unclosed `[` is a letter of its own.
                        pi += 1;
                        ni = next;
                        continue;
                    }
                }
                pc if pc == c => {
                    pi += 1;
                    ni = next;
                    continue;
                }
                _ => {}
            }
        }
        match star {
            Some((sp, sn)) => {
                let skip = n[sn..].chars().next().map_or(1, char::len_utf8);
                pi = sp + 1;
                ni = sn + skip;
                star = Some((sp, ni));
            }
            None => return false,
        }
    }
    p[pi..].iter().all(|&c| c == '*')
}

/// A `[...]` set at the start of `p`: whether `c` is in it and how many
/// pattern letters it takes; None when it is not closed.
fn class(p: &[char], c: char) -> Option<(bool, usize)> {
    let mut i = 1;
    let negate = matches!(p.get(i), Some('!' | '^'));
    if negate {
        i += 1;
    }
    let mut hit = false;
    let mut first = true;
    while i < p.len() {
        if p[i] == ']' && !first {
            return Some((hit != negate, i + 1));
        }
        if p.get(i + 1) == Some(&'-') && p.get(i + 2).is_some_and(|&e| e != ']') {
            hit |= (p[i]..=p[i + 2]).contains(&c);
            i += 3;
        } else {
            hit |= p[i] == c;
            i += 1;
        }
        first = false;
    }
    None
}

#[cfg(test)]
mod tests {
    use super::*;
    use crate::entry::Kind;
    use std::path::PathBuf;

    fn entry(name: &str, kind: Kind) -> Entry {
        Entry { name: name.into(), path: PathBuf::from(name), kind, size: 0, created: None, modified: None, hidden: false, symlink: false, executable: false, tags: Vec::new() }
    }

    #[test]
    fn globs_match_like_the_shell_without_case() {
        assert!(glob("*.png", "photo.PNG"));
        assert!(glob("*.png", ".png"));
        assert!(!glob("*.png", "photo.png.txt"));
        assert!(glob("*.tar.gz", "a.b.tar.gz"));
        assert!(glob("report-??.txt", "report-12.txt") && !glob("report-??.txt", "report-1.txt"));
        assert!(glob("*.[ch]", "main.c") && glob("*.[ch]", "nova.H") && !glob("*.[ch]", "main.o"));
        assert!(glob("img[0-9]*", "img7.jpg") && !glob("img[!0-9]*", "img7.jpg"));
        assert!(glob("*", "anything") && glob("Makefile", "makefile"));
        assert!(glob("a[b", "a[b"), "an unclosed set is plain letters");
        assert!(glob("Отчёт*", "отчёт 2024.pdf"), "Cyrillic case folds too");
        assert!(!glob("*a*b*c*d*e*", &"x".repeat(200)), "no blow-up on a miss");
    }

    #[test]
    fn folders_always_show_files_by_the_filter() {
        let only = Only { folders: false, globs: vec!["*.png".into(), "*.jpg".into()] };
        assert!(only.shows(&entry("Pictures", Kind::Dir)));
        assert!(only.shows(&entry("a.jpg", Kind::File)));
        assert!(!only.shows(&entry("a.txt", Kind::File)));
        let folders = Only { folders: true, globs: vec![] };
        assert!(folders.shows(&entry("src", Kind::Dir)) && !folders.shows(&entry("a.jpg", Kind::File)));
        assert!(Only::default().shows(&entry("a.txt", Kind::File)));
    }
}
