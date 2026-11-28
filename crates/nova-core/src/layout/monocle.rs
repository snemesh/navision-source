// SPDX-License-Identifier: FSL-1.1-ALv2
// Copyright (c) 2026 Sergey Nemesh <snemesh@gmail.com>
//! Every window takes the whole work area, the focused one on top: dwm's
//! `monocle`, awesome's `max`, Amethyst's Fullscreen, i3's tabbed layout
//! without the tabs. The windows' order on the screen is their stacking
//! order, so Alt+Tab goes through them.

use super::{Layout, LayoutConfig, Params};
use crate::Rect;

#[derive(Debug, Clone, Copy)]
pub struct Monocle;

impl Layout for Monocle {
    fn id(&self) -> &'static str {
        "monocle"
    }

    fn title(&self) -> &'static str {
        "Монокль"
    }

    fn arrange(&self, cfg: &LayoutConfig, _: &Params, n: usize) -> Vec<Rect> {
        vec![cfg.work_area; n]
    }
}

#[cfg(test)]
mod tests {
    use super::super::props;
    use super::*;

    #[test]
    fn monocle_holds_its_properties() {
        props::check(&Monocle, true);
    }

    #[test]
    fn every_window_fills_the_work_area() {
        let c = props::cfg_of(Rect::new(5.0, 6.0, 700.0, 500.0), 10.0);
        assert_eq!(Monocle.arrange(&c, &Params::default(), 3), vec![c.work_area; 3]);
    }
}
