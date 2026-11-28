// SPDX-License-Identifier: FSL-1.1-ALv2
// Copyright (c) 2026 Sergey Nemesh <snemesh@gmail.com>
//! The order a pane shows its items in: by name, date, size or type, up or
//! down, folders always first (Finder's «Папки сверху», Windows' default).
//!
//! Pure: it orders entries already read, never the disk.

use crate::listing::Keyed;
use std::{cmp::Ordering, time::SystemTime};

/// What the items are ordered by.
#[derive(Debug, Clone, Copy, PartialEq, Eq, Default)]
pub enum SortBy {
    #[default]
    Name,
    Modified,
    Created,
    Size,
    Kind,
}

impl SortBy {
    pub const ALL: [SortBy; 5] = [SortBy::Name, SortBy::Modified, SortBy::Created, SortBy::Size, SortBy::Kind];

    /// Ascending by default for names and types; newest and largest first
    /// for dates and sizes, as both Finder and Explorer start them.
    pub fn starts_down(self) -> bool {
        matches!(self, SortBy::Modified | SortBy::Created | SortBy::Size)
    }
}

/// An order chosen by the user.
#[derive(Debug, Clone, Copy, PartialEq, Eq, Default)]
pub struct Sort {
    pub by: SortBy,
    pub down: bool,
}

impl Sort {
    /// A click on the column `by`: the same column flips its direction,
    /// another starts in its own.
    pub fn clicked(self, by: SortBy) -> Sort {
        if self.by == by {
            Sort { by, down: !self.down }
        } else {
            Sort { by, down: by.starts_down() }
        }
    }

    /// The order listings already come in (natural names, folders first):
    /// nothing to sort.
    pub fn is_natural(self) -> bool {
        self == Sort::default()
    }

    /// Where an item goes in this order, packed in one number so a
    /// million of them sort as integers: folders first, then what the
    /// order is by (up or down), then `rank` (the item's place in the
    /// natural order: ties by name from A to Z, whatever the direction).
    /// By type only the first 8 bytes of the extension fit: [`Sort::cmp`]
    /// settles longer ones.
    pub(crate) fn packed(self, k: &Keyed, rank: u32) -> u128 {
        let e = &k.entry;
        let by = match self.by {
            SortBy::Name => rank as u64,
            SortBy::Modified => when(e.modified),
            SortBy::Created => when(e.created),
            // Folders have no size of their own here: they keep name order.
            SortBy::Size => e.size,
            SortBy::Kind => k.ext8(),
        };
        let by = if self.down { !by } else { by };
        ((!e.is_dir() as u128) << 127) | (by as u128) << 32 | rank as u128
    }

    /// Two items in this order, exactly (`ra`, `rb`: their ranks).
    pub(crate) fn cmp(self, a: &Keyed, ra: u32, b: &Keyed, rb: u32) -> Ordering {
        let folders = b.entry.is_dir().cmp(&a.entry.is_dir());
        if folders != Ordering::Equal {
            return folders;
        }
        let by = match self.by {
            SortBy::Name => ra.cmp(&rb),
            SortBy::Modified => a.entry.modified.cmp(&b.entry.modified),
            SortBy::Created => a.entry.created.cmp(&b.entry.created),
            SortBy::Size => a.entry.size.cmp(&b.entry.size),
            SortBy::Kind => a.ext().cmp(b.ext()),
        };
        let by = if self.down { by.reverse() } else { by };
        by.then(ra.cmp(&rb))
    }
}

/// A date as a number that orders as the dates do; no date first.
fn when(t: Option<SystemTime>) -> u64 {
    const MID: u128 = 1 << 63;
    let Some(t) = t else { return 0 };
    let n = match t.duration_since(SystemTime::UNIX_EPOCH) {
        Ok(d) => MID + d.as_nanos().min(MID - 1),
        Err(e) => MID - e.duration().as_nanos().min(MID - 1),
    };
    n as u64
}

#[cfg(test)]
mod tests {
    use super::*;
    use crate::{Entry, Kind};
    use std::{path::PathBuf, time::{Duration, SystemTime}};

    fn e(name: &str, dir: bool, size: u64, age: u64) -> Entry {
        Entry {
            name: name.into(),
            path: PathBuf::from("/x").join(name),
            kind: if dir { Kind::Dir } else { Kind::File },
            size,
            created: Some(SystemTime::UNIX_EPOCH + Duration::from_secs(age)),
            modified: Some(SystemTime::UNIX_EPOCH + Duration::from_secs(1_000_000 - age)),
            hidden: false,
            symlink: false,
            executable: false,
            tags: Vec::new(),
        }
    }

    fn sorted(sort: Sort, v: Vec<Entry>) -> Vec<String> {
        let l = crate::listing::Listing::sorted(v);
        let (rank, _) = l.ranks();
        let mut by_packed: Vec<u32> = l.order().to_vec();
        by_packed.sort_by_key(|&i| sort.packed(l.get(i), rank[i as usize]));
        let mut by_cmp: Vec<u32> = l.order().to_vec();
        by_cmp.sort_by(|&a, &b| sort.cmp(l.get(a), rank[a as usize], l.get(b), rank[b as usize]));
        assert_eq!(by_packed, by_cmp, "{sort:?}: the packed order is the exact one");
        by_cmp.into_iter().map(|i| l.get(i).entry.name.clone()).collect()
    }

    fn items() -> Vec<Entry> {
        vec![e("b.txt", false, 10, 5), e("zeta", true, 0, 1), e("a.png", false, 300, 50), e("file10.md", false, 20, 2), e("file2.md", false, 1, 9), e("alpha", true, 0, 3)]
    }

    #[test]
    fn folders_stay_first_in_every_order() {
        assert_eq!(sorted(Sort::default(), items()), ["alpha", "zeta", "a.png", "b.txt", "file2.md", "file10.md"]);
        let down = Sort { by: SortBy::Name, down: true };
        assert_eq!(sorted(down, items()), ["zeta", "alpha", "file10.md", "file2.md", "b.txt", "a.png"]);
        let big = Sort::default().clicked(SortBy::Size);
        assert!(big.down, "sizes start with the largest");
        assert_eq!(sorted(big, items()), ["alpha", "zeta", "a.png", "file10.md", "b.txt", "file2.md"], "folders, sizeless here, by name");
        let new = Sort::default().clicked(SortBy::Modified);
        assert_eq!(sorted(new, items()), ["zeta", "alpha", "file10.md", "b.txt", "file2.md", "a.png"]);
        let created = Sort::default().clicked(SortBy::Created);
        assert_eq!(sorted(created, items()), ["alpha", "zeta", "a.png", "file2.md", "b.txt", "file10.md"]);
        let kind = Sort::default().clicked(SortBy::Kind);
        assert_eq!(sorted(kind, items()), ["alpha", "zeta", "file2.md", "file10.md", "a.png", "b.txt"]);
    }

    #[test]
    fn a_second_click_flips_the_direction() {
        let s = Sort::default();
        assert!(s.is_natural());
        let s = s.clicked(SortBy::Name);
        assert!(s.down && !s.is_natural());
        assert!(s.clicked(SortBy::Name).is_natural());
        assert_eq!(s.clicked(SortBy::Kind), Sort { by: SortBy::Kind, down: false });
    }
}
