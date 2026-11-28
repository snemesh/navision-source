// SPDX-License-Identifier: FSL-1.1-ALv2
// Copyright (c) 2026 Sergey Nemesh <snemesh@gmail.com>
//! A pane's veil ([`nova_paint::BackdropStyle::veil`]) and the damage its
//! change gives. The veil is laid on in the finish, a uniform over the
//! blur: a window's frame lit by focus or by an agent's turn changes its
//! veil, not its blur, so the pane keeps its id and its commit. Unreported,
//! that change was not seen where nothing else was drawn again: a flat
//! layer ([`crate::Flat`]) kept the glass with the old veil, and the frame
//! showed it wherever something over it moved (#1705, `NOVA_SCENE=compare`
//! `most=72` under the Помощник's window as its turn ended).

use super::BackdropStyle;
use crate::snap_rect;
use nova_anim::RectF;
use smithay::utils::{Physical, Rectangle};

/// The veil of glass at `rect` ([`BackdropStyle::veil`]): its colour
/// (premultiplied), then the middle it is laid on, x0 y0 x1 y1 in whole
/// pixels of the glass ([`crate::hollow::middle`], as the plate over it
/// leaves it out). All zero: none.
pub(super) fn veil(rect: RectF, style: &BackdropStyle, scale: f64) -> [f32; 8] {
    let glass = snap_rect(rect, scale);
    match crate::hollow::middle(rect, style.veil_in, scale).filter(|_| style.veil.a > 0.0) {
        Some(m) => {
            let [r, g, b, a] = style.veil.premultiplied();
            let (x, y) = ((m.loc.x - glass.loc.x) as f32, (m.loc.y - glass.loc.y) as f32);
            [r, g, b, a, x, y, x + m.size.w as f32, y + m.size.h as f32]
        }
        None => [0.0; 8],
    }
}

/// Where a pane shows a change of its veil from `was` to `now`, in the
/// glass's own pixels: the middle each lies on. Nothing when they are the
/// same; the first veil a pane shows (`was` none) is drawn with it.
pub(super) fn changed(was: Option<[f32; 8]>, now: [f32; 8]) -> Vec<Rectangle<i32, Physical>> {
    match was {
        Some(was) if was != now => [was, now].into_iter().filter_map(middle).collect(),
        _ => Vec::new(),
    }
}

/// The middle a veil lies on, if it has one.
fn middle(v: [f32; 8]) -> Option<Rectangle<i32, Physical>> {
    let (x0, y0, x1, y1) = (v[4] as i32, v[5] as i32, v[6] as i32, v[7] as i32);
    (v[3] > 0.0 && x1 > x0 && y1 > y0).then(|| Rectangle::new((x0, y0).into(), (x1 - x0, y1 - y0).into()))
}

#[cfg(test)]
mod tests {
    use super::*;

    const LIT: [f32; 8] = [0.5, 0.5, 0.6, 0.8, 29.0, 29.0, 1371.0, 825.0];
    const DIM: [f32; 8] = [0.4, 0.4, 0.5, 0.8, 29.0, 29.0, 1371.0, 825.0];
    const NONE: [f32; 8] = [0.0; 8];

    fn rect(x: i32, y: i32, w: i32, h: i32) -> Rectangle<i32, Physical> {
        Rectangle::new((x, y).into(), (w, h).into())
    }

    #[test]
    fn a_veil_that_changes_damages_its_middle() {
        assert_eq!(changed(Some(LIT), DIM), vec![rect(29, 29, 1342, 796); 2]);
    }

    #[test]
    fn a_veil_that_comes_or_goes_damages_the_middle_it_had_or_has() {
        assert_eq!(changed(Some(NONE), LIT), vec![rect(29, 29, 1342, 796)]);
        assert_eq!(changed(Some(LIT), NONE), vec![rect(29, 29, 1342, 796)]);
    }

    #[test]
    fn the_same_veil_or_the_first_damages_nothing() {
        assert!(changed(Some(LIT), LIT).is_empty());
        assert!(changed(None, LIT).is_empty(), "a pane drawn for the first time is new as a whole");
        assert!(changed(Some(NONE), NONE).is_empty());
    }
}
