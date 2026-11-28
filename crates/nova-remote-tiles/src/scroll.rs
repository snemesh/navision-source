// SPDX-License-Identifier: FSL-1.1-ALv2
// Copyright (c) 2026 Sergey Nemesh <snemesh@gmail.com>
//! Finding scrolling: the rows of a damaged rectangle, moved up or down
//! against what the client has. As in xpra (`motion.pyx`): every new row
//! whose key appears exactly once among the old rows votes for the shift
//! between them, and the shift with most votes is the guess. Rows that
//! appear several times (blank lines, a uniform background) do not vote:
//! they match anywhere. The encoder then takes the guess only if it leaves
//! fewer tiles to send. On the grid of the window turned on its side
//! ([`Segments::turned`]) the "rows" are pixel columns and the same guess
//! is a sideways move.

use crate::hash::Segments;
use std::{collections::HashMap, ops::Range};

/// Fewest rows that must agree on a shift: a few matching rows are a
/// coincidence (two identical lines of text), a quarter of a tile is a
/// moved block of content.
const MIN_VOTES: u32 = crate::TILE / 4;

/// Rows of columns `cols` moved by `shift` (down when positive), landing
/// on rows `dst`; on a turned grid, pixel columns of rows of tiles `cols`.
#[derive(Clone, Debug, PartialEq, Eq)]
pub(crate) struct Move {
    pub cols: Range<u32>,
    pub dst: Range<u32>,
    pub shift: i64,
}

/// The likeliest shift of rows `rows` in columns `cols` from `old` to
/// `new`, if any shift is likely at all.
pub(crate) fn guess(old: &Segments, new: &Segments, cols: Range<u32>, rows: Range<u32>) -> Option<Move> {
    // Old row keys that appear once, and where.
    let mut seen: HashMap<u64, Option<u32>> = HashMap::with_capacity(rows.len());
    for y in rows.clone() {
        seen.entry(old.key(y, cols.clone())).and_modify(|at| *at = None).or_insert(Some(y));
    }
    let mut votes: HashMap<i64, u32> = HashMap::new();
    for y in rows.clone() {
        let key = new.key(y, cols.clone());
        if key == old.key(y, cols.clone()) {
            continue;
        }
        if let Some(Some(from)) = seen.get(&key) {
            *votes.entry(i64::from(y) - i64::from(*from)).or_default() += 1;
        }
    }
    // Most votes first, then the smaller shift, so that the choice is the
    // same on every run.
    let (shift, count) = votes.into_iter().max_by_key(|&(shift, n)| (n, std::cmp::Reverse(shift.abs()), shift))?;
    if count < MIN_VOTES {
        return None;
    }
    let (top, bottom) = (i64::from(rows.start), i64::from(rows.end));
    let dst = (top + shift.max(0)) as u32..(bottom + shift.min(0)) as u32;
    (!dst.is_empty()).then_some(Move { cols, dst, shift })
}

#[cfg(test)]
mod tests {
    use super::*;
    use crate::frame::Frame;

    /// A frame of `rows` rows, each a colour of its own number, `width` wide.
    fn segs(rows: &[u32], width: u32) -> Segments {
        let px: Vec<u8> = rows.iter().flat_map(|&v| std::iter::repeat_n(v.to_le_bytes(), width as usize).flatten()).collect();
        let frame = Frame::new(width, rows.len() as u32, width as usize * 4, false, &px).unwrap();
        let mut segs = Segments::new(width, rows.len() as u32);
        for c in 0..segs.cols {
            for t in 0..(rows.len() as u32).div_ceil(crate::TILE) {
                segs.hash_tile(&frame, c, t);
            }
        }
        segs
    }

    #[test]
    fn rows_moved_up_are_found() {
        let old: Vec<u32> = (0..256).collect();
        let new: Vec<u32> = (40..256).chain(1000..1040).collect();
        let found = guess(&segs(&old, 100), &segs(&new, 100), 0..2, 0..256).unwrap();
        assert_eq!(found, Move { cols: 0..2, dst: 0..216, shift: -40 });
    }

    #[test]
    fn rows_moved_down_are_found() {
        let old: Vec<u32> = (0..200).collect();
        let new: Vec<u32> = (500..517).chain(0..183).collect();
        let found = guess(&segs(&old, 64), &segs(&new, 64), 0..1, 0..200).unwrap();
        assert_eq!(found, Move { cols: 0..1, dst: 17..200, shift: 17 });
    }

    #[test]
    fn blank_rows_and_new_content_are_no_move() {
        let blank = vec![7; 200];
        assert_eq!(guess(&segs(&blank, 64), &segs(&blank, 64), 0..1, 0..200), None, "nothing changed");
        let mut new = blank.clone();
        new[3] = 1;
        assert_eq!(guess(&segs(&blank, 64), &segs(&new, 64), 0..1, 0..200), None);
        let other: Vec<u32> = (300..500).collect();
        assert_eq!(guess(&segs(&(0..200).collect::<Vec<_>>(), 64), &segs(&other, 64), 0..1, 0..200), None);
    }
}
