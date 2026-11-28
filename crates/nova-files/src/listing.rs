// SPDX-License-Identifier: FSL-1.1-ALv2
// Copyright (c) 2026 Sergey Nemesh <snemesh@gmail.com>
//! A folder as read: its items with their folded names, and the order
//! they are shown in by default.
//!
//! Items are only ever appended: an item keeps its index for as long as
//! the listing lives, so a selection or a cursor held as an index stays on
//! the same item while batches of a big folder come in. The natural order
//! (folders first, names in natural order, see [`crate::name`]) is a
//! separate permutation that each batch merges its items into by the
//! positions the reader worked out for them, with no comparison on the
//! window's thread. When a folder is read again, [`remap`] tells which old
//! item is which new one.

use crate::{entry::Entry, name, par};
use std::{cmp::Ordering, collections::HashMap, path::PathBuf, sync::OnceLock};

/// An index that points nowhere (an item that went away).
pub const NONE: u32 = u32::MAX;

/// An item with what its order and the search need, made once when read.
#[derive(Debug, Clone, PartialEq)]
pub struct Keyed {
    pub entry: Entry,
    /// The folded name, None when it is the name itself.
    fold: Option<Box<str>>,
    /// The first 8 bytes of the extension, for sorting by type without
    /// reaching for the name ([`crate::sort`]).
    ext8: u64,
}

impl Keyed {
    pub fn new(entry: Entry) -> Self {
        let fold = match name::fold(&entry.name) {
            std::borrow::Cow::Owned(f) => Some(f.into_boxed_str()),
            std::borrow::Cow::Borrowed(_) => None,
        };
        Keyed::with(entry, fold)
    }

    fn with(entry: Entry, fold: Option<Box<str>>) -> Self {
        let mut k = Keyed { entry, fold, ext8: 0 };
        k.ext8 = prefix(k.ext());
        k
    }

    /// The first 8 bytes of the extension, big-endian: orders as the
    /// extensions do up to that length.
    pub fn ext8(&self) -> u64 {
        self.ext8
    }

    /// Lower case, «ё» as «е»: what the search and the order look at.
    pub fn fold(&self) -> &str {
        self.fold.as_deref().unwrap_or(&self.entry.name)
    }

    /// Lower-case extension, "" for folders and names without one.
    pub fn ext(&self) -> &str {
        if self.entry.is_dir() { "" } else { name::ext(self.fold()) }
    }

    fn key(&self) -> (bool, &str, &str) {
        (self.entry.is_dir(), self.fold(), &self.entry.name)
    }

    /// Bytes this item keeps on the heap besides itself.
    #[cfg(test)]
    pub fn heap(&self) -> usize {
        self.entry.name.capacity() + self.entry.path.capacity() + self.fold.as_ref().map_or(0, |f| f.len())
    }
}

/// Listing order of two items. Names that are not UTF-8 are shown with
/// U+FFFD in place of what cannot be read, so two of them may look the
/// same: their paths (the bytes on disk) tell them apart.
pub fn order(a: &Keyed, b: &Keyed) -> Ordering {
    name::order(a.key(), b.key()).then_with(|| a.entry.path.as_os_str().cmp(b.entry.path.as_os_str()))
}

/// A folder's items and their default order.
#[derive(Debug, Clone, Default)]
pub struct Listing {
    items: Vec<Keyed>,
    /// Indices of `items` in the default order.
    order: Vec<u32>,
    /// The default order is the natural one (a folder); special places
    /// (Недавние, Корзина) keep the order they were made in.
    natural: bool,
    /// Items with a leading dot.
    hidden: usize,
    /// Each item's place in the natural order, made when a view first
    /// sorts by something else.
    ranks: OnceLock<Ranks>,
}

#[derive(Debug, Clone)]
struct Ranks {
    /// Per item: its place in the natural order.
    rank: Vec<u32>,
    /// The items in natural order, when that is not `order`.
    by_rank: Option<Vec<u32>>,
}

/// What a batch of a big folder adds.
#[derive(Debug, Default)]
pub struct Part {
    /// Items sent before this batch: it fits only a listing that long.
    pub base: usize,
    /// The new items, in listing order.
    pub items: Vec<Keyed>,
    /// Where each new item goes in the natural order of the listing with
    /// them, ascending.
    pub at: Vec<u32>,
}

impl Listing {
    /// A folder's items, sorted here (on the worker that read them).
    pub fn sorted(entries: Vec<Entry>) -> Self {
        let items = par_keyed(entries);
        let mut by: Vec<u32> = (0..items.len() as u32).collect();
        par::sort_by(&mut by, |&a, &b| order(&items[a as usize], &items[b as usize]));
        // Laid out in that order, so the search and the sorts walk memory
        // front to back.
        let mut slots: Vec<Option<Keyed>> = items.into_iter().map(Some).collect();
        let items: Vec<Keyed> = by.iter().filter_map(|&i| slots[i as usize].take()).collect();
        let order = (0..items.len() as u32).collect();
        Listing { hidden: hidden(&items), items, order, natural: true, ranks: OnceLock::new() }
    }

    /// Items in the order given (special places).
    pub fn given(entries: Vec<Entry>) -> Self {
        let items: Vec<Keyed> = entries.into_iter().map(Keyed::new).collect();
        let order = (0..items.len() as u32).collect();
        Listing { hidden: hidden(&items), items, order, natural: false, ranks: OnceLock::new() }
    }

    /// How many items have a leading dot.
    pub fn hidden(&self) -> usize {
        self.hidden
    }

    /// Per item, its place in the natural order; and the items in that
    /// order. Made once per listing.
    pub fn ranks(&self) -> (&[u32], &[u32]) {
        let r = self.ranks.get_or_init(|| {
            let by_rank = (!self.natural).then(|| {
                let mut v: Vec<u32> = (0..self.items.len() as u32).collect();
                v.sort_unstable_by(|&a, &b| order(self.get(a), self.get(b)));
                v
            });
            let natural = by_rank.as_deref().unwrap_or(&self.order);
            let mut rank = vec![0; self.items.len()];
            for (r, &i) in natural.iter().enumerate() {
                rank[i as usize] = r as u32;
            }
            Ranks { rank, by_rank }
        });
        (&r.rank, r.by_rank.as_deref().unwrap_or(&self.order))
    }

    pub fn len(&self) -> usize {
        self.items.len()
    }

    pub fn is_empty(&self) -> bool {
        self.items.is_empty()
    }

    pub fn get(&self, i: u32) -> &Keyed {
        &self.items[i as usize]
    }

    /// Item indices in the default order.
    pub fn order(&self) -> &[u32] {
        &self.order
    }

    pub fn is_natural(&self) -> bool {
        self.natural
    }

    /// Every item, by index.
    pub fn items(&self) -> &[Keyed] {
        &self.items
    }

    /// The items again, for a listing made elsewhere (tests, the worker).
    pub fn into_entries(self) -> Vec<Entry> {
        let mut items: Vec<Option<Keyed>> = self.items.into_iter().map(Some).collect();
        self.order.iter().filter_map(|&i| items[i as usize].take()).map(|k| k.entry).collect()
    }

    /// Take a batch in. False when it does not follow what came before
    /// (then nothing changes).
    pub fn add(&mut self, part: Part) -> bool {
        if part.base != self.items.len() || part.items.len() != part.at.len() || !self.natural && !self.items.is_empty() {
            return false;
        }
        self.natural = true;
        let total = self.order.len() + part.at.len();
        if part.at.last().is_some_and(|&p| p as usize >= total) {
            return false;
        }
        let first_new = self.items.len() as u32;
        let mut order = Vec::with_capacity(total);
        let mut old = self.order.iter().copied();
        let mut new = part.at.iter().copied().enumerate().peekable();
        for pos in 0..total as u32 {
            match new.peek() {
                Some(&(k, p)) if p == pos => {
                    order.push(first_new + k as u32);
                    new.next();
                }
                _ => order.extend(old.next()),
            }
        }
        if order.len() != total {
            return false;
        }
        self.order = order;
        self.hidden += hidden(&part.items);
        self.items.extend(part.items);
        self.ranks = OnceLock::new();
        true
    }
}

fn prefix(ext: &str) -> u64 {
    let mut b = [0u8; 8];
    let n = ext.len().min(8);
    b[..n].copy_from_slice(&ext.as_bytes()[..n]);
    u64::from_be_bytes(b)
}

fn hidden(items: &[Keyed]) -> usize {
    items.iter().filter(|k| k.entry.hidden).count()
}

/// A [`Remap`] with the listing it was made from: it fits only that one.
pub type RemapOf = (std::sync::Arc<Listing>, Remap);

/// How the items of a listing read before map onto the one read now.
#[derive(Debug, Default)]
pub struct Remap {
    /// Per old item: its index now, or [`NONE`] when it went away.
    pub to: Vec<u32>,
    /// New items, and items whose details changed (size, date…): their
    /// place in a sorted view must be found again.
    pub fresh: Vec<u32>,
}

/// Which item of `old` is which of `new`. Two folders are walked side by
/// side in their natural order (linear, no hashing); special places are
/// matched by path.
pub fn remap(old: &Listing, new: &Listing) -> Remap {
    let mut to = vec![NONE; old.len()];
    let mut fresh = Vec::new();
    if old.is_empty() || new.is_empty() {
        fresh.extend(0..new.len() as u32);
    } else if old.natural && new.natural {
        let (mut a, mut b) = (old.order.iter().copied().peekable(), new.order.iter().copied().peekable());
        loop {
            match (a.peek(), b.peek()) {
                (Some(&i), Some(&j)) => match order(old.get(i), new.get(j)) {
                    Ordering::Equal => {
                        to[i as usize] = j;
                        if old.get(i).entry != new.get(j).entry {
                            fresh.push(j);
                        }
                        a.next();
                        b.next();
                    }
                    Ordering::Less => {
                        a.next();
                    }
                    Ordering::Greater => {
                        fresh.push(j);
                        b.next();
                    }
                },
                (None, Some(&j)) => {
                    fresh.push(j);
                    b.next();
                }
                _ => break,
            }
        }
    } else {
        let by_path: HashMap<&PathBuf, u32> = new.items.iter().enumerate().map(|(j, k)| (&k.entry.path, j as u32)).collect();
        let mut seen = vec![false; new.len()];
        for (i, k) in old.items.iter().enumerate() {
            if let Some(&j) = by_path.get(&k.entry.path) {
                to[i] = j;
                seen[j as usize] = true;
                if k.entry != new.get(j).entry {
                    fresh.push(j);
                }
            }
        }
        fresh.extend((0..new.len() as u32).filter(|&j| !seen[j as usize]));
    }
    Remap { to, fresh }
}

/// The reader's side of a big folder: the keys of what was sent so far,
/// in natural order, to tell each new batch where its items go. Keys
/// only (no paths, sizes or dates): the items themselves went out.
#[derive(Default)]
pub struct Merger {
    keys: Vec<Sent>,
}

/// What the merger keeps of an item sent.
struct Sent {
    dir: bool,
    name: Box<str>,
    fold: Option<Box<str>>,
    /// The name's bytes, when they are not UTF-8 (they then break ties).
    raw: Option<Box<[u8]>>,
}

impl Sent {
    fn of(k: &Keyed) -> Sent {
        let raw = k.entry.path.file_name().map(|n| n.as_encoded_bytes()).filter(|b| std::str::from_utf8(b).is_err()).map(Box::from);
        Sent { dir: k.entry.is_dir(), name: k.entry.name.clone().into_boxed_str(), fold: k.fold.clone(), raw }
    }

    fn bytes(&self) -> &[u8] {
        self.raw.as_deref().unwrap_or(self.name.as_bytes())
    }

    /// [`order`] of this and `k`.
    fn cmp(&self, k: &Keyed) -> Ordering {
        let theirs = k.entry.path.file_name().map_or(&[][..], |n| n.as_encoded_bytes());
        name::order((self.dir, self.fold.as_deref().unwrap_or(&self.name), &self.name), k.key()).then_with(|| self.bytes().cmp(theirs))
    }
}

impl Merger {
    /// The batch `entries` as a [`Part`] of what was sent so far.
    pub fn part(&mut self, entries: Vec<Entry>) -> Part {
        let base = self.keys.len();
        let mut items = par_keyed(entries);
        items.sort_unstable_by(order);
        // Where each goes: a binary search among the keys sent before
        // (k log n comparisons), then one pass that moves them over.
        let before: Vec<usize> = par::map(&(0..items.len() as u32).collect::<Vec<_>>(), |k| {
            self.keys.partition_point(|o| o.cmp(&items[k as usize]) == Ordering::Less)
        });
        let old = std::mem::take(&mut self.keys);
        let mut keys = Vec::with_capacity(old.len() + items.len());
        let mut at = Vec::with_capacity(items.len());
        let mut old = old.into_iter();
        let mut taken = 0;
        for (k, &b) in items.iter().zip(&before) {
            keys.extend(old.by_ref().take(b - taken));
            taken = b;
            at.push(keys.len() as u32);
            keys.push(Sent::of(k));
        }
        keys.extend(old);
        self.keys = keys;
        Part { base, items, at }
    }
}

/// Folded names made on several cores for a big batch.
fn par_keyed(entries: Vec<Entry>) -> Vec<Keyed> {
    if entries.len() < 32_768 {
        return entries.into_iter().map(Keyed::new).collect();
    }
    let folds = par::map(&(0..entries.len() as u32).collect::<Vec<_>>(), |i| match name::fold(&entries[i as usize].name) {
        std::borrow::Cow::Owned(f) => Some(f.into_boxed_str()),
        std::borrow::Cow::Borrowed(_) => None,
    });
    entries.into_iter().zip(folds).map(|(entry, fold)| Keyed::with(entry, fold)).collect()
}

#[cfg(test)]
pub(crate) mod tests {
    use super::*;
    use crate::Kind;

    pub(crate) fn file(name: &str) -> Entry {
        Entry { name: name.into(), path: PathBuf::from("/d").join(name), kind: Kind::File, size: 0, created: None, modified: None, hidden: name.starts_with('.'), symlink: false, executable: false, tags: Vec::new() }
    }

    fn names(l: &Listing) -> Vec<&str> {
        l.order().iter().map(|&i| l.get(i).entry.name.as_str()).collect()
    }

    #[test]
    fn batches_merge_by_the_positions_the_reader_found_and_keep_indices() {
        let mut m = Merger::default();
        let mut l = Listing::default();
        assert!(l.add(m.part(vec![file("file10"), file("b"), file("file2")])));
        assert_eq!(names(&l), ["b", "file2", "file10"]);
        let b = l.order()[0];
        let mut dir = file("zeta");
        dir.kind = Kind::Dir;
        assert!(l.add(m.part(vec![file("a"), dir, file("file3"), file("c")])));
        assert_eq!(names(&l), ["zeta", "a", "b", "c", "file2", "file3", "file10"], "folders first, natural order");
        assert_eq!(l.get(b).entry.name, "b", "an item keeps its index");
        assert!(!l.add(Part { base: 3, ..Default::default() }), "a batch out of turn is refused");
        let zeta = Entry { kind: Kind::Dir, ..file("zeta") };
        let whole = Listing::sorted(vec![file("c"), file("file2"), file("a"), file("b"), file("file10"), file("file3"), zeta]);
        assert_eq!(names(&whole), names(&l), "as a listing read in one piece");
    }

    #[test]
    fn names_that_are_not_utf8_stay_apart() {
        use std::os::unix::ffi::OsStrExt;
        let d = std::env::temp_dir().join(format!("nova-listing-bytes-{}", std::process::id()));
        let _ = std::fs::remove_dir_all(&d);
        std::fs::create_dir_all(&d).unwrap();
        for name in [&b"caf\xe9.txt"[..], b"caf\xff.txt", b"cafe.txt"] {
            std::fs::write(d.join(std::ffi::OsStr::from_bytes(name)), "").unwrap();
        }
        let old = crate::ops::listing(&d).unwrap();
        assert_eq!(old.len(), 3);
        let new = crate::ops::listing(&d).unwrap();
        let r = remap(&old, &new);
        assert!(r.fresh.is_empty() && !r.to.contains(&NONE), "each item is found as itself: {r:?}");
        let mut seen: Vec<u32> = r.to.clone();
        seen.sort_unstable();
        seen.dedup();
        assert_eq!(seen.len(), 3, "and never as another that looks the same");
        std::fs::remove_dir_all(d).unwrap();
    }

    #[test]
    fn a_folder_read_again_maps_its_items_and_finds_what_is_new() {
        let old = Listing::sorted(vec![file("a"), file("b"), file("c")]);
        let mut grown = file("c");
        grown.size = 10;
        let new = Listing::sorted(vec![file("0"), file("a"), grown, file("d")]);
        let r = remap(&old, &new);
        assert_eq!(r.to, [1, NONE, 2], "a moved down, b went away, c stayed");
        assert_eq!(r.fresh, [0, 2, 3], "0 and d are new, c changed");
        let virt = remap(&Listing::given(vec![file("x"), file("y")]), &Listing::given(vec![file("y")]));
        assert_eq!((virt.to, virt.fresh), (vec![NONE, 0], vec![]));
    }
}
