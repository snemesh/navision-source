// SPDX-License-Identifier: FSL-1.1-ALv2
// Copyright (c) 2026 Sergey Nemesh <snemesh@gmail.com>
//! What the command bar finds for a query: entries — apps, windows,
//! Settings sections, shell commands, whatever the caller lists — matched
//! by their names and other words ([`fn@score`]), typed in either keyboard
//! layout ([`layout`]), and ranked: the closer match first, then the kind
//! the caller weighs higher, the more recent, the shorter name.
//!
//! Pure: no threads and no I/O. The compositor keeps an [`Index`] on a
//! worker thread of its own and asks it per keystroke.

mod layout;
mod score;

pub use layout::switched;
use score::{fold, score, Names};

/// An index holds at most this many entries: the rest are dropped.
pub const MAX_ENTRIES: usize = 4096;
/// A match through the other layout ranks this much below the same match
/// typed as it is.
const SWITCHED: u32 = 50;

/// Something the command bar can find.
#[derive(Debug, Clone, PartialEq, Default)]
pub struct Entry {
    /// What its row shows; matched first.
    pub title: String,
    /// Other names it answers to: an English name, a generic name, keywords.
    pub words: Vec<String>,
    /// Among equal matches the higher weight comes first (windows before
    /// apps before Settings, say).
    pub weight: u8,
    /// Used lately: 0 not at all, higher the more recently.
    pub recent: u8,
    /// Its place in the list shown before anything is typed, if it has one.
    pub suggest: Option<u16>,
}

/// Entries ready to be searched.
#[derive(Debug, Clone, Default)]
pub struct Index {
    entries: Vec<(Entry, Names)>,
}

impl Index {
    /// At most [`MAX_ENTRIES`] of `entries`, in their order.
    pub fn new(entries: Vec<Entry>) -> Self {
        let entries = entries.into_iter().take(MAX_ENTRIES).map(|e| {
            let names = Names::new(&e.title, &e.words);
            (e, names)
        });
        Self { entries: entries.collect() }
    }

    pub fn len(&self) -> usize {
        self.entries.len()
    }

    pub fn is_empty(&self) -> bool {
        self.entries.is_empty()
    }

    /// The indices of at most `limit` entries for `query`, best first; for
    /// an empty query, the suggested ones in their order.
    pub fn search(&self, query: &str, limit: usize) -> Vec<usize> {
        let q = fold(query);
        if q.is_empty() {
            let mut suggested: Vec<(u16, usize)> = self.entries.iter().enumerate().filter_map(|(i, (e, _))| Some((e.suggest?, i))).collect();
            suggested.sort();
            return suggested.into_iter().take(limit).map(|(_, i)| i).collect();
        }
        let other = switched(query).map(|s| fold(&s)).filter(|s| !s.is_empty() && *s != q);
        let mut found: Vec<(u32, u8, u8, usize, usize)> = self
            .entries
            .iter()
            .enumerate()
            .filter_map(|(i, (e, names))| {
                let direct = score(names, &q);
                let through = other.as_deref().and_then(|o| score(names, o)).map(|s| s.saturating_sub(SWITCHED));
                let best = direct.max(through)?;
                Some((best, e.weight, e.recent, names.title_len(), i))
            })
            .collect();
        // Best score, heavier kind, more recent, shorter name, listed first.
        found.sort_by(|a, b| b.0.cmp(&a.0).then(b.1.cmp(&a.1)).then(b.2.cmp(&a.2)).then(a.3.cmp(&b.3)).then(a.4.cmp(&b.4)));
        found.into_iter().take(limit).map(|f| f.4).collect()
    }
}

#[cfg(test)]
mod tests {
    use super::*;

    fn entry(title: &str, words: &[&str], weight: u8) -> Entry {
        Entry { title: title.into(), words: words.iter().map(|w| w.to_string()).collect(), weight, ..Default::default() }
    }

    fn titles(index: &Index, entries: &[Entry], q: &str) -> Vec<String> {
        index.search(q, 7).into_iter().map(|i| entries[i].title.clone()).collect()
    }

    fn kit() -> Vec<Entry> {
        vec![
            Entry { suggest: Some(0), ..entry("Терминал", &["terminal", "консоль"], 2) },
            Entry { suggest: Some(1), ..entry("Файлы", &["files"], 2) },
            Entry { suggest: Some(2), ..entry("Оформление", &["appearance", "тема", "обои", "акцент"], 1) },
            entry("Сменить тему", &["тема", "theme"], 0),
            entry("Telegram", &["Телеграм", "messenger"], 2),
            entry("Мониторинг", &["monitor", "top"], 2),
        ]
    }

    #[test]
    fn nothing_typed_lists_the_suggestions_in_order() {
        let e = kit();
        assert_eq!(titles(&Index::new(e.clone()), &e, "  "), ["Терминал", "Файлы", "Оформление"]);
    }

    #[test]
    fn the_kit_s_query_finds_the_terminal_first() {
        let e = kit();
        let index = Index::new(e.clone());
        assert_eq!(titles(&index, &e, "тер")[0], "Терминал");
        assert_eq!(titles(&index, &e, "тем")[..2], ["Сменить тему", "Оформление"], "a word of the title beats a keyword");
        assert!(!titles(&index, &e, "ter").contains(&"Мониторинг".to_string()), "no noise: «moniTor» is no match for «ter»");
    }

    #[test]
    fn the_wrong_layout_still_finds_it() {
        let e = kit();
        let index = Index::new(e.clone());
        assert_eq!(titles(&index, &e, "nthv")[0], "Терминал");
        assert_eq!(titles(&index, &e, "ашду")[0], "Файлы");
        assert_eq!(titles(&index, &e, "телеграм")[0], "Telegram");
    }

    #[test]
    fn equal_matches_go_by_weight_then_recency() {
        let mut e = vec![entry("Терминал", &[], 1), entry("Терминал", &[], 2), entry("Терминал", &[], 2)];
        e[2].recent = 5;
        assert_eq!(Index::new(e).search("тер", 3), [2, 1, 0]);
    }

    #[test]
    fn results_and_entries_are_bounded() {
        let many: Vec<Entry> = (0..MAX_ENTRIES + 10).map(|i| entry(&format!("Окно {i}"), &[], 0)).collect();
        let index = Index::new(many);
        assert_eq!(index.len(), MAX_ENTRIES);
        assert_eq!(index.search("окно", 7).len(), 7);
        assert!(index.search("zzz", 7).is_empty());
    }
}
