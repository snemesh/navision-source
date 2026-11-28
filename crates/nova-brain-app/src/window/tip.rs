// SPDX-License-Identifier: FSL-1.1-ALv2
// Copyright (c) 2026 Sergey Nemesh <snemesh@gmail.com>
//! When a tooltip shows: the pointer has rested on a region that has one
//! ([`ui::has_tip`]) for [`DELAY`], as on macOS; it goes when the pointer
//! leaves the region or presses it. The window wakes once, at the moment
//! it is due, and not again while it rests.

use crate::ui::{self, BrainAction};
use std::mem::discriminant;
use std::time::{Duration, Instant};

pub(super) const DELAY: Duration = Duration::from_millis(700);

#[derive(Debug, Default)]
pub(super) struct Tip {
    /// The region under the pointer that has a tooltip, since when.
    over: Option<(BrainAction, Instant)>,
    /// Pressed: no tooltip until the pointer leaves it.
    gone: bool,
}

impl Tip {
    /// The pointer is over `action`'s region (none: over nothing of the
    /// sort) at `now`: whether a tooltip shown went, so the window redraws.
    pub(super) fn follow(&mut self, action: Option<&BrainAction>, now: Instant) -> bool {
        let tipped = action.filter(|a| ui::has_tip(a));
        let same = matches!((&self.over, tipped), (Some((a, _)), Some(b)) if same_region(a, b));
        if same {
            return false;
        }
        let was = self.shown(now).is_some();
        self.over = tipped.map(|a| (a.clone(), now));
        self.gone = false;
        was
    }

    /// A press hides it: whether it was shown.
    pub(super) fn press(&mut self, now: Instant) -> bool {
        let was = self.shown(now).is_some();
        self.gone = true;
        was
    }

    /// The region whose tooltip shows at `now`.
    pub(super) fn shown(&self, now: Instant) -> Option<&BrainAction> {
        self.over.as_ref().filter(|(_, since)| !self.gone && now >= *since + DELAY).map(|(a, _)| a)
    }

    /// When the tooltip waited for is due.
    pub(super) fn due(&self, now: Instant) -> Option<Instant> {
        self.over.as_ref().map(|(_, since)| *since + DELAY).filter(|&at| !self.gone && at > now)
    }
}

/// Whether `a` and `b` are one region's: a chip that turned over under the
/// pointer («Спрашивать» → «Автономно») is the same; two chips with menus
/// («Кто делает» and the context ring) are not.
fn same_region(a: &BrainAction, b: &BrainAction) -> bool {
    match (a, b) {
        (BrainAction::ChipMenu(x), BrainAction::ChipMenu(y)) => x == y,
        _ => discriminant(a) == discriminant(b),
    }
}

#[cfg(test)]
mod tests {
    use super::*;
    use nova_brain::Autonomy;

    #[test]
    fn it_shows_after_a_rest_and_goes_with_the_pointer_or_a_press() {
        let t0 = Instant::now();
        let auto = BrainAction::PickAutonomy(Autonomy::Auto);
        let mut tip = Tip::default();
        assert!(!tip.follow(Some(&BrainAction::Attach), t0));
        assert_eq!(tip.due(t0), None, "no tooltip there: nothing to wake for");
        tip.follow(Some(&auto), t0);
        assert_eq!(tip.due(t0), Some(t0 + DELAY));
        assert_eq!(tip.shown(t0 + DELAY / 2), None);
        assert!(!tip.follow(Some(&auto), t0 + DELAY / 2), "moving inside it does not start over");
        assert_eq!(tip.shown(t0 + DELAY), Some(&auto));
        assert_eq!(tip.due(t0 + DELAY), None, "shown: no more wakes");
        // The chip turned over under the pointer: still the same region.
        assert!(!tip.follow(Some(&BrainAction::PickAutonomy(Autonomy::Ask)), t0 + DELAY));
        assert!(tip.press(t0 + DELAY), "a press hides it");
        assert_eq!(tip.shown(t0 + DELAY * 3), None);
        assert!(!tip.follow(None, t0 + DELAY * 3));
        tip.follow(Some(&auto), t0 + DELAY * 4);
        assert!(tip.follow(None, t0 + DELAY * 6), "leaving takes it away");
    }

    #[test]
    fn another_chip_with_a_menu_starts_its_own_tooltip() {
        use nova_brain::models::Chip;
        let t0 = Instant::now();
        let mut tip = Tip::default();
        tip.follow(Some(&BrainAction::ChipMenu(Chip::Who)), t0);
        assert_eq!(tip.shown(t0 + DELAY), Some(&BrainAction::ChipMenu(Chip::Who)));
        assert!(tip.follow(Some(&BrainAction::ChipMenu(Chip::Context)), t0 + DELAY), "the ring is another region");
        assert_eq!(tip.shown(t0 + DELAY * 2), Some(&BrainAction::ChipMenu(Chip::Context)), "its own words, not the agent's");
        assert!(tip.press(t0 + DELAY * 2), "a press hides it, and the menu opens as before");
    }
}
