// SPDX-License-Identifier: FSL-1.1-ALv2
// Copyright (c) 2026 Sergey Nemesh <snemesh@gmail.com>
//! Whether a mode reaches the monitor in full colour: what the cable can
//! carry (the monitor's HDMI blocks in its EDID, what the GPU's driver can
//! send) against what the mode needs (its pixel clock). A mode too fast
//! for HDMI's TMDS link but listed in the monitor's 4:2:0 map is still
//! shown — the driver halves the colour resolution to fit it (amdgpu
//! retries a stream that fails validation with `force_yuv420_output`), so
//! the picture is there and the edges of coloured text bleed. Settings
//! says so next to the refresh rate, as a quiet fact: no toast, no
//! reminder, the mode left as the user chose it.
//!
//! The kernel tells no one which colour format a stream went out in
//! (no connector property; amdgpu's debugfs is closed under lockdown), so
//! this is the same rule the drivers follow, worked out from the same
//! data: CTA-861 extension blocks — the HDMI VSDB (max TMDS clock), the
//! HDMI Forum VSDB (max TMDS character rate, max FRL rate), the YCbCr
//! 4:2:0 capability map and 4:2:0-only video data block — as
//! `drm_edid.c` parses them.

/// What the monitor's EDID says about its HDMI input.
#[derive(Debug, Clone, Default, PartialEq)]
pub struct Sink {
    /// The fastest TMDS clock it takes, kHz; 0 without an HDMI block
    /// (DVI, DisplayPort-only monitors).
    pub max_tmds_khz: u32,
    /// Its fastest FRL link (HDMI 2.1) in Gbit/s over all lanes; 0 without FRL.
    pub frl_gbps: u32,
    /// Modes (size, whole Hz) it takes in 4:2:0 as well as in full colour.
    pub y420_also: Vec<((u16, u16), u32)>,
    /// Modes it takes only in 4:2:0.
    pub y420_only: Vec<((u16, u16), u32)>,
}

/// The cable to a monitor: whether it is HDMI, and the GPU driver at its end.
#[derive(Debug, Clone, Default, PartialEq)]
pub struct Wire {
    pub hdmi: bool,
    /// The kernel driver (`amdgpu`); empty when not known.
    pub driver: String,
}

impl Wire {
    /// The cable of connector `output` (`HDMI-A-1`, `DP-2`) on a GPU driven by `driver`.
    pub fn of(output: &str, driver: &str) -> Self {
        Self { hdmi: output.starts_with("HDMI"), driver: driver.to_string() }
    }
}

/// How a mode reaches the monitor.
#[derive(Debug, Clone, Copy, PartialEq, Eq)]
pub enum Color {
    /// Every pixel with its own colour (RGB / 4:4:4).
    Full,
    /// YCbCr 4:2:0: colour at half the resolution each way.
    Reduced,
    /// Not known: not HDMI, a driver whose link we cannot tell, a mode
    /// without its clock.
    Unknown,
}

/// The fastest TMDS clock a GPU sends over HDMI 2.0, kHz (600 MHz:
/// 18 Gbit/s over three lanes). Above it only FRL carries the mode in
/// full colour.
const HDMI20_TMDS_KHZ: u32 = 600_000;

/// The TMDS clock an HDMI monitor without its own limit takes (HDMI 1.x,
/// single-link DVI), kHz.
const DEFAULT_TMDS_KHZ: u32 = 165_000;

/// Whether a GPU driver drives HDMI 2.1 FRL, by its name; `None` when we
/// cannot tell. amdgpu: refused by the HDMI Forum in 2024; its FRL code
/// came in Linux 7.2 off by default (opt-in through `dc_feature_mask`),
/// so a default session runs TMDS only. nouveau and radeon: no FRL.
/// NVIDIA's own driver: FRL on RTX 30 and newer. i915/xe reach HDMI 2.1
/// through a DP→HDMI converter on some boards, which we cannot see from
/// here: unknown.
pub fn driver_does_frl(driver: &str) -> Option<bool> {
    match driver {
        "amdgpu" | "radeon" | "nouveau" => Some(false),
        "nvidia-drm" | "nvidia" => Some(true),
        _ => None,
    }
}

/// How a mode of `size` at `refresh_mhz` with pixel clock `clock_khz`
/// reaches a monitor over `wire`, as the driver would send it at 8 bits
/// per colour.
pub fn color(sink: &Sink, wire: &Wire, size: (u16, u16), refresh_mhz: u32, clock_khz: u32) -> Color {
    if !wire.hdmi || clock_khz == 0 {
        // DisplayPort compresses (DSC) instead of dropping colour.
        return Color::Unknown;
    }
    let Some(frl) = driver_does_frl(&wire.driver) else { return Color::Unknown };
    let hz = (refresh_mhz as f64 / 1000.0).round() as u32;
    if sink.y420_only.contains(&(size, hz)) {
        return Color::Reduced;
    }
    if frl && sink.frl_gbps > 0 {
        // FRL codes 16 bits in 18; 24 bits a pixel in full colour.
        let payload_kbps = sink.frl_gbps as u64 * 1_000_000 * 16 / 18;
        if clock_khz as u64 * 24 <= payload_kbps {
            return Color::Full;
        }
    }
    let tmds = if sink.max_tmds_khz > 0 { sink.max_tmds_khz } else { DEFAULT_TMDS_KHZ };
    let limit = tmds.min(HDMI20_TMDS_KHZ);
    if clock_khz <= limit {
        Color::Full
    } else if sink.y420_also.contains(&(size, hz)) && clock_khz / 2 <= limit {
        Color::Reduced
    } else {
        Color::Unknown
    }
}

/// FRL rates of the HDMI Forum VSDB's Max_FRL_Rate, Gbit/s over all lanes:
/// 3 lanes at 3 and 6, then 4 lanes at 6, 8, 10 and 12 Gbit/s each.
const FRL_GBPS: [u32; 7] = [0, 9, 18, 24, 32, 40, 48];

/// The HDMI facts in an EDID's CTA-861 extension blocks.
pub fn parse(edid: &[u8]) -> Sink {
    let mut sink = Sink::default();
    for block in edid.as_chunks::<128>().0.iter().skip(1).filter(|b| b[0] == 0x02) {
        let end = (block[2] as usize).clamp(4, 127);
        let mut svds: Vec<u8> = Vec::new();
        let mut map: Option<Vec<u8>> = None;
        let mut at = 4;
        while at < end {
            let (tag, len) = (block[at] >> 5, (block[at] & 0x1f) as usize);
            let Some(p) = block.get(at + 1..at + 1 + len) else { break };
            match (tag, p) {
                // Video data block: short video descriptors.
                (2, _) => svds.extend_from_slice(p),
                // HDMI Licensing VSDB: max TMDS clock in 5 MHz.
                (3, [0x03, 0x0c, 0x00, _, _, _, rate, ..]) if *rate > 0 => sink.max_tmds_khz = sink.max_tmds_khz.max(*rate as u32 * 5_000),
                // HDMI Forum VSDB: max TMDS character rate in 5 MHz, max FRL rate.
                (3, [0xd8, 0x5d, 0xc4, _, rate, _, flags, ..]) => {
                    if *rate > 0 {
                        sink.max_tmds_khz = sink.max_tmds_khz.max(*rate as u32 * 5_000);
                    }
                    sink.frl_gbps = FRL_GBPS.get((flags >> 4) as usize).copied().unwrap_or(0);
                }
                // Extended: 4:2:0-only video data block, 4:2:0 capability map.
                (7, [0x0e, list @ ..]) => sink.y420_only.extend(list.iter().filter_map(|b| vic_mode(*b))),
                (7, [0x0f, bits @ ..]) => map = Some(bits.to_vec()),
                _ => {}
            }
            at += 1 + len;
        }
        if let Some(bits) = map {
            // An empty map: every listed mode also in 4:2:0.
            let listed = |i: usize| bits.is_empty() || bits.get(i / 8).is_some_and(|b| b & (1 << (i % 8)) != 0);
            sink.y420_also.extend(svds.iter().enumerate().filter(|(i, _)| listed(*i)).filter_map(|(_, b)| vic_mode(*b)));
        }
    }
    sink
}

/// The mode a short video descriptor names, for the VICs a 4:2:0 map can
/// usefully hold (CTA-861-G table 3: 4K, 5K, 8K and 10K timings; the
/// 64:27 variants have the same pixels).
fn vic_mode(svd: u8) -> Option<((u16, u16), u32)> {
    // 129–192 are VICs 1–64 marked native.
    let vic = if (129..=192).contains(&svd) { svd & 0x7f } else { svd };
    const HZ5: [u32; 5] = [24, 25, 30, 50, 60];
    const HZ8: [u32; 8] = [24, 25, 30, 48, 50, 60, 100, 120];
    let mode = match vic {
        93..=97 => ((3840, 2160), HZ5[(vic - 93) as usize]),
        98..=102 => ((4096, 2160), HZ5[(vic - 98) as usize]),
        103..=107 => ((3840, 2160), HZ5[(vic - 103) as usize]),
        114 | 116 => ((3840, 2160), 48),
        115 => ((4096, 2160), 48),
        117 | 119 => ((3840, 2160), 100),
        118 | 120 => ((3840, 2160), 120),
        121..=127 => ((5120, 2160), HZ8[(vic - 121) as usize]),
        193 => ((5120, 2160), 120),
        194..=201 => ((7680, 4320), HZ8[(vic - 194) as usize]),
        202..=209 => ((7680, 4320), HZ8[(vic - 202) as usize]),
        210..=217 => ((10240, 4320), HZ8[(vic - 210) as usize]),
        218 => ((4096, 2160), 100),
        219 => ((4096, 2160), 120),
        _ => return None,
    };
    Some(mode)
}

/// What Settings says next to the refresh rate of a mode sent in 4:2:0;
/// `full_hz`: the fastest refresh of that size in full colour.
pub fn note(color: Color, size: (u16, u16), hz: u32, full_hz: Option<u32>) -> String {
    if color != Color::Reduced {
        return String::new();
    }
    let name = match size {
        (3840 | 4096, 2160) => "4K".to_string(),
        (5120, 2160) => "5K".to_string(),
        (7680, 4320) => "8K".to_string(),
        (w, h) => format!("{w}×{h}"),
    };
    let slower = full_hz.map_or("на меньшей частоте".to_string(), |f| format!("{f} Гц"));
    format!("{name} {hz} Гц по HDMI — цвет 4:2:0; полный цвет — через DisplayPort или {slower}")
}

#[cfg(test)]
mod tests {
    use super::*;

    /// The EDID of a Samsung Odyssey G8 (LS32BG85) on HDMI, as
    /// `/sys/class/drm/card1-HDMI-A-1/edid` read it on 2026-10-26.
    const G8: [u8; 256] = [
        0x00, 0xff, 0xff, 0xff, 0xff, 0xff, 0xff, 0x00, 0x4c, 0x2d, 0xec, 0x71, 0x48, 0x5a, 0x4b, 0x30, 0x1c, 0x20, 0x01, 0x03, 0x80, 0x46, 0x28, 0x78, 0x2a, 0x4e, 0xd5, 0xae, 0x4e, 0x45, 0xaa, 0x27,
        0x0e, 0x50, 0x54, 0x21, 0x08, 0x00, 0x01, 0x01, 0x81, 0xc0, 0x81, 0x00, 0x81, 0x80, 0x95, 0x00, 0xa9, 0xc0, 0xb3, 0x00, 0xd1, 0xc0, 0x08, 0xe8, 0x00, 0x30, 0xf2, 0x70, 0x5a, 0x80, 0xb0, 0x58,
        0x8a, 0x00, 0xb9, 0x88, 0x21, 0x00, 0x00, 0x1e, 0x00, 0x00, 0x00, 0xfd, 0x00, 0x1e, 0x78, 0x1e, 0xff, 0x77, 0x00, 0x0a, 0x20, 0x20, 0x20, 0x20, 0x20, 0x20, 0x00, 0x00, 0x00, 0xfc, 0x00, 0x4f,
        0x64, 0x79, 0x73, 0x73, 0x65, 0x79, 0x20, 0x47, 0x38, 0x0a, 0x20, 0x20, 0x00, 0x00, 0x00, 0xff, 0x00, 0x48, 0x4e, 0x54, 0x54, 0x37, 0x30, 0x30, 0x33, 0x30, 0x31, 0x0a, 0x20, 0x20, 0x01, 0x45,
        0x02, 0x03, 0x5b, 0xf0, 0xe2, 0x78, 0x03, 0x4b, 0x61, 0x60, 0x76, 0x10, 0x1f, 0x04, 0x13, 0x5f, 0x3f, 0x03, 0x12, 0x23, 0x09, 0x07, 0x07, 0x83, 0x01, 0x00, 0x00, 0xe2, 0x00, 0x4f, 0xe3, 0x05,
        0xc0, 0x00, 0x6b, 0x03, 0x0c, 0x00, 0x10, 0x00, 0xb8, 0x3c, 0x20, 0x00, 0x20, 0x01, 0x6d, 0xd8, 0x5d, 0xc4, 0x01, 0x78, 0x80, 0x5b, 0x02, 0x30, 0x78, 0xc3, 0x54, 0x05, 0x6d, 0x1a, 0x00, 0x00,
        0x02, 0x0f, 0x30, 0x78, 0x00, 0x04, 0x8b, 0x06, 0x5a, 0x0a, 0xe6, 0x06, 0x05, 0x01, 0x8b, 0x5a, 0x00, 0xe3, 0x0f, 0x07, 0x00, 0xe5, 0x01, 0x8b, 0x84, 0x90, 0x79, 0x56, 0x5e, 0x00, 0xa0, 0xa0,
        0xa0, 0x29, 0x50, 0x30, 0x20, 0x35, 0x00, 0xb9, 0x88, 0x21, 0x00, 0x00, 0x1a, 0x6f, 0xc2, 0x00, 0xa0, 0xa0, 0xa0, 0x55, 0x50, 0x30, 0x20, 0x35, 0x00, 0xb9, 0x88, 0x21, 0x00, 0x00, 0x1a, 0x36,
    ];

    const K4: (u16, u16) = (3840, 2160);

    #[test]
    fn the_g8_edid_names_its_hdmi_limits_and_4k_modes_in_4_2_0() {
        let sink = parse(&G8);
        assert_eq!(sink.max_tmds_khz, 600_000, "the HDMI Forum block's 600 MHz beats the licensing block's 300");
        assert_eq!(sink.frl_gbps, 40, "FRL rate 5: 4 lanes at 10 Gbit/s");
        assert_eq!(sink.y420_also, vec![(K4, 60), (K4, 50), (K4, 120)], "VICs 97, 96 and 118 in the map");
        assert!(sink.y420_only.is_empty());
        let id = super::super::edid::parse(&G8).unwrap();
        assert_eq!((id.label(), id.size_cm), ("Samsung Odyssey G8".to_string(), (70, 40)));
    }

    #[test]
    fn on_amdgpu_4k_120_over_hdmi_goes_out_in_4_2_0_and_60_in_full() {
        let sink = parse(&G8);
        assert_eq!(color(&sink, &Wire::of("HDMI-A-1", "amdgpu"), K4, 120_000, 1_188_000), Color::Reduced);
        assert_eq!(color(&sink, &Wire::of("HDMI-A-1", "amdgpu"), K4, 119_880, 1_186_813), Color::Reduced, "the 1000/1001 rate too");
        assert_eq!(color(&sink, &Wire::of("HDMI-A-1", "amdgpu"), K4, 60_000, 594_000), Color::Full);
        assert_eq!(color(&sink, &Wire::of("HDMI-A-1", "amdgpu"), (2560, 1440), 120_000, 497_750), Color::Full);
        // NVIDIA's driver trains FRL: 1188 MHz × 24 bits fits in 40 Gbit/s.
        assert_eq!(color(&sink, &Wire::of("HDMI-A-1", "nvidia-drm"), K4, 120_000, 1_188_000), Color::Full);
        // DisplayPort, a driver we cannot read, a mode without its clock: no claim.
        assert_eq!(color(&sink, &Wire::of("DP-1", "amdgpu"), K4, 120_000, 1_188_000), Color::Unknown);
        assert_eq!(color(&sink, &Wire::of("HDMI-A-1", "i915"), K4, 120_000, 1_188_000), Color::Unknown);
        assert_eq!(color(&sink, &Wire::of("HDMI-A-1", "amdgpu"), K4, 120_000, 0), Color::Unknown);
        // Too fast even halved, or not in the map: not shown at all — not our note.
        assert_eq!(color(&sink, &Wire::of("HDMI-A-1", "amdgpu"), K4, 240_000, 2_376_000), Color::Unknown);
        assert_eq!(color(&sink, &Wire::of("HDMI-A-1", "amdgpu"), (2560, 1440), 240_000, 1_000_000), Color::Unknown);
    }

    #[test]
    fn a_plain_hdmi_monitor_and_a_4_2_0_only_mode() {
        // HDMI 1.4 TV: licensing VSDB at 300 MHz, VIC 97 (4K60) only in 4:2:0.
        let mut e = G8;
        let cta = &mut e[128..];
        cta.fill(0);
        cta[..4].copy_from_slice(&[0x02, 0x03, 4 + 2 + 8 + 3, 0]);
        cta[4..6].copy_from_slice(&[(2 << 5) | 1, 16]);
        cta[6..14].copy_from_slice(&[(3 << 5) | 7, 0x03, 0x0c, 0x00, 0x10, 0x00, 0x00, 60]);
        cta[14..17].copy_from_slice(&[(7 << 5) | 2, 0x0e, 97]);
        let sink = parse(&e);
        assert_eq!((sink.max_tmds_khz, sink.frl_gbps), (300_000, 0));
        assert_eq!(sink.y420_only, vec![(K4, 60)]);
        assert_eq!(color(&sink, &Wire::of("HDMI-A-1", "amdgpu"), K4, 60_000, 594_000), Color::Reduced);
        assert_eq!(color(&sink, &Wire::of("HDMI-A-1", "amdgpu"), (1920, 1080), 60_000, 148_500), Color::Full);
        // No HDMI block: DVI's 165 MHz.
        assert_eq!(color(&Sink::default(), &Wire::of("HDMI-A-1", "amdgpu"), (1920, 1200), 60_000, 154_000), Color::Full);
        assert_eq!(color(&Sink::default(), &Wire::of("HDMI-A-1", "amdgpu"), (2560, 1440), 60_000, 241_500), Color::Unknown);
        assert_eq!(parse(&G8[..128]), Sink::default(), "no extension block");
    }

    #[test]
    fn the_note_names_the_mode_and_the_way_out() {
        assert_eq!(note(Color::Reduced, K4, 120, Some(60)), "4K 120 Гц по HDMI — цвет 4:2:0; полный цвет — через DisplayPort или 60 Гц");
        assert_eq!(note(Color::Reduced, (7680, 4320), 60, None), "8K 60 Гц по HDMI — цвет 4:2:0; полный цвет — через DisplayPort или на меньшей частоте");
        assert_eq!(note(Color::Full, K4, 60, None), "");
        assert_eq!(note(Color::Unknown, K4, 120, None), "");
    }
}
