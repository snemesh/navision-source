// SPDX-License-Identifier: FSL-1.1-ALv2
// Copyright (c) 2026 Sergey Nemesh <snemesh@gmail.com>
//! The agent's Markdown as a document ([`nova_markdown`], shared with the
//! phone's file links in `nova-agentd`), and the window's parsed answers
//! kept per journal entry and length ([`Docs`]).

pub use nova_markdown::*;
use std::sync::Arc;

/// Parsed answers, per journal entry: an entry grows while the agent types,
/// so it is known by its session, seq and length. Bounded: what the
/// current pass over the chat has not used goes first
/// ([`crate::pass_cache`], #1137).
pub struct Docs {
    map: crate::pass_cache::PassCache<(u64, u64), (usize, Arc<Doc>)>,
}

impl Default for Docs {
    fn default() -> Self {
        Self { map: crate::pass_cache::PassCache::new(DOCS) }
    }
}

/// Answers kept parsed at least, before what no pass uses goes.
const DOCS: usize = 256;

impl Docs {
    /// The document of entry `seq` of `session` whose text is now `text`.
    pub fn get(&mut self, session: u64, seq: u64, text: &str) -> Arc<Doc> {
        let key = (session, seq);
        if let Some((len, doc)) = self.map.get(&key) {
            if *len == text.len() {
                return doc.clone();
            }
        }
        let doc = Arc::new(parse(text));
        self.map.insert(key, (text.len(), doc.clone()));
        doc
    }

    /// A new pass over the chat begins.
    pub fn next_pass(&mut self) {
        self.map.next_pass();
    }

    pub fn len(&self) -> usize {
        self.map.len()
    }

    pub fn is_empty(&self) -> bool {
        self.map.is_empty()
    }
}

#[cfg(test)]
mod tests {
    use super::*;

    #[test]
    fn answers_are_parsed_once_per_length_and_the_cache_is_bounded() {
        let mut docs = Docs::default();
        let a = docs.get(1, 7, "Привет");
        assert!(Arc::ptr_eq(&a, &docs.get(1, 7, "Привет")), "the same entry and length: no new parse");
        let b = docs.get(1, 7, "Привет, **мир**");
        assert!(!Arc::ptr_eq(&a, &b), "it grew: parsed again");
        assert!(!Arc::ptr_eq(&b, &docs.get(2, 7, "Привет, **мир**")), "another session's entry is another answer");
        for seq in 0..DOCS as u64 + 40 {
            // An answer a pass: the bound holds while no pass parses more.
            docs.next_pass();
            docs.get(3, seq, "x");
        }
        assert!(docs.len() <= DOCS, "{}", docs.len());
        // One pass over more answers than that keeps them all through it (#1137).
        docs.next_pass();
        let first: Vec<Arc<Doc>> = (0..DOCS as u64 * 2).map(|seq| docs.get(4, seq, "y")).collect();
        docs.next_pass();
        assert!((0..DOCS as u64 * 2).all(|seq| Arc::ptr_eq(&first[seq as usize], &docs.get(4, seq, "y"))), "the next pass parses nothing");
    }
}
