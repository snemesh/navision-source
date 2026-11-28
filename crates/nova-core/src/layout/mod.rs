// SPDX-License-Identifier: FSL-1.1-ALv2
// Copyright (c) 2026 Sergey Nemesh <snemesh@gmail.com>
//! How a tiled workspace places its windows: a [`Layout`] turns `n`
//! windows into `n` frames in the work area, and [`LAYOUTS`] lists every
//! layout NovaOS knows. A new layout is one module with one more line in
//! that list; nothing else changes. What each one is and where it comes
//! from (dwm, xmonad, awesome, Hyprland, Amethyst) is in `docs/shell/layouts.md`.
//!
//! As in dwm, a layout is a strategy without state of its own, and the
//! numbers it reads — how many windows the master area holds and its share
//! of the screen — are the workspace's [`Params`]: switching layouts keeps
//! them, and every layout that has a master reads the same two.

mod aside;
mod columns;
mod fibonacci;
mod fit;
mod grid;
mod master;
mod monocle;
mod span;
#[cfg(test)]
mod props;

use crate::Rect;
pub use aside::{aside_frame, settle, Tiles};
pub use columns::{tile, Columns};
pub use fibonacci::{Dwindle, Spiral};
pub use fit::fit_minimums;
pub use grid::Grid;
pub use master::{Centered, MasterStack};
pub use monocle::Monocle;

/// Geometry rules shared by every layout.
#[derive(Debug, Clone, Copy, PartialEq)]
pub struct LayoutConfig {
    /// Area left for windows after the top bar and dock.
    pub work_area: Rect,
    /// The whole output: fullscreen windows cover the bars too.
    pub screen: Rect,
    /// Gap between tiled windows.
    pub gap: f32,
    /// Minimum frame size a window can be resized to.
    pub min_size: (f32, f32),
}

impl LayoutConfig {
    /// Clamp a requested frame size into what fits the work area.
    pub fn fit_size(&self, w: f32, h: f32) -> (f32, f32) {
        (
            w.clamp(self.min_size.0, self.work_area.w.max(self.min_size.0)),
            h.clamp(self.min_size.1, self.work_area.h.max(self.min_size.1)),
        )
    }
}

/// The numbers a workspace's layout reads (dwm's `nmaster` and `mfact`).
#[derive(Debug, Clone, Copy, PartialEq)]
pub struct Params {
    /// Windows in the master area; 0 leaves them all to the stack.
    pub masters: usize,
    /// The master area's share of the work area, [`Params::RATIO`].
    pub ratio: f32,
}

impl Params {
    /// How far the master area's share goes: a stack always keeps a tenth.
    pub const RATIO: (f32, f32) = (0.1, 0.9);
    /// More masters than this is a stack turned over, not a master area.
    pub const MAX_MASTERS: usize = 16;

    /// The same with its numbers kept within their ranges.
    pub fn clamped(self) -> Self {
        let ratio = if self.ratio.is_finite() { self.ratio.clamp(Self::RATIO.0, Self::RATIO.1) } else { Self::default().ratio };
        Self { masters: self.masters.min(Self::MAX_MASTERS), ratio }
    }

    /// Carry out `a`; true when a number changed.
    pub fn adjust(&mut self, a: Adjust) -> bool {
        let before = *self;
        match a {
            Adjust::Masters(d) => self.masters = self.masters.saturating_add_signed(d as isize),
            Adjust::SetMasters(n) => self.masters = n,
            Adjust::Ratio(d) => self.ratio += d,
            Adjust::SetRatio(r) => self.ratio = r,
        }
        *self = self.clamped();
        *self != before
    }
}

impl Default for Params {
    /// dwm's and Hyprland's: one master taking 55 %.
    fn default() -> Self {
        Self { masters: 1, ratio: 0.55 }
    }
}

/// A change of a layout's numbers, as the keys and the agent ask for it.
#[derive(Debug, Clone, Copy, PartialEq)]
pub enum Adjust {
    /// One master more (positive) or fewer (dwm's `incnmaster`).
    Masters(i32),
    SetMasters(usize),
    /// The master area's share grows by this much (dwm's `setmfact`).
    Ratio(f32),
    SetRatio(f32),
}

/// One way of tiling a workspace.
pub trait Layout: std::fmt::Debug + Sync {
    /// Its name in `settings.json`, on the control socket and for agents.
    fn id(&self) -> &'static str;
    /// What the window menu and Settings call it.
    fn title(&self) -> &'static str;
    /// Frames for `n` windows in tile order, inside `cfg.work_area`, each
    /// at least a pixel wide and high.
    fn arrange(&self, cfg: &LayoutConfig, p: &Params, n: usize) -> Vec<Rect>;
    /// Which of [`Params`] it reads: an [`Adjust`] of the others changes
    /// nothing on screen and is refused.
    fn reads(&self) -> Reads {
        Reads::NONE
    }
    /// The user drags the edges of tile `index` of `n` so that it would be
    /// `to`: the layout moves the border between tiles that follows it and
    /// says true. False when no border of its follows that edge — then the
    /// workspace floats, as it does for every layout without borders.
    fn resize(&self, _cfg: &LayoutConfig, _p: &mut Params, _n: usize, _index: usize, _to: Rect) -> bool {
        false
    }
}

/// The parameters a layout reads.
#[derive(Debug, Clone, Copy, PartialEq, Eq)]
pub struct Reads {
    pub masters: bool,
    pub ratio: bool,
}

impl Reads {
    pub const NONE: Reads = Reads { masters: false, ratio: false };
    pub const BOTH: Reads = Reads { masters: true, ratio: true };
    pub const RATIO: Reads = Reads { masters: false, ratio: true };

    /// Whether `a` changes something this layout reads.
    pub fn takes(self, a: Adjust) -> bool {
        match a {
            Adjust::Masters(_) | Adjust::SetMasters(_) => self.masters,
            Adjust::Ratio(_) | Adjust::SetRatio(_) => self.ratio,
        }
    }
}

/// Every layout, in the order the window menu shows and
/// [`crate::Command::CycleLayout`] goes through them. The first is the
/// default: a workspace nobody chose for tiles as it always did.
pub static LAYOUTS: &[&dyn Layout] = &[&Columns, &MasterStack, &Centered, &Dwindle, &Spiral, &Grid, &Monocle];

/// The layout named `id`.
pub fn by_id(id: &str) -> Option<&'static dyn Layout> {
    LAYOUTS.iter().copied().find(|l| l.id() == id)
}

/// The names of every layout, for messages that list them.
pub fn ids() -> Vec<&'static str> {
    LAYOUTS.iter().map(|l| l.id()).collect()
}

/// How one workspace tiles: its layout and the numbers it reads.
#[derive(Debug, Clone, Copy)]
pub struct Tiling {
    pub layout: &'static dyn Layout,
    pub params: Params,
}

impl Tiling {
    /// `id`'s layout with `params`; `None` for a layout NovaOS does not know.
    pub fn named(id: &str, params: Params) -> Option<Self> {
        Some(Self { layout: by_id(id)?, params: params.clamped() })
    }

    pub fn arrange(&self, cfg: &LayoutConfig, n: usize) -> Vec<Rect> {
        self.layout.arrange(cfg, &self.params, n)
    }

    /// The layout after this one in [`LAYOUTS`], round.
    pub fn next(&self) -> &'static dyn Layout {
        let i = LAYOUTS.iter().position(|l| l.id() == self.layout.id()).unwrap_or(0);
        LAYOUTS[(i + 1) % LAYOUTS.len()]
    }
}

impl Default for Tiling {
    fn default() -> Self {
        Self { layout: LAYOUTS[0], params: Params::default() }
    }
}

impl PartialEq for Tiling {
    fn eq(&self, other: &Self) -> bool {
        self.layout.id() == other.layout.id() && self.params == other.params
    }
}

#[cfg(test)]
mod tests {
    use super::*;

    #[test]
    fn layouts_have_distinct_names_and_columns_come_first() {
        let mut ids = ids();
        assert_eq!(ids[0], "columns", "the default keeps tiling as it was");
        ids.sort();
        ids.dedup();
        assert_eq!(ids.len(), LAYOUTS.len());
        assert!(LAYOUTS.iter().all(|l| !l.title().is_empty()));
        assert_eq!(Tiling::default().layout.id(), "columns");
    }

    #[test]
    fn cycling_goes_round_every_layout() {
        let mut t = Tiling::default();
        let mut seen = vec![t.layout.id()];
        for _ in 1..LAYOUTS.len() {
            t.layout = t.next();
            seen.push(t.layout.id());
        }
        assert_eq!(seen, ids());
        assert_eq!(t.next().id(), "columns", "and back to the first");
    }

    #[test]
    fn params_stay_in_their_ranges() {
        let mut p = Params::default();
        assert!(p.adjust(Adjust::Masters(-5)) && p.masters == 0);
        assert!(!p.adjust(Adjust::Masters(-1)), "no fewer than none");
        assert!(p.adjust(Adjust::SetMasters(99)) && p.masters == Params::MAX_MASTERS);
        assert!(p.adjust(Adjust::Ratio(5.0)) && p.ratio == 0.9);
        assert!(!p.adjust(Adjust::Ratio(0.1)), "at its limit");
        assert!(p.adjust(Adjust::SetRatio(f32::NAN)) && p.ratio == 0.55, "nonsense falls back to the default");
        assert_eq!(Tiling::named("master", Params { masters: 1, ratio: 0.0 }).unwrap().params.ratio, 0.1);
        assert!(Tiling::named("spiral-galaxy", Params::default()).is_none());
    }

    #[test]
    fn reads_tell_which_adjustments_matter() {
        assert!(Reads::BOTH.takes(Adjust::Masters(1)) && Reads::RATIO.takes(Adjust::SetRatio(0.5)));
        assert!(!Reads::RATIO.takes(Adjust::Masters(1)) && !Reads::NONE.takes(Adjust::Ratio(0.05)));
    }
}
