// SPDX-License-Identifier: FSL-1.1-ALv2
// Copyright (c) 2026 Sergey Nemesh <snemesh@gmail.com>
//! Ids of an app's plates and shadows that stay the same from frame to
//! frame. The renderer keeps what it drew under an id and draws it anew
//! only when the prim under that id changes, so an id must say what the
//! element is, not where it falls in the frame's order.

use crate::Prim;
use std::collections::HashMap;
use std::hash::{DefaultHasher, Hash, Hasher};

/// Names an app's prims for one frame: `prefix-tag-n`, where `n` counts
/// only the earlier prims of the same tag. A prim that comes and goes (a
/// hover tint, a selection, a toast) leaves every other id as it was.
/// Inside a list, [`Ids::item`] keys the tags by the item drawn
/// (`prefix-tag@item-n`), so scrolling or a row lit above leaves the other
/// rows' ids alone too. Tags must not hold `@`.
#[derive(Debug)]
pub struct Ids {
    prefix: &'static str,
    item: Option<u64>,
    /// How many of each tag (by its hash) and item were named so far.
    seen: HashMap<(u64, Option<u64>), u32>,
}

impl Ids {
    pub fn new(prefix: &'static str) -> Self {
        Self { prefix, item: None, seen: HashMap::new() }
    }

    /// The next id of `tag`. Two tags with one hash share a count, and
    /// their ids still differ by the tag itself.
    pub fn id(&mut self, tag: &str) -> String {
        debug_assert!(!tag.contains('@'), "a tag with @ could pass for an item: {tag}");
        let n = self.seen.entry((Self::key(&tag), self.item)).or_insert(0);
        let k = *n;
        *n += 1;
        match self.item {
            Some(item) => format!("{}-{tag}@{item:x}-{k}", self.prefix),
            None => format!("{}-{tag}-{k}", self.prefix),
        }
    }

    /// From now on tags are keyed by `item` (a row's path or index; `None`:
    /// by nothing). Returns the item before, to put back after the row.
    pub fn item(&mut self, item: Option<u64>) -> Option<u64> {
        std::mem::replace(&mut self.item, item)
    }

    /// An item's key from anything that names it (a path, an index).
    pub fn key(of: &impl Hash) -> u64 {
        let mut h = DefaultHasher::new();
        of.hash(&mut h);
        h.finish()
    }
}

/// The ids of `before`'s plates, shadows, glass backdrops and wallpapers
/// that `after` lacks or holds for something else: what the renderer
/// draws anew going from one frame to the next. When `after` only adds a
/// prim to `before`, there are none.
pub fn churn(before: &[Prim], after: &[Prim]) -> Vec<String> {
    let now: HashMap<&str, &Prim> = after.iter().filter_map(|p| id_of(p).map(|id| (id, p))).collect();
    before.iter().filter_map(|p| id_of(p).filter(|id| now.get(id) != Some(&p)).map(str::to_owned)).collect()
}

fn id_of(p: &Prim) -> Option<&str> {
    match p {
        Prim::Plate { id, .. } | Prim::Shadow { id, .. } | Prim::Backdrop { id, .. } | Prim::Wallpaper { id, .. } => Some(id),
        _ => None,
    }
}

#[cfg(test)]
mod tests {
    use super::*;
    use crate::PlateStyle;
    use nova_anim::RectF;

    fn frame(lit: Option<usize>) -> Vec<Prim> {
        let mut ids = Ids::new("t");
        let mut out = Vec::new();
        let mut plate = |ids: &mut Ids, tag: &str, y: f32| out.push(Prim::Plate { id: ids.id(tag), rect: RectF::new(0.0, y, 10.0, 10.0), style: PlateStyle::FLAT });
        plate(&mut ids, "head", 0.0);
        for row in 0..4 {
            let was = ids.item(Some(Ids::key(&row)));
            if lit == Some(row) {
                plate(&mut ids, "lit", 20.0 * row as f32);
            }
            plate(&mut ids, "row", 20.0 * row as f32);
            ids.item(was);
        }
        plate(&mut ids, "foot", 100.0);
        out
    }

    #[test]
    fn a_prim_that_comes_leaves_the_other_ids_as_they_were() {
        assert!(churn(&frame(None), &frame(Some(1))).is_empty());
        // The lit row moves: only its tint is drawn anew.
        assert_eq!(churn(&frame(Some(1)), &frame(Some(2))).len(), 1);
    }

    #[test]
    fn ids_are_unique_and_read_back_to_their_tag() {
        let mut ids = Ids::new("t");
        let (a, b) = (ids.id("row"), ids.id("row"));
        assert_eq!((a.as_str(), b.as_str()), ("t-row-0", "t-row-1"));
        // A tag ending in a number is not another tag's count.
        assert_eq!(ids.id("row-1"), "t-row-1-0");
        ids.item(Some(0x2a));
        assert_eq!(ids.id("row"), "t-row@2a-0");
        assert_eq!(ids.item(None), Some(0x2a));
        assert_eq!(ids.id("row"), "t-row-2");
    }

    #[test]
    fn churn_sees_a_prim_drawn_differently_under_its_id() {
        let a = frame(None);
        let mut b = a.clone();
        if let Prim::Plate { rect, .. } = &mut b[0] {
            rect.y += 1.0;
        }
        assert_eq!(churn(&a, &b), ["t-head-0"]);
    }
}
