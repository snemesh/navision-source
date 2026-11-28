// SPDX-License-Identifier: FSL-1.1-ALv2
// Copyright (c) 2026 Sergey Nemesh <snemesh@gmail.com>
//! Which of a monitor's modes Settings offer: the ones that look right on
//! its panel. An EDID lists everything the monitor's input accepts — VGA
//! text modes, TV rates of its CTA-861 block, sizes of other shapes — and
//! most of it is there for a BIOS or a film player, not for a desktop.
//!
//! A flat panel is sharp at its own size only. A size that divides it by a
//! whole number (1920×1080 on a 3840×2160 panel) maps each pixel onto a
//! square of the panel's; anything else (2560×1440 there) is blended across
//! neighbours by the monitor's scaler and text goes soft. Larger things are
//! what the scale is for, at the native size. So the sizes offered are the
//! native one and its whole divisions that leave a desktop's width; the
//! rates offered are those a pointer moves smoothly at. The rest stays one
//! `nova-ctl output-set` away, and a mode set that way still shows in
//! Settings as the one the monitor runs.

use super::{
    density::MIN_WIDTH,
    modes::{native_size, Offered},
};

/// How a size sits on a panel of the native size.
#[derive(Debug, Clone, Copy, PartialEq, Eq)]
pub enum Look {
    /// A pixel for a pixel.
    Native,
    /// The native size divided by this: each pixel covers a whole square
    /// of the panel's.
    Whole(u16),
    /// The panel's shape, stretched by a fraction: blended, soft text.
    Soft,
    /// Another shape (within [`SHAPE`]) or larger than the panel: stretched
    /// out of proportion, boxed or cut.
    Misfit,
}

/// How far a size's proportions may be from the panel's and still be its
/// shape: 1366×768 is 16:9 to people, and to the monitor's scaler.
const SHAPE: f64 = 0.02;

/// Rates under this are for films and TV (24, 25, 30 and 50 Hz of the
/// CTA-861 block): the pointer and scrolling stutter at them. Offered only
/// when the size has nothing faster (4K over an old HDMI cable: 30 Hz).
const DESK_HZ: u32 = 60;

pub fn look(native: (u16, u16), size: (u16, u16)) -> Look {
    if size == native {
        return Look::Native;
    }
    let (nw, nh, w, h) = (native.0 as u32, native.1 as u32, size.0.max(1) as u32, size.1.max(1) as u32);
    if w > nw || h > nh {
        return Look::Misfit;
    }
    let n = nw / w;
    if n >= 2 && w * n == nw && h * n == nh {
        return Look::Whole(n as u16);
    }
    let shape = (w as f64 / h as f64) / (nw as f64 / nh.max(1) as f64);
    if (shape - 1.0).abs() <= SHAPE {
        Look::Soft
    } else {
        Look::Misfit
    }
}

fn area((w, h): (u16, u16)) -> u32 {
    w as u32 * h as u32
}

/// Sizes Settings offer: the native one and its whole divisions at least
/// [`MIN_WIDTH`] across (the shell needs that much at 100 %), largest
/// first, at most `max`.
pub fn sizes(offered: &[Offered], max: usize) -> Vec<(u16, u16)> {
    let Some(native) = native_size(offered) else { return Vec::new() };
    let mut list: Vec<(u16, u16)> = Vec::new();
    for m in offered {
        let fits = match look(native, m.size) {
            Look::Native => true,
            Look::Whole(_) => m.size.0 as f64 >= MIN_WIDTH,
            Look::Soft | Look::Misfit => false,
        };
        if fits && !list.contains(&m.size) {
            list.push(m.size);
        }
    }
    list.sort_by_key(|s| std::cmp::Reverse(area(*s)));
    list.truncate(max);
    list
}

/// Whole hertz of a rate in mHz: 59.94 and 60 are one choice to people.
pub fn hz(mhz: u32) -> u32 {
    (mhz as f64 / 1000.0).round() as u32
}

/// Refresh rates Settings offer for one size, fastest first, one per whole
/// hertz (the higher of 59.94 and 60), at most `max`, in mHz: the fastest,
/// and every other from [`DESK_HZ`] up.
pub fn refreshes(offered: &[Offered], size: (u16, u16), max: usize) -> Vec<u32> {
    let mut list: Vec<u32> = offered.iter().filter(|m| m.size == size).map(|m| m.refresh_mhz).collect();
    list.sort_by_key(|r| std::cmp::Reverse(*r));
    list.dedup_by_key(|r| hz(*r));
    let fastest = list.first().copied();
    list.retain(|r| Some(*r) == fastest || hz(*r) >= DESK_HZ);
    list.truncate(max);
    list
}

#[cfg(test)]
mod tests {
    use super::*;

    fn m(w: u16, h: u16, mhz: u32) -> Offered {
        Offered { size: (w, h), refresh_mhz: mhz, preferred: false, clock_khz: 0 }
    }

    /// What amdgpu lists for a Samsung U28E590 on HDMI (drm_info, 2026-11-15).
    fn u28e590() -> Vec<Offered> {
        let mut list = vec![Offered { preferred: true, ..m(3840, 2160, 60_000) }];
        for mhz in [60_000, 59_940, 50_000, 30_000, 29_970, 25_000, 24_000, 23_976] {
            list.push(m(3840, 2160, mhz));
        }
        list.push(m(2560, 1440, 59_951));
        for mhz in [60_000, 60_000, 59_940, 50_000, 50_000, 30_000, 29_970, 24_000, 23_976] {
            list.push(m(1920, 1080, mhz));
        }
        let rest = [(1680, 1050, 59_883), (1600, 900, 60_000), (1280, 1024, 75_025), (1440, 900, 59_901), (1280, 800, 59_910), (1152, 864, 75_000)];
        let small = [(1280, 720, 60_000), (1280, 720, 50_000), (1024, 768, 75_029), (800, 600, 60_317), (720, 576, 50_000), (640, 480, 60_000), (720, 400, 70_082)];
        list.extend(rest.iter().chain(&small).map(|&(w, h, mhz)| m(w, h, mhz)));
        list
    }

    #[test]
    fn a_size_is_sharp_only_as_the_panel_or_a_whole_part_of_it() {
        let uhd = (3840, 2160);
        assert_eq!(look(uhd, uhd), Look::Native);
        assert_eq!(look(uhd, (1920, 1080)), Look::Whole(2));
        assert_eq!(look(uhd, (1280, 720)), Look::Whole(3));
        assert_eq!(look(uhd, (2560, 1440)), Look::Soft, "one and a half: blended");
        assert_eq!(look(uhd, (1600, 900)), Look::Soft);
        assert_eq!(look(uhd, (720, 400)), Look::Soft, "nearly the shape, and no whole part");
        assert_eq!(look(uhd, (1280, 1024)), Look::Misfit);
        assert_eq!(look(uhd, (4096, 2160)), Look::Misfit, "wider than the panel");
        assert_eq!(look((2560, 1440), (1920, 1080)), Look::Soft);
        assert_eq!(look((3440, 1440), (1720, 720)), Look::Whole(2));
        assert_eq!(look((1366, 768), (1360, 768)), Look::Soft);
    }

    #[test]
    fn a_real_4k_monitor_is_offered_what_looks_right_on_it() {
        let offered = u28e590();
        assert_eq!(sizes(&offered, 6), vec![(3840, 2160), (1920, 1080), (1280, 720)]);
        assert_eq!(refreshes(&offered, (3840, 2160), 6), vec![60_000], "50, 30, 25 and 24 Hz are a film player's");
        assert_eq!(refreshes(&offered, (1920, 1080), 6), vec![60_000]);
        assert_eq!(refreshes(&offered, (2560, 1440), 6), vec![59_951]);
    }

    #[test]
    fn small_parts_and_slow_rates_go_unless_they_are_all_there_is() {
        let hd = [m(1920, 1080, 144_000), m(1920, 1080, 120_000), m(1920, 1080, 60_000), m(1920, 1080, 59_940), m(1920, 1080, 50_000), m(960, 540, 60_000)];
        assert_eq!(sizes(&hd, 6), vec![(1920, 1080)], "960 across leaves no desktop");
        assert_eq!(refreshes(&hd, (1920, 1080), 6), vec![144_000, 120_000, 60_000]);
        assert_eq!(refreshes(&hd, (1920, 1080), 2), vec![144_000, 120_000]);
        let old_cable = [m(3840, 2160, 30_000), m(3840, 2160, 25_000), m(3840, 2160, 24_000)];
        assert_eq!(refreshes(&old_cable, (3840, 2160), 6), vec![30_000], "nothing faster: the fastest");
        assert!(sizes(&[], 4).is_empty());
        assert!(refreshes(&[], (1, 1), 4).is_empty());
    }
}
