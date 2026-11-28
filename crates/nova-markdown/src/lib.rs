// SPDX-License-Identifier: FSL-1.1-ALv2
// Copyright (c) 2026 Sergey Nemesh <snemesh@gmail.com>
//! The agent's Markdown as a document: blocks (headings, paragraphs,
//! lists, quotes, tables, code, pictures) holding runs of styled text, for
//! the Помощник window to lay out and draw. GitHub's flavour, parsed by
//! `pulldown-cmark` (`build`); links found in plain text (`nova_paths::link`); an
//! answer still streaming in is closed off first so it reads sensibly
//! (`stream`). Which spans of an answer are links to files — paths, and the
//! names found from the chat's folder (`names`) — is one rule for the
//! Помощник window and for the phone (`nova-agentd`, `phone/serve/links.rs`).
//! No drawing here, and no I/O: the disk is the caller's.

mod build;
mod files;
mod names;
mod stream;

pub use files::{look, PathLink};
pub use nova_paths::link::{self as links, Link};

/// How a run of text looks.
#[derive(Debug, Clone, Copy, PartialEq, Eq, Default, Hash)]
pub struct Style {
    pub bold: bool,
    pub italic: bool,
    pub strike: bool,
    /// Inline code: monospace on a tinted plate.
    pub code: bool,
}

/// A run of an [`Inline`]: bytes `start..end` of its text.
#[derive(Debug, Clone, PartialEq, Eq)]
pub struct Span {
    pub start: usize,
    pub end: usize,
    pub style: Style,
    pub link: Option<Link>,
    /// A file name read off the text (`1-before.png`): no link until the
    /// program finds it on disk and makes it `link` ([`Doc::with_found`]).
    pub name: Option<Link>,
}

/// Text with its runs: they cover the text in order, end to end. Line
/// breaks of the source are `\n` in the text (a chat keeps them).
#[derive(Debug, Clone, PartialEq, Eq, Default)]
pub struct Inline {
    pub text: String,
    pub spans: Vec<Span>,
}

impl Inline {
    pub fn plain(text: &str) -> Self {
        let mut i = Self::default();
        i.push(text, Style::default(), None);
        i
    }

    /// Add `s` in `style`, a link when given; it joins the last run when
    /// that looks the same.
    pub fn push(&mut self, s: &str, style: Style, link: Option<Link>) {
        self.push_run(s, style, link, None);
    }

    /// Add `s`, a file name read off the text ([`Span::name`]).
    pub fn push_name(&mut self, s: &str, style: Style, name: Link) {
        self.push_run(s, style, None, Some(name));
    }

    fn push_run(&mut self, s: &str, style: Style, link: Option<Link>, name: Option<Link>) {
        if s.is_empty() {
            return;
        }
        let start = self.text.len();
        self.text.push_str(s);
        match self.spans.last_mut() {
            Some(last) if last.style == style && last.link == link && last.name.is_none() && name.is_none() => last.end = self.text.len(),
            _ => self.spans.push(Span { start, end: self.text.len(), style, link, name }),
        }
    }

    pub fn is_blank(&self) -> bool {
        self.text.trim().is_empty()
    }

    /// Without the white space at both ends (runs cut to match).
    fn trimmed(mut self) -> Self {
        let lead = self.text.len() - self.text.trim_start().len();
        let keep = self.text.trim_end().len();
        if lead == 0 && keep == self.text.len() {
            return self;
        }
        let text = self.text[lead..keep.max(lead)].to_string();
        let spans = self
            .spans
            .drain(..)
            .filter_map(|s| {
                let (a, z) = (s.start.max(lead), s.end.min(keep));
                (a < z).then(|| Span { start: a - lead, end: z - lead, ..s })
            })
            .collect();
        Self { text, spans }
    }
}

/// Column alignment of a table (`:---`, `:---:`, `---:`).
#[derive(Debug, Clone, Copy, PartialEq, Eq, Default)]
pub enum Align {
    #[default]
    Left,
    Center,
    Right,
}

#[derive(Debug, Clone, PartialEq, Eq, Default)]
pub struct Table {
    pub align: Vec<Align>,
    pub head: Vec<Inline>,
    pub rows: Vec<Vec<Inline>>,
}

impl Table {
    pub fn columns(&self) -> usize {
        self.rows.iter().map(Vec::len).chain([self.head.len(), self.align.len()]).max().unwrap_or(0)
    }

    /// The table as tab-separated lines, its head first: what a
    /// spreadsheet takes from the clipboard.
    pub fn tsv(&self) -> String {
        let row = |cells: &[Inline]| cells.iter().map(|c| c.text.replace(['\t', '\n'], " ")).collect::<Vec<_>>().join("\t");
        std::iter::once(&self.head).chain(&self.rows).map(|r| row(r)).collect::<Vec<_>>().join("\n")
    }
}

/// A fenced (or indented) code block.
#[derive(Debug, Clone, PartialEq, Eq)]
pub struct Code {
    /// The fence's info word, lower case (`rust`, `svg`, `mermaid`), or empty.
    pub lang: String,
    /// The lines as written, without the last line break.
    pub text: String,
    /// The closing fence has arrived: the block will not grow any more.
    pub closed: bool,
}

#[derive(Debug, Clone, PartialEq, Eq)]
pub struct ListItem {
    /// A task: whether it is checked.
    pub task: Option<bool>,
    pub blocks: Vec<Block>,
}

#[derive(Debug, Clone, PartialEq, Eq)]
pub struct List {
    /// The first number of an ordered list; none for bullets.
    pub start: Option<u64>,
    pub items: Vec<ListItem>,
}

#[derive(Debug, Clone, PartialEq, Eq)]
pub enum Block {
    /// Levels 1–6 as written.
    Heading { level: u8, text: Inline },
    Para(Inline),
    List(List),
    Quote(Vec<Block>),
    Rule,
    Table(Table),
    Code(Code),
    /// A paragraph that is a picture alone: `![alt](src)`.
    Image { alt: String, src: String },
}

#[derive(Debug, Clone, PartialEq, Eq, Default)]
pub struct Doc {
    pub blocks: Vec<Block>,
}

/// The document of `text`, an answer whole or still streaming in: an
/// unclosed fence is code to the end, a half-typed `**bold` or `` `code ``
/// at the end is closed for now, a table shows once its delimiter row came.
pub fn parse(text: &str) -> Doc {
    build::parse(&stream::close_tail(text))
}

#[cfg(test)]
mod tests {
    use super::*;

    #[test]
    fn runs_join_when_they_look_the_same_and_trim_cuts_them() {
        let mut i = Inline::default();
        i.push("  a ", Style::default(), None);
        i.push("b", Style::default(), None);
        i.push(" c  ", Style { bold: true, ..Style::default() }, None);
        assert_eq!(i.spans.len(), 2);
        let t = i.trimmed();
        assert_eq!(t.text, "a b c");
        assert_eq!((t.spans[0].start, t.spans[0].end, t.spans[1].start, t.spans[1].end), (0, 3, 3, 5));
    }

    #[test]
    fn a_table_copies_as_tab_separated_lines() {
        let t = Table { align: vec![Align::Left; 2], head: vec![Inline::plain("Имя"), Inline::plain("Размер")], rows: vec![vec![Inline::plain("a\tb"), Inline::plain("1")]] };
        assert_eq!(t.tsv(), "Имя\tРазмер\na b\t1");
        assert_eq!(t.columns(), 2);
    }
}
