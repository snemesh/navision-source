// SPDX-License-Identifier: FSL-1.1-ALv2
// Copyright (c) 2026 Sergey Nemesh <snemesh@gmail.com>
//! Display modes: what a monitor offers, what settings.json asks for, and
//! the order to try them in. Without a wish a monitor runs at its native
//! size (that of its preferred mode) at the highest refresh it offers
//! there, as macOS does with ProMotion panels; a mode the GPU refuses
//! falls through to the next one, ending at the preferred mode. A native
//! size that only comes slowly (4K at 30 Hz over an old HDMI cable) gives
//! way to a smaller size at a desktop's rate, as in KWin (`chooseMode`).

use super::offer::{look, Look};

/// A mode a monitor offers: size in pixels, refresh in mHz, whether it is
/// the monitor's preferred one, its pixel clock in kHz (0: not known).
#[derive(Debug, Clone, Copy, PartialEq)]
pub struct Offered {
    pub size: (u16, u16),
    pub refresh_mhz: u32,
    pub preferred: bool,
    pub clock_khz: u32,
}

/// A display mode asked for in the settings.
#[derive(Debug, Clone, Copy, PartialEq)]
pub enum ModeWish {
    /// The monitor's preferred mode (`"preferred"`), as its EDID says.
    Preferred,
    /// A size, and a refresh in Hz; without one the highest of that size.
    Size { size: (u16, u16), hz: Option<f64> },
}

/// `3840x2160`, `3840x2160@60` (`59.94` too) or `preferred`.
pub fn parse_mode(s: &str) -> Result<ModeWish, String> {
    let s = s.trim();
    if s == "preferred" {
        return Ok(ModeWish::Preferred);
    }
    let bad = || format!("a mode is WxH, WxH@HZ or preferred, not {s:?}");
    let (size, hz) = match s.split_once('@') {
        Some((size, hz)) => {
            let hz = hz.parse::<f64>().map_err(|_| bad())?;
            if !hz.is_finite() || hz <= 0.0 {
                return Err(bad());
            }
            (size, Some(hz))
        }
        None => (s, None),
    };
    let (w, h) = size.split_once('x').ok_or_else(bad)?;
    Ok(ModeWish::Size { size: (w.parse().map_err(|_| bad())?, h.parse().map_err(|_| bad())?), hz })
}

/// How settings.json spells a mode: `2560x1440@144`, `1920x1080@59.94`.
pub fn mode_string(size: (u16, u16), refresh_mhz: u32) -> String {
    let hz = format!("{:.2}", refresh_mhz as f64 / 1000.0);
    let hz = hz.trim_end_matches('0').trim_end_matches('.');
    format!("{}x{}@{hz}", size.0, size.1)
}

/// The monitor's own size: its preferred mode's, else the largest offered.
pub fn native_size(offered: &[Offered]) -> Option<(u16, u16)> {
    offered.iter().find(|m| m.preferred).or_else(|| offered.iter().max_by_key(|m| area(m.size))).map(|m| m.size)
}

fn area((w, h): (u16, u16)) -> u32 {
    w as u32 * h as u32
}

/// Under this the pointer and scrolling stutter: a monitor nobody set a
/// mode for rather runs a smaller size at this rate or above (KWin: 50 Hz).
const SMOOTH_MHZ: u32 = 50_000;

/// Smaller sizes of the panel's shape at [`SMOOTH_MHZ`] or above, for a
/// native size that has no such rate: the ones that divide the panel by a
/// whole number first (they stay sharp), then the largest, the fastest.
fn smooth_instead(offered: &[Offered], native: (u16, u16)) -> Vec<usize> {
    let rank = |i: usize| match look(native, offered[i].size) {
        Look::Whole(_) => Some(0),
        Look::Soft => Some(1),
        Look::Native | Look::Misfit => None,
    };
    let mut list: Vec<usize> = (0..offered.len()).filter(|&i| offered[i].refresh_mhz >= SMOOTH_MHZ && rank(i).is_some()).collect();
    list.sort_by_key(|&i| (rank(i), std::cmp::Reverse((area(offered[i].size), offered[i].refresh_mhz))));
    list
}

/// Indices of the offered modes in the order to try them: what the wish
/// names (the nearest refresh first, the highest without one), then the
/// native size from the highest refresh down (after smaller sizes at a
/// desktop's rate, if the native one has none: [`smooth_instead`]), the
/// preferred mode, and everything else from the largest and fastest down.
/// Each index once.
pub fn candidates(offered: &[Offered], wish: Option<&ModeWish>) -> Vec<usize> {
    let mut order: Vec<usize> = Vec::with_capacity(offered.len());
    let take = |order: &mut Vec<usize>, mut list: Vec<usize>| {
        list.retain(|i| !order.contains(i));
        order.extend(list);
    };
    let fastest = |size: (u16, u16)| {
        let mut list: Vec<usize> = (0..offered.len()).filter(|&i| offered[i].size == size).collect();
        list.sort_by_key(|&i| std::cmp::Reverse(offered[i].refresh_mhz));
        list
    };
    let preferred: Vec<usize> = offered.iter().position(|m| m.preferred).into_iter().collect();
    match wish {
        Some(ModeWish::Size { size, hz: Some(hz) }) => {
            let mut list: Vec<usize> = (0..offered.len()).filter(|&i| offered[i].size == *size).collect();
            let off = |i: usize| (offered[i].refresh_mhz as f64 / 1000.0 - hz).abs();
            list.sort_by(|&a, &b| off(a).total_cmp(&off(b)));
            take(&mut order, list);
        }
        Some(ModeWish::Size { size, hz: None }) => take(&mut order, fastest(*size)),
        Some(ModeWish::Preferred) => take(&mut order, preferred.clone()),
        None => {}
    }
    if let Some(native) = native_size(offered) {
        let own = fastest(native);
        if own.first().is_some_and(|&i| offered[i].refresh_mhz < SMOOTH_MHZ) {
            take(&mut order, smooth_instead(offered, native));
        }
        take(&mut order, own);
    }
    take(&mut order, preferred);
    let mut rest: Vec<usize> = (0..offered.len()).collect();
    rest.sort_by_key(|&i| std::cmp::Reverse((area(offered[i].size), offered[i].refresh_mhz)));
    take(&mut order, rest);
    order
}

/// Which mode to run: the first of [`candidates`].
pub fn pick_mode(offered: &[Offered], wish: Option<&ModeWish>) -> Option<usize> {
    candidates(offered, wish).first().copied()
}

/// Scales Settings offers, in percent.
pub const SCALES: [u32; 7] = [100, 125, 150, 175, 200, 250, 300];

#[cfg(test)]
mod tests {
    use super::*;

    fn m(w: u16, h: u16, hz: u32, preferred: bool) -> Offered {
        Offered { size: (w, h), refresh_mhz: hz * 1000, preferred, clock_khz: 0 }
    }

    fn wish(s: &str) -> ModeWish {
        parse_mode(s).unwrap()
    }

    #[test]
    fn modes_are_sizes_with_an_optional_refresh_or_preferred() {
        assert_eq!(wish("3840x2160@59.94"), ModeWish::Size { size: (3840, 2160), hz: Some(59.94) });
        assert_eq!(wish(" 1920x1080 "), ModeWish::Size { size: (1920, 1080), hz: None });
        assert_eq!(wish("preferred"), ModeWish::Preferred);
        for bad in ["3840x2160@sixty", "4k", "x@", ""] {
            assert!(parse_mode(bad).is_err(), "{bad}");
        }
        assert_eq!(mode_string((2560, 1440), 143_970), "2560x1440@143.97");
        assert_eq!(mode_string((3840, 2160), 60_000), "3840x2160@60");
        assert_eq!(wish(&mode_string((1920, 1080), 59_940)), ModeWish::Size { size: (1920, 1080), hz: Some(59.94) });
    }

    #[test]
    fn rejects_invalid_refresh_rates() {
        for bad in ["1920x1080@NaN", "1920x1080@inf", "1920x1080@-60", "1920x1080@0"] {
            assert!(parse_mode(bad).is_err(), "{bad}");
        }
    }

    #[test]
    fn without_a_wish_the_native_size_at_its_fastest() {
        // An EDID often prefers 60 Hz on a panel that does 240.
        let offered = [m(3840, 2160, 60, true), m(3840, 2160, 240, false), m(3840, 2160, 120, false), m(1920, 1080, 240, false)];
        assert_eq!(candidates(&offered, None), vec![1, 2, 0, 3]);
        assert_eq!(pick_mode(&offered, Some(&ModeWish::Preferred)), Some(0));
    }

    #[test]
    fn the_wished_mode_first_and_the_rest_to_fall_back_on() {
        let offered = [m(3840, 2160, 60, true), m(3840, 2160, 30, false), m(1920, 1080, 120, false), m(1920, 1080, 60, false)];
        assert_eq!(pick_mode(&offered, Some(&wish("3840x2160@30"))), Some(1));
        assert_eq!(pick_mode(&offered, Some(&wish("1920x1080"))), Some(2), "the highest refresh of that size");
        assert_eq!(pick_mode(&offered, Some(&wish("1920x1080@59.94"))), Some(3));
        assert_eq!(candidates(&offered, Some(&wish("1920x1080@59.94"))), vec![3, 2, 0, 1]);
        assert_eq!(pick_mode(&offered, Some(&wish("1024x768"))), Some(0), "not offered: the native one");
        assert_eq!(pick_mode(&[m(800, 600, 60, false)], None), Some(0));
        assert_eq!(pick_mode(&[], None), None);
    }

    #[test]
    fn a_slow_native_size_gives_way_to_a_smooth_smaller_one() {
        // 4K over HDMI 1.4: 30 Hz at most. 1080p divides the panel by two, 1440p does not.
        let offered = [m(3840, 2160, 30, true), m(3840, 2160, 24, false), m(2560, 1440, 60, false), m(1920, 1080, 60, false), m(1920, 1080, 50, false), m(1280, 1024, 75, false)];
        assert_eq!(candidates(&offered, None), vec![3, 4, 2, 0, 1, 5]);
        assert_eq!(pick_mode(&offered, Some(&wish("3840x2160"))), Some(0), "asked for: the native size as it comes");
        // Nothing smooth anywhere: the native size.
        assert_eq!(pick_mode(&[m(3840, 2160, 30, true), m(1920, 1080, 30, false)], None), Some(0));
    }
}
