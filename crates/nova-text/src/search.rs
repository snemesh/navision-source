// SPDX-License-Identifier: FSL-1.1-ALv2
// Copyright (c) 2026 Sergey Nemesh <snemesh@gmail.com>
//! Finding text in a rope: plain text or a regular expression, case
//! told or not, whole words only; matches lie within a line (as in most
//! editors' find bars). What a match is replaced by: the text as it is,
//! or with a regex's groups (`$1`, `${name}`) filled in.

use crate::Buffer;
use regex::{Captures, Regex, RegexBuilder};
use ropey::Rope;
use std::borrow::Cow;
use std::ops::Range;
use std::sync::LazyLock;

/// What to look for.
#[derive(Debug, Clone, PartialEq, Eq, Hash, Default)]
pub struct Query {
    pub text: String,
    /// Upper and lower case are told apart.
    pub case: bool,
    /// Only whole words.
    pub word: bool,
    /// `text` is a regular expression.
    pub regex: bool,
}

/// A query ready to search with.
#[derive(Debug, Clone)]
pub struct Search {
    re: Regex,
    regex: bool,
}

impl Query {
    /// The query compiled; Err says what is wrong with a regex. An empty
    /// query finds nothing ([`Search`] is None).
    pub fn compile(&self) -> Result<Option<Search>, String> {
        if self.text.is_empty() {
            return Ok(None);
        }
        let body = if self.regex { self.text.clone() } else { regex::escape(&self.text) };
        let (first, last) = (self.text.chars().next(), self.text.chars().last());
        let pattern = if self.word { format!("{}(?:{body}){}", self.edge(first), self.edge(last)) } else { body };
        // `crlf`: a file of mixed line ends keeps its `\r` as text, and `$`
        // is the line's end before it too.
        let re = RegexBuilder::new(&pattern).case_insensitive(!self.case).multi_line(true).crlf(true).size_limit(1 << 22).build().map_err(|e| short(&e))?;
        Ok(Some(Search { re, regex: self.regex }))
    }
}

impl Query {
    /// What a whole word has at the end where `c` is: a word's edge when
    /// `c` is a letter of one. Plain text that begins or ends with a sign
    /// (`$HOME`, `-x`) has no edge there: `\b` before a sign would ask for
    /// a letter before it. A regex is always held between two edges.
    /// A letter of a word is what `\b` takes for one (`\w`): combining
    /// marks too, so «бой» typed as и + breve still ends at an edge.
    fn edge(&self, c: Option<char>) -> &'static str {
        static WORD: LazyLock<Regex> = LazyLock::new(|| Regex::new(r"^\w$").expect("a valid regex"));
        if self.regex || c.is_some_and(|c| WORD.is_match(c.encode_utf8(&mut [0; 4]))) { r"\b" } else { "" }
    }
}

/// `with` as the regex library must read it: `$1_old` is group 1 and then
/// `_old`, as editors read it, where the library alone would take `1_old`
/// for a group's name (there is none: the match would be replaced by
/// nothing). `$$`, `${…}` and `$name` stay as they are.
fn numbered(with: &str) -> Cow<'_, str> {
    let word = |c: char| c.is_ascii_alphanumeric() || c == '_';
    let mut out = String::new();
    let mut rest = with;
    let mut changed = false;
    while let Some(i) = rest.find('$') {
        let after = &rest[i + 1..];
        let digits = after.len() - after.trim_start_matches(|c: char| c.is_ascii_digit()).len();
        // `$$` is a dollar: the one after it starts nothing.
        let taken = if after.starts_with('$') { 2 } else { 1 + digits };
        if digits > 0 && after[digits..].starts_with(word) {
            out.push_str(&rest[..i]);
            out.push_str(&format!("${{{}}}", &after[..digits]));
            changed = true;
        } else {
            out.push_str(&rest[..i + taken]);
        }
        rest = &rest[i + taken..];
    }
    if !changed {
        return Cow::Borrowed(with);
    }
    out.push_str(rest);
    Cow::Owned(out)
}

/// What is wrong with a regex, in words for the user: the library says
/// it in English (#965), the bar beside it speaks Russian.
const REGEX_ERRORS: &[(&str, &str)] = &[
    ("unclosed group", "не закрыта скобка «(»"),
    ("unopened group", "лишняя скобка «)»"),
    ("unclosed character class", "не закрыта скобка «[»"),
    ("unclosed counted repetition", "не закрыта скобка «{»"),
    ("repetition operator missing expression", "повтор без выражения перед ним"),
    ("repetition quantifier expects a valid decimal", "в «{…}» нужно число"),
    ("invalid repetition count range", "неверный диапазон повторов"),
    ("empty character class", "пустой набор «[]»"),
    ("invalid character class range", "неверный диапазон в «[…]»"),
    ("escape sequence", "неверная последовательность после «\\»"),
    ("look-around", "просмотр вперёд и назад не поддерживается"),
    ("backreferences are not supported", "обратные ссылки не поддерживаются"),
    ("exceeds size limit", "слишком сложное выражение"),
    ("empty capture group name", "пустое имя группы"),
    ("duplicate capture group name", "имя группы повторяется"),
    ("unclosed capture group name", "не закрыто имя группы «>»"),
];

/// A regex error in one line, in Russian.
fn short(e: &regex::Error) -> String {
    let s = e.to_string();
    REGEX_ERRORS.iter().find(|(en, _)| s.contains(en)).map_or("ошибка в выражении", |(_, ru)| ru).to_string()
}

impl Search {
    /// Matches in `rope`, in order, at most `limit` of them (empty ones —
    /// a regex like `^` — are skipped).
    pub fn find_all(&self, rope: &Rope, limit: usize) -> Vec<Range<usize>> {
        let mut out = Vec::new();
        let mut start = 0;
        let mut line = String::new();
        let each = |text: &str, start: usize, out: &mut Vec<Range<usize>>| {
            for m in self.re.find_iter(text) {
                if out.len() >= limit {
                    return;
                }
                if !m.is_empty() {
                    out.push(start + m.start()..start + m.end());
                }
            }
        };
        // Lines one after another, cut out of the rope's pieces: `start` is
        // where the current line begins, `at` where `rest` does.
        let mut at = 0;
        for chunk in rope.chunks() {
            let mut rest = chunk;
            while let Some(i) = rest.find('\n') {
                if line.is_empty() {
                    each(&rest[..i], start, &mut out);
                } else {
                    line.push_str(&rest[..i]);
                    each(&line, start, &mut out);
                    line.clear();
                }
                at += i + 1;
                start = at;
                rest = &rest[i + 1..];
                if out.len() >= limit {
                    return out;
                }
            }
            line.push_str(rest);
            at += rest.len();
        }
        each(&line, start, &mut out);
        out
    }

    /// What the match `found` (its text) is replaced by: `with` itself,
    /// or with the regex's groups filled in.
    pub fn replacement(&self, found: &str, with: &str) -> String {
        if !self.regex {
            return with.to_string();
        }
        expand(self.re.captures(found), with)
    }

    /// Expand replacements for byte ranges from [`Self::find_all`] on this
    /// buffer. Search each range from its start within the original line so
    /// assertions such as `\B` and `^` see the same context as in find.
    pub fn replacements(&self, buf: &Buffer, matches: &[Range<usize>], with: &str) -> Vec<(Range<usize>, String)> {
        if !self.regex {
            return matches.iter().map(|r| (r.clone(), with.to_string())).collect();
        }
        let mut line_range = 0..0;
        let mut line = Cow::Borrowed("");
        matches.iter().map(|r| {
            if r.start >= line_range.end {
                line_range = buf.line_range(buf.line_of(r.start));
                line = buf.slice(line_range.clone());
            }
            let start = r.start - line_range.start;
            let end = r.end - line_range.start;
            let captures = self.re.captures_at(&line, start)
                .filter(|c| c.get(0).is_some_and(|m| m.range() == (start..end)));
            (r.clone(), expand(captures, with))
        }).collect()
    }
}

fn expand(captures: Option<Captures<'_>>, with: &str) -> String {
    let Some(captures) = captures else { return with.to_string() };
    let mut out = String::new();
    captures.expand(&numbered(with), &mut out);
    out
}

#[cfg(test)]
mod tests {
    use super::*;

    /// #965: what is wrong with a regex is said in Russian, as the bar is.
    #[test]
    fn a_regex_error_is_said_in_russian() {
        let err = |text: &str| Query { text: text.into(), regex: true, ..Default::default() }.compile().unwrap_err();
        assert_eq!(err("(п"), "не закрыта скобка «(»");
        assert_eq!(err("a)"), "лишняя скобка «)»");
        assert_eq!(err("[a"), "не закрыта скобка «[»");
        assert_eq!(err("*a"), "повтор без выражения перед ним");
        for text in ["(п", "a)", "[a", "*a", "a{2", "[z-a]", r"\q", "(?=a)", r"(a)\1", "a{5,2}", "(?P<>a)"] {
            let e = err(text);
            assert!(e.chars().any(|c| ('а'..='я').contains(&c)) && !e.contains("error"), "{text}: {e}");
        }
    }

    fn q(text: &str, case: bool, word: bool, regex: bool) -> Search {
        Query { text: text.into(), case, word, regex }.compile().unwrap().unwrap()
    }

    #[test]
    #[allow(clippy::single_range_in_vec_init)] // one match is expected, not the numbers of a range
    fn plain_words_and_case() {
        let r = Rope::from_str("Foo foo food\nfoo.bar FOO");
        assert_eq!(q("foo", false, false, false).find_all(&r, 100), [0..3, 4..7, 8..11, 13..16, 21..24]);
        assert_eq!(q("foo", true, false, false).find_all(&r, 100), [4..7, 8..11, 13..16]);
        assert_eq!(q("foo", false, true, false).find_all(&r, 100), [0..3, 4..7, 13..16, 21..24], "not «food»");
        assert_eq!(q("o.b", false, false, false).find_all(&r, 100), [15..18], "a dot is a dot");
        assert_eq!(q("foo", false, false, false).find_all(&r, 2), [0..3, 4..7], "at most the limit");
        assert!(Query::default().compile().unwrap().is_none(), "nothing to look for");
    }

    #[test]
    fn regexes_with_groups_and_errors_in_words() {
        let r = Rope::from_str("let a = 1;\nlet bb = 22;\n");
        let s = q(r"let (\w+) = (\d+)", true, false, true);
        assert_eq!(s.find_all(&r, 100), [0..9, 11..22]);
        assert_eq!(s.replacement("let bb = 22", "const $1: u32 = $2"), "const bb: u32 = 22");
        assert_eq!(q("^", false, false, true).find_all(&r, 100), Vec::<Range<usize>>::new(), "empty matches are skipped");
        assert!(Query { text: "(".into(), regex: true, ..Default::default() }.compile().is_err());
        assert_eq!(q("a", false, false, false).replacement("a", "$1"), "$1", "plain text is replaced as it is");
    }

    #[test]
    fn letters_of_any_script_and_lines_across_the_ropes_pieces() {
        let text: String = (0..3000).map(|i| format!("строка {i} Привет\n")).collect();
        let r = Rope::from_str(&text);
        let found = q("привет", false, false, false).find_all(&r, 10_000);
        assert_eq!(found.len(), 3000);
        assert!(found.iter().all(|m| r.byte_slice(m.clone()) == "Привет"));
    }

    // Review-2 (w18): a replacement or a search that goes wrong for the user.

    #[test]
    fn review2_a_group_followed_by_letters_keeps_the_group() {
        // «foo» → «foo_old»: `$1_old` reads as the group «1_old», which is
        // not there, and the word is replaced by «» — the text is lost.
        let buf = Buffer::new("foo bar");
        let s = q(r"(\w+)", true, false, true);
        let found = s.find_all(buf.rope(), 100);
        let out: Vec<String> = s.replacements(&buf, &found, "$1_old").into_iter().map(|(_, r)| r).collect();
        assert_eq!(out, ["foo_old", "bar_old"]);
    }

    #[test]
    fn review2_line_end_is_found_in_a_file_of_mixed_line_ends() {
        // A file with both \r\n and \n keeps its \r as text (doc/text.rs):
        // `;$` must still find the «;» at the end of the CRLF line.
        let r = Rope::from_str("a;\r\nb;\n");
        assert_eq!(q(";$", true, false, true).find_all(&r, 100), [1..2, 5..6]);
    }

    #[test]
    fn review2_whole_word_finds_a_word_that_starts_with_a_sign() {
        // «Только слова» for `$HOME` in a shell script.
        let r = Rope::from_str("echo $HOME and $HOMEDIR");
        assert_eq!(q("$HOME", true, true, false).find_all(&r, 100), [5..10, 15..20][..1]);
        assert_eq!(q("HOME", true, true, false).find_all(&r, 100), [6..10, 16..20][..1], "a word is still held between two edges");
    }

    /// A whole word that ends with a combining mark (й typed as и + breve)
    /// is still held by an edge after it: «бой» is not found in «бойкий».
    #[test]
    fn a_whole_word_ending_with_a_combining_mark_ends_at_an_edge() {
        let r = Rope::from_str("бои\u{306}кий бои\u{306}");
        let at = "бои\u{306}кий ".len();
        assert_eq!(q("бои\u{306}", true, true, false).find_all(&r, 10), [at..at + "бои\u{306}".len(), 0..0][..1]);
    }

    #[test]
    fn a_numbered_group_ends_at_its_digits() {
        assert_eq!(numbered("$1_old $12a ${1}x $name $$1a $1 $1-b"), "${1}_old ${12}a ${1}x $name $$1a $1 $1-b");
        assert_eq!(numbered("плата $ и 100$"), "плата $ и 100$");
        assert!(matches!(numbered("$1 $2"), Cow::Borrowed(_)), "nothing to change: no copy");
    }
}
