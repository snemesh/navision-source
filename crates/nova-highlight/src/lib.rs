// SPDX-License-Identifier: FSL-1.1-ALv2
// Copyright (c) 2026 Sergey Nemesh <snemesh@gmail.com>
//! Syntax highlighting of code (Помощник's code blocks, the editor's
//! files), in-house and small: a lexer driven
//! by a table per language (`lang`: keywords, comments, strings) for the
//! C-like, shell and SQL families, and line-based rules for diff, YAML and
//! TOML, Markdown and HTML/XML. It says what kind each piece of a line is
//! ([`Kind`], the kinds the editor's tree-sitter says too); [`fn@paint`] is
//! the one palette both colour them by, mapped to the theme's colours when
//! the window draws, so a theme change needs no new pass. Pure, no I/O: the window runs it
//! on a worker thread.

mod kind;
mod lang;
mod lines;
mod paint;

pub use kind::Kind;
pub use lang::canonical;
use lang::{Rules, Spec};
pub use paint::{paint, Ink, Paint};

/// Runs of a line: where each starts (a byte of the line) and its kind,
/// in order from 0.
pub type Runs = Vec<(usize, Kind)>;

/// A code block highlighted: runs per line (`str::lines` of the code).
#[derive(Debug, Clone, PartialEq, Eq, Default)]
pub struct Highlighted {
    pub lines: Vec<Runs>,
}

impl Highlighted {
    /// Bytes of the runs kept: what a cache counts.
    pub fn cost(&self) -> usize {
        self.lines.iter().map(|l| l.len() * 16 + 24).sum()
    }
}

/// Blocks longer than this are left plain: nobody reads 20 000 lines in a
/// chat, and a pass over them is not worth its time.
pub const MAX_CODE: usize = 512 * 1024;

/// Is there a highlighter for the fence's language?
pub fn known(lang: &str) -> bool {
    lang::rules(lang).is_some()
}

/// `code` in `lang` (a fence's info word: `rs`, `Python`, `sh`…), or none
/// for a language without a highlighter or a block too long.
pub fn highlight(lang: &str, code: &str) -> Option<Highlighted> {
    if code.len() > MAX_CODE {
        return None;
    }
    let rules = lang::rules(lang)?;
    let mut state = State::default();
    let lines = code
        .lines()
        .map(|line| match rules {
            Rules::Code(spec) => lex(spec, line, &mut state),
            Rules::Diff => lines::diff(line),
            Rules::Keyed { sections } => lines::keyed(line, sections),
            Rules::Markdown => lines::markdown(line, &mut state.fence),
            Rules::Markup => lines::markup(line, &mut state),
        })
        .collect();
    Some(Highlighted { lines })
}

/// What carries over from one line to the next.
#[derive(Default)]
pub(crate) struct State {
    /// Inside a block comment (its end), or a long string (its quote).
    comment: Option<&'static str>,
    string: Option<&'static str>,
    /// The long string is a spanning quote's: a backslash escapes its quote.
    escapes: bool,
    fence: bool,
}

/// Runs of `line`, pieces of one kind merged.
pub(crate) struct Out {
    runs: Runs,
}

impl Out {
    fn new() -> Self {
        Self { runs: Vec::new() }
    }
    /// From byte `at` on, `tok` (a piece of the same kind goes on; one at
    /// the same byte is taken over).
    fn put(&mut self, at: usize, tok: Kind) {
        match self.runs.last_mut() {
            Some(last) if last.1 == tok => {}
            Some(last) if last.0 == at => last.1 = tok,
            _ => self.runs.push((at, tok)),
        }
    }
    fn done(mut self) -> Runs {
        if self.runs.is_empty() || self.runs[0].0 != 0 {
            self.runs.insert(0, (0, Kind::Plain));
        }
        self.runs.dedup_by(|b, a| a.1 == b.1);
        self.runs
    }
}

fn ident_char(c: char) -> bool {
    c.is_alphanumeric() || c == '_'
}

/// The C-like lexer: comments, strings, numbers, words.
fn lex(spec: &Spec, line: &str, st: &mut State) -> Runs {
    let mut out = Out::new();
    let mut i = 0;
    let b = line.as_bytes();
    while i < line.len() {
        let rest = &line[i..];
        if let Some(end) = st.comment {
            out.put(i, Kind::Comment);
            match rest.find(end) {
                Some(k) => {
                    i += k + end.len();
                    st.comment = None;
                }
                None => i = line.len(),
            }
            continue;
        }
        if let Some(q) = st.string {
            out.put(i, Kind::Str);
            let close = if st.escapes { string_close(rest, q.chars().next().unwrap_or('"'), 0) } else { rest.find(q).map(|k| k + q.len()) };
            match close.map(|k| k - q.len()) {
                Some(k) => {
                    i += k + q.len();
                    st.string = None;
                }
                None => i = line.len(),
            }
            continue;
        }
        let c = rest.chars().next().unwrap_or(' ');
        if spec.line.iter().any(|p| rest.starts_with(p)) && !(spec.vars && c == '#' && i > 0 && b[i - 1] == b'$') {
            out.put(i, Kind::Comment);
            break;
        }
        if let Some((open, close)) = spec.block.filter(|(o, _)| rest.starts_with(o)) {
            out.put(i, Kind::Comment);
            st.comment = Some(close);
            i += open.len();
            continue;
        }
        if let Some(t) = spec.long.iter().find(|t| rest.starts_with(**t)) {
            out.put(i, Kind::Str);
            st.string = Some(t);
            st.escapes = false;
            i += t.len();
            continue;
        }
        if spec.quotes.contains(&c) && !(c == '\'' && spec.lifetimes && is_lifetime(rest)) {
            let end = string_end(rest, c);
            if let Some(q) = spec.spanning.iter().find(|q| q.starts_with(c)).filter(|_| string_close(rest, c, 1).is_none()) {
                st.string = Some(q);
                st.escapes = true;
            }
            let key = spec.keys && rest[end..].trim_start().starts_with(':');
            out.put(i, if key { Kind::Property } else { Kind::Str });
            i += end;
            continue;
        }
        if c.is_ascii_digit() && (i == 0 || !ident_char(line[..i].chars().last().unwrap_or(' '))) {
            let n = rest.find(|x: char| !(x.is_ascii_alphanumeric() || x == '.' || x == '_')).unwrap_or(rest.len());
            out.put(i, Kind::Number);
            i += n;
            continue;
        }
        if spec.vars && c == '$' {
            let n = 1 + rest[1..].find(|x: char| !(ident_char(x) || x == '{' || x == '}' || x == '@' || x == '#')).unwrap_or(rest.len() - 1);
            // The editor's bash query: a variable's name is a property.
            out.put(i, Kind::Property);
            i += n.max(1);
            continue;
        }
        if spec.meta.iter().any(|m| rest.starts_with(m)) {
            // `#[derive(…)]`, `@decorator`, `#include <…>`: the whole word.
            let n = if rest.starts_with("#[") { rest.find(']').map_or(rest.len(), |k| k + 1) } else { rest[1..].find(|x: char| !(ident_char(x) || x == '.')).map_or(rest.len(), |k| k + 1) };
            out.put(i, spec.meta_kind);
            i += n;
            continue;
        }
        if ident_char(c) {
            let n = rest.find(|x: char| !ident_char(x)).unwrap_or(rest.len());
            let word = &rest[..n];
            let after = &rest[n..];
            let tok = word_kind(spec, word, after);
            out.put(i, tok);
            i += n;
            continue;
        }
        out.put(i, Kind::Plain);
        i += c.len_utf8();
    }
    out.done()
}

fn word_kind(spec: &Spec, word: &str, after: &str) -> Kind {
    let lower;
    let w = if spec.fold_case {
        lower = word.to_ascii_lowercase();
        lower.as_str()
    } else {
        word
    };
    if spec.keywords.contains(&w) {
        return Kind::Keyword;
    }
    if spec.literals.contains(&w) {
        return Kind::Number;
    }
    if spec.macros && after.starts_with('!') && !after.starts_with("!=") {
        return Kind::Attribute;
    }
    if spec.types.contains(&w) || (spec.caps && word.chars().next().is_some_and(char::is_uppercase) && word.chars().any(char::is_lowercase)) {
        return Kind::Type;
    }
    if after.starts_with('(') {
        return Kind::Function;
    }
    if spec.keys && after.trim_start().starts_with(':') && !after.trim_start().starts_with("::") {
        return Kind::Property;
    }
    Kind::Plain
}

/// `'a` of Rust, not a character literal.
fn is_lifetime(rest: &str) -> bool {
    let mut it = rest.chars().skip(1);
    matches!((it.next(), it.next()), (Some(a), Some(b)) if ident_char(a) && b != '\'')
}

/// Bytes of the string `s` starts with (its quotes and escapes included),
/// or the rest of the line when it does not close on it.
fn string_end(s: &str, q: char) -> usize {
    string_close(s, q, 1).unwrap_or(s.len())
}

/// Bytes of `s` up to and with the quote `q` that closes a string, the
/// first `skip` characters (an opening quote) passed over; none when it
/// does not close on the line.
fn string_close(s: &str, q: char, skip: usize) -> Option<usize> {
    let mut esc = false;
    for (k, c) in s.char_indices().skip(skip) {
        if esc {
            esc = false;
        } else if c == '\\' {
            esc = true;
        } else if c == q {
            return Some(k + c.len_utf8());
        }
    }
    None
}

#[cfg(test)]
mod tests {
    use super::*;

    /// The pieces of the first line with their kinds, plain ones left out.
    fn pieces(lang: &str, code: &str) -> Vec<Vec<(String, Kind)>> {
        let h = highlight(lang, code).expect("a highlighter");
        code.lines()
            .zip(h.lines)
            .map(|(line, runs)| {
                let mut v = Vec::new();
                for (k, &(at, tok)) in runs.iter().enumerate() {
                    let end = runs.get(k + 1).map_or(line.len(), |r| r.0);
                    let s = line[at..end].trim();
                    if tok != Kind::Plain && !s.is_empty() {
                        v.push((s.to_string(), tok));
                    }
                }
                v
            })
            .collect()
    }

    fn p(s: &str, t: Kind) -> (String, Kind) {
        (s.to_string(), t)
    }

    #[test]
    fn rust_keywords_strings_types_macros_comments() {
        let got = pieces("rs", "#[derive(Debug)]\npub fn main(x: Vec<u8>) -> i32 { println!(\"hi {x:?}\"); 42 } // done\nlet c = 'a'; fn f<'a>() {}");
        assert_eq!(got[0], [p("#[derive(Debug)]", Kind::Attribute)]);
        assert_eq!(got[1], [p("pub", Kind::Keyword), p("fn", Kind::Keyword), p("main", Kind::Function), p("Vec", Kind::Type), p("u8", Kind::Type), p("i32", Kind::Type), p("println", Kind::Attribute), p("\"hi {x:?}\"", Kind::Str), p("42", Kind::Number), p("// done", Kind::Comment)]);
        assert!(got[2].contains(&p("'a'", Kind::Str)) && !got[2].iter().any(|(s, _)| s.starts_with("'a>")), "{:?}", got[2]);
    }

    #[test]
    fn block_comments_and_long_strings_carry_over_lines() {
        let got = pieces("python", "s = \"\"\"one\ntwo\"\"\" # tail\n@app.route\ndef f(): return None");
        assert_eq!(got[0], [p("\"\"\"one", Kind::Str)]);
        assert_eq!(got[1], [p("two\"\"\"", Kind::Str), p("# tail", Kind::Comment)]);
        assert_eq!(got[2], [p("@app.route", Kind::Function)]);
        assert_eq!(got[3], [p("def", Kind::Keyword), p("f", Kind::Function), p("return", Kind::Keyword), p("None", Kind::Number)]);
        let c = pieces("c", "/* a\n b */ int x;");
        assert_eq!(c[1], [p("b */", Kind::Comment), p("int", Kind::Keyword)]);
        assert_eq!(pieces("c", "#include <stdio.h>")[0][0], p("#include", Kind::Keyword), "as the editor's C query has it");
        assert_eq!(pieces("js", "const o = { key: f(1) };")[0], [p("const", Kind::Keyword), p("key", Kind::Property), p("f", Kind::Function), p("1", Kind::Number)]);
    }

    /// A Rust string not closed on its line goes on to the next: what is in
    /// it is not code, an escaped quote does not end it, the closing one does.
    #[test]
    fn a_rust_string_carries_over_lines() {
        let got = pieces("rust", "let s = \"first\nfor \\\" the second\";\nfor x in y {}");
        assert_eq!(got[0], [p("let", Kind::Keyword), p("\"first", Kind::Str)]);
        assert_eq!(got[1], [p("for \\\" the second\"", Kind::Str)]);
        assert_eq!(got[2][0], p("for", Kind::Keyword), "after it, code again");
        assert_eq!(pieces("rust", "let c = '\"';\nfor")[1], [p("for", Kind::Keyword)], "a quote in a character opens nothing");
        assert_eq!(pieces("go", "s := \"a\nfor")[1], [p("for", Kind::Keyword)], "Go's strings end with the line");
    }

    #[test]
    fn json_keys_shell_variables_and_sql_in_any_case() {
        assert_eq!(pieces("json", "{\"name\": \"nova\", \"n\": 2, \"ok\": true}")[0], [p("\"name\"", Kind::Property), p("\"nova\"", Kind::Str), p("\"n\"", Kind::Property), p("2", Kind::Number), p("\"ok\"", Kind::Property), p("true", Kind::Number)]);
        assert_eq!(pieces("bash", "if [ -n \"$HOME\" ]; then echo $USER # hi; fi")[0], [p("if", Kind::Keyword), p("\"$HOME\"", Kind::Str), p("then", Kind::Keyword), p("echo", Kind::Keyword), p("$USER", Kind::Property), p("# hi; fi", Kind::Comment)]);
        assert_eq!(pieces("sql", "select id FROM users -- all")[0], [p("select", Kind::Keyword), p("FROM", Kind::Keyword), p("-- all", Kind::Comment)]);
    }

    #[test]
    fn unknown_languages_and_huge_blocks_stay_plain() {
        assert!(highlight("brainfuck", "+++").is_none());
        assert!(highlight("", "x").is_none());
        assert!(highlight("rust", &"a".repeat(MAX_CODE + 1)).is_none());
        assert!(known("TS") && known("yml") && known("patch") && !known("svg-chart"));
    }

    #[test]
    fn every_line_starts_at_zero_and_runs_go_forward() {
        let code = "fn a() {}\n\n  \"x\" /* c */ 1\nend";
        for lang in ["rust", "go", "js", "yaml", "toml", "diff", "html", "md", "css", "bash", "sql", "json", "c"] {
            let h = highlight(lang, code).unwrap();
            assert_eq!(h.lines.len(), code.lines().count(), "{lang}");
            for runs in &h.lines {
                assert_eq!(runs[0].0, 0, "{lang}");
                assert!(runs.windows(2).all(|w| w[0].0 < w[1].0 && w[0].1 != w[1].1), "{lang}: {runs:?}");
            }
        }
    }
}
