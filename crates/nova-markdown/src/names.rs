// SPDX-License-Identifier: FSL-1.1-ALv2
// Copyright (c) 2026 Sergey Nemesh <snemesh@gmail.com>
//! The file names an answer mentions without a folder ([`super::Span::name`]):
//! which there are, the folders the answer's own links name (where else to
//! look for them, [`links::folders`]), and the answer again with the names
//! found on disk made links and the rest left plain text. The looking
//! itself is the caller's: this module does not touch the disk.

use super::{links, Block, Doc, Inline, Link};

impl Doc {
    /// Every inline text of the document, in order.
    pub(crate) fn inlines(&self) -> Vec<&Inline> {
        fn walk<'a>(blocks: &'a [Block], out: &mut Vec<&'a Inline>) {
            for b in blocks {
                match b {
                    Block::Heading { text, .. } | Block::Para(text) => out.push(text),
                    Block::List(l) => l.items.iter().for_each(|i| walk(&i.blocks, out)),
                    Block::Quote(q) => walk(q, out),
                    Block::Table(t) => out.extend(t.head.iter().chain(t.rows.iter().flatten())),
                    Block::Rule | Block::Code(_) | Block::Image { .. } => {}
                }
            }
        }
        let mut out = Vec::new();
        walk(&self.blocks, &mut out);
        out
    }

    /// The file names the document mentions, each once, in order.
    pub fn names(&self) -> Vec<Link> {
        let mut out: Vec<Link> = Vec::new();
        for s in self.inlines().into_iter().flat_map(|i| &i.spans) {
            if let Some(n) = &s.name {
                if !out.contains(n) {
                    out.push(n.clone());
                }
            }
        }
        out
    }

    /// The folders the document's own links name: where its names are
    /// looked for after the chat's folder.
    pub fn folders(&self) -> Vec<String> {
        links::folders(self.inlines().into_iter().flat_map(|i| &i.spans).filter_map(|s| s.link.as_ref()))
    }

    /// The document with each name `found` gives a link for made that
    /// link; the others stay text.
    pub fn with_found(&self, found: &dyn Fn(&Link) -> Option<Link>) -> Doc {
        fn inline(i: &Inline, found: &dyn Fn(&Link) -> Option<Link>) -> Inline {
            let mut i = i.clone();
            for s in &mut i.spans {
                if let Some(n) = s.name.take() {
                    s.link = found(&n);
                }
            }
            i
        }
        fn blocks(bs: &[Block], found: &dyn Fn(&Link) -> Option<Link>) -> Vec<Block> {
            bs.iter()
                .map(|b| match b {
                    Block::Heading { level, text } => Block::Heading { level: *level, text: inline(text, found) },
                    Block::Para(t) => Block::Para(inline(t, found)),
                    Block::List(l) => {
                        let mut l = l.clone();
                        for item in &mut l.items {
                            item.blocks = blocks(&item.blocks, found);
                        }
                        Block::List(l)
                    }
                    Block::Quote(q) => Block::Quote(blocks(q, found)),
                    Block::Table(t) => {
                        let mut t = t.clone();
                        t.head = t.head.iter().map(|c| inline(c, found)).collect();
                        t.rows = t.rows.iter().map(|r| r.iter().map(|c| inline(c, found)).collect()).collect();
                        Block::Table(t)
                    }
                    other => other.clone(),
                })
                .collect()
        }
        Doc { blocks: blocks(&self.blocks, found) }
    }
}

#[cfg(test)]
mod tests {
    use super::super::parse;
    use super::*;

    fn path(p: &str) -> Link {
        Link::Path { path: p.into(), line: None }
    }

    #[test]
    fn names_are_text_until_found_and_the_answer_names_where_to_look() {
        let doc = parse("Снимки в /tmp/shots:\n\n- `1-before.png` — до\n- 2-after.png — после\n\n| файл |\n|---|\n| nope.txt |");
        assert_eq!(doc.names(), [path("1-before.png"), path("2-after.png"), path("nope.txt")]);
        assert_eq!(doc.folders(), ["/tmp/shots"]);
        let links = |d: &Doc| d.inlines().into_iter().flat_map(|i| i.spans.iter().filter_map(|s| s.link.clone())).collect::<Vec<_>>();
        assert_eq!(links(&doc), [path("/tmp/shots")], "a name is no link by itself");
        let found = doc.with_found(&|n| (n != &path("nope.txt")).then(|| match n {
            Link::Path { path: p, line } => Link::Path { path: format!("/tmp/shots/{p}"), line: *line },
            other => other.clone(),
        }));
        assert_eq!(links(&found), [path("/tmp/shots"), path("/tmp/shots/1-before.png"), path("/tmp/shots/2-after.png")]);
        assert!(found.names().is_empty());
    }

    #[test]
    fn a_name_inside_a_markdown_link_or_a_code_block_is_not_a_name() {
        assert!(parse("[a.png](b.png) и\n\n```\nx.png\n```").names().is_empty());
    }
}
