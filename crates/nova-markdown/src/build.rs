// SPDX-License-Identifier: FSL-1.1-ALv2
// Copyright (c) 2026 Sergey Nemesh <snemesh@gmail.com>
//! `pulldown-cmark`'s events (GitHub flavour: tables, strikethrough, task
//! lists; no smart punctuation) folded into a [`Doc`]: containers on a
//! stack, the text being gathered with its emphasis and links, plain
//! addresses and paths turned into links.

use super::{links, Align, Block, Code, Doc, Inline, Link, List, ListItem, Style, Table};
use pulldown_cmark::{Alignment, CodeBlockKind, Event, Options, Parser, Tag, TagEnd};

/// A container being filled.
enum Frame {
    Quote(Vec<Block>),
    List(List),
    Item(ListItem),
    Table { table: Table, row: Vec<Inline>, head: bool },
}

/// What the gathered text becomes.
#[derive(Clone, Copy, PartialEq)]
enum Target {
    Para,
    Heading(u8),
    Cell,
}

struct Text {
    into: Target,
    inline: Inline,
    /// Pictures in it; it is a picture block when it holds nothing else.
    images: Vec<(String, String)>,
    other: bool,
}

#[derive(Default)]
struct Builder {
    doc: Doc,
    frames: Vec<Frame>,
    text: Option<Text>,
    /// Emphasis open now (bold, italic, strike counts).
    bold: u32,
    italic: u32,
    strike: u32,
    links: Vec<Option<Link>>,
    /// An image being read: its source and alt text.
    image: Option<(String, String)>,
    code: Option<Code>,
    /// Plain text of one style still coming: the parser gives a line in pieces
    /// (around a `_` or `*` that opens no emphasis, at a line break), and an
    /// address or a path is found in the whole of it, not piece by piece (#1467).
    run: String,
}

pub fn parse(src: &str) -> Doc {
    let opts = Options::ENABLE_TABLES | Options::ENABLE_STRIKETHROUGH | Options::ENABLE_TASKLISTS;
    let mut b = Builder::default();
    for (event, range) in Parser::new_ext(src, opts).into_offset_iter() {
        b.event(event, &src[range]);
    }
    b.flush();
    while let Some(f) = b.frames.pop() {
        b.close(f);
    }
    b.doc
}

impl Builder {
    fn style(&self) -> Style {
        Style { bold: self.bold > 0, italic: self.italic > 0, strike: self.strike > 0, code: false }
    }

    fn event(&mut self, event: Event, src: &str) {
        // Anything but more text ends the run of plain text.
        if !matches!(event, Event::Text(_) | Event::SoftBreak | Event::HardBreak) {
            self.settle();
        }
        match event {
            Event::Start(tag) => self.start(tag),
            Event::End(end) => self.end(end, src),
            Event::Text(t) => self.text(&t),
            Event::Code(t) => {
                if let Some((_, alt)) = self.image.as_mut() {
                    alt.push_str(&t);
                    return;
                }
                let link = self.links.last().cloned().flatten().or_else(|| Link::bare(&t));
                let name = if link.is_none() && self.links.is_empty() { links::name(&t) } else { None };
                let style = Style { code: true, ..self.style() };
                let g = self.gather();
                g.other = true;
                match name {
                    Some(name) => g.inline.push_name(&t, style, name),
                    None => g.inline.push(&t, style, link),
                }
            }
            Event::SoftBreak | Event::HardBreak => self.text("\n"),
            Event::Html(t) | Event::InlineHtml(t) => {
                let tag = t.trim().to_ascii_lowercase();
                if matches!(tag.as_str(), "<br>" | "<br/>" | "<br />") {
                    self.text("\n");
                } else if self.code.is_none() {
                    let t = t.trim_end_matches('\n').to_string();
                    let style = self.style();
                    let g = self.gather();
                    g.other = true;
                    g.inline.push(&t, style, None);
                }
            }
            Event::Rule => {
                self.flush();
                self.push(Block::Rule);
            }
            Event::TaskListMarker(done) => {
                if let Some(Frame::Item(item)) = self.frames.last_mut() {
                    item.task = Some(done);
                }
            }
            Event::InlineMath(t) | Event::DisplayMath(t) | Event::FootnoteReference(t) => self.text(&t),
        }
    }

    fn start(&mut self, tag: Tag) {
        match tag {
            Tag::Paragraph | Tag::HtmlBlock => self.begin(Target::Para),
            Tag::Heading { level, .. } => self.begin(Target::Heading(level as u8)),
            Tag::BlockQuote(_) => {
                self.flush();
                self.frames.push(Frame::Quote(Vec::new()));
            }
            Tag::List(start) => {
                self.flush();
                self.frames.push(Frame::List(List { start, items: Vec::new() }));
            }
            Tag::Item => {
                self.flush();
                self.frames.push(Frame::Item(ListItem { task: None, blocks: Vec::new() }));
            }
            Tag::CodeBlock(kind) => {
                self.flush();
                let lang = match kind {
                    CodeBlockKind::Fenced(info) => info.split([' ', ',', '{']).next().unwrap_or_default().to_ascii_lowercase(),
                    CodeBlockKind::Indented => String::new(),
                };
                self.code = Some(Code { lang, text: String::new(), closed: true });
            }
            Tag::Table(align) => {
                self.flush();
                let align = align.into_iter().map(|a| match a {
                    Alignment::Center => Align::Center,
                    Alignment::Right => Align::Right,
                    Alignment::Left | Alignment::None => Align::Left,
                });
                self.frames.push(Frame::Table { table: Table { align: align.collect(), ..Table::default() }, row: Vec::new(), head: false });
            }
            Tag::TableHead => {
                if let Some(Frame::Table { head, .. }) = self.frames.last_mut() {
                    *head = true;
                }
            }
            Tag::TableRow => {}
            Tag::TableCell => self.begin(Target::Cell),
            Tag::Emphasis => self.italic += 1,
            Tag::Strong => self.bold += 1,
            Tag::Strikethrough => self.strike += 1,
            Tag::Link { dest_url, .. } => self.links.push(Link::of(&dest_url)),
            Tag::Image { dest_url, .. } => self.image = Some((dest_url.to_string(), String::new())),
            _ => {}
        }
    }

    fn end(&mut self, end: TagEnd, src: &str) {
        match end {
            TagEnd::Paragraph | TagEnd::Heading(_) | TagEnd::HtmlBlock => self.flush(),
            TagEnd::TableCell => {
                let cell = self.text.take().map(|t| t.inline.trimmed()).unwrap_or_default();
                if let Some(Frame::Table { row, .. }) = self.frames.last_mut() {
                    row.push(cell);
                }
            }
            TagEnd::TableHead | TagEnd::TableRow => {
                if let Some(Frame::Table { table, row, head }) = self.frames.last_mut() {
                    let cells = std::mem::take(row);
                    if std::mem::take(head) {
                        table.head = cells;
                    } else {
                        table.rows.push(cells);
                    }
                }
            }
            TagEnd::CodeBlock => {
                if let Some(mut code) = self.code.take() {
                    if code.text.ends_with('\n') {
                        code.text.pop();
                    }
                    let quotes = self.frames.iter().filter(|f| matches!(f, Frame::Quote(_))).count();
                    code.closed = closes(src, quotes);
                    self.push(Block::Code(code));
                }
            }
            TagEnd::BlockQuote(_) | TagEnd::List(_) | TagEnd::Item | TagEnd::Table => {
                self.flush();
                if let Some(f) = self.frames.pop() {
                    self.close(f);
                }
            }
            TagEnd::Emphasis => self.italic = self.italic.saturating_sub(1),
            TagEnd::Strong => self.bold = self.bold.saturating_sub(1),
            TagEnd::Strikethrough => self.strike = self.strike.saturating_sub(1),
            TagEnd::Link => {
                self.links.pop();
            }
            TagEnd::Image => {
                if let Some((src, alt)) = self.image.take() {
                    let shown = if alt.trim().is_empty() { src.rsplit('/').next().unwrap_or(&src).to_string() } else { alt.clone() };
                    let style = self.style();
                    let t = self.gather();
                    t.images.push((alt, src.clone()));
                    t.inline.push(&shown, style, Link::of(&src));
                }
            }
            _ => {}
        }
    }

    /// A container ended: it becomes a block of the one around it.
    fn close(&mut self, frame: Frame) {
        match frame {
            Frame::Quote(blocks) => self.push(Block::Quote(blocks)),
            Frame::List(list) => self.push(Block::List(list)),
            Frame::Item(item) => match self.frames.last_mut() {
                Some(Frame::List(list)) => list.items.push(item),
                _ => {
                    for b in item.blocks {
                        self.push(b);
                    }
                }
            },
            Frame::Table { table, .. } => self.push(Block::Table(table)),
        }
    }

    fn push(&mut self, block: Block) {
        match self.frames.last_mut() {
            Some(Frame::Quote(blocks)) => blocks.push(block),
            Some(Frame::Item(item)) => item.blocks.push(block),
            _ => self.doc.blocks.push(block),
        }
    }

    fn begin(&mut self, into: Target) {
        self.flush();
        self.text = Some(Text { into, inline: Inline::default(), images: Vec::new(), other: false });
    }

    /// The text being gathered; a tight list item's text has no paragraph
    /// of its own, so one starts.
    fn gather(&mut self) -> &mut Text {
        self.text.get_or_insert_with(|| Text { into: Target::Para, inline: Inline::default(), images: Vec::new(), other: false })
    }

    fn text(&mut self, t: &str) {
        if let Some(code) = self.code.as_mut() {
            code.text.push_str(t);
            return;
        }
        if let Some((_, alt)) = self.image.as_mut() {
            alt.push_str(t);
            return;
        }
        let style = self.style();
        let link = self.links.last().cloned();
        let g = self.gather();
        if !t.trim().is_empty() {
            g.other = true;
        }
        match link {
            Some(link) => g.inline.push(t, style, link),
            // Addresses and paths in plain text are links too: once it is whole.
            None => self.run.push_str(t),
        }
    }

    /// The run of plain text is whole: its addresses and paths become links.
    /// Its style is the one of now: only an event that ends the run changes it.
    fn settle(&mut self) {
        if self.run.is_empty() {
            return;
        }
        let t = std::mem::take(&mut self.run);
        let style = self.style();
        let g = self.gather();
        let mut at = 0;
        for (a, z, l) in links::find(&t) {
            plain(&mut g.inline, &t[at..a], style);
            g.inline.push(&t[a..z], style, Some(l));
            at = z;
        }
        plain(&mut g.inline, &t[at..], style);
    }

    /// The gathered text becomes its block.
    fn flush(&mut self) {
        self.settle();
        let Some(t) = self.text.take() else { return };
        if t.into == Target::Cell {
            return;
        }
        if !t.other && !t.images.is_empty() {
            for (alt, src) in t.images {
                self.push(Block::Image { alt, src });
            }
            return;
        }
        let inline = t.inline.trimmed();
        match t.into {
            Target::Heading(level) => self.push(Block::Heading { level, text: inline }),
            _ if inline.is_blank() => {}
            _ => self.push(Block::Para(inline)),
        }
    }
}

/// Does the source of a code block end with its closing fence? Inside
/// `quotes` quotes its lines after the first (`> ```) carry their marks,
/// which are not the fence's.
fn closes(src: &str, quotes: usize) -> bool {
    let t = src.trim_start();
    let Some(c) = t.chars().next().filter(|c| *c == '`' || *c == '~') else { return true };
    let open = t.chars().take_while(|x| *x == c).count();
    let mut lines = src.trim_end().lines();
    lines.next();
    lines.last().is_some_and(|l| {
        let l = (0..quotes).fold(l, |l, _| l.trim_start().strip_prefix('>').unwrap_or(l)).trim();
        l.chars().take_while(|x| *x == c).count() >= open && l.chars().all(|x| x == c)
    })
}

/// Text with no address or path in it: the file names in it are names.
fn plain(inline: &mut Inline, t: &str, style: Style) {
    let mut at = 0;
    for (a, z, name) in links::names(t) {
        inline.push(&t[at..a], style, None);
        inline.push_name(&t[a..z], style, name);
        at = z;
    }
    inline.push(&t[at..], style, None);
}

#[cfg(test)]
mod tests {
    use super::super::parse as md;
    use super::*;

    fn para(doc: &Doc, i: usize) -> &Inline {
        match &doc.blocks[i] {
            Block::Para(p) => p,
            other => panic!("block {i} is {other:?}"),
        }
    }

    /// The runs of `i` as (text, style letters).
    fn runs(i: &Inline) -> Vec<(&str, String)> {
        i.spans
            .iter()
            .map(|s| {
                let st = s.style;
                let mut k = String::new();
                for (on, c) in [(st.bold, 'b'), (st.italic, 'i'), (st.strike, 's'), (st.code, 'c'), (s.link.is_some(), 'l')] {
                    if on {
                        k.push(c);
                    }
                }
                (&i.text[s.start..s.end], k)
            })
            .collect()
    }

    #[test]
    fn inline_emphasis_code_strike_and_links() {
        let doc = md("Это **жирный**, *курсив*, ***оба***, ~~зачёркнуто~~, `код` и [сайт](https://x.org).");
        assert_eq!(
            runs(para(&doc, 0)),
            [
                ("Это ", "".into()),
                ("жирный", "b".into()),
                (", ", "".into()),
                ("курсив", "i".into()),
                (", ", "".into()),
                ("оба", "bi".into()),
                (", ", "".into()),
                ("зачёркнуто", "s".into()),
                (", ", "".into()),
                ("код", "c".into()),
                (" и ", "".into()),
                ("сайт", "l".into()),
                (".", "".into()),
            ]
        );
    }

    #[test]
    fn paths_and_addresses_in_text_and_code_are_links() {
        let doc = md("Лог в /var/log/syslog:12, код в `~/projects/a/src/main.rs`, сайт https://nova.dev.");
        let p = para(&doc, 0);
        let links: Vec<(&str, &Link)> = p.spans.iter().filter_map(|s| s.link.as_ref().map(|l| (&p.text[s.start..s.end], l))).collect();
        assert_eq!(links.len(), 3, "{links:?}");
        assert_eq!(links[0], ("/var/log/syslog:12", &Link::Path { path: "/var/log/syslog".into(), line: Some(12) }));
        assert!(matches!(links[1].1, Link::Path { path, .. } if path == "~/projects/a/src/main.rs"));
        assert_eq!(links[2].1, &Link::Url("https://nova.dev".into()));
    }

    /// #1467: the parser gives a line in pieces around a `_` that opens no
    /// emphasis; the path is found in the whole line, not in its first piece.
    #[test]
    fn a_path_with_an_underscore_after_a_dash_is_one_link() {
        for path in ["/tmp/bl-_8wu0ox7/Videos/a.mp4", "/tmp/a-_b/c_d.rs", "/srv/x-_y/Записи экрана/Запись экрана 1.mp4"] {
            let doc = md(&format!("Запись здесь:\n\n{path}\n\nПапка: `/tmp`"));
            let p = para(&doc, 1);
            let links: Vec<(&str, &Link)> = p.spans.iter().filter_map(|s| s.link.as_ref().map(|l| (&p.text[s.start..s.end], l))).collect();
            assert_eq!(links, [(path, &Link::Path { path: path.into(), line: None })], "{path}");
        }
        // Emphasis still splits the text where it is one.
        let doc = md("в _/tmp/a.rs_ и /tmp/b_c.rs");
        assert_eq!(runs(para(&doc, 0)), [("в ", "".into()), ("/tmp/a.rs", "il".into()), (" и ", "".into()), ("/tmp/b_c.rs", "l".into())]);
    }

    #[test]
    fn headings_rules_quotes_and_line_breaks() {
        let doc = md("# Один\n\nстрока\nещё\n\n---\n\n> цитата\n>> глубже\n\n#### Четыре");
        assert_eq!(doc.blocks[0], Block::Heading { level: 1, text: Inline::plain("Один") });
        assert_eq!(para(&doc, 1).text, "строка\nещё", "a chat keeps line breaks");
        assert_eq!(doc.blocks[2], Block::Rule);
        let Block::Quote(q) = &doc.blocks[3] else { panic!("{:?}", doc.blocks[3]) };
        assert!(matches!(&q[0], Block::Para(p) if p.text == "цитата"));
        assert!(matches!(&q[1], Block::Quote(inner) if matches!(&inner[0], Block::Para(p) if p.text == "глубже")));
        assert!(matches!(&doc.blocks[4], Block::Heading { level: 4, .. }));
    }

    #[test]
    fn nested_ordered_and_task_lists() {
        let doc = md("1. первый\n   - вложенный\n     - ещё глубже\n2. второй\n\n- [x] сделано\n- [ ] не сделано");
        let Block::List(ol) = &doc.blocks[0] else { panic!() };
        assert_eq!((ol.start, ol.items.len()), (Some(1), 2));
        assert!(matches!(&ol.items[0].blocks[0], Block::Para(p) if p.text == "первый"));
        let Block::List(ul) = &ol.items[0].blocks[1] else { panic!("{:?}", ol.items[0].blocks) };
        assert_eq!(ul.start, None);
        assert!(matches!(&ul.items[0].blocks[1], Block::List(deep) if deep.items.len() == 1));
        let Block::List(tasks) = &doc.blocks[1] else { panic!() };
        assert_eq!(tasks.items.iter().map(|i| i.task).collect::<Vec<_>>(), [Some(true), Some(false)]);
        assert!(matches!(&tasks.items[1].blocks[0], Block::Para(p) if p.text == "не сделано"));
    }

    #[test]
    fn tables_keep_alignment_and_cells() {
        let doc = md("| Имя | Размер | Где |\n|:---|---:|:---:|\n| **a** | 1 | `/tmp` |\n| b | 22 |\n");
        let Block::Table(t) = &doc.blocks[0] else { panic!("{:?}", doc.blocks) };
        assert_eq!(t.align, [Align::Left, Align::Right, Align::Center]);
        assert_eq!(t.head.iter().map(|c| c.text.as_str()).collect::<Vec<_>>(), ["Имя", "Размер", "Где"]);
        assert_eq!(t.rows.len(), 2);
        assert!(t.rows[0][0].spans[0].style.bold);
        assert!(t.rows[0][2].spans[0].link.is_some(), "a path in code is a link");
        assert_eq!(t.columns(), 3);
    }

    #[test]
    fn code_blocks_know_their_language_and_whether_they_closed() {
        let doc = md("```Rust\nfn main() {}\n```\n\n    indented\n");
        assert_eq!(doc.blocks[0], Block::Code(Code { lang: "rust".into(), text: "fn main() {}".into(), closed: true }));
        assert!(matches!(&doc.blocks[1], Block::Code(c) if c.text == "indented" && c.closed));
        let open = md("Вот:\n```python\nprint(1)\nprint(2");
        assert_eq!(open.blocks[1], Block::Code(Code { lang: "python".into(), text: "print(1)\nprint(2".into(), closed: false }), "an unclosed fence is code to the end");
        let bare = md("```\n");
        assert!(matches!(&bare.blocks[0], Block::Code(c) if !c.closed), "a fence alone is not closed by itself");
    }

    #[test]
    fn a_picture_alone_is_a_block_and_inside_text_its_name() {
        let doc = md("![Схема](/tmp/a.png)\n\nсм. ![](/tmp/b.png) тут");
        assert_eq!(doc.blocks[0], Block::Image { alt: "Схема".into(), src: "/tmp/a.png".into() });
        let p = para(&doc, 1);
        assert_eq!(p.text, "см. b.png тут");
        assert!(p.spans.iter().any(|s| s.link.is_some()));
    }

    #[test]
    fn streaming_partials_read_sensibly() {
        // Half a table: text until the delimiter row comes.
        let half = md("| Имя | Размер |\n");
        assert!(matches!(&half.blocks[0], Block::Para(p) if p.text.contains("Имя")));
        let half = md("| Имя | Размер |\n|---|-");
        assert!(!matches!(&half.blocks[0], Block::Table(_)) || matches!(&half.blocks[0], Block::Table(t) if t.columns() == 2));
        let whole = md("| Имя | Размер |\n|---|---|\n| a");
        assert!(matches!(&whole.blocks[0], Block::Table(t) if t.rows.len() == 1));
        // A half-typed bold reads bold.
        let doc = md("Итог: **готов");
        assert_eq!(runs(para(&doc, 0)), [("Итог: ", "".into()), ("готов", "b".into())]);
        // A list being typed.
        let doc = md("- один\n- ");
        assert!(matches!(&doc.blocks[0], Block::List(l) if !l.items.is_empty()));
    }

    #[test]
    fn html_shows_as_text_and_br_breaks_the_line() {
        let doc = md("a<br>b <kbd>Ctrl</kbd>");
        assert_eq!(para(&doc, 0).text, "a\nb <kbd>Ctrl</kbd>");
    }
}
