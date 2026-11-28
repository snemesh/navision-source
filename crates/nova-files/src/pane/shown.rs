// SPDX-License-Identifier: FSL-1.1-ALv2
// Copyright (c) 2026 Sergey Nemesh <snemesh@gmail.com>
//! Which items of a listing a pane shows, and in what order: the search,
//! hidden files, what a picker lets through, and the order picked.
//!
//! Pure and quick on huge folders: the search matches the folded names
//! made when the folder was read (no allocation per item); a letter added
//! to the search narrows the items shown already instead of looking at the
//! whole folder; an order other than the natural one sorts packed integer
//! keys on several cores (`par`); and when a folder changes, only its new
//! and changed items are sorted and merged into the order on screen.

use crate::{
    listing::{Listing, NONE},
    name, par,
    only::Only,
    sort::{Sort, SortBy},
};
use std::{cmp::Ordering, path::PathBuf};

/// What decides the items shown.
#[derive(Debug, Clone, Default, PartialEq)]
pub(crate) struct Query {
    /// The search, folded as names are.
    pub needle: String,
    pub hidden: bool,
    /// One explicitly requested hidden file, by index in this listing.
    pub hidden_file: Option<u32>,
    pub only: Only,
    /// `only`'s patterns, compiled once.
    globs: Vec<Vec<char>>,
    pub sort: Sort,
    /// The standard folders among the items, by path, with their labels
    /// folded: «Документы» finds `~/Documents`, as the window shows it.
    labels: Vec<(PathBuf, String)>,
}

impl Query {
    pub fn new(filter: &str, hidden: bool, only: &Only, sort: Sort) -> Self {
        let globs = only.globs.iter().map(|g| crate::only::compile(g)).collect();
        Query { needle: name::fold(filter).into_owned(), hidden, hidden_file: None, only: only.clone(), globs, sort, labels: Vec::new() }
    }

    /// The search also finds these folders by their labels (path, label).
    pub fn with_labels<'a>(mut self, labels: impl IntoIterator<Item = (&'a PathBuf, &'a str)>) -> Self {
        self.labels = labels.into_iter().map(|(p, l)| (p.clone(), name::fold(l).into_owned())).collect();
        self
    }

    /// Every item this shows is shown by `wider` too, in the same order:
    /// a letter or more was added to the search.
    pub fn narrows(&self, wider: &Query) -> bool {
        let same = self.hidden == wider.hidden && self.hidden_file == wider.hidden_file
            && self.only == wider.only && self.sort == wider.sort && self.labels == wider.labels;
        same && self.needle.contains(wider.needle.as_str())
    }

    /// The item's name or its label holds the search.
    fn found(&self, k: &crate::listing::Keyed) -> bool {
        let needle = self.needle.as_str();
        let labelled = || k.entry.is_dir() && self.labels.iter().any(|(p, l)| *p == k.entry.path && l.contains(needle));
        needle.is_empty() || k.fold().contains(needle) || labelled()
    }

    fn passes(&self, l: &Listing, i: u32) -> bool {
        let k = l.get(i);
        let let_through = k.entry.is_dir() || !self.only.folders && (self.globs.is_empty() || self.globs.iter().any(|g| crate::only::matches(g, k.fold())));
        (self.hidden || !k.entry.hidden || self.hidden_file == Some(i)) && self.found(k) && let_through
    }
}

/// The items `q` shows, in its order.
pub(crate) fn make(l: &Listing, q: &Query) -> Vec<u32> {
    let mut v = par::filter(l.order(), |i| q.passes(l, i));
    order(l, q.sort, &mut v);
    v
}

/// The items `q` shows out of `shown`, made for a query `q` narrows.
pub(crate) fn narrow(l: &Listing, q: &Query, shown: &[u32]) -> Vec<u32> {
    par::filter(shown, |i| q.passes(l, i))
}

/// `kept` (items shown already, still in `q`'s order) with the items of
/// `fresh` that `q` shows put in their places.
pub(crate) fn merged(l: &Listing, q: &Query, kept: Vec<u32>, fresh: &[u32]) -> Vec<u32> {
    // The natural order is the listing's own: filtering it is as quick as
    // a merge and needs no comparison.
    if q.sort.is_natural() || q.sort.by == SortBy::Name && l.is_natural() {
        return make(l, q);
    }
    let mut add = par::filter(fresh, |i| q.passes(l, i));
    if add.is_empty() {
        return kept;
    }
    order(l, q.sort, &mut add);
    let (rank, _) = l.ranks();
    let cmp = |a: u32, b: u32| q.sort.cmp(l.get(a), rank[a as usize], l.get(b), rank[b as usize]);
    let mut out = Vec::with_capacity(kept.len() + add.len());
    let mut rest = &kept[..];
    for a in add {
        let n = rest.partition_point(|&k| cmp(k, a) == Ordering::Less);
        out.extend_from_slice(&rest[..n]);
        out.push(a);
        rest = &rest[n..];
    }
    out.extend_from_slice(rest);
    out
}

/// Put `v` (in the listing's order) in `sort`'s order.
fn order(l: &Listing, sort: Sort, v: &mut [u32]) {
    if sort.is_natural() {
        return;
    }
    if sort.by == SortBy::Name && l.is_natural() {
        // Names down: folders, then files, each run backwards.
        let dirs = v.partition_point(|&i| l.get(i).entry.is_dir());
        v[..dirs].reverse();
        v[dirs..].reverse();
        return;
    }
    let (rank, by_rank) = l.ranks();
    let mut keys = par::map(v, |i| sort.packed(l.get(i), rank[i as usize]));
    par::sort(&mut keys);
    for (slot, k) in v.iter_mut().zip(&keys) {
        *slot = by_rank[*k as u32 as usize];
    }
    if sort.by == SortBy::Kind {
        // Extensions longer than the 8 bytes a key holds: the runs that
        // share those 8 bytes are sorted again exactly.
        let mut start = 0;
        while start < keys.len() {
            let head = keys[start] >> 32;
            let end = start + keys[start..].partition_point(|k| k >> 32 == head);
            // The prefix's last byte set: the extension is 8 bytes or more
            // (the key holds it inverted when sorting down).
            let prefix = (keys[start] >> 32) as u64;
            let prefix = if sort.down { !prefix } else { prefix };
            if end - start > 1 && prefix & 0xff != 0 && v[start..end].iter().any(|&i| l.get(i).ext().len() > 8) {
                v[start..end].sort_by(|&a, &b| sort.cmp(l.get(a), rank[a as usize], l.get(b), rank[b as usize]));
            }
            start = end;
        }
    }
}

/// Per item, its place among `shown` ([`NONE`] when not shown).
pub(crate) fn places(items: usize, shown: &[u32]) -> Vec<u32> {
    let mut at = vec![NONE; items];
    for (p, &i) in shown.iter().enumerate() {
        at[i as usize] = p as u32;
    }
    at
}

#[cfg(test)]
mod tests {
    use super::*;
    use crate::{listing::tests::file, Entry};

    fn names(l: &Listing, v: &[u32]) -> Vec<String> {
        v.iter().map(|&i| l.get(i).entry.name.clone()).collect()
    }

    fn sized(name: &str, size: u64) -> Entry {
        Entry { size, ..file(name) }
    }

    #[test]
    fn a_longer_search_narrows_what_is_shown() {
        let l = Listing::sorted(vec![file("IMG_1.jpg"), file("img_12.JPG"), file("Ёлка.png"), file(".hidden_img")]);
        let q = Query::new("IMG", false, &Only::default(), Sort::default());
        let shown = make(&l, &q);
        assert_eq!(names(&l, &shown), ["IMG_1.jpg", "img_12.JPG"], "any case, no hidden files");
        let q2 = Query::new("img_12", false, &Only::default(), Sort::default());
        assert!(q2.narrows(&q) && !q.narrows(&q2));
        assert_eq!(narrow(&l, &q2, &shown), make(&l, &q2));
        assert_eq!(names(&l, &make(&l, &Query::new("ел", false, &Only::default(), Sort::default()))), ["Ёлка.png"], "ё found as е");
    }

    #[test]
    fn a_standard_folder_is_found_by_its_label_too() {
        let dir = |name: &str| Entry { kind: crate::entry::Kind::Dir, ..file(name) };
        let l = Listing::sorted(vec![dir("Documents"), dir("Downloads"), file("документы.txt")]);
        let docs = PathBuf::from("/d/Documents");
        let q = |s: &str| Query::new(s, false, &Only::default(), Sort::default()).with_labels([(&docs, "Документы")]);
        assert_eq!(names(&l, &make(&l, &q("Документы"))), ["Documents", "документы.txt"], "the label as on screen");
        assert_eq!(names(&l, &make(&l, &q("докум"))), ["Documents", "документы.txt"], "any case, a part");
        assert_eq!(names(&l, &make(&l, &q("Documents"))), ["Documents"], "the name on disk still");
        assert_eq!(names(&l, &make(&l, &Query::new("Документы", false, &Only::default(), Sort::default()))), ["документы.txt"]);
        assert!(!q("докумен").narrows(&Query::new("докум", false, &Only::default(), Sort::default())), "other labels: not narrower");
    }

    #[test]
    fn long_extensions_and_every_order_match_the_exact_comparison() {
        let l = Listing::sorted(vec![file("a.longextension2"), file("b.longextension1"), file("c.md"), file("d"), sized("e.md", 5)]);
        for by in SortBy::ALL {
            for down in [false, true] {
                let sort = Sort { by, down };
                let (rank, _) = l.ranks();
                let mut want: Vec<u32> = l.order().to_vec();
                want.sort_by(|&a, &b| sort.cmp(l.get(a), rank[a as usize], l.get(b), rank[b as usize]));
                if sort.is_natural() {
                    want = l.order().to_vec();
                }
                assert_eq!(make(&l, &Query { sort, ..Default::default() }), want, "{sort:?}");
            }
        }
    }

    #[test]
    fn new_items_are_merged_into_a_sorted_view() {
        let mut l = Listing::default();
        let mut m = crate::listing::Merger::default();
        assert!(l.add(m.part(vec![sized("a", 5), sized("b", 1), sized("c", 9)])));
        let q = Query { sort: Sort { by: SortBy::Size, down: true }, ..Default::default() };
        let shown = make(&l, &q);
        assert_eq!(names(&l, &shown), ["c", "a", "b"]);
        assert!(l.add(m.part(vec![sized("d", 6), sized("e", 0)])));
        let all = merged(&l, &q, shown, &[3, 4]);
        assert_eq!(all, make(&l, &q));
        assert_eq!(names(&l, &all), ["c", "d", "a", "b", "e"]);
        assert_eq!(places(5, &all), [2, 3, 0, 1, 4]);
    }
}
