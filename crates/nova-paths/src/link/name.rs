// SPDX-License-Identifier: FSL-1.1-ALv2
// Copyright (c) 2026 Sergey Nemesh <snemesh@gmail.com>
//! File names in text without a folder before them (`1-before.png`,
//! `src/main.rs:12`, `./run.sh`): a name, not yet a link. The text alone
//! does not tell a file name from a domain or `Node.js`, so the program
//! showing it looks the name up on disk (from the chat's folder and the
//! folders the same text names, [`folders`]) and makes only what it found a
//! link. Pure: nothing here touches the disk.

use super::{has_ext, opens, path_line, Link};

/// A character of a relative name.
fn name_char(c: char) -> bool {
    c.is_alphanumeric() || matches!(c, '/' | '.' | '_' | '-' | '+' | '@' | '%' | '=')
}

/// Whether `body` (without its `:line`) reads as a file's name: a name
/// with a `.ext` at its end, relative (not `/…`, `~/…` or an address).
fn is_name(body: &str) -> bool {
    let last = body.rsplit('/').next().unwrap_or_default();
    !body.starts_with('/')
        && !body.contains("//")
        && body.chars().all(name_char)
        && body.chars().any(char::is_alphabetic)
        && !last.ends_with('.')
        && has_ext(last)
}

/// A whole string (inline code) that is a relative file name, its `:line`
/// split off.
pub fn name(s: &str) -> Option<Link> {
    let s = s.trim();
    let link = path_line(s);
    let Link::Path { path, .. } = &link else { return None };
    is_name(path).then_some(link)
}

/// Relative file names in `text`: their byte ranges and links.
/// Punctuation after them (a full stop, a closing bracket) stays out.
pub fn names(text: &str) -> Vec<(usize, usize, Link)> {
    let mut out = Vec::new();
    let mut prev: Option<char> = None;
    let mut i = 0;
    while i < text.len() {
        let rest = &text[i..];
        let c = rest.chars().next().unwrap_or(' ');
        if opens(prev) && name_char(c) {
            let mut end = rest.find(|c: char| !(name_char(c) || c == ':')).unwrap_or(rest.len());
            while let Some(last) = rest[..end].chars().last() {
                if matches!(last, '.' | ',' | ':' | ';' | '-' | '=') {
                    end -= last.len_utf8();
                } else {
                    break;
                }
            }
            let word = &rest[..end];
            if let Some(link) = name(word) {
                out.push((i, i + end, link));
            }
            prev = word.chars().last().or(Some(c));
            i += end.max(c.len_utf8());
            continue;
        }
        prev = Some(c);
        i += c.len_utf8();
    }
    out
}

/// Where the names of a text are looked for besides the chat's folder:
/// the folders its links name — a folder itself, a file's folder (one
/// with a `.ext`), in order, each once.
pub fn folders<'a>(links: impl IntoIterator<Item = &'a Link>) -> Vec<String> {
    let mut out: Vec<String> = Vec::new();
    for link in links {
        let Link::Path { path, .. } = link else { continue };
        if !(path.starts_with('/') || path.starts_with("~/")) {
            continue;
        }
        let path = path.trim_end_matches('/');
        let last = path.rsplit('/').next().unwrap_or_default();
        let folder = if has_ext(last) { path.rsplit_once('/').map_or("/", |(f, _)| if f.is_empty() { "/" } else { f }) } else { path };
        if !folder.is_empty() && !out.iter().any(|f| f == folder) {
            out.push(folder.to_string());
        }
    }
    out
}

#[cfg(test)]
mod tests {
    use super::*;

    fn at(p: &str, line: Option<u32>) -> Link {
        Link::Path { path: p.into(), line }
    }

    fn found(text: &str) -> Vec<&str> {
        names(text).into_iter().map(|(a, z, _)| &text[a..z]).collect()
    }

    #[test]
    fn a_file_name_in_code_is_a_name_and_words_are_not() {
        assert_eq!(name("1-before-chat157.png"), Some(at("1-before-chat157.png", None)));
        assert_eq!(name("src/main.rs:12"), Some(at("src/main.rs", Some(12))));
        assert_eq!(name("./run.sh"), Some(at("./run.sh", None)));
        assert_eq!(name("../a/b.txt"), Some(at("../a/b.txt", None)));
        for not in ["cargo test", "v1.2", "0.5.0", "/etc/hosts", "~/a.txt", "std::fs::write", "https://x.io/a.png", "foo", "a b.png", "end."] {
            assert_eq!(name(not), None, "{not}");
        }
    }

    #[test]
    fn names_in_text_without_the_punctuation_after_them() {
        let text = "Снимки 1-before-chat157.png и 2-after.png, лог (nova-brain.log). Версия 1.2, см. src/ui/md/inline.rs:261.";
        assert_eq!(found(text), ["1-before-chat157.png", "2-after.png", "nova-brain.log", "src/ui/md/inline.rs:261"]);
        assert_eq!(names("x.png:5")[0].2, at("x.png", Some(5)));
        assert!(found("слово/другое, e-mail a@b").is_empty(), "no `.ext`, no name");
        assert!(found("/tmp/a.png").is_empty(), "an absolute path is not a name (the path finder has it)");
    }

    #[test]
    fn the_folders_a_text_names_in_order_once() {
        let links = [at("/tmp/shots", None), at("/tmp/shots/1.png", None), at("~/p/a.rs", Some(3)), at("rel/b.png", None), Link::Url("https://x".into())];
        assert_eq!(folders(&links), ["/tmp/shots", "~/p"]);
        assert_eq!(folders(&[at("/a.png", None)]), ["/"]);
    }
}
