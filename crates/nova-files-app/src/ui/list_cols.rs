// SPDX-License-Identifier: FSL-1.1-ALv2
// Copyright (c) 2026 Sergey Nemesh <snemesh@gmail.com>
//! Which columns the list view (`.flist`) shows at a width, and where: the
//! name first and always, then the date, the size and the type while the
//! name keeps room for a readable name — as in Finder, a narrower window
//! loses the type first, then the size, then the date, and the name is
//! cut with «…» in what is left.

use nova_files::SortBy;

/// The padding at each side of the rows (the row's art on the footer's
/// crumbs' edge) and the gap between columns.
const PAD: f32 = 8.0;
const GAP: f32 = 12.0;
/// The narrowest the name column gets before another column goes: the
/// row's art (30 px) and a dozen letters of a name.
pub(super) const NAME_MIN: f32 = 150.0;

/// The columns after the name, in order on screen, with their width
/// (`.flist` of the UI kit).
const OTHERS: [(SortBy, &str, f32); 3] = [(SortBy::Modified, "Дата изменения", 128.0), (SortBy::Size, "Размер", 76.0), (SortBy::Kind, "Тип", 120.0)];
/// The order columns go in when the window narrows: the type, then the
/// size, then the date (Finder keeps «Date Modified» longest).
const DROP: [SortBy; 3] = [SortBy::Kind, SortBy::Size, SortBy::Modified];

/// One column on screen: what it orders by, its head's words, and its
/// left edge and width.
#[derive(Debug, Clone, Copy, PartialEq)]
pub(super) struct Col {
    pub by: SortBy,
    pub title: &'static str,
    pub x: f32,
    pub w: f32,
}

/// The columns of a list `w` wide from `x`, left to right; the name is
/// always the first.
pub(super) fn list_columns(x: f32, w: f32) -> Vec<Col> {
    let mut shown: Vec<(SortBy, &str, f32)> = OTHERS.to_vec();
    let name_w = |shown: &[(SortBy, &str, f32)]| w - 2.0 * PAD - shown.iter().map(|c| c.2 + GAP).sum::<f32>();
    for by in DROP {
        if name_w(&shown) >= NAME_MIN {
            break;
        }
        shown.retain(|c| c.0 != by);
    }
    let mut cols = vec![Col { by: SortBy::Name, title: "Имя", x: x + PAD, w: name_w(&shown).max(0.0) }];
    for (by, title, cw) in shown {
        let last = cols.last().expect("the name is there");
        cols.push(Col { by, title, x: last.x + last.w + GAP, w: cw });
    }
    cols
}

#[cfg(test)]
mod tests {
    use super::*;

    fn kinds(w: f32) -> Vec<SortBy> {
        list_columns(0.0, w).iter().map(|c| c.by).collect()
    }

    #[test]
    fn columns_go_by_priority_as_the_window_narrows() {
        use SortBy::*;
        assert_eq!(kinds(900.0), [Name, Modified, Size, Kind]);
        assert_eq!(kinds(526.0), [Name, Modified, Size, Kind], "the name at its narrowest keeps them all");
        assert_eq!(kinds(525.0), [Name, Modified, Size], "the type goes first");
        assert_eq!(kinds(394.0), [Name, Modified, Size]);
        assert_eq!(kinds(393.0), [Name, Modified], "then the size");
        assert_eq!(kinds(306.0), [Name, Modified]);
        assert_eq!(kinds(305.0), [Name], "the date last");
        assert_eq!(kinds(40.0), [Name], "the name stays, however narrow");
    }

    #[test]
    fn every_width_from_a_tile_to_a_wide_window_fits_its_columns() {
        for w in (100..=1900).step_by(7) {
            let w = w as f32;
            let cols = list_columns(20.0, w);
            let last = cols.last().unwrap();
            assert!(last.x + last.w <= 20.0 + w - PAD + 0.01, "{w}: {cols:?}");
            for p in cols.windows(2) {
                assert!((p[1].x - (p[0].x + p[0].w) - GAP).abs() < 0.01, "{w}: {cols:?}");
            }
            if cols.len() > 1 {
                assert!(cols[0].w >= NAME_MIN, "{w}: the name keeps its room: {cols:?}");
            }
            // The date column is as wide as its words (128, «Дата изменения»).
            assert!(cols.iter().all(|c| c.by != SortBy::Modified || c.w == 128.0));
        }
    }
}
