// SPDX-License-Identifier: FSL-1.1-ALv2
// Copyright (c) 2026 Sergey Nemesh <snemesh@gmail.com>
//! Which of the kernel's modes a monitor is run in: the ones scanned out
//! the way its preferred mode is. A CTA-861 block lists interlaced TV
//! modes (1080i) beside the progressive ones of the same size and rate;
//! on a desktop they flicker, and several drivers refuse them. wlroots and
//! niri drop them; KWin keeps the ones that match the preferred mode, so
//! does this: an old TV whose own mode is interlaced still lights.

use smithay::reexports::drm::control::{Mode, ModeFlags, ModeTypeFlags};

/// Interlaced and double-scanned modes: half the lines a frame.
fn odd(m: &Mode) -> ModeFlags {
    m.flags() & (ModeFlags::INTERLACE | ModeFlags::DBLSCAN)
}

/// The modes of `all` to choose from and to offer.
pub(super) fn usable(all: &[Mode]) -> Vec<Mode> {
    alike(all, |m| m.mode_type().contains(ModeTypeFlags::PREFERRED), odd, ModeFlags::empty())
}

/// The items `kind` tells to be of the preferred one's kind (of the
/// `plain` kind without a preferred one); all of them if none is.
fn alike<T: Copy, K: PartialEq>(all: &[T], preferred: impl Fn(&T) -> bool, kind: impl Fn(&T) -> K, plain: K) -> Vec<T> {
    let want = all.iter().find(|m| preferred(m)).map(&kind).unwrap_or(plain);
    let list: Vec<T> = all.iter().filter(|m| kind(m) == want).copied().collect();
    if list.is_empty() {
        all.to_vec()
    } else {
        list
    }
}

#[cfg(test)]
mod tests {
    use super::*;

    /// (name, preferred, interlaced)
    type M = (&'static str, bool, bool);

    fn names(all: &[M]) -> Vec<&'static str> {
        alike(all, |m| m.1, |m| m.2, false).iter().map(|m| m.0).collect()
    }

    #[test]
    fn interlaced_modes_go_unless_the_monitor_is_one() {
        assert_eq!(names(&[("4k60", true, false), ("1080p60", false, false), ("1080i60", false, true)]), ["4k60", "1080p60"]);
        assert_eq!(names(&[("1080p60", false, false), ("1080i60", false, true)]), ["1080p60"], "no preferred mode: progressive");
        assert_eq!(names(&[("1080i60", true, true), ("720p60", false, false), ("576i50", false, true)]), ["1080i60", "576i50"], "an interlaced TV");
        assert_eq!(names(&[("1080i60", false, true)]), ["1080i60"], "nothing else: what there is");
    }
}
