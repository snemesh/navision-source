// SPDX-License-Identifier: FSL-1.1-ALv2
// Copyright (c) 2026 Sergey Nemesh <snemesh@gmail.com>
//! Which spans of an answer link to files or folders, by one rule for every
//! reader: the Помощник window draws them as links, the phone underlines
//! them and opens the file (`nova-agentd`, `phone/serve/links.rs`). A link
//! to a path (Markdown `[x](/p)` or `[x](</p q>)`, a code span `` `/p` ``, a
//! plain `/p:12` in the text) is one by itself; a name without its folder
//! (`` `docs/a.md` ``, `1-before.png`) only once it is found: in the chat's
//! folder first, then in the folders the answer's own links name. Whether a
//! path is there is the caller's question (`there`): nothing here touches
//! the disk.

use super::{Doc, Link};
use std::path::{Path, PathBuf};

/// A span of an answer that links to a file or folder.
#[derive(Debug, Clone, PartialEq, Eq)]
pub struct PathLink {
    /// The span's text as it reads: a Markdown link's words, a code span
    /// without its backticks, a path as written (with its `:line`).
    pub text: String,
    /// Where it leads: absolute, or from the chat's folder as a click takes
    /// it (`nova_launch::link::resolve`).
    pub path: PathBuf,
}

/// The link `name` comes to: the path of the first of `folders` that has it
/// (`there` says whether a path is there).
pub fn look(name: &Link, folders: &[String], there: &dyn Fn(&Path) -> bool) -> Option<Link> {
    let Link::Path { path, line } = name else { return None };
    let at = folders.iter().map(|f| nova_launch::link::resolve(path, f)).find(|p| there(p))?;
    Some(Link::Path { path: at.to_string_lossy().into_owned(), line: *line })
}

impl Doc {
    /// Where the document's names are looked for in a chat in `cwd`: the
    /// chat's folder first, then the folders the answer's own links name.
    pub fn look_in(&self, cwd: &str) -> Vec<String> {
        let mut all = vec![cwd.to_string()];
        all.extend(self.folders().into_iter().filter(|f| f != cwd));
        all
    }

    /// The document's links to addresses (`http(s)://…`), in order: each span's text with its address. Runs of one
    /// link side by side are one span, as in [`Doc::path_links`].
    pub fn url_links(&self) -> Vec<(String, String)> {
        let mut out = Vec::new();
        for inline in self.inlines() {
            let mut open: Option<(usize, usize, &str)> = None;
            for (i, s) in inline.spans.iter().enumerate() {
                let url = match &s.link { Some(Link::Url(u)) => Some(u.as_str()), _ => None };
                let joins = i > 0 && inline.spans[i - 1].link == s.link && open.is_some_and(|(_, z, _)| z == s.start);
                if let (Some(run), Some(_), true) = (open.as_mut(), url, joins) { run.1 = s.end; continue; }
                if let Some((a, z, u)) = open.take() { out.push((inline.text[a..z].to_string(), u.to_string())); }
                open = url.map(|u| (s.start, s.end, u));
            }
            if let Some((a, z, u)) = open.take() { out.push((inline.text[a..z].to_string(), u.to_string())); }
        }
        out
    }

    /// The document's links to paths in a chat in `cwd`, in order: each link
    /// to a path, and each name `there` finds ([`look`]). Runs of one link
    /// side by side (`[**a** b](/p)`) are one span.
    pub fn path_links(&self, cwd: &str, there: &dyn Fn(&Path) -> bool) -> Vec<PathLink> {
        let folders = self.look_in(cwd);
        let doc = self.with_found(&|n| look(n, &folders, there));
        let mut out = Vec::new();
        for inline in doc.inlines() {
            let mut open: Option<(usize, usize, &str)> = None;
            let mut close = |open: &mut Option<(usize, usize, &str)>| {
                if let Some((a, z, path)) = open.take() {
                    out.push(PathLink { text: inline.text[a..z].to_string(), path: nova_launch::link::resolve(path, cwd) });
                }
            };
            for (i, s) in inline.spans.iter().enumerate() {
                let path = match &s.link { Some(Link::Path { path, .. }) => Some(path.as_str()), _ => None };
                // The same link, not only the same path: `a.rs:1` and `a.rs:2` side by side are two.
                let joins = i > 0 && inline.spans[i - 1].link == s.link && open.is_some_and(|(_, z, _)| z == s.start);
                if let (Some(run), Some(_), true) = (open.as_mut(), path, joins) {
                    run.1 = s.end;
                    continue;
                }
                close(&mut open);
                open = path.map(|path| (s.start, s.end, path));
            }
            close(&mut open);
        }
        out
    }
}

#[cfg(test)]
mod tests {
    use super::super::parse;
    use super::*;

    #[test]
    fn a_name_is_looked_for_in_the_chats_folder_then_the_answers() {
        let doc = parse("Снимки в /tmp/shots: `1.png`, лог в /var/p/x.log");
        let folders = doc.look_in("/home/u/proj");
        assert_eq!(folders, ["/home/u/proj", "/tmp/shots", "/var/p"]);
        let name = |n: &str| Link::Path { path: n.into(), line: Some(2) };
        let there = |p: &Path| ["/tmp/shots/1.png", "/home/u/proj/1.png", "/tmp/shots/only.png"].iter().any(|t| Path::new(t) == p);
        assert_eq!(look(&name("1.png"), &folders, &there), Some(Link::Path { path: "/home/u/proj/1.png".into(), line: Some(2) }), "the chat's folder first");
        assert_eq!(look(&name("only.png"), &folders, &there), Some(Link::Path { path: "/tmp/shots/only.png".into(), line: Some(2) }));
        assert_eq!(look(&name("nope.png"), &folders, &there), None);
    }

    #[test]
    fn code_span_names_markdown_links_and_plain_paths_are_the_links_of_an_answer() {
        let text = "Описание проекта готово: `docs/SPEC-OLD.md`, 1933 строки; `docs/SPEC-NEW.md` ещё пишется.\n\n\
            Снимок — [экран](/home/u/shots/a.png), второй — [с пробелом](</home/u/shots/b c.png>), \
            лог в /var/log/x.log:12, [**жирная** ссылка](/home/u/plan.md) и [сайт](https://nova.dev).";
        let there = |p: &Path| p == Path::new("/home/u/proj/docs/SPEC-OLD.md");
        let got: Vec<(String, String)> = parse(text).path_links("/home/u/proj", &there).into_iter()
            .map(|l| (l.text, l.path.to_string_lossy().into_owned())).collect();
        let want = [("docs/SPEC-OLD.md", "/home/u/proj/docs/SPEC-OLD.md"), ("экран", "/home/u/shots/a.png"), ("с пробелом", "/home/u/shots/b c.png"),
            ("/var/log/x.log:12", "/var/log/x.log"), ("жирная ссылка", "/home/u/plan.md")];
        assert_eq!(got, want.map(|(a, b)| (a.to_string(), b.to_string())), "a name not found stays text, an address is no path");
    }

    #[test]
    fn addresses_in_text_code_and_markdown_links_are_url_links() {
        let got = parse("Открывай: http://demo-fleet.localhost:58100 или `http://localhost:5173/login`, [сайт](https://nova.dev), лог в /var/x.log")
            .url_links();
        assert_eq!(got, [("http://demo-fleet.localhost:58100".into(), "http://demo-fleet.localhost:58100".into()),
            ("http://localhost:5173/login".into(), "http://localhost:5173/login".into()), ("сайт".into(), "https://nova.dev".into())]);
    }

    #[test]
    fn a_relative_link_is_taken_from_the_chats_folder_and_two_lines_of_one_file_are_two_links() {
        let got: Vec<(String, PathBuf)> = parse("[план](docs/plan.md) и `/a/x.rs:1` `/a/x.rs:2`").path_links("/w", &|_| false)
            .into_iter().map(|l| (l.text, l.path)).collect();
        assert_eq!(got, [("план".into(), "/w/docs/plan.md".into()), ("/a/x.rs:1".into(), "/a/x.rs".into()), ("/a/x.rs:2".into(), "/a/x.rs".into())]);
    }
}
