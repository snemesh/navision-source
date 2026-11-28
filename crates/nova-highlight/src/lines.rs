// SPDX-License-Identifier: FSL-1.1-ALv2
// Copyright (c) 2026 Sergey Nemesh <snemesh@gmail.com>
//! Highlighting by line shape, for the formats a lexer table does not fit:
//! diffs (by their first character), `key: value` files (YAML, TOML,
//! INI), Markdown and HTML/XML tags. Each says the kinds the editor's
//! tree-sitter queries give the same text, so both colour it alike.

use super::{string_end, Out, Runs, State, Kind};

/// `+` added, `-` removed, `@@` hunks, file headers (keywords), the
/// `diff` command (a function) and `index` hashes (constants).
pub(super) fn diff(line: &str) -> Runs {
    let tok = if line.starts_with("+++") || line.starts_with("---") {
        Kind::Keyword
    } else if line.starts_with("diff ") {
        Kind::Function
    } else if line.starts_with("index ") {
        Kind::Number
    } else if line.starts_with("@@") {
        Kind::Attribute
    } else if line.starts_with('+') {
        Kind::Added
    } else if line.starts_with('-') {
        Kind::Removed
    } else {
        Kind::Plain
    };
    vec![(0, tok)]
}

/// A comment, a `[section]`, or `key: value` / `key = value` with its
/// value a string, a number or a literal.
pub(super) fn keyed(line: &str, sections: bool) -> Runs {
    let mut out = Out::new();
    let lead = line.len() - line.trim_start().len();
    let t = &line[lead..];
    if t.starts_with('#') || (sections && t.starts_with(';')) {
        out.put(lead, Kind::Comment);
        return out.done();
    }
    if sections && t.starts_with('[') {
        // `[table]`: brackets, and the name a type, as TOML's query has it.
        let name = lead + t.find(|c| c != '[').unwrap_or(t.len());
        let close = t.find(']').map_or(line.len(), |k| lead + k);
        let after = close + line[close..].find(|c| c != ']').unwrap_or(line.len() - close);
        out.put(lead, Kind::Punctuation);
        if name < close {
            out.put(name, Kind::Type);
        }
        if close < line.len() {
            out.put(close, Kind::Punctuation);
        }
        if after < line.len() {
            out.put(after, Kind::Plain);
            if let Some(k) = line[after..].find('#') {
                out.put(after + k, Kind::Comment);
            }
        }
        return out.done();
    }
    // A list item of YAML: its dash.
    let mut at = lead;
    if t.starts_with("- ") {
        out.put(at, Kind::Punctuation);
        out.put(at + 1, Kind::Plain);
        at += 2;
    }
    let body = &line[at..];
    let sep = if sections { body.find('=') } else { body.find(": ").or_else(|| body.strip_suffix(':').map(|b| b.len())) };
    let mut value_at = at;
    if let Some(k) = sep.filter(|k| !body[..*k].contains(['"', '\'']) || body.starts_with(['"', '\''])) {
        out.put(at, Kind::Property);
        out.put(at + k, Kind::Plain);
        value_at = at + k + 1;
    }
    value(line, value_at, &mut out);
    out.done()
}

/// A value from byte `at`: a string, a number, a literal, a comment after it.
fn value(line: &str, at: usize, out: &mut Out) {
    let rest = &line[at..];
    let lead = rest.len() - rest.trim_start().len();
    let v = rest.trim_start();
    let at = at + lead;
    if v.is_empty() {
        return;
    }
    let end = match v.chars().next() {
        Some(q @ ('"' | '\'')) => {
            out.put(at, Kind::Str);
            string_end(v, q)
        }
        _ => {
            let word = v.split(" #").next().unwrap_or(v).trim_end();
            let lit = matches!(word, "true" | "false" | "yes" | "no" | "null" | "~" | "on" | "off");
            let num = word.parse::<f64>().is_ok();
            out.put(at, if lit || num { Kind::Number } else { Kind::Plain });
            word.len()
        }
    };
    if let Some(k) = v[end.min(v.len())..].find(" #") {
        out.put(at + end + k + 1, Kind::Comment);
    }
}

/// Headings, list marks, quotes, inline code and fences of Markdown:
/// marks special, headings their own kind, code as code with its
/// backticks and fences punctuation.
pub(super) fn markdown(line: &str, fence: &mut bool) -> Runs {
    let mut out = Out::new();
    let t = line.trim_start();
    let lead = line.len() - t.len();
    if t.starts_with("```") || t.starts_with("~~~") {
        *fence = !*fence;
        let marks = t.find(|c| c != '`' && c != '~').unwrap_or(t.len());
        out.put(0, Kind::Punctuation);
        if lead + marks < line.len() {
            out.put(lead + marks, Kind::Code);
        }
        return out.done();
    }
    if *fence {
        out.put(0, Kind::Code);
        return out.done();
    }
    if t.starts_with('#') {
        let marks = t.find(|c| c != '#').unwrap_or(t.len());
        out.put(lead, Kind::Special);
        if lead + marks < line.len() {
            out.put(lead + marks, Kind::Heading);
        }
        return out.done();
    }
    let quote = t.starts_with('>');
    let mark = quote || ["- ", "* ", "+ "].iter().any(|m| t.starts_with(m)) || t.split_once(". ").is_some_and(|(n, _)| !n.is_empty() && n.bytes().all(|b| b.is_ascii_digit()));
    let mut i = lead;
    if mark {
        out.put(lead, Kind::Special);
        i = lead + if quote { 1 } else { t.find(' ').unwrap_or(0) };
    }
    let mut code = false;
    for (k, c) in line[i..].char_indices() {
        let at = i + k;
        if c == '`' {
            out.put(at, Kind::Punctuation);
            code = !code;
            out.put(at + 1, if code { Kind::Code } else { Kind::Plain });
        } else if !code && k == 0 {
            out.put(at, Kind::Plain);
        }
    }
    out.done()
}

/// Tags (`<div`, `</div>`) with their brackets, attribute names and
/// values, doctypes, comments.
pub(super) fn markup(line: &str, st: &mut State) -> Runs {
    let mut out = Out::new();
    let mut i = 0;
    while i < line.len() {
        let rest = &line[i..];
        if st.comment.is_some() {
            out.put(i, Kind::Comment);
            match rest.find("-->") {
                Some(k) => {
                    i += k + 3;
                    st.comment = None;
                }
                None => i = line.len(),
            }
            continue;
        }
        if rest.starts_with("<!--") {
            st.comment = Some("-->");
            continue;
        }
        if st.string.is_some() {
            // Inside a tag: attributes until `>`.
            let c = rest.chars().next().unwrap_or(' ');
            if c == '>' || rest.starts_with("/>") {
                let n = if c == '>' { 1 } else { 2 };
                out.put(i, Kind::Punctuation);
                i += n;
                st.string = None;
            } else if c == '"' || c == '\'' {
                out.put(i, Kind::Str);
                i += string_end(rest, c);
            } else if c.is_alphanumeric() || c == '-' || c == ':' || c == '_' {
                let n = rest.find(|x: char| !(x.is_alphanumeric() || matches!(x, '-' | ':' | '_' | '.'))).unwrap_or(rest.len());
                out.put(i, Kind::Attribute);
                i += n;
            } else {
                out.put(i, Kind::Plain);
                i += c.len_utf8();
            }
            continue;
        }
        if rest.starts_with("<!") {
            // `<!DOCTYPE html>`: a constant, as HTML's query has it.
            let n = rest.find('>').map_or(rest.len(), |k| k + 1);
            out.put(i, Kind::Number);
            i += n;
            continue;
        }
        if rest.starts_with('<') && rest[1..].starts_with(|c: char| c.is_alphabetic() || c == '/' || c == '?') {
            let open = if rest.starts_with("</") || rest.starts_with("<?") { 2 } else { 1 };
            let n = open + rest[open..].find(|x: char| !(x.is_alphanumeric() || matches!(x, '-' | ':' | '_' | '.'))).unwrap_or(rest.len() - open);
            out.put(i, Kind::Punctuation);
            out.put(i + open, Kind::Tag);
            i += n;
            st.string = Some(">");
            continue;
        }
        let c = rest.chars().next().unwrap_or(' ');
        out.put(i, Kind::Plain);
        i += c.len_utf8();
    }
    out.done()
}

#[cfg(test)]
mod tests {
    use super::super::highlight;
    use super::*;

    fn kinds(lang: &str, code: &str) -> Vec<Vec<Kind>> {
        highlight(lang, code).unwrap().lines.into_iter().map(|r| r.into_iter().map(|(_, t)| t).collect()).collect()
    }

    #[test]
    fn diff_lines_by_their_first_character() {
        let k = kinds("diff", "diff --git a/x b/x\nindex 1a2b..3c4d 100644\n--- a/x\n+++ b/x\n@@ -1 +1 @@\n-old\n+new\n same");
        let want = [Kind::Function, Kind::Number, Kind::Keyword, Kind::Keyword, Kind::Attribute, Kind::Removed, Kind::Added, Kind::Plain];
        assert_eq!(k, want.map(|w| vec![w]));
    }

    #[test]
    fn keys_values_sections_and_comments() {
        let y = highlight("yaml", "name: nova # app\nport: 8080\n- debug: true\n").unwrap();
        assert_eq!(y.lines[0], [(0, Kind::Property), (4, Kind::Plain), (11, Kind::Comment)]);
        assert_eq!(y.lines[1].last(), Some(&(6, Kind::Number)));
        assert_eq!(y.lines[2], [(0, Kind::Punctuation), (1, Kind::Plain), (2, Kind::Property), (7, Kind::Plain), (9, Kind::Number)]);
        let t = highlight("toml", "[package]\nname = \"nova\"\n[[bin]] # x").unwrap();
        assert_eq!(t.lines[0], [(0, Kind::Punctuation), (1, Kind::Type), (8, Kind::Punctuation)]);
        assert_eq!(t.lines[1], [(0, Kind::Property), (5, Kind::Plain), (7, Kind::Str)]);
        assert_eq!(t.lines[2], [(0, Kind::Punctuation), (2, Kind::Type), (5, Kind::Punctuation), (7, Kind::Plain), (8, Kind::Comment)]);
    }

    #[test]
    fn tags_attributes_and_comments_of_markup() {
        let h = highlight("html", "<a href=\"/x\">текст</a> <!-- c\n -->\n<!DOCTYPE html>").unwrap();
        let k: Vec<Kind> = h.lines[0].iter().map(|r| r.1).collect();
        use Kind::{Attribute as A, Plain as P, Punctuation as B, Tag as T};
        assert_eq!(k, [B, T, P, A, P, Kind::Str, B, P, B, T, B, P, Kind::Comment]);
        assert_eq!(h.lines[1], [(0, Kind::Comment)]);
        assert_eq!(h.lines[2], [(0, Kind::Number)]);
    }

    #[test]
    fn markdown_headings_marks_and_code() {
        let k = kinds("md", "# Заголовок\n- пункт `код` дальше\n```rust\nx\n```\n> цитата");
        assert_eq!(k[0], [Kind::Special, Kind::Heading]);
        assert_eq!(k[1], [Kind::Special, Kind::Plain, Kind::Punctuation, Kind::Code, Kind::Punctuation, Kind::Plain]);
        assert_eq!(k[2], [Kind::Punctuation, Kind::Code], "a fence and its language");
        assert_eq!(k[3], [Kind::Code], "inside a fence");
        assert_eq!(k[4], [Kind::Punctuation]);
        assert_eq!(k[5], [Kind::Special, Kind::Plain]);
    }
}
